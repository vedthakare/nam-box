//! The whole sound path, joined up as on the board, with a cable from LEFT to GUITAR.

use embassy_usb::driver::EndpointAddress;
use embassy_usb::types::InterfaceNumber;
use embassy_usb::Handler;
use logic::i2s::{RX_WORDS, TX_WORDS};
use logic::sound::{Converters, Port, Sound};
use logic::usb::{Endpoints, State, Streams};
use logic::{power, ticks, RING};
use std::collections::HashMap;

#[derive(Default)]
struct Usb {
    arrived: HashMap<u8, Vec<u8>>,
    armed: HashMap<u8, Vec<u8>>,
}

impl Port for Usb {
    fn receive(&mut self, address: EndpointAddress, packet: &mut [u8; 1024]) -> Option<usize> {
        let bytes = self.arrived.remove(&address.into())?;
        packet[..bytes.len()].copy_from_slice(&bytes);
        Some(bytes.len())
    }
    fn wants_packet(&self, address: EndpointAddress) -> bool {
        !self.armed.contains_key(&address.into())
    }
    fn send(&mut self, address: EndpointAddress, packet: &[u8]) {
        self.armed.insert(address.into(), packet.to_vec());
    }
}

struct Cable {
    tx: [u32; RING * TX_WORDS],
    rx: [u32; RING * RX_WORDS],
    at: usize,
    running: bool,
}

impl Cable {
    fn pass(&mut self, frames: usize) {
        for _ in 0..if self.running { frames } else { 0 } {
            let words = &self.tx[self.at * TX_WORDS..][..4];
            let left = words
                .iter()
                .fold(0, |v, w| (0..8).fold(v, |v, i| v << 1 | (w >> (29 - 3 * i) & 1)));
            self.rx[self.at * RX_WORDS] = left;
            self.at = (self.at + 1) % RING;
        }
    }
}

impl Converters for &mut Cable {
    fn run(&mut self, on: bool) {
        self.running = on;
    }
    fn play(&mut self) -> (&mut [u32], usize) {
        (&mut self.tx, self.at)
    }
    fn record(&self) -> (&[u32], usize) {
        (&self.rx, self.at)
    }
}

/// Any addresses will do, as long as they differ.
fn ends() -> Endpoints {
    Endpoints {
        play: [1.into(), 2.into()],
        feedback: [0x81.into(), 0x82.into()],
        record: 0x83.into(),
    }
}

fn guitar(packet: &[u8]) -> Vec<i32> {
    packet
        .chunks(6)
        .map(|f| i32::from_le_bytes([0, f[0], f[1], f[2]]) >> 8)
        .collect()
}

#[test]
fn a_tone_goes_around_once_everything_is_ready() {
    let streams = Streams::new();
    let mut state = State::new(&streams);
    let mut cable = Cable {
        tx: [0; RING * TX_WORDS],
        rx: [0; RING * RX_WORDS],
        at: 0,
        running: false,
    };
    let shared: *mut Cable = &mut cable;
    // Safety: one thread, and never used at the same time.
    let mut sound = Sound::new(unsafe { &mut *shared }, ends(), &streams);
    let mut usb = Usb::default();
    let (mut heard, mut next) = (Vec::new(), 1i32);

    state.configured(true);
    state.set_alternate_setting(InterfaceNumber(1), 1);
    state.set_alternate_setting(InterfaceNumber(2), 1);
    for ms in 0..600 {
        if let Some(packet) = usb.armed.remove(&0x83) {
            assert!(
                packet.len() >= 47 * 6,
                "a packet every time, even before the clocks run"
            );
            heard.extend(guitar(&packet));
        }
        let mut bytes = Vec::new();
        for _ in 0..48 {
            (0..2).for_each(|_| bytes.extend(&next.to_le_bytes()[..3]));
            next += 1;
        }
        usb.arrived.insert(1, bytes);
        for _ in 0..ticks(1) {
            sound.serve(&mut usb);
            sound.tick(false, ms > 300);
            unsafe { &mut *shared }.pass(12);
        }
    }
    // Nothing until the ADC is ready, and then every sample.
    assert!(heard[..48 * 299].iter().all(|&x| x == 0));
    let steady = &heard[48 * 310..];
    assert!(steady[0] > 0);
    assert!(
        steady.windows(2).all(|w| w[1] == w[0] + 1),
        "samples were lost or repeated"
    );
    // Out and back: how old the newest sample is, including the packet being filled.
    let delay = next - steady.last().unwrap();
    assert!(delay < 48 * 4, "{delay} samples");
    assert_eq!(sound.gaps(), 0);

    // The computer goes away: everything turns off, and the clocks with it.
    state.reset();
    let last = (0..ticks(500)).map(|_| sound.tick(false, true)).last().unwrap();
    assert_eq!(last.power, power::Pins::default());
    assert!(!unsafe { &*shared }.running);
}
