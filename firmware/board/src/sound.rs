//! Serves the USB sound packets straight from the interrupt, because the USB driver's own way
//! would add a millisecond of delay. Also runs the analog power, four times a millisecond.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use embassy_rp::gpio::{Level, Output};
use embassy_rp::interrupt::typelevel::{Handler, USBCTRL_IRQ};
use embassy_rp::pac;
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use embassy_time::{Duration, Ticker};
use logic::sound::{Outputs, Sound};
use logic::usb::Endpoints;
use logic::TICK_US;

use crate::converters::Converters;
use crate::port::Port;
use crate::STREAMS;

/// Where the pad should be. Anyone may set this.
pub static PAD: AtomicBool = AtomicBool::new(false);
/// The converters have power and clocks, so the I2C chips can be used.
pub static CLOCKS: AtomicBool = AtomicBool::new(false);
/// The ADC is set up. `panel` says so.
pub static ADC_READY: AtomicBool = AtomicBool::new(false);
/// Proof of life for the watchdog.
pub static TICKS: AtomicU32 = AtomicU32::new(0);

pub struct Switches {
    pub analog: Output<'static>,
    pub dacs: Output<'static>,
    pub headphones: Output<'static>,
    pub pad: Output<'static>,
}

impl Switches {
    /// `Power` changes one of these at a time, so the order here does not matter.
    fn set(&mut self, to: Outputs) {
        self.analog.set_level(Level::from(to.power.analog));
        self.dacs.set_level(Level::from(to.power.dacs));
        self.headphones.set_level(Level::from(to.power.headphones));
        self.pad.set_level(Level::from(to.pad));
    }
}

struct Board {
    sound: Sound<'static, Converters>,
    switches: Switches,
}

static BOARD: Mutex<CriticalSectionRawMutex, RefCell<Option<Board>>> = Mutex::new(RefCell::new(None));

/// Call once, when USB is ready.
pub fn start(converters: Converters, switches: Switches, endpoints: Endpoints) {
    BOARD.lock(|board| {
        let sound = Sound::new(converters, endpoints, &STREAMS);
        *board.borrow_mut() = Some(Board { sound, switches });
        // Ask for an interrupt at the start of every USB frame too, to get the first packet going.
        // Inside the lock, because the driver's interrupt changes this register too.
        pac::USB.inte().modify(|w| w.set_dev_sof(true));
    });
}

fn with<R: Default>(f: impl FnOnce(&mut Board) -> R) -> R {
    BOARD.lock(|board| board.borrow_mut().as_mut().map(f).unwrap_or_default())
}

/// The loudest guitar sample since the last call.
pub fn take_peak() -> u32 {
    with(|b| b.sound.take_peak())
}

/// How often playing has been interrupted.
pub fn gaps() -> u32 {
    with(|b| b.sound.gaps())
}

pub struct Interrupt;

impl Handler<USBCTRL_IRQ> for Interrupt {
    unsafe fn on_interrupt() {
        if pac::USB.ints().read().dev_sof() {
            pac::USB.sof_rd().read(); // clears it
        }
        with(|b| b.sound.serve(&mut Port));
    }
}

#[embassy_executor::task]
pub async fn ticks() -> ! {
    let mut ticker = Ticker::every(Duration::from_micros(TICK_US.into()));
    loop {
        ticker.next().await;
        with(|b| {
            let outputs = b.sound.tick(PAD.load(Relaxed), ADC_READY.load(Relaxed));
            b.switches.set(outputs);
            CLOCKS.store(outputs.power.clocks, Relaxed);
        });
        TICKS.store(TICKS.load(Relaxed).wrapping_add(1), Relaxed);
    }
}
