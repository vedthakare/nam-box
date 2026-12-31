use assert_no_alloc::{assert_no_alloc, AllocDisabler};
use host::player::{player, Command, Player, Remote, POINTS};
use host::RATE;
use rig::{AmpUnit, Kind, Stage, MAX_STAGES};
use std::path::Path;

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

fn tone(from: usize, len: usize) -> Vec<f32> {
    (from..from + len)
        .map(|i| (std::f32::consts::TAU * 220.0 * i as f32 / RATE as f32).sin() * 0.2)
        .collect()
}

fn stage(id: u32, kind: Kind) -> Stage {
    Stage::new(id, kind, RATE as f32)
}

fn amp() -> AmpUnit {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/fixtures/models");
    AmpUnit::new(amp_engine::load(&models.join("A2.nam")).unwrap())
}

/// Play a tone in blocks of 64 and return everything that comes out.
fn play(player: &mut Player, from: usize, blocks: usize) -> Vec<f32> {
    let mut out = tone(from, blocks * 64);
    for block in out.chunks_mut(64) {
        player.process(block);
    }
    out
}

fn send(remote: &mut Remote, commands: impl IntoIterator<Item = Command>) {
    for command in commands {
        assert!(remote.commands.push(command).is_ok());
    }
}

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |m, s| m.max(s.abs()))
}

#[test]
fn a_change_of_stages_is_heard_without_a_click_or_a_long_gap() {
    let (mut player, mut remote) = player();
    play(&mut player, 0, 100);
    let boost = stage(5, Kind::Boost);
    send(
        &mut remote,
        [Command::Insert(1, boost), Command::Set(5, 0, 20.0)],
    );
    let out = play(&mut player, 6400, 150);
    // No step is steeper than the loudest tone could make.
    let steepest = 0.95 * std::f32::consts::TAU * 220.0 / RATE as f32 * 1.6;
    for pair in out.windows(2) {
        let jump = (pair[1] - pair[0]).abs();
        assert!(jump < steepest, "a jump of {jump}");
    }
    assert!(loudest(&out[9000..]) > 0.5);
    let quiet = out.chunks(64).filter(|b| loudest(b) < 0.02).count();
    assert!((1..=8).contains(&quiet), "silent for {quiet} blocks");
}

#[test]
fn turning_a_control_makes_no_gap() {
    let (mut player, mut remote) = player();
    send(&mut remote, [Command::Insert(1, stage(5, Kind::Boost))]);
    play(&mut player, 0, 200);
    send(
        &mut remote,
        [Command::Set(5, 0, 12.0), Command::On(5, false)],
    );
    let out = play(&mut player, 12_800, 100);
    assert!(out.chunks(256).all(|b| loudest(b) > 0.05));
}

#[test]
fn muting_silences_the_output_but_not_the_tuner() {
    let (mut player, mut remote) = player();
    play(&mut player, 0, 100);
    send(&mut remote, [Command::Mute(true)]);
    let out = play(&mut player, 6400, 200);
    assert_eq!(loudest(&out[1000..]), 0.0);
    while let Ok(old) = remote.taken.pop() {
        remote.blank.push(old).ok().unwrap();
    }
    play(&mut player, 19_200, 100);
    let picture = remote.taken.pop().unwrap();
    assert!(loudest(&picture.points[..POINTS]) > 0.15);
    send(&mut remote, [Command::Mute(false)]);
    let out = play(&mut player, 25_600, 100);
    assert!(loudest(&out[3200..]) > 0.05);
}

#[test]
fn a_picture_shows_every_stage_at_the_same_moment() {
    for block in [16, 64, 128, 480, 1024, 4096] {
        let (mut player, mut remote) = player();
        // Boosts at 0 dB pass sound unchanged, so every stage must look the same.
        for id in 10..8 + MAX_STAGES as u32 {
            let boost = stage(id, Kind::Boost);
            send(
                &mut remote,
                [Command::Insert(1, boost), Command::Set(id, 0, 0.0)],
            );
        }
        send(&mut remote, [Command::Set(1, 0, 0.0)]);
        let mut noise = 1u32;
        // Long enough for the limiter to recover from the boosts turning down.
        for _ in 0..(RATE as usize * 3).div_ceil(block) {
            let mut sound: Vec<f32> = (0..block)
                .map(|_| {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (noise >> 16) as f32 / 65_536.0 * 0.2
                })
                .collect();
            player.process(&mut sound);
            if remote.taken.slots() == 2 {
                let old = remote.taken.pop().unwrap();
                remote.blank.push(old).ok().unwrap();
            }
        }
        let picture = remote.taken.pop().unwrap();
        assert_eq!(picture.stages, MAX_STAGES);
        let first = &picture.points[..POINTS];
        assert!(loudest(first) > 0.1);
        for stage in picture.points.chunks(POINTS).take(MAX_STAGES) {
            let off = stage.iter().zip(first).map(|(a, b)| (a - b).abs());
            let off = off.fold(0.0, f32::max);
            assert!(off < 1e-4, "block {block}: off by {off}");
        }
    }
}

#[test]
fn another_output_gets_the_sound_instead_of_the_interface() {
    let (mut player, mut remote) = player();
    play(&mut player, 0, 100);
    send(&mut remote, [Command::Side(true)]);
    let out = play(&mut player, 6400, 100);
    assert_eq!(loudest(&out[1000..]), 0.0);
    let side: Vec<f32> = std::iter::from_fn(|| remote.side.pop().ok()).collect();
    assert!(side.len() > 5000 && loudest(&side) > 0.05);
    // Nobody listening must not stop the guitar.
    play(&mut player, 12_800, 1000);
    send(&mut remote, [Command::Side(false)]);
    let out = play(&mut player, 76_800, 100);
    assert!(loudest(&out[3200..]) > 0.05);
}

#[test]
fn playing_never_allocates_or_frees() {
    let (mut player, mut remote) = player();
    let commands = [
        Command::Insert(1, stage(5, Kind::Fuzz)),
        Command::Insert(2, stage(6, Kind::Amp)),
        Command::Insert(3, stage(7, Kind::Cab)),
        Command::Insert(3, stage(7, Kind::Cab)), // refused: the id is taken
        Command::Amp(6, amp()),
        Command::Amp(6, amp()),
        Command::Amp(99, amp()), // refused: no such stage
        Command::Cab(7, rig::impulse_response(&[1.0, 0.5])),
        Command::Cab(7, Vec::new()),
        Command::Set(5, 0, 20.0),
        Command::On(5, false),
        Command::Move(5, 3),
        Command::Mute(true),
        Command::Mute(false),
        Command::Side(true),
        Command::Remove(5),
    ];
    send(&mut remote, commands);
    let mut sound = tone(0, RATE as usize);
    assert_no_alloc(|| {
        for block in sound.chunks_mut(64) {
            player.process(block);
        }
    });
    assert_eq!(remote.commands.slots(), 1024, "all carried out");
    assert!(remote.trash.slots() >= 5, "{}", remote.trash.slots());
    assert!(remote.taken.slots() > 0);
}
