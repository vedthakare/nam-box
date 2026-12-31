//! Command-line tool: render audio through a capture, compare renders, measure speed.

use amp_engine::{compare::compare, load, render, wav, AmpEngine};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "Usage:
  nam-box render [--size 0.0-1.0] <model.nam> <input.wav> <output.wav>
  nam-box compare <reference.wav> <other.wav>
  nam-box bench [--size 0.0-1.0] <model.nam>

--size picks the quality of a multi-size model: 0.0 is fastest, 1.0 is best (default).";

/// Block size a live host would use.
const BLOCK: usize = 64;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(mut args: Vec<String>) -> Result {
    let size = take_size(&mut args)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match (args.as_slice(), size) {
        (["render", model, input, output], size) => {
            render_file(open(model, size)?, input.as_ref(), output.as_ref())
        }
        (["bench", model], size) => bench(open(model, size)?),
        (["compare", reference, other], None) => compare_files(reference.as_ref(), other.as_ref()),
        _ => Err(USAGE.into()),
    }
}

/// Remove `--size <value>` from `args`.
fn take_size(args: &mut Vec<String>) -> Result<Option<f32>> {
    let Some(at) = args.iter().position(|a| a == "--size") else {
        return Ok(None);
    };
    let size = args.get(at + 1).and_then(|v| v.parse().ok());
    let size = size
        .filter(|s| (0.0..=1.0).contains(s))
        .ok_or("--size needs a number from 0.0 to 1.0")?;
    args.drain(at..at + 2);
    Ok(Some(size))
}

fn open(model: &str, size: Option<f32>) -> Result<Box<dyn AmpEngine>> {
    let mut engine = load(model.as_ref())?;
    if let Some(size) = size {
        if !engine.set_size(size) {
            return Err(format!("{model} has only one size, so --size does not apply").into());
        }
    }
    Ok(engine)
}

fn read(path: &Path) -> Result<wav::Audio> {
    wav::read_mono(path).map_err(|e| format!("could not read {}: {e}", path.display()).into())
}

fn render_file(mut engine: Box<dyn AmpEngine>, input: &Path, output: &Path) -> Result {
    let mut audio = read(input)?;
    if f64::from(audio.sample_rate) != engine.sample_rate() {
        return Err(format!(
            "{} is {} Hz but the model needs {} Hz; resample it first",
            input.display(),
            audio.sample_rate,
            engine.sample_rate()
        )
        .into());
    }
    if output.exists() && output.canonicalize()? == input.canonicalize()? {
        return Err("the output would overwrite the input; choose another name".into());
    }
    render(engine.as_mut(), &mut audio.samples, BLOCK);
    wav::write_mono(output, &audio)
        .map_err(|e| format!("could not write {}: {e}", output.display()))?;
    println!(
        "wrote {} samples to {}",
        audio.samples.len(),
        output.display()
    );
    Ok(())
}

fn compare_files(reference: &Path, other: &Path) -> Result {
    let (a, b) = (read(reference)?, read(other)?);
    if a.sample_rate != b.sample_rate {
        return Err(format!(
            "sample rates differ: {} and {} Hz",
            a.sample_rate, b.sample_rate
        )
        .into());
    }
    let result = compare(&a.samples, &b.samples).ok_or_else(|| {
        format!(
            "lengths differ: {} and {} samples",
            a.samples.len(),
            b.samples.len()
        )
    })?;
    println!("{result}");
    if result.is_match() {
        Ok(())
    } else {
        Err("the files do not match".into())
    }
}

/// Time two seconds of silence in 64-sample blocks, as the C++ `benchmodel` does.
fn bench(mut engine: Box<dyn AmpEngine>) -> Result {
    let sample_rate = engine.sample_rate();
    let blocks = (sample_rate as usize / BLOCK) * 2;
    let start = Instant::now();
    for _ in 0..blocks {
        let mut block = [0.0; BLOCK];
        engine.process(&mut block);
        std::hint::black_box(block);
    }
    let taken = start.elapsed().as_secs_f64();
    let audio = (blocks * BLOCK) as f64 / sample_rate;
    println!(
        "{:.2} ms for {audio:.2} s of audio, {:.1} x real time",
        taken * 1e3,
        audio / taken
    );
    Ok(())
}
