# The box's program

`nam-host` plays the guitar through the rig, live, and serves the phone app that controls it.
It is written for a Raspberry Pi 5 with a USB audio interface.

**It has not run on a real Pi yet.** The tests use simulated sound cards and an emulated ARM
processor, so delay, dropouts and processor load on a Pi are all unmeasured.

## Set it up on a Pi

1. Install Raspberry Pi OS **Lite** (64-bit). The desktop version has its own sound system,
   which can hold on to the interface and the Bluetooth speaker.
2. Install [Rust](https://rustup.rs), then get this repository.
3. Run `host/install.sh`. It builds everything and starts the program at every boot.
4. On a phone on the same Wi-Fi, open the address it prints.
5. On an iPhone, use Safari's Share button and **Add to Home Screen**, so the app fills the
   screen. Set Settings > Display & Brightness > Auto-Lock to **Never** while it sits in the box,
   because the app cannot keep the screen on by itself over plain Wi-Fi addresses.

The program uses the first interface that has an input. It keeps trying if there is none, so
the interface can be plugged in at any time. `nam-host --list` shows what it can see. Put other
options, such as `OPTIONS="--device hw:CARD=USB,DEV=0 --input 2"`, in `/etc/default/nam-box`
and run `sudo systemctl restart nam-box`. `nam-host --help` lists them.

## Measure it

Do this before trusting the box, with headphones and amplifiers disconnected:

1. `sudo systemctl stop nam-box`
2. Connect a cable from an output of the interface to its input.
3. `/opt/nam-box/nam-host --measure-delay` prints the round trip. The goal is under 10 ms. If it
   is higher, try `--block 32`. If there are dropouts, try `--block 128` or `--buffers 4`.

Then play for 30 minutes and tap **Live** in the app. It shows the processor load and how often
the sound has dropped out.

## Outputs

**Output** in the app moves the sound to a Bluetooth speaker or another sound card, pairing if
needed. The box remembers a volume for each output, and one used for the first time starts at
-18 dB or lower. If a speaker disconnects, the sound returns to the interface. Bluetooth adds a
delay you will feel, so it suits listening more than playing.

HDMI sockets are not offered.

## Knobs and footswitches

Any MIDI controller works, on any channel:

| Message | Does |
|---|---|
| Controller 102, 103, 104, 105 | Endless encoders: amp gain, bass, middle, treble, 0.5 dB a click |
| Controller 106 | Endless encoder: main volume, 1 dB a click |
| Controller 20, 21, 22, 23 | Ordinary knobs: amp gain, bass, middle, treble |
| Controller 7 | Ordinary knob: main volume |
| Program 0, 1, 2 | Clean, Rhythm, Lead scene |
| Program 10 and up | Saved rigs, newest first |

Program numbers count from 0. An ordinary knob takes over from
wherever it is as soon as it moves.

The audio board has endless encoders. For each it sends the clicks turned since its last
message: 1 to 63 clockwise, or 127 down to 65 for 1 to 63 the other way. It never needs to know
the value. To make fast turns go further, the board can send more clicks than were turned.

## How it works

- `player.rs` handles each block of sound. It never allocates, locks or waits. Everything
  reaches it through queues, and changes that would click wait for a 5 ms fade.
- `sound.rs` runs the interface through ALSA. `outputs.rs` feeds other outputs, which have
  their own clocks, by stretching the sound by up to 0.3%.
- `control.rs` holds the settings. Phones and knobs change them there, and every phone is told.
- `server.rs` serves the page and one WebSocket for each phone. `ui/web/box.js` is the other end.
- `bluetooth.rs` pairs through BlueZ. BlueALSA then makes the speaker a sound card.

Anyone on the same Wi-Fi can control the box. There is no password.

## Try it without a Pi

    cargo run -p ui -- --build
    cargo run --release -p host -- --pretend engine/tests/fixtures/audio/example.wav

This plays a recording instead of a guitar and has no sound of its own, but the app works.
On Linux it needs `libasound2-dev`.
