use logic::codec::{self, bar_bytes};
use logic::jacks::Jacks;
use logic::knobs::Knobs;
use logic::meter::{Meter, LIGHTS};
use logic::midi::{Change, Outbox, Scenes};

/// The expander's 16 bits with knob `k` at quadrature step `step`. Closed contacts read 0.
fn port(k: usize, step: i32) -> u16 {
    // Clockwise: A closes first.
    let (a, b) = [(1, 1), (0, 1), (0, 0), (1, 0)][step.rem_euclid(4) as usize];
    !(3 << (3 * k)) | (a | b << 1) << (3 * k)
}

#[test]
fn one_click_for_each_detent() {
    for k in 0..5 {
        let mut knobs = Knobs::new();
        knobs.update(0xffff);
        let mut total = [0i32; 5];
        let path = (1..=60).chain((-13..60).rev());
        for step in path {
            for (t, c) in total.iter_mut().zip(knobs.update(port(k, step))) {
                *t += i32::from(c);
            }
            if step == 60 {
                // A detent is half a cycle, so two steps.
                assert_eq!(total[k], 30);
            }
        }
        let mut want = [0; 5];
        want[k] = -6;
        assert_eq!(total, want);
    }
}

#[test]
fn contact_bounce_is_not_a_click() {
    let mut knobs = Knobs::new();
    knobs.update(port(0, 0));
    for _ in 0..50 {
        assert_eq!(knobs.update(port(0, 1)), [0; 5]);
        assert_eq!(knobs.update(port(0, 0)), [0; 5]);
    }
    assert_eq!(knobs.update(port(0, 1)), [0; 5]);
    assert_eq!(knobs.update(port(0, 2)), [1, 0, 0, 0, 0]);
}

#[test]
fn a_missed_step_keeps_the_direction() {
    let mut knobs = Knobs::new();
    let mut total = 0;
    for step in [0, -1, -2, -4, -6, -7, -8] {
        total += knobs.update(port(3, step))[3];
    }
    assert_eq!(total, -4);
}

#[test]
fn a_knob_resting_in_either_state_at_power_up_does_not_click() {
    let mut knobs = Knobs::new();
    assert_eq!(knobs.update(port(2, 2)), [0; 5]);
    assert_eq!(knobs.update(port(2, 3)), [0; 5]);
    assert_eq!(knobs.update(port(2, 4)), [0, 0, 1, 0, 0]);
}

#[test]
fn pushes_are_told_apart() {
    let mut knobs = Knobs::new();
    knobs.update(!(1 << 14));
    assert_eq!(knobs.pushed(), [false, false, false, false, true]);
    knobs.update(!(1 << 2));
    assert_eq!(knobs.pushed(), [true, false, false, false, false]);
}

#[test]
fn a_plug_must_stay_put_to_count() {
    let mut jacks = Jacks::<6>::new([false; 6], 50);
    let mut raw = [false; 6];
    raw[3] = true;
    for t in 0..49 {
        assert_eq!(jacks.update(t, raw), None);
    }
    assert_eq!(jacks.update(49, [false; 6]), None);
    for t in 50..100 {
        assert_eq!(jacks.update(t, raw), None);
    }
    assert_eq!(jacks.update(100, raw), Some(3));
    assert_eq!(jacks.update(101, raw), None);
    assert_eq!(jacks.state(), raw);
}

#[test]
fn all_jacks_changing_at_once_are_all_reported() {
    let mut jacks = Jacks::<3>::new([false; 3], 5);
    let seen: Vec<_> = (0..20).filter_map(|t| jacks.update(t, [true; 3])).collect();
    assert_eq!(seen, [0, 1, 2]);
}

/// How many lights are lit, which must be next to each other from the left.
fn count(lit: u16) -> u32 {
    assert_eq!(lit & (lit + 1), 0);
    lit.count_ones()
}

#[test]
fn lights_follow_the_level() {
    let full = 2f64.powi(31);
    let at = |db: f64| count(Meter::new().update((full * 10f64.powf(db / 20.0)) as u32, 20));
    assert_eq!(at(-90.0), 0);
    assert_eq!(at(-50.0), 0);
    assert_eq!(at(-44.0), 1);
    assert_eq!(at(-11.0), 9); // the last green
    assert_eq!(at(-8.5), 10); // amber
    assert_eq!(at(-2.0), 12);
    assert_eq!(at(-0.1), 13); // red: clipping
    let lit: Vec<_> = (-60..0).map(|db| at(db.into())).collect();
    assert!(lit.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn lights_fall_smoothly_and_red_stays_for_a_second() {
    let mut meter = Meter::new();
    let red = 1 << (LIGHTS - 1);
    assert_eq!(meter.update(0x7fff_ffff, 20), (1 << LIGHTS) - 1);
    let falling: Vec<_> = (0..200).map(|_| meter.update(0, 20)).collect();
    assert!(falling[..48].iter().all(|&lit| lit & red != 0));
    assert!(falling[50..].iter().all(|&lit| lit & red == 0));
    let others: Vec<_> = falling.iter().map(|lit| count(lit & !red)).collect();
    assert!(others.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] <= 1));
    assert_eq!(others[199], 0);
}

#[test]
fn light_driver_is_set_up_for_individual_dimming_only() {
    // MODE1: oscillator on. LEDOUT0 to 3: 10 for each light, which is its own PWM, not the group's.
    let setup = codec::LIGHTS_SETUP;
    assert_eq!(setup[0], &[0x00, 0x00]);
    assert_eq!(setup[1], &[0x80 | 0x14, 0xaa, 0xaa, 0xaa, 0x02]);
    let bytes = bar_bytes(0b111);
    assert_eq!(bytes[0], 0xa0 | 0x02); // step through the brightness registers only
    assert!(bytes[1..4].iter().all(|&b| b > 0) && bytes[4..].iter().all(|&b| b == 0));
    assert_eq!(bytes.len(), 14);
}

fn drain(out: &mut Outbox, now: u32) -> Vec<[u8; 4]> {
    let mut buf = [0; 64];
    let mut all = Vec::new();
    loop {
        let n = out.fill(now, &mut buf);
        if n == 0 {
            return all;
        }
        all.extend(buf[..n].chunks(4).map(|c| <[u8; 4]>::try_from(c).unwrap()));
    }
}

#[test]
fn everything_is_said_on_connecting() {
    let mut out = Outbox::new();
    out.jack(0, true);
    out.jack(5, true);
    out.connected();
    let cc = |n, v| [0x0b, 0xb0, n, v];
    assert_eq!(
        drain(&mut out, 0),
        [
            cc(110, 127),
            cc(111, 0),
            cc(112, 0),
            cc(113, 0),
            cc(114, 0),
            cc(115, 127),
            cc(116, 0)
        ]
    );
    assert!(drain(&mut out, 1).is_empty());
}

#[test]
fn clicks_add_up_and_are_split_when_large() {
    let mut out = Outbox::new();
    out.clicks(10, [1, 0, -1, 0, 0]);
    out.clicks(11, [2, 0, -1, 0, 100]);
    assert_eq!(
        drain(&mut out, 12),
        [
            [0x0b, 0xb0, 102, 3],
            [0x0b, 0xb0, 104, 126],
            [0x0b, 0xb0, 106, 63],
            [0x0b, 0xb0, 106, 37]
        ]
    );
    out.clicks(13, [-70, 0, 0, 0, 0]);
    assert_eq!(
        drain(&mut out, 13),
        [[0x0b, 0xb0, 102, 65], [0x0b, 0xb0, 102, 121]]
    );
}

#[test]
fn clicks_nobody_heard_are_forgotten() {
    let mut out = Outbox::new();
    out.clicks(0, [0, 0, 0, 0, 40]);
    assert!(drain(&mut out, 1000).is_empty());
}

#[test]
fn state_nobody_heard_is_kept() {
    let mut out = Outbox::new();
    out.jack(1, true);
    out.pad(true);
    out.program(2);
    assert_eq!(
        drain(&mut out, 100_000),
        [[0x0b, 0xb0, 111, 127], [0x0b, 0xb0, 116, 127], [0x0c, 0xc0, 2, 0]]
    );
}

#[test]
fn the_computer_can_move_the_pad() {
    let mut buf = [0; 64];
    buf[..4].copy_from_slice(&[0x0b, 0xb7, 116, 127]);
    buf[4..8].copy_from_slice(&[0x0b, 0xb0, 20, 5]);
    buf[8..12].copy_from_slice(&[0x0b, 0xb0, 116, 0]);
    buf[12..16].copy_from_slice(&[0x1c, 0xc3, 1, 0]);
    let got: Vec<_> = logic::midi::read(&buf[..18]).collect();
    assert_eq!(got, [Change::Pad(true), Change::Pad(false), Change::Scene(1)]);
}

#[test]
fn footswitches_work_like_an_amps() {
    let mut s = Scenes::new();
    assert_eq!(s.press(0), 1); // clean to rhythm
    assert_eq!(s.press(0), 0); // and back
    assert_eq!(s.press(1), 2); // lead
    assert_eq!(s.press(1), 0); // back to where it was
    s.press(0);
    s.press(1);
    assert_eq!(s.press(1), 1);
    s.heard(2); // the phone chose lead
    assert_eq!(s.press(1), 1);
    s.heard(2);
    assert_eq!(s.press(0), 0); // from lead, the channel switch goes to clean
}

#[test]
fn the_state_is_repeated_for_programs_that_start_listening_late() {
    // Linux drops MIDI until a program reads it, which may be long after plugging in.
    let mut outbox = Outbox::new();
    let mut packet = [0; 64];
    outbox.connected();
    outbox.jack(3, true);
    assert_eq!(outbox.fill(5_000, &mut packet), 28);
    assert_eq!(outbox.fill(5_900, &mut packet), 0);
    assert_eq!(outbox.fill(6_000, &mut packet), 28);
    assert_eq!(packet[..4], [0x0b, 0xb0, 110, 0]);
    assert_eq!(packet[12..16], [0x0b, 0xb0, 113, 127]);
    assert_eq!(packet[24..28], [0x0b, 0xb0, 116, 0]);
    assert_eq!(outbox.fill(6_001, &mut packet), 0);
}
