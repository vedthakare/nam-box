//! Plain functions that `ui/web/engine.js` calls. One WebAssembly instance holds one rig and
//! runs on one thread. Bytes and samples pass through a shared buffer.

use rig::{impulse_response, spec, AmpUnit, Kind, Rig, Stage};
use std::cell::RefCell;

struct State {
    rig: Rig,
    /// A `Vec<f32>` so that it is aligned for samples; also carries file bytes.
    buffer: Vec<f32>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        rig: Rig::new(48_000.0),
        buffer: Vec::new(),
    });
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| f(&mut state.borrow_mut()))
}

fn put(state: &mut State, text: &str) -> usize {
    state.buffer.resize(text.len().div_ceil(4), 0.0);
    // SAFETY: the buffer was just made at least `text.len()` bytes long.
    unsafe {
        std::ptr::copy_nonoverlapping(
            text.as_ptr(),
            state.buffer.as_mut_ptr().cast::<u8>(),
            text.len(),
        );
    }
    text.len()
}

/// Start over with an empty rig.
#[no_mangle]
pub extern "C" fn init(sample_rate: f32) {
    with(|s| s.rig = Rig::new(sample_rate));
}

/// Make the shared buffer hold at least `bytes` and return where it is.
#[no_mangle]
pub extern "C" fn buffer(bytes: usize) -> *mut f32 {
    with(|s| {
        if s.buffer.len() * 4 < bytes {
            s.buffer.resize(bytes.div_ceil(4), 0.0);
        }
        s.buffer.as_mut_ptr()
    })
}

/// Put the list of stage types in the buffer as JSON and return its length.
#[no_mangle]
pub extern "C" fn describe() -> usize {
    with(|s| put(s, &spec::json()))
}

#[no_mangle]
pub extern "C" fn process(samples: usize) {
    with(|s| {
        let len = samples.min(s.buffer.len());
        s.rig.process(&mut s.buffer[..len]);
    });
}

#[no_mangle]
pub extern "C" fn insert(id: u32, kind: usize, index: usize) -> bool {
    with(|s| {
        Kind::from_index(kind).is_some_and(|kind| {
            let stage = Stage::new(id, kind, s.rig.sample_rate());
            s.rig.insert(index, stage).is_ok()
        })
    })
}

#[no_mangle]
pub extern "C" fn remove(id: u32) {
    with(|s| drop(s.rig.remove(id)));
}

#[no_mangle]
pub extern "C" fn move_to(id: u32, index: usize) {
    with(|s| s.rig.move_to(id, index));
}

#[no_mangle]
pub extern "C" fn set(id: u32, param: usize, value: f32) {
    with(|s| s.rig.set(id, param, value));
}

#[no_mangle]
pub extern "C" fn set_on(id: u32, on: bool) {
    with(|s| s.rig.set_on(id, on));
}

#[no_mangle]
pub extern "C" fn reset() {
    with(|s| s.rig.reset());
}

/// Load a `.nam` file of `bytes` from the buffer. Returns 0, or the length of the reason
/// it failed, left in the buffer. On failure the old capture keeps playing.
#[no_mangle]
pub extern "C" fn load_amp(id: u32, bytes: usize) -> usize {
    with(|s| {
        let len = bytes.min(s.buffer.len() * 4);
        // SAFETY: `len` is within the buffer, and any bytes are valid `u8`s.
        let file = unsafe { std::slice::from_raw_parts(s.buffer.as_ptr().cast::<u8>(), len) };
        let error = match amp_engine::load_bytes(file) {
            Err(error) => error.to_string(),
            Ok(engine) if engine.sample_rate() != f64::from(s.rig.sample_rate()) => format!(
                "it was captured at {} Hz and the sound is running at {} Hz",
                engine.sample_rate(),
                s.rig.sample_rate()
            ),
            Ok(engine) => {
                drop(s.rig.set_amp(id, AmpUnit::new(engine)));
                return 0;
            }
        };
        put(s, &error)
    })
}

/// 0.0 is the lightest size of the capture and 1.0 the fullest. `false` if it has one size.
#[no_mangle]
pub extern "C" fn set_amp_size(id: u32, size: f32) -> bool {
    with(|s| s.rig.set_amp_size(id, size))
}

/// Use the cabinet recording in the buffer, or the built-in cabinet if `samples` is 0.
#[no_mangle]
pub extern "C" fn load_ir(id: u32, samples: usize) {
    with(|s| {
        let len = samples.min(s.buffer.len());
        let ir = if len == 0 {
            Vec::new()
        } else {
            impulse_response(&s.buffer[..len])
        };
        drop(s.rig.set_ir(id, ir));
    });
}

/// Copy recent sound after every stage into the buffer, `len` samples each, then how hard
/// each stage is squashing. Returns the number of stages.
#[no_mangle]
pub extern "C" fn watch(len: usize, step: usize) -> usize {
    with(|s| {
        let stages = s.rig.len();
        let need = stages * (len + 1);
        if s.buffer.len() < need {
            s.buffer.resize(need, 0.0);
        }
        for i in 0..stages {
            s.rig.tap(i, step, &mut s.buffer[i * len..(i + 1) * len]);
            s.buffer[stages * len + i] = s.rig.squash(i);
        }
        stages
    })
}
