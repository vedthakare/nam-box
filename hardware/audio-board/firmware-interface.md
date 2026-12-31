# Firmware interface

What the Pico 2 firmware on the audio board must do. The firmware is in
[PR 6](https://github.com/vedthakare/nam-box/pull/6).

## Pins

| GPIO | Signal | Direction | Notes |
|---|---|---|---|
| 0, 1 | DET_RIGHT, DET_LEFT | in | Internal pull-up. High = plug in. |
| 2, 3 | BCK, LRCK | out | 3.072 MHz and 48 kHz, shared by all converters |
| 4, 5, 6 | DAC data: line, send, headphones | out | I2S, 32-bit slots |
| 7 | ADC data | in | Left = GUITAR, right = RETURN |
| 8 | PAD_ON | out | High = pad on (relay). Low at reset. |
| 9 | DAC_UNMUTE | out | High = DACs on. Pulled low at reset. |
| 10, 11 | DET_RETURN, DET_SEND | in | As above |
| 12, 13 | Serial TX, RX | | J9 |
| 14 | DET_GUITAR | in | As above |
| 15, 16, 17 | spare | | Not connected |
| 18 | DET_HP | in | As above |
| 19 | HP_ON | out | High = headphone amplifier on. Pulled low at reset. |
| 20, 21 | SDA, SCL | | I2C0. Pull-ups are on the board. |
| 22 | CTRL_INT | in | Low = a knob moved. Reading the expander clears it. |
| 26, 27 | FOOT1, FOOT2 | in | Switch to ground, or a pedal (analog) |
| 28 | ANA_ON | out | High = analog supplies on. Pulled low at reset. |

GPIO 23 is inside the Pico module: set it high, so its regulator uses low-noise mode.
Do not use internal pull-downs: early RP2350 chips have a fault there (erratum E9).

I2C: ADC 0x4A, knob expander (TCA9555) 0x20, lights (TLC59116) 0x60. The control board may be
unplugged, and audio must work without it.

## Clock and converters

- A system clock of 76.8 MHz divides evenly to the bit clock, which keeps jitter down, and
  stays within the RP2350's 150 MHz rating. USB
  needs its own 48 MHz clock.
- The DACs need no setup. The ADC is a clock follower that makes its own clocks from BCK. Set
  channel 1 to differential input 1 (GUITAR) and channel 2 to differential input 2 (RETURN).
- The two inputs have different polarity paths. Check both and correct in software if needed.

**On:** ANA_ON, wait for the rails, start BCK and LRCK, set up the ADC, send silence,
DAC_UNMUTE, then HP_ON. **Off, or no USB audio:** the reverse order. Never stop the clocks while
the outputs are on.

## USB audio

48 kHz, 24-bit, one clock for both directions, class-compliant (no driver).

| Direction | Channels |
|---|---|
| To the computer | 1 GUITAR, 2 RETURN |
| From the computer | 1, 2 LEFT and RIGHT; 3, 4 headphones; 5 SEND; 6 unused |

**Required:** also offer a plain 2-channel play mode. It feeds LEFT and RIGHT and the
headphones with the same sound and keeps SEND silent. The Pi program uses this mode today.

## USB MIDI

Knobs send clicks, not positions. Any MIDI channel.

| Message | Meaning |
|---|---|
| CC 102, 103, 104, 105, 106 | Gain, bass, middle, treble, main volume. 1 to 63 = clicks clockwise; 127 down to 65 = 1 to 63 clicks counter-clockwise. |
| CC 110 to 115 | GUITAR, SEND, RETURN, LEFT, RIGHT, headphones: 127 plugged in, 0 not. |
| CC 116 | Guitar pad: 127 on, 0 off. Works both ways. |
| Program change 0, 1, 2 | Clean, rhythm, lead (optional footswitches). 10 and up = saved rigs. |

- The computer treats one click as 0.5 dB, or 1 dB for the main volume.
- When USB connects, send all six jack states and the pad state. Repeat them once a second,
  because Linux drops MIDI until a program reads it.
- The pad is off after power-up. Mute briefly while the relay switches.
- Knob pushes are read by the hardware but have no message yet.

## Knobs and lights

- Expander port 0, bits 0 to 7: gain A, B, push; bass A, B, push; middle A, B. Port 1, bits 0 to
  6: middle push; treble A, B, push; volume A, B, push. Contacts close to ground. Encoders have
  30 detents and 15 pulses per turn, so a detent is half a quadrature cycle.
- Lights 0 to 12 run left to right: 9 green, 3 amber, 1 red, at 5 mA full scale. Dim with the
  driver's individual PWM (97 kHz). Do not use its group dimming or blinking, which is slow
  enough to hear.
