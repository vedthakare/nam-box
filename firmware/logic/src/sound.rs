//! Joins the USB sound packets, the converters' rings and the analog power together.

use embassy_usb::driver::EndpointAddress;

use crate::capture::{Capture, PadSwitch, PACKET};
use crate::i2s::Layout;
use crate::playback::Playback;
use crate::power::{Pins, Power};
use crate::usb::{Endpoints, Streams};

/// The hardware that keeps copying between two rings and the converters.
pub trait Converters {
    /// Start or stop the clocks.
    fn run(&mut self, on: bool);
    /// The ring that is played, and the frame in it that is being read.
    fn play(&mut self) -> (&mut [u32], usize);
    /// The ring that is recorded, and the frame in it that is being written.
    fn record(&self) -> (&[u32], usize);
}

/// The USB controller's packet buffers.
pub trait Port {
    /// Take a packet that has arrived, and allow the next. Returns its length.
    fn receive(&mut self, address: EndpointAddress, packet: &mut [u8; 1024]) -> Option<usize>;
    /// Whether the last packet has gone, or none has been sent yet.
    fn wants_packet(&self, address: EndpointAddress) -> bool;
    /// Send a packet the next time the computer asks.
    fn send(&mut self, address: EndpointAddress, packet: &[u8]);
}

/// How the output pins should be. Set them in this order when turning on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outputs {
    pub power: Pins,
    pub pad: bool,
}

pub struct Sound<'a, C> {
    converters: C,
    endpoints: Endpoints,
    streams: &'a Streams,
    power: Power,
    pins: Pins,
    pad: PadSwitch,
    playback: Playback,
    capture: Capture,
    adc_ready: bool,
    was_playing: Option<Layout>,
    /// The computer is recording and there is something real to send it.
    was_live: bool,
}

impl<'a, C: Converters> Sound<'a, C> {
    pub fn new(converters: C, endpoints: Endpoints, streams: &'a Streams) -> Self {
        Self {
            converters,
            endpoints,
            streams,
            power: Power::new(),
            pins: Pins::default(),
            pad: PadSwitch::new(),
            playback: Playback::new(),
            capture: Capture::new(),
            adc_ready: false,
            was_playing: None,
            was_live: false,
        }
    }

    /// Call whenever USB has done something. Takes any packet that has arrived and refills any
    /// that has gone.
    pub fn serve(&mut self, port: &mut impl Port) {
        self.follow();
        for (n, layout) in [Layout::Stereo, Layout::Six].into_iter().enumerate() {
            let mut packet = [0; 1024];
            if let Some(length) = port.receive(self.endpoints.play[n], &mut packet) {
                if !self.pins.clocks {
                    // Nothing is reading the ring. Keeping these would only add delay later.
                    continue;
                }
                let (ring, read) = self.converters.play();
                self.playback.packet(ring, read, &packet[..length], layout);
            }
            if port.wants_packet(self.endpoints.feedback[n]) {
                port.send(self.endpoints.feedback[n], &self.playback.feedback());
            }
        }
        if port.wants_packet(self.endpoints.record) {
            let mut packet = [0; PACKET];
            let length = if self.was_live {
                let (ring, write) = self.converters.record();
                self.capture.packet(ring, write, self.pad.muted(), &mut packet)
            } else {
                self.capture.silence(&mut packet)
            };
            port.send(self.endpoints.record, &packet[..length]);
        }
    }

    /// Call every `TICK_US`, never at the same time as `serve`.
    pub fn tick(&mut self, pad: bool, adc_ready: bool) -> Outputs {
        self.adc_ready = adc_ready;
        self.follow();
        let was = self.pins;
        self.pins = self
            .power
            .tick(self.streams.on(), self.streams.playing().is_some());
        if self.pins.clocks != was.clocks {
            self.converters.run(self.pins.clocks);
        }
        self.pad.request(pad);
        self.pad.tick();
        let (ring, read) = self.converters.play();
        self.playback.tick(ring, read);
        let (ring, write) = self.converters.record();
        self.capture.tick(ring, write);
        Outputs {
            power: self.pins,
            pad: self.pad.relay(),
        }
    }

    /// The loudest guitar sample since the last call.
    pub fn take_peak(&mut self) -> u32 {
        self.capture.take_peak()
    }

    /// How often playing has been interrupted.
    pub fn gaps(&self) -> u32 {
        self.playback.gaps()
    }

    /// Notice streams opening and closing.
    fn follow(&mut self) {
        let playing = self.streams.playing();
        if playing != self.was_playing {
            self.was_playing = playing;
            match playing {
                Some(_) => self.playback.start(),
                None => self.playback.stop(),
            }
        }
        let live = self.streams.recording() && self.pins.clocks && self.adc_ready;
        if live && !self.was_live {
            self.capture.start(self.converters.record().1);
        }
        self.was_live = live;
    }
}
