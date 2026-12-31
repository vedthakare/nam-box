//! Plugs a pretend audio board into Linux, through the kernel's USB/IP host controller, so that
//! the real USB sound and MIDI drivers can be tried on it. Everything above the pins is the
//! firmware's own code. LEFT is wired to GUITAR, and SEND to RETURN.
//!
//! Needs root and the `vhci-hcd` module. `test.sh` runs it in a virtual machine.

mod hub;
mod signal;

use std::future::Future;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use embassy_usb::driver::{Endpoint, EndpointIn, EndpointOut};
use embassy_usb::Builder;
use hub::{Hub, Shared};
use logic::i2s::{RX_WORDS, TX_WORDS};
use logic::midi::{Change, Outbox};
use logic::sound::{Converters, Sound};
use logic::usb::{Class, State, Streams, CONFIG_BYTES};
use logic::{ticks, RING};

/// The converters, joined by two cables.
struct Cables {
    tx: [u32; RING * TX_WORDS],
    rx: [u32; RING * RX_WORDS],
    at: usize,
    running: bool,
    /// Frames this board's clock has run, which is not quite what the computer's says.
    owed: f64,
}

impl Cables {
    fn pass(&mut self, frames: f64) {
        self.owed += frames;
        while self.owed >= 1.0 {
            self.owed -= 1.0;
            if !self.running {
                continue;
            }
            let words = &self.tx[self.at * TX_WORDS..][..TX_WORDS / 2];
            // Undo `pack`: the line and send DACs are the first two of every three bits.
            let pin = |n| {
                words.iter().fold(0, |v, w| {
                    (0..8).fold(v, |v, i| v << 1 | (w >> (29 - 3 * i + n) & 1u32))
                })
            };
            let (left, send) = (pin(0), pin(1));
            self.rx[self.at * RX_WORDS..][..RX_WORDS].copy_from_slice(&[left, send]);
            self.at = (self.at + 1) % RING;
        }
    }
}

#[derive(Clone)]
struct Handle(std::rc::Rc<std::cell::UnsafeCell<Cables>>);

impl Handle {
    #[allow(clippy::mut_from_ref)]
    fn get(&self) -> &mut Cables {
        // Safety: one thread, and no reference outlives the call it was made for.
        unsafe { &mut *self.0.get() }
    }
}

impl Converters for Handle {
    fn run(&mut self, on: bool) {
        self.get().running = on;
    }
    fn play(&mut self) -> (&mut [u32], usize) {
        let cables = self.get();
        (&mut cables.tx, cables.at)
    }
    fn record(&self) -> (&[u32], usize) {
        let cables = self.get();
        (&cables.rx, cables.at)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |text: &str| text.parse().expect("a whole number");
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["plug-in", ppm] => plug_in(number(ppm)),
        ["make", channels, seconds] => signal::make(number(channels), number(seconds)),
        ["check", file, channels, seconds] => signal::check(file, number(channels), number(seconds)),
        _ => {
            eprintln!(
                "virtual-board plug-in <ppm> | make <channels> <seconds> | check <file> <channels> <seconds>"
            );
            std::process::exit(2);
        }
    }
}

/// `ppm` is how fast this board's clock is, in parts per million.
fn plug_in(ppm: i32) {
    let (mut wire, kernel) = UnixStream::pair().expect("a socket");
    const FULL_SPEED: u32 = 2;
    std::fs::write(
        "/sys/devices/platform/vhci_hcd.0/attach",
        format!("0 {} 1 {FULL_SPEED}", kernel.as_raw_fd()),
    )
    .expect("plug in, which needs root and the vhci-hcd module");
    drop(kernel);
    wire.set_nonblocking(true).expect("a socket");

    let hub = Shared::default();
    let streams = Streams::new();
    let mut state = State::new(&streams);
    let (mut config, mut control) = ([0; CONFIG_BYTES], [0; 64]);
    let mut builder = Builder::new(
        hub.port(),
        logic::usb::config(),
        &mut config,
        &mut [],
        &mut [],
        &mut control,
    );
    let Class {
        endpoints,
        mut midi_in,
        mut midi_out,
    } = Class::new(&mut builder, &mut state);
    let mut device = builder.build();

    let outbox = std::cell::RefCell::new(Outbox::new());
    let pad = std::cell::Cell::new(false);
    let started = Instant::now();
    let now_ms = || started.elapsed().as_millis() as u32;

    let mut running = pin!(device.run());
    let mut sending = pin!(async {
        loop {
            midi_in.wait_enabled().await;
            let mut packet = [0; 64];
            if streams.take_greeting() {
                outbox.borrow_mut().connected();
            }
            let length = outbox.borrow_mut().fill(now_ms(), &mut packet);
            match length {
                0 => hub::next_poll().await,
                _ => midi_in.write(&packet[..length]).await.unwrap(),
            }
        }
    });
    let mut receiving = pin!(async {
        loop {
            let mut packet = [0; 64];
            let length = midi_out.read(&mut packet).await.unwrap();
            for change in logic::midi::read(&packet[..length]) {
                if let Change::Pad(on) = change {
                    pad.set(on);
                    outbox.borrow_mut().pad(on);
                }
            }
        }
    });

    let cables = Cables {
        tx: [0; RING * TX_WORDS],
        rx: [0; RING * RX_WORDS],
        at: 0,
        running: false,
        owed: 0.0,
    };
    let cables = Handle(std::rc::Rc::new(cables.into()));
    let mut sound = Sound::new(cables.clone(), endpoints, &streams);

    let mut inbox = Vec::new();
    let (mut frame, mut gaps) = (0u32, 0);
    loop {
        // Everything the kernel has sent.
        let mut chunk = [0; 65536];
        match wire.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => inbox.extend(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("{e}"),
        }
        hub.with(|h: &mut Hub| h.take_requests(&mut inbox));

        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..4 {
            assert!(matches!(running.as_mut().poll(&mut context), Poll::Pending));
            let _: Poll<()> = sending.as_mut().poll(&mut context);
            let _: Poll<()> = receiving.as_mut().poll(&mut context);
        }

        // One USB frame each millisecond, catching up if this program was held up.
        if started.elapsed() >= Duration::from_millis(frame.into()) {
            frame += 1;
            hub.with(|h| h.frame());
            for _ in 0..ticks(1) {
                sound.serve(&mut hub.clone());
                sound.tick(pad.get(), true);
                cables.get().pass(12.0 * (1.0 + f64::from(ppm) * 1e-6));
            }
            if sound.gaps() != gaps {
                gaps = sound.gaps();
                println!("board: sound from the computer stopped, {gaps} times so far");
            }
        } else {
            std::thread::sleep(Duration::from_micros(200));
        }

        let replies = hub.with(|h| std::mem::take(&mut h.replies));
        wire.set_nonblocking(false).unwrap();
        wire.write_all(&replies).expect("the kernel is listening");
        wire.set_nonblocking(true).unwrap();
    }
}
