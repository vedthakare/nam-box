use amp_engine::{load, wav};
use assert_no_alloc::{assert_no_alloc, AllocDisabler};
use rig::{impulse_response, spec, AmpUnit, Kind, Rig, Stage, MAX_STAGES};
use std::path::PathBuf;

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

const RATE: f32 = 48_000.0;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures")
        .join(name)
}

fn amp(name: &str) -> AmpUnit {
    AmpUnit::new(load(&fixture(&format!("models/{name}.nam"))).unwrap())
}

fn tone(level: f32, len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| (std::f32::consts::TAU * 220.0 * i as f32 / RATE).sin() * level)
        .collect()
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// A rig with `kind` as stage 2 between the ends, output at 0 dB.
fn with(kind: Kind) -> Rig {
    let mut rig = Rig::new(RATE);
    assert!(rig.insert(1, Stage::new(2, kind, RATE)).is_ok());
    rig.set(1, 0, 0.0);
    rig.reset();
    rig
}

fn play(rig: &mut Rig, mut samples: Vec<f32>) -> Vec<f32> {
    rig.process(&mut samples);
    samples
}

#[test]
fn an_empty_rig_passes_the_guitar_through() {
    let mut rig = Rig::new(RATE);
    rig.set(1, 0, 0.0);
    rig.reset();
    assert_eq!(play(&mut rig, tone(0.5, 1000)), tone(0.5, 1000));
}

#[test]
fn boost_adds_the_gain_it_shows() {
    let mut rig = with(Kind::Boost);
    rig.set(2, 0, 20.0);
    rig.reset();
    let out = play(&mut rig, tone(0.05, 4800));
    assert!((rms(&out) / rms(&tone(0.05, 4800)) - 10.0).abs() < 0.01);
}

#[test]
fn more_gain_means_more_squash() {
    for (kind, low, high) in [(Kind::Drive, 0.0, 40.0), (Kind::Amp, -24.0, 12.0)] {
        let measure = |gain| {
            let mut rig = with(kind);
            assert!(kind != Kind::Amp || rig.set_amp(2, amp("A2")).is_none());
            rig.set(2, 0, gain);
            rig.reset();
            play(&mut rig, tone(0.1, 4800));
            rig.squash(1)
        };
        let (clean, hot) = (measure(low), measure(high));
        assert!(hot > clean + 6.0, "{kind:?}: {clean} dB then {hot} dB");
    }
}

#[test]
fn the_amp_stage_is_the_capture() {
    let guitar = wav::read_mono(&fixture("audio/example.wav"))
        .unwrap()
        .samples;
    let mut expected = guitar.clone();
    let mut engine = load(&fixture("models/lstm.nam")).unwrap();
    engine.process(&mut expected);

    let mut rig = with(Kind::Amp);
    rig.set_amp(2, amp("lstm"));
    rig.reset();
    rig.process(&mut guitar.clone());
    let mut heard = vec![0.0; 4096];
    rig.tap(1, 1, &mut heard);
    // Only the loudness makeup, -18 dB minus the file's own figure, may differ.
    let makeup = 10f32.powf((-18.0 + 37.840_687) / 20.0);
    for (heard, expected) in heard.iter().zip(&expected[expected.len() - 4096..]) {
        assert!((heard - expected * makeup).abs() < 1e-4);
    }
}

#[test]
fn a_capture_that_does_not_state_its_loudness_is_levelled() {
    // The A1 test file has no loudness; the A2 one does.
    let [stated, measured] = ["A2", "wavenet_a1_standard"].map(|name| {
        let mut rig = with(Kind::Amp);
        rig.set_amp(2, amp(name));
        rig.reset();
        20.0 * rms(&play(&mut rig, tone(0.05, 9600))[4800..]).log10()
    });
    assert!(
        (stated - measured).abs() < 6.0,
        "{stated} dB, {measured} dB"
    );
}

#[test]
fn turning_a_control_or_bypassing_does_not_click() {
    let mut rig = with(Kind::Boost);
    let limit = 0.1 * 10f32.powf(1.5) * 220.0 * std::f32::consts::TAU / RATE * 1.6;
    let mut last = 0.0;
    for (i, block) in tone(0.02, 48_000).chunks(128).enumerate() {
        match i {
            50 => rig.set(2, 0, 30.0),
            150 => rig.set_on(2, false),
            250 => rig.set_on(2, true),
            _ => {}
        }
        for sample in play(&mut rig, block.to_vec()) {
            assert!((sample - last).abs() < limit, "jump of {}", sample - last);
            last = sample;
        }
    }
}

#[test]
fn a_bypassed_stage_changes_nothing() {
    for &kind in Kind::ALL.iter().filter(|k| !k.is_end()) {
        let mut rig = with(kind);
        rig.set_on(2, false);
        rig.reset();
        assert_eq!(play(&mut rig, tone(0.3, 500)), tone(0.3, 500), "{kind:?}");
    }
}

#[test]
fn output_never_exceeds_full_scale_and_recovers_from_bad_input() {
    for &kind in Kind::ALL.iter().filter(|k| !k.is_end()) {
        for extreme in [false, true] {
            let mut rig = with(kind);
            for (i, p) in kind.params().iter().enumerate() {
                rig.set(2, i, if extreme { p.max } else { p.min });
            }
            rig.set(0, 0, 24.0);
            rig.set(1, 0, 12.0);
            let mut loud = tone(1.0, 96_000);
            loud[500] = f32::NAN;
            loud[900] = f32::INFINITY;
            let out = play(&mut rig, loud);
            assert!(out.iter().all(|s| s.abs() <= 0.951), "{kind:?}");
            assert!(kind == Kind::Gate || rms(&out[90_000..]) > 0.01, "{kind:?}");
        }
    }
}

#[test]
fn echo_repeats_after_its_time() {
    let mut rig = with(Kind::Echo);
    rig.set(2, 1, 100.0);
    rig.reset();
    let mut click = vec![0.0; 6000];
    click[0] = 0.5;
    let out = play(&mut rig, click);
    let loudest = (1..6000).max_by(|&a, &b| out[a].abs().total_cmp(&out[b].abs()));
    assert!((4799..=4802).contains(&loudest.unwrap()), "{loudest:?}");
}

#[test]
fn gate_silences_hum_and_passes_playing() {
    let mut rig = with(Kind::Gate);
    let hum = play(&mut rig, tone(0.0005, 96_000));
    assert!(rms(&hum[90_000..]) < 1e-5);
    let note = play(&mut rig, tone(0.2, 9600));
    assert!((rms(&note[4800..]) / rms(&tone(0.2, 4800)) - 1.0).abs() < 0.01);
}

#[test]
fn a_cab_recording_replaces_the_built_in_cab() {
    let mut rig = with(Kind::Cab);
    let mut delayed_click = vec![0.0; 3000];
    delayed_click[1000] = 0.25;
    assert!(rig.set_ir(2, impulse_response(&delayed_click)).is_some());
    let mut click = vec![0.0; 2000];
    click[0] = 0.5;
    let out = play(&mut rig, click);
    assert!(rms(&out[..1000]) < 1e-6 && rms(&out[1000..]) > 1e-3);
}

#[test]
fn stages_stay_between_the_ends_in_the_order_asked() {
    let mut rig = Rig::new(RATE);
    let kinds = |rig: &mut Rig| {
        let mut order: Vec<u32> = (0..20).filter(|&id| rig.stage(id).is_some()).collect();
        order.sort_by_key(|&id| rig_index(rig, id));
        order
    };
    for (id, index) in [(2, 0), (3, 99), (4, 2)] {
        let _ = rig.insert(index, Stage::new(id, Kind::Boost, RATE));
    }
    assert_eq!(kinds(&mut rig), [0, 2, 4, 3, 1]);
    assert!(rig.move_to(2, 99));
    assert_eq!(kinds(&mut rig), [0, 4, 3, 2, 1]);
    assert!(rig.move_to(2, 0));
    assert_eq!(kinds(&mut rig), [0, 2, 4, 3, 1]);
    assert!(!rig.move_to(0, 2) && rig.remove(1).is_none());
    assert!(rig.insert(1, Stage::new(2, Kind::Boost, RATE)).is_err());
    for id in 5..20 {
        let _ = rig.insert(1, Stage::new(id, Kind::Boost, RATE));
    }
    assert_eq!(rig.len(), MAX_STAGES);
}

#[test]
fn a_past_tap_shows_the_same_moment_after_more_sound_arrives() {
    let mut rig = with(Kind::Boost);
    rig.process(&mut tone(0.1, 9000));
    let (mut then, mut later) = ([0.0; 3072], [0.0; 3072]);
    rig.tap(1, 2, &mut then);
    rig.process(&mut tone(0.3, 2000));
    rig.tap_past(1, 2000, 2, &mut later);
    assert_eq!(then, later);
}

/// Find where a stage sits by marking its sound: boost it and see which tap grows first.
fn rig_index(rig: &mut Rig, id: u32) -> usize {
    for other in 0..20 {
        rig.set(other, 0, 0.0);
    }
    rig.set(id, 0, if id == 1 { -20.0 } else { 6.0 });
    rig.reset();
    rig.process(&mut tone(0.1, 256));
    let mut tap = [0.0; 64];
    let level = |rig: &Rig, i, tap: &mut [f32]| {
        rig.tap(i, 1, tap);
        rms(tap)
    };
    let before = rms(&tone(0.1, 256)[192..]);
    (0..rig.len())
        .find(|&i| (level(rig, i, &mut tap) / before - 1.0).abs() > 0.1)
        .unwrap()
}

#[test]
fn live_use_does_not_allocate() {
    let mut rig = with(Kind::Amp);
    rig.set_amp(2, amp("A2"));
    for (id, &kind) in Kind::ALL.iter().filter(|k| !k.is_end()).enumerate() {
        let _ = rig.insert(99, Stage::new(10 + id as u32, kind, RATE));
    }
    let spare = Stage::new(40, Kind::Fuzz, RATE);
    let mut block = tone(0.2, 480);
    let mut tap = [0.0; 512];
    let removed = assert_no_alloc(|| {
        rig.process(&mut block);
        rig.set(2, 0, 12.0);
        rig.set_on(11, false);
        rig.set_amp_size(2, 0.0);
        rig.move_to(12, 1);
        let removed = rig.remove(13);
        let full = rig.insert(1, spare);
        rig.process(&mut block);
        rig.tap(3, 2, &mut tap);
        rig.reset();
        (removed, full)
    });
    assert!(removed.0.is_some() && removed.1.is_ok());
}

#[test]
fn every_default_is_in_range() {
    for kind in Kind::ALL {
        assert!(!kind.params().is_empty() && kind.params().len() <= spec::MAX_PARAMS);
        for p in kind.params() {
            assert!(p.min < p.max && (p.min..=p.max).contains(&p.default));
            assert!(!p.log || p.min > 0.0);
        }
    }
}
