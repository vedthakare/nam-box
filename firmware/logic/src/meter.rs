//! The level bar: how close the guitar is to clipping the input.

/// Nine green, three amber and one red.
pub const LIGHTS: usize = 13;

/// Peak level that lights each one, where 2^31 is full scale.
const STEPS: [u32; LIGHTS] = [
    12_076_188,    // -45 dB
    21_474_836,    // -40 dB
    38_188_260,    // -35 dB
    67_909_396,    // -30 dB
    107_629_139,   // -26 dB
    170_580_690,   // -22 dB
    270_352_174,   // -18 dB
    381_882_595,   // -15 dB
    539_423_504,   // -12 dB
    761_955_951,   // -9 dB
    1_076_291_389, // -6 dB
    1_520_301_996, // -3 dB
    2_027_355_295, // -0.5 dB
];

const RED: u16 = 1 << (LIGHTS - 1);
const RED_HOLD_MS: u32 = 1000;

pub struct Meter {
    level: u32,
    red_ms: u32,
}

impl Meter {
    pub const fn new() -> Self {
        Self { level: 0, red_ms: 0 }
    }

    /// Takes the loudest sample of the last `ms` milliseconds. Returns a bit for each light.
    pub fn update(&mut self, peak: u32, ms: u32) -> u16 {
        // Falls about 24 dB a second.
        let fallen = self.level - (self.level / 362 * ms).min(self.level);
        self.level = peak.max(fallen);
        let count = STEPS.iter().take_while(|&&step| self.level >= step).count();
        let lit = (1 << count) - 1;
        self.red_ms = match lit & RED {
            0 => self.red_ms.saturating_sub(ms),
            _ => RED_HOLD_MS,
        };
        if self.red_ms > 0 {
            lit | RED
        } else {
            lit
        }
    }
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}
