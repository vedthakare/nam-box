//! The `nam-rs` backend. Nothing outside this file names that crate.

use crate::AmpEngine;
use nam_rs::{Error, Model, NamModel};
use std::path::Path;

pub struct NamRsEngine(Model);

impl NamRsEngine {
    pub fn load(path: &Path) -> Result<Self, Error> {
        Ok(Self(Model::from_nam(&NamModel::from_file(path)?)?))
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        Ok(Self(Model::from_nam(&NamModel::from_slice(bytes)?)?))
    }
}

impl AmpEngine for NamRsEngine {
    fn process(&mut self, block: &mut [f32]) {
        self.0.process_buffer(block);
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn sample_rate(&self) -> f64 {
        self.0.expected_sample_rate()
    }

    fn set_size(&mut self, size: f32) -> bool {
        match self.0.as_slimmable_mut() {
            Some(model) => {
                // Resetting the size being switched to is what the C++ reference does.
                model.set_slim_size_and_reset(size);
                true
            }
            None => false,
        }
    }

    fn loudness(&self) -> Option<f32> {
        self.0.loudness()
    }
}
