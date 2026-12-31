'use strict';
{
const $ = id => document.getElementById(id);
const RATE = 48000, FULL = 16, AMP = 2, CAB = 3;
const upright = matchMedia('(orientation:portrait)');
const clamp = (x, a, b) => Math.min(b, Math.max(a, x));
const make = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};

/* ---- The sound engine ---- */

const wasm = Uint8Array.from(atob($('wasm').textContent), c => c.charCodeAt(0));
const riff = makeRiff(RATE);
const still = new RigEngine(wasm, RATE); // works out the picture while nothing plays
const KINDS = JSON.parse(new TextDecoder().decode(still.describe()));
const kindOf = key => KINDS.find(k => k.key === key);
const encode = id => new TextEncoder().encode($(id).textContent).buffer;

// Captures and cabinet recordings by key. Ones you load are kept on this device.
const captures = {
  a2: { name: 'Crunch', about: 'A2 capture from the NAM test files, amp unknown', data: encode('cap-a2') },
  a1: { name: 'High gain', about: 'A1 capture from the NAM test files, amp unknown', data: encode('cap-a1') },
};
const cabs = {};
const store = {
  open: () => new Promise((yes, no) => {
    const ask = indexedDB.open('nam-box', 1);
    ask.onupgradeneeded = () => { ask.result.createObjectStore('captures'); ask.result.createObjectStore('cabs'); };
    ask.onsuccess = () => yes(ask.result);
    ask.onerror = () => no(ask.error);
  }),
  async run(table, mode, work) {
    const db = await this.open();
    try {
      return await new Promise((yes, no) => {
        const deal = db.transaction(table, mode), ask = work(deal.objectStore(table));
        deal.oncomplete = () => yes(ask.result);
        deal.onerror = deal.onabort = () => no(deal.error);
      });
    } finally { db.close(); }
  },
  async all(table) {
    const [keys, values] = [await this.run(table, 'readonly', t => t.getAllKeys()), await this.run(table, 'readonly', t => t.getAll())];
    return keys.map((key, i) => [key, values[i]]);
  },
};
const saved = (key, fallback) => { try { return JSON.parse(localStorage.getItem(key)) ?? fallback; } catch { return fallback; } };
const save = (key, value) => { try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* private window */ } };

/* ---- Rigs ---- */

// A rig is { name, amp, light, cab, stages: [{ id, kind, on, p }] }. Everything the screen
// shows and everything the engine hears follows from it.
let nextId = 10;
const stage = (kind, p = {}) => {
  const spec = kindOf(kind);
  return {
    id: { input: 0, output: 1, amp: AMP, cab: CAB }[kind] ?? nextId++, kind, on: true,
    p: spec.params.map(q => p[q.name] ?? q.def),
  };
};
const starters = [
  { name: 'Stacked gain', about: 'Boost into drive into amp', amp: 'a2', make: () => [stage('gate'), stage('boost', { Gain: 6 }), stage('drive', { Gain: 20 }), stage('amp', { Gain: 2, Bass: 2 }), stage('cab'), stage('room', { Mix: 16 })] },
  { name: 'Edge of breakup', about: 'Clean until you dig in', amp: 'a2', make: () => [stage('boost', { Gain: 4 }), stage('amp', { Gain: -18, Treble: 2 }), stage('cab', { 'High cut': 6500 }), stage('echo', { Mix: 18 }), stage('room', { Mix: 28 })] },
  { name: 'Wall of fuzz', about: 'Slow, huge and flat', amp: 'a2', make: () => [stage('gate', { Threshold: -50 }), stage('fuzz'), stage('tone', { Mid: -5, Low: 5 }), stage('amp', { Gain: -8 }), stage('cab', { 'High cut': 4200 }), stage('room', { Mix: 34, Size: 8 })] },
  { name: 'Tight metal', about: 'High gain amp with the lows trimmed first', amp: 'a1', make: () => [stage('gate', { Threshold: -46, Release: 60 }), stage('drive', { Gain: 6, Tone: 7, Level: 6 }), stage('amp', { Gain: -6, Middle: -3, Bass: 2 }), stage('cab'), stage('room', { Mix: 8 })] },
];
const fromStarter = s => ({ name: s.name, amp: s.amp, light: false, cab: null, stages: [stage('input'), ...s.make(), stage('output')] });

/** Accept only a rig this version understands, so old or damaged saves cannot break it. */
function checked(rig) {
  if (!rig || !Array.isArray(rig.stages)) return null;
  const stages = rig.stages.filter(s => kindOf(s?.kind) && Array.isArray(s.p)).map(s => {
    const spec = kindOf(s.kind);
    return { ...stage(s.kind), on: s.on !== false, p: spec.params.map((q, i) => Number.isFinite(s.p[i]) ? clamp(s.p[i], q.min, q.max) : q.def) };
  });
  const inner = stages.filter(s => !kindOf(s.kind).end).slice(0, FULL - 2);
  const end = kind => stages.find(s => s.kind === kind) ?? stage(kind);
  const ids = new Set(inner.map(s => s.id));
  if (ids.size !== inner.length) return null;
  return {
    name: String(rig.name ?? 'My rig').slice(0, 28), amp: captures[rig.amp] ? rig.amp : 'a2', light: !!rig.light,
    cab: cabs[rig.cab] ? rig.cab : null, stages: [end('input'), ...inner, end('output')],
  };
}

let rig = fromStarter(starters[0]), open = null, history = [];
const find = id => rig.stages.find(s => s.id === id);

/* ---- Keeping the engine in step ---- */

let heard = { order: [0, 1], stages: {}, amp: null, light: null, cab: null };
/** Work out the smallest set of changes that takes the engine from what it has to `rig`. */
function changes() {
  const list = [], order = heard.order.filter(id => find(id) || (list.push(['remove', id]), false));
  const next = { order: rig.stages.map(s => s.id), stages: {}, amp: heard.amp, light: heard.light, cab: heard.cab };
  if (!order.includes(AMP)) next.amp = null;
  if (!order.includes(CAB)) next.cab = null;
  rig.stages.forEach((s, i) => {
    let had = heard.stages[s.id];
    if (order[i] !== s.id) {
      const from = order.indexOf(s.id);
      if (from < 0) { list.push(['insert', s.id, KINDS.indexOf(kindOf(s.kind)), i]); had = null; }
      else { order.splice(from, 1); list.push(['move_to', s.id, i]); }
      order.splice(i, 0, s.id);
    }
    s.p.forEach((v, n) => { if (had?.p[n] !== v) list.push(['set', s.id, n, v]); });
    if ((had?.on ?? true) !== s.on) list.push(['set_on', s.id, s.on]);
    next.stages[s.id] = { on: s.on, p: [...s.p] };
  });
  if (find(AMP) && next.amp !== rig.amp) { list.push(['load_amp', AMP, captures[rig.amp].data]); next.amp = rig.amp; next.light = false; }
  if (find(AMP) && next.light !== rig.light) { list.push(['set_amp_size', AMP, rig.light ? 0 : 1]); next.light = rig.light; }
  if (find(CAB) && next.cab !== rig.cab) { list.push(['load_ir', CAB, cabs[rig.cab]?.data ?? new Float32Array(0)]); next.cab = rig.cab; }
  heard = next;
  return list;
}

let audio = null, seen = null, stillDue = false;
function commit() {
  const list = changes();
  if (list.length) {
    const failed = still.apply(list);
    if (failed) say(`That capture will not load: ${new TextDecoder().decode(failed)}`, true);
    audio?.send({ changes: list });
  }
  save('rig', rig);
  if (!playing()) stillDue = true;
}
/** Play a moment of the riff through the rig, unheard, and keep the picture. */
function takeStill() {
  stillDue = false;
  still.x.reset();
  still.process(riff.slice(0, 9216));
  seen = still.watch();
}

/* ---- Editing ---- */

const snapshot = () => JSON.stringify(rig);
function remember(before = snapshot()) {
  if (history.at(-1) !== before) history.push(before);
  if (history.length > 60) history.shift();
  $('undo').disabled = false;
}
function edit(change) { remember(); change(); draw(); commit(); }
function useRig(next) { remember(); rig = next; open = null; draw(); commit(); say(''); }

$('undo').onclick = () => {
  if (!history.length) return;
  rig = JSON.parse(history.pop());
  nextId = Math.max(nextId, ...rig.stages.map(s => s.id + 1));
  if (!find(open)) open = null;
  $('undo').disabled = !history.length;
  draw(); commit();
};

const toNorm = (q, v) => q.log ? Math.log(v / q.min) / Math.log(q.max / q.min) : (v - q.min) / (q.max - q.min);
function fromNorm(q, n) {
  n = clamp(n, 0, 1);
  const v = q.log ? q.min * (q.max / q.min) ** n : q.min + n * (q.max - q.min);
  const grain = q.log ? 10 ** Math.max(0, Math.floor(Math.log10(v)) - 1) : q.unit === '%' ? 1 : q.unit ? 0.5 : 0.1;
  return clamp(Math.round(v / grain) * grain, q.min, q.max);
}
function show(q, v) {
  if (q.unit === 'dB') return `${q.min < 0 && v > 0 ? '+' : v < 0 ? '\u2212' : ''}${Math.abs(v).toFixed(1).replace('.0', '')} dB`;
  if (q.unit === 'Hz') return v >= 1000 ? `${(v / 1000).toFixed(1)} kHz` : `${Math.round(v)} Hz`;
  if (q.unit) return `${Math.round(v)}${q.unit === '%' ? '%' : ' ' + q.unit}`;
  return v.toFixed(1);
}

/* ---- Drawing the controls ---- */

let columns = []; // every control on screen: { node, stage, q, n, index }
const HINT = () => upright.matches ? 'Pull a stage to the right for more. Tap it to see everything it does.' : 'Pull a stage up for more. Tap it to see everything it does.';
function say(text, bad = false) { $('hint').textContent = text || resting(); $('hint').classList.toggle('bad', bad); }
const resting = () => open === null ? HINT() : `${kindOf(find(open).kind).name}. ${kindOf(find(open).kind).about}.`;

function draw() {
  $('rigname').textContent = rig.name;
  const chain = $('chain'), old = new Map([...chain.children].map(n => [+n.dataset.id, n]));
  columns = [];
  rig.stages.forEach((s, index) => {
    let node = old.get(s.id);
    if (!node || node.dataset.kind !== s.kind) { node?.remove(); node = build(s); }
    old.delete(s.id);
    if (chain.children[index] !== node) chain.insertBefore(node, chain.children[index] ?? null);
    const isOpen = open === s.id, spec = kindOf(s.kind);
    node.classList.toggle('open', isOpen && spec.params.length > 1);
    node.classList.toggle('off', !s.on);
    node.style.setProperty('--n', isOpen ? spec.params.length : 1);
    node.querySelectorAll('.col').forEach((col, n) => columns.push({ node: col, stage: s, q: spec.params[n], n, index }));
  });
  for (const node of old.values()) node.remove();
  columns.forEach(label);
  drawTools();
}
function label({ node, stage: s, q, n }) {
  const [name, value] = node.children, spec = kindOf(s.kind), folded = open !== s.id || spec.params.length === 1;
  const title = folded ? (s.kind === 'amp' ? captures[rig.amp].name : spec.name) : q.name;
  if (name.textContent !== title) name.textContent = title;
  value.textContent = s.on ? show(q, s.p[n]) : 'Off';
  // The name swells with the sound.
  if (n === 0 || !folded) name.style.fontStretch = `${(title.length > 7 ? 50 : 60) + (title.length > 7 ? 30 : 55) * toNorm(q, s.p[n])}%`;
  node.setAttribute('aria-label', `${spec.name} ${q.name}`);
  node.setAttribute('aria-valuemin', q.min);
  node.setAttribute('aria-valuemax', q.max);
  node.setAttribute('aria-valuenow', s.p[n]);
  node.setAttribute('aria-valuetext', s.on ? show(q, s.p[n]) : `${show(q, s.p[n])}, off`);
}
function build(s) {
  const spec = kindOf(s.kind), node = make('section', { className: 'stage' });
  node.dataset.id = s.id;
  node.dataset.kind = s.kind;
  node.setAttribute('aria-label', spec.name);
  if (s.kind !== 'input') {
    const plus = make('button', { className: 'plus', onclick: () => openShelf(s.id) });
    plus.setAttribute('aria-label', `Add a stage before ${spec.name}`);
    node.append(plus);
  }
  node.append(make('strong', { className: 'name', textContent: spec.name }));
  spec.params.forEach((q, n) => {
    const col = make('div', { className: 'col', tabIndex: 0 }, make('b'), make('span'));
    col.setAttribute('role', 'slider');
    grab(col, s.id, q, n);
    node.append(col);
  });
  return node;
}
function setValue(id, n, v) {
  const s = find(id);
  if (!s || s.p[n] === v) return;
  s.p[n] = v;
  label(columns.find(c => c.stage === s && c.n === n));
  commit();
}

/** Pull to change, tap to open, double tap to go back to the usual setting. */
function grab(col, id, q, n) {
  let pull = null, tapped = 0, keyed = 0;
  col.onpointerdown = e => {
    if (e.button) return;
    pull = { x: e.clientX, y: e.clientY, from: toNorm(q, find(id).p[n]), moved: false, before: snapshot() };
    col.setPointerCapture(e.pointerId);
  };
  col.onpointermove = e => {
    if (!pull) return;
    const box = room(), by = upright.matches ? e.clientX - pull.x : pull.y - e.clientY;
    if (!pull.moved) {
      if (Math.abs(by) < 6) return;
      pull.moved = true;
      pull.slack = Math.sign(by) * 6;
      remember(pull.before);
    }
    setValue(id, n, fromNorm(q, pull.from + (by - pull.slack) / box.size));
  };
  col.onpointerup = e => {
    if (!pull) return;
    const still = !pull.moved && Math.hypot(e.clientX - pull.x, e.clientY - pull.y) < 10;
    pull = null;
    if (!still) return;
    if (open !== id) { openStage(id); tapped = 0; }
    else if (e.timeStamp - tapped < 350) { remember(); setValue(id, n, q.def); tapped = 0; }
    else tapped = e.timeStamp;
  };
  col.onpointercancel = () => { pull = null; };
  col.onkeydown = e => {
    const now = find(id).p[n], step = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1, PageUp: 5, PageDown: -5 }[e.key];
    let v = e.key === 'Home' ? q.min : e.key === 'End' ? q.max : e.key === 'Backspace' ? q.def : null;
    if (step) for (let far = 0.01; far < 0.2 && (v === null || v === now); far += 0.01) v = fromNorm(q, toNorm(q, now) + Math.sign(step) * Math.max(far, Math.abs(step) * 0.02));
    if (e.key === 'Enter' || e.key === ' ') openStage(open === id ? null : id);
    else if (e.key === 'Escape') openStage(null);
    else if (v === null) return;
    else { if (e.timeStamp - keyed > 800) remember(); keyed = e.timeStamp; setValue(id, n, v); }
    e.preventDefault();
  };
}
function openStage(id) {
  open = id;
  draw(); say('');
  if (id !== null) setTimeout(() => $('chain').querySelector(`[data-id="${id}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' }), 340);
}

function drawTools() {
  const tools = $('tools'), s = open === null ? null : find(open);
  tools.replaceChildren();
  if (!s) return;
  const add = (text, act, off = false) => tools.append(make('button', { textContent: text, onclick: act, disabled: off }));
  const at = rig.stages.indexOf(s), spec = kindOf(s.kind);
  if (s.kind === 'amp') {
    add('Change amp', openAmps);
    add(rig.light ? 'Use full capture' : 'Use light capture', () => {
      edit(() => { rig.light = !rig.light; });
      say(rig.light ? 'Light uses less of the processor. Only captures that hold several sizes change.' : '');
    });
  }
  if (s.kind === 'cab') {
    add(rig.cab ? 'Change cab file' : 'Load a cab file', () => $('irfile').click());
    if (rig.cab) add('Use built-in cab', () => edit(() => { rig.cab = null; }));
  }
  if (!spec.end) {
    const move = by => () => edit(() => { rig.stages.splice(at, 1); rig.stages.splice(at + by, 0, s); });
    add(s.on ? 'Turn off' : 'Turn on', () => edit(() => { s.on = !s.on; }));
    add('Move earlier', move(-1), at <= 1);
    add('Move later', move(1), at >= rig.stages.length - 2);
    add('Remove', () => { open = null; edit(() => { rig.stages.splice(at, 1); }); say(`${spec.name} removed. Undo brings it back.`); });
  }
  add('Done', () => openStage(null));
  tools.lastChild.className = 'done';
}

/* ---- Sheets ---- */

function choice(name, about, act, { current = false, wide = 100, gone } = {}) {
  const pick = make('button', { onclick: act }, make('b', { textContent: name }), make('small', { textContent: about }));
  pick.style.setProperty('--w', `${wide}%`);
  pick.setAttribute('aria-current', current);
  const row = make('div', {}, pick);
  if (gone) {
    const bin = make('button', { className: 'gone', textContent: 'Delete', onclick: gone });
    bin.setAttribute('aria-label', `Delete ${name}`);
    row.append(bin);
  }
  return row;
}
function openShelf(before) {
  if (rig.stages.length >= FULL) return say(`A rig holds ${FULL} stages. Remove one to add another.`, true);
  const wide = { gate: 60, boost: 105, drive: 125, fuzz: 150, amp: 120 };
  $('kinds').replaceChildren(...KINDS.filter(k => !k.end && !(k.key === 'amp' && find(AMP)) && !(k.key === 'cab' && find(CAB)))
    .map(k => choice(k.name, k.about, () => {
      const s = stage(k.key);
      $('shelf').close();
      edit(() => { rig.stages.splice(rig.stages.findIndex(x => x.id === before), 0, s); });
      openStage(s.id);
    }, { wide: wide[k.key] ?? 90 })));
  $('shelf').showModal();
}

let mine = saved('rigs', []);
if (!Array.isArray(mine)) mine = [];
function openRigs() {
  const done = next => { $('rigsheet').close(); useRig(next); };
  $('riglist').replaceChildren(
    ...mine.map((r, i) => choice(String(r.name), 'Saved on this device', () => { const ok = checked(r); if (ok) done(ok); }, {
      gone: () => { mine.splice(i, 1); save('rigs', mine); openRigs(); },
    })),
    ...starters.map(s => choice(s.name, s.about, () => done(fromStarter(s)))));
  $('newname').value = starters.some(s => s.name === rig.name) ? '' : rig.name;
  if (!$('rigsheet').open) $('rigsheet').showModal();
}
$('rigs').onclick = openRigs;
$('saverig').onsubmit = e => {
  e.preventDefault();
  const name = $('newname').value.trim();
  if (!name) return;
  rig.name = name;
  mine = [JSON.parse(snapshot()), ...mine.filter(r => r.name !== name)];
  save('rigs', mine); save('rig', rig);
  $('rigsheet').close(); draw(); say(`Saved ${name}.`);
};

function openAmps() {
  $('amplist').replaceChildren(...Object.entries(captures).map(([key, c]) => choice(c.name, c.about, () => {
    $('ampsheet').close(); edit(() => { rig.amp = key; });
  }, { current: key === rig.amp, gone: c.mine && (() => {
    delete captures[key];
    store.run('captures', 'readwrite', t => t.delete(key)).catch(() => {});
    if (rig.amp === key) edit(() => { rig.amp = 'a2'; });
    history = history.filter(h => JSON.parse(h).amp !== key);
    $('undo').disabled = !history.length;
    openAmps();
  }) })));
  if (!$('ampsheet').open) $('ampsheet').showModal();
}
$('pickamp').onclick = () => $('ampfile').click();
$('ampfile').onchange = async () => {
  const file = $('ampfile').files[0];
  $('ampfile').value = '';
  if (!file) return;
  const data = await file.arrayBuffer();
  $('ampsheet').close();
  // Try it on the silent engine first, so a bad file never reaches the sound.
  const failed = still.apply([['load_amp', AMP, data]]);
  if (failed) return say(`${file.name} will not load: ${new TextDecoder().decode(failed)}`, true);
  const key = `file:${file.name}`, name = file.name.replace(/\.nam$/i, '').slice(0, 40);
  captures[key] = { name, about: 'Loaded from this device', data, mine: true };
  heard.amp = null;
  edit(() => { rig.amp = key; });
  store.run('captures', 'readwrite', t => t.put({ name, data }, key)).catch(() => say(`${name} is loaded, but this browser will not keep it for next time.`, true));
};
$('irfile').onchange = async () => {
  const file = $('irfile').files[0];
  $('irfile').value = '';
  if (!file) return;
  try {
    const sound = await new OfflineAudioContext(1, 1, RATE).decodeAudioData(await file.arrayBuffer());
    const data = sound.getChannelData(0).slice(0, 2048), key = `file:${file.name}`;
    cabs[key] = { name: file.name, data };
    if (heard.cab === key) heard.cab = null;
    // The file already has its own rolled-off top, so open the high cut.
    edit(() => { rig.cab = key; find(CAB).p[0] = 16000; });
    say(`${file.name} is your cab now.`);
    store.run('cabs', 'readwrite', t => t.put({ name: file.name, data }, key)).catch(() => {});
  } catch { say(`${file.name} is not a sound file this browser can read. Use a WAV.`, true); }
};

/* ---- Playing ---- */

let source = null, starting = false, muted = false;
const playing = () => source !== null;
const mute = on => { muted = on; audio?.send({ muted }); };
/** Put the engine on the audio thread, or in the page where the browser forbids that. */
async function makePlayer(context, tell) {
  const code = $('engine').textContent, blob = URL.createObjectURL(new Blob([code], { type: 'text/javascript' }));
  // A page opened straight from a file may not use the first, and a strict host may refuse both.
  for (const url of [blob, `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`]) {
    try { await context.audioWorklet.addModule(url); } catch { continue; }
    const node = new AudioWorkletNode(context, 'rig', { numberOfInputs: 1, outputChannelCount: [2], processorOptions: { bytes: wasm, riff } });
    node.port.onmessage = ({ data }) => tell(data);
    return { node, send: message => node.port.postMessage(message) };
  }
  const player = new Player(wasm, RATE, riff, tell), node = context.createScriptProcessor(1024, 1, 1);
  node.onaudioprocess = e => player.play(e.inputBuffer.getChannelData(0), e.outputBuffer.getChannelData(0));
  return { node, send: message => player.hear(message) };
}
async function startAudio() {
  if (audio) return audio.context.resume();
  const context = new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' });
  try {
    const { node, send } = await makePlayer(context, message => {
      if (message.failed) say(`That capture will not load: ${new TextDecoder().decode(message.failed)}`, true);
      else if (message.stages) { if (playing()) seen = message; }
      else if (message.load !== undefined && audio) report(message.load);
    });
    node.connect(context.destination);
    audio = { context, node, send, mic: null, stream: null };
    heard = { order: [0, 1], stages: {}, amp: null, light: null, cab: null };
    send({ changes: changes(), muted });
    await context.resume();
  } catch (error) { audio = null; context.close(); throw error; }
}
function setSource(next) {
  source = next;
  audio?.send({ source: next });
  $('riff').setAttribute('aria-pressed', next === 'riff');
  $('guitar').setAttribute('aria-pressed', next === 'guitar');
  if (next !== 'guitar') {
    audio?.stream?.getTracks().forEach(t => t.stop());
    audio?.mic?.disconnect();
    if (audio) audio.stream = audio.mic = null;
  }
  if (!next) { stillDue = true; setTimeout(() => { if (!source) audio?.context.suspend(); }, 150); }
}
$('riff').onclick = async () => {
  if (source === 'riff') return setSource(null);
  if (starting) return;
  starting = true;
  try { await startAudio(); setSource('riff'); say(''); }
  catch { say('This browser could not start the sound. Try a current Chrome, Edge, Firefox or Safari.', true); }
  starting = false;
};

/** Plug the guitar in, from `device` if one was picked. Says why if it cannot. */
async function connect(device) {
  if (starting) return false;
  const policy = document.permissionsPolicy ?? document.featurePolicy;
  if (!navigator.mediaDevices?.getUserMedia || policy?.allowsFeature('microphone') === false) {
    say('This preview cannot hear a guitar. Open the copy that runs on your own computer to plug in.', true);
    return false;
  }
  starting = true;
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: {
      echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1, sampleRate: RATE,
      latency: 0, ...(device && { deviceId: { exact: device } }),
    } });
    try {
      await startAudio();
      const mic = audio.context.createMediaStreamSource(stream);
      audio.mic?.disconnect();
      audio.stream?.getTracks().forEach(t => t.stop());
      Object.assign(audio, { mic, stream });
      mic.connect(audio.node);
      stream.getTracks()[0].onended = () => { if (audio.stream === stream) { setSource(null); say('The guitar input was unplugged.', true); } };
    } catch (error) { stream.getTracks().forEach(t => t.stop()); throw error; }
    setSource('guitar');
    say('');
    return true;
  } catch (error) {
    say(error.name === 'NotAllowedError' ? 'The browser blocked the guitar input. Allow the microphone for this page, then try again.'
      : error.name === 'NotFoundError' ? 'No audio input found. Plug in your interface, then try again.'
      : `The guitar input did not start: ${error.message}`, true);
    return false;
  } finally { starting = false; }
}
async function listInputs() {
  const using = audio.stream.getAudioTracks()[0].getSettings().deviceId;
  const inputs = (await navigator.mediaDevices.enumerateDevices()).filter(d => d.kind === 'audioinput');
  $('device').replaceChildren(...inputs.map((d, i) => new Option(d.label || `Input ${i + 1}`, d.deviceId, false, d.deviceId === using)));
}
$('guitar').onclick = async () => {
  // Quiet until they have read the headphones note.
  if (source !== 'guitar') {
    mute(true);
    if (!await connect()) return mute(false);
  }
  await listInputs();
  $('input').showModal();
};
$('device').onchange = async () => { if (!await connect($('device').value)) $('input').close(); };
$('stopguitar').onclick = () => { setSource(null); $('input').close(); };
$('input').onclose = () => mute(false);

function report(load) {
  const { baseLatency = 0, outputLatency = 0 } = audio.context, ms = Math.round((baseLatency + outputLatency) * 1000);
  $("speed").textContent = `Browser delay about ${ms} ms plus your interface. Processor ${Math.round(load * 100)}% busy.`;
  if (load > 0.9 && playing()) say('This device cannot keep up. Open the amp and use its light capture.', true);
}

/* ---- Tuner ---- */

$('tune').onclick = () => {
  mute(true);
  $('tuneguitar').hidden = source === 'guitar';
  $('tuner').showModal();
};
$('tuneguitar').onclick = async () => {
  if (!await connect()) { $('tuner').close(); return; }
  $('tuneguitar').hidden = true;
};
$('tuner').onclose = () => mute(false);

/** The pitch of `x` in Hz, or 0. Looks for the shortest shift at which it repeats itself. */
function pitch(x, rate) {
  let power = 0;
  for (const s of x) power += s * s;
  if (power / x.length < 1e-6) return 0;
  const low = Math.floor(rate / 1400), high = Math.floor(rate / 60), match = new Float32Array(high + 2);
  for (let lag = low; lag <= high + 1; lag++) {
    let both = 0, sum = 0;
    for (let i = 0; i + lag < x.length; i++) { both += x[i] * x[i + lag]; sum += x[i] * x[i] + x[i + lag] * x[i + lag]; }
    match[lag] = 2 * both / sum;
  }
  let best = 0, lag = low + 1;
  while (lag < high && match[lag] > 0) lag++; // skip the slope next to no shift at all
  const peaks = [];
  for (; lag <= high; lag++) if (match[lag] > match[lag - 1] && match[lag] >= match[lag + 1]) { peaks.push(lag); best = Math.max(best, match[lag]); }
  if (best < 0.8) return 0;
  const at = peaks.find(p => match[p] > best * 0.93), [a, b, c] = [match[at - 1], match[at], match[at + 1]];
  return rate / (at + (a - c) / (2 * (a - 2 * b + c) || 1));
}
let tuned = 0;
function drawTuner(now) {
  if (now - tuned < 70 || !seen) return;
  tuned = now;
  const hz = playing() ? pitch(seen.data.subarray(0, WATCH), RATE / STEP) : 0;
  if (!hz) return;
  const midi = 69 + 12 * Math.log2(hz / 440), near = Math.round(midi), off = Math.round((midi - near) * 100);
  $('note').textContent = ['C', 'C\u266f', 'D', 'E\u266d', 'E', 'F', 'F\u266f', 'G', 'A\u266d', 'A', 'B\u266d', 'B'][near % 12];
  $('needle').style.left = `${50 + off}%`;
  $('cents').textContent = Math.abs(off) <= 3 ? 'In tune' : off < 0 ? `${-off} cents flat, tighten` : `${off} cents sharp, loosen`;
  $('tuner').classList.toggle('good', Math.abs(off) <= 3);
}

/* ---- The signal ---- */

const HEAT = [[0, 169, 188, 203], [0.3, 236, 66, 74], [0.65, 255, 112, 28], [1, 255, 220, 92]];
function heatAt(t) {
  const i = Math.max(1, HEAT.findIndex(h => h[0] >= t)), [a, ...from] = HEAT[i - 1], [b, ...to] = HEAT[i];
  return from.map((c, k) => c + (to[k] - c) * (t - a) / (b - a));
}
const css = (rgb, k = 1) => `rgb(${rgb.map(c => Math.round(c * k)).join(' ')})`;
/** The space the pipe may fill, across the flow. */
function room() {
  const box = $('chain'), rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
  return upright.matches ? { start: rem * 7.25, size: box.clientWidth - rem * 7.25 - 52 } : { start: 50, size: box.clientHeight - 50 - rem * 3.1 };
}
// A stage that can only add starts as wide as the plain cable, so adding always looks wider.
const PLAIN = { boost: 0.46, drive: 0.46, fuzz: 0.4, echo: 0.36, room: 0.36 };
const width = ({ stage: s, q, n }) => {
  const least = n === 0 && PLAIN[s.kind] || 0.07;
  return least + (1 - least) * toNorm(q, s.p[n]);
};
const eased = new Map(); // what each control looks like now, on its way to its setting
const pen = $('signal').getContext('2d');
let hotNow = [], clipped = 0;

function paint(now) {
  requestAnimationFrame(paint);
  if (stillDue) takeStill();
  if ($('tuner').open) drawTuner(now);
  const canvas = $('signal'), wide = canvas.clientWidth, tall = canvas.clientHeight, sharp = Math.min(2, devicePixelRatio);
  if (!wide || !seen) return;
  if (canvas.width !== Math.round(wide * sharp) || canvas.height !== Math.round(tall * sharp)) {
    canvas.width = Math.round(wide * sharp); canvas.height = Math.round(tall * sharp);
  }
  const side = upright.matches, length = side ? tall : wide, across = room();
  const middle = across.start + across.size / 2, origin = canvas.getBoundingClientRect();
  // Everything below is worked out as if the signal ran left to right, then turned.
  if (side) pen.setTransform(0, sharp, sharp, 0, 0, 0); else pen.setTransform(sharp, 0, 0, sharp, 0, 0);

  const calm = matchMedia('(prefers-reduced-motion:reduce)').matches;
  let total = 0;
  const count = seen.stages, squash = seen.data.subarray(count * WATCH);
  rig.stages.forEach((s, i) => {
    if (s.on && i < count) total += squash[i];
    const goal = 1 - Math.exp(-total / 24), was = hotNow[i] ?? goal;
    hotNow[i] = calm ? goal : was + (goal - was) * 0.12;
  });
  hotNow.length = rig.stages.length;

  const cols = [];
  for (const c of columns) {
    const box = c.node.getBoundingClientRect(), size = side ? box.height : box.width;
    if (size < 1) continue;
    const goal = c.stage.on ? width(c) : 0.05, was = eased.get(c.node) ?? 0.05;
    const half = calm || Math.abs(goal - was) < 0.001 ? goal : was + (goal - was) * 0.35;
    eased.set(c.node, half);
    cols.push({ from: side ? box.top - origin.top : box.left - origin.left, size, half: half * across.size / 2, i: c.index, on: c.stage.on, focus: c.n === 0 });
  }
  if (!cols.length) return;
  for (const node of eased.keys()) if (!node.isConnected) eased.delete(node);

  // Outside the pipe: the same heat, as a glow in a dark room.
  const glow = pen.createLinearGradient(0, 0, length, 0), body = pen.createLinearGradient(0, 0, length, 0);
  for (const c of cols) {
    const at = clamp((c.from + c.size / 2) / length, 0, 1), rgb = heatAt(hotNow[c.i]);
    glow.addColorStop(at, css(rgb, 0.14)); body.addColorStop(at, c.on ? css(rgb) : css(rgb, 0.6));
  }
  pen.fillStyle = glow;
  pen.fillRect(0, 0, length, side ? wide : tall);

  // The pipe: flat across each control, easing into the next.
  const edge = sign => {
    const ends = [];
    cols.forEach((c, k) => {
      const flat = c.size * 0.24, next = cols[k + 1], y = middle + sign * c.half, right = c.from + c.size - flat;
      if (!k) ends.push(['L', c.from, y]);
      ends.push(['L', c.from + (k ? flat : 0), y], ['L', next ? right : c.from + c.size, y]);
      if (next) { const x = next.from + next.size * 0.24, m = (right + x) / 2, z = middle + sign * next.half; ends.push(['C', m, y, m, z, x, z]); }
    });
    return ends;
  };
  const trace = parts => parts.forEach(([kind, ...p], k) => kind === 'C' ? pen.bezierCurveTo(...p) : k ? pen.lineTo(...p) : pen.moveTo(...p));
  const top = edge(-1), base = edge(1);
  pen.beginPath();
  trace(top);
  for (let k = base.length - 1; k >= 0; k--) {
    const p = base[k].slice(-2), after = base[k + 1];
    if (after?.[0] === 'C') pen.bezierCurveTo(after[3], after[4], after[1], after[2], ...p); else pen.lineTo(...p);
  }
  pen.closePath();
  pen.fillStyle = body;
  pen.fill();

  // Seams between stages, and a grip on the edge you pull.
  for (const c of cols) {
    if (c.from > 1 && c.focus) {
      pen.fillStyle = 'rgb(255 255 255 / .16)';
      pen.fillRect(c.from - 0.5, 0, 1, side ? wide : tall);
    }
    pen.fillStyle = '#f3f6f8';
    pen.beginPath();
    pen.roundRect(c.from + c.size / 2 - 13, middle + (side ? 1 : -1) * c.half - 2.5, 26, 5, 2.5);
    pen.fill();
  }

  // One stretch of sound across the whole screen, each part as it leaves that stage.
  const data = seen.data, shown = 2000, slack = WATCH - shown;
  let first = 0, tallest = -1;
  for (let i = 1; i < slack; i++) if (data[i - 1] <= 0 && data[i] > 0) {
    let crest = 0;
    for (let j = i; j < i + 60; j++) crest = Math.max(crest, data[j]);
    if (crest > tallest * 1.02) { tallest = crest; first = i; }
  }
  const start = cols[0].from, end = cols.at(-1).from + cols.at(-1).size, blend = 14;
  const read = (i, at) => {
    const base = Math.min(i, count - 1) * WATCH, whole = Math.floor(at), part = at - whole;
    return data[base + whole] * (1 - part) + data[base + Math.min(whole + 1, WATCH - 1)] * part;
  };
  pen.beginPath();
  let k = 0;
  for (let x = Math.max(0, start); x <= Math.min(length, end); x += 1) {
    while (k < cols.length - 1 && x >= cols[k].from + cols[k].size) k++;
    const c = cols[k], n = cols[k + 1], p = cols[k - 1], at = first + (x - start) / (end - start) * (shown - 2);
    let y = read(c.i, at), half = c.half;
    const left = x - c.from, right = c.from + c.size - x;
    if (p && p.i !== c.i && left < blend) y += (read(p.i, at) - y) * (0.5 - left / blend / 2);
    if (n && n.i !== c.i && right < blend) y += (read(n.i, at) - y) * (0.5 - right / blend / 2);
    // Follow the pipe's own curve.
    const flat = c.size * 0.24, bend = t => t * t * (3 - 2 * t);
    if (p && left < flat) { const f = p.size * 0.24; half = p.half + (c.half - p.half) * bend((f + left) / (f + flat)); }
    if (n && right < flat) { const f = n.size * 0.24; half = c.half + (n.half - c.half) * bend((flat - right) / (f + flat)); }
    pen.lineTo(x, middle - half * 0.94 * y / (0.28 + 0.72 * Math.abs(y)));
  }
  pen.strokeStyle = '#1a0d0a';
  pen.lineWidth = 3.2;
  pen.lineJoin = 'round';
  pen.stroke();

  if (source === 'guitar' && now - clipped > 4000) {
    let peak = 0;
    for (let i = 0; i < WATCH; i++) peak = Math.max(peak, Math.abs(data[i]));
    if (peak > 0.98 * 10 ** (rig.stages[0].p[0] / 20)) { clipped = now; say('Your guitar is too loud for the input. Turn down the interface.', true); }
  }
}

upright.addEventListener('change', () => say(''));
document.querySelectorAll('dialog').forEach(d => d.addEventListener('click', e => { if (e.target === d) d.close(); }));

(async () => {
  for (const [table, into] of [['captures', captures], ['cabs', cabs]]) {
    try { for (const [key, value] of await store.all(table)) into[key] = { ...value, mine: true, about: 'Loaded from this device' }; } catch { /* no storage here */ }
  }
  rig = checked(saved('rig', null)) ?? rig;
  draw(); say(''); commit();
  requestAnimationFrame(paint);
  document.fonts?.ready.then(draw);
})();
}
