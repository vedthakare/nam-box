//! The five endless knobs, read through the port expander.

/// Swap if knobs turn the wrong way on the real board.
const CLOCKWISE: i8 = 1;

#[derive(Clone, Copy)]
struct Encoder {
    /// Which quarter of a cycle the contacts are in. Even quarters are detents.
    quarter: Option<u8>,
    moved: i8,
    way: i8,
}

impl Encoder {
    /// Returns clicks, clockwise if positive.
    fn update(&mut self, a_open: bool, b_open: bool) -> i8 {
        let quarter = match (a_open, b_open) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        };
        let Some(was) = self.quarter.replace(quarter) else {
            return 0;
        };
        match (quarter + 4 - was) % 4 {
            1 => (self.way, self.moved) = (1, self.moved + 1),
            3 => (self.way, self.moved) = (-1, self.moved - 1),
            // Missed a quarter: it is most likely still turning the same way.
            2 => self.moved += 2 * self.way,
            _ => return 0,
        }
        if quarter % 2 != 0 {
            return 0;
        }
        core::mem::take(&mut self.moved) / 2 * CLOCKWISE
    }
}

pub struct Knobs {
    encoders: [Encoder; 5],
    port: u16,
}

impl Knobs {
    pub const fn new() -> Self {
        Self {
            encoders: [Encoder {
                quarter: None,
                moved: 0,
                way: 0,
            }; 5],
            port: 0xffff,
        }
    }

    /// Takes the expander's 16 inputs, three for each knob: A, B and push. Closed reads 0.
    /// Returns the clicks each knob has turned.
    pub fn update(&mut self, port: u16) -> [i8; 5] {
        self.port = port;
        let mut n = 0;
        self.encoders.each_mut().map(|encoder| {
            let bits = port >> n;
            n += 3;
            encoder.update(bits & 1 != 0, bits & 2 != 0)
        })
    }

    pub fn pushed(&self) -> [bool; 5] {
        core::array::from_fn(|n| self.port >> (3 * n + 2) & 1 == 0)
    }
}

impl Default for Knobs {
    fn default() -> Self {
        Self::new()
    }
}
