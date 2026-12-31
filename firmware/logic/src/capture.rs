//! From the ring that the ADC fills to USB packets.

use crate::i2s::RX_WORDS;
use crate::{ahead, ticks, RATE, RING};

/// Frames in a normal packet, and in the largest one.
const NORMAL: usize = RATE as usize / 1000;
const LARGEST: usize = NORMAL + 1;

/// Bytes in the largest packet: two channels of three bytes.
pub const PACKET: usize = LARGEST * 6;

/// Frames that may be left over after a packet, because the computer does not ask at exactly
/// even times. They go out one at a time in later packets.
const LEFT_OVER: usize = 24;

/// Frames taken to fade in or out.
const FADE: i32 = 64;

pub struct Capture {
    /// The next frame to send, and the next to measure.
    next: usize,
    measured: usize,
    peak: u32,
    gain: [i32; 2],
}

impl Capture {
    pub const fn new() -> Self {
        Self {
            next: 0,
            measured: 0,
            peak: 0,
            gain: [0; 2],
        }
    }

    /// Begin with whatever is recorded from now on. `write` is where the hardware is in the ring.
    pub fn start(&mut self, write: usize) {
        self.next = write;
        self.gain = [0; 2];
    }

    /// Call every `TICK_US`. Measures how loud the guitar is.
    pub fn tick(&mut self, ring: &[u32], write: usize) {
        while self.measured != write {
            let sample = (ring[self.measured * RX_WORDS] & 0xffff_ff00) as i32;
            self.peak = self.peak.max(sample.saturating_abs() as u32);
            self.measured = (self.measured + 1) % RING;
        }
    }

    /// The loudest guitar sample since the last call, where 2^31 is full scale.
    pub fn take_peak(&mut self) -> u32 {
        core::mem::take(&mut self.peak)
    }

    /// Fill a packet with everything recorded since the last one. Returns its length.
    pub fn packet(&mut self, ring: &[u32], write: usize, muted: bool, out: &mut [u8; PACKET]) -> usize {
        let waiting = ahead(write, self.next);
        let frames = waiting.min(LARGEST);
        for bytes in out.as_chunks_mut::<6>().0.iter_mut().take(frames) {
            self.gain[0] = (self.gain[0] + if muted { -1 } else { 1 }).clamp(0, FADE);
            self.gain[1] = (self.gain[1] + 1).min(FADE);
            let words = &ring[self.next * RX_WORDS..][..RX_WORDS];
            for ((bytes, &word), gain) in bytes.as_chunks_mut::<3>().0.iter_mut().zip(words).zip(self.gain) {
                let sample = match gain {
                    FADE => word as i32,
                    gain => word as i32 / FADE * gain,
                };
                bytes.copy_from_slice(&sample.to_le_bytes()[1..]);
            }
            self.next = (self.next + 1) % RING;
        }
        if waiting - frames > LEFT_OVER {
            self.next = write;
        }
        frames * 6
    }

    /// Fill a packet for when the converters are not running.
    pub fn silence(&mut self, out: &mut [u8; PACKET]) -> usize {
        out[..NORMAL * 6].fill(0);
        NORMAL * 6
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

/// Moves the pad relay while the guitar is silent, so that its click is not heard.
pub struct PadSwitch {
    wanted: bool,
    relay: bool,
    phase: Phase,
}

#[derive(Clone, Copy)]
enum Phase {
    Still,
    Fading(u32),
    Settling(u32),
}

impl PadSwitch {
    pub const fn new() -> Self {
        Self {
            wanted: false,
            relay: false,
            phase: Phase::Still,
        }
    }

    pub fn request(&mut self, on: bool) {
        self.wanted = on;
    }

    /// Whether the relay should be powered, which puts the pad in.
    pub fn relay(&self) -> bool {
        self.relay
    }

    /// Whether the guitar should be silent.
    pub fn muted(&self) -> bool {
        !matches!(self.phase, Phase::Still)
    }

    /// Call every `TICK_US`.
    pub fn tick(&mut self) {
        self.phase = match self.phase {
            Phase::Still if self.wanted == self.relay => Phase::Still,
            // A packet's worth of sound is already on its way, and then the fade.
            Phase::Still => Phase::Fading(ticks(5)),
            Phase::Fading(0) => {
                self.relay = self.wanted;
                Phase::Settling(ticks(15))
            }
            Phase::Fading(n) => Phase::Fading(n - 1),
            Phase::Settling(0) if self.wanted == self.relay => Phase::Still,
            Phase::Settling(0) => Phase::Fading(0),
            Phase::Settling(n) => Phase::Settling(n - 1),
        };
    }
}

impl Default for PadSwitch {
    fn default() -> Self {
        Self::new()
    }
}
