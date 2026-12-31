'use strict';
// Talks to the Rust signal chain. This file runs in two places: on the audio thread, where
// it makes the sound, and in the page, where it works out the still picture.

const WATCH = 3072; // points of sound per stage sent to the display
const STEP = 2;     // every second sample is enough to draw

class RigEngine {
  constructor(bytes, rate) {
    this.x = new WebAssembly.Instance(new WebAssembly.Module(bytes), {}).exports;
    this.x.init(rate);
  }
  floats(count) {
    // The address must be asked for first: asking can move the memory.
    const at = this.x.buffer(count * 4);
    return new Float32Array(this.x.memory.buffer, at, count);
  }
  text(length) {
    const at = this.x.buffer(length);
    return new Uint8Array(this.x.memory.buffer, at, length).slice();
  }
  describe() { return this.text(this.x.describe()); }

  // Each change is [name, ...arguments]. Returns the reason an amp failed to load, as bytes.
  apply(changes) {
    let failed = null;
    for (const [name, ...args] of changes) {
      if (name === 'load_amp') {
        const [id, file] = args;
        const at = this.x.buffer(file.byteLength);
        new Uint8Array(this.x.memory.buffer, at, file.byteLength).set(new Uint8Array(file));
        const length = this.x.load_amp(id, file.byteLength);
        if (length) failed = this.text(length);
      } else if (name === 'load_ir') {
        const [id, samples] = args;
        if (samples.length) this.floats(samples.length).set(samples);
        this.x.load_ir(id, samples.length);
      } else {
        this.x[name](...args);
      }
    }
    return failed;
  }
  process(samples) {
    this.floats(samples.length).set(samples);
    this.x.process(samples.length);
    samples.set(this.floats(samples.length));
  }
  watch() {
    const stages = this.x.watch(WATCH, STEP);
    return { stages, data: this.floats(stages * (WATCH + 1)).slice() };
  }
}

/** Turns a source into sound, a block at a time, and reports back through `tell`. */
class Player {
  constructor(bytes, rate, riff, tell) {
    Object.assign(this, { engine: new RigEngine(bytes, rate), rate, riff, tell, at: 0, source: null, fade: 0, muted: false });
    this.since = this.busy = this.done = 0;
  }
  hear(message) {
    if (message.changes) {
      const failed = this.engine.apply(message.changes);
      if (failed) this.tell({ failed });
    }
    if ('source' in message) { this.source = message.source; this.at = 0; this.fade = 0; }
    if ('muted' in message) this.muted = message.muted;
  }
  play(live, block) {
    const began = Date.now();
    for (let i = 0; i < block.length; i++) {
      this.fade = Math.min(1, this.fade + 0.0005);
      let x = 0;
      if (this.source === 'riff') { x = this.riff[this.at]; this.at = (this.at + 1) % this.riff.length; }
      else if (this.source === 'guitar' && live) x = live[i];
      block[i] = x * this.fade;
    }
    this.engine.process(block);
    if (this.muted) block.fill(0);
    this.since += block.length;
    if (this.since >= this.rate / 40) {
      this.since = 0;
      const seen = this.engine.watch();
      this.tell(seen, [seen.data.buffer]);
    }
    // The clock on the audio thread only counts whole milliseconds, so average over a second.
    this.busy += Date.now() - began;
    this.done += block.length;
    if (this.done >= this.rate) {
      this.tell({ load: this.busy / 1000 });
      this.busy = this.done = 0;
    }
  }
}

if (typeof registerProcessor === 'function') {
  registerProcessor('rig', class extends AudioWorkletProcessor {
    constructor({ processorOptions: { bytes, riff } }) {
      super();
      this.player = new Player(bytes, sampleRate, riff, (...message) => this.port.postMessage(...message));
      this.port.onmessage = ({ data }) => this.player.hear(data);
      this.block = new Float32Array(128);
    }
    process(inputs, outputs) {
      this.player.play(inputs[0][0], this.block);
      for (const channel of outputs[0]) channel.set(this.block);
      return true;
    }
  });
}
