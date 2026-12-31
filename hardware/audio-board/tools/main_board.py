"""Schematic of the NAM box main audio board."""
import sys
from kigen import Library, Project, G, num
import parts
from parts import Kit, TVS

RAILS = ("GND", "+5V", "+5VF", "+3V3", "+4V2A", "+3V3A", "+3V3H")


def build(kicad_symbols, folder):
    lib = Library(kicad_symbols)
    parts.setup(lib)
    pr = Project("audio-board", lib, RAILS)
    root = pr.sheet("audio-board", "NAM box audio board", "A4")
    ctl = pr.sheet("controller", "1. Controller and power")
    inp = pr.sheet("input", "2. Guitar input, return and ADC")
    out = pr.sheet("output", "3. Outputs, send and headphones")
    pr.link(root, [(ctl, 8, 16, 28, 12), (inp, 44, 16, 28, 12), (out, 80, 16, 28, 12)])
    root.text("NAM box audio board, rev A", 8, 6, 4, True)
    root.text("USB audio interface for a Raspberry Pi or PC. 2 channels in (guitar, return), 6 channels out (line L/R, headphones L/R, send).\n"
              "Not built or measured. A person must review this schematic before any order.", 8, 9.5, 1.8)
    root.text("Pico 2 (RP2350): USB audio + MIDI,\nI2S clock master, knobs, lights.\nFiltered 5 V and four quiet supplies.", 10, 19, 1.8)
    root.text("1 Mohm guitar buffer with a switchable\n-6 dB pad for hot pickups.\nBalanced line-level return. PCM1863 ADC.", 46, 19, 1.8)
    root.text("One PCM5102A DAC each for line out,\nheadphones and send, so each has its\nown level and can be muted alone.", 82, 19, 1.8)
    root.text("Signal path\n"
              "  GUITAR jack > RF filter > pad relay > OPA2320 buffer + inverter > PCM1863 > I2S > Pico 2 > USB > NAM engine\n"
              "  NAM engine > USB > Pico 2 > I2S > PCM5102A > LEFT / RIGHT, SEND, and TPA6139A2 > headphones\n\n"
              "Ground: one unbroken plane. Do not split it. Only mounting hole H1, beside the guitar jack, joins ground to the case.\n"
              "Supplies: +5V from USB, +5VF after the damped filter, +4V2A op amps, +3V3A ADC and line/send DACs, +3V3H headphone DAC and amp, +3V3 from the Pico (digital only).\n"
              "Never connect a guitar amp's speaker output to any jack on this board.", 8, 33, 1.8)
    for i, (ref, x) in enumerate((("H2", 60), ("H3", 68), ("H4", 76), ("H5", 84))):
        root.add("MountingHole", ref, "M2.5", x, 52, fp="MountingHole_2.7mm_M2.5", bom=False, text=[(2, -1, "left"), (2, 1, "left")])
    h = root.add("MountingHole_Pad", "H1", "M2.5 case bond", 48, 52, fp="MountingHole_2.7mm_M2.5_Pad_Via", bom=False,
                 text=[(2, -2, "left"), (2, 0, "left")])
    root.net("GND", h.p(1), h.out(1))
    root.text("Mounting holes", 40, 50, 1.8)

    controller(ctl)
    analog_in(inp)
    outputs(out)
    pr.write(folder)
    return pr


def controller(s):
    k = Kit(s)
    # ---- Pico 2
    s.frame(4, 4, 80, 58, "Raspberry Pi Pico 2 module")
    a = s.add("RaspberryPi_Pico", "A1", "Raspberry Pi Pico 2", 38, 32, fp="RaspberryPi_Pico_SMD_HandSolder", mpn="SC1631",
              desc="RP2350 module, no headers", text=[(-19, -42, "left"), (-19, -40, "left")])
    left = {1: "DET_RIGHT", 2: "DET_LEFT", 4: "BCK", 5: "LRCK", 6: "DAC_LINE_D", 7: "DAC_SEND_D", 9: "DAC_HP_D", 10: "ADC_D",
            11: "PAD_ON", 12: "DAC_UNMUTE", 14: "DET_RETURN", 15: "DET_SEND", 16: "UART_TX", 17: "UART_RX", 19: "DET_GUITAR"}
    right = {24: "DET_HP", 25: "HP_ON", 26: "SDA_P", 27: "SCL_P", 29: "CTRL_INT", 31: "FOOT1", 32: "FOOT2", 34: "ANA_ON"}
    for p, n in {**left, **right}.items():
        s.pin(a, p, n, 2)
    s.nc(a, 20, 21, 22, 30, 35, 37, 39)
    s.pin(a, 40, "+5V"); s.pin(a, 36, "+3V3"); s.pin(a, 3, "GND"); s.pin(a, 33, "GND")
    s.text("GP0, GP1, GP10, GP11, GP14: plug detect. Use the internal pull-ups. High = plugged in.\n"
           "GP2 to GP7: I2S. Keep BCK and LRCK next to each other for PIO.\n"
           "GP8: guitar pad on. GP9: DAC un-mute. GP12/13: debug UART.\n"
           "GP18: headphone plug. GP19: headphone amp on. GP20/21: I2C0. GP22: control board interrupt.\n"
           "GP26/27: footswitches or an expression pedal (ADC). GP28: analog supplies on.\n"
           "GP15, GP16, GP17: spare. GP23 on the module: set high to force low-noise PWM mode.", 6, 50, 1.5)
    # ---- series resistors
    s.frame(84, 4, 118, 58, "I2S and I2C series resistors (at the Pico)")
    rows = [("R1", "33R", "BCK", "BCK_A"), ("R2", "33R", "LRCK", "LRCK_A"), ("R3", "33R", "BCK", "BCK_H"),
            ("R4", "33R", "LRCK", "LRCK_H"), ("R5", "33R", "DAC_LINE_D", "LINE_DIN"), ("R6", "33R", "DAC_SEND_D", "SEND_DIN"),
            ("R7", "33R", "DAC_HP_D", "HP_DIN"), ("R8", "33R", "SDA_P", "SDA"), ("R9", "33R", "SCL_P", "SCL")]
    for i, (ref, v, x, y) in enumerate(rows):
        r = k.r(ref, v, 100, 10 + i * 4, 90)
        s.pin(r, 1, x, 2); s.pin(r, 2, y, 2)
    for i, (ref, n) in enumerate((("R10", "SDA"), ("R11", "SCL"))):
        k.shunt(k.r(ref, "2.2k", 94 + i * 7, 51), "+3V3", n)
    k.shunt(k.r("R12", "10k", 108, 51), "+3V3", "CTRL_INT"); k.shunt(k.r("R51", "100k", 114, 51), "DAC_UNMUTE")
    # ---- supplies
    s.frame(4, 60, 118, 112, "Supplies: damped USB filter, then one low-noise regulator per job")
    l1 = s.add("L", "L1", "2.2uH", 16, 68, 90, fp="L_APV_ANR3015", mpn="NRS3015T2R2MNGJ", desc="2.2 uH, 1.5 A shielded")
    s.pin(l1, 1, "+5V", 2)
    b = (num(l1.p(2)[0] + 24 * G), l1.p(2)[1])
    s.wire(l1.p(2), b); s.net("+5VF", b, (1, 0))
    c1 = k.c("C1", "2.2u", 24, 71.5); s.wire(c1.p(1), (c1.p(1)[0], b[1])); s.net("GND", c1.p(2), (0, 1))
    c2 = k.c("C2", "4.7u", 31, 71.5); s.wire(c2.p(1), (c2.p(1)[0], b[1]))
    r13 = k.r("R13", "1R", 31, 76.5); s.wire(c2.p(2), r13.p(1)); s.net("GND", r13.p(2), (0, 1))
    s.text("Total capacitance on USB 5 V stays near 10 uF.\nThe regulators stay off until the firmware sets ANA_ON.\nC2 with R13 damps the filter: without them it amplifies\nnoise by 14 dB near 65 kHz (docs/noise-and-emi.md).", 44, 74, 1.5)
    for i, (u, val, mpn, rail, ci, co) in enumerate((
            ("U1", "TPS7A2042 4.2V", "TPS7A2042PDBVR", "+4V2A", "C3", "C4"), ("U2", "TPS7A2033 3.3V", "TPS7A2033PDBVR", "+3V3A", "C5", "C6"),
            ("U3", "TPS7A2033 3.3V", "TPS7A2033PDBVR", "+3V3H", "C7", "C8"))):
        x = 20 + i * 36
        q = s.add("TPS7A20xxxDBV", u, val, x, 90, fp="SOT-23-5_HandSoldering", mpn=mpn, desc="300 mA, 7 uV noise regulator", text=[(-4, -9, "left"), (-4, -7, "left")])
        cin, cou = k.c(ci, "1u", x - 8, 92.5), k.c(co, "1u", x + 7, 92.5)
        s.wire(q.p(1), (cin.p(1)[0], q.p(1)[1])); s.wire(cin.p(1), (cin.p(1)[0], q.p(1)[1])); s.net("+5VF", (cin.p(1)[0], q.p(1)[1]), (0, -1))
        s.wire(q.p(5), (cou.p(1)[0], q.p(5)[1])); s.wire(cou.p(1), (cou.p(1)[0], q.p(5)[1])); s.net(rail, (cou.p(1)[0], q.p(5)[1]), (0, -1))
        for c in (cin, cou): s.net("GND", c.p(2), (0, 1))
        s.pin(q, 3, "ANA_ON"); s.pin(q, 2, "GND"); s.nc(q, 4)
    k.shunt(k.r("R14", "100k", 12, 103), "ANA_ON")
    for i, n in enumerate(("+5VF",)):
        s.flag(n, 26 + i * 6, 100)
    for i, (n, l) in enumerate((("+4V2A", "4V2A"), ("+3V3A", "3V3A"), ("+3V3H", "3V3H"), ("GND", "GND"))):
        t = s.add("TestPoint", f"TP{i + 1}", l, 40 + i * 8, 103, fp="TestPoint_Pad_D1.5mm", bom=False, text=[(1.5, -4, "left"), (1.5, -2, "left")])
        s.net(n, t.p(1), (0, 1))
    # ---- connectors
    s.frame(122, 4, 161, 60, "Control board, footswitches, debug")
    j = s.add("Conn_01x08", "J7", "CONTROL", 142, 16, fp="JST_PH_B8B-PH-K_1x08_P2.00mm_Vertical", mpn="B8B-PH-K-S", desc="JST PH, 8-way, to the control board",
              text=[(2.5, 0, "left"), (2.5, 2, "left")])
    for p, n in enumerate(("+5V", "GND", "+3V3", "GND", "SDA", "GND", "SCL", "CTRL_INT"), 1):
        s.pin(j, p, n, 2 + (p % 2) * 3 if n[0] in "+G" else 2)
    j8 = s.add("Conn_01x04", "J8", "FOOT", 142, 34, fp="JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical", mpn="B4B-PH-K-S", desc="JST PH, 4-way, optional footswitch or pedal",
               text=[(2.5, 0, "left"), (2.5, 2, "left")])
    for p, n in enumerate(("+3V3", "FOOT1_J", "FOOT2_J", "GND"), 1):
        s.pin(j8, p, n, 3 if n[0] in "+G" else 2)
    for i in (0, 1):
        r = k.r(f"R{15 + i}", "1k", 139, 42 + i * 4, 90)
        s.pin(r, 1, f"FOOT{i + 1}_J", 2); s.pin(r, 2, f"FOOT{i + 1}", 2)
        k.shunt(k.c(f"C{9 + i}", "10n", 152 + i * 5, 38), f"FOOT{i + 1}")
    j9 = s.add("Conn_01x03", "J9", "UART", 142, 54, fp="PinHeader_1x03_P2.54mm_Vertical", mpn="3-pin 2.54 mm header", desc="Debug serial, optional",
               text=[(2.5, 0, "left"), (2.5, 2, "left")])
    for p, n in enumerate(("GND", "UART_TX", "UART_RX"), 1):
        s.pin(j9, p, n, 2)


def jack(s, k, ref, name, x, y, sleeve="GND"):
    j = s.add("AudioJack3_Switch", ref, name, x, y, fp="Jack_6.35mm_Neutrik_NRJ6HF_Horizontal", mpn="NRJ6HF",
              desc="Neutrik 6.35 mm TRS jack, switched, insulated nose", text=[(-6, -12, "left"), (-6, -10, "left")])
    return j


def detect(s, k, j, n, r, c, x, y):
    """Sleeve switch opens when a plug goes in, so the pulled-up line goes high."""
    s.pin(j, "SN", f"{n}_SW", 1)
    q = k.r(r, "1k", x, y, 90)
    s.pin(q, 1, f"{n}_SW", 1); s.wire(q.p(2), (num(q.p(2)[0] + 3 * G), q.p(2)[1])); s.net(f"DET_{n}", (num(q.p(2)[0] + 3 * G), q.p(2)[1]), (1, 0))
    d = k.c(c, "100n", q.p(2)[0] / G + 1.5, y + 3.5)
    s.wire(d.p(1), (d.p(1)[0], q.p(2)[1])); s.net("GND", d.p(2), (0, 1))


def analog_in(s):
    k = Kit(s)
    s.frame(4, 4, 118, 50, "Guitar input: 1 Mohm, clips at +5.4 dBu (pad off) or +11.4 dBu (pad on)")
    j = jack(s, k, "J1", "GUITAR", 10, 18)
    y = j.p("T")[1] / G
    r17 = k.r("R17", "2.2k", 22, y, 90); s.wire(j.p("T"), r17.p(1))
    s.net("GND", j.p("S"), (1, 0)); s.net("GND", j.p("R"), (1, 0)); s.net("GND", j.p("TN"), (1, 0)); s.nc(j, "RN")
    detect(s, k, j, "GUITAR", "R18", "C11", 12, 33)
    c12 = k.c("C12", "100p", 26, y + 3); s.wire(r17.p(2), (c12.p(1)[0], r17.p(2)[1])); s.wire(c12.p(1), (c12.p(1)[0], r17.p(2)[1])); s.net("GND", c12.p(2), (0, 1))
    c13 = k.c("C13", "100n C0G", 31, y, 90); s.wire((c12.p(1)[0], r17.p(2)[1]), c13.p(1))
    # 1 Mohm made of two halves: the middle is the -6 dB tap
    xh = 36
    r19 = k.r("R19", "499k", xh, y + 4); r20 = k.r("R20", "499k", xh, y + 11)
    s.wire(c13.p(2), (xh * G, num(y * G))); s.wire((num(xh * G), num(y * G)), r19.p(1)); s.wire(r19.p(2), r20.p(1)); s.net("VMID", r20.p(2), (0, 1))
    s.net("GTR_HI", (num(xh * G), num(y * G)), (0, -1))
    mid = (num(xh * G), num((y + 7.5) * G)); s.wire(mid, (num(mid[0] + 2 * G), mid[1])); s.net("GTR_MID", (num(mid[0] + 2 * G), mid[1]), (1, 0))
    kk = s.add("G6K-2F-Y", "K1", "G6K-2F-Y DC5", 52, 24, fp="Relay_DPDT_Omron_G6K-2F-Y", mpn="G6K-2F-Y DC5", desc="Signal relay: guitar pad, off at rest",
               text=[(17, -1, "left"), (17, 1, "left")])
    s.pin(kk, "12", "GTR_HI"); s.pin(kk, "14", "GTR_MID"); s.pin(kk, "11", "GTR_SEL"); s.nc(kk, "21", "22", "24")
    s.pin(kk, "A1", "+5VF"); s.pin(kk, "A2", "PAD_COIL")
    d1 = s.add("BAV199", "D1", "BAV199", 72, 13, fp="SOT-23_Handsoldering", mpn="BAV199,215", desc="Low-leakage input clamp", text=[(-3, -8, "left"), (-3, -6, "left")])
    s.pin(d1, 3, "GTR_SEL"); s.pin(d1, 2, "+4V2A"); s.pin(d1, 1, "GND")
    # buffer and inverter
    r21 = k.r("R21", "100R", 72, 24, 90); s.pin(r21, 1, "GTR_SEL", 1)
    ua = s.add("OPA2320xD", "U4", "OPA2320", 82, 25, unit=1, fp="SOIC-8_3.9x4.9mm_P1.27mm", mpn="OPA2320AIDR", desc="Rail-to-rail CMOS op amp, 7 nV/rtHz", text=[(0, -8, "left"), (0, -6, "left")])
    s.wire(r21.p(2), ua.p(3))
    fb = num(ua.p(2)[1] + 2.5 * G)
    s.wire(ua.p(2), (ua.p(2)[0], fb), (ua.p(1)[0], fb), ua.p(1))
    s.net("BUF_P", (num(ua.p(1)[0] + 2 * G), ua.p(1)[1]), (1, 0)); s.wire(ua.p(1), (num(ua.p(1)[0] + 2 * G), ua.p(1)[1]))
    r22 = k.r("R22", "2.2k", 75, 39, 90); s.pin(r22, 1, "BUF_P", 1)
    ub = s.add("OPA2320xD", "U4", "OPA2320", 86, 38, unit=2, fp="SOIC-8_3.9x4.9mm_P1.27mm", mpn="OPA2320AIDR", text=[(0, -7, "left"), (0, -5, "left")])
    s.wire(r22.p(2), ub.p(6)); s.pin(ub, 5, "VMID", 1)
    r23 = k.r("R23", "2.2k", 86, 43, 90); xn = num(80 * G)
    s.wire((xn, ub.p(6)[1]), (xn, r23.p(1)[1]), r23.p(1)); s.wire(r23.p(2), (ub.p(7)[0], r23.p(2)[1]), ub.p(7))
    s.wire(ub.p(7), (num(ub.p(7)[0] + 2 * G), ub.p(7)[1])); s.net("BUF_N", (num(ub.p(7)[0] + 2 * G), ub.p(7)[1]), (1, 0))
    uc = s.add("OPA2320xD", "U4", "OPA2320", 98, 38, unit=3, fp="SOIC-8_3.9x4.9mm_P1.27mm", mpn="OPA2320AIDR", text=[(3, -1, "left"), (3, 1, "left")])
    s.pin(uc, 8, "+4V2A"); s.pin(uc, 4, "GND")
    k.decap(107, 38, "+4V2A", [("C14", "100n"), ("C15", "10u")])
    s.text("Pad off: the relay picks the full signal. Pad on: it picks the middle of the 1 Mohm pair, so the input stays 1 Mohm.", 40, 46, 1.5)
    # differential drive
    for i, (r, c, src, dst, yy) in enumerate((("R24", "C17", "BUF_P", "ADC_LP", 14), ("R25", "C18", "BUF_N", "ADC_LM", 22))):
        q = k.r(r, "100R", 99, yy, 90); s.pin(q, 1, src, 1)
        cc = k.c(c, "10u", 110, yy, 90); s.wire(q.p(2), cc.p(1)); s.pin(cc, 2, dst, 1)
        if i == 0:
            c16 = k.c("C16", "2.2n", 104.5, 18); s.wire(c16.p(1), (c16.p(1)[0], q.p(2)[1]))
        else:
            s.wire(c16.p(2), (c16.p(2)[0], q.p(2)[1]))
    # mid supply
    s.frame(122, 4, 161, 50, "Buffered mid-supply (VMID, 2.1 V)")
    r26, r27 = k.r("R26", "10k", 128, 16), k.r("R27", "10k", 128, 23)
    s.net("+4V2A", r26.p(1), (0, -1)); s.net("GND", r27.p(2), (0, 1)); s.wire(r26.p(2), r27.p(1))
    ym = num(19.5 * G)
    u5 = s.add("OPA320xDBV", "U5", "OPA320", 143, 20.5, fp="SOT-23-5_HandSoldering", mpn="OPA320AIDBVR", desc="Buffers the mid-supply", text=[(3, -7, "left"), (3, -5, "left")])
    s.wire((num(128 * G), ym), (u5.p(3)[0], ym)); s.wire(u5.p(3), (u5.p(3)[0], ym))
    c19 = k.c("C19", "47u", 134, 23); s.wire(c19.p(1), (c19.p(1)[0], ym)); s.net("GND", c19.p(2), (0, 1))
    fy = num(u5.p(4)[1] + 3 * G)
    s.wire(u5.p(4), (u5.p(4)[0], fy), (num(u5.p(1)[0] + G), fy), (num(u5.p(1)[0] + G), u5.p(1)[1]), u5.p(1))
    s.wire((num(u5.p(1)[0] + G), u5.p(1)[1]), (num(u5.p(1)[0] + 3 * G), u5.p(1)[1])); s.net("VMID", (num(u5.p(1)[0] + 3 * G), u5.p(1)[1]), (1, 0))
    s.net("+4V2A", u5.p(5), (0, -1)); s.net("GND", u5.p(2), (0, 1))
    k.decap(152, 34, "+4V2A", [("C20", "100n")])
    tp = s.add("TestPoint", "TP5", "VMID", 140, 36, fp="TestPoint_Pad_D1.5mm", bom=False, text=[(1.5, -4, "left"), (1.5, -2, "left")]); s.net("VMID", tp.p(1), (0, 1))
    tp = s.add("TestPoint", "TP6", "BUF", 130, 36, fp="TestPoint_Pad_D1.5mm", bom=False, text=[(1.5, -4, "left"), (1.5, -2, "left")]); s.net("BUF_P", tp.p(1), (0, 1))
    # relay driver
    s.frame(122, 52, 161, 76, "Pad relay driver")
    q1 = s.add("AO3400A", "Q1", "AO3400A", 142, 66, fp="SOT-23_Handsoldering", mpn="AO3400A", desc="N-channel MOSFET", text=[(6, -1, "left"), (6, 1, "left")])
    r28 = k.r("R28", "100R", 131, 66, 90); s.pin(r28, 1, "PAD_ON", 1); s.wire(r28.p(2), q1.p(1)); s.net("GND", q1.p(2), (0, 1))
    r29 = k.r("R29", "100k", 136, 69.5); s.wire(r29.p(1), (r29.p(1)[0], q1.p(1)[1])); s.net("GND", r29.p(2), (0, 1))
    d2 = s.add("D", "D2", "1N4148W", 143, 59, 270, fp="D_SOD-123", mpn="1N4148W-7-F", desc="Relay coil diode", text=[(-9, -1, "left"), (-9, 1, "left")])
    s.net("+5VF", d2.p(1), (0, -1)); s.wire(d2.p(2), (d2.p(2)[0], num(62 * G)), (q1.p(3)[0], num(62 * G)), q1.p(3))
    s.wire((d2.p(2)[0], num(62 * G)), (num(150 * G), num(62 * G))) if d2.p(2)[0] >= q1.p(3)[0] else s.wire((q1.p(3)[0], num(62 * G)), (num(150 * G), num(62 * G)))
    s.net("PAD_COIL", (num(150 * G), num(62 * G)), (1, 0))
    sh = s.add("SHIELD", "SH1", "25x20 shield can pads", 140, 82, fp="Shield_Frame_25x20mm", bom=False, desc="Fit a can only if tests show a need",
               text=[(-4, -6, "left"), (-4, -4, "left")]); s.pin(sh, 1, "GND", 1)
    # return
    s.frame(4, 52, 60, 112, "Return: balanced or unbalanced, up to +19 dBu, 14 kohm")
    j3 = jack(s, k, "J3", "RETURN", 10, 70)
    s.net("GND", j3.p("S"), (1, 0)); s.net("GND", j3.p("TN"), (1, 0)); s.net("GND", j3.p("RN"), (1, 0))
    s.pin(j3, "T", "RET_T", 1); s.pin(j3, "R", "RET_R", 1)
    detect(s, k, j3, "RETURN", "R30", "C21", 12, 82)
    for i, (n, d, r1, r2, c1, c2, dst) in enumerate((("RET_T", "D3", "R31", "R32", "C22", "C23", "ADC_RP"), ("RET_R", "D4", "R33", "R34", "C24", "C25", "ADC_RM"))):
        yy = 64 + i * 26
        a = k.r(r1, "10k", 34, yy, 90)
        s.wire(a.p(1), (num(28 * G), a.p(1)[1])); s.net(n, (num(28 * G), a.p(1)[1]), (-1, 0))
        t = s.add("D_TVS", d, "15V", 30, yy + 4, 270, fp=TVS, mpn="PESD15VL1BA,115", desc="15 V bidirectional ESD diode", text=[(1.9, -1, "left"), (1.9, 1, "left")])
        s.wire(t.p(1), (t.p(1)[0], a.p(1)[1])); s.net("GND", t.p(2), (0, 1))
        b = k.r(r2, "5.1k", 38, yy + 4); c = k.c(c1, "1n", 43, yy + 4); e = k.c(c2, "10u", 49, yy, 90)
        s.wire(a.p(2), e.p(1))
        for z in (b, c): s.wire(z.p(1), (z.p(1)[0], a.p(2)[1])); s.net("GND", z.p(2), (0, 1))
        s.pin(e, 2, dst, 1)
    s.text("A plain (TS) plug grounds the ring, which\nturns the balanced input into a normal one.", 8, 100, 1.5)
    # ADC
    s.frame(64, 52, 118, 112, "ADC: PCM1863 at I2C 0x4A, slave, PLL from BCK")
    u = s.add("PCM1863DBT", "U6", "PCM1863", 90, 82, fp="TSSOP-30_4.4x7.8mm_P0.5mm", mpn="PCM1863DBTR", desc="2-channel 110 dB audio ADC", text=[(8, -34, "left"), (8, -32, "left")])
    for p, n in ((3, "ADC_LP"), (1, "ADC_LM"), (4, "ADC_RP"), (2, "ADC_RM"), (17, "BCK_A"), (16, "LRCK_A"), (23, "SDA"), (24, "SCL"), (6, "ADC_VREF")):
        s.pin(u, p, n, 1)
    s.nc(u, 5, 9, 19, 20, 21, 22, 27, 28, 29, 30)
    for p in (10, 15, 25, 26, 7, 12): s.pin(u, p, "GND", 1)
    s.pin(u, 8, "+3V3A"); s.pin(u, 13, "+3V3A", 2); s.pin(u, 14, "+3V3A", 1); s.pin(u, 11, "ADC_LDO", 2)
    r35 = k.r("R35", "33R", 106, 78, 90); s.ell(u.p(18), r35.p(1)); s.pin(r35, 2, "ADC_D", 1)
    k.decap(124, 93, "+3V3A", [("C26", "100n"), ("C27", "10u"), ("C28", "100n"), ("C29", "10u")])
    k.decap(144, 93, "ADC_VREF", [("C30", "1u")]); k.decap(149, 93, "ADC_LDO", [("C31", "100n"), ("C32", "10u")])
    s.flag("ADC_LDO", 158, 84)
    s.text("ADC decoupling: C26/C27 at AVDD, C28/C29 at DVDD and IOVDD", 122, 98, 1.5)


def dac(s, k, u, x, y, din, bck, lrck, rail, c0, name):
    q = s.add("PCM5102APW", u, "PCM5102A", x, y, fp="TSSOP-20_4.4x6.5mm_P0.65mm", mpn="PCM5102APWR", desc="Stereo DAC, 112 dB, ground-centred output",
              text=[(-14, -19, "left"), (-14, -17, "left")])
    for p, n in ((13, bck), (14, din), (15, lrck), (17, "DAC_UNMUTE"), (12, "GND"), (10, "GND"), (16, "GND"), (11, rail),
                 (3, "GND"), (9, "GND"), (19, "GND"), (1, rail), (8, rail), (20, rail)):
        s.pin(q, p, n, {15: 4, 14: 1, 13: 4, 12: 1, 11: 4, 10: 1, 17: 4, 16: 1}.get(p, 1))
    f = [f"C{c0 + i}" for i in range(9)]
    fly = k.c(f[0], "2.2u", x + 10, y + .5)
    s.wire(q.p(2), fly.p(1)); s.wire(q.p(4), fly.p(2))
    s.pin(q, 5, f"{name}_VNEG", 1); s.pin(q, 18, f"{name}_LDO", 1)
    yd = y + 15
    k.decap(x - 13, yd, rail, [(f[1], "100n"), (f[2], "10u"), (f[3], "100n"), (f[4], "10u"), (f[5], "1u")], 4.5)
    k.decap(x + 10.5, yd, f"{name}_VNEG", [(f[6], "2.2u")]); k.decap(x + 16.5, yd, f"{name}_LDO", [(f[7], "1u")])
    return q


def outputs(s):
    k = Kit(s)
    blocks = [("Line outputs: LEFT and RIGHT, impedance-balanced, 2.1 Vrms (+8.7 dBu)", "U7", "LINE", "+3V3A", 36, 4),
              ("Send: re-amping and effects loop", "U8", "SEND", "+3V3A", 50, 41),
              ("Headphones", "U9", "HP", "+3V3H", 64, 78)]
    for title, u, n, rail, c0, y0 in blocks:
        s.frame(4, y0, 161, y0 + 35, title)
        bus = "H" if n == "HP" else "A"
        q = dac(s, k, u, 25, y0 + 15.5 - .5, f"{n}_DIN", f"BCK_{bus}", f"LRCK_{bus}", rail, c0, n)
        s.pin(q, 6, f"{n}_L", 3); s.pin(q, 7, f"{n}_R", 1)

    def line(yy, src, rs, cs, d, j, dst):
        a = k.r(rs, "470R", 60, yy, 90); s.pin(a, 1, src, 1)
        e = (num(75 * G), a.p(2)[1]); s.wire(a.p(2), e); s.net(dst, e, (1, 0))
        c = k.c(cs, "2.2n", 65, yy + 3.5); s.wire(c.p(1), (c.p(1)[0], a.p(2)[1])); s.net("GND", c.p(2), (0, 1))
        if d:
            t = s.add("D_TVS", d, "5V", 70.5, yy + 3.5, 270, fp=TVS, mpn="PESD5V0S1BA,115", desc="5 V bidirectional ESD diode", text=[(1.9, -1, "left"), (1.9, 1, "left")])
            s.wire(t.p(1), (t.p(1)[0], a.p(2)[1])); s.net("GND", t.p(2), (0, 1))

    # LINE: C36-C43, SEND: C50-C57, HP: C64-C71
    line(12, "LINE_L", "R36", "C44", "D5", None, "LEFT_T"); line(21, "GND", "R37", "C45", None, None, "LEFT_R")
    line(28.5, "GND", "R39", "C47", None, None, "RIGHT_R")
    a = k.r("R38", "470R", 88, 12, 90); s.pin(a, 1, "LINE_R", 1)
    e = (num(103 * G), a.p(2)[1]); s.wire(a.p(2), e); s.net("RIGHT_T", e, (1, 0))
    c = k.c("C46", "2.2n", 93, 15.5); s.wire(c.p(1), (c.p(1)[0], a.p(2)[1])); s.net("GND", c.p(2), (0, 1))
    t = s.add("D_TVS", "D6", "5V", 98.5, 15.5, 270, fp=TVS, mpn="PESD5V0S1BA,115", desc="5 V bidirectional ESD diode", text=[(1.9, -1, "left"), (1.9, 1, "left")])
    s.wire(t.p(1), (t.p(1)[0], a.p(2)[1])); s.net("GND", t.p(2), (0, 1))
    line(49, "SEND_L", "R40", "C58", "D7", None, "SEND_T"); line(60, "GND", "R41", "C59", None, None, "SEND_R1")
    tp = s.add("TestPoint", "TP7", "SPARE OUT", 86, 52, fp="TestPoint_Pad_D1.5mm", bom=False, text=[(1.5, -4, "left"), (1.5, -2, "left")]); s.net("SEND_R", tp.p(1), (0, 1))
    for ref, n, x, y, r, c in (("J4", "LEFT", 116, 17, "R42", "C48"), ("J5", "RIGHT", 142, 17, "R43", "C49"), ("J2", "SEND", 116, 54, "R44", "C60")):
        j = jack(s, k, ref, n, x, y)
        s.pin(j, "T", f"{n}_T", 1); s.pin(j, "R", "SEND_R1" if n == "SEND" else f"{n}_R", 1); s.pin(j, "S", "OUT_SLEEVE", 1); s.nc(j, "TN", "RN")
        detect(s, k, j, n, r, c, x, y + 11)
    # ground lift
    jp = s.add("SolderJumper_2_Bridged", "JP1", "GROUND LIFT", 140, 47, fp="SolderJumper-2_P1.3mm_Bridged_RoundedPad1.0x1.5mm", bom=False)
    s.pin(jp, 1, "OUT_SLEEVE", 1); s.pin(jp, 2, "GND", 1)
    k.shunt(k.r("R45", "10R", 137, 55), "OUT_SLEEVE"); k.shunt(k.c("C61", "100n", 144, 55), "OUT_SLEEVE")
    s.text("JP1 is closed on a new board. Cut it only if a balanced\ncable still hums. With a plain guitar cable a lift does not\nhelp, so use a balanced (TRS) cable first.", 134, 62, 1.5)
    # headphones
    yb = 78
    amp = s.add("TPA6139A2PW", "U10", "TPA6139A2", 92, yb + 13, fp="TSSOP-14_4.4x5mm_P0.65mm", mpn="TPA6139A2PWR", desc="25 mW ground-centred headphone amp", text=[(2, -15, "left"), (2, -13, "left")])
    for i, (n, p, r, c, cc) in enumerate((("HP_L", 1, "R46", "C72", "C73"), ("HP_R", 14, "R47", "C74", "C75"))):
        yy = yb + 8 + i * 13
        a = k.r(r, "470R", 58, yy, 90); s.pin(a, 1, n, 1)
        f = k.c(c, "2.2n", 62.5, yy + 3.5); g = k.c(cc, "1u", 69, yy, 90)
        s.wire(a.p(2), g.p(1)); s.wire(f.p(1), (f.p(1)[0], a.p(2)[1])); s.net("GND", f.p(2), (0, 1))
        s.pin(g, 2, f"AMP_{n[-1]}", 1); s.pin(amp, p, f"AMP_{n[-1]}", 1)
    s.pin(amp, 4, "HP_ON", 1); s.pin(amp, 10, "+3V3H"); s.pin(amp, 3, "GND"); s.pin(amp, 11, "GND"); s.nc(amp, 7, 8)
    k.shunt(k.r("R48", "82k", 79, yb + 26), "AMP_GAIN"); s.pin(amp, 12, "AMP_GAIN", 1)
    k.shunt(k.r("R49", "100k", 72, yb + 26 + .0), "HP_ON")
    s.pin(amp, 9, "AMP_CP", 1); s.pin(amp, 6, "AMP_CN", 1); s.pin(amp, 5, "AMP_VSS", 1)
    k.shunt(k.c("C76", "1u", 86, yb + 26), "AMP_CP", "AMP_CN"); k.shunt(k.c("C77", "1u", 93, yb + 26), "AMP_VSS")
    k.decap(100, yb + 26, "+3V3H", [("C78", "1u"), ("C79", "10u")])
    for i, (p, fbn, c, d, n) in enumerate(((2, "FB1", "C80", "D8", "PH_L"), (13, "FB2", "C81", "D9", "PH_R"))):
        yy = yb + 7 + i * 9
        s.pin(amp, p, f"AMPO_{n[-1]}", 1)
        f = s.add("FerriteBead", fbn, "600R", 118, yy, 90, fp="L_0805_2012Metric_Pad1.05x1.20mm_HandSolder", mpn="BLM21AG601SN1D", desc="600 R at 100 MHz")
        s.pin(f, 1, f"AMPO_{n[-1]}", 1)
        e = (num(133 * G), f.p(2)[1]); s.wire(f.p(2), e); s.net(n, e, (1, 0))
        z = k.c(c, "1n", 123, yy + 3.5); t = s.add("D_TVS", d, "5V", 128.5, yy + 3.5, 270, fp=TVS, mpn="PESD5V0S1BA,115", desc="5 V bidirectional ESD diode", text=[(1.9, -1, "left"), (1.9, 1, "left")])
        for w in (z, t): s.wire(w.p(1), (w.p(1)[0], f.p(2)[1])); s.net("GND", w.p(2), (0, 1))
    j6 = s.add("Conn_01x05", "J6", "PHONES", 152, yb + 12, fp="JST_PH_B5B-PH-K_1x05_P2.00mm_Vertical", mpn="B5B-PH-K-S", desc="JST PH, 5-way, to the 3.5 mm panel jack", text=[(2.5, 0, "left"), (2.5, 2, "left")])
    for p, n in enumerate(("PH_L", "GND", "PH_R", "GND", "PH_SW"), 1):
        s.pin(j6, p, n, 4 if n == "GND" else 1)
    r = k.r("R50", "1k", 150, yb + 19.5, 90); s.pin(r, 1, "PH_SW", 1); s.pin(r, 2, "DET_HP", 1)
    k.shunt(k.r("R52", "2.2k", 134, yb + 12), "PH_L")
    s.text("Wire the panel jack's tip break contact to pin 5. With no plug it\nsits at 0 V through R52. With a plug it opens and reads high.", 136, yb + 3, 1.2)


if __name__ == "__main__":
    build(sys.argv[1], sys.argv[2])
