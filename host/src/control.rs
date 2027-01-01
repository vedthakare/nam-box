//! The box's settings, and the only place they change. Phones and knobs all go through
//! [`Control`], which tells the sound thread, tells every phone, and saves to disk.

use crate::bluetooth::Bluetooth;
use crate::midi::{Event, Knob};
use crate::outputs::Target;
use crate::player::{Command, Picture, Remote, Stats, Trash};
use crate::saved::{steps, SavedRig, Step, OUTPUT};
use crate::sound::{card_of, cards, Running};
use crate::RATE;
use rig::{impulse_response, AmpUnit, Kind, Stage};
use rtrb::{Consumer, Producer};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc as post, oneshot};

type Result<T = ()> = std::result::Result<T, String>;

/// The interface's id in the list of outputs.
pub const MAIN: &str = "main";
/// How loud an output starts the first time it is used, unless you are playing quieter.
const FIRST_VOLUME: f32 = -18.0;
/// Settings are saved once they have been left alone this long, to spare the SD card.
const SETTLE: Duration = Duration::from_secs(1);
const MAX_RIGS: usize = 100;
/// Longest cabinet recording kept, in samples. The rig uses less.
const MAX_CAB: usize = 48_000;

/// Captures that are part of the program.
const BUILT_IN: [(&str, &str, &[u8]); 2] = [
    (
        "a2",
        "Crunch",
        include_bytes!("../../engine/tests/fixtures/models/A2.nam"),
    ),
    (
        "a1",
        "High gain",
        include_bytes!("../../engine/tests/fixtures/models/wavenet_a1_standard.nam"),
    ),
];

/// A capture or cabinet recording that a phone can pick.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub key: String,
    pub name: String,
    /// Whether it was added, and so can be deleted.
    pub mine: bool,
    /// Whether it holds a lighter size.
    pub sizes: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shelf {
    Captures,
    Cabs,
}

/// An output as phones list it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub current: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<&'static str>,
}

/// What is kept between runs, besides captures and saved rigs.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    rig: SavedRig,
    output: String,
    /// The volume each output was last left at.
    volumes: BTreeMap<String, f32>,
}

type Loaded = Option<(String, bool)>;

/// Which phone sent a change, and its number for it.
#[derive(Clone, Copy)]
pub struct Sender {
    pub phone: u64,
    pub seq: u64,
}

struct Phone {
    id: u64,
    post: post::Sender<Arc<str>>,
    muted: bool,
}

struct State {
    kept: Kept,
    rigs: Vec<SavedRig>,
    /// The capture the amp stage holds: its key and whether it is the light size.
    loaded: Loaded,
    commands: Producer<Command>,
    phones: Vec<Phone>,
    next_phone: u64,
    changed: Option<Instant>,
    interface: std::result::Result<Running, String>,
}

pub struct Control {
    state: Mutex<State>,
    stats: Arc<Stats>,
    folder: PathBuf,
    load: mpsc::Sender<(String, bool)>,
    targets: mpsc::Sender<Option<Target>>,
    /// Whoever is waiting to hear whether an output opened.
    opening: Mutex<Option<oneshot::Sender<Result>>>,
    /// Only one output is chosen at a time.
    choosing: tokio::sync::Mutex<()>,
    bluetooth: Bluetooth,
}

/// The parts of [`Control`] that threads of their own take on.
pub struct Chores {
    pub load: mpsc::Receiver<(String, bool)>,
    pub targets: mpsc::Receiver<Option<Target>>,
    pub side: Consumer<f32>,
}

pub(crate) fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere leaves settings that are still worth playing with.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn send(&mut self, mut command: Command) {
        // The sound thread empties the queue every block, so a full one clears at once.
        for _ in 0..2000 {
            match self.commands.push(command) {
                Ok(()) => return,
                Err(rtrb::PushError::Full(back)) => command = back,
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        eprintln!("The sound thread has stopped listening.");
    }

    /// Tell every phone, except perhaps the one that already knows.
    fn tell(&mut self, message: &Value, except: Option<u64>) {
        let text: Arc<str> = message.to_string().into();
        // A phone too slow to keep up is dropped. It connects again and gets everything.
        self.phones
            .retain(|p| Some(p.id) == except || p.post.try_send(text.clone()).is_ok());
    }

    /// Tell a phone that everything it hears from here on is newer than its change. This must
    /// be done while the change is made, or news from another phone could slip in between.
    fn acknowledge(&mut self, from: Option<Sender>) -> Option<u64> {
        let from = from?;
        let text: Arc<str> = json!({ "ack": from.seq }).to_string().into();
        self.phones
            .retain(|p| p.id != from.phone || p.post.try_send(text.clone()).is_ok());
        Some(from.phone)
    }

    /// Move one control to what `change` makes of its value now, and tell all phones but one.
    fn set(&mut self, except: Option<u64>, id: u32, param: usize, change: impl Fn(f32) -> f32) {
        let Some(stage) = self.kept.rig.stage(id) else {
            return;
        };
        let Some(range) = Kind::from_key(&stage.kind).and_then(|k| k.params().get(param)) else {
            return;
        };
        let value = change(stage.p[param]);
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(range.min, range.max);
        if stage.p[param] == value {
            return;
        }
        stage.p[param] = value;
        self.send(Command::Set(id, param, value));
        self.tell(&json!({ "set": [id, param, value] }), except);
        self.touch();
    }

    fn mute(&mut self) {
        let on = self.phones.iter().any(|p| p.muted);
        self.send(Command::Mute(on));
    }

    fn touch(&mut self) {
        self.changed.get_or_insert_with(Instant::now);
    }
}

impl Control {
    pub fn new(folder: &Path, remote: Remote) -> Result<(Arc<Self>, Chores, Leftovers)> {
        for part in ["captures/amp", "cabs"] {
            let path = folder.join(part);
            std::fs::create_dir_all(&path)
                .map_err(|e| format!("could not make {}: {e}", path.display()))?;
        }
        let mut kept: Kept = read(&folder.join("now.json")).unwrap_or_default();
        kept.rig = kept.rig.checked().unwrap_or_default();
        let rigs: Vec<SavedRig> = read(&folder.join("rigs.json")).unwrap_or_default();
        let (load, load_out) = mpsc::channel();
        let (targets, targets_out) = mpsc::channel();
        let control = Arc::new(Self {
            state: Mutex::new(State {
                kept: Kept::default(),
                rigs: rigs.into_iter().filter_map(|r| r.checked().ok()).collect(),
                loaded: None,
                commands: remote.commands,
                phones: Vec::new(),
                next_phone: 0,
                changed: None,
                interface: Err("Starting".into()),
            }),
            stats: remote.stats,
            folder: folder.into(),
            load,
            targets,
            opening: Mutex::new(None),
            choosing: tokio::sync::Mutex::new(()),
            bluetooth: Bluetooth::default(),
        });
        {
            let mut state = held(&control.state);
            // The chain starts as just its two ends.
            let ends = SavedRig::default().stages;
            let ends = [&ends[..1], &ends[ends.len() - 1..]].concat();
            state.kept = kept;
            // Always begin on the interface; the last output is tried once everything runs.
            let start = state.kept.volumes.get(MAIN).copied();
            if state.kept.output != MAIN && !state.kept.output.is_empty() {
                let (last, volume) = (state.kept.output.clone(), *state.kept.rig.volume());
                state.kept.volumes.insert(last, volume);
                *state.kept.rig.volume() = start.unwrap_or(FIRST_VOLUME);
            }
            let rig = state.kept.rig.clone();
            control.play(&mut state, &ends, rig);
        }
        let chores = Chores {
            load: load_out,
            targets: targets_out,
            side: remote.side,
        };
        let leftovers = Leftovers {
            trash: remote.trash,
            blank: remote.blank,
            taken: remote.taken,
        };
        Ok((control, chores, leftovers))
    }

    /// Make `next` the rig that plays, starting from the chain `from`.
    fn play(&self, state: &mut State, from: &[crate::saved::SavedStage], mut next: SavedRig) {
        if self.file(Shelf::Captures, &next.amp).is_none() {
            next.amp = BUILT_IN[0].0.into();
        }
        next.cab = next.cab.filter(|key| self.file(Shelf::Cabs, key).is_some());
        let mut new_cab = next.cab != state.kept.rig.cab;
        for step in steps(from, &next.stages) {
            let command = match step {
                Step::Remove(id) => Command::Remove(id),
                Step::Move(id, at) => Command::Move(id, at),
                Step::Set(id, param, value) => Command::Set(id, param, value),
                Step::On(id, on) => Command::On(id, on),
                Step::Insert(at, id, kind) => {
                    match kind {
                        Kind::Amp => state.loaded = None,
                        Kind::Cab => new_cab = true,
                        _ => {}
                    }
                    Command::Insert(at, Stage::new(id, kind, RATE as f32))
                }
            };
            state.send(command);
        }
        if let (true, Some(id)) = (new_cab, next.find(Kind::Cab)) {
            let samples = next.cab.as_ref().and_then(|key| self.cab(key));
            let ir = samples.map_or(Vec::new(), |s| impulse_response(&s));
            state.send(Command::Cab(id, ir));
        }
        state.kept.rig = next;
        self.want_amp(state);
        state.touch();
    }

    /// Have the right capture loaded, on another thread because it takes a while.
    fn want_amp(&self, state: &State) {
        let rig = &state.kept.rig;
        let want = (rig.amp.clone(), rig.light);
        if rig.find(Kind::Amp).is_some() && state.loaded.as_ref() != Some(&want) {
            let _ = self.load.send(want);
        }
    }

    /// Load captures as they are asked for. Never returns.
    pub fn load_amps(&self, asked: mpsc::Receiver<(String, bool)>) {
        while let Ok(mut want) = asked.recv() {
            // Only the newest wish matters.
            while let Ok(newer) = asked.try_recv() {
                want = newer;
            }
            if held(&self.state).loaded.as_ref() == Some(&want) {
                continue;
            }
            let unit = self.bytes(&want.0).and_then(|b| amp_unit(&b, want.1));
            let mut state = held(&self.state);
            let rig = &state.kept.rig;
            if (&rig.amp, rig.light) != (&want.0, want.1) {
                continue; // changed its mind while loading
            }
            let Some(id) = rig.find(Kind::Amp) else {
                continue;
            };
            match unit {
                Ok(unit) => {
                    state.send(Command::Amp(id, unit));
                    state.loaded = Some(want);
                }
                Err(why) => {
                    let back = state.loaded.clone();
                    let (amp, light) = back.unwrap_or((BUILT_IN[0].0.into(), false));
                    let bad = std::mem::replace(&mut state.kept.rig.amp, amp);
                    state.kept.rig.light = light;
                    let message = json!({
                        "rig": state.kept.rig,
                        "say": format!("{bad} will not load: {why}"),
                    });
                    state.tell(&message, None);
                    self.want_amp(&state);
                }
            }
        }
    }

    /* ---- Phones ---- */

    /// A phone has connected. Returns its id, and what it should hear from now on.
    pub fn join(&self) -> (u64, post::Receiver<Arc<str>>) {
        let shelves = [self.shelf(Shelf::Captures), self.shelf(Shelf::Cabs)];
        let (post, inbox) = post::channel(256);
        let mut state = held(&self.state);
        let id = state.next_phone;
        state.next_phone += 1;
        let hello = json!({
            "rig": state.kept.rig,
            "rigs": state.rigs,
            "captures": shelves[0],
            "cabs": shelves[1],
            "status": self.status(&state),
        });
        let _ = post.try_send(hello.to_string().into()); // it is empty, so there is room
        state.phones.push(Phone {
            id,
            post,
            muted: false,
        });
        (id, inbox)
    }

    /// A phone has gone, perhaps without saying so. It must not leave the box muted.
    pub fn leave(&self, phone: u64) {
        let mut state = held(&self.state);
        state.phones.retain(|p| p.id != phone);
        state.mute();
    }

    pub fn mute(&self, phone: u64, on: bool) {
        let mut state = held(&self.state);
        if let Some(phone) = state.phones.iter_mut().find(|p| p.id == phone) {
            phone.muted = on;
        }
        state.mute();
    }

    /// Move one control.
    pub fn set(&self, from: Option<Sender>, id: u32, param: usize, value: f32) {
        let mut state = held(&self.state);
        let phone = state.acknowledge(from);
        state.set(phone, id, param, |_| value);
    }

    /// Replace the whole rig.
    pub fn use_rig(&self, from: Option<Sender>, rig: SavedRig) {
        let mut state = held(&self.state);
        let phone = state.acknowledge(from);
        let sent = rig.clone();
        match rig.checked() {
            Ok(mut next) => {
                next.keep_ends_of(&state.kept.rig);
                let from = state.kept.rig.stages.clone();
                self.play(&mut state, &from, next);
            }
            Err(why) => eprintln!("Refused a rig from a phone: {why}"),
        }
        // The sender needs telling only if it did not get what it asked for.
        let except = phone.filter(|_| state.kept.rig == sent);
        let message = json!({ "rig": state.kept.rig });
        state.tell(&message, except);
    }

    pub fn save_rig(&self, rig: SavedRig) {
        let Ok(rig) = rig.checked() else { return };
        let mut state = held(&self.state);
        state.rigs.retain(|r| r.name != rig.name);
        state.rigs.insert(0, rig);
        state.rigs.truncate(MAX_RIGS);
        self.rigs_changed(&mut state);
    }

    pub fn forget_rig(&self, name: &str) {
        let mut state = held(&self.state);
        state.rigs.retain(|r| r.name != name);
        self.rigs_changed(&mut state);
    }

    fn rigs_changed(&self, state: &mut State) {
        let message = json!({ "rigs": state.rigs });
        state.tell(&message, None);
        if let Err(why) = write_json(&self.folder.join("rigs.json"), &state.rigs) {
            state.tell(&json!({ "say": why }), None);
        }
    }

    fn turn(&self, knob: Knob, change: impl Fn(f32) -> f32) {
        let mut state = held(&self.state);
        let place = match knob {
            Knob::Volume => Some((OUTPUT, 0)),
            Knob::Amp(param) => state.kept.rig.find(Kind::Amp).map(|id| (id, param)),
        };
        if let Some((id, param)) = place {
            state.set(None, id, param, change);
        }
    }

    /// Something was turned or stepped on.
    pub fn midi(&self, event: Event) {
        match event {
            Event::Knob(knob, turn) => self.turn(knob, |_| knob.value(turn)),
            Event::Turn(knob, clicks) => {
                self.turn(knob, |now| now + knob.click() * f32::from(clicks));
            }
            Event::Scene(scene) => {
                let mut rig = held(&self.state).kept.rig.clone();
                if rig.use_scene(scene) {
                    self.use_rig(None, rig);
                }
            }
            Event::Rig(number) => {
                let rig = held(&self.state).rigs.get(number).cloned();
                if let Some(rig) = rig {
                    self.use_rig(None, rig);
                }
            }
        }
    }

    /* ---- Captures and cabinets ---- */

    /// Where something is kept, if there is such a thing. Built-in captures have an empty path.
    fn file(&self, shelf: Shelf, key: &str) -> Option<PathBuf> {
        if shelf == Shelf::Captures && BUILT_IN.iter().any(|(k, ..)| *k == key) {
            return Some(PathBuf::new());
        }
        self.place(shelf, key).ok().filter(|path| path.is_file())
    }

    /// Where something with this key belongs. Keys come from phones, so they are not trusted.
    fn place(&self, shelf: Shelf, key: &str) -> Result<PathBuf> {
        let (kind, name) = key.split_once(':').unwrap_or_default();
        let safe = !name.is_empty()
            && name.len() <= 150
            && !name.starts_with('.')
            && !name.contains(|c: char| c == '/' || c == '\\' || c.is_control());
        match (shelf, kind) {
            _ if !safe => Err("that file name cannot be used".into()),
            (Shelf::Captures, "amp") => Ok(self
                .folder
                .join("captures/amp")
                .join(name.to_string() + ".nam")),
            (Shelf::Captures, "file") => Ok(self.folder.join("captures").join(name)),
            (Shelf::Cabs, "file") => Ok(self.folder.join("cabs").join(name.to_string() + ".f32")),
            _ => Err("that file name cannot be used".into()),
        }
    }

    /// Everything on a shelf, by name.
    pub fn shelf(&self, shelf: Shelf) -> Vec<Entry> {
        let (folders, mut found): (&[_], _) = match shelf {
            Shelf::Cabs => (&[("cabs", "file")], Vec::new()),
            Shelf::Captures => (
                &[("captures", "file"), ("captures/amp", "amp")],
                BUILT_IN
                    .iter()
                    .map(|(key, name, bytes)| Entry {
                        key: (*key).into(),
                        name: (*name).into(),
                        mine: false,
                        sizes: sizes(bytes),
                    })
                    .collect(),
            ),
        };
        for (folder, kind) in folders {
            let files = std::fs::read_dir(self.folder.join(folder));
            let mut entries: Vec<Entry> = files
                .into_iter()
                .flatten()
                .flatten()
                .filter(|file| file.path().is_file())
                .filter_map(|file| {
                    let full = file.file_name().into_string().ok()?;
                    let (name, ending) = full.rsplit_once('.')?;
                    let known = match shelf {
                        Shelf::Cabs => ending == "f32",
                        Shelf::Captures => ending.eq_ignore_ascii_case("nam") || ending == "json",
                    };
                    let whole = *kind == "file" && shelf == Shelf::Captures;
                    (known && !full.starts_with('.')).then(|| Entry {
                        key: format!("{kind}:{}", if whole { &full } else { name }),
                        name: name.into(),
                        mine: true,
                        sizes: shelf == Shelf::Captures && sizes(&beginning(&file.path())),
                    })
                })
                .collect();
            entries.sort_by_key(|e| e.name.to_lowercase());
            found.extend(entries);
        }
        found
    }

    fn bytes(&self, key: &str) -> Result<Vec<u8>> {
        if let Some((.., bytes)) = BUILT_IN.iter().find(|(k, ..)| *k == key) {
            return Ok(bytes.to_vec());
        }
        let path = self.place(Shelf::Captures, key)?;
        std::fs::read(path).map_err(|e| e.to_string())
    }

    fn cab(&self, key: &str) -> Option<Vec<f32>> {
        let raw = std::fs::read(self.place(Shelf::Cabs, key).ok()?).ok()?;
        Some(samples(&raw))
    }

    /// Keep a capture or cabinet recording a phone has sent. Slow: a capture is tried first.
    pub fn add(&self, shelf: Shelf, key: &str, bytes: &[u8]) -> Result {
        let path = self.place(shelf, key)?;
        match shelf {
            Shelf::Captures => {
                let ending = path.extension().unwrap_or_default();
                if !ending.eq_ignore_ascii_case("nam") && ending != "json" {
                    return Err("a capture's name must end in .nam".into());
                }
                amp_unit(bytes, false)?;
            }
            Shelf::Cabs => {
                let sound = samples(bytes);
                if sound.is_empty() || sound.len() > MAX_CAB || !bytes.len().is_multiple_of(4) {
                    return Err("that is not a cabinet recording".into());
                }
            }
        }
        write(&path, bytes)?;
        let list = self.shelf(shelf);
        let mut state = held(&self.state);
        // If this replaces something in use, use the new one.
        let rig = &state.kept.rig;
        if shelf == Shelf::Captures && rig.amp == key {
            state.loaded = None;
            self.want_amp(&state);
        } else if shelf == Shelf::Cabs && rig.cab.as_deref() == Some(key) {
            if let Some(id) = rig.find(Kind::Cab) {
                state.send(Command::Cab(id, impulse_response(&samples(bytes))));
            }
        }
        state.tell(&shelf_message(shelf, &list), None);
        Ok(())
    }

    /// A file as it was loaded. What is built in cannot be copied.
    pub fn copy(&self, shelf: Shelf, key: &str) -> Result<Vec<u8>> {
        std::fs::read(self.place(shelf, key)?).map_err(|e| e.to_string())
    }

    pub fn delete(&self, shelf: Shelf, key: &str) -> Result {
        let path = self.place(shelf, key)?;
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
        let list = self.shelf(shelf);
        let mut state = held(&self.state);
        let rig = &state.kept.rig;
        if rig.amp == key || rig.cab.as_deref() == Some(key) {
            // `play` puts something that exists in its place.
            let (from, next) = (rig.stages.clone(), rig.clone());
            self.play(&mut state, &from, next);
            let message = json!({ "rig": state.kept.rig });
            state.tell(&message, None);
        }
        state.tell(&shelf_message(shelf, &list), None);
        Ok(())
    }

    /* ---- Outputs ---- */

    /// The interface has started or stopped working.
    pub fn interface(&self, now: std::result::Result<Running, String>) {
        let mut state = held(&self.state);
        if state.interface == now {
            return;
        }
        match &now {
            Ok(r) => println!("Playing through {}, {} samples at a time.", r.name, r.block),
            Err(why) => println!("{why}. Trying again until it works."),
        }
        state.interface = now;
        let status = json!({ "status": self.status(&state), "outputs": true });
        state.tell(&status, None);
    }

    pub async fn outputs(&self) -> Vec<Output> {
        let speakers = self.bluetooth.speakers().await;
        let found = tokio::task::spawn_blocking(cards).await.unwrap_or_default();
        let state = held(&self.state);
        let current = state.output().to_string();
        let interface = state.interface.as_ref().ok();
        let mut list = vec![Output {
            id: MAIN.into(),
            name: interface.map_or("Audio interface (not connected)".into(), |r| r.name.clone()),
            kind: "wired",
            current: false,
            state: None,
        }];
        let others = found.into_iter();
        // The Pi's HDMI sockets are cards too, but take a format of their own.
        let others = others.filter(|c| {
            // One card can have several outputs, but not play through two at once. On the audio
            // board the other one also feeds the SEND jack.
            interface.is_none_or(|r| card_of(&r.pcm) != card_of(&c.pcm))
                && !c.name.to_lowercase().contains("hdmi")
        });
        list.extend(others.map(|card| Output {
            id: card.pcm,
            name: card.name,
            kind: "wired",
            current: false,
            state: None,
        }));
        list.extend(speakers.into_iter().map(|s| Output {
            id: format!("bt:{}", s.address),
            name: s.name,
            kind: "bluetooth",
            current: false,
            state: Some(match (s.connected, s.paired) {
                (true, _) => "connected",
                (_, true) => "paired",
                _ => "found",
            }),
        }));
        for output in &mut list {
            output.current = output.id == current;
        }
        list
    }

    pub async fn scan(&self) -> Result {
        self.bluetooth.scan().await
    }

    /// Move the sound to another output, pairing and connecting first if that is needed.
    pub async fn choose(&self, id: &str) -> Result {
        let _alone = self.choosing.lock().await;
        if id == MAIN {
            self.move_to(MAIN);
            let _ = self.targets.send(None);
            return Ok(());
        }
        // Only what was listed, because an ALSA name can mean almost anything.
        let list = self.outputs().await;
        let output = list.iter().find(|o| o.id == id);
        let output = output.ok_or("it is no longer there")?;
        if output.current {
            return Ok(());
        }
        let target = match id.strip_prefix("bt:") {
            Some(address) => {
                self.bluetooth.connect(address).await?;
                Target {
                    pcm: format!("bluealsa:DEV={address},PROFILE=a2dp"),
                    bluetooth: true,
                }
            }
            None => Target {
                pcm: id.into(),
                bluetooth: false,
            },
        };
        let (answer, opened) = oneshot::channel();
        *held(&self.opening) = Some(answer);
        // Leaves whichever other output was open.
        let _ = self.targets.send(Some(target));
        match opened.await {
            Ok(Ok(())) => {
                self.move_to(id);
                Ok(())
            }
            other => {
                self.move_to(MAIN);
                Err(match other {
                    Ok(Err(why)) => why,
                    _ => "the sound could not be moved".into(),
                })
            }
        }
    }

    /// Point the sound at an output that is ready, at the volume it was last used at.
    fn move_to(&self, id: &str) {
        let mut state = held(&self.state);
        let was = state.output().to_string();
        if was == id {
            return;
        }
        let volume = *state.kept.rig.volume();
        state.kept.volumes.insert(was, volume);
        let next = state.kept.volumes.get(id).copied();
        let next = next.unwrap_or(volume.min(FIRST_VOLUME));
        *state.kept.rig.volume() = next;
        state.kept.output = id.into();
        // The sound thread goes silent for the move, and the volume changes before it returns.
        state.send(Command::Side(id != MAIN));
        state.send(Command::Set(OUTPUT, 0, next));
        state.tell(&json!({ "set": [OUTPUT, 0, next], "outputs": true }), None);
        state.touch();
    }

    /// Whether the output that was asked for opened.
    pub fn output_opened(&self, result: Result) {
        if let Some(answer) = held(&self.opening).take() {
            let _ = answer.send(result);
        }
    }

    /// The output in use has gone, so carry on through the interface.
    pub fn output_failed(&self, why: &str) {
        println!("Output lost: {why}");
        self.move_to(MAIN);
        let message = json!({ "say": "That output disconnected. Playing through the interface." });
        held(&self.state).tell(&message, None);
    }

    /// Go back to the output used last time.
    pub async fn resume_output(&self, id: &str) {
        if let Err(why) = self.choose(id).await {
            println!("Could not go back to the last output: {why}");
        }
    }

    /* ---- Housekeeping ---- */

    /// The output saved from last time, if it was not the interface. Call before anything
    /// else moves the sound.
    pub fn last_output(&self) -> Option<String> {
        let mut state = held(&self.state);
        let last = std::mem::replace(&mut state.kept.output, MAIN.into());
        (!last.is_empty() && last != MAIN).then_some(last)
    }

    fn status(&self, state: &State) -> Value {
        let share = |x: &std::sync::atomic::AtomicU32| f64::from(x.load(Relaxed)) / 1000.0;
        let mut status = json!({
            "load": share(&self.stats.load),
            "worst": share(&self.stats.worst),
            "dropouts": self.stats.dropouts.load(Relaxed),
        });
        match &state.interface {
            Ok(r) => {
                status["interface"] = json!(r.name);
                status["held"] = json!(r.held as f64 * 1000.0 / f64::from(RATE));
            }
            Err(why) => status["problem"] = json!(why),
        }
        status
    }

    /// Tell phones how the box is doing. Called about once a second.
    pub fn report(&self) {
        let mut state = held(&self.state);
        if !state.phones.is_empty() {
            let message = json!({ "status": self.status(&state) });
            state.tell(&message, None);
        }
    }

    /// Save settings that have settled, or all of them if `now`.
    pub fn save(&self, now: bool) {
        let kept = {
            let mut state = held(&self.state);
            if !state.changed.is_some_and(|t| now || t.elapsed() > SETTLE) {
                return;
            }
            state.changed = None;
            state.kept.clone()
        };
        if let Err(why) = write_json(&self.folder.join("now.json"), &kept) {
            eprintln!("{why}");
        }
    }
}

impl State {
    fn output(&self) -> &str {
        match self.kept.output.as_str() {
            "" => MAIN,
            id => id,
        }
    }
}

/// What the sound thread hands back, for [`tidy_up`](crate::server::tidy_up).
pub struct Leftovers {
    pub trash: Consumer<Trash>,
    pub blank: Producer<Picture>,
    pub taken: Consumer<Picture>,
}

fn shelf_message(shelf: Shelf, list: &[Entry]) -> Value {
    match shelf {
        Shelf::Captures => json!({ "captures": list }),
        Shelf::Cabs => json!({ "cabs": list }),
    }
}

/// Make a capture ready to play, in its light size if it has one and that is wanted.
fn amp_unit(bytes: &[u8], light: bool) -> Result<AmpUnit> {
    let mut engine = amp_engine::load_bytes(bytes).map_err(|e| e.to_string())?;
    if engine.sample_rate() != f64::from(RATE) {
        return Err(format!(
            "it was captured at {} Hz and the box runs at {RATE} Hz",
            engine.sample_rate()
        ));
    }
    engine.set_size(if light { 0.0 } else { 1.0 });
    Ok(AmpUnit::new(engine))
}

/// Whether a capture file holds several sizes. It says so near the top.
fn sizes(bytes: &[u8]) -> bool {
    let top = &bytes[..bytes.len().min(400)];
    String::from_utf8_lossy(top).contains("SlimmableContainer")
}

fn beginning(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut top = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(400).read_to_end(&mut top);
    }
    top
}

fn samples(raw: &[u8]) -> Vec<f32> {
    raw.as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read(path).ok()?;
    match serde_json::from_slice(&text) {
        Ok(value) => Some(value),
        Err(why) => {
            // Keep it, in case it can be mended by hand.
            eprintln!("{} is damaged ({why}); starting fresh.", path.display());
            let _ = std::fs::rename(path, path.with_extension("damaged"));
            None
        }
    }
}

/// Write a file so that pulling the plug leaves either the old one or the new one.
fn write(path: &Path, bytes: &[u8]) -> Result {
    use std::io::Write;
    let part = path.with_extension("part");
    let done = std::fs::File::create(&part).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&part, path)
    });
    done.map_err(|e| format!("could not save {}: {e}", path.display()))
}

fn write_json(path: &Path, value: &impl Serialize) -> Result {
    let text = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    write(path, &text)
}
