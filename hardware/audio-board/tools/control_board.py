"""Schematic of the control board: five push encoders and the 13-light bar."""
import sys
from kigen import Library, Project, G, num
import parts
from parts import Kit

RAILS = ("GND", "+5V", "+3V3")
KNOBS = ("GAIN", "BASS", "MID", "TREBLE", "VOLUME")


def build(kicad_symbols, folder):
    lib = Library(kicad_symbols)
    parts.setup(lib)
    pr = Project("control-board", lib, RAILS)
    s = pr.sheet("control-board", "NAM box control board")
    k = Kit(s)
    s.frame(4, 4, 34, 50, "Cable from the audio board")
    j = s.add("Conn_01x08", "J1", "AUDIO BOARD", 22, 16, fp="JST_PH_B8B-PH-K_1x08_P2.00mm_Vertical", mpn="B8B-PH-K-S",
              desc="JST PH, 8-way, fitted on the back", text=[(2.5, 0, "left"), (2.5, 2, "left")])
    for p, n in enumerate(("+5V", "GND", "+3V3", "GND", "SDA", "GND", "SCL", "CTRL_INT"), 1):
        s.pin(j, p, n, 2 + (p % 2) * 3 if n[0] in "+G" else 2)
    for i, n in enumerate(("+5V", "+3V3", "GND")):
        s.flag(n, 10 + i * 7, 30)
    k.decap(10, 42, "+5V", [("C1", "1u")]); k.decap(16, 42, "+3V3", [("C2", "10u"), ("C3", "100n"), ("C4", "100n")])
    s.text("Encoders at I2C 0x20, lights at 0x60.\nThe pull-ups are on the audio board.", 6, 46.5, 1.4)

    s.frame(38, 4, 88, 50, "Encoder reader")
    u = s.add("TCA9555PW", "U1", "TCA9555", 62, 26, fp="TSSOP-24_4.4x7.8mm_P0.65mm", mpn="TCA9555PWR", desc="16-bit I2C input expander with interrupt",
              text=[(3, -34, "left"), (3, -32, "left")])
    names = {u.pins[p][3]: p for p in u.pins}
    s.pin(u, names["SCL"], "SCL", 1); s.pin(u, names["SDA"], "SDA", 1); s.pin(u, names["~{INT}"], "CTRL_INT", 1)
    for a in ("A0", "A1", "A2"): s.pin(u, names[a], "GND", 1)
    s.pin(u, names["VCC"], "+3V3", 1); s.pin(u, names["GND"], "GND", 1)
    # port 0 and the first pins of port 1 follow the order of the knobs on the board
    port = [f"P{b}{n}" for b in (0, 1) for n in range(8)]
    port = [q if q in names else q.replace("P", "IO", 1) if q.replace("P", "IO", 1) in names else q.replace("P", "P0" if q[1] == "0" else "P1", 1) for q in port]
    sig = [f"{n}_{x}" for n in KNOBS for x in ("A", "B", "SW")]
    for q, n in zip(port, sig): s.pin(u, names[q], n, 1)
    s.nc(u, names[port[15]])

    s.frame(92, 4, 161, 50, "Light bar: constant current, 97 kHz dimming so it cannot whine in the audio")
    t = s.add("TLC59116PW", "U2", "TLC59116", 112, 28, fp="TSSOP-28_4.4x9.7mm_P0.65mm", mpn="TLC59116IPWR", desc="16-channel constant-current LED driver", text=[(3, -30, "left"), (3, -28, "left")])
    s.pin(t, 26, "SCL", 1); s.pin(t, 27, "SDA", 1); s.pin(t, 25, "+3V3", 1); s.pin(t, 28, "+3V3", 1)
    for p in (2, 3, 4, 5, 10, 19, 24): s.pin(t, p, "GND", 1)
    s.pin(t, 1, "REXT", 1); k.shunt(k.r("R1", "3.74k", 100, 42), "REXT")
    pins = [6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23]
    for i, p in enumerate(pins):
        s.pin(t, p, f"LED{i + 1}", 1) if i < 13 else s.nc(t, p)
    for i in range(13):
        col, x, y = i // 5, 134 + (i // 5) * 10, 10 + (i % 5) * 8
        c, mpn = ("green", "150080VS75000") if i < 9 else ("amber", "150080AS75000") if i < 12 else ("red", "150080RS75000")
        d = s.add("LED", f"D{i + 1}", c, x, y + 1, 90, fp="LED_0805_2012Metric_Pad1.15x1.40mm_HandSolder", mpn=mpn, desc=f"0805 LED, {c}", text=[(-2.2, -1, "right"), (-2.2, 1, "right")])
        s.net("+5V", d.p(2), (0, -1)); s.net(f"LED{i + 1}", d.p(1), (0, 1))
    s.text("R1 sets 5 mA per light. All lights off after power-up.", 94, 47, 1.4)

    s.frame(4, 54, 161, 97, "Knobs: push-button encoders, so the phone and the knobs never disagree")
    n = 0
    for i, name in enumerate(KNOBS):
        x = 24 + i * 31
        e = s.add("RotaryEncoder_Switch_MP", f"SW{i + 1}", name, x, 68, fp="RotaryEncoder_Alps_EC11E-Switch_Vertical_H20mm", mpn="EC11E15244G1",
                  desc="Alps 11 mm encoder, 30 detents, 15 pulses, push switch, 20 mm flat shaft", text=[(-3, -9, "left"), (-3, -7, "left")])
        s.pin(e, "A", f"{name}_A", 1); s.pin(e, "B", f"{name}_B", 1); s.pin(e, "C", "GND", 4)
        s.pin(e, "S1", f"{name}_SW", 1); s.pin(e, "S2", "GND", 1); s.pin(e, "MP", "GND", 1)
        for m, sfx in enumerate("AB"):
            n += 1
            k.shunt(k.r(f"R{n + 1}", "10k", x - 12 + m * 7, 82), "+3V3", f"{name}_{sfx}")
            k.shunt(k.c(f"C{n + 4}", "10n", x + 3 + m * 7, 82), f"{name}_{sfx}")
    s.text("10 k and 10 n clean up contact bounce. The push switches use the expander's own pull-ups.", 6, 93, 1.4)
    pr.write(folder)
    return pr
