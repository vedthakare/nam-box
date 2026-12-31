//! What stages exist and what their controls do. The UI draws itself from this.

/// Most controls any stage has.
pub const MAX_PARAMS: usize = 5;

/// One control. The first control of every stage is the one shown when it is folded.
pub struct Param {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    /// Spread values evenly by ratio instead of by difference, for times and frequencies.
    pub log: bool,
}

const fn param(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Param {
    Param {
        name,
        min,
        max,
        default,
        unit,
        log: false,
    }
}

const fn log(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Param {
    Param {
        log: true,
        ..param(name, min, max, default, unit)
    }
}

macro_rules! kinds {
    ($($kind:ident $name:literal $about:literal [$($param:expr),* $(,)?])*) => {
        /// A type of stage. The numbers are used across the UI boundary.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Kind { $($kind),* }

        impl Kind {
            pub const ALL: &'static [Kind] = &[$(Kind::$kind),*];

            pub fn name(self) -> &'static str {
                match self { $(Kind::$kind => $name),* }
            }

            /// One line for the person choosing it.
            pub fn about(self) -> &'static str {
                match self { $(Kind::$kind => $about),* }
            }

            pub fn params(self) -> &'static [Param] {
                match self { $(Kind::$kind => {
                    const P: &[Param] = &[$($param),*];
                    P
                }),* }
            }
        }
    };
}

kinds! {
    Input "Guitar" "Your guitar" [param("Trim", -24.0, 24.0, 0.0, "dB")]
    Gate "Gate" "Silences hum between notes" [
        param("Threshold", -80.0, -20.0, -58.0, "dB"),
        log("Release", 20.0, 800.0, 120.0, "ms"),
    ]
    Boost "Boost" "More level, same tone, to push whatever comes next" [
        param("Gain", 0.0, 30.0, 10.0, "dB"),
    ]
    Drive "Drive" "Warm overdrive that keeps your picking" [
        param("Gain", 0.0, 48.0, 22.0, "dB"),
        param("Tone", 0.0, 10.0, 5.0, ""),
        param("Level", -24.0, 12.0, 0.0, "dB"),
    ]
    Fuzz "Fuzz" "Everything flattened, long sustain" [
        param("Gain", 12.0, 66.0, 44.0, "dB"),
        param("Tone", 0.0, 10.0, 5.0, ""),
        param("Level", -24.0, 12.0, -4.0, "dB"),
    ]
    Amp "Amp" "A captured amplifier" [
        param("Gain", -24.0, 24.0, 0.0, "dB"),
        param("Bass", -12.0, 12.0, 0.0, "dB"),
        param("Middle", -12.0, 12.0, 0.0, "dB"),
        param("Treble", -12.0, 12.0, 0.0, "dB"),
        param("Level", -24.0, 12.0, 0.0, "dB"),
    ]
    Cab "Cab" "The speaker box, which takes the fizz off an amp" [
        log("High cut", 2000.0, 16000.0, 5200.0, "Hz"),
        log("Low cut", 30.0, 300.0, 80.0, "Hz"),
    ]
    Tone "EQ" "Cut or lift lows, mids and highs" [
        param("Mid", -15.0, 15.0, 0.0, "dB"),
        log("Mid at", 200.0, 4000.0, 800.0, "Hz"),
        param("Low", -15.0, 15.0, 0.0, "dB"),
        param("High", -15.0, 15.0, 0.0, "dB"),
    ]
    Echo "Echo" "Repeats that fade away" [
        param("Mix", 0.0, 100.0, 25.0, "%"),
        log("Time", 40.0, 1200.0, 360.0, "ms"),
        param("Repeats", 0.0, 95.0, 35.0, "%"),
    ]
    Room "Reverb" "Space around the sound" [
        param("Mix", 0.0, 100.0, 20.0, "%"),
        param("Size", 0.0, 10.0, 5.0, ""),
    ]
    Output "Speaker" "What you hear" [param("Volume", -48.0, 12.0, -6.0, "dB")]
}

impl Kind {
    pub fn from_index(index: usize) -> Option<Kind> {
        Self::ALL.get(index).copied()
    }

    /// The name used in saved rigs and by the UI.
    pub fn key(self) -> String {
        format!("{self:?}").to_lowercase()
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        Self::ALL.iter().copied().find(|kind| kind.key() == key)
    }

    /// Whether this is one of the two fixed ends of the chain.
    pub fn is_end(self) -> bool {
        matches!(self, Kind::Input | Kind::Output)
    }
}

/// Everything above as JSON.
pub fn json() -> String {
    let kinds: Vec<String> = Kind::ALL
        .iter()
        .map(|kind| {
            let params: Vec<String> = kind
                .params()
                .iter()
                .map(|p| {
                    format!(
                        r#"{{"name":"{}","min":{},"max":{},"def":{},"unit":"{}","log":{}}}"#,
                        p.name, p.min, p.max, p.default, p.unit, p.log
                    )
                })
                .collect();
            format!(
                r#"{{"key":"{}","name":"{}","about":"{}","end":{},"params":[{}]}}"#,
                kind.key(),
                kind.name(),
                kind.about(),
                kind.is_end(),
                params.join(",")
            )
        })
        .collect();
    format!("[{}]", kinds.join(","))
}
