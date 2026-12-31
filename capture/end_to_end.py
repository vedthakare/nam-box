"""Capture the simulated amp, train on it with NAM's trainer, and play the result in nam-box.

    cargo build --release
    python3 capture/end_to_end.py [epochs] [folder]

Compares the model with the simulated amp on guitar that was not used for training. The
folder, if given, must exist, and keeps the files.
"""

import subprocess
import sys
import tempfile
from pathlib import Path
from unittest import mock

import capture
import numpy as np
import simulated

NAM_BOX = Path(__file__).parent.parent / "target/release/nam-box"
SETTLE = capture.RATE  # a model needs a moment of sound before it settles


def main(epochs, folder):
    signal, recording, model = (folder / name for name in ("input.wav", "amp.wav", "amp.nam"))
    capture.write_wav(signal, simulated.signal())

    def amp(sound, *_):
        return simulated.amp(sound, delay=437, noise=3e-5)

    known = capture.signal_id(capture.read_wav(signal))
    with (
        mock.patch.object(capture, "SIGNAL_ID", known),
        mock.patch.object(capture, "play_and_record", amp),
        mock.patch.object(capture, "confirm"),
    ):
        sockets = ["--device", "x", "--out", "1", "--in", "1", "--send", "0"]
        capture.main(["record", str(signal), str(recording), *sockets])

        from nam.train import core
        from nam.train._version import Version

        # The trainer only knows NAM's own signal. Tell it that this one is laid out the same.
        with mock.patch.object(core, "_detect_input_version", lambda _: (Version(3, 0, 0), True)):
            capture.main(["train", str(signal), str(recording), str(model), "--epochs", epochs])

    dry, played = folder / "new-guitar.wav", folder / "played.wav"
    capture.write_wav(dry, simulated.guitar(10, seed=99))
    subprocess.run([NAM_BOX, "render", model, dry, played], check=True)
    real = simulated.amp(capture.read_wav(dry))
    model_sound = capture.read_wav(played)
    # The trainer sets its own output level, and a capture runs one sample late.
    real, model_sound = real[SETTLE:-1], model_sound[SETTLE + 1 :]
    level = np.dot(real, model_sound) / np.dot(model_sound, model_sound)
    error = np.mean((real - level * model_sound) ** 2) / np.mean(real**2)
    print(f"Difference on new guitar, played by nam-box: {error:.2%} (at most {epochs} epochs)")


if __name__ == "__main__":
    epochs = sys.argv[1] if len(sys.argv) > 1 else "20"
    if len(sys.argv) > 2:
        main(epochs, Path(sys.argv[2]))
    else:
        with tempfile.TemporaryDirectory() as folder:
            main(epochs, Path(folder))
