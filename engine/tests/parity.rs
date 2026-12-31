//! Holds the engine to output rendered by the C++ reference (see reference/README.md).

mod common;
use amp_engine::{compare::compare, load, render, wav};
use common::fixture;

fn check(model: &str, size: Option<f32>) {
    // The stress signal runs at full scale, where 32-bit rounding error is larger.
    for (audio, max_error_to_signal) in [("example", 1e-10), ("stress", 1e-9)] {
        let mut engine = load(&fixture(&format!("models/{model}.nam"))).unwrap();
        let mut name = model.to_string();
        if let Some(size) = size {
            assert!(engine.set_size(size), "{model} should be resizable");
            name += &format!("@{size:.1}");
        }
        let mut samples = wav::read_mono(&fixture(&format!("audio/{audio}.wav")))
            .unwrap()
            .samples;
        render(engine.as_mut(), &mut samples, 64);

        let expected = wav::read_mono(&fixture(&format!("expected/{name}.{audio}.wav")))
            .unwrap()
            .samples;
        let result = compare(&expected, &samples).unwrap();
        println!("{name} {audio}: {result}");
        assert!(result.is_match(), "{name} {audio}: {result}");
        assert!(
            result.error_to_signal <= max_error_to_signal,
            "{name} {audio}: {result}"
        );
    }
}

macro_rules! parity {
    ($($test:ident: $model:literal, $size:expr;)*) => { $(#[test] fn $test() { check($model, $size); })* };
}

parity! {
    lstm: "lstm", None;
    wavenet_small: "wavenet", None;
    wavenet_a1_standard: "wavenet_a1_standard", None;
    wavenet_condition_dsp: "wavenet_condition_dsp", None;
    slimmable_wavenet: "slimmable_wavenet", None;
    a2_full: "A2", None;
    a2_smallest: "A2", Some(0.0);
    container_full: "slimmable_container", None;
    container_smallest: "slimmable_container", Some(0.0);
}

/// The C++ core runs this synthetic file, which mixes gating modes inside one layer
/// array. nam-rs 0.5.1 does not, and must say so instead of rendering something wrong.
#[test]
fn mixed_gating_is_refused_by_name() {
    let error = load(&fixture("models/wavenet_a2_feature_test.nam"))
        .err()
        .unwrap();
    assert!(error.to_string().contains("mixed gating modes"), "{error}");
}
