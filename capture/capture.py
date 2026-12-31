#!/usr/bin/env python3
"""Capture a real amp: play NAM's test signal through it, record it, check it, train on it.

See capture/README.md, above all its safety rules.
"""

import argparse
import hashlib
import os
import sys
import tempfile
import threading
from pathlib import Path

import numpy as np
import soundfile

RATE = 48_000
SIGNAL_PAGE = "https://drive.google.com/file/d/1KbaS4oXXNEuh2aCPLwKrPdf5KFOjda8G/view"

# Where things are in version 3 of NAM's test signal, in samples. The first and last nine
# seconds are the same, which shows whether the amp gives the same sound twice.
REPEAT = 9 * RATE
QUIET = slice(492_000, 498_000)
CLICKS = (504_000, 552_000)
LOOK_BEFORE, LOOK_AFTER = 1_000, 10_000
# How NAM's trainer recognises the signal: the first 17 seconds and the last 9.
SIGNAL_ID = ("dadb5d62f6c3973a59bf01439799809b", "8458126969a3f9d8e19a53554eb1fd52")

TAIL = RATE  # keep recording this long after the signal, for sound still on its way back
LEAD = RATE  # silence before it, while the card settles
MOST_ERROR = 0.01  # between the two repeats; NAM's trainer uses the same limit

SAFETY = """\
BEFORE ANY SOUND PLAYS
  * A tube amp must be connected to its speaker or a suitable load box.
  * Never connect an amp's speaker output to the interface or the box. Record a microphone,
    the amp's line out or effects send, or the line output of a load box.
  * This is loud. Start with the amp's master volume low, and protect your ears."""


class Problem(Exception):
    """Something the person has to fix. Shown without a traceback."""


def db(level):
    return 20 * np.log10(max(float(level), 1e-9))


def rms(x):
    return float(np.sqrt(np.mean(np.square(x, dtype=np.float64))))


# --- Files ---


def read_wav(path):
    try:
        sound, rate = soundfile.read(path, dtype="float64", always_2d=True)
    except (OSError, soundfile.LibsndfileError) as why:
        raise Problem(f"Could not read {path}: {why}") from None
    if rate != RATE:
        raise Problem(f"{path} is {rate} Hz. It must be {RATE} Hz.")
    if sound.shape[1] != 1:
        raise Problem(f"{path} has {sound.shape[1]} channels. It must be mono.")
    return sound[:, 0]


def write_wav(path, sound):
    soundfile.write(path, sound, RATE, subtype="PCM_24", format="WAV")


def signal_id(signal):
    ends = signal[: 17 * RATE], signal[-REPEAT:]
    return tuple(hashlib.md5(end.tobytes()).hexdigest() for end in ends)


def read_signal(path):
    if not Path(path).exists():
        raise Problem(f"{path} is missing. Download NAM's test signal from\n{SIGNAL_PAGE}")
    signal = read_wav(path)
    if signal_id(signal) != SIGNAL_ID:
        raise Problem(
            f"{path} is not version 3 of NAM's test signal. Download it again from\n{SIGNAL_PAGE}"
        )
    return signal


# --- Checking a recording ---


def find_delay(recording):
    """Samples from a click being played to it being heard, or None.

    Works as NAM's trainer does, so that both agree.
    """
    background = np.abs(recording[QUIET]).max()
    threshold = max(background + 0.0003, background * 1.001)
    around = [recording[at - LOOK_BEFORE : at + LOOK_AFTER] for at in CLICKS]
    heard = np.flatnonzero(np.abs(np.mean(around, axis=0)) > threshold)
    return int(heard[0]) - LOOK_BEFORE if len(heard) else None


def slip(first, second, most=2_000):
    """How many samples later `second` runs than `first`."""
    size = 2 * len(first)
    match = np.fft.irfft(np.fft.rfft(second, size) * np.conj(np.fft.rfft(first, size)), size)
    match = np.concatenate([match[-most:], match[: most + 1]])
    return int(np.argmax(np.abs(match))) - most


def level_advice(peak):
    """What to do about a recording level, or None if it is good."""
    if peak >= 0.999:
        return "The recording is clipping. Turn down the interface's input gain."
    if db(peak) > -3:
        return "The recording is close to clipping. Turn the interface's input gain down a little."
    if db(peak) < -60:
        return (
            "Nothing came back. Check the cables, --in and --out, the input gain, and that this "
            "program is allowed to use the microphone."
        )
    if db(peak) < -24:
        return "The recording is quiet. Turn up the interface's input gain."
    return None


def check(signal, recording):
    """Look for anything that would spoil the capture.

    Returns the recording lined up with the signal, a list of measurements, and a list of
    problems, which is empty if the recording is good.
    """
    if len(recording) < len(signal):
        short = (len(signal) - len(recording)) / RATE
        raise Problem(f"The recording is {short:.2f} s shorter than the test signal.")
    peak = np.abs(recording).max()
    facts = [f"Loudest point: {db(peak):.1f} dB"]
    if db(peak) < -60:
        return recording[: len(signal)], facts, [level_advice(peak)]
    problems = [level_advice(peak)] if peak >= 0.999 or db(peak) < -24 else []

    delay = find_delay(recording)
    if delay is None or delay == -LOOK_BEFORE:
        problems.append(
            "The two clicks at the start did not stand out. Lower the noise, turn off any noise "
            "gate, and check that the signal reaches the amp."
        )
        return recording[: len(signal)], facts, problems
    facts.append(f"Delay: {delay} samples ({delay * 1000 / RATE:.1f} ms)")
    # One sample early, so that the amp's answer never comes before the signal.
    aligned = np.zeros(len(signal))
    start = delay - 1
    kept = recording[max(start, 0) : max(start + len(signal), 0)]
    aligned[max(-start, 0) :][: len(kept)] = kept[: len(signal) - max(-start, 0)]

    first, last = aligned[:REPEAT], aligned[-REPEAT:]
    noise = rms(aligned[QUIET]) / rms(first)
    facts.append(f"Noise: {-db(noise):.0f} dB below the amp")
    error = np.mean((first - last) ** 2) / np.mean(first**2)
    facts.append(f"Difference between the first and last 9 seconds: {error:.2%}")
    if error > MOST_ERROR:
        moved = slip(first, last)
        if moved:
            problems.append(
                f"The timing moved by {moved} samples during the recording. Play and record "
                "through the same interface, and close other programs."
            )
        else:
            problems.append(
                f"The amp did not sound the same twice ({error:.1%} different; the limit is "
                f"{MOST_ERROR:.0%}). Turn off reverb, delay, chorus, tremolo and noise gates, let "
                "the amp warm up, reduce hum, and do not touch a knob while it plays."
            )
    return aligned, facts, problems


def show(facts, problems):
    for fact in facts:
        print(f"  {fact}")
    for problem in problems:
        print(f"PROBLEM: {problem}")
    if not problems:
        print("This recording is good.")


# --- Sound ---


def sound_library():
    try:
        import sounddevice
    except (ImportError, OSError) as why:
        raise Problem(
            f"Playing sound needs sounddevice: {why}\n"
            "Run: pip install sounddevice   (on Linux also: sudo apt install libportaudio2)"
        ) from None
    return sounddevice


def play_and_record(sound, device, send, listen):
    """Play on output `send` only, and return what input `listen` heard meanwhile."""
    sd = sound_library()
    # A number is a device's place in the list; anything else is part of its name.
    device = int(device) if device.isdigit() else device
    sound = np.concatenate([np.zeros(LEAD), sound]).astype(np.float32)
    heard = np.zeros(len(sound), np.float32)
    at, gaps = 0, set()

    def block(incoming, outgoing, frames, _, status):
        nonlocal at
        # Cards often report a gap while they start, which is what the silent lead is for.
        if status and at >= LEAD:
            gaps.add(str(status))
        part = sound[at : at + frames]
        outgoing.fill(0)
        outgoing[: len(part), send - 1] = part
        heard[at : at + frames] = incoming[: len(part), listen - 1]
        at += frames
        if at >= len(sound):
            raise sd.CallbackStop

    done = threading.Event()
    try:
        with sd.Stream(
            samplerate=RATE,
            device=device,
            channels=(listen, send),
            dtype="float32",
            latency="high",  # delay does not matter here; gaps do
            callback=block,
            finished_callback=done.set,
        ):
            while not done.wait(0.2):  # short waits, so that Ctrl-C works everywhere
                pass
    except (ValueError, sd.PortAudioError) as why:
        raise Problem(f"Could not use the interface: {why}") from None
    if at < len(sound):
        raise Problem("The interface stopped partway. Check that it is still plugged in.")
    if gaps:
        raise Problem(
            f"The sound had gaps ({', '.join(sorted(gaps))}). Close other programs and try again."
        )
    return heard[LEAD:].astype(np.float64)


def confirm():
    print(SAFETY)
    try:
        answer = input('Type "safe" when all of this is true: ')
    except EOFError:
        answer = ""
    if answer.strip().lower() != "safe":
        raise Problem("Nothing was played.")


def devices(_):
    print(sound_library().query_devices())


def loudest(signal, seconds=4):
    """The loudest stretch of the signal, faded at both ends."""
    size = seconds * RATE
    energy = np.concatenate([[0], np.cumsum(signal**2)])
    starts = np.arange(0, len(signal) - size + 1, RATE // 10)
    at = starts[np.argmax(energy[starts + size] - energy[starts])]
    fade = np.minimum(1, np.minimum(np.arange(size), np.arange(size)[::-1]) / (RATE / 100))
    return signal[at : at + size] * fade


def levels(options):
    part = loudest(read_signal(options.signal)) * 10 ** (options.send / 20)
    confirm()
    while True:
        heard = play_and_record(part, options.device, options.out_, options.in_)
        peak = np.abs(heard).max()
        print(f"Loudest point: {db(peak):.1f} dB. {level_advice(peak) or 'Good level.'}")
        if input("Enter plays it again, q stops: ").strip().lower() == "q":
            return


def record(options):
    signal = read_signal(options.signal)
    if options.recording.exists():
        raise Problem(f"{options.recording} already exists. Choose another name.")
    if not options.recording.parent.is_dir():
        raise Problem(f"There is no folder {options.recording.parent}.")
    confirm()
    print(f"Playing for {len(signal) / RATE / 60:.1f} minutes. Do not touch anything.")
    sound = np.concatenate([signal * 10 ** (options.send / 20), np.zeros(TAIL)])
    heard = play_and_record(sound, options.device, options.out_, options.in_)
    aligned, facts, problems = check(signal, heard)
    show(facts, problems)
    if problems:
        rejected = options.recording.with_suffix(".rejected.wav")
        write_wav(rejected, aligned)
        raise Problem(f"Fix this and record again. This take is in {rejected}.")
    write_wav(options.recording, aligned)
    print(f"Saved {options.recording}")


def check_file(options):
    _, facts, problems = check(read_signal(options.signal), read_wav(options.recording))
    show(facts, problems)
    if problems:
        raise Problem("Record it again before training on it.")


# --- Training ---


def train(options):
    signal, recording = read_signal(options.signal), read_wav(options.recording)
    if options.model.suffix != ".nam":
        raise Problem("The model's name must end in .nam")
    if options.model.exists():
        raise Problem(f"{options.model} already exists. Choose another name.")
    if not options.model.parent.is_dir():
        raise Problem(f"There is no folder {options.model.parent}.")
    aligned, facts, problems = check(signal, recording)
    show(facts, problems)
    if problems and not options.ignore_checks:
        raise Problem("Record it again, or add --ignore-checks to train on it anyway.")

    os.environ.setdefault("MPLBACKEND", "Agg")  # the trainer draws a plot nobody sees
    try:
        from nam.models.metadata import UserMetadata
        from nam.train import core
        from nam.train.metadata import TRAINING_KEY
    except ImportError as why:
        raise Problem(
            f"Training needs NAM's trainer: {why}\n"
            "Run: pip install neural-amp-modeler   (on Linux also: sudo apt install python3-tk)"
        ) from None
    about = UserMetadata(
        name=options.name or options.model.stem,
        modeled_by=options.by,
        gear_type=options.gear,
        gear_make=options.make,
        gear_model=options.amp,
        tone_type=options.tone,
        input_level_dbu=options.input_dbu,
        output_level_dbu=options.output_dbu,
    )
    with tempfile.TemporaryDirectory() as work:
        lined_up = Path(work, "output.wav")
        write_wav(lined_up, aligned)
        result = core.train(
            str(options.signal),
            str(lined_up),
            work,
            epochs=options.epochs,
            silent=True,
            local=True,
            ignore_checks=options.ignore_checks,
            user_metadata=about,
        )
    if result.model is None:
        raise Problem("NAM's trainer refused the recording. Its reason is above.")
    result.model.net.export(
        options.model.parent,
        basename=options.model.stem,
        user_metadata=about,
        other_metadata={TRAINING_KEY: result.metadata.model_dump()},
    )
    print(f"Saved {options.model}. Drop it on the app's page to play it.")


# --- Command line ---


def parser():
    top = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = top.add_subparsers(required=True, metavar="command")

    def command(name, run, about):
        made = commands.add_parser(name, help=about, description=about)
        made.set_defaults(run=run)
        return made

    def socket(text):
        number = int(text)
        if number < 1:
            raise argparse.ArgumentTypeError("sockets count from 1")
        return number

    def send(text):
        level = float(text)
        if not -80 <= level <= 0:
            raise argparse.ArgumentTypeError("must be from -80 to 0")
        return level

    def epochs(text):
        number = int(text)
        if number < 1:
            raise argparse.ArgumentTypeError("must be at least 1")
        return number

    command("devices", devices, "list the sound devices")
    for name, run, about in (
        ("levels", levels, "play the loudest part, to set the levels"),
        ("record", record, "play the test signal through the amp and record it"),
    ):
        made = command(name, run, about)
        made.add_argument("signal", type=Path, help="NAM's test signal, input.wav")
        if run is record:
            made.add_argument("recording", type=Path, help="where to save the recording")
        made.add_argument("--device", required=True, help="number or name from 'devices'")
        made.add_argument(
            "--out", dest="out_", type=socket, required=True, help="output to the amp"
        )
        made.add_argument("--in", dest="in_", type=socket, required=True, help="input from the amp")
        made.add_argument(
            "--send", type=send, default=-12.0, help="level sent to the amp, in dB (default -12)"
        )

    made = command("check", check_file, "check a recording made with another program")
    made.add_argument("signal", type=Path)
    made.add_argument("recording", type=Path)

    made = command("train", train, "make a .nam file from a recording")
    made.add_argument("signal", type=Path)
    made.add_argument("recording", type=Path)
    made.add_argument("model", type=Path, help="the .nam file to make")
    made.add_argument("--epochs", type=epochs, default=100, help="more is slower (default 100)")
    made.add_argument("--ignore-checks", action="store_true")
    made.add_argument("--name", help="what to call it")
    made.add_argument("--by", help="who captured it")
    made.add_argument("--make", help="the amp's maker")
    made.add_argument("--amp", help="the amp's model")
    made.add_argument(
        "--gear",
        choices=["amp", "pedal", "pedal_amp", "amp_cab", "amp_pedal_cab", "preamp", "studio"],
        help="what was captured; amp_cab if through a microphone",
    )
    made.add_argument("--tone", choices=["clean", "overdrive", "crunch", "hi_gain", "fuzz"])
    made.add_argument("--input-dbu", type=float, help="dBu at the amp for a full-scale signal")
    made.add_argument("--output-dbu", type=float, help="dBu that records at full scale")
    return top


def main(arguments=None):
    options = parser().parse_args(arguments)
    try:
        options.run(options)
    except Problem as why:
        sys.exit(str(why))
    except KeyboardInterrupt:
        sys.exit("\nStopped.")


if __name__ == "__main__":
    main()
