mod common;
use amp_engine::{load, render, wav, EngineError};
use assert_no_alloc::{assert_no_alloc, AllocDisabler};
use common::fixture;

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

const MODELS: [&str; 3] = ["lstm", "wavenet_a1_standard", "A2"];

fn input() -> Vec<f32> {
    wav::read_mono(&fixture("audio/example.wav"))
        .unwrap()
        .samples[..9600]
        .to_vec()
}

#[test]
fn output_does_not_depend_on_block_size() {
    for model in MODELS {
        let mut outputs = [1, 64, 1000].map(|block| {
            let mut engine = load(&fixture(&format!("models/{model}.nam"))).unwrap();
            let mut samples = input();
            render(engine.as_mut(), &mut samples, block);
            samples
        });
        let expected = outputs[0].clone();
        for output in &mut outputs[1..] {
            let worst = expected
                .iter()
                .zip(output)
                .map(|(a, b)| (a - *b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 1e-5, "{model}: {worst}");
        }
    }
}

#[test]
fn reset_returns_to_the_starting_state() {
    for model in MODELS {
        let mut engine = load(&fixture(&format!("models/{model}.nam"))).unwrap();
        let (mut first, mut second) = (input(), input());
        render(engine.as_mut(), &mut first, 64);
        engine.reset();
        render(engine.as_mut(), &mut second, 64);
        assert!(first == second, "{model}");
    }
}

#[test]
fn audio_thread_calls_do_not_allocate() {
    for model in MODELS {
        let mut engine = load(&fixture(&format!("models/{model}.nam"))).unwrap();
        let mut samples = input();
        assert_no_alloc(|| {
            render(engine.as_mut(), &mut samples, 64);
            engine.set_size(0.0);
            render(engine.as_mut(), &mut samples, 64);
            engine.reset();
        });
    }
}

#[test]
fn only_multi_size_models_can_be_resized() {
    assert!(load(&fixture("models/A2.nam")).unwrap().set_size(0.0));
    assert!(!load(&fixture("models/lstm.nam")).unwrap().set_size(0.0));
}

#[test]
fn reports_the_sample_rate_the_model_expects() {
    assert_eq!(
        load(&fixture("models/lstm.nam")).unwrap().sample_rate(),
        48_000.0
    );
}

#[test]
fn loading_something_that_is_not_a_model_names_the_file() {
    let path = fixture("audio/example.wav");
    let error = load(&path).err().unwrap();
    assert!(matches!(error, EngineError::Load { .. }));
    assert!(error.to_string().contains("example.wav"), "{error}");
}
