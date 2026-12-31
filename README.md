# nam-box

A self-built guitar amp box that runs [Neural Amp Modeler](https://www.neuralampmodeler.com/)
captures. So far this repository holds the first piece: an offline engine and a
command-line tool. No hardware exists yet.

## Try it

Needs [Rust](https://rustup.rs). From this folder:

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
- `capture/`: plays NAM's test signal through a real amp, records and checks it, and trains a
  `.nam` file with NAM's own trainer.
- `reference/`: scripts that build and run the C++
  [NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore), and the
  [comparison results](reference/README.md).

## Test

    cargo test --release

This checks the engine against audio rendered by the C++ core and needs no C++ compiler.

## Limits

- WaveNet (A1 and A2), LSTM, Linear, slimmable containers and Sequential files load.
  ConvNet files, and A2 files that mix gating modes inside one layer array, are refused
  with an error. The C++ core runs both.
- No resampling, cabinet simulation or stereo.
- Speed has only been measured on a cloud x86-64 machine, not on a Raspberry Pi or a phone.

The test models and `example.wav` come from NeuralAmpModelerCore (MIT, see
`engine/tests/fixtures/LICENSE-NeuralAmpModelerCore`).
