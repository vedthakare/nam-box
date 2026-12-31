//! What the board and the computer tell each other. See hardware/audio-board/firmware-interface.md.

const KNOBS: u8 = 102;
const JACKS: u8 = 110;
const PAD: u8 = 116;

/// Clicks wait this long for the computer to listen. Older ones would be a surprise.
const STALE_MS: u32 = 250;

/// The state is repeated this often. Linux drops MIDI until a program reads it, and the board
/// cannot tell when that starts.
const REPEAT_MS: u32 = 1000;

/// Something the computer asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Pad(bool),
    /// The computer switched scene: clean, rhythm or lead.
    Scene(u8),
}

/// Understand a USB MIDI packet, four bytes for each message.
pub fn read(packet: &[u8]) -> impl Iterator<Item = Change> + '_ {
    packet
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|m| match (m[1] & 0xf0, m[2]) {
            (0xb0, PAD) => Some(Change::Pad(m[3] >= 64)),
            (0xc0, scene @ 0..=2) => Some(Change::Scene(scene)),
            _ => None,
        })
}

/// What the computer has yet to be told. Holds the latest state rather than a queue, so it can
/// never fill up.
pub struct Outbox {
    jacks: [bool; 6],
    pad: bool,
    /// Which of the six jacks and then the pad to report.
    changed: [bool; 7],
    connected: bool,
    /// When everything was last reported, if it was since connecting.
    reported_ms: Option<u32>,
    program: Option<u8>,
    clicks: [i32; 5],
    turned_ms: u32,
}

impl Outbox {
    pub const fn new() -> Self {
        Self {
            jacks: [false; 6],
            pad: false,
            changed: [false; 7],
            connected: false,
            reported_ms: None,
            program: None,
            clicks: [0; 5],
            turned_ms: 0,
        }
    }

    /// A computer is there. It needs to know everything, and nothing from before.
    pub fn connected(&mut self) {
        self.connected = true;
        self.reported_ms = None;
        self.program = None;
        self.clicks = [0; 5];
    }

    /// A plug went in or out: GUITAR, SEND, RETURN, LEFT, RIGHT, headphones.
    pub fn jack(&mut self, n: usize, plugged: bool) {
        self.jacks[n] = plugged;
        self.changed[n] = true;
    }

    pub fn pad(&mut self, on: bool) {
        self.pad = on;
        self.changed[6] = true;
    }

    pub fn program(&mut self, number: u8) {
        self.program = Some(number);
    }

    pub fn clicks(&mut self, now_ms: u32, clicks: [i8; 5]) {
        self.forget_stale(now_ms);
        for (sum, new) in self.clicks.iter_mut().zip(clicks) {
            if new != 0 {
                *sum += i32::from(new);
                self.turned_ms = now_ms;
            }
        }
    }

    /// Fill a USB MIDI packet. Returns its length, 0 if there is nothing to say.
    pub fn fill(&mut self, now_ms: u32, packet: &mut [u8; 64]) -> usize {
        self.forget_stale(now_ms);
        let due = |last| now_ms.wrapping_sub(last) >= REPEAT_MS;
        if self.connected && self.reported_ms.is_none_or(due) {
            self.changed = [true; 7];
            self.reported_ms = Some(now_ms);
        }
        let mut length = 0;
        for message in packet.as_chunks_mut::<4>().0 {
            let Some(next) = self.next() else { break };
            message.copy_from_slice(&next);
            length += 4;
        }
        length
    }

    fn forget_stale(&mut self, now_ms: u32) {
        if now_ms.wrapping_sub(self.turned_ms) > STALE_MS {
            self.clicks = [0; 5];
        }
    }

    fn next(&mut self) -> Option<[u8; 4]> {
        let control = |number, value| Some([0x0b, 0xb0, number, value]);
        if let Some(n) = self.changed.iter().position(|&c| c) {
            self.changed[n] = false;
            let on = *self.jacks.get(n).unwrap_or(&self.pad);
            return control(
                if n < 6 { JACKS + n as u8 } else { PAD },
                if on { 127 } else { 0 },
            );
        }
        if let Some(number) = self.program.take() {
            return Some([0x0c, 0xc0, number, 0]);
        }
        let n = self.clicks.iter().position(|&c| c != 0)?;
        let step = self.clicks[n].clamp(-63, 63);
        self.clicks[n] -= step;
        control(KNOBS + n as u8, step as u8 & 0x7f)
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Self::new()
    }
}

/// Two optional footswitches, laid out like an amp's. The first swaps clean and rhythm. The
/// second turns lead on, and then goes back.
pub struct Scenes {
    now: u8,
    before_lead: u8,
}

const LEAD: u8 = 2;

impl Scenes {
    pub const fn new() -> Self {
        Self {
            now: 0,
            before_lead: 0,
        }
    }

    /// Returns the scene to switch to.
    pub fn press(&mut self, switch: usize) -> u8 {
        let scene = match (switch, self.now) {
            (0, 0) => 1,
            (0, _) => 0,
            (_, LEAD) => self.before_lead,
            _ => LEAD,
        };
        self.heard(scene);
        scene
    }

    /// The scene changed from somewhere else.
    pub fn heard(&mut self, scene: u8) {
        if scene == LEAD && self.now != LEAD {
            self.before_lead = self.now;
        }
        self.now = scene;
    }
}

impl Default for Scenes {
    fn default() -> Self {
        Self::new()
    }
}
