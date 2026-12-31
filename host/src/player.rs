//! What happens to each block of guitar. Everything in [`Player::process`] runs on the sound
//! thread: no allocation, locks, files or logging. Anything it needs is made elsewhere and
//! arrives through a queue, and anything it is done with leaves through another.

use crate::RATE;
use rig::{AmpUnit, Rig, Stage, MAX_STAGES, TAP};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;

/// Points of sound per stage in a [`Picture`], and how many samples apart they are.
pub const POINTS: usize = 3072;
pub const STEP: usize = 2;
/// Pictures are taken this many samples apart, 20 a second.
const PICTURE_EVERY: usize = RATE as usize / 20;
/// How far the sound may move on while a picture is being taken.
const SLACK: usize = TAP - POINTS * STEP;
/// Silence comes and goes over this many samples (5 ms), so nothing clicks.
const RAMP: f32 = RATE as f32 / 200.0;
/// Samples waiting for another output, about 170 ms.
const SIDE: usize = 8192;

pub enum Command {
    Set(u32, usize, f32),
    On(u32, bool),
    Mute(bool),
    // These change the sound abruptly, so they wait for a moment of silence.
    Insert(usize, Stage),
    Remove(u32),
    Move(u32, usize),
    Amp(u32, AmpUnit),
    Cab(u32, Vec<f32>),
    /// Play through the side output instead of the interface.
    Side(bool),
}

/// Things the sound thread is finished with. Dropping them frees memory, so it is done elsewhere.
pub enum Trash {
    Stage(#[allow(dead_code)] Stage),
    Amp(#[allow(dead_code)] AmpUnit),
    Cab(#[allow(dead_code)] Vec<f32>),
}

/// The sound leaving every stage at one moment, for the display.
pub struct Picture {
    pub stages: usize,
    pub points: Vec<f32>,
    pub squash: [f32; MAX_STAGES],
}

/// What the sound thread reports about itself.
#[derive(Default)]
pub struct Stats {
    /// Time spent on a block as a share of the time available, in thousandths: the average
    /// and the worst over the last second.
    pub load: AtomicU32,
    pub worst: AtomicU32,
    /// Times the interface ran out of sound since the program started.
    pub dropouts: AtomicU32,
}

pub struct Player {
    rig: Rig,
    commands: Consumer<Command>,
    trash: Producer<Trash>,
    blank: Consumer<Picture>,
    taken: Producer<Picture>,
    side: Producer<f32>,
    to_side: bool,
    muted: bool,
    gain: f32,
    /// The picture being taken, the next stage to copy, and how old its moment is.
    taking: Option<(Picture, usize, usize)>,
    /// The stages have changed since that picture was begun.
    stale: bool,
    since_picture: usize,
    stats: Arc<Stats>,
    busy: f32,
    worst: f32,
    played: usize,
}

/// The other ends of the player's queues.
pub struct Remote {
    pub commands: Producer<Command>,
    pub trash: Consumer<Trash>,
    /// Pictures go round: send a used one back to get another.
    pub blank: Producer<Picture>,
    pub taken: Consumer<Picture>,
    pub side: Consumer<f32>,
    pub stats: Arc<Stats>,
}

pub fn player() -> (Player, Remote) {
    const QUEUE: usize = 1024;
    let (commands_in, commands) = RingBuffer::new(QUEUE);
    let (trash, trash_out) = RingBuffer::new(QUEUE);
    let (mut blank_in, blank) = RingBuffer::new(2);
    let (taken, taken_out) = RingBuffer::new(2);
    let (side, side_out) = RingBuffer::new(SIDE);
    for _ in 0..2 {
        let _ = blank_in.push(Picture {
            stages: 0,
            points: vec![0.0; MAX_STAGES * POINTS],
            squash: [0.0; MAX_STAGES],
        });
    }
    let stats = Arc::new(Stats::default());
    let player = Player {
        rig: Rig::new(RATE as f32),
        commands,
        trash,
        blank,
        taken,
        side,
        to_side: false,
        muted: false,
        gain: 0.0,
        taking: None,
        stale: false,
        since_picture: 0,
        stats: stats.clone(),
        busy: 0.0,
        worst: 0.0,
        played: 0,
    };
    let remote = Remote {
        commands: commands_in,
        trash: trash_out,
        blank: blank_in,
        taken: taken_out,
        side: side_out,
        stats,
    };
    (player, remote)
}

impl Player {
    pub fn stats(&self) -> Arc<Stats> {
        self.stats.clone()
    }

    /// Turn a block of guitar into what the interface should play.
    pub fn process(&mut self, block: &mut [f32]) {
        let began = Instant::now();
        let waiting = self.obey();
        self.rig.process(block);
        let goal = if waiting || self.muted { 0.0 } else { 1.0 };
        for sample in block.iter_mut() {
            self.gain += (goal - self.gain).clamp(-1.0 / RAMP, 1.0 / RAMP);
            *sample *= self.gain;
        }
        self.take_picture(block.len());
        if self.to_side {
            for sample in block.iter_mut() {
                // Full only if the output has stopped listening.
                let _ = self.side.push(*sample);
                *sample = 0.0;
            }
        }
        self.time(began, block.len());
    }

    /// Carry out what has been asked. Returns whether a command is waiting for silence.
    fn obey(&mut self) -> bool {
        // Leave room for whatever a command replaces.
        while self.trash.slots() > 0 {
            match self.commands.peek() {
                Ok(Command::Set(..) | Command::On(..) | Command::Mute(_)) => {}
                Ok(_) if self.gain > 0.0 => return true,
                Ok(_) => self.stale = true,
                Err(_) => return false,
            }
            let Ok(command) = self.commands.pop() else {
                return false;
            };
            let rig = &mut self.rig;
            let old = match command {
                Command::Set(id, param, value) => {
                    rig.set(id, param, value);
                    None
                }
                Command::On(id, on) => {
                    rig.set_on(id, on);
                    None
                }
                Command::Mute(on) => {
                    self.muted = on;
                    None
                }
                Command::Insert(at, stage) => rig.insert(at, stage).err().map(Trash::Stage),
                Command::Remove(id) => rig.remove(id).map(Trash::Stage),
                Command::Move(id, at) => {
                    rig.move_to(id, at);
                    None
                }
                Command::Amp(id, amp) => rig.set_amp(id, amp).map(Trash::Amp),
                Command::Cab(id, ir) => rig.set_ir(id, ir).map(Trash::Cab),
                Command::Side(on) => {
                    self.to_side = on;
                    None
                }
            };
            if let Some(old) = old {
                let _ = self.trash.push(old); // there is room: checked above
            }
        }
        false
    }

    /// Copy the display's view of the sound, a stage or so per block to spread the work.
    fn take_picture(&mut self, len: usize) {
        self.since_picture += len;
        let stale = std::mem::take(&mut self.stale);
        if let Some((picture, next, age)) = &mut self.taking {
            *age += len;
            if stale {
                picture.stages = self.rig.len();
                (*next, *age) = (0, 0);
            }
        } else if self.since_picture >= PICTURE_EVERY {
            if let Ok(mut picture) = self.blank.pop() {
                picture.stages = self.rig.len();
                self.taking = Some((picture, 0, 0));
                self.since_picture = 0;
            }
        }
        let Some((picture, next, age)) = &mut self.taking else {
            return;
        };
        let per_block = picture.stages.div_ceil((SLACK / len.max(1)).max(1));
        for _ in 0..per_block {
            if *next < picture.stages {
                let points = &mut picture.points[*next * POINTS..][..POINTS];
                self.rig.tap_past(*next, *age, STEP, points);
                picture.squash[*next] = self.rig.squash(*next);
                *next += 1;
            }
        }
        if *next == picture.stages {
            if let Some((picture, ..)) = self.taking.take() {
                let _ = self.taken.push(picture); // there is room for every picture
            }
        }
    }

    fn time(&mut self, began: Instant, len: usize) {
        let share = began.elapsed().as_secs_f32() * RATE as f32 / len.max(1) as f32;
        self.busy += share * len as f32;
        self.worst = self.worst.max(share);
        self.played += len;
        if self.played >= RATE as usize {
            let load = self.busy / self.played as f32;
            self.stats.load.store((load * 1000.0) as u32, Relaxed);
            self.stats
                .worst
                .store((self.worst * 1000.0) as u32, Relaxed);
            (self.busy, self.worst, self.played) = (0.0, 0.0, 0);
        }
    }
}
