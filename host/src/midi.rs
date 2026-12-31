//! Knobs and footswitches, which arrive as MIDI from any connected controller.

use crate::saved::SCENES;
use rig::Kind;

/// Program changes 0 to 2 pick a scene. From this one on, they pick a saved rig.
const FIRST_RIG: usize = 10;

/// Which knob each controller number is. The audio board must send these.
const KNOBS: [(u8, Knob); 5] = [
    (20, Knob::Amp(0)), // Gain
    (21, Knob::Amp(1)), // Bass
    (22, Knob::Amp(2)), // Middle
    (23, Knob::Amp(3)), // Treble
    (7, Knob::Volume),
];

/// The same knobs as endless encoders, which send how far they turned instead of where they are.
const ENCODERS: [(u8, Knob); 5] = [
    (102, Knob::Amp(0)),
    (103, Knob::Amp(1)),
    (104, Knob::Amp(2)),
    (105, Knob::Amp(3)),
    (106, Knob::Volume),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Knob {
    /// A control of the amp stage, by number.
    Amp(usize),
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A knob is now at this point of its travel, 0.0 to 1.0.
    Knob(Knob, f32),
    /// An encoder turned this many clicks, clockwise if positive.
    Turn(Knob, i8),
    /// Switch to a scene, counting from 0.
    Scene(usize),
    /// Switch to a saved rig, counting from 0.
    Rig(usize),
}

impl Knob {
    /// How many dB one click of an encoder is worth.
    pub fn click(self) -> f32 {
        match self {
            Knob::Amp(_) => 0.5,
            Knob::Volume => 1.0,
        }
    }

    /// The value to set for a point of the knob's travel.
    pub fn value(self, turn: f32) -> f32 {
        let param = match self {
            Knob::Amp(n) => &Kind::Amp.params()[n],
            Knob::Volume => &Kind::Output.params()[0],
        };
        param.min + (param.max - param.min) * turn
    }
}

/// Makes sense of a stream of MIDI bytes, on any channel.
#[derive(Default)]
pub struct Reader {
    status: u8,
    first: Option<u8>,
}

impl Reader {
    pub fn read(&mut self, byte: u8) -> Option<Event> {
        match byte {
            0xf8.. => None, // clock and such may fall inside another message
            0x80.. => {
                self.status = byte;
                self.first = None;
                None
            }
            _ => match (self.status & 0xf0, self.first) {
                (0xc0, _) => match usize::from(byte) {
                    scene @ 0..SCENES => Some(Event::Scene(scene)),
                    program => Some(Event::Rig(program.checked_sub(FIRST_RIG)?)),
                },
                (0xb0, Some(controller)) => {
                    self.first = None;
                    let find = |list: &[(u8, Knob)]| {
                        let found = list.iter().find(|(number, _)| *number == controller);
                        found.map(|(_, knob)| *knob)
                    };
                    if let Some(knob) = find(&ENCODERS) {
                        // Seven-bit two's complement: 1 is one click up and 127 one down.
                        let clicks = ((byte << 1) as i8) >> 1;
                        return (clicks != 0).then_some(Event::Turn(knob, clicks));
                    }
                    Some(Event::Knob(find(&KNOBS)?, f32::from(byte) / 127.0))
                }
                (0xb0, None) => {
                    self.first = Some(byte);
                    None
                }
                _ => None,
            },
        }
    }
}

/// Listen to every MIDI device, including ones plugged in later. Never returns.
#[cfg(target_os = "linux")]
pub fn listen(tell: impl Fn(Event) + Clone + Send + 'static) {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex, PoisonError};
    let open = Arc::new(Mutex::new(HashSet::new()));
    loop {
        for name in devices() {
            let mut held = open.lock().unwrap_or_else(PoisonError::into_inner);
            if !held.insert(name.clone()) {
                continue;
            }
            drop(held);
            let (open, tell) = (open.clone(), tell.clone());
            std::thread::spawn(move || {
                // Ends when the device is unplugged.
                let _ = follow(&name, &tell);
                let mut held = open.lock().unwrap_or_else(PoisonError::into_inner);
                held.remove(&name);
            });
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

#[cfg(target_os = "linux")]
fn devices() -> Vec<String> {
    let mut names = Vec::new();
    for card in alsa::card::Iter::new().flatten() {
        let card = card.get_index();
        if let Ok(ctl) = alsa::Ctl::new(&format!("hw:{card}"), false) {
            for info in alsa::rawmidi::Iter::new(&ctl).flatten() {
                if info.get_stream() == alsa::Direction::Capture && info.get_subdevice() == 0 {
                    names.push(format!("hw:{card},{}", info.get_device()));
                }
            }
        }
    }
    names
}

#[cfg(target_os = "linux")]
fn follow(name: &str, tell: &impl Fn(Event)) -> alsa::Result<()> {
    let midi = alsa::Rawmidi::new(name, alsa::Direction::Capture, false)?;
    let mut reader = Reader::default();
    let mut bytes = [0; 64];
    loop {
        let count = midi.read(&mut bytes)?;
        for &byte in &bytes[..count] {
            if let Some(event) = reader.read(byte) {
                tell(event);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn listen(_tell: impl Fn(Event) + Clone + Send + 'static) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knobs_and_switches_are_understood() {
        let mut reader = Reader::default();
        let bytes = [
            0xb0, 20, 127, // gain, all the way up
            21, 0xf8, 0, // bass down, no new status byte, a clock tick inside
            0x90, 60, 100, // a note, ignored
            0xb3, 99, 5, // an unknown knob, ignored
            0xc0, 13, // the fourth saved rig
            1,  // the rhythm scene
            5,  // nothing
            0xb0, 7, 0, 102, 1, 106, 127, 103, 0, 105, 3,
        ];
        let events: Vec<_> = bytes.iter().filter_map(|&b| reader.read(b)).collect();
        assert_eq!(
            events,
            [
                Event::Knob(Knob::Amp(0), 1.0),
                Event::Knob(Knob::Amp(1), 0.0),
                Event::Rig(3),
                Event::Scene(1),
                Event::Knob(Knob::Volume, 0.0),
                Event::Turn(Knob::Amp(0), 1),
                Event::Turn(Knob::Volume, -1),
                Event::Turn(Knob::Amp(3), 3),
            ]
        );
        assert_eq!(Knob::Amp(0).value(1.0), 24.0);
        assert_eq!(Knob::Volume.value(0.0), -48.0);
    }
}
