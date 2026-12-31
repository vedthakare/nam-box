# Audio board and control board, revision A

**Status: designed on a computer only. Neither board has been built or measured, and a person
must review both before anything is ordered.** Every level and noise figure here is a
calculation or a datasheet value.

![Audio board](fab/audio-board/audio-board-top.png)

> - A tube amp must always be connected to a speaker or suitable load box. Never connect an
>   amp's speaker output to this board.
> - Never open a tube amp for this project; its capacitors can hold a lethal charge.
> - USB power only; no mains wiring inside the enclosure.
> - Ask the owner before any PCB order or purchase.

The box is two boards joined by one 8-wire cable:

- **Audio board**: guitar in, line out left and right, send and return, headphones. It is a
  USB sound card for the computer, run by a Raspberry Pi Pico 2 soldered on as a part.
- **Control board**: five push-button knobs and a 13-light level bar, under the sloping top.

## Files

| For | Open |
|---|---|
| Schematic | [audio](fab/audio-board/audio-board-schematic.pdf), [control](fab/control-board/control-board-schematic.pdf) |
| Soldering | `fab/*/*-assembly.html` (click a part to find it on the board), or the PDF |
| Parts | [bom.csv](bom.csv), one line per part number for both boards |
| Board maker | `fab/*/*-gerbers.zip` |
| Editing | `main/audio-board.kicad_pro`, `control/control-board.kicad_pro` (KiCad 10) |
| Firmware | [firmware-interface.md](firmware-interface.md) |

## Design choices

| Choice | Why |
|---|---|
| Pico 2 module instead of a bare RP2350 | Its fine-pitch chip, crystal, flash, regulator and USB socket arrive working. |
| Every other part has visible leads or end caps | All of it can be soldered with an iron, and any joint can be inspected and reworked. The finest pitch is 0.5 mm, on U6. |
| Guitar input is always 1 MΩ, with a relay pad | The pad taps the middle of the 1 MΩ, so the pickup sees the same load either way. Clips at about +5.4 dBu, or +11.4 dBu with the pad on. |
| Separate SEND and RETURN | One pair does effects loops, re-amping, and capturing a pedal or a preamp. RETURN takes up to about +19 dBu. |
| Separate converter for headphones | Headphones can have their own volume or mix while LEFT and RIGHT feed an amp or desk. |
| LEFT, RIGHT and SEND are impedance-balanced | A balanced (TRS) cable rejects ground hum; a plain guitar cable still works. JP1 is a ground lift, closed on a new board. |
| Endless knobs | The phone can change a setting and the knob is never in the wrong place. |
| Lights dim at 97 kHz with constant current | Slower dimming would whine in the guitar input. |

The noise rules come from the EMI study (`docs/noise-and-emi.md`, in its own pull request).
This layout follows them: an unbroken ground layer, separate low-noise regulators, the guitar
input at the far corner from USB, and pads for a shield can that is fitted only if tests show a
need. Two differences to know about:

- The guitar track is about 13 mm from the jack to the RF filter; the study asks for about 10.
- A ground lift helps a balanced cable. By my reasoning it does little for a plain guitar
  cable, though the study suggests it would. Rev A can settle that by measurement.

## Review before ordering

The rule and electrical checks pass, but they cannot see these:

- [x] Pins of the three symbols drawn for this project match their datasheets:
      [TPA6139A2](https://www.ti.com/lit/gpn/tpa6139a2), [TLC59116](https://ti.com/lit/gpn/TLC59116),
      [BAV199](https://www.farnell.com/datasheets/2242062.pdf).
- [ ] Print both boards at 1:1 and lay the real jacks, encoders and Pico on the paper. The
      jack footprint was measured from Neutrik's 3D model.
- [ ] Check which face the EC11E shaft length is measured from. The enclosure allows for a tip
      20 or 26.5 mm above the board.
- [ ] Agree the headphone jack with the enclosure. Best match:
      [Cliff FC681374V](https://www.cliffuk.co.uk/products/jacksockets/FC681374V.pdf). It has the
      tip break contact, but it reaches 17.5 mm back and its thread is only 4.5 mm long, so the
      front wall must be about 2.2 mm thick around it instead of 3.
- [ ] Confirm the board outline and holes against the current enclosure model.
- [ ] Recheck stock on the day. See Parts and prices.

A shield can is not planned. The relay is 5.57 mm tall, so a can needs about 7 mm inside, and the
only stock 25 x 20 mm can found (Harwin S02-25200300) is 3 mm tall. One could be folded from thin
tinplate if tests show a need.

## Parts and prices

`bom.csv` lists price, stock and seller for one box, read from sellers' pages. Most were read on
31 December 2026; the date column marks older copies. The listed parts come to **about $88**,
before shipping, tax and tariffs. That leaves out ordinary resistors and small capacitors, the
cable parts and the boards themselves, none of which were priced.

- Three chips are low at the seller listed: OPA320 (94), PCM1863 (64) and TCA9555 (113).
- TPS7A2033 was in stock only at LCSC. Mouser expects more in April 2027.
- LP5907 has the same pins as TPS7A2033 but must not replace it: it allows 10 uF at most on its
  output, and this board has about 60 uF.

Board options: 4 layers, 1.6 mm, 0.15 mm track and gap, 0.3 mm drill, any color. ENIG (gold)
finish makes the fine-pitch pads easier. Default FR-4 stack; there is no controlled impedance.

## Cables

| From | To | Wires |
|---|---|---|
| J7, audio | J1, control (on its underside) | 8-way JST PH, **pin 1 to pin 1**. Many ready-made cables are reversed. Check with a meter: reversed, 5 V lands on a logic line. |
| J6 PHONES | Panel jack | 1 left, 2 ground, 3 right, 4 ground, 5 tip break contact. On the Cliff jack: 1 to its tag 3, 2 and 4 to tag 1, 3 to tag 2, 5 to tag 4. |
| J8 FOOTSWITCH, optional | Switches or pedal | 1 = 3.3 V, 2 = switch 1, 3 = switch 2, 4 = ground |
| J9 DEBUG, optional | 3.3 V serial adapter | 1 ground, 2 board sends, 3 board receives |

## Assembly

Leave U4 and U6 to U10 off until the supplies have been measured.

1. Small parts on the top: fine-pitch chips first when using paste and a hot plate. With an
   iron, start with the regulators U1, U2 and U3 and their capacitors.
2. Pico 2, flat on its pads. Solder two opposite corners, check that it is square, then the
   rest. Leave its three debug pads if they are not needed.
3. Supply checks, below. Then the remaining chips.
4. Jacks and connectors last. Seat the jacks against the rear panel before soldering.
5. Control board: chips, lights and filters, then J1 on the **underside**. Bolt the encoders to
   the plate loosely before soldering, so that the shafts line up.

C26, C27 and C31 have no printed label. The assembly page shows where they go.

## First power-up

Use a current-limited USB supply or a cheap USB meter. Stop if anything gets hot. Steps 1 to 4 come
before the remaining chips, 5 and 6 after. A few lines of MicroPython are enough to set the pins.

| Step | Measure | Expect |
|---|---|---|
| 1 | 5 V and 3.3 V pins to ground, unpowered | No short |
| 2 | Hold BOOTSEL, plug in USB | Pico appears as a drive; analog rails stay off |
| 3 | ANA_ON high | TP1 4.2 V, TP2 3.3 V, TP3 3.3 V |
| 4 | TP5 | 2.1 V |
| 5 | Scan the I2C bus | 0x4A, plus 0x20 and 0x60 with the control board |
| 6 | Each jack's switch line | High only with a plug in |

Then, before a guitar or an amp is connected:

1. Play a tone from LEFT and RIGHT into a meter: about 2.1 V RMS at full scale. Check that
   power-up, power-down and unplugging USB do not thump, with cheap headphones and not on a head.
2. Feed 1 kHz into GUITAR and raise it until it clips, pad off and pad on.
3. Record 30 s with GUITAR shorted, then with a guitar. Compare with the study's 2.9 and
   3.7 µV A-weighted, and look for 1 kHz and its multiples.
4. Repeat with the lights at half brightness, the computer busy, and a phone on the dock.
5. Measure round-trip delay with a cable from LEFT to GUITAR. The project target is under 10 ms.

## Changing the design

Everything is generated by `tools/`; edits made in KiCad are overwritten by the next build.

    ./build.sh          # rebuild schematics, boards, parts list and fabrication files
    ./build.sh check    # electrical and design rule checks only

This needs Docker and takes about a minute. Schematics are in `tools/main_board.py` and
`tools/control_board.py`, placement in `tools/*_layout.py`. The build reuses the routes in
`tools/routes/`, so after moving a part or changing a connection, run `place` for that board,
open the DSN file in [Freerouting](https://github.com/freerouting/freerouting) 2.1.0 and save
the result there. A rebuild also clears `fab/`; the clickable assembly pages come from
[InteractiveHtmlBom](https://github.com/openscopeproject/InteractiveHtmlBom) and are made
separately.

Positions in the layout scripts use the enclosure's axes: X right, Y toward the rear.
