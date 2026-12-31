"""A made-up test signal and amp, for testing without hardware.

The signal is laid out like NAM's but is not NAM's, so the real trainer refuses it.
"""

import numpy as np

RATE = 48_000


def guitar(seconds, seed):
    """Random notes and chords at random strengths."""
    rng = np.random.default_rng(seed)
    out = np.zeros(int(seconds * RATE))
    at = 0
    while at < len(out):
        length = int(rng.uniform(0.15, 0.9) * RATE)
        t = np.arange(min(length, len(out) - at)) / RATE
        root = 82.4 * 2 ** (rng.integers(0, 36) / 12)
        for note in [1, 1.5, 2][: rng.integers(1, 4)]:
            for k in range(1, 25):
                if root * note * k < 12_000:
                    pluck = np.exp(-t * (1.5 + 0.5 * k)) * np.sin(np.pi * k * 0.17) / k
                    out[at : at + len(t)] += pluck * np.sin(2 * np.pi * root * note * k * t)
        fade = np.minimum(1, np.minimum(np.arange(len(t)), np.arange(len(t))[::-1]) / 96)
        out[at : at + len(t)] *= fade * 10 ** (rng.uniform(-30, 0) / 20)
        at += length
    return out / np.abs(out).max() * 0.9


def signal(playing=14):
    """Repeat, silence, clicks, sweep, noise, playing, silence, repeat, as in version 3."""
    rng = np.random.default_rng(1)
    repeat = guitar(8.5, 2)
    repeat = np.concatenate([repeat, np.zeros(RATE // 2)])
    clicks = np.zeros(2 * RATE)
    clicks[[RATE // 2, 3 * RATE // 2]] = 1
    t = np.arange(3 * RATE) / RATE
    sweep = 0.8 * np.sin(2 * np.pi * 20 * 3 / np.log(1000) * (1000 ** (t / 3) - 1))
    noise = rng.uniform(-0.5, 0.5, 2 * RATE)
    silence = np.zeros(RATE // 2)
    return np.concatenate(
        [repeat, silence, silence, clicks, sweep, noise, guitar(playing, 3), silence, repeat]
    )


def smooth(x, hertz):
    """A one-pole low-pass filter."""
    keep = np.exp(-2 * np.pi * hertz / RATE)
    response = (1 - keep) * keep ** np.arange(8192)
    size = len(x) + len(response)
    return np.fft.irfft(np.fft.rfft(x, size) * np.fft.rfft(response, size), size)[: len(x)]


def amp(x, delay=0, noise=0.0, gain=8.0, level=0.4, seed=0):
    """Two lopsided distorting stages with tone shaping, then a delay and some hiss."""
    x = x - smooth(x, 120)
    x = np.tanh(gain * x + 0.2) - np.tanh(0.2)
    x = smooth(x - smooth(x, 30), 5_000)
    x = level * np.tanh(1.5 * x)
    x = np.concatenate([np.zeros(delay), x])[: len(x)]
    return x + noise * np.random.default_rng(seed).standard_normal(len(x))
