//! Everything the audio board's firmware decides, with no hardware in it, so that it can be
//! tested on any computer. The `board` crate connects this to the pins.
#![no_std]

pub mod capture;
pub mod codec;
pub mod i2s;
pub mod jacks;
pub mod knobs;
pub mod meter;
pub mod midi;
pub mod playback;
pub mod power;
pub mod sound;
pub mod usb;

/// Samples per second, on every channel.
pub const RATE: u32 = 48_000;

/// Frames in the ring buffers that sit between USB and the converters. A power of two, because
/// the hardware wraps its own address.
pub const RING: usize = 256;

/// How often `tick` functions are called.
pub const TICK_US: u32 = 250;

/// Turn milliseconds into ticks.
pub const fn ticks(ms: u32) -> u32 {
    ms * 1000 / TICK_US
}

/// How many frames `to` is ahead of `from` in a ring.
pub(crate) fn ahead(to: usize, from: usize) -> usize {
    to.wrapping_sub(from) % RING
}
