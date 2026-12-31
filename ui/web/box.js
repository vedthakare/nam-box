'use strict';
// Talks to the box when the Raspberry Pi serves this page. The box makes the sound and holds
// the settings; this page shows them and sends changes. On a computer this file does nothing.

class BoxLink {
  /**
   * `news` hears an object holding whatever is new, `picture` hears the sound to draw, and
   * `state` hears whether the box can be reached.
   */
  constructor({ news, picture, state }) {
    Object.assign(this, { news, picture, state, socket: null, seq: 0, known: null, asked: false, mutedNow: false });
    this.settling = new Map(); // controls moved here that the box has not confirmed: "id:n" to [value, seq]
    this.replacing = 0;        // the last whole rig sent that it has not confirmed
    this.open();
  }
  open() {
    const socket = this.socket = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/live`);
    socket.binaryType = 'arraybuffer';
    socket.onopen = () => {
      this.settling.clear();
      this.replacing = 0;
      this.asked = false;
      if (this.mutedNow) this.mute(true);
      this.state(true);
    };
    socket.onmessage = ({ data }) => typeof data === 'string' ? this.hear(JSON.parse(data)) : this.see(data);
    socket.onclose = () => { this.state(false); setTimeout(() => this.open(), 1000); };
  }
  /** Drop the connection, dead or alive, and make another. */
  refresh() {
    this.socket.onopen = this.socket.onmessage = null;
    if (this.socket.readyState === WebSocket.CLOSED) return; // already trying
    this.socket.onclose = null;
    this.socket.close();
    this.open();
  }
  send(ask, seq) {
    if (this.socket.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify({ seq, ask }));
  }
  mute(on) { this.mutedNow = on; this.send({ mute: on }); }

  // Anything the box sent before it confirmed a change of ours is older than that change.
  hear(news) {
    if (news.ack !== undefined) {
      for (const [key, [, seq]] of this.settling) if (seq <= news.ack) this.settling.delete(key);
      if (this.replacing <= news.ack) this.replacing = 0;
    }
    if (this.replacing) { delete news.rig; delete news.set; }
    if (news.set) {
      const [id, n, value] = news.set, stage = this.known?.stages.find(s => s.id === id);
      if (!stage || this.settling.has(`${id}:${n}`)) delete news.set; else stage.p[n] = value;
    }
    if (news.rig) {
      for (const s of news.rig.stages) s.p.forEach((_, n) => { const mine = this.settling.get(`${s.id}:${n}`); if (mine) s.p[n] = mine[0]; });
      this.known = structuredClone(news.rig);
    }
    this.news(news);
  }

  /** Send whatever differs between `rig` and what the box has. */
  sync(rig) {
    const next = structuredClone(rig), bones = r => JSON.stringify({ ...r, stages: r.stages.map(s => [s.id, s.kind, s.on]) });
    if (this.known && bones(next) === bones(this.known)) {
      next.stages.forEach((s, i) => s.p.forEach((value, n) => {
        if (this.known.stages[i].p[n] === value) return;
        this.settling.set(`${s.id}:${n}`, [value, ++this.seq]);
        this.send({ set: [s.id, n, value] }, this.seq);
      }));
    } else {
      this.settling.clear();
      this.replacing = ++this.seq;
      this.send({ rig: next }, this.seq);
    }
    this.known = next;
  }

  /**
   * Ask for the next picture. Harmless to call often: one is on its way at a time. Given a
   * `sketch`, ask for only those parts of it, which is far less to send.
   */
  look(sketch) {
    if (this.asked || this.socket.readyState !== WebSocket.OPEN) return;
    this.asked = true;
    this.sketch = sketch;
    this.send(sketch ? { sketch } : 'picture');
  }
  /** Unpack a picture into what `RigEngine.watch` gives. */
  see(buffer) {
    this.asked = false;
    if (this.sketch) return this.picture(this.fill(buffer, this.sketch));
    const view = new DataView(buffer), stages = view.getUint32(0, true), data = new Float32Array(stages * (WATCH + 1));
    const points = new Int16Array(buffer, 4 + stages * 8);
    for (let i = 0; i < stages; i++) {
      data[stages * WATCH + i] = view.getFloat32(4 + i * 4, true);
      const scale = view.getFloat32(4 + (stages + i) * 4, true) / 32767;
      for (let k = i * WATCH; k < (i + 1) * WATCH; k++) data[k] = points[k] * scale;
    }
    this.picture({ stages, data });
  }

  /** Unpack a sketch into the same, leaving out what was not asked for. */
  fill(buffer, { step, shown, parts }) {
    const view = new DataView(buffer), stages = view.getUint32(0, true), data = new Float32Array(stages * (WATCH + 1));
    for (let i = 0; i < stages; i++) data[stages * WATCH + i] = view.getFloat32(4 + i * 4, true);
    let at = 4 + stages * 4;
    const peak = view.getFloat32(at, true);
    at += 4;
    for (const [stage, from, to] of parts) {
      const scale = view.getFloat32(at, true) / 127;
      at += 4;
      for (let k = from; k < to; k += step, at++) {
        const here = view.getInt8(at) * scale, next = k + step < to ? view.getInt8(at + 1) * scale : here;
        for (let j = 0; j < step && k + j < WATCH; j++) data[stage * WATCH + k + j] = here + (next - here) * j / step;
      }
    }
    return { stages, data, peak, lined: shown !== null };
  }

  /** Send a file to the box, or ask it to do something. Returns why it could not, or nothing. */
  async ask(method, path, body) {
    try {
      const answer = await fetch(path, { method, body });
      return answer.ok ? null : await answer.text() || 'the box refused.';
    } catch { return 'the box cannot be reached.'; }
  }
}
