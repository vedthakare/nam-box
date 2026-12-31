//! Turns the analog side on and off in an order that does not thump.

use crate::ticks;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pins {
    /// The analog supplies.
    pub analog: bool,
    /// BCK and LRCK. The ADC can be set up once these run.
    pub clocks: bool,
    /// The DACs are not muted.
    pub dacs: bool,
    /// The headphone amplifier.
    pub headphones: bool,
}

/// Stages from off to playing, and how long each needs before moving on, up or down.
const STAGES: [(Pins, u32); 5] = [
    (
        Pins {
            analog: false,
            clocks: false,
            dacs: false,
            headphones: false,
        },
        ticks(5),
    ),
    (
        Pins {
            analog: true,
            clocks: false,
            dacs: false,
            headphones: false,
        },
        ticks(50),
    ),
    (
        Pins {
            analog: true,
            clocks: true,
            dacs: false,
            headphones: false,
        },
        ticks(20),
    ),
    (
        Pins {
            analog: true,
            clocks: true,
            dacs: true,
            headphones: false,
        },
        ticks(20),
    ),
    (
        Pins {
            analog: true,
            clocks: true,
            dacs: true,
            headphones: true,
        },
        ticks(5),
    ),
];
const READY: usize = 2;
const PLAYING: usize = 4;

pub struct Power {
    stage: usize,
    waited: u32,
}

impl Power {
    pub const fn new() -> Self {
        // Nothing has been on yet, so there is nothing to wait for.
        Self {
            stage: 0,
            waited: u32::MAX,
        }
    }

    /// Call every `TICK_US`. `on` is whether a computer is connected and awake, and `playing`
    /// whether it is sending sound.
    pub fn tick(&mut self, on: bool, playing: bool) -> Pins {
        let goal = match (on, playing) {
            (false, _) => 0,
            (true, false) => READY,
            (true, true) => PLAYING,
        };
        self.waited = self.waited.saturating_add(1);
        if self.stage == READY && goal == READY {
            // Sound must have been arriving for a while before the outputs wake, so that a
            // program that only tries the stream does not switch them on and off.
            self.waited = 0;
        }
        if self.stage != goal && self.waited > STAGES[self.stage].1 {
            self.stage = if goal > self.stage {
                self.stage + 1
            } else {
                self.stage - 1
            };
            self.waited = 0;
        }
        STAGES[self.stage].0
    }
}

impl Default for Power {
    fn default() -> Self {
        Self::new()
    }
}
