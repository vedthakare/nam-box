"""Time nam-box against the C++ core on one CPU core, taking turns, and print medians.

    python3 reference/bench.py [path/to/benchmodel ...]

Each run is 2 s of 48 kHz audio in 64-sample blocks. The C++ tool's fast tanh is
turned off so both sides compute the same function.
"""
import re, statistics, subprocess, sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
models = root / "engine/tests/fixtures/models"
cpp = sys.argv[1:] or [str(root / "reference/build/out/tools/benchmodel")]
RUNS = 15


def ms(command):
    out = subprocess.run(["taskset", "-c", "0", *command], capture_output=True, text=True, check=True)
    return float(re.findall(r"([\d.]+) ?ms", out.stdout)[-1])


for name, size in [("wavenet_a1_standard", None), ("A2", None), ("A2", "0.0"), ("lstm", None)]:
    model = str(models / f"{name}.nam")
    commands = {"nam-box": [str(root / "target/release/nam-box"), "bench", *(["--size", size] if size else []), model]}
    for tool in cpp:
        commands[tool] = [tool, "--no-fast-tanh", *(["--slim", size] if size else []), model]
    times = {who: [] for who in commands}
    for _ in range(RUNS):
        for who, command in commands.items():
            times[who].append(ms(command))
    print(name, f"size {size}" if size else "")
    for who, t in times.items():
        print(f"  {statistics.median(t):8.2f} ms ({min(t):.2f} to {max(t):.2f}), "
              f"{2000 / statistics.median(t):6.1f} x real time  {who}")
