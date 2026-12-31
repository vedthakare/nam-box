//! Reads the USB descriptors the way a computer does, and steps through what it would ask.

use embassy_usb::{Builder, Config, Handler};
use embassy_usb_driver as driver;
use logic::i2s::Layout;
use logic::usb::{self, Class, State, Streams};

/// A USB port that only hands out endpoints.
#[derive(Default)]
struct Port {
    ins: u8,
    outs: u8,
    memory: u16,
}

struct Endpoint(driver::EndpointInfo);

impl driver::Endpoint for Endpoint {
    fn info(&self) -> &driver::EndpointInfo {
        &self.0
    }
    async fn wait_enabled(&mut self) {}
}
impl driver::EndpointIn for Endpoint {
    async fn write(&mut self, _: &[u8]) -> Result<(), driver::EndpointError> {
        Ok(())
    }
}
impl driver::EndpointOut for Endpoint {
    async fn read(&mut self, _: &mut [u8]) -> Result<usize, driver::EndpointError> {
        Ok(0)
    }
}

impl Port {
    fn endpoint(
        &mut self,
        way: driver::Direction,
        ep_type: driver::EndpointType,
        size: u16,
        interval_ms: u8,
    ) -> Endpoint {
        let count = match way {
            driver::Direction::In => &mut self.ins,
            driver::Direction::Out => &mut self.outs,
        };
        *count += 1;
        // The RP2350 has 4096 bytes, of which 0x180 are taken, handed out 64 at a time.
        self.memory += size.div_ceil(64) * 64;
        assert!(self.memory <= 4096 - 0x180, "out of endpoint memory");
        let addr = driver::EndpointAddress::from_parts(usize::from(*count), way);
        Endpoint(driver::EndpointInfo {
            addr,
            ep_type,
            max_packet_size: size,
            interval_ms,
        })
    }
}

struct Never;
impl driver::Bus for Never {
    async fn enable(&mut self) {}
    async fn disable(&mut self) {}
    async fn poll(&mut self) -> driver::Event {
        std::future::pending().await
    }
    fn endpoint_set_enabled(&mut self, _: driver::EndpointAddress, _: bool) {}
    fn endpoint_set_stalled(&mut self, _: driver::EndpointAddress, _: bool) {}
    fn endpoint_is_stalled(&mut self, _: driver::EndpointAddress) -> bool {
        false
    }
    async fn remote_wakeup(&mut self) -> Result<(), driver::Unsupported> {
        Err(driver::Unsupported)
    }
}
impl driver::ControlPipe for Never {
    fn max_packet_size(&self) -> usize {
        64
    }
    async fn setup(&mut self) -> [u8; 8] {
        std::future::pending().await
    }
    async fn data_out(&mut self, _: &mut [u8], _: bool, _: bool) -> Result<usize, driver::EndpointError> {
        Ok(0)
    }
    async fn data_in(&mut self, _: &[u8], _: bool, _: bool) -> Result<(), driver::EndpointError> {
        Ok(())
    }
    async fn accept(&mut self) {}
    async fn reject(&mut self) {}
    async fn accept_set_address(&mut self, _: u8) {}
}

impl<'a> driver::Driver<'a> for Port {
    type EndpointOut = Endpoint;
    type EndpointIn = Endpoint;
    type ControlPipe = Never;
    type Bus = Never;
    fn alloc_endpoint_out(
        &mut self,
        kind: driver::EndpointType,
        _: Option<driver::EndpointAddress>,
        size: u16,
        interval: u8,
    ) -> Result<Endpoint, driver::EndpointAllocError> {
        Ok(self.endpoint(driver::Direction::Out, kind, size, interval))
    }
    fn alloc_endpoint_in(
        &mut self,
        kind: driver::EndpointType,
        _: Option<driver::EndpointAddress>,
        size: u16,
        interval: u8,
    ) -> Result<Endpoint, driver::EndpointAllocError> {
        Ok(self.endpoint(driver::Direction::In, kind, size, interval))
    }
    fn start(self, _: u16) -> (Never, Never) {
        (Never, Never)
    }
}

/// The configuration descriptor, split into its parts, and the endpoints.
fn descriptors() -> (Vec<Vec<u8>>, usb::Endpoints) {
    let mut config_buf = [0; 512];
    let (mut bos, mut msos, mut control) = ([0; 32], [0; 32], [0; 64]);
    let streams: &'static Streams = Box::leak(Box::new(Streams::new()));
    let mut state = State::new(streams);
    let mut builder = Builder::new(
        Port::default(),
        usb::config(),
        &mut config_buf,
        &mut bos,
        &mut msos,
        &mut control,
    );
    let class = Class::new(&mut builder, &mut state);
    let endpoints = class.endpoints;
    let used = builder.build().buffer_usage().config_descriptor_used;
    let total = usize::from(u16::from_le_bytes([config_buf[2], config_buf[3]]));
    assert_eq!(total, used);
    let (mut parts, mut at) = (Vec::new(), 0);
    while at < total {
        let len = usize::from(config_buf[at]);
        parts.push(config_buf[at..at + len].to_vec());
        at += len;
    }
    assert_eq!(at, total);
    (parts, endpoints)
}

/// The descriptors after the header of an interface's alternate setting.
fn alternate(parts: &[Vec<u8>], interface: u8, setting: u8) -> Vec<Vec<u8>> {
    let start = parts
        .iter()
        .position(|p| p[1] == 4 && p[2] == interface && p[3] == setting)
        .unwrap();
    let rest = parts[start + 1..].iter().take_while(|p| p[1] != 4);
    std::iter::once(&parts[start]).chain(rest).cloned().collect()
}

#[test]
fn the_audio_function_describes_itself_correctly() {
    let (parts, _) = descriptors();
    let control = alternate(&parts, 0, 0);
    assert_eq!(control[0][5..8], [1, 1, 0]);
    let header = &control[1];
    assert_eq!(header[1..5], [0x24, 1, 0, 1]);
    let length: usize = control[1..].iter().map(Vec::len).sum();
    assert_eq!(usize::from(u16::from_le_bytes([header[5], header[6]])), length);
    assert_eq!(header[7..], [3, 1, 2, 3]);
    // Six channels in from USB, two from the jacks, and each output fed by an input that exists.
    assert_eq!((control[2][4..6].to_vec(), control[2][7]), (vec![0x01, 0x01], 6));
    assert_eq!(control[3][7], control[2][3]);
    assert_eq!(control[4][7], 2);
    assert_eq!(control[5][4..6], [0x01, 0x01]);
    assert_eq!(control[5][7], control[4][3]);
    // No association descriptors: Windows groups USB audio 1.0 by the header instead.
    assert!(parts.iter().all(|p| p[1] != 11));
}

#[test]
fn both_play_modes_and_the_recording_are_48k_24_bit() {
    let (parts, ends) = descriptors();
    for (interface, setting, channels, address) in [
        (1, 1, 2, ends.play[0]),
        (1, 2, 6, ends.play[1]),
        (2, 1, 2, ends.record),
    ] {
        assert_eq!(
            alternate(&parts, interface, 0).len(),
            1,
            "setting 0 uses no bandwidth"
        );
        let stream = alternate(&parts, interface, setting);
        assert_eq!(stream[0][5..8], [1, 2, 0]);
        assert_eq!(stream[1][1..3], [0x24, 1]);
        assert_eq!(stream[1][5..], [1, 0]); // PCM
        assert_eq!(stream[2][1..], [0x24, 2, 1, channels, 3, 24, 1, 0x80, 0xbb, 0]);
        let endpoint = &stream[3];
        assert_eq!((endpoint.len(), endpoint[2]), (9, address.into()));
        assert_eq!(endpoint[3], 0b0101); // isochronous, asynchronous
        assert_eq!(
            u16::from_le_bytes([endpoint[4], endpoint[5]]),
            49 * 3 * u16::from(channels)
        );
        assert_eq!(endpoint[6], 1);
        assert_eq!(stream[4], [7, 0x25, 1, 0, 0, 0, 0]);
    }
}

#[test]
fn each_play_mode_names_its_feedback_endpoint() {
    let (parts, ends) = descriptors();
    for (n, setting) in [(0, 1), (1, 2)] {
        let stream = alternate(&parts, 1, setting);
        assert_eq!(stream[0][4], 2);
        let feedback = &stream[5];
        assert_eq!(feedback[2], ends.feedback[n].into());
        assert_eq!(stream[3][8], feedback[2]);
        assert_eq!((feedback[3] & 3, feedback[4], feedback.len()), (1, 3, 9));
        assert!((1..=9).contains(&feedback[7]));
    }
}

#[test]
fn midi_goes_both_ways() {
    let (parts, _) = descriptors();
    let midi = alternate(&parts, 3, 0);
    assert_eq!(midi[0][4..8], [2, 1, 3, 0]);
    let length: usize = midi[1..].iter().map(Vec::len).sum();
    assert_eq!(usize::from(u16::from_le_bytes([midi[1][5], midi[1][6]])), length);
    let ends: Vec<_> = midi.iter().filter(|p| p[1] == 5).collect();
    assert_eq!(ends.len(), 2);
    assert!(ends.iter().all(|e| e[3] == 2 && e[4] == 64 && e.len() == 9));
}

#[test]
fn the_state_follows_the_computer() {
    let streams = Streams::new();
    let mut state = State::new(&streams);
    let set = |state: &mut State, interface, setting| {
        state.set_alternate_setting(embassy_usb::types::InterfaceNumber(interface), setting)
    };
    assert_eq!(
        (streams.on(), streams.playing(), streams.recording()),
        (false, None, false)
    );
    state.configured(true);
    set(&mut state, 1, 1);
    assert_eq!(
        (streams.on(), streams.playing(), streams.recording()),
        (true, Some(Layout::Stereo), false)
    );
    set(&mut state, 1, 2);
    set(&mut state, 2, 1);
    assert_eq!(
        (streams.playing(), streams.recording()),
        (Some(Layout::Six), true)
    );
    set(&mut state, 1, 0);
    assert_eq!((streams.playing(), streams.recording()), (None, true));

    set(&mut state, 1, 1);
    state.suspended(true);
    assert_eq!(
        (streams.on(), streams.playing(), streams.recording()),
        (false, None, false)
    );
    state.suspended(false);
    assert_eq!(
        (streams.on(), streams.playing(), streams.recording()),
        (true, Some(Layout::Stereo), true)
    );

    // Unplugged, or the computer restarted.
    state.reset();
    assert_eq!(
        (streams.on(), streams.playing(), streams.recording()),
        (false, None, false)
    );
    state.configured(true);
    assert_eq!((streams.playing(), streams.recording()), (None, false));
}

#[test]
fn power_asked_for_is_enough_but_allowed() {
    let _: Config = usb::config();
    let (parts, _) = descriptors();
    let milliamps = u32::from(parts[0][8]) * 2;
    assert!((200..=500).contains(&milliamps));
}

#[test]
fn midi_starts_afresh_whenever_its_endpoints_do() {
    // Turning an endpoint on throws away what was waiting in it, so the board must greet again.
    let streams = Streams::new();
    let mut state = State::new(&streams);
    assert!(!streams.take_greeting());
    state.configured(true);
    assert!(streams.take_greeting());
    assert!(!streams.take_greeting());
    state.set_alternate_setting(embassy_usb::types::InterfaceNumber(1), 1);
    assert!(!streams.take_greeting());
    state.set_alternate_setting(embassy_usb::types::InterfaceNumber(3), 0);
    assert!(streams.take_greeting());
}
