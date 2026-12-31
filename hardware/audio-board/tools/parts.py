"""Symbols, footprints and part numbers shared by both boards."""
from kigen import find

R06 = "R_0603_1608Metric_Pad0.98x0.95mm_HandSolder"
C06 = "C_0603_1608Metric_Pad1.08x0.95mm_HandSolder"
C08 = "C_0805_2012Metric_Pad1.18x1.45mm_HandSolder"
C12 = "C_1206_3216Metric_Pad1.33x1.80mm_HandSolder"
C1210 = "C_1210_3225Metric_Pad1.33x2.70mm_HandSolder"
TVS = "D_SOD-323_HandSoldering"

# value -> (footprint, manufacturer part number, note)
CAPS = {
    "100p": (C06, "GRM1885C1H101JA01D", "C0G 50 V"),
    "1n": (C06, "GRM1885C1H102JA01D", "C0G 50 V"),
    "2.2n": (C06, "GRM1885C1H222JA01D", "C0G 50 V"),
    "10n": (C06, "GRM188R71H103KA01D", "X7R 50 V"),
    "100n": (C06, "GRM188R71H104KA93D", "X7R 50 V"),
    "100n C0G": (C12, "C3216C0G1H104J160AA", "C0G 50 V, input coupling, no microphonics"),
    "1u": (C06, "GRM188R71E105KA12D", "X7R 25 V"),
    "2.2u": (C08, "GRM21BR71E225KA73L", "X7R 25 V"),
    "4.7u": (C08, "GRM21BR71E475KA73L", "X7R 25 V"),
    "10u": (C08, "GRM21BR61E106KA73L", "X5R 25 V"),
    "47u": (C1210, "GRM32ER71A476KE15L", "X7R 10 V"),
}


def setup(lib):
    t = lib.take
    for n in ("R", "C", "L", "D", "LED", "D_TVS", "FerriteBead", "RotaryEncoder_Switch_MP"):
        t("Device", n)
    t("MCU_Module", "RaspberryPi_Pico")
    for u in find(lib.syms["RaspberryPi_Pico"], "symbol"):   # AGND and GND are one net on the module
        for pin in find(u, "pin"):
            if find(pin, "number")[0][1] == "33":
                pin[1] = "passive"
    t("Audio", "PCM1862DBT", "PCM1863DBT")
    t("Audio", "PCM5102A", "PCM5102APW")
    t("Amplifier_Operational", "OPA2340", "OPA2320xD")
    t("Amplifier_Operational", "OPA340NA", "OPA320xDBV")
    t("Regulator_Linear", "TPS7A20xxxDBV")
    t("Relay", "Omron_G6K-2", "G6K-2F-Y")
    t("Transistor_FET", "AO3400A")
    t("Connector_Audio", "AudioJack3_Switch")
    for n in (3, 4, 5, 8):
        t("Connector_Generic", f"Conn_01x{n:02d}")
    t("Connector", "TestPoint")
    t("Mechanical", "MountingHole")
    t("Mechanical", "MountingHole_Pad")
    t("Jumper", "SolderJumper_2_Bridged")
    t("Interface_Expansion", "TCA9555PWR", "TCA9555PW")
    i, o, p, pw, po, nc, oc, b = "input", "output", "passive", "power_in", "power_out", "no_connect", "open_collector", "bidirectional"
    lib.box("TPA6139A2PW",
            [("1", "-IN_L", i), None, ("14", "-IN_R", i), None, ("4", "~{MUTE}", i), None, ("12", "GAIN", p), ("7", "NC", nc), ("8", "NC", nc)],
            [("2", "OUT_L", o), None, ("13", "OUT_R", o), ("9", "CP", p), ("6", "CN", p), None, ("5", "VSS", p)],
            [("10", "VDD", pw)], [("3", "GND", pw), ("11", "GND", pw)])
    lib.box("BAV199", [("3", "K1/A2", p)], [("2", "K2", p), None, ("1", "A1", p)], w=12.7)
    lib.box("TLC59116PW",
            [("26", "SCL", i), ("27", "SDA", b), ("25", "~{RESET}", i), None, ("2", "A0", i), ("3", "A1", i),
             ("4", "A2", i), ("5", "A3", i), None, ("1", "REXT", p)],
            [(str(n), f"OUT{k}", oc) for k, n in enumerate([6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23])],
            [("28", "VCC", pw)], [("10", "GND", pw), ("19", "GND", pw), ("24", "GND", pw)])
    lib.box("SHIELD", [("1", "GND", p)], [], w=10.16)


class Kit:
    """Short-hands for placing common parts on a sheet."""

    def __init__(self, s):
        self.s = s

    def r(self, ref, val, x, y, rot=0, mpn=None, **k):
        ohm = val.replace("R", "").replace("k", "K")
        return self.s.add("R", ref, val, x, y, rot, fp=R06, mpn=mpn or f"0603 1% {val}", **k)

    def c(self, ref, val, x, y, rot=0, **k):
        fp, mpn, note = CAPS[val]
        return self.s.add("C", ref, val.split()[0], x, y, rot, fp=fp, mpn=mpn, desc=note, **k)

    def shunt(self, part, top, bot="GND"):
        """Vertical two-pin part with a power symbol or label on each end."""
        self.s.net(top, part.p(1), part.out(1)) if top else None
        self.s.net(bot, part.p(2), part.out(2)) if bot else None

    def decap(self, x, y, rail, caps, pitch=5):
        for i, (ref, val) in enumerate(caps):
            self.shunt(self.c(ref, val, x + i * pitch, y), rail)
