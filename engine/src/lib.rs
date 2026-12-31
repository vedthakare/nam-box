//! Runs Neural Amp Modeler captures. Hosts use [`AmpEngine`] and [`load`], and never
//! name the library that does the inference, so that library can be replaced.

pub mod compare;
mod nam_rs_backend;
pub mod wav;

use std::path::{Path, PathBuf};

/// A loaded amp. Every method is safe to call on the audio thread: no allocation,
/// locks, file access or logging. [`load`] is not; call it on another thread.
pub trait AmpEngine: Send {
    /// Run a block of mono samples through the amp in place. Any length is allowed.
    fn process(&mut self, block: &mut [f32]);

    /// Return to the state [`load`] gives.
    fn reset(&mut self);

    /// The sample rate the input must have, in Hz. Engines do not resample.
    fn sample_rate(&self) -> f64;

    /// For a multi-size model, trade quality for speed: 0.0 is the smallest size and
    /// 1.0 the largest. Returns `false` if the model has only one size.
    fn set_size(&mut self, size: f32) -> bool;

    /// How loud the capture is on NAM's standard test signal, in dB, if the file says.
    fn loudness(&self) -> Option<f32>;
}

/// Why a model could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("could not load {path}: {source}")]
    Load {
        path: PathBuf,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("not a usable capture: {0}")]
    Parse(Box<dyn std::error::Error + Send + Sync>),
}

/// Load a `.nam` file, ready to process audio.
pub fn load(path: &Path) -> Result<Box<dyn AmpEngine>, EngineError> {
    match nam_rs_backend::NamRsEngine::load(path) {
        Ok(engine) => Ok(Box::new(engine)),
        Err(source) => Err(EngineError::Load {
            path: path.into(),
            source: source.into(),
        }),
    }
}

/// Load the contents of a `.nam` file, for hosts that have no file system.
pub fn load_bytes(bytes: &[u8]) -> Result<Box<dyn AmpEngine>, EngineError> {
    match nam_rs_backend::NamRsEngine::from_bytes(bytes) {
        Ok(engine) => Ok(Box::new(engine)),
        Err(source) => Err(EngineError::Parse(source.into())),
    }
}

/// Run all of `samples` through `engine` in blocks, as a live host would.
///
/// # Panics
/// If `block_size` is 0.
pub fn render(engine: &mut dyn AmpEngine, samples: &mut [f32], block_size: usize) {
    for block in samples.chunks_mut(block_size) {
        engine.process(block);
    }
}
