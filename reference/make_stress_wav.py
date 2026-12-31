"""Write the deterministic stress signal used by the comparison (mono, 48 kHz, 24-bit)."""
import math, random, sys, wave

RATE = 48000
rng = random.Random(1)
x = []
n = RATE // 2
for i in range(n):  # 40 Hz to 16 kHz log sweep, rising from -60 dBFS to full scale
    t = i / RATE
    T = n / RATE
    k = math.log(16000 / 40)
    phase = 2 * math.pi * 40 * T / k * (math.exp(t / T * k) - 1)
    x.append(math.sin(phase) * 10 ** (-3 * (1 - i / n)))
x += [0.0] * 4800
for amp in (1.0, -1.0, 0.1, -0.01):  # impulses
    x += [amp] + [0.0] * 2399
x += [rng.uniform(-1, 1) for _ in range(9600)]  # full-scale noise
x += [rng.uniform(-1e-4, 1e-4) for _ in range(4800)]  # very quiet noise
x += [1.0 if (i // 240) % 2 else -1.0 for i in range(9600)]  # full-scale square
x += [0.0] * 9600  # decay to silence
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(1); w.setsampwidth(3); w.setframerate(RATE)
    w.writeframes(b"".join(
        max(-(2**23), min(2**23 - 1, round(v * 2**23))).to_bytes(3, "little", signed=True) for v in x))
