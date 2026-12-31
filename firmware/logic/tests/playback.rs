use logic::i2s::{pack, Layout};
use logic::playback::{Playback, GUARD, TARGET, WORDS};
use logic::RING;

/// The converters, reading the ring at their own pace.
struct Dac {
    ring: [u32; RING * WORDS],
    at: f64,
    done: usize,
    heard: Vec<[u32; WORDS]>,
}

impl Dac {
    fn new() -> Self {
        Self {
            ring: [0; RING * WORDS],
            at: 0.0,
            done: 0,
            heard: Vec::new(),
        }
    }
    fn read(&self) -> usize {
        self.done % RING
    }
    fn run(&mut self, frames: f64) {
        self.at += frames;
        while self.done < self.at as usize {
            let i = self.done % RING * WORDS;
            self.heard.push(self.ring[i..i + WORDS].try_into().unwrap());
            self.done += 1;
        }
    }
}

fn stereo(from: i32, frames: usize) -> Vec<u8> {
    (from..from + frames as i32)
        .flat_map(|n| [n, -n])
        .flat_map(|x| (x << 8).to_le_bytes()[1..4].to_vec())
        .collect()
}

/// Play a counting signal from a computer whose clock is wrong by `ppm`, obeying the feedback.
/// Returns what was heard, and the range of `lead` once settled.
fn play(ppm: f64, ms: usize) -> (Vec<[u32; WORDS]>, usize, usize, u32) {
    let (mut dac, mut play) = (Dac::new(), Playback::new());
    let (mut next, mut owed, mut low, mut high) = (1, 0.0, usize::MAX, 0);
    // The computer hears the feedback a few milliseconds late.
    let mut late = std::collections::VecDeque::from(vec![48.0; 10]);
    play.start();
    for t in 0..ms {
        for quarter in 0..4 {
            dac.run(12.0 * (1.0 + ppm * 1e-6));
            // The packet does not arrive at quite the same moment each time.
            if quarter == [1, 2, 1, 1][t % 4] {
                let f = play.feedback();
                late.push_back(f64::from(u32::from_le_bytes([f[0], f[1], f[2], 0])) / 16384.0);
                owed += late.pop_front().unwrap();
                let frames = owed as usize;
                owed -= frames as f64;
                assert!((47..=49).contains(&frames));
                if t > ms / 2 {
                    let lead = play.lead(dac.read());
                    (low, high) = (low.min(lead), high.max(lead));
                }
                let read = dac.read();
                play.packet(&mut dac.ring, read, &stereo(next, frames), Layout::Stereo);
                next += frames as i32;
            }
            let read = dac.read();
            play.tick(&mut dac.ring, read);
        }
    }
    (dac.heard, low, high, play.gaps())
}

#[test]
fn clocks_that_disagree_never_run_dry() {
    for ppm in [0.0, 500.0, -500.0] {
        let (heard, low, high, gaps) = play(ppm, 20_000);
        assert_eq!(gaps, 0, "{ppm} ppm");
        assert!(low > GUARD && high < TARGET + 24, "{ppm} ppm: {low}..{high}");
        // Once faded in, every sample arrives once and in order, in both pairs, with SEND silent.
        let first = heard
            .iter()
            .position(|f| *f == expect(200))
            .expect("sample 200 is heard");
        for (n, frame) in heard[first..heard.len()].iter().enumerate() {
            assert_eq!(*frame, expect(200 + n as i32), "{ppm} ppm, sample {n}");
        }
    }
}

fn expect(n: i32) -> [u32; WORDS] {
    let (l, r) = (n << 8, -n << 8);
    pack(&[l, r, l, r, 0, 0])
}

#[test]
fn all_six_channels_reach_the_converters() {
    let (mut dac, mut play) = (Dac::new(), Playback::new());
    let bytes: Vec<u8> = (0..48).flat_map(|_| 1..=6).flat_map(|c| [0, 0, c]).collect();
    play.start();
    for _ in 0..6 {
        let read = dac.read();
        play.packet(&mut dac.ring, read, &bytes, Layout::Six);
        dac.run(48.0);
    }
    assert_eq!(
        *dac.heard.last().unwrap(),
        pack(&[1, 2, 3, 4, 5, 6].map(|c| c << 24))
    );
}

#[test]
fn sound_fades_out_when_packets_stop_and_the_ring_does_not_repeat() {
    let (mut dac, mut play) = (Dac::new(), Playback::new());
    let loud: Vec<u8> = (0..96).flat_map(|_| [0, 0, 0x40]).collect();
    play.start();
    for _ in 0..10 {
        let read = dac.read();
        play.packet(&mut dac.ring, read, &loud, Layout::Stereo);
        dac.run(48.0);
    }
    let level = |f: &[u32; WORDS]| {
        // Line is every third bit.
        (0..8).fold(0u32, |v, i| v << 1 | (f[0] >> (29 - 3 * i) & 1))
    };
    assert_eq!(level(dac.heard.last().unwrap()), 0x40);
    let from = dac.heard.len();
    for _ in 0..RING * 3 / 12 {
        let read = dac.read();
        play.tick(&mut dac.ring, read);
        dac.run(12.0);
    }
    let after: Vec<_> = dac.heard[from..].iter().map(level).collect();
    assert!(
        after.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] <= 2),
        "a click: {after:?}"
    );
    assert!(after[150..].iter().all(|&x| x == 0));
    assert_eq!(play.gaps(), 1);
}

#[test]
fn feedback_starts_at_48_and_asks_for_more_when_low() {
    let rate = |f: [u8; 3]| u32::from_le_bytes([f[0], f[1], f[2], 0]);
    let (mut dac, mut play) = (Dac::new(), Playback::new());
    assert_eq!(rate(play.feedback()), 48 << 14);
    play.start();
    for _ in 0..200 {
        let read = dac.read();
        play.packet(&mut dac.ring, read, &stereo(0, 47), Layout::Stereo);
        dac.run(47.1);
    }
    assert!(rate(play.feedback()) > 48 << 14);
}

#[test]
fn a_computer_that_sends_too_much_is_trimmed() {
    let (mut dac, mut play) = (Dac::new(), Playback::new());
    play.start();
    for _ in 0..500 {
        let read = dac.read();
        play.packet(&mut dac.ring, read, &stereo(0, 49), Layout::Stereo);
        dac.run(46.0);
        assert!(play.lead(dac.read()) < RING - 64);
    }
    assert!(play.gaps() > 0);
}

#[test]
fn odd_packets_are_harmless() {
    let (mut dac, mut play) = (Dac::new(), Playback::new());
    play.start();
    for bytes in [&[][..], &[1], &[0; 5], &[9; 1023]] {
        let read = dac.read();
        play.packet(&mut dac.ring, read, bytes, Layout::Stereo);
        play.packet(&mut dac.ring, read, bytes, Layout::Six);
        dac.run(48.0);
    }
}
