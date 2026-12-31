# Capture your own amp

`capture.py` plays NAM's test signal through a real amp, records what comes out and checks the
recording. NAM's own trainer then turns it into a `.nam` file that the box can play.

**It has not been used with a real amp yet**, only a simulated one and a virtual sound card.

## Safety

- **A tube amp must be connected to its speaker or a suitable load box whenever it is on.**
  Without one it can destroy itself.
- **Never connect an amp's speaker output to the interface, the reamp box or the nam-box board.**
  It carries far more voltage than they can take.
- Never open the amp.
- The test signal is loud and harsh for three minutes. Start with the master volume low and
  protect your ears.

## What you need

- A Mac, Windows or Linux computer with [Python](https://www.python.org) 3.10 or newer.
- An audio interface with an input and a spare output. Use the same interface for both: two
  devices drift apart in time, which spoils the capture.
- A reamp box, which turns the interface's output into something like a guitar's. Without one the
  amp may hum or be hit too hard.
- One way to record the amp:

| Record from | Captures | `--gear` |
|---|---|---|
| A microphone at the speaker | Amp, speaker and room. Turn the cab off in the app. | `amp_cab` |
| The amp's line out or effects send, speaker still connected | The amp without its speaker | `amp` |
| The **line output** of a load box | The amp without its speaker | `amp` |
| A pedal's output | The pedal | `pedal` |

Connect: interface output → reamp box → amp input, then amp → interface input.

    pip install numpy soundfile sounddevice

On Linux also run `sudo apt install libportaudio2`. On Windows type `py` wherever this says `python3`.

## 1. Get the test signal

Download [input.wav](https://drive.google.com/file/d/1KbaS4oXXNEuh2aCPLwKrPdf5KFOjda8G/view),
made by the author of NAM. It is not in this repository because no license for it was found.

## 2. Set the levels

Turn off reverb, delay, chorus, tremolo and noise gates. Set the amp's knobs as you like them.
Turn off the interface's direct monitoring.

    python3 capture/capture.py devices
    python3 capture/capture.py levels input.wav --device 3 --out 3 --in 1

`--device` is a number or part of a name from the list. `--out` and `--in` are its sockets,
counted from 1. Use an output that does not also feed your speakers. Only that output plays.

This plays the loudest four seconds each time you press Enter.

1. Turn the reamp box up until the amp distorts about as much as when you play hard. If it is
   still too weak, raise `--send`, which starts at -12 dB.
2. Turn the interface's input gain until the program says the level is good.

## 3. Record

Let a tube amp warm up for 15 minutes, then:

    python3 capture/capture.py record input.wav output.wav --device 3 --out 3 --in 1

Use the same `--send` as before. It takes just over three minutes. It looks for clipping, weak
levels, gaps, noise and an amp that does not sound the same twice, and says what to fix. The
delay is removed. A bad take is saved as `output.rejected.wav`, never as `output.wav`.

To check a recording from a music program instead, use
`python3 capture/capture.py check input.wav output.wav`. It must be a mono 48 kHz WAV.

## 4. Train

**In the cloud, free.** Open
[NAM's notebook](https://colab.research.google.com/github/sdatkinson/NAMTrainerColab/blob/main/notebook.ipynb),
choose a GPU under Runtime, upload `input.wav` and `output.wav`, and press play. NAM's author says
it takes about 10 minutes. Download `model.nam`.

**On your computer.** Worth it with an NVIDIA card or a recent Mac. It works on any computer, but
takes hours without one. Do not train on the Raspberry Pi.

    pip install neural-amp-modeler
    python3 capture/capture.py train input.wav output.wav my-amp.nam --make Fender --amp Twin --gear amp --tone clean

On Linux also run `sudo apt install python3-tk`. Ctrl-C stops early and keeps the best so far.
`train --help` lists the other options.

Both make NAM's A2 format, which holds a small and a large version of the amp. The trainer prints
an error-signal ratio for each: under 0.01 is great, and over 0.1 probably sounds wrong.

If you [measured your levels](https://neural-amp-modeler.readthedocs.io/en/latest/tutorials/calibration.html),
add `--input-dbu` and `--output-dbu`. Add `--send` to the figure measured at full scale: 18 dBu
with `--send -12` is `--input-dbu 6`.

## 5. Play it

Drop the `.nam` file on the app's page, or run
`cargo run --release -- render my-amp.nam guitar.wav out.wav`.

## With the nam-box board

The board's SEND and RETURN are meant for this, but no board has been built. They are line level,
so a guitar amp still needs a reamp box after SEND. The safety rules above apply to RETURN too.

## Test

    python3 -m unittest discover capture

`end_to_end.py` goes further: it captures the simulated amp, trains with NAM's trainer and plays
the result in `nam-box`.

On 31 December 2026, training was stopped after about 110 of 200 rounds, 34 minutes on a 4-core
cloud computer. On guitar the model had not heard, `nam-box` was 0.30% away from the simulated amp
(error energy over signal energy). A real amp is harder to copy, so expect a higher figure.
