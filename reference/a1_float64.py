"""Run a plain A1 WaveNet capture in 64-bit floats (needs numpy).

The C++ core and nam-rs both compute in 32-bit floats, so neither is exact. This
independent version shows how much of a difference between them is rounding.

    python3 a1_float64.py model.nam input.wav render.wav...
"""
import json, struct, sys, wave
import numpy as np


def read_wav(path):
    data = open(path, "rb").read()
    fmt, bits = struct.unpack("<H", data[20:22])[0], struct.unpack("<H", data[34:36])[0]
    body = data[data.index(b"data") + 8:]
    if fmt in (3, 0xFFFE) and bits == 32:  # hound writes float as "extensible"
        return np.frombuffer(body, "<f4").astype(float)
    assert fmt == 1 and bits == 24
    b = np.frombuffer(body, np.uint8).reshape(-1, 3).astype(np.int64)
    v = b[:, 0] | b[:, 1] << 8 | b[:, 2] << 16
    return (v - ((v >> 23) << 24)) / 2**23


def run(model, x):
    config, weights = model["config"], np.array(model["weights"], np.float32).astype(float)
    assert config.get("head") is None
    at = 0

    def take(*shape):
        nonlocal at
        n = int(np.prod(shape))
        at += n
        return weights[at - n:at].reshape(shape)

    pad = 1 + sum((a["kernel_size"] - 1) * sum(a["dilations"]) for a in config["layers"])
    condition = np.concatenate([np.zeros(pad), x])[None]
    signal, head = condition, 0.0
    for a in config["layers"]:
        assert a["activation"] == "Tanh" and not a["gated"]
        ch, k = a["channels"], a["kernel_size"]
        signal = take(ch, a["input_size"]) @ signal
        for d in a["dilations"]:
            w, bias = take(ch, ch, k), take(ch, 1)
            z = 0
            for i in range(k):
                lag = d * (k - 1 - i)
                delayed = np.concatenate([np.zeros((ch, lag)), signal[:, :signal.shape[1] - lag]], 1)
                z = z + w[:, :, i] @ delayed
            z = np.tanh(z + bias + take(ch, a["condition_size"]) @ condition)
            head = head + z
            w1, b1 = take(ch, ch), take(ch, 1)
            signal = signal + w1 @ z + b1
        head = take(a["head_size"], ch) @ head + (take(a["head_size"], 1) if a["head_bias"] else 0)
    scale = take(1)[0]
    assert at == len(weights)
    return (head * scale)[0, pad:]


if __name__ == "__main__":
    exact = run(json.load(open(sys.argv[1])), read_wav(sys.argv[2]))
    for path in sys.argv[3:]:
        e = read_wav(path) - exact
        i = int(np.abs(e).argmax())
        print(f"{path}: max sample error {np.abs(e).max():.2e} at sample {i}, "
              f"error-to-signal {(e @ e) / (exact @ exact):.2e}")
