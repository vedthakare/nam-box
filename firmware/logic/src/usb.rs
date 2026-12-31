//! How the board introduces itself to the computer: a USB Audio 1.0 sound card with MIDI, which
//! needs no driver on Linux, Windows or macOS.

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use embassy_usb::descriptor::{SynchronizationType, UsageType};
use embassy_usb::driver::{Driver, Endpoint, EndpointAddress, EndpointType};
use embassy_usb::types::InterfaceNumber;
use embassy_usb::{Builder, Config, Handler, InterfaceBuilder, UsbVersion};

use crate::capture::PACKET;
use crate::i2s::Layout;
use crate::RATE;

const AUDIO: u8 = 1;
const CONTROL: u8 = 1;
const STREAMING: u8 = 2;
const MIDI: u8 = 3;

const CS_INTERFACE: u8 = 0x24;
const CS_ENDPOINT: u8 = 0x25;

/// Interface numbers, in the order `Class::new` makes them.
const PLAY: u8 = 1;
const RECORD: u8 = 2;
const TALK: u8 = 3;

/// The most frames in a packet: one more than the usual 48.
const FRAMES: usize = PACKET / 6;

/// Descriptor bytes needed for the buffers of `Builder::new`.
pub const CONFIG_BYTES: usize = 512;

/// The feedback value may be fetched every 2^3 = 8 ms.
const FEEDBACK_EVERY: u8 = 3;

/// 1209:0001 is shared by everyone's private tests. It must be replaced before boards are given
/// to anyone else.
pub fn config() -> Config<'static> {
    let mut config = Config::new(0x1209, 0x0001);
    config.manufacturer = Some("NAM box");
    config.product = Some("NAM box audio board");
    config.max_power = 400;
    // Audio 1.0 predates interface associations. Windows groups its interfaces by their header.
    config.composite_with_iads = false;
    config.device_class = 0;
    config.device_sub_class = 0;
    config.device_protocol = 0;
    config.bcd_usb = UsbVersion::Two;
    config
}

/// What the computer is doing with the board. Safe to read from an interrupt.
pub struct Streams {
    on: AtomicBool,
    /// 0 for closed, or the number of the alternate setting.
    play: AtomicU8,
    record: AtomicBool,
    greet: AtomicBool,
}

impl Streams {
    pub const fn new() -> Self {
        Self {
            on: AtomicBool::new(false),
            play: AtomicU8::new(0),
            record: AtomicBool::new(false),
            greet: AtomicBool::new(false),
        }
    }

    /// A computer has connected and is awake.
    pub fn on(&self) -> bool {
        self.on.load(Relaxed)
    }

    pub fn playing(&self) -> Option<Layout> {
        match self.play.load(Relaxed) {
            1 if self.on() => Some(Layout::Stereo),
            2 if self.on() => Some(Layout::Six),
            _ => None,
        }
    }

    pub fn recording(&self) -> bool {
        self.on() && self.record.load(Relaxed)
    }

    /// Whether the computer has just turned MIDI on, and needs to be told everything. Turning it
    /// on throws away any message that was waiting. True once for each time.
    pub fn take_greeting(&self) -> bool {
        let greet = self.greet.load(Relaxed);
        if greet {
            self.greet.store(false, Relaxed);
        }
        greet
    }
}

impl Default for Streams {
    fn default() -> Self {
        Self::new()
    }
}

/// Listens to the USB stack and keeps `Streams` up to date.
pub struct State<'a> {
    streams: &'a Streams,
    configured: Cell<bool>,
}

impl<'a> State<'a> {
    pub const fn new(streams: &'a Streams) -> Self {
        Self {
            streams,
            configured: Cell::new(false),
        }
    }
}

impl Handler for State<'_> {
    fn enabled(&mut self, _: bool) {
        self.configured(false);
    }

    fn reset(&mut self) {
        self.configured(false);
    }

    fn configured(&mut self, configured: bool) {
        // Every interface starts closed.
        self.streams.play.store(0, Relaxed);
        self.streams.record.store(false, Relaxed);
        self.configured.set(configured);
        self.streams.on.store(configured, Relaxed);
        self.streams.greet.store(configured, Relaxed);
    }

    fn suspended(&mut self, suspended: bool) {
        self.streams
            .on
            .store(self.configured.get() && !suspended, Relaxed);
    }

    fn set_alternate_setting(&mut self, interface: InterfaceNumber, setting: u8) {
        match interface.0 {
            PLAY => self.streams.play.store(setting, Relaxed),
            RECORD => self.streams.record.store(setting != 0, Relaxed),
            TALK => self.streams.greet.store(true, Relaxed),
            _ => {}
        }
    }
}

/// The addresses of the endpoints that carry sound. The board serves these from its interrupt.
#[derive(Clone, Copy)]
pub struct Endpoints {
    /// For `Layout::Stereo` and then `Layout::Six`.
    pub play: [EndpointAddress; 2],
    pub feedback: [EndpointAddress; 2],
    pub record: EndpointAddress,
}

pub struct Class<'d, D: Driver<'d>> {
    pub endpoints: Endpoints,
    pub midi_in: D::EndpointIn,
    pub midi_out: D::EndpointOut,
}

impl<'d, D: Driver<'d>> Class<'d, D> {
    pub fn new(builder: &mut Builder<'d, D>, state: &'d mut State<'d>) -> Self {
        builder.handler(state);
        let mut function = builder.function(AUDIO, CONTROL, 0);

        let mut control = function.interface();
        let mut alt = control.alt_setting(AUDIO, CONTROL, 0, None);
        // Audio 1.0, 53 bytes in all, made of interfaces 1, 2 and 3.
        alt.descriptor(CS_INTERFACE, &[1, 0x00, 0x01, 53, 0, 3, 1, 2, 3]);
        // From USB (1) to a line connector (2), and from an analog connector (3) to USB (4).
        // The channels have no standard positions.
        alt.descriptor(CS_INTERFACE, &[2, 1, 0x01, 0x01, 0, 6, 0, 0, 0, 0]);
        alt.descriptor(CS_INTERFACE, &[3, 2, 0x03, 0x06, 0, 1, 0]);
        alt.descriptor(CS_INTERFACE, &[2, 3, 0x01, 0x06, 0, 2, 0, 0, 0, 0]);
        alt.descriptor(CS_INTERFACE, &[3, 4, 0x01, 0x01, 0, 3, 0]);

        let mut play = function.interface();
        play.alt_setting(AUDIO, STREAMING, 0, None);
        let stereo = play_mode(&mut play, Layout::Stereo);
        let six = play_mode(&mut play, Layout::Six);

        let mut record = function.interface();
        record.alt_setting(AUDIO, STREAMING, 0, None);
        let mut alt = record.alt_setting(AUDIO, STREAMING, 0, None);
        format(&mut alt, 4, 2);
        let recording = alt.alloc_endpoint_in(EndpointType::Isochronous, None, PACKET as u16, 1);
        alt.endpoint_descriptor(
            recording.info(),
            SynchronizationType::Asynchronous,
            UsageType::DataEndpoint,
            &[0, 0],
        );
        alt.descriptor(CS_ENDPOINT, &[1, 0, 0, 0, 0]);

        let mut midi = function.interface();
        let mut alt = midi.alt_setting(AUDIO, MIDI, 0, None);
        // MIDI streaming 1.0. The length covers everything below, endpoints included.
        alt.descriptor(CS_INTERFACE, &[1, 0x00, 0x01, 65, 0]);
        // Each direction joins a jack inside USB (type 1) to one outside it (type 2).
        alt.descriptor(CS_INTERFACE, &[2, 1, 1, 0]);
        alt.descriptor(CS_INTERFACE, &[2, 2, 2, 0]);
        alt.descriptor(CS_INTERFACE, &[3, 1, 3, 1, 2, 1, 0]);
        alt.descriptor(CS_INTERFACE, &[3, 2, 4, 1, 1, 1, 0]);
        let midi_out = alt.alloc_endpoint_out(EndpointType::Bulk, None, 64, 0);
        let plain = (SynchronizationType::NoSynchronization, UsageType::DataEndpoint);
        alt.endpoint_descriptor(midi_out.info(), plain.0, plain.1, &[0, 0]);
        alt.descriptor(CS_ENDPOINT, &[1, 1, 1]);
        let midi_in = alt.alloc_endpoint_in(EndpointType::Bulk, None, 64, 0);
        alt.endpoint_descriptor(midi_in.info(), plain.0, plain.1, &[0, 0]);
        alt.descriptor(CS_ENDPOINT, &[1, 1, 3]);

        let endpoints = Endpoints {
            play: [stereo.0, six.0],
            feedback: [stereo.1, six.1],
            record: recording.info().addr,
        };
        drop(function);
        Self {
            endpoints,
            midi_in,
            midi_out,
        }
    }
}

/// Add a way to play. Returns the addresses for its sound and its feedback.
fn play_mode<'d, D: Driver<'d>>(
    interface: &mut InterfaceBuilder<'_, 'd, D>,
    layout: Layout,
) -> (EndpointAddress, EndpointAddress) {
    let channels = layout.channels();
    let mut alt = interface.alt_setting(AUDIO, STREAMING, 0, None);
    format(&mut alt, 1, channels as u8);
    let size = (FRAMES * channels * 3) as u16;
    let sound = alt.alloc_endpoint_out(EndpointType::Isochronous, None, size, 1);
    let feedback = alt.alloc_endpoint_in(EndpointType::Isochronous, None, 3, 1);
    alt.endpoint_descriptor(
        sound.info(),
        SynchronizationType::Asynchronous,
        UsageType::DataEndpoint,
        &[0, feedback.info().addr.into()],
    );
    alt.descriptor(CS_ENDPOINT, &[1, 0, 0, 0, 0]);
    alt.endpoint_descriptor(
        feedback.info(),
        SynchronizationType::NoSynchronization,
        UsageType::FeedbackEndpoint,
        &[FEEDBACK_EVERY, 0],
    );
    (sound.info().addr, feedback.info().addr)
}

/// Describe a stream joined to a terminal: 24-bit PCM at one rate.
fn format<'d, D: Driver<'d>>(
    alt: &mut embassy_usb::InterfaceAltBuilder<'_, 'd, D>,
    terminal: u8,
    channels: u8,
) {
    let [a, b, c, _] = RATE.to_le_bytes();
    alt.descriptor(CS_INTERFACE, &[1, terminal, 1, 1, 0]);
    alt.descriptor(CS_INTERFACE, &[2, 1, channels, 3, 24, 1, a, b, c]);
}
