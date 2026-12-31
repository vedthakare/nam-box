#!/usr/bin/env python3
"""Noise and EMI estimates for the PROPOSED audio board (no board exists yet).

Circuit parts are solved by ngspice. Field coupling and shielding use textbook
closed-form estimates. Every number is simulated or estimated, never measured.

Needs ngspice on PATH plus requirements.txt.  Run:  python3 simulate.py
Writes results.json and figures/*.png next to this file.
"""
import json, math, subprocess, tempfile
from pathlib import Path
import numpy as np
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

HERE = Path(__file__).resolve().parent
KT4 = 4 * 1.380649e-23 * 300.15          # ngspice default temperature, 27 C
MU0 = 4e-7 * math.pi

# ---- assumptions -----------------------------------------------------------
# Datasheet values (OPA320, TAC5242, TPS7A20) are typical, not worst case.
EN, IN = 8.5e-9, 0.6e-15                 # OPA320 at 1 kHz, treated as white
CIN_CM, CIN_DIFF = 4e-12, 5e-12          # OPA320 input capacitance
ADC_DIFF = 2.0 / 10 ** (119 / 20)        # TAC5242 differential, V rms A-weighted
ADC_SE = 1.0 / 10 ** (110 / 20)          # TAC5242 single-ended
K = 0.625                                # gain of each half of the ADC driver
G_DIFF = 2 * K                           # jack to differential ADC input
GUITAR = dict(R=6000, L=2.5, C=120e-12, vol=250e3, tone=250e3, ctone=22e-9)      # single coil
HUMBUCKER = dict(R=15200, L=7.9, C=47e-12, vol=500e3, tone=500e3, ctone=22e-9)   # hot bridge humbucker
CABLE_C = 500e-12                        # 5 m at 100 pF/m
RS, CS = 2200, 100e-12                   # chosen RF filter
LDO_PSRR = ([10, 100, 1e3, 1e4, 1e5, 1e6, 1e7], [95, 95, 95, 75, 75, 45, 30])
LDO_DERATE = 20                          # dB lost to low headroom and layout
OPAMP_PSRR_AC = ([10, 1e3, 1e4, 1e5, 1e6, 1e7], [100, 80, 60, 40, 20, 6])  # ASSUMED curve


# ---- helpers ---------------------------------------------------------------
def spice(body, analysis, vectors):
    """Run one ngspice analysis; return (frequency, {vector: array})."""
    with tempfile.TemporaryDirectory() as d:
        plot = "setplot noise1\n" if analysis.startswith("noise") else ""
        net = (f"* generated\n{body}\n.control\nset wr_singlescale\nset numdgt=9\n"
               f"{analysis}\n{plot}wrdata {d}/out.txt {' '.join(vectors)}\n.endc\n.end\n")
        Path(d, "n.cir").write_text(net)
        p = subprocess.run(["ngspice", "-b", f"{d}/n.cir"], capture_output=True, text=True, timeout=50)
        out = Path(d, "out.txt")
        if not out.exists():
            raise RuntimeError(p.stdout + p.stderr + net)
        a = np.loadtxt(out)
    return a[:, 0], {v: a[:, i + 1] for i, v in enumerate(vectors)}


def a_weight(f):
    f2 = np.asarray(f, float) ** 2
    r = (12194**2 * f2**2) / ((f2 + 20.6**2) * np.sqrt((f2 + 107.7**2) * (f2 + 737.9**2)) * (f2 + 12194**2))
    return r * 10 ** (2.0 / 20)


def rms(f, density, weight=True):
    y = (density * (a_weight(f) if weight else 1)) ** 2
    m = (f >= 20) & (f <= 20000)
    return math.sqrt(np.trapezoid(y[m], f[m]))


def db(x):
    return 20 * np.log10(np.maximum(np.abs(x), 1e-30))


def interp_db(f, table):
    return np.interp(np.log10(f), np.log10(table[0]), table[1])


# ---- 1. audio-band input noise --------------------------------------------
def source_net(kind):
    g = HUMBUCKER if kind == "humbucker" else GUITAR
    if kind == "shorted":
        return "Vsig jack 0 dc 0 ac 1"
    vol_top, vol_bot = (1, g["vol"]) if kind != "guitar_half_volume" else (g["vol"] / 2, g["vol"] / 2)
    return f"""Vsig p0 0 dc 0 ac 1
Lp p0 p1 {g['L']}
Rp p1 pk {g['R']}
Cp pk 0 {g['C']}
Rt pk pt {g['tone']}
Ct pt 0 {g['ctone']}
Rv1 pk jack {vol_top}
Rv2 jack 0 {vol_bot}
Cc jack 0 {CABLE_C}"""


def front_end(rs, cs=CS):
    """Buffer and input network. Thermal-noise resistors stand in for en and in."""
    return f"""Rs jack f {max(rs, 1e-3)}
Cs f 0 {cs}
Cac f in 100n
Rbias in 0 1meg
Rin_noise in 0 {KT4 / IN**2}
Ccm in 0 {CIN_CM}
Ren en 0 {EN**2 / KT4}
Ebuf out 0 vol='v(in)+v(en)'"""


def driver_noise():
    """Differential ADC driver plus Vmid buffer, noise referred to the jack."""
    ren = EN**2 / KT4
    f, v = spice(f"""Vsig a 0 dc 0 ac 1
Rm nm 0 {ren}
Em vm 0 nm 0 1
Ri a x 3.2k
Rf x om 2k
Rn1 n1 0 {ren}
Bn1 p1 0 v='v(vm)+v(n1)'
E1 om 0 p1 x 1e6
Rt a y 1.2k
Rb y vm 2k
Rn2 n2 0 {ren}
Bn2 op 0 v='v(y)+v(n2)'
Ed out 0 op om 1""", "noise v(out) Vsig dec 50 10 100k", ["onoise_spectrum"])
    return rms(f, v["onoise_spectrum"]) / G_DIFF


def input_noise(kind, rs, adc="diff"):
    f, v = spice(source_net(kind) + "\n" + front_end(rs), "noise v(out) Vsig dec 100 10 100k", ["onoise_spectrum"])
    d = v["onoise_spectrum"]
    analog = rms(f, d)
    if adc == "diff":
        drive, conv = driver_noise(), ADC_DIFF / G_DIFF
    else:
        drive, conv = 0.0, ADC_SE
    return dict(guitar_and_buffer=analog, driver=drive, adc=conv, total=math.sqrt(analog**2 + drive**2 + conv**2))


def treble_loss(rs, cs):
    """Level change at 5 kHz caused by the RF filter, guitar at full volume."""
    f, v = spice(source_net("guitar") + "\n" + front_end(rs, cs), "ac dec 200 100 20k", ["vdb(in)"])
    f, v0 = spice(source_net("guitar") + "\n" + front_end(0, 1e-15), "ac dec 200 100 20k", ["vdb(in)"])
    return float(np.interp(5000, f, v["vdb(in)"] - v0["vdb(in)"]))


# ---- 2. RF filter ----------------------------------------------------------
def rf_filter(rs, cs, trace_nh, bead=False, rpin=1e-3):
    """Voltage at op-amp pin relative to jack EMF, 150 ohm source, with parasitics."""
    pin = 6e-12 + CIN_CM                 # pin plus pad and trace
    r = f"Rs a b {rs}\nCrs a b 0.05p" if rs else "Rs a b 1m"
    b = "Rb jack a1 0.3\nLb a1 a 1.5u\nRbp a1 a 1000\nCbp a1 a 0.5p" if bead else "Rb jack a 1m"
    c = f"Cs b c1 {cs}\nLs c1 0 {(0.7 + trace_nh) * 1e-9}" if cs else ""
    return spice(f"Vrf s 0 ac 1\nRsrc s jack 150\n{b}\n{r}\n{c}\nRpin b b2 {rpin}\nLpin b2 in 3n\nCpin in 0 {pin}",
                 "ac dec 60 100k 3g", ["vdb(in)"])


# ---- 3. supply -------------------------------------------------------------
def supply_filter(kind):
    """5 V USB to LDO input. Total capacitance stays under the 10 uF USB hot-plug limit."""
    load = "Rload out 0 80"
    src = "Vusb s 0 ac 1\nRcab s u 0.15\nLcab u v 500n"
    nets = {
        "none": "Rl v out 1m\nCo out 0 1u",
        "undamped": "Lf v x 2.2u\nRf x out 0.05\nCo out o1 2.2u\nRo o1 0 5m",
        "damped": "Lf v x 2.2u\nRf x out 0.05\nCo out o1 2.2u\nRo o1 0 5m\nCd out d1 4.7u\nRd d1 0 1",
    }
    return spice(f"{src}\n{nets[kind]}\n{load}", "ac dec 100 10 10meg", ["vdb(out)"])


def vmid_filter(cap):
    """Rail to Vmid through a 10k/10k divider; cap None means 100 nF only."""
    return spice(f"V1 r 0 ac 1\nR1 r m 10k\nR2 m 0 10k\nC1 m c {cap}\nRe c 0 20m", "ac dec 100 10 10meg", ["vdb(m)"])


def frame_pulse_harmonics(peak, width=100e-6, period=1e-3, n=20):
    k = np.arange(1, n + 1)
    amp = 2 * peak * width / period * np.abs(np.sinc(k * width / period)) / math.sqrt(2)
    return k / period, amp


def aw_sum(f, v):
    return math.sqrt(np.sum((v * a_weight(f)) ** 2))


# ---- 4. fields -------------------------------------------------------------
def z_node(kind):
    """|Z| at the buffer input: 1 A test current with the source silenced."""
    s = source_net(kind).replace("dc 0 ac 1", "dc 0") if kind != "unplugged" else "Rx jack 0 1g"
    return spice(f"{s}\n{front_end(RS)}\nItest 0 in ac 1", "ac dec 50 20 100k", ["vm(in)"])


def loop_pickup(distance, current=0.5, src_area=10e-4, rx_area=3e-4, f=1000):
    """rms volts induced on input wiring by a loop of current, on-axis dipole."""
    return 2 * math.pi * f * (MU0 * current * src_area / (2 * math.pi * distance**3)) * rx_area


def sheet_se(rs):
    return db(1 + 377 / (2 * rs))


def slot_se(length, f):
    return max(0.0, float(db(3e8 / f / (2 * length))))


# ---- figures ---------------------------------------------------------------
BLUE, ORANGE, AQUA = "#257de0", "#f47230", "#00b894"
INK, INK2, GRID = "#191919", "#666666", "#e6e6e6"
plt.rcParams.update({"font.family": "DejaVu Sans", "font.size": 9, "text.color": INK, "axes.labelcolor": INK2,
                     "xtick.color": INK2, "ytick.color": INK2, "axes.edgecolor": GRID})


def axes(title, xlabel, ylabel):
    fig, ax = plt.subplots(figsize=(7, 3.9), dpi=200)
    ax.set_title(title, loc="left", fontsize=11, fontweight="bold", color=INK, pad=12)
    ax.set_xlabel(xlabel); ax.set_ylabel(ylabel)
    ax.grid(True, axis="y", color=GRID, lw=.8); ax.set_axisbelow(True)
    for s in ("top", "right", "left"): ax.spines[s].set_visible(False)
    ax.tick_params(length=0)
    return fig, ax


def save(fig, name):
    fig.text(0.99, 0.01, "Simulated, not measured", ha="right", fontsize=7, color=INK2)
    fig.tight_layout(rect=(0, .02, 1, 1)); fig.savefig(HERE / "figures" / name); plt.close(fig)


def logline(ax, series):
    for (x, y, lab), c in zip(series, (BLUE, ORANGE, AQUA)):
        ax.semilogx(x, y, color=c, lw=2, label=lab)
    ax.legend(frameon=False, fontsize=8, loc="best", labelcolor=INK)


# ---- main ------------------------------------------------------------------
def main():
    (HERE / "figures").mkdir(exist_ok=True)
    R = {"status": "simulated or estimated, not measured"}

    # Known-answer checks, so a broken netlist or integration cannot pass silently.
    f, v = spice("Vs a 0 dc 0 ac 1\nR1 a b 10k\nR2 b 0 1t", "noise v(b) Vs dec 50 10 100k", ["onoise_spectrum"])
    assert abs(v["onoise_spectrum"][50] / math.sqrt(KT4 * 1e4) - 1) < .01
    f, v = spice("Vs a 0 ac 1\nR1 a b 1k\nC1 b 0 159.155n", "ac dec 100 100 10k", ["vdb(b)"])
    assert abs(np.interp(1000, f, v["vdb(b)"]) + 3.01) < .05
    assert abs(float(db(a_weight(1000)))) < .05

    n = {}
    for kind in ("shorted", "guitar", "guitar_half_volume", "humbucker"):
        for rs in (0, 1000, 2200, 10000, 47000):
            n[f"{kind}/{rs}"] = input_noise(kind, rs)
        n[f"{kind}/{RS}/single_ended"] = input_noise(kind, RS, "se")
    R["input_noise_uV_A"] = {k: {a: round(b * 1e6, 2) for a, b in x.items()} for k, x in n.items()}
    R["treble_change_5kHz_dB"] = {f"{r}ohm_{c*1e12:.0f}pF": round(treble_loss(r, c), 2)
                                  for r, c in ((2200, 47e-12), (2200, 100e-12), (2200, 470e-12), (2200, 1e-9))}
    R["max_input"] = {name: dict(Vrms=round(x, 2), dBu=round(float(db(x / .7746)), 1)) for name, x in
                      {"single_ended_ADC_unity": 1.0, "5V_rail_OPA320": 4.9 / 2 / math.sqrt(2),
                       "4.2V_rail_OPA320": 4.1 / 2 / math.sqrt(2), "3.3V_rail_OPA320": 3.2 / 2 / math.sqrt(2),
                       "ADC_full_scale_diff": 2 / G_DIFF}.items()}

    rf = {"No filter": rf_filter(0, 0, 0), "2.2 kΩ + 100 pF at the jack": rf_filter(RS, CS, 0.5),
          "Same, plus 100 Ω at the chip pin": rf_filter(RS, CS, 0.5, rpin=100),
          "RC plus ferrite bead, no pin resistor": rf_filter(RS, CS, 0.5, True),
          "RC with a long 10 nH ground path": rf_filter(RS, CS, 10)}
    R["rf_at_opamp_dB"] = {k: {n_: round(float(np.interp(x, f, v["vdb(in)"])), 1) for n_, x in
                               {"1MHz": 1e6, "100MHz": 1e8, "2.4GHz": 2.4e9}.items()}
                           for k, (f, v) in rf.items()}
    for k, (f, v) in rf.items():         # worst case over the cellular bands, so a resonance cannot hide
        R["rf_at_opamp_dB"][k]["worst_600-1000MHz"] = round(float(v["vdb(in)"][(f > 6e8) & (f < 1e9)].max()), 1)
    # Square-law demodulation. EMIRR 42 dB is the OPA1656 900 MHz figure; OPA320 gives none.
    R["rf_demod_uV_from_100mV_cellular_worst"] = {
        k: float(f"{(0.1 * 10 ** (x['worst_600-1000MHz'] / 20)) ** 2 / 0.1 * 10 ** (-42 / 20) * 1e6:.2g}")
        for k, x in R["rf_at_opamp_dB"].items()}

    sup = {k: supply_filter(k) for k in ("none", "undamped", "damped")}
    R["supply_filter_peak_dB"] = {k: dict(gain=round(float(v["vdb(out)"].max()), 1),
                                          at_kHz=round(float(f[v["vdb(out)"].argmax()] / 1e3), 1)) for k, (f, v) in sup.items()}
    # 50 mV peak-to-peak-ish frame ripple: pulse train, 1 kHz fundamental
    fh, vh = frame_pulse_harmonics(50e-3)
    fv, bad = vmid_filter("100n"); _, good = vmid_filter("47u")
    gv = lambda v: 10 ** (np.interp(np.log10(fh), np.log10(fv), v["vdb(m)"]) / 20)
    amp = 10 ** (-interp_db(fh, OPAMP_PSRR_AC) / 20)
    fs, vs = sup["damped"]
    filt = 10 ** (np.interp(np.log10(fh), np.log10(fs), vs["vdb(out)"]) / 20)
    ldo = 10 ** (-(interp_db(fh, LDO_PSRR) - LDO_DERATE) / 20)
    # Vmid noise appears as full signal at the jack-referred input; op-amp PSRR adds
    R["usb_ripple_at_input_uV_A"] = {
        "raw_5V_vmid_100nF": round(aw_sum(fh, vh * np.hypot(gv(bad), amp)) * 1e6, 3),
        "raw_5V_vmid_47uF": round(aw_sum(fh, vh * np.hypot(gv(good), amp)) * 1e6, 3),
        "filter_LDO_vmid_47uF": round(aw_sum(fh, vh * filt * ldo * np.hypot(gv(good), amp)) * 1e6, 5)}
    fg, ig = frame_pulse_harmonics(30e-3)
    R["shared_ground_uV_A"] = {name: round(aw_sum(fg, ig * r) * 1e6, 2) for name, r in
                               {"30mm_x_1mm_trace_15mohm": 15e-3, "solid_plane_0.5mohm": .5e-3, "connector_pin_20mohm": 20e-3}.items()}

    zs = {k: z_node(k) for k in ("guitar", "guitar_half_volume", "unplugged")}
    zat = lambda k, x: float(np.interp(x, zs[k][0], zs[k][1]["vm(in)"]))
    R["input_node_impedance_kohm"] = {k: {str(x): round(zat(k, x) / 1e3, 1) for x in (60, 1000, 4000)} for k in zs}
    R["mains_hum_uV_via_0.1pF"] = {k: round(120 * 2 * math.pi * 60 * .1e-12 * zat(k, 60) * 1e6, 1) for k in zs}
    pwm = 3.3 * 2 / math.pi / math.sqrt(2)            # rms fundamental of a 3.3 V square wave
    R["1kHz_3.3V_trace_uV"] = {k: {f"{c}pF": round(pwm * 2 * math.pi * 1e3 * c * 1e-12 * zat(k, 1e3) * 1e6, 2)
                                   for c in (.001, .01, .1)} for k in ("guitar", "guitar_half_volume")}
    R["pi_loop_pickup_uV"] = {f"{int(d*1000)}mm": {"untwisted_3cm2": round(loop_pickup(d) * 1e6, 2),
                                                   "tight_0.1cm2": round(loop_pickup(d, rx_area=1e-5) * 1e6, 3)} for d in (.025, .05, .08, .1, .15)}
    R["sheet_shielding_dB"] = {k: round(float(sheet_se(x)), 0) for k, x in
                               {"nickel_paint_0.7ohm_sq": .7, "silver_copper_paint_0.11ohm_sq": .11, "graphite_paint_100ohm_sq": 100}.items()}
    R["opening_shielding_dB"] = {f"{int(l*1000)}mm": {n_: round(slot_se(l, x), 0) for n_, x in
                                 {"100MHz": 1e8, "900MHz": 9e8, "2.4GHz": 2.4e9}.items()} for l in (.01, .02, .06, .12)}
    vloop, rsh, rrest = 50e-3, .05, .3
    unb = lambda lift: vloop * rsh / (rsh + rrest + lift)
    R["ground_loop_50mV_hum_at_output_uV"] = {"unbalanced": round(unb(0) * 1e6), "10ohm_lift": round(unb(10) * 1e6),
                                               "balanced_50dB_CMRR": round(vloop * 10 ** (-50 / 20) * 1e6)}
    (HERE / "results.json").write_text(json.dumps(R, indent=2, ensure_ascii=False) + "\n")

    # figures
    fig, ax = axes("Hiss at the guitar jack, by where it comes from", "", "µV rms, A-weighted")
    rows = [("Shorted\ndifferential", "shorted/2200"), ("Shorted\nsingle-ended", "shorted/2200/single_ended"),
            ("Guitar\ndifferential", "guitar/2200"), ("Guitar\nsingle-ended", "guitar/2200/single_ended")]
    for j, (key, lab, c) in enumerate((("guitar_and_buffer", "Guitar + input buffer", BLUE), ("driver", "ADC driver", ORANGE), ("adc", "ADC", AQUA))):
        x = np.arange(4) + (j - 1) * .26; y = [R["input_noise_uV_A"][k][key] for _, k in rows]
        ax.bar(x, y, .24, color=c, label=lab)
        for a, b in zip(x, y): ax.text(a, b + .08, f"{b:.1f}" if b else "none", ha="center", fontsize=8, color=INK)
    ax.set_xticks(range(4), [r[0] for r in rows]); ax.legend(frameon=False, fontsize=8, labelcolor=INK)
    save(fig, "input-noise.png")
    fig, ax = axes("Radio energy reaching the input chip", "Frequency (Hz)", "dB relative to cable pickup")
    logline(ax, [(f, v["vdb(in)"], k) for k, (f, v) in list(rf.items())[:3]]); save(fig, "rf-rejection.png")
    fig, ax = axes("USB supply noise after the 5 V filter, before the regulator", "Frequency (Hz)", "dB")
    names = {"none": "No filter", "undamped": "LC filter, undamped", "damped": "LC filter, damped"}
    logline(ax, [(f, v["vdb(out)"], names[k]) for k, (f, v) in sup.items()]); save(fig, "supply-filter.png")
    fig, ax = axes("1 kHz pickup from a Pi power loop, by distance", "Distance from Pi power wiring (mm)", "µV rms (log scale)")
    d = np.linspace(.02, .16, 80)
    ax.semilogy(d * 1e3, [loop_pickup(x) * 1e6 for x in d], color=BLUE, lw=2, label="Loose jack wires (3 cm² loop)")
    ax.semilogy(d * 1e3, [loop_pickup(x, rx_area=1e-5) * 1e6 for x in d], color=ORANGE, lw=2, label="Board-mounted jack over plane (0.1 cm²)")
    ax.legend(frameon=False, fontsize=8, labelcolor=INK); save(fig, "pi-distance.png")
    print(json.dumps(R, indent=1, ensure_ascii=False))


if __name__ == "__main__":
    main()
