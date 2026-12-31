use logic::capture::{Capture, PadSwitch, PACKET};
use logic::{ticks, RING};

struct Adc {
    ring: [u32; RING * 2],
    done: usize,
}

impl Adc {
    fn run(&mut self, frames: usize, make: impl Fn(usize) -> (i32, i32)) {
        for _ in 0..frames {
            let (l, r) = make(self.done);
            let i = self.done % RING * 2;
            // The low byte of a slot is not part of the sample.
            self.ring[i] = (l << 8) as u32 | 0x5a;
            self.ring[i + 1] = (r << 8) as u32 | 0xa5;
            self.done += 1;
        }
    }
    fn write(&self) -> usize {
        self.done % RING
    }
}

fn frames(bytes: &[u8]) -> Vec<(i32, i32)> {
    let s = |b: &[u8]| i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
    bytes
        .as_chunks::<6>()
        .0
        .iter()
        .map(|f| (s(f), s(&f[3..])))
        .collect()
}

#[test]
fn every_frame_goes_out_once() {
    let mut adc = Adc {
        ring: [0; RING * 2],
        done: 0,
    };
    let mut capture = Capture::new();
    let mut out = [0; PACKET];
    capture.start(adc.write());
    let mut got = Vec::new();
    for t in 0..2000 {
        adc.run([48, 48, 49, 47][t % 4], |n| (n as i32, -(n as i32)));
        let len = capture.packet(&adc.ring, adc.write(), false, &mut out);
        assert!(len <= PACKET);
        got.extend(frames(&out[..len]));
    }
    assert_eq!(got.len(), 96_000);
    // Skip the fade in.
    for (n, f) in got.iter().enumerate().skip(100) {
        assert_eq!(*f, (n as i32, -(n as i32)));
    }
}

#[test]
fn a_computer_that_looks_away_gets_fresh_sound() {
    let mut adc = Adc {
        ring: [0; RING * 2],
        done: 0,
    };
    let mut capture = Capture::new();
    let mut out = [0; PACKET];
    capture.start(0);
    adc.run(200, |n| (n as i32, 0));
    let len = capture.packet(&adc.ring, adc.write(), false, &mut out);
    assert_eq!(len, PACKET);
    adc.run(48, |n| (n as i32, 0));
    let len = capture.packet(&adc.ring, adc.write(), false, &mut out);
    // The old 151 frames were dropped rather than kept as delay.
    assert_eq!(len, 48 * 6);
}

#[test]
fn silence_is_sent_while_the_converters_are_off() {
    let mut capture = Capture::new();
    let mut out = [1; PACKET];
    assert_eq!(capture.silence(&mut out), 48 * 6);
    assert!(out[..48 * 6].iter().all(|&b| b == 0));
}

#[test]
fn muting_fades_the_guitar_only() {
    let mut adc = Adc {
        ring: [0; RING * 2],
        done: 0,
    };
    let mut capture = Capture::new();
    let mut out = [0; PACKET];
    capture.start(0);
    let mut got = Vec::new();
    for t in 0..12 {
        adc.run(48, |_| (0x400000, 0x400000));
        let len = capture.packet(&adc.ring, adc.write(), (4..8).contains(&t), &mut out);
        got.extend(frames(&out[..len]));
    }
    assert_eq!(got[180], (0x400000, 0x400000));
    assert_eq!(got[370], (0, 0x400000));
    assert_eq!(got[570], (0x400000, 0x400000));
    assert!(
        got.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 0x400000 / 50),
        "a click"
    );
}

#[test]
fn loudest_guitar_sample_is_measured() {
    let mut adc = Adc {
        ring: [0; RING * 2],
        done: 0,
    };
    let mut capture = Capture::new();
    adc.run(12, |n| (if n == 5 { -0x800000 } else { 100 }, 0x700000));
    capture.tick(&adc.ring, adc.write());
    adc.run(12, |_| (200, 0));
    capture.tick(&adc.ring, adc.write());
    assert_eq!(capture.take_peak(), 0x7fff_ffff);
    assert_eq!(capture.take_peak(), 0);
}

#[test]
fn the_relay_only_moves_in_silence() {
    let mut pad = PadSwitch::new();
    assert!(!pad.relay() && !pad.muted());
    pad.request(true);
    let (mut before, mut after) = (0, 0);
    for _ in 0..ticks(100) {
        let was = pad.relay();
        pad.tick();
        if pad.relay() != was {
            assert!(pad.muted());
        }
        match (pad.muted(), pad.relay()) {
            (true, false) => before += 1,
            (true, true) => after += 1,
            _ => {}
        }
    }
    assert!(before >= ticks(4), "time to fade out");
    assert!(after >= ticks(10), "time for the contacts to settle");
    assert!(pad.relay() && !pad.muted());
}

#[test]
fn a_change_of_mind_ends_in_the_right_place() {
    let mut pad = PadSwitch::new();
    for (i, on) in [true, false, true, false].into_iter().enumerate() {
        pad.request(on);
        (0..i * 9).for_each(|_| pad.tick());
    }
    (0..ticks(100)).for_each(|_| pad.tick());
    assert!(!pad.relay() && !pad.muted());
}
