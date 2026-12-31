mod common;
use amp_engine::wav;
use common::fixture;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn nam_box(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nam-box"))
        .args(args)
        .output()
        .unwrap()
}

fn temp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

fn write_wav(path: &Path, channels: u16, sample_rate: u32) {
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..200 {
        writer.write_sample(1000i16).unwrap();
    }
    writer.finalize().unwrap();
}

fn assert_fails_with(output: &Output, text: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains(text), "{stderr}");
}

#[test]
fn render_writes_a_wav_as_long_as_the_input_that_compare_accepts() {
    let out = temp("rendered.wav");
    let result = nam_box(&[
        "render".as_ref(),
        &fixture("models/lstm.nam"),
        &fixture("audio/example.wav"),
        &out,
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let rendered = wav::read_mono(&out).unwrap();
    assert_eq!(
        (rendered.samples.len(), rendered.sample_rate),
        (96_000, 48_000)
    );

    let expected = fixture("expected/lstm.example.wav");
    assert!(nam_box(&["compare".as_ref(), &expected, &out])
        .status
        .success());
}

#[test]
fn compare_fails_when_the_files_differ() {
    let (a, b) = (
        fixture("expected/lstm.example.wav"),
        fixture("expected/wavenet.example.wav"),
    );
    assert_fails_with(&nam_box(&["compare".as_ref(), &a, &b]), "do not match");
}

#[test]
fn render_refuses_a_sample_rate_the_model_was_not_made_for() {
    let (input, out) = (temp("44k.wav"), temp("44k-out.wav"));
    write_wav(&input, 1, 44_100);
    assert_fails_with(
        &nam_box(&["render".as_ref(), &fixture("models/lstm.nam"), &input, &out]),
        "44100",
    );
    assert!(!out.exists());
}

#[test]
fn render_refuses_stereo() {
    let (input, out) = (temp("stereo.wav"), temp("stereo-out.wav"));
    write_wav(&input, 2, 48_000);
    assert_fails_with(
        &nam_box(&["render".as_ref(), &fixture("models/lstm.nam"), &input, &out]),
        "mono",
    );
}

#[test]
fn render_refuses_to_overwrite_its_input() {
    let input = temp("same.wav");
    write_wav(&input, 1, 48_000);
    let before = std::fs::read(&input).unwrap();
    assert_fails_with(
        &nam_box(&[
            "render".as_ref(),
            &fixture("models/lstm.nam"),
            &input,
            &input,
        ]),
        "overwrite",
    );
    assert_eq!(std::fs::read(&input).unwrap(), before);
}

#[test]
fn render_size_needs_a_multi_size_model() {
    let out = temp("size.wav");
    let audio = fixture("audio/example.wav");
    let run = |model: &str| {
        nam_box(&[
            "render".as_ref(),
            "--size".as_ref(),
            "0".as_ref(),
            &fixture(model),
            &audio,
            &out,
        ])
    };
    assert_fails_with(&run("models/lstm.nam"), "size");
    assert!(run("models/A2.nam").status.success());
}

#[test]
fn bench_reports_speed() {
    let result = nam_box(&["bench".as_ref(), &fixture("models/lstm.nam")]);
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("x real time"));
}

#[test]
fn unknown_commands_show_usage() {
    assert_fails_with(&nam_box(&["frobnicate".as_ref()]), "Usage");
}
