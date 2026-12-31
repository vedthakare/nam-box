//! Firmware for the audio board's Raspberry Pi Pico 2. This crate only connects the hardware to
//! the `logic` crate, which decides everything and is tested on a computer.
//!
//! - `converters`: the clocks and the sound to and from the DACs and the ADC.
//! - `sound`: serves USB sound and the analog power, from one interrupt level.
//! - `port`: the USB controller's packet buffers.
//! - `panel`: knobs, lights and setting up the ADC, over I2C.
//! - `contacts`: plugs, footswitches and the watchdog.
//! - `midi`: tells the computer about all of those.
#![no_std]
#![no_main]

mod contacts;
mod converters;
mod midi;
mod panel;
mod port;
mod sound;

use core::cell::RefCell;

use embassy_executor::{InterruptExecutor, Spawner};
use embassy_rp::clocks::{ClockConfig, PllConfig};
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::interrupt::{self, InterruptExt, Priority};
use embassy_rp::peripherals::{I2C0, PIO0, USB};
use embassy_rp::watchdog::Watchdog;
use embassy_rp::{bind_interrupts, i2c, pio, uart, usb};
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use embassy_usb::{Builder, UsbDevice};
use logic::midi::Outbox;
use logic::usb::{Class, State, Streams, CONFIG_BYTES};
use panic_reset as _; // a restart mutes the outputs, because the board pulls those pins low
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    // The order matters: `sound` must see finished packets before the driver clears them.
    USBCTRL_IRQ => sound::Interrupt, usb::InterruptHandler<USB>;
    PIO0_IRQ_0 => pio::InterruptHandler<PIO0>;
    I2C0_IRQ => i2c::InterruptHandler<I2C0>;
});

type UsbDriver = usb::Driver<'static, USB>;

/// What the computer is doing.
static STREAMS: Streams = Streams::new();
/// What the computer needs to be told.
static OUTBOX: Mutex<CriticalSectionRawMutex, RefCell<Outbox>> = Mutex::new(RefCell::new(Outbox::new()));

fn tell(f: impl FnOnce(&mut Outbox)) {
    OUTBOX.lock(|outbox| f(&mut outbox.borrow_mut()));
}

fn now_ms() -> u32 {
    embassy_time::Instant::now().as_millis() as u32
}

/// 76.8 MHz is a whole number of cycles for each bit clock, which keeps the clock to the
/// converters free of jitter. USB has a clock of its own.
fn clocks() -> ClockConfig {
    let mut clocks = ClockConfig::crystal(12_000_000);
    if let Some(xosc) = &mut clocks.xosc {
        // 12 MHz * 128 = 1536 MHz, divided by 20.
        xosc.sys_pll = Some(PllConfig {
            refdiv: 1,
            fbdiv: 128,
            post_div1: 5,
            post_div2: 4,
        });
    }
    clocks
}

/// Runs at the same level as the USB interrupt, so neither can interrupt the other.
static SOUND_EXECUTOR: InterruptExecutor = InterruptExecutor::new();

#[embassy_rp::interrupt]
unsafe fn SWI_IRQ_0() {
    SOUND_EXECUTOR.on_interrupt()
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(embassy_rp::config::Config::new(clocks()));

    // Outputs off, first of all.
    let switches = sound::Switches {
        analog: Output::new(p.PIN_28, Level::Low),
        dacs: Output::new(p.PIN_9, Level::Low),
        headphones: Output::new(p.PIN_19, Level::Low),
        pad: Output::new(p.PIN_8, Level::Low),
    };
    // The module's regulator is quieter with this high.
    core::mem::forget(Output::new(p.PIN_23, Level::High));

    let watchdog = Watchdog::new(p.WATCHDOG);
    let crashed = watchdog.reset_reason().is_some();
    let log = uart::UartTx::new_blocking(p.UART0, p.PIN_12, uart::Config::default());

    let mut config = i2c::Config::default();
    config.frequency = 400_000;
    (config.sda_pullup, config.scl_pullup) = (false, false);
    let bus = i2c::I2c::new_async(p.I2C0, p.PIN_21, p.PIN_20, Irqs, config);
    let moved = Input::new(p.PIN_22, Pull::None);

    // In the order the computer is told about them: GUITAR, SEND, RETURN, LEFT, RIGHT, headphones.
    // The pull-ups work around a fault in early RP2350 chips, which cannot pull down.
    let jacks = [
        Input::new(p.PIN_14, Pull::Up),
        Input::new(p.PIN_11, Pull::Up),
        Input::new(p.PIN_10, Pull::Up),
        Input::new(p.PIN_1, Pull::Up),
        Input::new(p.PIN_0, Pull::Up),
        Input::new(p.PIN_18, Pull::Up),
    ];
    let feet = [Input::new(p.PIN_26, Pull::Up), Input::new(p.PIN_27, Pull::Up)];

    let converters = converters::Converters::new(
        pio::Pio::new(p.PIO0, Irqs),
        converters::Pins {
            bck: p.PIN_2,
            lrck: p.PIN_3,
            line: p.PIN_4,
            send: p.PIN_5,
            headphones: p.PIN_6,
            adc: p.PIN_7,
        },
        (p.DMA_CH0, p.DMA_CH1),
    );

    interrupt::USBCTRL_IRQ.set_priority(Priority::P1);
    interrupt::SWI_IRQ_0.set_priority(Priority::P1);
    let (device, class) = usb_device(usb::Driver::new(p.USB, Irqs));
    sound::start(converters, switches, class.endpoints);

    SOUND_EXECUTOR
        .start(interrupt::SWI_IRQ_0)
        .spawn(sound::ticks().unwrap());
    spawner.spawn(usb_task(device).unwrap());
    spawner.spawn(midi::send(class.midi_in).unwrap());
    spawner.spawn(midi::receive(class.midi_out).unwrap());
    spawner.spawn(panel::run(bus, moved, log, crashed).unwrap());
    spawner.spawn(contacts::run(jacks, feet, watchdog).unwrap());
}

fn usb_device(driver: UsbDriver) -> (UsbDevice<'static, UsbDriver>, Class<'static, UsbDriver>) {
    static CONFIG: StaticCell<[u8; CONFIG_BYTES]> = StaticCell::new();
    static CONTROL: StaticCell<[u8; 64]> = StaticCell::new();
    static STATE: StaticCell<State> = StaticCell::new();
    let mut builder = Builder::new(
        driver,
        logic::usb::config(),
        CONFIG.init([0; CONFIG_BYTES]),
        &mut [],
        &mut [],
        CONTROL.init([0; 64]),
    );
    let class = Class::new(&mut builder, STATE.init(State::new(&STREAMS)));
    (builder.build(), class)
}

#[embassy_executor::task]
async fn usb_task(mut device: UsbDevice<'static, UsbDriver>) -> ! {
    device.run().await
}
