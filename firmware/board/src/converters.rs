//! One PIO state machine and two DMA channels that never stop, copying between the converters and
//! two rings in memory. Nothing here needs the processor once it runs.

use core::cell::UnsafeCell;
use core::sync::atomic::{compiler_fence, Ordering};

use embassy_rp::gpio::SlewRate;
use embassy_rp::pac;
use embassy_rp::pac::dma::regs::{ChTransCount, CtrlTrig};
use embassy_rp::pac::dma::vals::{DataSize, TransCountMode, TreqSel};
use embassy_rp::pac::io::vals::Outover;
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, PIN_2, PIN_3, PIN_4, PIN_5, PIN_6, PIN_7, PIO0};
use embassy_rp::pio::{Common, Config, Direction, Pio, ShiftConfig, ShiftDirection, StateMachine};
use embassy_rp::Peri;
use logic::i2s::{self, CYCLES_PER_BIT, RX_WORDS, TX_WORDS};
use logic::{RATE, RING};

const TX: usize = 0;
const RX: usize = 1;

/// The DMA wraps addresses at a power of two, so each ring must be aligned to its own size.
#[repr(C, align(8192))]
struct TxRing(UnsafeCell<[u32; RING * TX_WORDS]>);
#[repr(C, align(2048))]
struct RxRing(UnsafeCell<[u32; RING * RX_WORDS]>);

// Safety: only `Converters`, of which there is one, hands out references.
unsafe impl Sync for TxRing {}
unsafe impl Sync for RxRing {}

static TX_RING: TxRing = TxRing(UnsafeCell::new([0; RING * TX_WORDS]));
static RX_RING: RxRing = RxRing(UnsafeCell::new([0; RING * RX_WORDS]));

const TX_BYTES: usize = RING * TX_WORDS * 4;
const RX_BYTES: usize = RING * RX_WORDS * 4;
const _: () = assert!(TX_BYTES == core::mem::align_of::<TxRing>());
const _: () = assert!(RX_BYTES == core::mem::align_of::<RxRing>());

pub struct Pins {
    pub bck: Peri<'static, PIN_2>,
    pub lrck: Peri<'static, PIN_3>,
    pub line: Peri<'static, PIN_4>,
    pub send: Peri<'static, PIN_5>,
    pub headphones: Peri<'static, PIN_6>,
    pub adc: Peri<'static, PIN_7>,
}

/// The pins this drives, clocks first.
const DRIVEN: core::ops::RangeInclusive<usize> = 2..=6;

pub struct Converters {
    machine: StateMachine<'static, PIO0, 0>,
    /// Dropping this would free the pins.
    _common: Common<'static, PIO0>,
}

impl Converters {
    /// Get everything ready, with the clocks stopped and the pins low.
    pub fn new(
        pio: Pio<'static, PIO0>,
        pins: Pins,
        _dma: (Peri<'static, DMA_CH0>, Peri<'static, DMA_CH1>),
    ) -> Self {
        let Pio {
            mut common,
            sm0: mut machine,
            ..
        } = pio;
        hold_low(true);
        let clocks = [common.make_pio_pin(pins.bck), common.make_pio_pin(pins.lrck)];
        let mut data = [
            common.make_pio_pin(pins.line),
            common.make_pio_pin(pins.send),
            common.make_pio_pin(pins.headphones),
        ];
        let adc = common.make_pio_pin(pins.adc);
        let [mut bck, mut lrck] = clocks;
        for pin in [&mut bck, &mut lrck].into_iter().chain(&mut data) {
            // Gentle edges radiate less.
            pin.set_slew_rate(SlewRate::Slow);
        }
        let data = [&data[0], &data[1], &data[2]];

        let mut config = Config::default();
        config.use_program(&common.load_program(&i2s::program()), &[&bck, &lrck]);
        config.set_out_pins(&data);
        config.set_in_pins(&[&adc]);
        let divider = embassy_rp::clocks::clk_sys_freq() / (RATE * 64 * CYCLES_PER_BIT);
        config.clock_divider = (divider as u8).into();
        config.shift_out = ShiftConfig {
            threshold: 24,
            direction: ShiftDirection::Left,
            auto_fill: true,
        };
        config.shift_in = ShiftConfig {
            threshold: 32,
            direction: ShiftDirection::Left,
            auto_fill: true,
        };
        machine.set_config(&config);
        machine.set_pin_dirs(Direction::Out, &[&bck, &lrck, data[0], data[1], data[2]]);
        machine.set_pin_dirs(Direction::In, &[&adc]);

        let fifo = |write: bool| match write {
            true => pac::PIO0.txf(0).as_ptr() as u32,
            false => pac::PIO0.rxf(0).as_ptr() as u32,
        };
        endless(
            TX,
            TX_RING.0.get() as u32,
            fifo(true),
            TreqSel::PIO0_TX0,
            false,
            TX_BYTES,
        );
        endless(
            RX,
            fifo(false),
            RX_RING.0.get() as u32,
            TreqSel::PIO0_RX0,
            true,
            RX_BYTES,
        );
        Self {
            machine,
            _common: common,
        }
    }
}

impl logic::sound::Converters for Converters {
    /// The rings carry on from where they were.
    fn run(&mut self, on: bool) {
        if on {
            hold_low(false);
        }
        self.machine.set_enable(on);
        if !on {
            // The converters are about to lose power, and must not get any through these pins.
            hold_low(true);
        }
    }

    fn play(&mut self) -> (&mut [u32], usize) {
        compiler_fence(Ordering::SeqCst);
        let at = pac::DMA.ch(TX).read_addr().read() as usize - TX_RING.0.get() as usize;
        // Safety: `&mut self` makes this the only reference. The hardware only reads.
        (unsafe { &mut *TX_RING.0.get() }, at / (TX_WORDS * 4) % RING)
    }

    fn record(&self) -> (&[u32], usize) {
        let at = pac::DMA.ch(RX).write_addr().read() as usize - RX_RING.0.get() as usize;
        compiler_fence(Ordering::SeqCst);
        // Safety: callers read only frames behind the one being written, which the hardware does
        // not touch for another few milliseconds.
        (unsafe { &*RX_RING.0.get() }, at / (RX_WORDS * 4) % RING)
    }
}

fn hold_low(low: bool) {
    for pin in DRIVEN {
        let over = if low { Outover::LOW } else { Outover::NORMAL };
        pac::IO_BANK0.gpio(pin).ctrl().modify(|w| w.set_outover(over));
    }
}

/// Copy words forever, whenever the PIO is ready, going around a ring on one side.
fn endless(channel: usize, from: u32, to: u32, when: TreqSel, ring_is_to: bool, ring_bytes: usize) {
    let ch = pac::DMA.ch(channel);
    ch.read_addr().write_value(from);
    ch.write_addr().write_value(to);
    let mut count = ChTransCount(0);
    count.set_mode(TransCountMode::ENDLESS);
    count.set_count(1);
    ch.trans_count().write_value(count);
    let mut ctrl = CtrlTrig(0);
    ctrl.set_treq_sel(when);
    ctrl.set_data_size(DataSize::SIZE_WORD);
    ctrl.set_incr_read(!ring_is_to);
    ctrl.set_incr_write(ring_is_to);
    ctrl.set_ring_sel(ring_is_to);
    ctrl.set_ring_size(ring_bytes.trailing_zeros() as u8);
    ctrl.set_chain_to(channel as u8); // itself, which means none
    ctrl.set_high_priority(true);
    ctrl.set_irq_quiet(true);
    ctrl.set_en(true);
    compiler_fence(Ordering::SeqCst);
    ch.ctrl_trig().write_value(ctrl);
}
