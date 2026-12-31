# Comparison with the C++ core

Reference: NeuralAmpModelerCore commit `98e6836`, its own `render` tool, release build,
64-sample blocks. Engine: `nam-rs` 0.5.1. Both on x86-64.

    reference/build.sh             # clone and build the pinned C++ core (needs cmake, g++)
    reference/regenerate.sh        # render the expected files again
    python3 -I reference/make_stress_wav.py engine/tests/fixtures/audio/stress.wav

## Accuracy

`example.wav` is the core's own 2-second test file. `stress.wav` is a 1.5-second worst
case: a sweep up to full scale, impulses, full-scale noise and square wave, and silence.
Error-to-signal is error energy over signal energy, so 1e-10 is 100 dB below the signal.

| Model | example | stress |
|---|---|---|
| A2 | 1.48e-13 | 4.86e-13 |
| A2 (smallest size) | 9.53e-14 | 1.78e-12 |
| lstm | 4.66e-13 | 2.17e-12 |
| slimmable_container | 5.52e-12 | 6.86e-12 |
| slimmable_container (smallest size) | 4.66e-13 | 2.17e-12 |
| slimmable_wavenet | 1.63e-13 | 9.61e-14 |
| wavenet | 8.62e-13 | 5.47e-14 |
| wavenet_a1_standard | 2.15e-13 | 1.43e-10 |
| wavenet_condition_dsp | 7.18e-15 | 1.33e-14 |

`wavenet_a2_feature_test`, a synthetic file from the core's tests, is not in the table:
it mixes gating modes inside one layer array, which `nam-rs` refuses to load.

### Why a match is 1e-9

`nam-rs` promises 1e-10. The standard A1 model on the stress signal is just outside that,
at 1.4e-10. `a1_float64.py` computes the same model independently in 64-bit floats, and
shows this is 32-bit rounding on both sides, not a different calculation:

| Render of A1 on stress.wav | Error-to-signal against 64-bit |
|---|---|
| nam-rs | 1.3e-10 |
| C++ core, compiled without fast math | 3.2e-11 |
| C++ core, as released | 1.8e-11 |

So the tests hold `example.wav` to 1e-10 and `stress.wav` to 1e-9, 90 dB below the signal.
No sample may be off by more than 1e-4, times the peak where that is above 1.

## Speed

Median of 15 runs of 2 s of audio, one core of a cloud Intel Xeon at 2.3 GHz
(`reference/bench.py`). **These are not Raspberry Pi numbers and do not predict them.**

| Model | nam-box | C++ core | C++ core, `-march=native` |
|---|---|---|---|
| A1 standard | 13.3x real time | 13.5x | 15.2x |
| A2, full size | 16.0x | 16.3x | 11.1x |
| A2, smallest size | 120x | 105x | 158x |
| LSTM (tiny test model) | 302x | 177x | 174x |
