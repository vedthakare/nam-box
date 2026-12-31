//! A rig as it is saved and sent to phones, and how to get from one rig to another.

use rig::{Kind, MAX_STAGES};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// The two fixed ends always have these ids.
pub const INPUT: u32 = 0;
pub const OUTPUT: u32 = 1;
/// So do the amp and the cab, wherever they stand. The page relies on it.
pub const AMP: u32 = 2;
pub const CAB: u32 = 3;
const NAME_LEN: usize = 28;
/// Clean, rhythm and lead.
pub const SCENES: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedRig {
    pub name: String,
    /// Which capture the amp uses.
    pub amp: String,
    /// Use the smallest size of a capture that holds several.
    #[serde(default)]
    pub light: bool,
    /// Which cabinet recording the cab uses, or none for the built-in one.
    #[serde(default)]
    pub cab: Option<String>,
    pub stages: Vec<SavedStage>,
    /// Which scene is playing.
    #[serde(default)]
    pub scene: usize,
    /// Settings for the same stages, by stage id. The one for the scene that is playing is
    /// out of date until you leave it. Empty if the rig has none.
    #[serde(default)]
    pub scenes: Vec<BTreeMap<u32, Setting>>,
}

/// How one stage is set in a scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub on: bool,
    pub p: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedStage {
    pub id: u32,
    pub kind: String,
    pub on: bool,
    /// One value for each control.
    pub p: Vec<f32>,
}

impl SavedStage {
    pub fn new(id: u32, kind: Kind) -> Self {
        Self {
            id,
            kind: kind.key(),
            on: true,
            p: kind.params().iter().map(|p| p.default).collect(),
        }
    }
}

impl Default for SavedRig {
    fn default() -> Self {
        let stages = [
            (INPUT, Kind::Input),
            (10, Kind::Gate),
            (AMP, Kind::Amp),
            (CAB, Kind::Cab),
            (11, Kind::Room),
            (OUTPUT, Kind::Output),
        ];
        let stages = stages.map(|(id, kind)| SavedStage::new(id, kind)).into();
        Self {
            name: "Plugged in".into(),
            amp: "a2".into(),
            light: false,
            cab: None,
            stages,
            scene: 0,
            scenes: Vec::new(),
        }
    }
}

/// Give a stage the right number of values, all in range.
fn tidy(kind: Kind, p: &mut Vec<f32>) {
    let params = kind.params();
    p.truncate(params.len());
    for (i, param) in params.iter().enumerate() {
        match p.get_mut(i) {
            Some(v) if v.is_finite() => *v = v.clamp(param.min, param.max),
            Some(v) => *v = param.default,
            None => p.push(param.default),
        }
    }
}

impl SavedRig {
    /// Refuse a rig that could not be played, and pull stray values into range.
    pub fn checked(mut self) -> Result<Self, String> {
        self.name = self.name.chars().take(NAME_LEN).collect();
        let count = self.stages.len();
        if !(2..=MAX_STAGES).contains(&count) {
            return Err(format!("a rig cannot have {count} stages"));
        }
        let mut ids = HashSet::new();
        for (i, stage) in self.stages.iter_mut().enumerate() {
            let kind = Kind::from_key(&stage.kind)
                .ok_or_else(|| format!("there is no stage called {}", stage.kind))?;
            if !ids.insert(stage.id) {
                return Err("two stages have the same id".into());
            }
            let end = (i == 0 && kind == Kind::Input) || (i == count - 1 && kind == Kind::Output);
            if kind.is_end() != end || (i == 0 || i == count - 1) != end {
                return Err("a rig runs from the guitar to the speaker".into());
            }
            let own = match kind {
                Kind::Input => Some(INPUT),
                Kind::Output => Some(OUTPUT),
                Kind::Amp => Some(AMP),
                Kind::Cab => Some(CAB),
                _ => None,
            };
            // Ids are unique, so this also means at most one amp and one cab.
            if own.map_or(stage.id <= CAB, |id| id != stage.id) {
                return Err(format!("{} cannot have the id {}", stage.kind, stage.id));
            }
            tidy(kind, &mut stage.p);
        }
        if self.scenes.len() != SCENES || self.scene >= SCENES {
            (self.scene, self.scenes) = (0, Vec::new());
        }
        for scene in &mut self.scenes {
            let old = std::mem::take(scene);
            for (id, mut setting) in old {
                let stage = self.stages.iter().find(|s| s.id == id);
                let kind = stage.and_then(|s| Kind::from_key(&s.kind));
                if let Some(kind) = kind.filter(|k| !k.is_end()) {
                    tidy(kind, &mut setting.p);
                    scene.insert(id, setting);
                }
            }
        }
        Ok(self)
    }

    pub fn stage(&mut self, id: u32) -> Option<&mut SavedStage> {
        self.stages.iter_mut().find(|s| s.id == id)
    }

    /// The id of the first stage of this kind.
    pub fn find(&self, kind: Kind) -> Option<u32> {
        let key = kind.key();
        self.stages.iter().find(|s| s.kind == key).map(|s| s.id)
    }

    /// Main volume, in dB.
    pub fn volume(&mut self) -> &mut f32 {
        let last = self.stages.len() - 1;
        &mut self.stages[last].p[0]
    }

    /// Volume belongs to the room and input trim to the guitar, so a new rig keeps both.
    pub fn keep_ends_of(&mut self, old: &SavedRig) {
        for (ours, theirs) in [(0, 0), (self.stages.len() - 1, old.stages.len() - 1)] {
            self.stages[ours].p.clone_from(&old.stages[theirs].p);
        }
    }

    /// Switch to another scene, remembering how this one was left. `false` if there is none.
    pub fn use_scene(&mut self, scene: usize) -> bool {
        if scene >= self.scenes.len() || scene == self.scene {
            return false;
        }
        let last = self.stages.len() - 1;
        self.scenes[self.scene] = self.stages[1..last]
            .iter()
            .map(|s| {
                (
                    s.id,
                    Setting {
                        on: s.on,
                        p: s.p.clone(),
                    },
                )
            })
            .collect();
        self.scene = scene;
        for stage in &mut self.stages[1..last] {
            if let Some(setting) = self.scenes[scene].get(&stage.id) {
                stage.on = setting.on;
                stage.p.clone_from(&setting.p);
            }
        }
        true
    }
}

/// One change to the running chain.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Remove(u32),
    Insert(usize, u32, Kind),
    Move(u32, usize),
    Set(u32, usize, f32),
    On(u32, bool),
}

/// The changes that turn the chain `from` into `to`. Both must have been checked.
pub fn steps(from: &[SavedStage], to: &[SavedStage]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut order: Vec<&SavedStage> = Vec::new();
    for had in from {
        if to.iter().any(|s| s.id == had.id && s.kind == had.kind) {
            order.push(had);
        } else {
            steps.push(Step::Remove(had.id));
        }
    }
    for (i, want) in to.iter().enumerate() {
        let had = order.iter().position(|s| s.id == want.id);
        let had = match had {
            Some(at) => {
                let had = order.remove(at);
                order.insert(i, had);
                if at != i {
                    steps.push(Step::Move(want.id, i));
                }
                Some(had)
            }
            None => {
                let Some(kind) = Kind::from_key(&want.kind) else {
                    continue;
                };
                steps.push(Step::Insert(i, want.id, kind));
                order.insert(i, want);
                None
            }
        };
        for (n, &value) in want.p.iter().enumerate() {
            if had.is_none_or(|h| h.p[n] != value) {
                steps.push(Step::Set(want.id, n, value));
            }
        }
        if had.is_none_or(|h| h.on) != want.on {
            steps.push(Step::On(want.id, want.on));
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_rig(seed: &mut u64) -> SavedRig {
        let mut dice = |n: u64| {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*seed >> 33) % n
        };
        let mut rig = SavedRig::default();
        let end = rig.stages.pop().unwrap();
        rig.stages.truncate(1);
        for _ in 0..dice(12) {
            let id = 10 + dice(16) as u32;
            let kind = [Kind::Boost, Kind::Drive, Kind::Echo][dice(3) as usize];
            if rig.stage(id).is_none() {
                let mut stage = SavedStage::new(id, kind);
                stage.on = dice(2) == 0;
                stage.p[0] = 12.0 + dice(9) as f32;
                rig.stages.push(stage);
            }
        }
        rig.stages.push(end);
        rig.checked().unwrap()
    }

    /// What the running chain does with a step.
    fn follow(chain: &mut Vec<SavedStage>, step: Step) {
        let at = |chain: &[SavedStage], id| chain.iter().position(|s| s.id == id).unwrap();
        match step {
            Step::Remove(id) => drop(chain.remove(at(chain, id))),
            Step::Insert(i, id, kind) => chain.insert(i, SavedStage::new(id, kind)),
            Step::Move(id, i) => {
                let stage = chain.remove(at(chain, id));
                chain.insert(i, stage);
            }
            Step::Set(id, n, v) => {
                let i = at(chain, id);
                chain[i].p[n] = v;
            }
            Step::On(id, on) => {
                let i = at(chain, id);
                chain[i].on = on;
            }
        }
    }

    #[test]
    fn steps_lead_from_any_rig_to_any_other() {
        let mut seed = 1;
        let mut from = random_rig(&mut seed);
        for _ in 0..2000 {
            let to = random_rig(&mut seed);
            let mut chain = from.stages.clone();
            for step in steps(&from.stages, &to.stages) {
                follow(&mut chain, step);
            }
            assert_eq!(chain, to.stages);
            from = to;
        }
        assert_eq!(steps(&from.stages, &from.stages), []);
    }

    #[test]
    fn rigs_that_cannot_play_are_refused() {
        let good = SavedRig::default();
        assert_eq!(good.clone().checked().as_ref(), Ok(&good));
        let broken: [fn(&mut SavedRig); 7] = [
            |r| r.stages.clear(),
            |r| r.stages[1].kind = "kazoo".into(),
            |r| r.stages[1].id = r.stages[2].id,
            |r| r.stages[1] = SavedStage::new(9, Kind::Amp),
            |r| r.stages.swap(0, 1),
            |r| drop(r.stages.pop()),
            |r| r.stages = (9..26).map(|i| SavedStage::new(i, Kind::Boost)).collect(),
        ];
        for (i, damage) in broken.iter().enumerate() {
            let mut rig = good.clone();
            damage(&mut rig);
            assert!(rig.checked().is_err(), "case {i}");
        }
    }

    #[test]
    fn a_scene_remembers_how_it_was_left() {
        let mut rig = SavedRig::default();
        assert!(!rig.use_scene(1), "it has no scenes yet");
        let quiet = Setting {
            on: false,
            p: vec![-20.0],
        };
        rig.scenes = vec![
            BTreeMap::new(),
            BTreeMap::from([(AMP, quiet)]),
            BTreeMap::new(),
        ];
        let mut rig = rig.checked().unwrap();
        rig.stage(AMP).unwrap().p[0] = 9.0;
        *rig.volume() = -30.0;
        assert!(rig.use_scene(1));
        let amp = rig.stage(AMP).unwrap();
        assert_eq!(
            (amp.on, amp.p.as_slice()),
            (false, &[-20.0, 0.0, 0.0, 0.0, 0.0][..])
        );
        assert!(rig.use_scene(0));
        let amp = rig.stage(AMP).unwrap();
        assert_eq!((amp.on, amp.p[0]), (true, 9.0));
        assert_eq!(*rig.volume(), -30.0);
    }

    #[test]
    fn stray_values_are_pulled_into_range() {
        let mut rig = SavedRig::default();
        rig.stages[1].p = vec![1e9];
        rig.stages[2].p[0] = f32::NAN;
        let rig = rig.checked().unwrap();
        assert_eq!(rig.stages[1].p, [-20.0, 120.0]);
        assert_eq!(rig.stages[2].p[0], 0.0);
    }
}
