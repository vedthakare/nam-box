//! Plays a guitar through the signal chain in `rig/`, live, and lets a phone control it.
//!
//! One thread makes the sound ([`player`], fed by [`sound`]) and never waits for the others.
//! [`control`] owns the settings: phones ([`server`]) and knobs ([`midi`]) ask it for
//! changes, and it tells the sound thread and every phone.

pub mod bluetooth;
pub mod control;
pub mod midi;
pub mod outputs;
pub mod player;
pub mod saved;
pub mod server;
pub mod sound;

/// Everything runs at this rate, in Hz.
pub const RATE: u32 = 48_000;
