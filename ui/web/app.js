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
const onBox = 'box' in document.documentElement.dataset; // the Raspberry Pi makes the sound, not this page
const slow = document.documentElement.dataset.box === 'slow'; // over Bluetooth, from the phone app
const place = onBox ? 'on the box' : 'on this device';
const encode = id => new TextEncoder().encode($(id).textContent).buffer;

// Captures and cabinet recordings by key. Ones you load are kept on this device.
const captures = {
  a2: { name: 'Crunch', group: 'Crunch', about: 'Built-in test capture, amp unknown', data: encode('cap-a2') },
  a1: { name: 'High gain', group: 'High gain', about: 'Built-in test capture, amp unknown', data: encode('cap-a1') },
};
const catalog = JSON.parse($('catalog').textContent); // ready-made amps, fetched when picked
const fromCatalog = key => catalog.amps.find(a => `amp:${a.key}` === key);
const shortName = key => fromCatalog(key)?.short ?? captures[key].name;
/** Whether a capture holds more than one size, so that a lighter one can be picked. */
const hasSizes = key => captures[key].sizes ?? new TextDecoder().decode(new Uint8Array(captures[key].data, 0, Math.min(400, captures[key].data.byteLength))).includes('SlimmableContainer');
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

// A rig is { name, amp, light, cab, stages: [{ id, kind, on, p }], scene, scenes }. Everything
// the screen shows and everything the engine hears follows from it. A scene is another set of
// switches and settings for the same stages, so changing scene never interrupts the sound.
let nextId = 10;
const stage = (kind, p = {}) => {
  const spec = kindOf(kind);
  return {
    id: { input: 0, output: 1, amp: AMP, cab: CAB }[kind] ?? nextId++, kind, on: true,
    p: spec.params.map(q => p[q.name] ?? q.def),
  };
};
const SCENES = ['Clean', 'Rhythm', 'Lead'];
// Your volume and input trim belong to the room and the guitar, not to a scene or a rig.
const ENDS = s => kindOf(s.kind).end;
const settings = stages => Object.fromEntries(stages.filter(s => !ENDS(s)).map(s => [s.id, { on: s.on, p: [...s.p] }]));
/** Starting points for the three scenes, made from one sound. */
function makeScenes(stages) {
  const alter = change => settings(stages.map(s => { const t = { ...s, p: [...s.p] }; change(t); return t; }));
  const nudge = (s, name, by) => {
    const n = kindOf(s.kind).params.findIndex(q => q.name === name), q = kindOf(s.kind).params[n];
    s.p[n] = clamp(s.p[n] + by, q.min, q.max);
  };
  return [
    alter(s => { if (['boost', 'drive', 'fuzz'].includes(s.kind)) s.on = false; if (s.kind === 'amp') { nudge(s, 'Gain', -14); nudge(s, 'Level', 2); } }),
    settings(stages),
    alter(s => { if (s.kind === 'boost') nudge(s, 'Gain', 6); if (s.kind === 'amp') { nudge(s, 'Middle', 3); nudge(s, 'Level', 2); } if (s.kind === 'room' || s.kind === 'echo') nudge(s, 'Mix', 10); }),
  ];
}
const starters = [
  { name: 'Stacked gain', about: 'Boost into drive into amp', amp: 'a2', make: () => [stage('gate'), stage('boost', { Gain: 6 }), stage('drive', { Gain: 20 }), stage('amp', { Gain: 2, Bass: 2 }), stage('cab'), stage('room', { Mix: 16 })] },
  { name: 'Edge of breakup', about: 'Clean until you dig in', amp: 'a2', make: () => [stage('boost', { Gain: 4 }), stage('amp', { Gain: -18, Treble: 2 }), stage('cab', { 'High cut': 6500 }), stage('echo', { Mix: 18 }), stage('room', { Mix: 28 })] },
  { name: 'Wall of fuzz', about: 'Slow, huge and flat', amp: 'a2', make: () => [stage('gate', { Threshold: -50 }), stage('fuzz'), stage('tone', { Mid: -5, Low: 5 }), stage('amp', { Gain: -8 }), stage('cab', { 'High cut': 4200 }), stage('room', { Mix: 34, Size: 8 })] },
  { name: 'Tight metal', about: 'High gain amp with the lows trimmed first', amp: 'a1', make: () => [stage('gate', { Threshold: -46, Release: 60 }), stage('drive', { Gain: 6, Tone: 7, Level: 6 }), stage('amp', { Gain: -6, Middle: -3, Bass: 2 }), stage('cab'), stage('room', { Mix: 8 })] },
];
function fromStarter(s) {
  const stages = [stage('input'), ...s.make(), stage('output')];
  return { name: s.name, amp: s.amp, light: false, cab: null, stages, scene: 1, scenes: makeScenes(stages) };
}

/** Accept only a rig this version understands, so old or damaged saves cannot break it. */
function checked(rig) {
  if (!rig || !Array.isArray(rig.stages)) return null;
  const values = (kind, p) => kindOf(kind).params.map((q, i) => Number.isFinite(p?.[i]) ? clamp(p[i], q.min, q.max) : q.def);
  const was = new Map(); // saved ids, by the ids these stages get now
  const stages = rig.stages.filter(s => kindOf(s?.kind)).map(s => {
    const now = { ...stage(s.kind), on: s.on !== false, p: values(s.kind, s.p) };
    was.set(now.id, s.id);
    return now;
  });
  const inner = stages.filter(s => !ENDS(s)).slice(0, FULL - 2);
  if (new Set(inner.map(s => s.id)).size !== inner.length) return null;
  const end = kind => stages.find(s => s.kind === kind) ?? stage(kind);
  const all = [end('input'), ...inner, end('output')], fresh = makeScenes(all);
  const scenes = fresh.map((made, k) => Object.fromEntries(inner.map(s => {
    const old = rig.scenes?.[k]?.[was.get(s.id)];
    return [s.id, old ? { on: old.on !== false, p: values(s.kind, old.p) } : made[s.id]];
  })));
  return {
    name: String(rig.name ?? 'My rig').slice(0, 28), amp: captures[rig.amp] ? rig.amp : 'a2', light: !!rig.light,
    cab: cabs[rig.cab] ? rig.cab : null, stages: all, scene: SCENES[rig.scene] ? rig.scene : 1, scenes,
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
  if (box) return box.sync(rig);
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
function useRig(next) {
  remember();
  // Keep your own volume and trim, so a new rig never jumps out at you.
  for (const s of next.stages) if (ENDS(s)) s.p = [...find(s.id).p];
  rig = next; open = null; draw(); commit(); say(''); }

/** Settings you change stay with the scene you are in. Stages and the amp are shared by all. */
function useScene(k) {
  if (k === rig.scene) return;
  rig.scenes[rig.scene] = settings(rig.stages);
  rig.scene = k;
  for (const s of rig.stages) {
    const to = rig.scenes[k][s.id];
    if (to) Object.assign(s, { on: to.on, p: [...to.p] });
  }
  draw(); commit();
}
$('scenes').append(...SCENES.map((name, k) => make('button', { textContent: name, onclick: () => useScene(k) })));
addEventListener('keydown', e => {
  const k = ['1', '2', '3'].indexOf(e.key);
  if (k >= 0 && !e.ctrlKey && !e.metaKey && !e.altKey && !document.querySelector('dialog[open]')) useScene(k);
});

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
let learned = saved('learned', false); // whether they have pulled a stage before
const HINT = () => learned ? '' : `Pull a stage ${upright.matches ? 'right' : 'up'} for more. Tap it for every setting.`;
function say(text, bad = false) { $('hint').textContent = text || resting(); $('hint').classList.toggle('bad', bad); }
const resting = () => open === null ? HINT() : `${kindOf(find(open).kind).about}.`;

function draw() {
  $('rigname').textContent = rig.name;
  [...$('scenes').children].forEach((b, k) => b.setAttribute('aria-pressed', k === rig.scene));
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
    if (s.kind === 'amp') node.querySelector('.name span').textContent = captures[rig.amp].name;
    if (s.kind === 'cab') node.querySelector('.name span').textContent = cabs[rig.cab]?.name ?? 'Built-in cab';
    node.querySelectorAll('.col').forEach((col, n) => columns.push({ node: col, stage: s, q: spec.params[n], n, index }));
  });
  for (const node of old.values()) node.remove();
  columns.forEach(label);
  drawTools();
}
function label({ node, stage: s, q, n }) {
  const [name, value] = node.children, spec = kindOf(s.kind), folded = open !== s.id || spec.params.length === 1;
  const title = folded ? (s.kind === 'amp' ? shortName(rig.amp) : spec.name) : q.name;
  if (name.textContent !== title) name.textContent = title;
  value.textContent = s.on ? show(q, s.p[n]) : 'Off';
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
  // An amp or a cab is one of many, so its name opens the list.
  const pick = { amp: () => openAmps(), cab: () => openCabs() }[s.kind];
  const name = make(pick ? 'button' : 'strong', { className: pick ? 'name more' : 'name', onclick: pick ?? null }, make('span', { textContent: spec.name }));
  if (pick) name.setAttribute('aria-label', `Change ${spec.name.toLowerCase()}`);
  node.append(name);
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
      col.classList.add('pulled');
      if (!learned) { save('learned', learned = true); say(''); }
    }
    setValue(id, n, fromNorm(q, pull.from + (by - pull.slack) / box.size));
  };
  col.onpointerup = e => {
    if (!pull) return;
    const still = !pull.moved && Math.hypot(e.clientX - pull.x, e.clientY - pull.y) < 10;
    pull = null;
    col.classList.remove('pulled');
    if (!still) return;
    if (open !== id) { openStage(id); tapped = 0; }
    else if (e.timeStamp - tapped < 350) { remember(); setValue(id, n, q.def); tapped = 0; }
    else tapped = e.timeStamp;
  };
  col.onpointercancel = () => { pull = null; col.classList.remove('pulled'); };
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
  if (s.kind === 'output') add('Change output', openOutputs);
  if (!spec.end) {
    const move = by => () => edit(() => { rig.stages.splice(at, 1); rig.stages.splice(at + by, 0, s); });
    add(s.on ? 'Turn off' : 'Turn on', () => edit(() => { s.on = !s.on; }));
    add('Earlier', move(-1), at <= 1);
    add('Later', move(1), at >= rig.stages.length - 2);
    add('Remove', () => { open = null; edit(() => { rig.stages.splice(at, 1); }); say(`${spec.name} removed. Undo brings it back.`); });
  }
  add('Done', () => openStage(null));
  tools.lastChild.className = 'done';
}

/* ---- Sheets ---- */

function choice(name, about, act, { current = false, copy, gone } = {}) {
  const pick = make('button', { onclick: act }, make('b', { textContent: name }), make('small', { textContent: about }));
  pick.setAttribute('aria-current', current);
  const row = make('div', {}, pick);
  if (copy) {
    const out = make('a', { className: 'copy', textContent: 'Copy', ...copy });
    out.setAttribute('aria-label', `Copy ${name} to this device`);
    row.append(out);
  }
  if (gone) {
    const bin = make('button', { className: 'gone', textContent: 'Delete', onclick: gone });
    bin.setAttribute('aria-label', `Delete ${name}`);
    row.append(bin);
  }
  return row;
}
// Where a new stage usually belongs, from the guitar to the speaker.
const PLACE = { input: 0, gate: 1, boost: 2, drive: 3, fuzz: 3, amp: 5, cab: 6, tone: 7, echo: 8, room: 9, output: 10 };
/** Right after the open stage, or else where that kind usually goes. */
function placeFor(kind) {
  const at = open === null ? rig.stages.findLastIndex(s => PLACE[s.kind] <= PLACE[kind]) : rig.stages.findIndex(s => s.id === open);
  return Math.min(at + 1, rig.stages.length - 1);
}
function openShelf() {
  if (rig.stages.length >= FULL) return say(`A rig holds ${FULL} stages. Remove one to add another.`, true);
  const after = open === null || find(open).kind === 'output' ? '' : ` after ${kindOf(find(open).kind).name.toLowerCase()}`;
  $('shelfname').textContent = `Add a pedal${after}`;
  $('kinds').replaceChildren(...KINDS.filter(k => !k.end && !(k.key === 'amp' && find(AMP)) && !(k.key === 'cab' && find(CAB)))
    .map(k => choice(k.name, k.about, () => {
      const s = stage(k.key), at = placeFor(k.key);
      $('shelf').close();
      edit(() => { rig.stages.splice(at, 0, s); });
      openStage(s.id);
    })));
  $('shelf').showModal();
}
$('add').onclick = openShelf;

let mine = saved('rigs', []);
if (!Array.isArray(mine)) mine = [];
function openRigs() {
  const done = next => { $('rigsheet').close(); useRig(next); };
  $('riglist').replaceChildren(
    ...mine.map((r, i) => choice(String(r.name), `Saved ${place}`, () => { const ok = checked(r); if (ok) done(ok); }, {
      gone: () => { mine.splice(i, 1); if (box) box.send({ forget: r.name }); else save('rigs', mine); openRigs(); },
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
  if (box) { box.send({ save: rig }); commit(); } else { save('rigs', mine); save('rig', rig); }
  $('rigsheet').close(); draw(); say(`Saved ${name}.`);
};

/* ---- Amps ---- */

let wanted = null; // the amp picked last, so that a slow download cannot replace a later pick
function useAmp(key) {
  wanted = null;
  edit(() => {
    rig.amp = key;
    if (find(AMP)) return;
    const cab = rig.stages.findIndex(s => s.kind === 'cab');
    rig.stages.splice(cab > 0 ? cab : rig.stages.length - 1, 0, stage('amp'));
  });
}
const ampSay = text => { $('ampsay').textContent = text; };
/** Keep a capture if the engine accepts it. Returns why not, or nothing. */
async function takeAmp(key, capture) {
  if (box) {
    const failed = await box.ask('POST', `/captures?key=${encodeURIComponent(key)}`, capture.data);
    if (!failed) captures[key] ??= { ...capture, mine: true }; // until the box sends its own list
    return failed;
  }
  // Try it on the silent engine first, so a bad file never reaches the sound.
  const failed = still.apply([['load_amp', AMP, capture.data]]);
  if (failed) return new TextDecoder().decode(failed);
  captures[key] = { ...capture, mine: true };
  navigator.storage?.persist?.().catch(() => {}); // Safari may clear a page's files after a week without a visit
  heard.amp = null;
  store.run('captures', 'readwrite', t => t.put({ name: capture.name, about: capture.about, data: capture.data }, key))
    .catch(() => ampSay(`${capture.name} is loaded, but this browser will not keep it for next time.`));
}
/** The bytes of any capture, by key: built in, loaded before, or from the collection. */
async function ampBytes(key) {
  if (captures[key]) return captures[key].data;
  const amp = fromCatalog(key);
  if (!amp) return null;
  // Straight from the collection, or from a copy kept beside this page. The box keeps them all,
  // and a phone on its Wi-Fi may have no internet to try.
  const places = [catalog.files + encodeURIComponent(amp.file), `amps/${amp.key}.json`];
  for (const url of onBox ? places.reverse() : places) {
    try {
      const answer = await fetch(url, { signal: AbortSignal.timeout(30_000) });
      if (answer.ok) return await answer.arrayBuffer();
    } catch { /* try the next place */ }
  }
  return null;
}
async function pickCatalog(amp) {
  const key = `amp:${amp.key}`, about = `${amp.about}. Captured by ${amp.by}`;
  // The box has its own copies, so nothing needs to pass through the phone.
  if (box && !captures[key]) {
    wanted = key;
    ampSay(`Loading ${amp.name}\u2026`);
    if (!await box.ask('POST', `amps/${amp.key}.json`)) captures[key] ??= { name: amp.name, about, sizes: false, mine: true };
    if (wanted !== key) return openAmps(false);
  }
  if (!captures[key]) {
    wanted = key;
    ampSay(`Downloading ${amp.name}\u2026`);
    const data = await ampBytes(key);
    const failed = !data ? 'check your internet connection and try again.' : captures[key] ? null : await takeAmp(key, { name: amp.name, about, data });
    if (failed) { if (wanted === key) ampSay(`${amp.name} did not load: ${failed}`); return; }
    if (wanted !== key) return openAmps(false);
  }
  ampSay('');
  useAmp(key);
  openAmps(false);
}
const GROUPS = ['Clean', 'Crunch', 'High gain', 'Yours'];
let group = null; // the list being shown
const groupOf = key => (fromCatalog(key) ?? captures[key]).group ?? 'Yours';
$('amptabs').append(...GROUPS.map(name => make('button', { textContent: name, onclick: () => { group = name; ampSay(''); openAmps(false); } })));
const link = (href, textContent) => make('a', { href, textContent, target: '_blank', rel: 'noopener' });
function openAmps(show = true) {
  // The list stays open, so you can try amps one after another while the riff plays.
  if (show && !$('ampsheet').open) { ampSay(''); group = groupOf(rig.amp); $('ampsheet').showModal(); }
  [...$('amptabs').children].forEach(b => b.setAttribute('aria-pressed', b.textContent === group));
  const inUse = key => ({ current: key === rig.amp && !!find(AMP) });
  const own = ([key, c]) => choice(c.name, c.about, () => { ampSay(''); useAmp(key); openAmps(false); }, {
    ...inUse(key),
    // The phone may want back what it or another one put on the box.
    copy: box && c.mine && key.startsWith('file:') && { href: `captures?key=${encodeURIComponent(key)}`, download: `${key.slice(5).replace(/\.(nam|json)$/i, '')}.nam` },
    gone: c.mine && (() => {
      delete captures[key];
      if (rig.amp === key) { rig.amp = 'a2'; draw(); commit(); }
      if (box) box.ask('DELETE', `/captures?key=${encodeURIComponent(key)}`); else store.run('captures', 'readwrite', t => t.delete(key)).catch(() => {});
      history = history.filter(h => JSON.parse(h).amp !== key);
      $('undo').disabled = !history.length;
      openAmps(false);
    }),
  });
  $('ampsize').hidden = !find(AMP) || groupOf(rig.amp) !== group || !hasSizes(rig.amp);
  $('ampsize').textContent = `Use the ${rig.light ? 'full' : 'light'} version of ${captures[rig.amp].name}`;
  if (group === 'Yours') {
    const files = Object.entries(captures).filter(([key]) => groupOf(key) === 'Yours');
    $('amplist').replaceChildren(...files.length ? files.map(own) : ['Your own captures show up here once you load them.']);
    $('ampnote').replaceChildren('You can also drop .nam files anywhere on the page. Find free ones at ', link('https://www.tone3000.com', 'tone3000.com'), '.');
  } else {
    const amps = catalog.amps.filter(a => a.group === group), by = [...new Set(amps.map(a => a.by))];
    $('amplist').replaceChildren(...Object.entries(captures).filter(([, c]) => c.group === group).map(own), ...amps.map(a => choice(a.name, a.about, () => pickCatalog(a), inUse(`amp:${a.key}`))));
    $('ampnote').replaceChildren(`Captured by ${by.length > 1 ? `${by.slice(0, -1).join(', ')} and ${by.at(-1)}` : by[0]}, from the `, link(catalog.from, 'NAM community collection'), ' (GPL-3.0). Each downloads once.');
  }
}
$('amps').onclick = () => openAmps();
$('ampsize').onclick = () => {
  edit(() => { rig.light = !rig.light; });
  openAmps(false);
  ampSay(rig.light ? 'The light version is easier on this device and a little less exact.' : '');
};
$('pickamp').onclick = () => $('ampfile').click();
async function addAmpFiles(files) {
  const bad = [];
  let last = null;
  for (const file of files) {
    const name = file.name.replace(/\.(nam|json)$/i, '').slice(0, 40);
    const failed = await takeAmp(`file:${file.name}`, { name, about: `Loaded ${onBox ? 'on the box' : 'from this device'}`, data: await file.arrayBuffer() });
    if (failed) bad.push(`${file.name} will not load: ${failed}`); else last = `file:${file.name}`;
  }
  if (last) useAmp(last);
  // Trying files changed the silent engine, so make sure it holds the amp in use.
  else if (bad.length) { heard.amp = null; commit(); }
  if (last) group = 'Yours';
  openAmps(false);
  ampSay(bad.join(' '));
  say(bad.join(' ') || `Playing through ${captures[last].name}.`, bad.length > 0);
}
$('ampfile').onchange = () => {
  const files = [...$('ampfile').files];
  $('ampfile').value = '';
  if (files.length) addAmpFiles(files);
};
addEventListener('dragover', e => e.preventDefault());
addEventListener('drop', e => {
  e.preventDefault();
  const files = [...e.dataTransfer.files], amps = files.filter(f => /\.(nam|json)$/i.test(f.name)), cab = files.find(f => /\.wav$/i.test(f.name));
  if (amps.length) addAmpFiles(amps);
  if (cab) addCabFile(cab);
  if (files.length && !amps.length && !cab) say('Drop a .nam amp capture or a .wav cab file.', true);
});

function openCabs() {
  const use = key => { edit(() => { rig.cab = key; if (key) find(CAB).p[0] = 16000; }); openCabs(); }; // a file already has its own rolled-off top
  $('cablist').replaceChildren(
    choice('Built-in cab', 'A plain 4x12', () => use(null), { current: !rig.cab }),
    ...Object.entries(cabs).map(([key, c]) => choice(c.name, `Loaded ${onBox ? 'on the box' : 'from this device'}`, () => use(key), { current: rig.cab === key, gone: () => {
      delete cabs[key];
      if (rig.cab === key) { rig.cab = null; draw(); commit(); }
      if (box) box.ask('DELETE', `/cabs?key=${encodeURIComponent(key)}`); else store.run('cabs', 'readwrite', t => t.delete(key)).catch(() => {});
      history = history.filter(h => JSON.parse(h).cab !== key);
      $('undo').disabled = !history.length;
      openCabs();
    } })));
  if (!$('cabsheet').open) $('cabsheet').showModal();
}
$('pickcab').onclick = () => $('irfile').click();
$('irfile').onchange = () => {
  const file = $('irfile').files[0];
  $('irfile').value = '';
  if (file) addCabFile(file);
};
async function addCabFile(file) {
  try {
    const sound = await new OfflineAudioContext(1, 1, RATE).decodeAudioData(await file.arrayBuffer());
    const data = sound.getChannelData(0).slice(0, 2048), key = `file:${file.name}`;
    const failed = box && await box.ask('POST', `/cabs?key=${encodeURIComponent(key)}`, data);
    if (failed) return say(`${file.name} did not load: ${failed}`, true);
    cabs[key] = { name: file.name, data };
    if (heard.cab === key) heard.cab = null;
    edit(() => {
      if (!find(CAB)) rig.stages.splice(find(AMP) ? rig.stages.indexOf(find(AMP)) + 1 : rig.stages.length - 1, 0, stage('cab'));
      rig.cab = key;
      find(CAB).p[0] = 16000;
    });
    $('cabsheet').close();
    say(`${file.name} is your cab now.`);
    if (!box) store.run('cabs', 'readwrite', t => t.put({ name: file.name, data }, key)).catch(() => {});
  } catch { $('cabsheet').close(); say(`${file.name} is not a sound file this browser can read. Use a WAV.`, true); }
}

/* ---- Where the sound comes out ---- */

// The sheet below only knows this object. A host that plays the sound itself, like the
// Raspberry Pi, replaces it:
//   list()      resolves to [{ id, name, kind: 'bluetooth' | 'wired' | 'other', current, state? }]
//   choose(id)  resolves once sound has moved there, or rejects with a message to show
//   scan()      optional: looks for Bluetooth speakers and resolves when it stops
const outputs = {
  sink: saved('output', ''),
  able: 'setSinkId' in AudioContext.prototype && !!navigator.mediaDevices?.enumerateDevices,
  hidden: false, // whether the browser is holding back the names
  async list() {
    if (!this.able) return [];
    const found = (await navigator.mediaDevices.enumerateDevices()).filter(d => d.kind === 'audiooutput');
    this.hidden = !found.length || found.some(d => !d.label);
    const named = found.filter(d => d.label && d.deviceId !== 'default' && d.deviceId !== 'communications');
    if (!named.some(d => d.deviceId === this.sink)) this.sink = '';
    return [{ id: '', name: 'Same as this device', kind: 'other', current: this.sink === '' },
      ...named.map(d => ({ id: d.deviceId, name: d.label, kind: /bluetooth|airpods|buds/i.test(d.label) ? 'bluetooth' : 'wired', current: d.deviceId === this.sink }))];
  },
  async choose(id) {
    await audio?.context.setSinkId(id);
    this.sink = id;
    save('output', id);
  },
};
const ABOUT = { bluetooth: 'Bluetooth', wired: 'Wired or built in', other: 'Follows the sound settings' };
const STATE = { connected: 'connected', paired: 'paired', found: 'not paired yet' };
let moving = false; // while sound is moving to another speaker
const outSay = (text, bad = false) => { $('outsay').textContent = text; $('outsay').classList.toggle('bad', bad); };
/** List the outputs again. Safe to call at any time. */
async function drawOutputs() {
  const list = await outputs.list();
  $('outlist').replaceChildren(...list.map(o => choice(o.name, ABOUT[o.kind] + (o.state ? `, ${STATE[o.state]}` : ''), async () => {
    if (moving) return;
    moving = true;
    outSay(o.kind === 'bluetooth' ? `Connecting to ${o.name}\u2026` : '');
    try {
      await outputs.choose(o.id);
      outSay(o.kind === 'bluetooth' ? 'Bluetooth adds a delay you will feel when you play. Use a wire for playing, Bluetooth for listening.' : '');
    } catch (error) { outSay(`${o.name} did not connect: ${error.message}`, true); }
    moving = false;
    drawOutputs();
  }, { current: o.current })));
  const find = $('outfind');
  find.hidden = !(outputs.scan || outputs.able && outputs.hidden);
  find.textContent = outputs.scan ? 'Find Bluetooth speakers' : 'Show my speakers';
  return list;
}
async function openOutputs() {
  outSay(outputs.able || outputs.scan ? '' :
    'Here the sound follows your phone or computer. Connect a Bluetooth speaker in its Bluetooth settings, or plug in a cable, and it switches over.');
  $('outsheet').showModal();
  await drawOutputs();
}
$('out').onclick = openOutputs;
$('outfind').onclick = async () => {
  $('outfind').disabled = true;
  try {
    if (outputs.scan) {
      outSay('Looking. Put your speaker in pairing mode.');
      const often = setInterval(drawOutputs, 1500);
      try { await outputs.scan(); outSay(''); } finally { clearInterval(often); }
    } else {
      // Browsers only name speakers once a page may use the microphone.
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      stream.getTracks().forEach(t => t.stop());
      outSay('');
    }
  } catch (error) {
    outSay(outputs.scan ? `The search stopped: ${error.message}`
      : 'This page may not list your speakers. Choose the speaker in your sound settings, or allow the microphone here and try again.', true);
  }
  $('outfind').disabled = false;
  drawOutputs();
};
navigator.mediaDevices?.addEventListener?.('devicechange', async () => {
  const before = outputs.sink;
  await drawOutputs();
  // The chosen speaker went away, so carry on through the usual one.
  if (before && !outputs.sink) { await audio?.context.setSinkId('').catch(() => {}); say('That speaker disconnected. Playing through this device.', true); }
});

/* ---- Playing ---- */

let source = null, starting = false, muted = false;
const playing = () => source !== null;
/** Tell an iPhone what the sound is for. Otherwise its silent switch mutes the page. */
function session(type) { try { if (navigator.audioSession) navigator.audioSession.type = type; } catch { /* it decides */ } }
let awake = null;
/** Keep the screen on while there is something to watch, where the browser allows it. */
async function stayAwake() {
  const want = playing() && document.visibilityState === 'visible';
  if (!want) { awake?.release().catch(() => {}); awake = null; }
  else if (!awake || awake.released) awake = await navigator.wakeLock?.request('screen').catch(() => null) ?? null;
}
const mute = on => { muted = on; audio?.send({ muted }); box?.mute(on || hushed); };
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
  context.resume(); // now, while the tap still counts: Safari ignores it later
  try {
    if (outputs.able && outputs.sink) await context.setSinkId(outputs.sink).catch(() => { outputs.sink = ''; });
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
  stayAwake();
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
  // A phone call or a locked screen may have stopped the sound. Then a tap brings it back.
  if (source === 'riff' && audio.context.state === 'running') return setSource(null);
  if (starting) return;
  starting = true;
  session('playback');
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
  session('play-and-record');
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
  if (load > 0.9 && playing()) say('This device cannot keep up. Open Amps and pick the built-in Crunch.', true);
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
  if (now - tuned < 70 || !seen || seen.lined) return;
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
  return upright.matches ? { start: rem * 7.25, size: box.clientWidth - rem * 8.25 } : { start: rem * 2.2, size: box.clientHeight - rem * 5.6 };
}
// A stage that is off is just cable. One that can only add starts as wide as the plain cable, so adding always looks wider.
const PLAIN = { boost: 0.46, drive: 0.46, fuzz: 0.4, echo: 0.36, room: 0.36 };
const width = ({ stage: s, q, n }) => {
  const least = n === 0 && PLAIN[s.kind] || 0.07;
  return least + (1 - least) * toNorm(q, s.p[n]);
};
const eased = new Map(); // what each control looks like now, on its way to its setting
const pen = $('signal').getContext('2d');
let hotNow = [], clipped = 0;

/** Over Bluetooth, ask for only the stretch of each stage that will be drawn, or for what the tuner needs. */
let strip = null; // where each control was last drawn
function sketch() {
  if ($('tuner').open || !strip) return { step: 1, shown: null, parts: [[0, 0, WATCH]] };
  const { cols, shown, blend } = strip, start = cols[0].from, end = cols.at(-1).from + cols.at(-1).size, parts = [];
  const at = x => clamp((x - start) / (end - start), 0, 1) * (shown - 2);
  for (const c of cols) {
    const from = Math.floor(at(c.from - blend)), to = Math.ceil(at(c.from + c.size + blend)) + 2, last = parts.at(-1);
    if (last?.[0] === c.i) last[2] = to; else parts.push([c.i, from, to]);
  }
  return { step: 2, shown, parts };
}

function paint(now) {
  requestAnimationFrame(paint);
  if (box) box.look(slow ? sketch() : undefined); else if (stillDue) takeStill();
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
    const goal = c.stage.on ? width(c) : 0.3, was = eased.get(c.node) ?? 0.05;
    const half = calm || Math.abs(goal - was) < 0.001 ? goal : was + (goal - was) * 0.35;
    eased.set(c.node, half);
    const from = side ? box.top - origin.top : box.left - origin.left;
    cols.push({ from, size, center: from + size / 2, half: half * across.size / 2, i: c.index, on: c.stage.on, id: c.stage.id, node: c.node });
  }
  if (!cols.length) return;
  // The ends run on to the edges of the glass, beside the camera.
  const head = cols[0], tail = cols.at(-1), past = side ? 0 : origin.width - $('chain').clientWidth;
  if (past && head.from > 0) { head.size += head.from; head.from = 0; }
  if (past && tail.from + tail.size < length) tail.size = length - tail.from;
  for (const node of eased.keys()) if (!node.isConnected) eased.delete(node);

  const body = pen.createLinearGradient(0, 0, length, 0);
  for (const c of cols) {
    const at = clamp(c.center / length, 0, 1), rgb = heatAt(hotNow[c.i]);
    body.addColorStop(at, c.on ? css(rgb) : css(rgb, 0.6));
  }
  pen.clearRect(0, 0, length, side ? wide : tall);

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

  // A grip on the edge you pull: everywhere until you have pulled one, then only where you are.
  for (const c of cols) {
    if (learned && c.id !== open && !c.node.matches(':hover,.pulled,:focus-visible')) continue;
    pen.fillStyle = '#f3f6f8';
    pen.beginPath();
    pen.roundRect(c.center - 13, middle + (side ? 1 : -1) * c.half - 2.5, 26, 5, 2.5);
    pen.fill();
  }

  // One stretch of sound across the whole screen, each part as it leaves that stage.
  const data = seen.data, shown = Math.min(1800, Math.round(length * 1.2)), slack = WATCH - shown;
  let first = 0, tallest = -1;
  if (!seen.lined) for (let i = 1; i < slack; i++) if (data[i - 1] <= 0 && data[i] > 0) {
    let crest = 0;
    for (let j = i; j < i + 60; j++) crest = Math.max(crest, data[j]);
    if (crest > tallest * 1.02) { tallest = crest; first = i; }
  }
  const start = cols[0].from, end = cols.at(-1).from + cols.at(-1).size, blend = 14;
  strip = { cols, shown, blend };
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
    if (p && p.i !== c.i && left < blend) y += (read(p.i, at) - y) * clamp(0.5 - left / blend / 2, 0, 1);
    if (n && n.i !== c.i && right < blend) y += (read(n.i, at) - y) * clamp(0.5 - right / blend / 2, 0, 1);
    // Follow the pipe's own curve.
    const flat = c.size * 0.24, bend = t => { t = clamp(t, 0, 1); return t * t * (3 - 2 * t); };
    if (p && left < flat) { const f = p.size * 0.24; half = p.half + (c.half - p.half) * bend((f + left) / (f + flat)); }
    if (n && right < flat) { const f = n.size * 0.24; half = c.half + (n.half - c.half) * bend((flat - right) / (f + flat)); }
    pen.lineTo(x, middle - half * 0.94 * y / (0.28 + 0.72 * Math.abs(y)));
  }
  pen.strokeStyle = '#1a0d0a';
  pen.lineWidth = 2.4;
  pen.lineJoin = 'round';
  pen.stroke();

  if (source === 'guitar' && now - clipped > 4000) {
    let peak = seen.peak ?? 0;
    for (let i = 0; i < WATCH; i++) peak = Math.max(peak, Math.abs(data[i]));
    if (peak > 0.98 * 10 ** (rig.stages[0].p[0] / 20)) { clipped = now; say('Your guitar is too loud for the input. Turn down the interface.', true); }
  }
}

document.addEventListener('visibilitychange', () => {
  stayAwake();
  if (document.visibilityState === 'visible' && playing()) audio?.context.resume().catch(() => {});
});
// Safari goes back a page when a pull starts at the screen's edge or runs sideways. Pulls are ours.
$('chain').addEventListener('touchstart', e => {
  const x = e.touches[0].clientX;
  if (e.cancelable && (x < 32 || x > innerWidth - 32) && e.target.closest('.col')) e.preventDefault();
}, { passive: false });
$('chain').addEventListener('touchmove', e => { if (e.cancelable && $('chain').querySelector('.pulled')) e.preventDefault(); }, { passive: false });
upright.addEventListener('change', () => say(''));
document.querySelectorAll('dialog').forEach(d => d.addEventListener('click', e => { if (e.target === d) d.close(); }));

/* ---- When the Raspberry Pi makes the sound ---- */

let box = null, hushed = false;
function startBox() {
  let status = {};
  const lost = on => { for (const part of document.querySelectorAll('header,main,footer')) part.inert = on; };
  const showStatus = () => {
    const { interface: name, problem, held, load = 0, worst = 0, dropouts = 0 } = status;
    $('live').textContent = name ? 'Live' : 'No input';
    $('live').classList.toggle('bad', !name);
    $('livesay').textContent = name ? `Playing ${name}.` : `${problem ?? 'Starting'}. The box keeps trying, so plug it in whenever you like.`;
    $('livefacts').textContent = !name ? '' : [
      held && `The box holds the sound for ${held.toFixed(1)} ms. Your audio interface adds some of its own.`,
      `Processor ${Math.round(load * 100)}% busy, ${Math.round(worst * 100)}% at worst.`,
      dropouts ? `The sound has dropped out ${dropouts} time${dropouts > 1 ? 's' : ''} since the box started.` : 'The sound has not dropped out since the box started.',
    ].filter(Boolean).join(' ');
    if (name && load > 0.85) say('The box cannot keep up. Open Amps and pick the built-in Crunch.', true);
  };
  const fill = (into, list, known) => {
    for (const key of Object.keys(into)) delete into[key];
    for (const { key, ...entry } of list) into[key] = { ...entry, ...known(key, entry) };
  };
  const builtIn = Object.fromEntries(Object.entries(captures).map(([key, { data, ...c }]) => [key, c]));
  box = new BoxLink({
    news(news) {
      if (news.captures) fill(captures, news.captures, key => {
        const amp = fromCatalog(key);
        return { about: 'Loaded on the box', ...builtIn[key], ...(amp && { name: amp.name }) };
      });
      if (news.cabs) fill(cabs, news.cabs, () => ({}));
      if (news.rigs) mine = news.rigs;
      if (news.rig) {
        rig = news.rig;
        nextId = Math.max(nextId, ...rig.stages.map(s => s.id + 1));
        if (!find(open)) open = null;
        const plain = !rig.scenes?.length;
        if (plain) Object.assign(rig, { scene: 1, scenes: makeScenes(rig.stages) });
        source = 'guitar'; // always playing
        stayAwake();
        draw();
        if (plain) commit();
      } else if (news.set) {
        const [id, n, value] = news.set;
        find(id).p[n] = value;
        label(columns.find(c => c.stage.id === id && c.n === n));
      }
      if (news.status) { status = news.status; showStatus(); }
      if (news.captures && !news.rig) draw();
      if (news.captures && $('ampsheet').open) openAmps(false);
      if (news.cabs && $('cabsheet').open) openCabs();
      if (news.rigs && $('rigsheet').open) openRigs();
      if (news.outputs && $('outsheet').open) drawOutputs();
      if (news.say) say(news.say, true);
    },
    picture: now => { seen = now; },
    state(up) {
      lost(!up);
      say(up ? '' : 'Lost the box. Connecting again\u2026', !up);
    },
  });
  const move = async (action, body) => { const failed = await box.ask('POST', `/outputs/${action}`, body); if (failed) throw new Error(failed); };
  Object.assign(outputs, {
    list: async () => { try { return await (await fetch('/outputs')).json(); } catch { return []; } },
    choose: id => move('choose', id),
    scan: () => move('scan'),
  });
  // While the phone slept the connection may have died without a word, so make a new one.
  let left = 0;
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') left = Date.now();
    else if (left && Date.now() - left > 10_000) box.refresh();
  });
  $('hush').onclick = () => {
    hushed = !hushed;
    $('hush').setAttribute('aria-pressed', hushed);
    mute(muted);
  };
  $('live').onclick = () => { $('livenote').textContent = ''; $('livesheet').showModal(); };
  $('addphone').onclick = async () => {
    const failed = await box.ask('POST', 'phones/add');
    $('livenote').textContent = failed ? `That did not work: ${failed}` : 'For two minutes, another phone can pair. Open the app on it close to the box.';
  };
  lost(true);
  say('Connecting to the box\u2026');
  requestAnimationFrame(paint);
  document.fonts?.ready.then(() => { if (columns.length) draw(); });
}

if (onBox) startBox();
else (async () => {
  for (const [table, into] of [['captures', captures], ['cabs', cabs]]) {
    try { for (const [key, value] of await store.all(table)) into[key] = { about: 'Loaded from this device', ...value, mine: true }; } catch { /* no storage here */ }
  }
  rig = checked(saved('rig', null)) ?? rig;
  draw(); say(''); commit();
  requestAnimationFrame(paint);
  document.fonts?.ready.then(draw);
})();
}
