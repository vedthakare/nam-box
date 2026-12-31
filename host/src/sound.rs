//! Sound cards: finding them, opening them, and running the guitar through one.

use crate::RATE;
use std::time::{Duration, Instant};

/// How samples are laid out on a card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    I32,
    /// 24 bits in three bytes.
    I24,
    /// 24 bits in the low part of four bytes.
    I24In32,
    I16,
    F32,
}

impl Layout {
    pub fn bytes(self) -> usize {
        match self {
            Layout::I32 | Layout::I24In32 | Layout::F32 => 4,
            Layout::I24 => 3,
            Layout::I16 => 2,
        }
    }

    fn read(self, b: &[u8]) -> f32 {
        const FULL: f32 = 2_147_483_648.0;
        match self {
            Layout::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / FULL,
            Layout::I24 | Layout::I24In32 => {
                i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / FULL
            }
            Layout::I16 => i32::from_le_bytes([0, 0, b[0], b[1]]) as f32 / FULL,
            Layout::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        }
    }

    fn write(self, x: f32, b: &mut [u8]) {
        // Going through f64 keeps full scale from rounding up past the largest integer.
        let whole = |top: f64| (f64::from(x.clamp(-1.0, 1.0)) * top).round() as i32;
        match self {
            Layout::I32 => b.copy_from_slice(&whole(2_147_483_647.0).to_le_bytes()),
            Layout::I24 => b.copy_from_slice(&whole(8_388_607.0).to_le_bytes()[..3]),
            Layout::I24In32 => b.copy_from_slice(&whole(8_388_607.0).to_le_bytes()),
            Layout::I16 => b.copy_from_slice(&whole(32_767.0).to_le_bytes()[..2]),
            Layout::F32 => b.copy_from_slice(&x.to_le_bytes()),
        }
    }

    /// Take one channel out of interleaved sound.
    pub fn decode(self, raw: &[u8], channels: usize, pick: usize, out: &mut [f32]) {
        let size = self.bytes();
        for (sample, frame) in out.iter_mut().zip(raw.chunks_exact(size * channels)) {
            *sample = self.read(&frame[pick * size..][..size]);
        }
    }

    /// Put the same sound on every channel.
    pub fn encode(self, samples: &[f32], channels: usize, raw: &mut [u8]) {
        let size = self.bytes();
        for (&sample, frame) in samples.iter().zip(raw.chunks_exact_mut(size * channels)) {
            for spot in frame.chunks_exact_mut(size) {
                self.write(sample, spot);
            }
        }
    }
}

/// A sound card, or one device on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    /// What ALSA calls it.
    pub pcm: String,
    /// Whether a guitar can be plugged in too.
    pub records: bool,
}

/// The card in an ALSA name such as `hw:CARD=USB,DEV=0`, without the device on it.
pub fn card_of(pcm: &str) -> &str {
    pcm.split(',').next().unwrap_or(pcm)
}

/// How the interface is to be run.
#[derive(Clone, Debug)]
pub struct Setup {
    /// ALSA's name for the interface, or none to use the first that can record and play.
    pub device: Option<String>,
    /// Which of its inputs the guitar is in, counting from 0.
    pub input: usize,
    /// Samples handled at a time.
    pub block: usize,
    /// How many blocks wait to be played. Fewer is quicker; more survives a busy moment.
    pub buffers: usize,
}

/// What an interface agreed to.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub name: String,
    pub pcm: String,
    pub block: usize,
    /// Samples between the guitar and the speaker that this program and ALSA hold.
    /// The interface's own delay comes on top and can only be measured.
    pub held: usize,
}

/// Play `block`s at the right speed with no sound card, for as long as `each` says so.
pub fn idle(block: usize, mut each: impl FnMut(&mut [f32]) -> bool) {
    let mut samples = vec![0.0; block];
    let length = Duration::from_secs_f64(block as f64 / f64::from(RATE));
    let mut due = Instant::now();
    loop {
        samples.fill(0.0);
        if !each(&mut samples) {
            return;
        }
        due += length;
        match due.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => due = Instant::now(), // too slow to keep up: do not rush to catch up
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use alsa::pcm::{Access, Format, Frames, HwParams, PCM};
    use alsa::{Ctl, Direction, ValueOr};

    type Result<T = ()> = std::result::Result<T, String>;

    /// Turn an ALSA error into something that says what to do.
    fn explain(what: &str, error: alsa::Error) -> String {
        match error.errno() {
            libc::EBUSY => format!("{what} is being used by another program"),
            libc::ENOENT | libc::ENODEV | libc::ENXIO => format!("{what} is not plugged in"),
            libc::EACCES | libc::EPERM => {
                format!("this user may not use {what}; add it to the audio group")
            }
            _ => format!("{what}: {error}"),
        }
    }

    /// Everything that can play sound.
    pub fn cards() -> Vec<Card> {
        let mut found = Vec::new();
        for card in alsa::card::Iter::new().flatten() {
            let index = card.get_index();
            let Ok(ctl) = Ctl::new(&format!("hw:{index}"), false) else {
                continue;
            };
            let Ok(info) = ctl.card_info() else { continue };
            let Ok(id) = info.get_id() else { continue };
            let name = info.get_name().unwrap_or(id).to_string();
            for device in alsa::ctl::PcmDeviceIter::new(&ctl).flatten() {
                let has = |way| ctl.pcm_info(device, 0, way).ok();
                let Some(plays) = has(Direction::Playback) else {
                    continue;
                };
                // Some cards have several outputs; say which is which.
                let part = plays.get_name().unwrap_or("").to_string();
                found.push(Card {
                    name: match device {
                        0 => name.clone(),
                        _ => format!("{name} {part}").trim().into(),
                    },
                    pcm: format!("hw:CARD={id},DEV={device}"),
                    records: has(Direction::Capture).is_some(),
                });
            }
        }
        found
    }

    /// One direction of a sound card, open.
    pub struct Stream {
        pcm: PCM,
        name: String,
        pub layout: Layout,
        pub channels: usize,
        pub rate: u32,
        pub block: usize,
        pub buffer: usize,
        raw: Vec<u8>,
    }

    impl Stream {
        fn open(
            name: &str,
            way: Direction,
            rates: &[u32],
            block: usize,
            buffers: usize,
        ) -> Result<Self> {
            let fail = |e| explain(name, e);
            let pcm = PCM::new(name, way, false).map_err(fail)?;
            let (layout, channels, rate, got_block, buffer) = {
                let hw = HwParams::any(&pcm).map_err(fail)?;
                // ALSA's own rate conversion is poor and hides delay.
                let _ = hw.set_rate_resample(false);
                hw.set_access(Access::RWInterleaved).map_err(fail)?;
                let layout = [
                    (Format::S32LE, Layout::I32),
                    (Format::S243LE, Layout::I24),
                    (Format::S24LE, Layout::I24In32),
                    (Format::S16LE, Layout::I16),
                    (Format::FloatLE, Layout::F32),
                ]
                .into_iter()
                .find(|(format, _)| hw.set_format(*format).is_ok())
                .ok_or_else(|| format!("{name} uses a sample format this program does not know"))?
                .1;
                let rate = *rates
                    .iter()
                    .find(|&&rate| hw.set_rate(rate, ValueOr::Nearest).is_ok())
                    .ok_or_else(|| format!("{name} cannot run at {} Hz", rates[0]))?;
                let channels = hw.set_channels_near(2).map_err(fail)?;
                let got = hw
                    .set_period_size_near(block as Frames, ValueOr::Nearest)
                    .map_err(fail)?;
                let buffer = hw
                    .set_buffer_size_near(got * buffers as Frames)
                    .map_err(fail)?;
                pcm.hw_params(&hw).map_err(fail)?;
                (
                    layout,
                    channels as usize,
                    rate,
                    got as usize,
                    buffer as usize,
                )
            };
            {
                let sw = pcm.sw_params_current().map_err(fail)?;
                // Only start when told to, so that both directions start together.
                sw.set_start_threshold(sw.get_boundary().map_err(fail)?)
                    .map_err(fail)?;
                sw.set_avail_min(got_block as Frames).map_err(fail)?;
                pcm.sw_params(&sw).map_err(fail)?;
            }
            Ok(Self {
                pcm,
                name: name.into(),
                layout,
                channels,
                rate,
                block: got_block,
                buffer,
                raw: vec![0; got_block * channels * layout.bytes()],
            })
        }

        /// An output that is not the interface, at whatever rate it prefers.
        pub fn output(name: &str, block: usize, buffers: usize) -> Result<Self> {
            Self::open(name, Direction::Playback, &[RATE, 44_100], block, buffers)
        }

        /// Fill the buffer with silence and start playing it.
        pub fn start(&mut self) -> Result {
            self.fill().map_err(|e| explain(&self.name, e))?;
            self.pcm.start().map_err(|e| explain(&self.name, e))
        }

        fn fill(&mut self) -> alsa::Result<()> {
            self.pcm.prepare()?;
            self.raw.fill(0);
            for _ in 0..self.buffer / self.block {
                self.write_raw()?;
            }
            Ok(())
        }

        fn write_raw(&mut self) -> alsa::Result<()> {
            let frame = self.channels * self.layout.bytes();
            let mut done = 0;
            while done < self.raw.len() {
                done += self.pcm.io_bytes().writei(&self.raw[done..])? * frame;
            }
            Ok(())
        }

        fn read_raw(&mut self) -> alsa::Result<()> {
            let frame = self.channels * self.layout.bytes();
            let mut done = 0;
            while done < self.raw.len() {
                done += self.pcm.io_bytes().readi(&mut self.raw[done..])? * frame;
            }
            Ok(())
        }

        fn put(&mut self, samples: &[f32]) -> alsa::Result<()> {
            self.layout.encode(samples, self.channels, &mut self.raw);
            self.write_raw()
        }

        /// Play one block. Waits until there is room. `false` means it had run dry and has
        /// been started again.
        pub fn play(&mut self, samples: &[f32]) -> Result<bool> {
            match self.put(samples) {
                Ok(()) => Ok(true),
                Err(e) if ran_dry(&e) => self.start().map(|()| false),
                Err(e) => Err(explain(&self.name, e)),
            }
        }
    }

    fn ran_dry(error: &alsa::Error) -> bool {
        matches!(error.errno(), libc::EPIPE | libc::ESTRPIPE)
    }

    /// The interface: the guitar comes in and the sound goes out on one clock.
    pub struct Interface {
        record: Stream,
        play: Stream,
        input: usize,
        linked: bool,
        samples: Vec<f32>,
        pub running: Running,
    }

    impl Interface {
        pub fn open(setup: &Setup) -> Result<Self> {
            let (name, pcm) = match &setup.device {
                Some(pcm) => {
                    let known = cards().into_iter().find(|c| &c.pcm == pcm);
                    (known.map_or(pcm.clone(), |c| c.name), pcm.clone())
                }
                None => {
                    let card = cards().into_iter().find(|c| c.records);
                    let card = card.ok_or("No audio interface is plugged in")?;
                    (card.name, card.pcm)
                }
            };
            let play = Stream::open(
                &pcm,
                Direction::Playback,
                &[RATE],
                setup.block,
                setup.buffers,
            )?;
            // Recorded sound waiting to be read adds no delay, so leave plenty of room.
            let record = Stream::open(&pcm, Direction::Capture, &[RATE], play.block, 8)?;
            if record.block != play.block {
                return Err(format!(
                    "{name} records {} samples at a time but plays {}. Try another --block",
                    record.block, play.block
                ));
            }
            if setup.input >= record.channels {
                return Err(format!("{name} has {} inputs", record.channels));
            }
            Ok(Self {
                input: setup.input,
                linked: record.pcm.link(&play.pcm).is_ok(),
                samples: vec![0.0; play.block],
                running: Running {
                    name,
                    pcm,
                    block: play.block,
                    held: play.block + play.buffer / play.block * play.block,
                },
                record,
                play,
            })
        }

        /// Pass sound through `each` until it returns `false` or the interface fails.
        /// `dropped` is called whenever the interface ran dry and had to be restarted.
        pub fn run(
            &mut self,
            mut each: impl FnMut(&mut [f32]) -> bool,
            mut dropped: impl FnMut(),
        ) -> Result {
            loop {
                if let Err(e) = self.restart() {
                    return Err(explain(&self.running.name, e));
                }
                loop {
                    match self.turn(&mut each) {
                        Ok(true) => {}
                        Ok(false) => return Ok(()),
                        Err(e) if ran_dry(&e) => break,
                        Err(e) => return Err(explain(&self.running.name, e)),
                    }
                }
                dropped();
            }
        }

        fn restart(&mut self) -> alsa::Result<()> {
            // Stopping fails when it was not running, which is fine.
            let _ = self.record.pcm.drop();
            let _ = self.play.pcm.drop();
            self.record.pcm.prepare()?;
            self.play.fill()?;
            self.record.pcm.start()?;
            if !self.linked {
                self.play.pcm.start()?;
            }
            Ok(())
        }

        fn turn(&mut self, each: &mut impl FnMut(&mut [f32]) -> bool) -> alsa::Result<bool> {
            let Self { record, play, .. } = self;
            record.read_raw()?;
            record
                .layout
                .decode(&record.raw, record.channels, self.input, &mut self.samples);
            let more = each(&mut self.samples);
            play.put(&self.samples)?;
            Ok(more)
        }
    }

    /// Ask that this thread be run before all ordinary ones. Says why if it cannot.
    pub fn hurry(priority: i32) -> Result {
        let param = libc::sched_param {
            sched_priority: priority,
        };
        // SAFETY: a plain system call; `param` lives until it returns.
        let code =
            unsafe { libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param) };
        match code {
            0 => Ok(()),
            code => Err(std::io::Error::from_raw_os_error(code).to_string()),
        }
    }

    /// Keep all of this program's memory in RAM, so sound never waits for the SD card.
    pub fn stay_in_memory() -> Result {
        // SAFETY: a plain system call with no pointers.
        match unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error().to_string()),
        }
    }
}

/// Live sound needs Linux. Elsewhere the program runs without a sound card, for trying the page.
#[cfg(not(target_os = "linux"))]
mod elsewhere {
    use super::*;
    const WHY: &str = "Live sound needs Linux, such as Raspberry Pi OS";

    pub fn cards() -> Vec<Card> {
        Vec::new()
    }
    pub fn hurry(_priority: i32) -> Result<(), String> {
        Ok(())
    }
    pub fn stay_in_memory() -> Result<(), String> {
        Ok(())
    }

    pub struct Interface {
        pub running: Running,
    }
    impl Interface {
        pub fn open(_: &Setup) -> Result<Self, String> {
            Err(WHY.into())
        }
        pub fn run(
            &mut self,
            _: impl FnMut(&mut [f32]) -> bool,
            _: impl FnMut(),
        ) -> Result<(), String> {
            Err(WHY.into())
        }
    }

    pub struct Stream {
        pub rate: u32,
        pub block: usize,
    }
    impl Stream {
        pub fn output(_: &str, _: usize, _: usize) -> Result<Self, String> {
            Err(WHY.into())
        }
        pub fn start(&mut self) -> Result<(), String> {
            Err(WHY.into())
        }
        pub fn play(&mut self, _: &[f32]) -> Result<bool, String> {
            Err(WHY.into())
        }
    }
}
#[cfg(not(target_os = "linux"))]
pub use elsewhere::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_survives_a_round_trip() {
        let sound = [0.0, 0.5, -0.5, 1.0, -1.0, 0.123, 3.0];
        for (layout, error) in [
            (Layout::I32, 1e-6),
            (Layout::I24, 1e-6),
            (Layout::I24In32, 1e-6),
            (Layout::I16, 1e-4),
            (Layout::F32, 0.0),
        ] {
            let mut raw = vec![0; sound.len() * 3 * layout.bytes()];
            layout.encode(&sound, 3, &mut raw);
            for channel in 0..3 {
                let mut back = [0.0; 7];
                layout.decode(&raw, 3, channel, &mut back);
                for (got, want) in back.iter().zip(sound) {
                    let want: f32 = if layout == Layout::F32 {
                        want
                    } else {
                        want.clamp(-1.0, 1.0)
                    };
                    assert!((got - want).abs() <= error, "{layout:?}: {got}, not {want}");
                }
            }
        }
    }

    #[test]
    fn devices_on_one_card_are_told_from_other_cards() {
        let board = card_of("hw:CARD=Box,DEV=0");
        assert_eq!(board, card_of("hw:CARD=Box,DEV=1"));
        assert_ne!(board, card_of("hw:CARD=Headphones,DEV=0"));
    }

    #[test]
    fn idling_keeps_time() {
        let began = Instant::now();
        let mut left = 100;
        idle(480, |_| {
            left -= 1;
            left > 0
        });
        let took = began.elapsed().as_secs_f32();
        assert!((0.95..1.3).contains(&took), "one second took {took}");
    }
}
