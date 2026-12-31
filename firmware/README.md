# Audio board firmware

The program for the Raspberry Pi Pico 2 on the audio board. It makes the board a USB sound card
and a MIDI controller, with no driver to install. It follows
`hardware/audio-board/firmware-interface.md`.

**It has never run on a board, because none exists yet.** Its decisions are tested on a computer,
and its USB side against the real Linux drivers. The pins, timing and chips are not tested.

- `logic/`: everything that can be decided without the hardware, with tests.
- `board/`: the pins, the converters and the USB port.
- `virtual-board/`: plugs `logic/` into Linux as if it were the board.

## Build and test

Needs [Rust](https://rustup.rs) and `rustup target add thumbv8m.main-none-eabihf`.

    cargo test                             # in this folder
    cd board && cargo build --release      # makes ../target/thumbv8m.main-none-eabihf/release/nam-box-audio

`virtual-board/test.sh <kernel> <modules folder>` boots Linux in a virtual machine and plays and
records through the pretend board. The script lists what it needs.

## Put it on the board

Needs [picotool](https://github.com/raspberrypi/picotool). Hold BOOTSEL on the Pico while plugging
in USB, then run `cargo run --release` in `board/`. Once the program is on the board, holding the
volume knob down while plugging in does the same as BOOTSEL.

Before giving a board to anyone, replace the USB ID in `logic/src/usb.rs`. It is a shared one for
private tests.

## Using it

- **Play modes:** on Linux, 2 channels are `hw:CARD,0` and 6 channels are `hw:CARD,1`. Use one at
  a time. Recording is always on `hw:CARD,0`. Six channels may be too much for some old USB 2
  controllers.
- **Level bar:** the guitar's input level. Red means it clipped.
- **Footswitches:** 1 swaps clean and rhythm. 2 turns lead on, and then goes back.
- **State messages:** jacks and pad are sent when they change and once a second. Linux throws MIDI
  away until a program reads it, so a program that starts late would otherwise never be told.
- **Outputs** stay muted until sound has arrived for 20 ms, and mute when it stops.

## First time on a real board

Do this with nothing connected to the outputs. The serial header J9 (115200 baud) reports what the
board finds.

1. J9 says the ADC is running. "Has no clock" may only mean that the status register was
   misread: its meaning comes from memory, not the datasheet, as do the lights' registers and
   bit 6 of ADC registers 0x06 and 0x07 (`logic/src/codec.rs`).
2. BCK is 3.072 MHz and LRCK is 48 kHz. The chip runs at 76.8 MHz rather than the suggested 153.6,
   which is above its rating. Both divide evenly.
3. The outputs are silent while plugging in and out.
4. GUITAR and RETURN have the right polarity. If not, change registers 0x06 and 0x07.
5. Knobs count up clockwise. If not, change `CLOCKWISE` in `logic/src/knobs.rs`.
