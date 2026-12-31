//! Playing through something other than the interface: a Bluetooth speaker or a second
//! sound card. Those run on their own clock, so the sound is stretched by a hair to keep pace.

use crate::sound::{hurry, Stream};
use crate::RATE;
use rtrb::Consumer;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Where to play. `None` means the interface, which needs nothing from this thread.
pub struct Target {
    pub pcm: String,
    pub bluetooth: bool,
}

/// How long a speaker that has just connected may take to appear as a sound card.
const APPEAR: Duration = Duration::from_secs(8);
/// Largest stretch, in either direction. A few cents: too little to hear.
const STRETCH: f64 = 0.003;

/// Reads the ring at a slightly variable speed, drawing a smooth curve between samples.
struct Stretcher {
    near: [f32; 4],
    part: f64,
    /// Samples waiting, averaged over about half a second of blocks.
    waiting: f64,
    target: f64,
}

impl Stretcher {
    fn new(target: usize) -> Self {
        Self {
            near: [0.0; 4],
            part: 0.0,
            waiting: target as f64,
            target: target as f64,
        }
    }

    /// Samples of input for each sample of output, before any change of rate.
    fn speed(&mut self, waiting: usize) -> f64 {
        self.waiting += (waiting as f64 - self.waiting) * 0.02;
        1.0 + ((self.waiting - self.target) / self.target * 0.01).clamp(-STRETCH, STRETCH)
    }

    /// Fill `out`. Returns `false` if there was not enough sound and silence was used.
    fn fill(&mut self, ring: &mut Consumer<f32>, speed: f64, out: &mut [f32]) -> bool {
        let mut enough = true;
        for sample in out {
            self.part += speed;
            while self.part >= 1.0 {
                self.part -= 1.0;
                self.near.rotate_left(1);
                self.near[3] = ring.pop().unwrap_or_else(|_| {
                    enough = false;
                    0.0
                });
            }
            let ([a, b, c, d], t) = (self.near, self.part as f32);
            *sample = b + 0.5
                * t
                * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
        }
        enough
    }
}

/// Play what the ring brings through whichever target arrives last. `opened` is told whether
/// each target could be opened, and `failed` when one stops working later.
pub fn run(
    mut ring: Consumer<f32>,
    targets: Receiver<Option<Target>>,
    opened: impl Fn(Result<(), String>),
    failed: impl Fn(String),
) {
    // Below the thread that handles the guitar.
    let _ = hurry(50);
    let mut next = None;
    loop {
        let target = match next.take() {
            Some(target) => target,
            None => match targets.recv() {
                Ok(target) => target,
                Err(_) => return,
            },
        };
        let Some(target) = target else { continue };
        match open(&target) {
            Err(why) => opened(Err(why)),
            Ok(stream) => {
                opened(Ok(()));
                match play(stream, &mut ring, &targets) {
                    Ok(Some(new)) => next = Some(new),
                    Ok(None) => return,
                    Err(why) => failed(why),
                }
            }
        }
    }
}

fn open(target: &Target) -> Result<Stream, String> {
    // Bluetooth sends sound in bursts, so it needs far more in hand.
    let (block, buffers) = if target.bluetooth { (480, 4) } else { (128, 4) };
    let began = Instant::now();
    loop {
        match Stream::output(&target.pcm, block, buffers) {
            Err(_) if target.bluetooth && began.elapsed() < APPEAR => {
                std::thread::sleep(Duration::from_millis(250));
            }
            other => return other,
        }
    }
}

/// Returns the next target, or none when the program is ending.
fn play(
    mut stream: Stream,
    ring: &mut Consumer<f32>,
    targets: &Receiver<Option<Target>>,
) -> Result<Option<Option<Target>>, String> {
    let rate = f64::from(RATE) / f64::from(stream.rate);
    let need = (stream.block as f64 * rate * (1.0 + STRETCH)) as usize + 2;
    let target = need + stream.block.max(256);
    let mut samples = vec![0.0; stream.block];
    let mut stretcher = Stretcher::new(target);
    let mut started = false;
    loop {
        match targets.try_recv() {
            Ok(new) => return Ok(Some(new)),
            Err(TryRecvError::Disconnected) => return Ok(None),
            Err(TryRecvError::Empty) => {}
        }
        if !started {
            // Begin with the right amount in hand and nothing stale.
            if ring.slots() < target {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            stream.start()?;
            started = true;
        }
        // Far behind: skip ahead rather than stay late.
        while ring.slots() > target + stream.block * 4 {
            let _ = ring.pop();
        }
        let patience = Instant::now();
        while ring.slots() < need && patience.elapsed() < Duration::from_millis(10) {
            std::thread::sleep(Duration::from_micros(500));
        }
        let speed = rate * stretcher.speed(ring.slots());
        stretcher.fill(ring, speed, &mut samples);
        stream.play(&samples)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    /// Feed a tone at 48 kHz to an output whose clock is off by `drift`, for 60 seconds.
    fn drift(rate: f64, drift: f64) -> (usize, usize, f32) {
        let (mut feed, mut ring) = RingBuffer::new(8192);
        let ratio = 48_000.0 / rate;
        let block = 480;
        let mut stretcher = Stretcher::new(1000);
        let (mut fed, mut owed) = (0u32, 1000.0);
        let (mut least, mut most, mut worst) = (usize::MAX, 0, 0f32);
        let mut out = vec![0.0; block];
        let mut last = 0.0;
        for n in 0..6000 {
            while owed >= 1.0 {
                let x = (std::f32::consts::TAU * 220.0 * (fed % 48_000) as f32 / 48_000.0).sin();
                feed.push(x).unwrap();
                fed += 1;
                owed -= 1.0;
            }
            let speed = ratio * stretcher.speed(ring.slots());
            assert!(stretcher.fill(&mut ring, speed, &mut out));
            for &x in &out {
                if n > 1 {
                    worst = worst.max((x - last).abs());
                }
                last = x;
            }
            owed += block as f64 * ratio * (1.0 + drift);
            least = least.min(ring.slots());
            most = most.max(ring.slots());
        }
        (least, most, worst)
    }

    #[test]
    fn a_wrong_clock_never_runs_dry_or_piles_up() {
        for rate in [48_000.0, 44_100.0] {
            for off in [-0.0005, 0.0, 0.0005] {
                let (least, most, step) = drift(rate, off);
                assert!(
                    least > 300 && most < 1000,
                    "{rate} {off}: {least} to {most}"
                );
                // No jump bigger than the tone itself makes.
                assert!(step < 0.034, "{rate} {off}: a jump of {step}");
            }
        }
    }
}
