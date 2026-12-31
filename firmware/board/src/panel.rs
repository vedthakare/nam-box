//! The I2C bus: sets up the ADC, reads the knobs and lights the level bar. Also reports to the
//! serial port, which is only for whoever is testing the board.

use core::fmt::Write;
use core::sync::atomic::Ordering::Relaxed;

use embassy_futures::select::select;
use embassy_rp::gpio::Input;
use embassy_rp::i2c::{Async, I2c};
use embassy_rp::peripherals::I2C0;
use embassy_rp::uart::{Blocking, UartTx};
use embassy_time::{with_timeout, Duration, Ticker, Timer};
use logic::codec;
use logic::knobs::Knobs;
use logic::meter::Meter;

use crate::sound::{gaps as gaps_so_far, take_peak, ADC_READY, CLOCKS};
use crate::{now_ms, tell};

const LIGHTS_MS: u32 = 20;
const RETRY_MS: u32 = 1000;

struct Log(UartTx<'static, Blocking>);

impl Write for Log {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.0
            .blocking_write(text.as_bytes())
            .map_err(|_| core::fmt::Error)
    }
}

struct Bus(I2c<'static, I2C0, Async>);

impl Bus {
    /// Returns whether it worked. A chip that is not there, or a stuck bus, does not hang.
    async fn write(&mut self, chip: u8, bytes: &[u8]) -> bool {
        let write = self.0.write_async(chip, bytes.iter().copied());
        matches!(with_timeout(Duration::from_millis(20), write).await, Ok(Ok(())))
    }

    async fn read<const N: usize>(&mut self, chip: u8, register: u8) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        let read = self.0.write_read_async(chip, [register], &mut bytes);
        matches!(with_timeout(Duration::from_millis(20), read).await, Ok(Ok(()))).then_some(bytes)
    }

    async fn set_up_adc(&mut self) -> bool {
        if !self.write(codec::ADC, &codec::ADC_RESET).await {
            return false;
        }
        Timer::after_millis(10).await;
        for pair in codec::ADC_SETUP {
            if !self.write(codec::ADC, &pair).await {
                return false;
            }
        }
        // Time to find its clocks and settle.
        Timer::after_millis(100).await;
        true
    }

    async fn set_up_lights(&mut self) -> bool {
        for bytes in codec::LIGHTS_SETUP {
            if !self.write(codec::LIGHTS, bytes).await {
                return false;
            }
            Timer::after_millis(1).await; // for its oscillator
        }
        self.write(codec::LIGHTS, &codec::bar_bytes(0)).await
    }

    async fn read_knobs(&mut self) -> Option<u16> {
        self.read(codec::KNOBS, 0).await.map(u16::from_le_bytes)
    }
}

#[embassy_executor::task]
pub async fn run(
    bus: I2c<'static, I2C0, Async>,
    mut moved: Input<'static>,
    log: UartTx<'static, Blocking>,
    crashed: bool,
) -> ! {
    let mut log = Log(log);
    let mut bus = Bus(bus);
    let _ = write!(
        log,
        "\r\nNAM box audio board {}{}\r\n",
        env!("CARGO_PKG_VERSION"),
        if crashed { ", after a crash" } else { "" }
    );
    let mut may_update = !crashed;
    let mut gaps = 0;
    loop {
        // The bus only works while the ADC has power.
        while !CLOCKS.load(Relaxed) {
            Timer::after_millis(5).await;
        }

        let tried_ms = now_ms();
        let adc = bus.set_up_adc().await;
        let status = bus.read(codec::ADC, codec::ADC_STATUS).await.unwrap_or([0; 4]);
        let _ = match adc {
            true => write!(
                log,
                "ADC {}: {:02x?}\r\n",
                if codec::adc_running(status) {
                    "running"
                } else {
                    "has no clock"
                },
                status
            ),
            false => write!(log, "ADC does not answer\r\n"),
        };
        ADC_READY.store(adc, Relaxed);
        let mut panel = Panel::connect(&mut bus).await;
        let _ = write!(
            log,
            "Knobs and lights {}\r\n",
            if panel.is_some() { "found" } else { "not found" }
        );

        // Holding the volume knob down while plugging in USB opens the board for new firmware.
        if core::mem::take(&mut may_update) && panel.as_ref().is_some_and(|p| p.knobs.pushed()[4]) {
            let _ = write!(log, "Waiting for new firmware\r\n");
            let _ = log.0.blocking_flush();
            embassy_rp::rom_data::reset_to_usb_boot(0, 0);
        }

        let mut ticker = Ticker::every(Duration::from_millis(LIGHTS_MS.into()));
        let mut since_try = 0;
        while CLOCKS.load(Relaxed) {
            if let Some(p) = &mut panel {
                select(ticker.next(), moved.wait_for_low()).await;
                if !p.update(&mut bus).await {
                    panel = None;
                    let _ = write!(log, "Lost the knobs and lights\r\n");
                }
            } else {
                ticker.next().await;
                since_try += LIGHTS_MS;
                if since_try >= RETRY_MS {
                    since_try = 0;
                    panel = Panel::connect(&mut bus).await;
                }
            }
            if !adc && now_ms().wrapping_sub(tried_ms) >= RETRY_MS {
                break; // start again from the top
            }
            let now = gaps_so_far();
            if now != gaps {
                gaps = now;
                let _ = write!(log, "Sound from the computer stopped, {} times so far\r\n", gaps);
            }
        }
        // The analog supplies stay on for a moment after the clocks stop.
        if panel.is_some() {
            bus.write(codec::LIGHTS, &codec::bar_bytes(0)).await;
        }
        ADC_READY.store(false, Relaxed);
    }
}

struct Panel {
    knobs: Knobs,
    meter: Meter,
    lit: u16,
    lights_ms: u32,
}

impl Panel {
    async fn connect(bus: &mut Bus) -> Option<Self> {
        let port = bus.read_knobs().await?;
        if !bus.set_up_lights().await {
            return None;
        }
        let mut knobs = Knobs::new();
        knobs.update(port);
        Some(Self {
            knobs,
            meter: Meter::new(),
            lit: 0,
            lights_ms: now_ms(),
        })
    }

    /// Returns false if the board stopped answering.
    async fn update(&mut self, bus: &mut Bus) -> bool {
        let Some(port) = bus.read_knobs().await else {
            return false;
        };
        let clicks = self.knobs.update(port);
        tell(|outbox| outbox.clicks(now_ms(), clicks));

        let passed = now_ms().wrapping_sub(self.lights_ms);
        if passed < LIGHTS_MS {
            return true;
        }
        self.lights_ms = now_ms();
        let lit = self.meter.update(take_peak(), passed);
        if lit != self.lit {
            self.lit = lit;
            return bus.write(codec::LIGHTS, &codec::bar_bytes(lit)).await;
        }
        true
    }
}
