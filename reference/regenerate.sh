#!/bin/sh
# Render every fixture with the C++ reference. Run reference/build.sh first.
# With an argument, write there instead of over the committed files.
set -eu
cd "$(dirname "$0")/.."
render=reference/build/out/tools/render
fixtures=engine/tests/fixtures
out=${1:-$fixtures/expected}
mkdir -p "$out"
for audio in example stress; do
    wav=$fixtures/audio/$audio.wav
    for model in A2 lstm slimmable_container slimmable_wavenet wavenet wavenet_a1_standard \
        wavenet_condition_dsp; do
        "$render" "$fixtures/models/$model.nam" "$wav" "$out/$model.$audio.wav"
    done
    for model in A2 slimmable_container; do
        "$render" --slim 0.0 "$fixtures/models/$model.nam" "$wav" "$out/$model@0.0.$audio.wav"
    done
done
