//! Second-order filters, from the Audio EQ Cookbook.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

pub enum Shape {
    LowPass,
    HighPass,
    LowShelf(f32),
    HighShelf(f32),
    /// Gain in dB and Q.
    Peak(f32, f64),
}

impl Biquad {
    /// Change the response and keep the sound in flight.
    pub fn set(&mut self, shape: Shape, hz: f32, sample_rate: f32) {
        let w = 2.0 * PI * (f64::from(hz) / f64::from(sample_rate)).min(0.49);
        let (sin, cos) = w.sin_cos();
        let slope = sin * FRAC_1_SQRT_2; // sin / 2Q with Q = 1/sqrt(2)
        let amp = |db: f32| 10f64.powf(f64::from(db) / 40.0);
        let shelf = |g: f64, c: f64| {
            let (up, down, k) = (g + 1.0, g - 1.0, 2.0 * g.sqrt() * slope);
            (
                [
                    g * (up - down * c + k),
                    2.0 * g * (down - up * c),
                    g * (up - down * c - k),
                ],
                [up + down * c + k, -2.0 * (down + up * c), up + down * c - k],
            )
        };
        let (b, a) = match shape {
            Shape::LowPass => (
                [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
                [1.0 + slope, -2.0 * cos, 1.0 - slope],
            ),
            Shape::HighPass => (
                [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
                [1.0 + slope, -2.0 * cos, 1.0 - slope],
            ),
            Shape::LowShelf(db) => shelf(amp(db), cos),
            Shape::HighShelf(db) => {
                // A low shelf mirrored in frequency.
                let (b, a) = shelf(amp(db), -cos);
                ([b[0], -b[1], b[2]], [a[0], -a[1], a[2]])
            }
            Shape::Peak(db, q) => {
                let (g, alpha) = (amp(db), sin / (2.0 * q));
                (
                    [1.0 + alpha * g, -2.0 * cos, 1.0 - alpha * g],
                    [1.0 + alpha / g, -2.0 * cos, 1.0 - alpha / g],
                )
            }
        };
        self.b = b.map(|v| v / a[0]);
        self.a = [a[1] / a[0], a[2] / a[0]];
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let x = f64::from(x);
        let y = self.b[0] * x + self.z[0];
        self.z[0] = settle(self.b[1] * x - self.a[0] * y + self.z[1]);
        self.z[1] = settle(self.b[2] * x - self.a[1] * y);
        y as f32
    }

    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }
}

/// Drop values too small to hear, which are slow to compute with.
fn settle(x: f64) -> f64 {
    if x.abs() < 1e-18 {
        0.0
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gain in dB at `hz`.
    fn gain(shape: Shape, corner: f32, hz: f32) -> f32 {
        let mut f = Biquad::default();
        f.set(shape, corner, 48_000.0);
        let mut energy = 0.0;
        for i in 0..48_000 {
            let y = f.run((2.0 * std::f32::consts::PI * hz * (i % 48_000) as f32 / 48_000.0).sin());
            if i >= 24_000 {
                energy += y * y;
            }
        }
        10.0 * (energy / 12_000.0).log10()
    }

    #[test]
    fn shapes_have_the_gain_they_promise() {
        for (got, want) in [
            (gain(Shape::LowShelf(9.0), 200.0, 20.0), 9.0),
            (gain(Shape::LowShelf(9.0), 200.0, 5000.0), 0.0),
            (gain(Shape::HighShelf(-9.0), 2000.0, 20.0), 0.0),
            (gain(Shape::HighShelf(-9.0), 2000.0, 18_000.0), -9.0),
            (gain(Shape::Peak(6.0, 0.8), 800.0, 800.0), 6.0),
            (gain(Shape::LowPass, 1000.0, 1000.0), -3.0),
            (gain(Shape::HighPass, 1000.0, 1000.0), -3.0),
        ] {
            assert!((got - want).abs() < 0.3, "{got} dB, wanted {want} dB");
        }
    }
}
