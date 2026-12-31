use host::control::{Control, Leftovers, Sender, Shelf, MAIN};
use host::midi::{Event, Knob};
use host::player::player;
use host::saved::{SavedRig, SavedStage, OUTPUT};
use rig::Kind;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;

/// A folder that is removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Relaxed);
        let path = std::env::temp_dir().join(format!("nam-host-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A box with its threads running and no sound card.
fn start(folder: &Path) -> (Arc<Control>, Leftovers) {
    let (mut player, remote) = player();
    let (control, chores, leftovers) = Control::new(folder, remote).unwrap();
    std::thread::spawn(move || {
        host::sound::idle(64, |block| {
            player.process(block);
            true
        })
    });
    let loader = control.clone();
    std::thread::spawn(move || loader.load_amps(chores.load));
    (control, leftovers)
}

fn model(name: &str) -> Vec<u8> {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/fixtures/models");
    std::fs::read(models.join(name)).unwrap()
}

/// Everything the phone has been told so far, newest value of each kind.
fn news(inbox: &mut Receiver<Arc<str>>) -> Value {
    let mut all = serde_json::json!({});
    while let Ok(text) = inbox.try_recv() {
        let message: Value = serde_json::from_str(&text).unwrap();
        for (key, value) in message.as_object().unwrap() {
            all[key] = value.clone();
        }
    }
    all
}

fn rig(news: &Value) -> SavedRig {
    serde_json::from_value(news["rig"].clone()).unwrap()
}

/// What a phone that joins now is told.
fn now(control: &Control) -> SavedRig {
    let (id, mut inbox) = control.join();
    control.leave(id);
    rig(&news(&mut inbox))
}

fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let began = Instant::now();
    while !ready() {
        assert!(began.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_change_reaches_the_other_phone_and_not_the_sender() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    let (a, mut inbox_a) = control.join();
    let (_b, mut inbox_b) = control.join();
    let amp = rig(&news(&mut inbox_a)).find(Kind::Amp).unwrap();
    news(&mut inbox_b);
    let from = |seq| Some(Sender { phone: a, seq });
    control.set(from(7), amp, 0, 99.0);
    assert_eq!(news(&mut inbox_a), serde_json::json!({ "ack": 7 }));
    let heard = news(&mut inbox_b);
    assert_eq!(heard, serde_json::json!({ "set": [amp, 0, 24.0] }));

    let mut next = now(&control);
    next.stages.insert(1, SavedStage::new(40, Kind::Fuzz));
    control.use_rig(from(8), next.clone());
    assert_eq!(news(&mut inbox_a), serde_json::json!({ "ack": 8 }));
    assert_eq!(rig(&news(&mut inbox_b)), next);

    // A rig that cannot play changes nothing, and its sender is put right.
    let mut broken = next.clone();
    broken.stages.pop();
    control.use_rig(from(9), broken);
    assert_eq!(rig(&news(&mut inbox_a)), next);
}

#[test]
fn loading_a_rig_keeps_your_volume() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    control.set(None, OUTPUT, 0, -30.0);
    let mut loud = SavedRig::default();
    *loud.volume() = 12.0;
    control.save_rig(loud);
    control.midi(Event::Rig(0));
    assert_eq!(*now(&control).volume(), -30.0);
}

#[test]
fn a_phone_that_vanishes_does_not_leave_the_box_muted() {
    let folder = Folder::new();
    let (mut player, remote) = player();
    let (control, _chores, _rest) = Control::new(&folder.0, remote).unwrap();
    // A guitar as loud as this passes the gate.
    let mut loudest = || {
        let mut sound: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.03).sin() * 0.2).collect();
        sound.chunks_mut(64).for_each(|b| player.process(b));
        sound[12_000..].iter().fold(0f32, |m, s| m.max(s.abs()))
    };
    assert!(loudest() > 0.01);
    let ((a, _inbox_a), (b, _inbox_b)) = (control.join(), control.join());
    control.mute(a, true);
    control.leave(b);
    assert_eq!(loudest(), 0.0);
    control.leave(a);
    assert!(loudest() > 0.01);
}

#[test]
fn knobs_move_the_amp_and_the_volume() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    control.midi(Event::Knob(Knob::Amp(3), 0.0));
    control.midi(Event::Knob(Knob::Volume, 0.0));
    let mut rig = now(&control);
    let amp = rig.find(Kind::Amp).unwrap();
    assert_eq!(rig.stage(amp).unwrap().p[3], -12.0);
    assert_eq!(*rig.volume(), -48.0);
    // An encoder moves on from wherever the app left the control, and stops at the end.
    control.set(None, amp, 0, 5.0);
    control.midi(Event::Turn(Knob::Amp(0), -3));
    control.midi(Event::Turn(Knob::Volume, 2));
    control.midi(Event::Turn(Knob::Amp(3), -1));
    rig = now(&control);
    let p = &rig.stage(amp).unwrap().p;
    assert_eq!((p[0], p[3]), (3.5, -12.0));
    assert_eq!(*rig.volume(), -46.0);
    // With no amp in the rig, its knobs do nothing.
    rig.stages.retain(|s| s.id != amp);
    control.use_rig(None, rig.clone());
    control.midi(Event::Knob(Knob::Amp(0), 1.0));
    assert_eq!(now(&control), rig);
}

#[test]
fn settings_survive_a_restart_and_a_damaged_file_does_not_stop_it() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    let mut rig = SavedRig {
        name: "Mine".into(),
        ..SavedRig::default()
    };
    rig.stages.insert(1, SavedStage::new(40, Kind::Fuzz));
    control.use_rig(None, rig.clone());
    control.save_rig(rig.clone());
    control.save(true);
    let (again, _rest) = start(&folder.0);
    assert_eq!(now(&again), rig);
    again.midi(Event::Rig(0));
    assert_eq!(now(&again), rig);

    std::fs::write(folder.0.join("now.json"), "{\"rig\":").unwrap();
    let (fresh, _rest) = start(&folder.0);
    assert_eq!(now(&fresh), SavedRig::default());
    assert!(folder.0.join("now.damaged").exists());
}

#[test]
fn captures_are_tried_before_they_are_kept() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    let add = |key: &str, bytes: &[u8]| control.add(Shelf::Captures, key, bytes);
    assert!(add("file:bad.nam", b"not a capture").is_err());
    let good = model("lstm.nam");
    for key in [
        "file:../up.nam",
        "file:/etc/x.nam",
        "file:.hidden.nam",
        "file:no-ending",
        "file:",
        "a2",
        "other:x",
        "amp:../../x",
    ] {
        assert!(add(key, &good).is_err(), "{key}");
    }
    assert_eq!(control.shelf(Shelf::Captures).len(), 2);
    add("file:My amp.nam", &good).unwrap();
    add("amp:twin", &good).unwrap();
    let keys: Vec<_> = control.shelf(Shelf::Captures);
    let keys: Vec<_> = keys.iter().map(|e| (e.key.as_str(), e.mine)).collect();
    let mine = [("file:My amp.nam", true), ("amp:twin", true)];
    assert_eq!(keys, [[("a2", false), ("a1", false)], mine].concat());

    // Deleting the one in use goes back to a built-in one.
    let mut rig = now(&control);
    rig.amp = "file:My amp.nam".into();
    control.use_rig(None, rig);
    assert_eq!(now(&control).amp, "file:My amp.nam");
    control.delete(Shelf::Captures, "file:My amp.nam").unwrap();
    assert_eq!(now(&control).amp, "a2");
}

#[test]
fn a_capture_that_stops_loading_is_reported_and_replaced() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    control
        .add(Shelf::Captures, "file:x.nam", &model("lstm.nam"))
        .unwrap();
    std::fs::write(folder.0.join("captures/x.nam"), "gone bad").unwrap();
    let (_, mut inbox) = control.join();
    let mut rig = now(&control);
    rig.amp = "file:x.nam".into();
    control.use_rig(None, rig);
    let mut said = Value::Null;
    wait("told that it failed", || {
        said = news(&mut inbox);
        said["say"].is_string()
    });
    assert!(said["say"].as_str().unwrap().contains("will not load"));
    assert_eq!(said["rig"]["amp"], "a2");
}

#[test]
fn losing_an_output_goes_back_to_the_interface() {
    let folder = Folder::new();
    let (control, _rest) = start(&folder.0);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let list = runtime.block_on(control.outputs());
    assert_eq!((list[0].id.as_str(), list[0].current), (MAIN, true));
    assert!(runtime.block_on(control.choose("hw:999")).is_err());
    let (_, mut inbox) = control.join();
    news(&mut inbox);
    control.output_failed("switched off");
    assert!(news(&mut inbox)["say"].is_string());
}
