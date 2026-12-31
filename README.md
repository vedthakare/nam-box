# nam-box

A self-built guitar amp box that runs [Neural Amp Modeler](https://www.neuralampmodeler.com/)
captures. So far this repository holds the engine, a command-line tool, a touchscreen amp you
can play in a browser, and the program that will run the box. No hardware exists yet.

## Play it

Needs [Rust](https://rustup.rs). From this folder:

    rustup target add wasm32-unknown-unknown
    cargo run -p ui

Open http://localhost:8080. **Riff** plays a built-in guitar part. **Guitar** plays yours,
through any audio interface plugged into the computer; use headphones.

The signal runs from guitar to speaker. Pull a stage wider for more gain, tap it for its
other controls, and use **Add pedal** for another. The colour shows how hard the sound is
being squashed. **Clean**, **Rhythm** and **Lead** are three versions of the same rig that switch
without a gap.

**Amps** lists 15 ready-made amps and loads your own `.nam` files, which you can also drop on
the page. **Output** picks the speaker, wired or Bluetooth, where the browser allows it.
`target/nam-box.html` is the same page as one file, which works without the server.

## Run the box

`host/` is the program for a Raspberry Pi with a USB audio interface. It plays the guitar live
and serves the page above to your phone, which then controls the box. See
[host/README.md](host/README.md) for setup. It has not been tried on a real Pi yet.

## Render a file

    cargo run --release -- render amp.nam guitar.wav out.wav

The input must be a mono WAV at the rate the model was captured at, usually 48 kHz. The
output is a 32-bit float WAV. Captures to try are at [TONE3000](https://www.tone3000.com).

    nam-box render [--size 0.0-1.0] <model.nam> <input.wav> <output.wav>
    nam-box compare <reference.wav> <other.wav>
    nam-box bench [--size 0.0-1.0] <model.nam>

`--size` applies to A2 files that hold several sizes: 0.0 is fastest, 1.0 is best.

## Capture your own amp

See [capture/README.md](capture/README.md). Read its safety rules first.

## Layout

- `engine/`: the `AmpEngine` trait, its [`nam-rs`](https://github.com/OpenSauce/nam-rs)
  backend, and the `nam-box` tool. Only `engine/src/nam_rs_backend.rs` names `nam-rs`, so
  another backend can replace it.
- `rig/`: the signal chain: gain stages, amp, cab and effects in any order. No allocation or
  locks while playing, so the Raspberry Pi host can use it as it is.
- `host/`: the program for the Raspberry Pi: live sound, phone control, Bluetooth and MIDI.
- `ui/`: the touchscreen page (`ui/web/`), the chain compiled for the browser (`ui/wasm/`),
  and the program that builds and serves them.
- `capture/`: plays NAM's test signal through a real amp, records and checks it, and trains a
  `.nam` file with NAM's own trainer.
- `reference/`: scripts that build and run the C++
  [NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore), and the
  [comparison results](reference/README.md).
- `docs/`: [noise and EMI design rules](docs/noise-and-emi.md) for the audio board.
- `hardware/simulation/`: the simulations behind those rules.

## Test

    cargo test --release --workspace

This checks the engine against audio rendered by the C++ core and needs no C++ compiler. On
Linux it needs `libasound2-dev` and `dbus`.
To check the page in a real browser, with [Playwright](https://playwright.dev) installed:

    cargo run -p ui -- --build && node ui/test.js
    cargo build --release -p host && node host/test.js

## Limits

- WaveNet (A1 and A2), LSTM, Linear, slimmable containers and Sequential files load.
  ConvNet files, and A2 files that mix gating modes inside one layer array, are refused
  with an error. The C++ core runs both.
- No resampling or stereo. Everything runs at 48 kHz.
- A browser adds more delay than the finished box should. The Guitar panel shows how much.
- Loading a capture while playing can cause a short gap in the browser.
- Speed has only been measured on a cloud x86-64 machine, not on a Raspberry Pi or a phone.

The test models and `example.wav` come from NeuralAmpModelerCore (MIT, see
`engine/tests/fixtures/LICENSE-NeuralAmpModelerCore`).

The ready-made amps listed in `ui/web/amps.json` are not part of this repository. The page
downloads each one from [NAM_models](https://github.com/pelennor2170/NAM_models) (GPL-3.0),
captured by the people it names under each list.

The page's typeface is [Anybody](https://github.com/Etcetera-Type-Co/Anybody) (SIL Open Font
License, see `ui/web/LICENSE-anybody.txt`).
