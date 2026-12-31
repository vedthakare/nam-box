//! Mono WAV files as `f32` samples.

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::path::Path;

/// Mono audio.
pub struct Audio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// Why a WAV file could not be used.
#[derive(Debug, thiserror::Error)]
pub enum WavError {
    #[error(transparent)]
    File(#[from] hound::Error),
    #[error("expected a mono file, found {0} channels")]
    NotMono(u16),
}

/// Read a mono WAV of any integer depth or 32-bit float.
pub fn read_mono(path: &Path) -> Result<Audio, WavError> {
    let mut reader = WavReader::open(path)?;
    let spec = reader.spec();
    if spec.channels != 1 {
        return Err(WavError::NotMono(spec.channels));
    }
    let samples = match spec.sample_format {
        SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        SampleFormat::Int => {
            let full_scale = 2f64.powi(i32::from(spec.bits_per_sample) - 1);
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| (f64::from(s) / full_scale) as f32))
                .collect::<Result<_, _>>()?
        }
    };
    Ok(Audio {
        samples,
        sample_rate: spec.sample_rate,
    })
}

/// Write a mono 32-bit float WAV, which cannot clip.
pub fn write_mono(path: &Path, audio: &Audio) -> Result<(), WavError> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: audio.sample_rate,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut writer = WavWriter::create(path, spec)?;
    for &sample in &audio.samples {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;
    Ok(())
}
