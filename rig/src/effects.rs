//! The sound of each stage.

use crate::filter::{Biquad, Shape};
use crate::spec::{Kind, MAX_PARAMS};
use amp_engine::AmpEngine;

pub trait Effect: Send {
    /// Process one short chunk with these control values.
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]);
    fn reset(&mut self);
    /// How much the last loud moment was squashed, in dB.
    fn squash(&self) -> f32 {
        0.0
    }
    fn set_amp(&mut self, amp: AmpUnit) -> Option<AmpUnit> {
        Some(amp)
    }
    fn set_size(&mut self, _size: f32) -> bool {
        false
    }
    fn set_ir(&mut self, ir: Vec<f32>) -> Option<Vec<f32>> {
        Some(ir)
    }
}

pub fn build(kind: Kind, rate: f32) -> Box<dyn Effect> {
    match kind {
        Kind::Input | Kind::Boost => Box::new(Volume(Gain::default())),
        Kind::Output => Box::new(Output::new(rate)),
        Kind::Gate => Box::new(Gate::new(rate)),
        Kind::Drive => Box::new(Clipper::new(rate, false)),
        Kind::Fuzz => Box::new(Clipper::new(rate, true)),
        Kind::Amp => Box::new(Amp::new(rate)),
        Kind::Cab => Box::new(Cab::new(rate)),
        Kind::Tone => Box::new(Tone::new(rate)),
        Kind::Echo => Box::new(Echo::new(rate)),
        Kind::Room => Box::new(Room::new(rate)),
    }
}

fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn to_db(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

fn peak(block: &[f32]) -> f32 {
    block.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// The share of a value left after one sample when it fades over `ms`.
fn fade(ms: f32, rate: f32) -> f32 {
    (-1.0 / (ms * 0.001 * rate)).exp()
}

/// Gain that slides to a new value across a block. Starts on its first value.
#[derive(Default)]
struct Gain(Option<f32>);

impl Gain {
    fn run(&mut self, block: &mut [f32], db: f32) {
        let to = from_db(db);
        let from = self.0.replace(to).unwrap_or(to);
        let step = (to - from) / block.len() as f32;
        for (i, sample) in block.iter_mut().enumerate() {
            *sample *= from + step * (i + 1) as f32;
        }
    }
}

struct Volume(Gain);

impl Effect for Volume {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        self.0.run(block, p[0]);
    }
    fn reset(&mut self) {
        self.0 = Gain::default();
    }
}

/// Volume, then a limiter so that no setting can send more than full scale.
struct Output {
    gain: Gain,
    held: f32,
    release: f32,
}

impl Output {
    fn new(rate: f32) -> Self {
        Self {
            gain: Gain::default(),
            held: 1.0,
            release: 1.0 - fade(120.0, rate),
        }
    }
}

impl Effect for Output {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        const CEILING: f32 = 0.95;
        self.gain.run(block, p[0]);
        for sample in block {
            self.held += (1.0 - self.held) * self.release;
            if sample.abs() * self.held > CEILING {
                self.held = CEILING / sample.abs();
            }
            *sample *= self.held;
        }
    }
    fn reset(&mut self) {
        self.gain = Gain::default();
        self.held = 1.0;
    }
    fn squash(&self) -> f32 {
        -to_db(self.held)
    }
}

struct Gate {
    rate: f32,
    level: f32,
    open: f32,
}

impl Gate {
    fn new(rate: f32) -> Self {
        Self {
            rate,
            level: 0.0,
            open: 1.0,
        }
    }
}

impl Effect for Gate {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        // Closing needs 6 dB less than opening, so a held note does not chatter.
        let (open_at, close_at) = (from_db(p[0]), from_db(p[0] - 6.0));
        let (follow, attack) = (fade(15.0, self.rate), fade(1.0, self.rate));
        let release = fade(p[1], self.rate);
        for sample in block {
            self.level = sample.abs().max(self.level * follow);
            if self.level > open_at {
                self.open = 1.0 - (1.0 - self.open) * attack;
            } else if self.level < close_at {
                self.open *= release;
            }
            *sample *= self.open;
        }
    }
    fn reset(&mut self) {
        self.level = 0.0;
        self.open = 1.0;
    }
}

/// Overdrive or fuzz. Clips the average curve between samples instead of each sample,
/// which keeps harsh aliasing down without oversampling.
struct Clipper {
    rate: f32,
    fuzz: bool,
    gain: Gain,
    level: Gain,
    before: Biquad,
    tone: Biquad,
    after: Biquad,
    last: f64,
    squash: f32,
}

impl Clipper {
    fn new(rate: f32, fuzz: bool) -> Self {
        let (mut before, mut after) = (Biquad::default(), Biquad::default());
        // Overdrive thins the lows before clipping so that chords stay clear.
        before.set(Shape::HighPass, if fuzz { 60.0 } else { 220.0 }, rate);
        after.set(Shape::HighPass, 30.0, rate);
        Self {
            rate,
            fuzz,
            gain: Gain::default(),
            level: Gain::default(),
            before,
            tone: Biquad::default(),
            after,
            last: 0.0,
            squash: 0.0,
        }
    }

    fn curve(&self, x: f64) -> f64 {
        if self.fuzz {
            x.clamp(-1.0, 1.0)
        } else {
            x.tanh()
        }
    }

    /// The integral of `curve`.
    fn area(&self, x: f64) -> f64 {
        let x = x.abs();
        if !self.fuzz {
            x + (-2.0 * x).exp().ln_1p() - std::f64::consts::LN_2
        } else if x < 1.0 {
            x * x / 2.0
        } else {
            x - 0.5
        }
    }
}

impl Effect for Clipper {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        const OUT: f32 = 0.35;
        for sample in block.iter_mut() {
            *sample = self.before.run(*sample);
        }
        self.gain.run(block, p[0]);
        let pushed = peak(block);
        for sample in block.iter_mut() {
            // Uneven clipping adds the even harmonics of a real pedal.
            let x = f64::from(*sample) + if self.fuzz { 0.15 } else { 0.08 };
            let step = x - self.last;
            let y = if step.abs() < 1e-4 {
                self.curve((x + self.last) / 2.0)
            } else {
                (self.area(x) - self.area(self.last)) / step
            };
            self.last = x;
            *sample = y as f32;
        }
        let now = if pushed > 1.0 { to_db(pushed) } else { 0.0 };
        self.squash = now.max(self.squash * fade(150.0, self.rate / block.len() as f32));
        let hz = 700.0 * 2f32.powf(p[1] * 0.4);
        self.tone.set(Shape::LowPass, hz, self.rate);
        for sample in block.iter_mut() {
            *sample = self.after.run(self.tone.run(*sample)) * OUT;
        }
        self.level.run(block, p[2]);
    }
    fn reset(&mut self) {
        self.gain = Gain::default();
        self.level = Gain::default();
        self.before.reset();
        self.tone.reset();
        self.after.reset();
        self.last = 0.0;
        self.squash = 0.0;
    }
    fn squash(&self) -> f32 {
        self.squash
    }
}

/// Test levels for measuring a capture, in dB below full scale.
const PROBE: [f32; 8] = [-54.0, -44.0, -34.0, -26.0, -18.0, -10.0, -2.0, 8.0];

/// Loudness in dB for files that do not state it: how loudly five octaves of A, played
/// together, come out. Played as a guitar would, and again as a drive pedal would, because
/// an amp that stays clean gets much louder behind a pedal.
fn measure_loudness(engine: &mut dyn AmpEngine, rate: f32) -> f32 {
    let mut play = |level_db: f32| {
        engine.reset();
        let mut chord: Vec<f32> = (0..6144)
            .map(|i| {
                let turn = std::f32::consts::TAU * i as f32 / rate;
                let notes = [110.0, 220.0, 440.0, 880.0, 1760.0].map(|hz| (turn * hz).sin());
                notes.iter().sum::<f32>() * from_db(level_db)
            })
            .collect();
        engine.process(&mut chord);
        let tail = &chord[2048..];
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        let power = tail.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / tail.len() as f32;
        10.0 * power.max(1e-12).log10()
    };
    let loudness = play(-31.0).max(play(-16.0) - 8.0);
    engine.reset();
    loudness
}

/// A capture made ready to play: levelled, and measured for how it squashes.
pub struct AmpUnit {
    engine: Box<dyn AmpEngine>,
    makeup_db: f32,
    squash: [f32; PROBE.len()],
}

impl AmpUnit {
    /// Slow: runs a third of a second of test tone through the capture.
    pub fn new(mut engine: Box<dyn AmpEngine>) -> Self {
        let rate = engine.sample_rate() as f32;
        let gains = PROBE.map(|db| {
            engine.reset();
            let mut tone: Vec<f32> = (0..2048)
                .map(|i| (std::f32::consts::TAU * 220.0 * i as f32 / rate).sin() * from_db(db))
                .collect();
            engine.process(&mut tone);
            let tail = &tone[1024..];
            let mean = tail.iter().sum::<f32>() / tail.len() as f32;
            let power = tail.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / tail.len() as f32;
            10.0 * power.max(1e-12).log10() - db
        });
        engine.reset();
        let loudness = engine
            .loudness()
            .unwrap_or_else(|| measure_loudness(engine.as_mut(), rate));
        let clean = gains[..4].iter().copied().fold(f32::MIN, f32::max);
        Self {
            // Aim every capture at the same loudness.
            makeup_db: (-18.0 - loudness).clamp(-24.0, 24.0),
            squash: gains.map(|g| (clean - g).max(0.0)),
            engine,
        }
    }

    /// The rate the audio must have, in Hz.
    pub fn sample_rate(&self) -> f64 {
        self.engine.sample_rate()
    }

    fn squash_at(&self, db: f32) -> f32 {
        let above = PROBE.iter().position(|&p| p > db).unwrap_or(PROBE.len());
        if above == 0 {
            return 0.0;
        }
        if above == PROBE.len() {
            return self.squash[above - 1] + db - PROBE[above - 1];
        }
        let t = (db - PROBE[above - 1]) / (PROBE[above] - PROBE[above - 1]);
        self.squash[above - 1] + t * (self.squash[above] - self.squash[above - 1])
    }
}

struct Amp {
    rate: f32,
    unit: Option<AmpUnit>,
    gain: Gain,
    level: Gain,
    bands: [Biquad; 3],
    pushed: f32,
}

impl Amp {
    fn new(rate: f32) -> Self {
        Self {
            rate,
            unit: None,
            gain: Gain::default(),
            level: Gain::default(),
            bands: Default::default(),
            pushed: 0.0,
        }
    }
}

impl Effect for Amp {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        self.gain.run(block, p[0]);
        self.pushed = peak(block).max(self.pushed * fade(150.0, self.rate / block.len() as f32));
        let mut makeup = 0.0;
        if let Some(unit) = &mut self.unit {
            unit.engine.process(block);
            makeup = unit.makeup_db;
        }
        let [bass, middle, treble] = &mut self.bands;
        bass.set(Shape::LowShelf(p[1]), 150.0, self.rate);
        middle.set(Shape::Peak(p[2], 0.7), 650.0, self.rate);
        treble.set(Shape::HighShelf(p[3]), 2500.0, self.rate);
        for sample in block.iter_mut() {
            *sample = treble.run(middle.run(bass.run(*sample)));
        }
        self.level.run(block, p[4] + makeup);
    }
    fn reset(&mut self) {
        if let Some(unit) = &mut self.unit {
            unit.engine.reset();
        }
        self.gain = Gain::default();
        self.level = Gain::default();
        self.bands.iter_mut().for_each(Biquad::reset);
        self.pushed = 0.0;
    }
    fn squash(&self) -> f32 {
        let db = to_db(self.pushed);
        self.unit.as_ref().map_or(0.0, |unit| unit.squash_at(db))
    }
    fn set_amp(&mut self, amp: AmpUnit) -> Option<AmpUnit> {
        self.unit.replace(amp)
    }
    fn set_size(&mut self, size: f32) -> bool {
        self.unit
            .as_mut()
            .is_some_and(|unit| unit.engine.set_size(size))
    }
}

const IR_LEN: usize = 2048;

pub fn impulse_response(samples: &[f32]) -> Vec<f32> {
    let mut ir: Vec<f32> = samples.iter().copied().take(IR_LEN).collect();
    ir.resize(IR_LEN, 0.0);
    for (i, sample) in ir.iter_mut().enumerate() {
        if !sample.is_finite() {
            *sample = 0.0;
        }
        // Fade the cut end so it does not ring.
        *sample *= ((IR_LEN - i) as f32 / 256.0).min(1.0);
    }
    let energy = ir.iter().map(|s| s * s).sum::<f32>().sqrt();
    if energy > 0.0 {
        ir.iter_mut().for_each(|s| *s /= energy);
    }
    ir.reverse(); // stored newest-last, to line up with the history buffer
    ir
}

/// A generic 4x12 made of filters, or a recorded cabinet.
struct Cab {
    rate: f32,
    ir: Vec<f32>,
    /// The last `IR_LEN` inputs, written twice so that any window of it is contiguous.
    history: Vec<f32>,
    at: usize,
    body: [Biquad; 3],
    cut: [Biquad; 3],
}

impl Cab {
    fn new(rate: f32) -> Self {
        let mut body = [Biquad::default(); 3];
        body[0].set(Shape::Peak(4.0, 1.2), 115.0, rate);
        body[1].set(Shape::Peak(-5.0, 0.8), 450.0, rate);
        body[2].set(Shape::Peak(5.0, 1.1), 2800.0, rate);
        Self {
            rate,
            ir: Vec::new(),
            history: vec![0.0; IR_LEN * 2],
            at: 0,
            body,
            cut: Default::default(),
        }
    }
}

/// Sum of products, in lanes the compiler can turn into vector instructions.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            lanes[i] += a[i] * b[i];
        }
    }
    lanes.iter().sum()
}

impl Effect for Cab {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        self.cut[0].set(Shape::LowPass, p[0], self.rate);
        self.cut[1].set(Shape::LowPass, p[0] * 1.15, self.rate);
        self.cut[2].set(Shape::HighPass, p[1], self.rate);
        for sample in block {
            let mut x = *sample;
            if self.ir.is_empty() {
                for filter in &mut self.body {
                    x = filter.run(x);
                }
            } else {
                self.history[self.at] = x;
                self.history[self.at + IR_LEN] = x;
                self.at = (self.at + 1) % IR_LEN;
                x = dot(&self.history[self.at..self.at + IR_LEN], &self.ir);
            }
            for filter in &mut self.cut {
                x = filter.run(x);
            }
            *sample = x;
        }
    }
    fn reset(&mut self) {
        self.history.fill(0.0);
        self.body.iter_mut().for_each(Biquad::reset);
        self.cut.iter_mut().for_each(Biquad::reset);
    }
    fn set_ir(&mut self, ir: Vec<f32>) -> Option<Vec<f32>> {
        if !ir.is_empty() && ir.len() != IR_LEN {
            return Some(ir);
        }
        Some(std::mem::replace(&mut self.ir, ir))
    }
}

struct Tone {
    rate: f32,
    bands: [Biquad; 3],
}

impl Tone {
    fn new(rate: f32) -> Self {
        Self {
            rate,
            bands: Default::default(),
        }
    }
}

impl Effect for Tone {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        self.bands[0].set(Shape::Peak(p[0], 0.9), p[1], self.rate);
        self.bands[1].set(Shape::LowShelf(p[2]), 140.0, self.rate);
        self.bands[2].set(Shape::HighShelf(p[3]), 3200.0, self.rate);
        for sample in block {
            for band in &mut self.bands {
                *sample = band.run(*sample);
            }
        }
    }
    fn reset(&mut self) {
        self.bands.iter_mut().for_each(Biquad::reset);
    }
}

struct Echo {
    rate: f32,
    line: Vec<f32>,
    at: usize,
    /// Current delay in samples. It glides, which bends the pitch like tape.
    delay: Option<f32>,
    dark: Biquad,
}

impl Echo {
    fn new(rate: f32) -> Self {
        let mut dark = Biquad::default();
        dark.set(Shape::LowPass, 3800.0, rate);
        Self {
            rate,
            line: vec![0.0; (rate * 1.3) as usize],
            at: 0,
            delay: None,
            dark,
        }
    }
}

impl Effect for Echo {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        let len = self.line.len();
        let goal = (p[1] * 0.001 * self.rate).clamp(1.0, (len - 2) as f32);
        let mut delay = self.delay.unwrap_or(goal);
        for sample in block {
            delay += (goal - delay) * 0.0004;
            let back = delay as usize;
            let part = delay - back as f32;
            let read = |back: usize| self.line[(self.at + len - back) % len];
            let old = read(back) * (1.0 - part) + read(back + 1) * part;
            // tanh keeps long repeats from ever running away.
            self.line[self.at] = (*sample + self.dark.run(old) * p[2] * 0.01).tanh();
            self.at = (self.at + 1) % len;
            *sample += old * p[0] * 0.01;
        }
        self.delay = Some(delay);
    }
    fn reset(&mut self) {
        self.line.fill(0.0);
        self.delay = None;
        self.dark.reset();
    }
}

/// Eight delay lines that feed each other through a matrix that keeps energy constant.
struct Room {
    lines: [Vec<f32>; 8],
    at: usize,
    soft: [f32; 8],
}

impl Room {
    fn new(rate: f32) -> Self {
        // Lengths with no common factor, so echoes do not pile up on one pitch.
        let lines = [1123, 1327, 1559, 1811, 2039, 2311, 2621, 2969]
            .map(|len| vec![0.0; (len as f32 * rate / 48_000.0) as usize]);
        Self {
            lines,
            at: 0,
            soft: [0.0; 8],
        }
    }
}

impl Effect for Room {
    fn process(&mut self, block: &mut [f32], p: &[f32; MAX_PARAMS]) {
        let keep = 0.70 + 0.027 * p[1];
        for sample in block {
            let mut out = [0.0; 8];
            for (i, line) in self.lines.iter().enumerate() {
                self.soft[i] += (line[self.at % line.len()] - self.soft[i]) * 0.45;
                out[i] = self.soft[i];
            }
            let mean = out.iter().sum::<f32>() / 4.0;
            for (i, line) in self.lines.iter_mut().enumerate() {
                let fed = *sample * 0.35 + (out[i] - mean) * keep;
                let len = line.len();
                line[self.at % len] = if fed.abs() < 1e-15 { 0.0 } else { fed };
            }
            self.at = self.at.wrapping_add(1);
            let wet: f32 = (0..8)
                .map(|i| if i % 2 == 0 { out[i] } else { -out[i] })
                .sum();
            let mix = p[0] * 0.01;
            *sample = *sample * (1.0 - mix * 0.5) + wet * mix;
        }
    }
    fn reset(&mut self) {
        self.lines.iter_mut().for_each(|line| line.fill(0.0));
        self.soft = [0.0; 8];
    }
}
