//! From USB packets to the ring that the DACs read. The hardware never stops reading, so this
//! must always stay ahead of it.

use crate::i2s::{pack, Layout, TX_WORDS};
use crate::{ahead, RATE, RING};

pub const WORDS: usize = TX_WORDS;

/// Frames still to be played when a packet arrives, once settled: 0.83 ms. The computer may be a
/// quarter of a millisecond late without a gap.
pub const TARGET: usize = 40;

/// With fewer frames left than this, the sound may run out before the next `tick`.
pub const GUARD: usize = 20;

/// More than this waiting means the computer is ignoring the feedback.
const TOO_MANY: usize = TARGET + 96;

/// Frames taken to fade in or out.
const FADE: i32 = 64;

/// The most frames in one packet worth playing.
const LARGEST: usize = 64;

/// The nominal rate as frames for each 1 ms USB frame, with 14 fractional bits.
const NOMINAL: i32 = (RATE as i32 / 1000) << 14;

pub struct Playback {
    /// Where the next frame goes.
    written: usize,
    last: [i32; 6],
    gain: i32,
    /// Packets are arriving.
    flowing: bool,
    /// The computer has the stream open.
    open: bool,
    /// How short of `TARGET` the lead has been, smoothed, in 1/256 frames.
    short: i32,
    gaps: u32,
}

impl Playback {
    pub const fn new() -> Self {
        Self {
            written: 0,
            last: [0; 6],
            gain: 0,
            flowing: false,
            open: false,
            short: 0,
            gaps: 0,
        }
    }

    /// The computer opened the stream.
    pub fn start(&mut self) {
        self.open = true;
        self.short = 0;
    }

    /// The computer closed the stream, so running dry is no fault.
    pub fn stop(&mut self) {
        self.open = false;
    }

    /// How many frames are waiting to be played. `read` is where the hardware is in the ring.
    pub fn lead(&self, read: usize) -> usize {
        match ahead(self.written, read) {
            // The hardware has overtaken.
            lead if lead > RING - 64 => 0,
            lead => lead,
        }
    }

    /// How many times the sound has been interrupted.
    pub fn gaps(&self) -> u32 {
        self.gaps
    }

    /// Tell the computer how many frames to send each millisecond, to keep `TARGET` waiting.
    pub fn feedback(&self) -> [u8; 3] {
        // One frame short asks for 1/128 frame more each millisecond.
        let rate = NOMINAL + (self.short / 2).clamp(-(1 << 13), 1 << 13);
        let [a, b, c, _] = rate.to_le_bytes();
        [a, b, c]
    }

    /// Call every `TICK_US`. Covers for a computer that stops sending.
    pub fn tick(&mut self, ring: &mut [u32], read: usize) {
        let mut lead = self.catch_up(read);
        if lead >= GUARD {
            return;
        }
        if self.flowing {
            self.flowing = false;
            self.gaps += u32::from(self.open);
        }
        while lead < GUARD + 8 {
            self.fade_out(ring);
            lead += 1;
        }
    }

    /// Play a packet of 24-bit samples.
    pub fn packet(&mut self, ring: &mut [u32], read: usize, bytes: &[u8], layout: Layout) {
        let mut lead = self.catch_up(read);
        if !self.flowing {
            while lead < TARGET {
                self.fade_out(ring);
                lead += 1;
            }
            self.flowing = true;
            self.short = 0;
        }
        self.short += ((TARGET as i32 - lead as i32) * 256 - self.short) / 16;
        if lead > TOO_MANY {
            self.gaps += 1;
            self.gain = 0;
            return;
        }
        for frame in bytes.chunks_exact(layout.channels() * 3).take(LARGEST) {
            self.last = layout.frame(frame);
            self.gain = (self.gain + 1).min(FADE);
            self.put(ring);
        }
    }

    fn catch_up(&mut self, read: usize) -> usize {
        let lead = self.lead(read);
        if lead == 0 {
            self.written = read;
        }
        lead
    }

    /// Hold the last sample while it fades away.
    fn fade_out(&mut self, ring: &mut [u32]) {
        self.gain = (self.gain - 1).max(0);
        self.put(ring);
    }

    #[inline]
    fn put(&mut self, ring: &mut [u32]) {
        let frame = match self.gain {
            FADE => self.last,
            gain => self.last.map(|x| x / FADE * gain),
        };
        ring[self.written * WORDS..][..WORDS].copy_from_slice(&pack(&frame));
        self.written = (self.written + 1) % RING;
    }
}

impl Default for Playback {
    fn default() -> Self {
        Self::new()
    }
}
