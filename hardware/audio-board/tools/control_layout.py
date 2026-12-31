"""Placement of the control board. X is U and Y is V in the enclosure's top-plate plane. Run by build.sh."""
import sys
from layout import pcbnew

OUT = [(-6.5, 9), (93.5, 9), (93.5, -67), (-6.5, -67)]
SHAFT = {"SW1": (5, -55), "SW2": (31, -55), "SW3": (57, -55), "SW4": (83, -55), "SW5": (44, -5)}

P = {r: (u - 7.5, v + 2.5, 0) for r, (u, v) in SHAFT.items()}
P.update({f"D{i + 1}": (2 + 7 * i, -36.5, 0) for i in range(13)})
# contact filters sit between each knob and the lights, the volume knob's beside it
n = 0
for r, (u, v) in SHAFT.items():
    for m in (0, 1):
        n += 1
        x, y = (u - 5.5 + m * 7, v + 11) if r != "SW5" else (u - 14 , v + 3 - m * 6)
        P[f"R{n + 1}"] = (x, y, 0); P[f"C{n + 4}"] = (x, y - 1.9, 0)
P.update({"U1": (22, -20, 90), "C2": (14.6, -21.6, 90), "C3": (17, -15.2, 0), "U2": (50, -25.5, 90), "C4": (57.5, -20, 90), "R1": (42.4, -21, 90),
          "J1": (-2.4, -32, 90, "back"), "C1": (4.2, -31, 0)})


def tune(L):
    L.zone("GND", "1", OUT, name="GND_PLANE")
    L.fanout()
    L.power("+5V", [(-6, -39.5), (88.5, -39.5), (88.5, -30), (-6, -30)], prio=3)
    L.power("+3V3", OUT, prio=2)


def finish(L):
    for l in "FB":
        L.zone("GND", l, OUT, name=f"GND_{l}")
    for (u, v), n in zip(SHAFT.values(), ("GAIN", "BASS", "MID", "TREBLE", "VOLUME")):
        L.text(n, u, v - 10.4, 1.5); L.text(n, u, v, 1.5, "B")
    L.text("NAM BOX CONTROL  REV A", 70, -10, 1.5); L.text("NAM BOX CONTROL  REV A", 44, -28, 1.8, "B"); L.text("TO AUDIO BOARD", 6, -25, 1.2, "B", 90)


if __name__ == "__main__":
    import flow
    flow.run("control-board", sys.argv, (60, 80), P, OUT, tune, finish)
