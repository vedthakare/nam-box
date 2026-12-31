'use strict';
// A dry guitar for trying sounds without plugging in: plucked strings, worked out by maths.

function makeRiff(rate) {
  const beat = 60 / 104, out = new Float32Array(Math.round(rate * beat * 32));
  let seed = 7;
  const noise = () => (seed = (seed * 48271) % 2147483647) / 1073741823.5 - 1;

  // midi note, start and length in beats, loudness, palm mute
  const pluck = (note, start, beats, loud = 1, muted = false) => {
    const hz = 440 * 2 ** ((note - 69) / 12), period = rate / hz - 0.5;
    const size = Math.floor(period), part = period - size;
    const line = new Float32Array(size + 1);
    for (let i = 0, soft = 0; i <= size; i++) line[i] = soft += (noise() - soft) * (muted ? 0.25 : 0.5);
    // Picking near the bridge cancels some overtones.
    const pick = Math.max(1, Math.round(size * 0.13)), first = line.slice();
    for (let i = 0; i <= size; i++) line[i] -= first[(i + pick) % (size + 1)];
    const keep = 10 ** (-3 / (hz * (muted ? 0.35 : 4.5))), length = Math.round(beats * beat * rate);
    const from = Math.round(start * beat * rate);
    let at = 0, before = 0;
    for (let i = 0; i < length + 900; i++) {
      const a = line[at], b = line[(at + 1) % (size + 1)];
      const now = a * (1 - part) + b * part;
      line[at] = (now + before) * 0.5 * keep;
      before = now;
      at = (at + 1) % (size + 1);
      out[(from + i) % out.length] += now * loud * Math.min(1, i / 40) * Math.max(0, Math.min(1, (length + 900 - i) / 900));
    }
  };
  const power = (root, start, beats, loud, muted) => {
    pluck(root, start, beats, loud, muted);
    pluck(root + 7, start + 0.012, beats, loud * 0.8, muted);
    pluck(root + 12, start + 0.022, beats, loud * 0.6, muted);
  };

  for (const bar of [0, 8]) {
    power(40, bar, 1.4, 1);
    for (const t of [1.5, 2, 2.25, 2.5]) pluck(40, bar + t, 0.25, 0.9, true);
    power(43, bar + 3, 0.9, 0.95);
    for (const t of [4, 4.25, 4.5]) pluck(40, bar + t, 0.25, 0.9, true);
    power(45, bar + 5, 0.9, 0.95);
    power(bar ? 47 : 46, bar + 6, 0.9, 0.95);
    power(bar ? 50 : 45, bar + 7, 0.95, 0.95);
  }
  // Open chords that ring, then a short lead line.
  [[40, 47, 52, 55, 59, 64], [36, 43, 48, 52, 55, 64], [43, 47, 50, 55, 59, 67], [38, 45, 50, 57, 62, 66]]
    .forEach((chord, i) => chord.forEach((n, s) => pluck(n, 16 + i * 2 + s * (i % 2 ? 0.25 : 0.03), 2 - s * 0.03, 0.6)));
  [[64, 1], [67, 0.5], [69, 1.5], [71, 0.5], [74, 0.5], [71, 1], [69, 0.5], [67, 0.5], [64, 2]]
    .reduce((t, [n, len]) => (pluck(n, t, len, 0.9), t + len), 24);

  let top = 0, soft = 0;
  for (let i = 0; i < out.length; i++) { soft += (out[i] - soft) * 0.42; out[i] = soft; top = Math.max(top, Math.abs(soft)); }
  for (let i = 0; i < out.length; i++) out[i] *= 0.4 / top;
  return out;
}
