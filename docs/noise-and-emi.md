# Audio board noise and EMI

**Status: simulated and estimated. No schematic, PCB or measurement exists yet.** The parts
below are assumptions for a design that has not been confirmed. Use this page as a checklist
for the schematic and layout, then replace the numbers with measurements.

## Findings

1. **Hiss should not limit the design.** With a guitar plugged in, the estimate is about
   3.7 µV of hiss at the jack (A-weighted), and the largest part comes from the guitar itself.
2. **The dangerous noise is a 1 kHz whine.** The RP2350's USB port is full speed, so it has
   activity every 1 ms, in the middle of the audio band. It can enter through the supply, a
   shared ground trace, or a nearby signal trace. A careless version of any one of these is
   louder than the hiss.
3. **A usual RF filter can backfire.** In the model, 2.2 kΩ + 100 pF alone resonates with the
   chip pin near the phone bands. A 100 Ω resistor right at the pin removes the peak.
4. **Position beats shielding for the Pi.** Magnetic pickup falls with distance cubed, and
   thin conductive paint does little against it at audio frequencies.

## Rules for the schematic

| Rule | Why (simulated) |
|---|---|
| Input: 1 MΩ to mid-supply, 2.2 kΩ series, 100 pF (C0G) to ground at the jack, then 100 Ω at the op-amp pin. | Worst case in 600 to 1000 MHz goes from -13 dB to -66 dB with the 100 Ω. A ferrite bead in its place did not remove the peak. |
| Do not raise the 100 pF. | It costs 1.4 dB at 5 kHz with a full-volume single coil, like about 1 m more cable. 470 pF costs 5.9 dB. |
| Use a rail-to-rail CMOS input op amp such as OPA320/OPA2320. | It works to both rails at 5 V and below. OPA1642 (input stops 3.5 V below the supply) and OPA1656 (2.25 V below, and needs 4.5 V) do not fit a USB-powered rail. |
| Drive the codec differentially. | Clipping level rises from +2.2 to about +5.4 dBu on a 4.2 V rail. With a guitar connected, hiss improves by only 0.9 dB. |
| Give the analog section its own low-noise regulators: about 4.2 V for op amps, 3.3 V for the codec. | With a 50 mV, 1 kHz disturbance on USB 5 V, noise at the input is 1300 µV with a basic bias divider, 6.5 µV with a 47 µF bias capacitor, and under 0.01 µV with the regulator as well. |
| Buffer the mid-supply bias and filter it with 10 kΩ/10 kΩ and 47 µF. | Bias noise is added directly to the guitar signal. |
| On USB 5 V, use 2.2 µH, 2.2 µF, and 4.7 µF in series with 1 Ω. | Without the damping branch the filter amplifies noise by 14 dB at 65 kHz; with it, 2.7 dB. Keep the total on USB 5 V within the 10 µF hot-plug limit. |
| Run LED dimming above 20 kHz, or use steady current. | A 1 kHz, 3.3 V trace with only 0.01 pF of coupling adds 1.6 to 5.8 µV. |
| Provide a balanced (TRS) line output and a ground-lift option. | An assumed 50 mV ground difference gives 7 mV of hum unbalanced, about 0.2 mV with a 10 Ω lift or a balanced output. |
| Leave a footprint for a full-speed USB isolator. | It is the fallback if a mains-earthed computer still causes hum. It also needs isolated power, which brings its own switching noise. |

## Rules for the PCB

- Four layers, with one unbroken ground plane under everything. Do not split it.
- Place parts in a line: input jack, analog, codec, RP2350, USB. No digital current should
  need to cross the analog end to get home.
- Return digital current through the plane, never through a shared trace. For 30 mA pulses, a
  30 mm x 1 mm shared trace adds 139 µV, and even 0.5 mΩ of shared plane adds 4.6 µV. This is
  why placement matters as well as the plane.
- Keep the input trace under about 10 mm, with ground around it and no digital trace beside or
  below it. A guitar turned down to half volume is about four times more sensitive at 1 kHz.
- Follow Raspberry Pi's reference layout for the RP2350 core regulator, including inductor
  orientation, at the far end from the input.
- Mount the input jack on the board. Use one that shorts the input when unplugged.
- Add pads for a small shield can over the input section. Fit it only if tests show a need.

## Rules for the enclosure

- Guitar input at one end; Pi, 5 V wiring and phone dock at the other. Aim for at least 80 mm
  between Pi power wiring and the input jack.

  | Distance | Loose jack wires | Board-mounted jack |
  |---|---|---|
  | 25 mm | 12 µV | 0.4 µV |
  | 50 mm | 1.5 µV | 0.05 µV |
  | 80 mm | 0.4 µV | 0.01 µV |

- Enclose the audio side in metal or a well-joined conductive coating, bonded to board ground
  beside the input jack. 0.1 pF of stray coupling to 120 V wiring gives about 120 µV of raw hum
  with a guitar connected, so any exposed input wiring matters.
- Nickel or silver-copper paint is suitable (roughly 50 to 65 dB for an ideal unbroken sheet).
  Real boxes do worse because of seams and holes.
- Keep a PCB window away from the input section. A 60 mm opening gives about 0 dB at 2.4 GHz.
- Leave part of the Pi side non-conductive so its Wi-Fi can reach the phone.

## Charts

![Hiss by source](../hardware/simulation/noise-emi/figures/input-noise.png)
![RF rejection](../hardware/simulation/noise-emi/figures/rf-rejection.png)
![Supply filter](../hardware/simulation/noise-emi/figures/supply-filter.png)
![Pickup by distance](../hardware/simulation/noise-emi/figures/pi-distance.png)

All values are in [`results.json`](../hardware/simulation/noise-emi/results.json).

## What to trust

| Result | Confidence |
|---|---|
| Hiss | Fair. ngspice with typical datasheet noise. Op-amp noise is treated as flat, so low-frequency noise is understated. |
| Clipping levels | Good for typical parts. The 4.2 V rail assumes USB stays above about 4.4 V. |
| Supply path | Fair. The filters are simulated. The 50 mV disturbance and op-amp supply rejection curve are assumed, and regulator rejection is cut by 20 dB as margin. |
| RF filter | Trend only. The peak's frequency and height depend on real layout parasitics (3 nH and 10 pF assumed at the pin). |
| Hum, trace, ground and Pi pickup | Order of magnitude. They scale with assumed coupling: 0.5 A in a 10 cm² Pi loop, 30 mA USB pulses. |
| Shielding | Upper bound from flat-sheet and slot formulas, not a 3D field simulation. |

Not covered: a 3D field solve, regulatory emissions, ESD, crystal and clock jitter, headphone
amplifier noise, and hum picked up by the guitar's own pickups. That last one is often the
largest hum in practice, and the box cannot remove it.

## Measure on the breadboard and rev A

1. Record 30 s with the input shorted, then with a guitar at full and half volume.
2. Compare A-weighted hiss with the estimates (2.9 µV shorted, 3.7 µV guitar).
3. Look for peaks at 1 kHz and multiples, 60 Hz and multiples, and the audio block rate.
4. Repeat with the Pi idle and busy, and on battery and mains power.
5. Hold a phone that is sending data near the input, then on its dock.

## Sources

Datasheets: [TAC5242](https://ti.com/lit/gpn/TAC5242), [OPA320](https://www.ti.com/lit/gpn/opa320),
[OPA1656](https://www.ti.com/lit/gpn/opa1656), [OPA1642](https://www.ti.com/lit/gpn/opa1642),
[TPS7A20](https://www.ti.com/lit/gpn/TPS7A20),
[conductive paints](https://www.farnell.com/datasheets/2815374.pdf).
Layout: [Hardware design with RP2350](https://pip-assets.raspberrypi.com/categories/1214-rp2350/documents/RP-008280-DS-2-hardware-design-with-rp2350.pdf).
Pickup values: [sound-au.com](https://sound-au.com/articles/pickups.htm).
Ground loops: [Sound On Sound](https://www.soundonsound.com/node/4909966).

## Run it again

Needs [ngspice](https://ngspice.sourceforge.io) and Python 3. Takes a few seconds.

    cd hardware/simulation/noise-emi
    pip install -r requirements.txt
    python3 simulate.py

Assumptions are at the top of `simulate.py`. The script first checks itself against three
known answers and stops if any is wrong.
