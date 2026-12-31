//! The signal chain between the guitar and the speaker.
//!
//! A [`Rig`] runs a list of [`Stage`]s in order. The first is always the guitar input and
//! the last is always the output; anything may go between them. Changing a control,
//! processing audio, and inserting, moving or removing a ready-made stage are safe on the
//! audio thread. Building a [`Stage`], an [`AmpUnit`] or an impulse response is not: do that on
//! another thread and hand over the result.

mod effects;
mod filter;
pub mod spec;

pub use effects::AmpUnit;
use effects::Effect;
pub use spec::Kind;
use spec::MAX_PARAMS;

/// Controls glide in steps of this many samples, so nothing clicks.
const CHUNK: usize = 32;
/// Samples of history kept after every stage for the display.
pub const TAP: usize = 8192;
/// Most stages a rig can hold, ends included.
pub const MAX_STAGES: usize = 16;

/// One link in the chain.
pub struct Stage {
    id: u32,
    kind: Kind,
    on: bool,
    /// Where each control is heading, and where it is now.
    target: [f32; MAX_PARAMS],
    now: [f32; MAX_PARAMS],
    /// 1.0 when the effect is fully heard, 0.0 when bypassed.
    mix: f32,
    effect: Box<dyn Effect>,
    tap: Box<[f32]>,
}

impl Stage {
    /// Build a stage with its default settings. `id` is chosen by the caller.
    pub fn new(id: u32, kind: Kind, sample_rate: f32) -> Self {
        let mut target = [0.0; MAX_PARAMS];
        for (value, param) in target.iter_mut().zip(kind.params()) {
            *value = param.default;
        }
        Self {
            id,
            kind,
            on: true,
            target,
            now: target,
            mix: 1.0,
            effect: effects::build(kind, sample_rate),
            tap: vec![0.0; TAP].into(),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Move a control. Values outside its range are held at the nearest end.
    pub fn set(&mut self, param: usize, value: f32) {
        if let (Some(p), false) = (self.kind.params().get(param), value.is_nan()) {
            self.target[param] = value.clamp(p.min, p.max);
        }
    }

    /// Jump to the target settings and forget all sound so far.
    fn settle(&mut self) {
        self.now = self.target;
        self.mix = if self.on { 1.0 } else { 0.0 };
        self.effect.reset();
        self.tap.fill(0.0);
    }

    fn process(&mut self, block: &mut [f32], write: usize) {
        let goal = if self.on { 1.0 } else { 0.0 };
        if self.mix != goal || self.on {
            let mut dry = [0.0; CHUNK];
            let dry = &mut dry[..block.len()];
            dry.copy_from_slice(block);
            for (now, target) in self.now.iter_mut().zip(self.target) {
                *now += (target - *now) * 0.12;
            }
            self.effect.process(block, &self.now);
            let from = self.mix;
            self.mix += (goal - from).clamp(-0.1, 0.1);
            if from != 1.0 || self.mix != 1.0 {
                let step = (self.mix - from) / block.len() as f32;
                for (i, (wet, dry)) in block.iter_mut().zip(dry).enumerate() {
                    *wet = *dry + (*wet - *dry) * (from + step * i as f32);
                }
            }
        }
        for (i, &sample) in block.iter().enumerate() {
            self.tap[(write + i) % TAP] = sample;
        }
    }
}

/// A whole signal chain.
pub struct Rig {
    sample_rate: f32,
    stages: Vec<Stage>,
    write: usize,
}

impl Rig {
    /// Just an input and an output, with ids 0 and 1.
    pub fn new(sample_rate: f32) -> Self {
        let mut stages = Vec::with_capacity(MAX_STAGES);
        stages.push(Stage::new(0, Kind::Input, sample_rate));
        stages.push(Stage::new(1, Kind::Output, sample_rate));
        Self {
            sample_rate,
            stages,
            write: 0,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn len(&self) -> usize {
        self.stages.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    fn position(&self, id: u32) -> Option<usize> {
        self.stages.iter().position(|s| s.id == id)
    }

    pub fn stage(&mut self, id: u32) -> Option<&mut Stage> {
        self.stages.iter_mut().find(|s| s.id == id)
    }

    /// Put `stage` at `index`, counting the input as 0. It always lands between the ends.
    /// Gives the stage back if the rig is full, its id is taken, or it is an end.
    pub fn insert(&mut self, index: usize, stage: Stage) -> Result<(), Stage> {
        if self.stages.len() == MAX_STAGES
            || self.position(stage.id).is_some()
            || stage.kind.is_end()
        {
            return Err(stage);
        }
        self.stages
            .insert(index.clamp(1, self.stages.len() - 1), stage);
        Ok(())
    }

    /// Take a stage out. The ends cannot be removed. Drop the result off the audio thread.
    pub fn remove(&mut self, id: u32) -> Option<Stage> {
        let at = self.position(id)?;
        (!self.stages[at].kind.is_end()).then(|| self.stages.remove(at))
    }

    /// Move a stage so that it ends up at `index`.
    pub fn move_to(&mut self, id: u32, index: usize) -> bool {
        let Some(from) = self.position(id) else {
            return false;
        };
        if self.stages[from].kind.is_end() {
            return false;
        }
        let to = index.clamp(1, self.stages.len() - 2);
        if from < to {
            self.stages[from..=to].rotate_left(1);
        } else {
            self.stages[to..=from].rotate_right(1);
        }
        true
    }

    pub fn set(&mut self, id: u32, param: usize, value: f32) {
        if let Some(stage) = self.stage(id) {
            stage.set(param, value);
        }
    }

    /// Bypass a stage, or bring it back. The ends are always on.
    pub fn set_on(&mut self, id: u32, on: bool) {
        if let Some(stage) = self.stage(id) {
            stage.on = on || stage.kind.is_end();
        }
    }

    /// Give an amp stage a capture. Returns the old one, to drop off the audio thread;
    /// if the stage is not an amp, gives `amp` back.
    pub fn set_amp(&mut self, id: u32, amp: AmpUnit) -> Option<AmpUnit> {
        match self.stage(id) {
            Some(stage) => stage.effect.set_amp(amp),
            None => Some(amp),
        }
    }

    /// Pick the size of a multi-size capture. See [`amp_engine::AmpEngine::set_size`].
    pub fn set_amp_size(&mut self, id: u32, size: f32) -> bool {
        self.stage(id).is_some_and(|s| s.effect.set_size(size))
    }

    /// Give a cabinet stage an impulse response made with [`impulse_response`], or an empty
    /// one to return to the built-in cabinet. Returns the old one.
    pub fn set_ir(&mut self, id: u32, ir: Vec<f32>) -> Option<Vec<f32>> {
        match self.stage(id) {
            Some(stage) => stage.effect.set_ir(ir),
            None => Some(ir),
        }
    }

    /// Jump to the current settings and silence every echo.
    pub fn reset(&mut self) {
        self.stages.iter_mut().for_each(Stage::settle);
        self.write = 0;
    }

    /// Run a block of any length through the chain in place.
    pub fn process(&mut self, block: &mut [f32]) {
        for chunk in block.chunks_mut(CHUNK) {
            for sample in chunk.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            for stage in &mut self.stages {
                stage.process(chunk, self.write);
                if chunk.iter().any(|s| !s.is_finite()) {
                    // A broken capture must not reach the speaker or stick in later stages.
                    chunk.fill(0.0);
                    stage.settle();
                }
            }
            self.write = (self.write + chunk.len()) % TAP;
        }
    }

    /// Copy the newest sound leaving the stage at `index`, oldest first, keeping every
    /// `step`-th sample. Every stage's copy covers the same moment.
    pub fn tap(&self, index: usize, step: usize, out: &mut [f32]) {
        self.tap_past(index, 0, step, out);
    }

    /// Like [`tap`](Self::tap), for the moment `age` samples ago. A live host uses this to
    /// copy one stage per block and still have every copy cover the same moment. The span
    /// and the age together must fit in [`TAP`].
    pub fn tap_past(&self, index: usize, age: usize, step: usize, out: &mut [f32]) {
        let Some(stage) = self.stages.get(index) else {
            return out.fill(0.0);
        };
        let age = age.min(TAP - 1);
        let span = (out.len() * step).min(TAP - age);
        let start = self.write + TAP - age - span;
        for (i, sample) in out.iter_mut().enumerate() {
            *sample = stage.tap[(start + (i * step).min(span - 1)) % TAP];
        }
    }

    /// How hard the stage at `index` is squashing the sound right now, in dB. Clean is 0.
    pub fn squash(&self, index: usize) -> f32 {
        self.stages
            .get(index)
            .filter(|s| s.mix > 0.0)
            .map_or(0.0, |s| s.effect.squash())
    }
}

/// Prepare a cabinet recording: trim it to 43 ms at 48 kHz and even out its loudness.
pub fn impulse_response(samples: &[f32]) -> Vec<f32> {
    effects::impulse_response(samples)
}
