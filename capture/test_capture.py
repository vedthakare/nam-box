"""Run from the repository's folder: python3 -m unittest discover capture"""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import capture
import numpy as np
import simulated
from capture import RATE, TAIL, Problem, check

SIGNAL = simulated.signal(playing=2)


def recorded(**amp):
    """What the interface hears when the signal plays through the simulated amp."""
    return simulated.amp(np.concatenate([SIGNAL, np.zeros(TAIL)]), **amp)


class Checking(unittest.TestCase):
    def problem(self, recording):
        problems = check(SIGNAL, recording)[2]
        self.assertEqual(len(problems), 1, problems)
        return problems[0]

    def test_a_good_recording_is_lined_up_with_the_signal(self):
        aligned, _, problems = check(SIGNAL, recorded(delay=731, noise=1e-5))
        self.assertEqual(problems, [])
        self.assertEqual(len(aligned), len(SIGNAL))
        expected = np.concatenate([[0], simulated.amp(SIGNAL)[:-1]])
        self.assertLess(np.abs(aligned - expected).max(), 2e-4)

    def test_a_recording_moved_too_early_by_a_daw_is_lined_up(self):
        early = np.concatenate([recorded()[40:], np.zeros(40)])
        aligned, _, problems = check(SIGNAL, early)
        self.assertEqual(problems, [])
        expected = np.concatenate([[0], simulated.amp(SIGNAL)[:-1]])
        self.assertLess(np.abs(aligned - expected)[100:].max(), 1e-3)

    def test_clipping(self):
        self.assertIn("clipping", self.problem(np.clip(recorded(level=2), -1, 1)))

    def test_silence(self):
        self.assertIn("Nothing came back", self.problem(np.zeros(len(SIGNAL) + TAIL)))

    def test_too_quiet(self):
        self.assertIn("quiet", self.problem(recorded(level=0.03)))

    def test_noise(self):
        self.assertIn("did not sound the same", self.problem(recorded(noise=0.03)))

    def test_a_knob_turned_halfway(self):
        half = len(SIGNAL) // 2
        turned = np.concatenate([recorded()[:half], recorded(gain=16)[half:]])
        self.assertIn("did not sound the same", self.problem(turned))

    def test_lost_samples(self):
        half = len(SIGNAL) // 2
        self.assertIn(
            "moved by -37 samples", self.problem(np.delete(recorded(), range(half, half + 37)))
        )

    def test_a_short_recording(self):
        with self.assertRaisesRegex(Problem, "1.00 s shorter"):
            check(SIGNAL, recorded()[: len(SIGNAL) - RATE])


class Commands(unittest.TestCase):
    """Runs the commands with a simulated amp in place of the interface."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.signal = self.folder / "input.wav"
        capture.write_wav(self.signal, SIGNAL)
        self.swap("SIGNAL_ID", capture.signal_id(capture.read_wav(self.signal)))
        self.played = None
        self.noise = 1e-5
        self.swap("play_and_record", self.through_the_amp)

    def swap(self, name, value):
        patch = mock.patch.object(capture, name, value)
        patch.start()
        self.addCleanup(patch.stop)

    def through_the_amp(self, sound, device, send, listen):
        self.played = (sound, device, send, listen)
        return simulated.amp(sound, delay=300, noise=self.noise, gain=32)

    def run_it(self, *arguments, typed=("safe",)):
        said = io.StringIO()
        with mock.patch("builtins.input", side_effect=typed), contextlib.redirect_stdout(said):
            capture.main([str(a) for a in arguments])
        return said.getvalue()

    def record(self, **options):
        to = self.folder / "amp.wav"
        self.run_it("record", self.signal, to, "--device", "3", "--out", 3, "--in", 2, **options)
        return to

    def test_recording_saves_a_file_that_passes_the_check(self):
        to = self.record()
        sound, *rest = self.played
        self.assertEqual(rest, ["3", 3, 2])
        self.assertAlmostEqual(np.abs(sound).max(), 10 ** (-12 / 20), places=4)
        self.assertIn("This recording is good", self.run_it("check", self.signal, to))

    def test_nothing_plays_until_the_person_says_it_is_safe(self):
        for typed in ("", "y", "yes"):
            with self.assertRaises(SystemExit) as stopped:
                self.record(typed=(typed,))
            self.assertEqual(stopped.exception.code, "Nothing was played.")
        self.assertIsNone(self.played)

    def test_a_bad_take_is_kept_apart(self):
        self.noise = 0.05
        with self.assertRaises(SystemExit):
            self.record()
        self.assertFalse((self.folder / "amp.wav").exists())
        self.assertTrue((self.folder / "amp.rejected.wav").exists())

    def test_a_recording_is_never_overwritten(self):
        self.record()
        self.played = None
        with self.assertRaises(SystemExit):
            self.record()
        self.assertIsNone(self.played)

    def test_levels_repeats_until_told_to_stop(self):
        said = self.run_it(
            "levels", self.signal, "--device", "x", "--out", 1, "--in", 1, typed=("safe", "", "q")
        )
        self.assertEqual(said.count("Good level."), 2)

    def test_any_other_sound_is_refused(self):
        other = self.folder / "song.wav"
        capture.write_wav(other, SIGNAL * 0.5)
        with self.assertRaises(SystemExit) as stopped:
            self.run_it("check", other, other)
        self.assertIn("not version 3", stopped.exception.code)


if __name__ == "__main__":
    unittest.main()
