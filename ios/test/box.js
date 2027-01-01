// A stand-in for the box on a Mac, where the real program does not build. It serves the page and
// speaks enough of host/src/server.rs to show a rig, take changes and draw a moving picture. It
// plays nothing. The port after its own takes the packets of docs/bluetooth.md over TCP, each after
// its length in 2 bytes, because the simulator has no Bluetooth. It plays the USB cable's part as well, by
// calling the app on port 31417 of this Mac. Muting it the first time, on Wi-Fi and again over the link,
// makes it vanish for 20 seconds, as if someone pulled the plug. Over the cable
// only the cable goes, for 60.
//
//     node ios/test/box.js [port]        (default 8080)
'use strict';
const net = require('node:net');
const http = require('node:http');
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const page = fs.readFileSync(path.join(__dirname, '../NamBox/nam-box.html'), 'utf8').replace('<html lang="en">', '<html lang="en" data-box>');
const status = { interface: 'a stand-in', held: 2.7, load: 0.2, worst: 0.3, dropouts: 0 };
let captures = [{ key: 'a2', mine: false, name: 'Crunch', sizes: true }, { key: 'a1', mine: false, name: 'High gain', sizes: false }];
let rig = { name: 'Plugged in', amp: 'a2', cab: null, light: false, scene: 0, scenes: [], stages: [
  { id: 0, kind: 'input', on: true, p: [0] }, { id: 10, kind: 'gate', on: true, p: [-58, 120] },
  { id: 2, kind: 'amp', on: true, p: [0, 0, 0, 0, 0] }, { id: 3, kind: 'cab', on: true, p: [5200, 80] },
  { id: 11, kind: 'room', on: true, p: [20, 5] }, { id: 1, kind: 'output', on: true, p: [-6] }] };
let away = false;
const gone = new Set(); // the ways it has vanished from
const log = (...what) => console.log(new Date().toISOString().slice(11, 19), ...what);
const phones = new Set();

const server = http.createServer(async (ask, answer) => {
  if (away) return ask.socket.destroy();
  const { pathname, searchParams } = new URL(ask.url, 'http://box');
  const say = (code, type, body) => answer.writeHead(code, { 'content-type': type, 'cache-control': 'no-store' }).end(body);
  if (pathname !== '/hello') log(ask.method, ask.url);
  if (ask.headers.origin && ask.headers.origin !== `http://${ask.headers.host}`) return say(403, 'text/plain', '');
  if (pathname === '/hello') return say(200, 'application/json', '{"box":"nam-box","version":1}');
  if (pathname === '/') return say(200, 'text/html; charset=utf-8', page);
  if (pathname === '/outputs') return say(200, 'application/json', '[{"id":"main","name":"a stand-in","kind":"wired","current":true}]');
  if (pathname === '/phones/add') return say(200, 'text/plain', '');
  if (pathname === '/amps/twin.json' && ask.method === 'GET') return say(200, 'application/json', '{}');
  if (pathname === '/captures' && ask.method === 'GET') return answer.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment' }).end('{}');
  if ((pathname === '/captures' || pathname === '/amps/twin.json') && ask.method === 'POST') {
    for await (const _ of ask);
    const key = searchParams.get('key') ?? 'amp:twin';
    if (key.includes('bad')) return say(422, 'text/plain', 'it is not a capture.');
    captures = [...captures.filter(c => c.key !== key), { key, mine: true, name: key.replace(/^file:|\.nam$/g, ''), about: 'Loaded on the box', sizes: false }];
    for (const phone of phones) send(phone, 1, JSON.stringify({ captures }));
    return say(200, 'text/plain', '');
  }
  say(404, 'text/plain', '');
});

/** Write one WebSocket message: 1 is text, 2 is bytes, 9 is a ping. */
function send(socket, kind, body) {
  body = Buffer.from(body);
  const head = body.length < 126 ? Buffer.from([0x80 | kind, body.length]) : Buffer.from([0x80 | kind, 126, body.length >> 8, body.length & 255]);
  if (body.length > 65535) throw new Error('too long for this stand-in');
  socket.write(Buffer.concat([head, body]));
}
const wave = k => Math.sin(k / 9 + Date.now() / 90) * Math.sin(k / 170 + Date.now() / 630);
function picture() {
  const stages = rig.stages.length, points = 3072, out = Buffer.alloc(4 + stages * (8 + points * 2));
  out.writeUInt32LE(stages, 0);
  for (let i = 0; i < stages; i++) {
    out.writeFloatLE(i * 3, 4 + i * 4);
    out.writeFloatLE(0.8, 4 + (stages + i) * 4);
    for (let k = 0; k < points; k++) out.writeInt16LE(Math.round(wave(k) * 32000), 4 + stages * 8 + (i * points + k) * 2);
  }
  return out;
}
/** The small picture for a slow link. */
function sketch({ step, parts }) {
  const float = x => { const b = Buffer.alloc(4); b.writeFloatLE(x); return b; }, stages = rig.stages.length, count = Buffer.alloc(4);
  count.writeUInt32LE(stages);
  const out = [count, ...rig.stages.map((_, i) => float(i * 3)), float(0.8)];
  for (const [, from, to] of parts) {
    out.push(float(0.8));
    const points = [];
    for (let k = from; k < to; k += step) points.push(Math.round(wave(k) * 126) & 255);
    out.push(Buffer.from(points));
  }
  return Buffer.concat(out);
}
function obey(socket, way, { seq, ask }) {
  if (ask === 'picture') return send(socket, 2, picture());
  if (ask.sketch) return send(socket, 2, sketch(ask.sketch));
  if (ask.mute === undefined || ask.mute) log('ASK', way, JSON.stringify(ask).slice(0, 200));
  if (ask.set) { const [id, n, value] = ask.set; rig.stages.find(s => s.id === id).p[n] = value; }
  if (ask.rig) rig = ask.rig;
  if (seq) send(socket, 1, JSON.stringify({ ack: seq }));
  if (ask.mute && !gone.has(way)) { // once, because a phone that comes back asks to stay muted
    gone.add(way);
    if (way === 'cable') {
      pulled = true;
      log('Cable out');
      cord?.destroy();
      return setTimeout(() => { pulled = false; log('Cable in'); }, 60_000);
    }
    away = true;
    log('Gone');
    for (const phone of [...phones, ...links]) phone.destroy();
    setTimeout(() => { away = false; log('Back'); }, 20_000);
  }
}
server.on('upgrade', (ask, socket) => {
  if (away) return socket.destroy();
  const key = crypto.createHash('sha1').update(ask.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${key}\r\n\r\n`);
  const way = { '127.0.0.1:31416': 'link', '127.0.0.1:31418': 'cable' }[ask.headers.host] ?? 'wifi';
  log('Page on', way);
  phones.add(socket);
  socket.on('close', () => phones.delete(socket));
  socket.on('error', () => {});
  send(socket, 1, JSON.stringify({ cabs: [], captures, rig, rigs: [], status }));
  let left = Buffer.alloc(0);
  socket.on('data', data => {
    left = Buffer.concat([left, data]);
    while (left.length >= 6) {
      const kind = left[0] & 15, short = left[1] & 127, at = short === 126 ? 4 : 2, length = short === 126 ? left.readUInt16BE(2) : short;
      if (short === 127) return socket.destroy();
      if (left.length < at + 4 + length) return;
      const mask = left.subarray(at, at + 4), body = Buffer.from(left.subarray(at + 4, at + 4 + length)).map((b, i) => b ^ mask[i % 4]);
      left = left.subarray(at + 4 + length);
      if (kind === 8) return socket.end();
      if (kind === 1) obey(socket, way, JSON.parse(body.toString()));
    }
  });
});

/* ---- The stand-ins for Bluetooth and the cable ---- */

const AHEAD = 8192;
const links = new Set();
let cord = null, pulled = false;
const carry = (link, ROOM) => {
  links.add(link);
  const streams = new Map(), waiting = [];
  let left = Buffer.alloc(0), sent = 0, had = 0;
  const wrong = why => { log('WRONG', why); link.destroy(); };
  const flush = () => {
    while (waiting.length && sent - had < AHEAD) {
      const packet = waiting.shift();
      sent += packet.length;
      link.write(Buffer.concat([Buffer.from([packet.length & 255, packet.length >> 8]), packet]));
    }
  };
  const tell = (id, kind, data = Buffer.alloc(0)) => {
    const head = Buffer.alloc(5);
    head.writeUInt32LE(id);
    head[4] = kind;
    waiting.push(Buffer.concat([head, data]));
    flush();
  };
  tell(0xfffffff0, 1, Buffer.from('for another phone'));
  link.on('error', () => {});
  link.on('close', () => { links.delete(link); for (const stream of streams.values()) stream.destroy(); });
  link.on('data', data => {
    left = Buffer.concat([left, data]);
    while (left.length >= 2) {
      const length = left.readUInt16LE(0);
      if (length < 5 || length > ROOM) return wrong(`a packet of ${length} bytes`);
      if (left.length < 2 + length) return;
      const id = left.readUInt32LE(2), kind = left[6], body = Buffer.from(left.subarray(7, 2 + length));
      left = left.subarray(2 + length);
      if (kind === 3) {
        had = body.readUInt32LE(0);
        if (id || body.length !== 4 || had > sent) return wrong('a bad count');
        flush();
      } else if (kind === 0) {
        if (!id || streams.has(id)) return wrong('a stream opened twice');
        const stream = net.connect(port, '127.0.0.1');
        streams.set(id, stream);
        stream.on('error', () => {});
        stream.on('data', data => { for (let i = 0; i < data.length; i += ROOM - 5) tell(id, 1, data.subarray(i, i + ROOM - 5)); });
        stream.on('close', () => { if (streams.delete(id)) tell(id, 2); });
      } else if (kind === 1) streams.get(id)?.write(body);
      else if (kind === 2) { const stream = streams.get(id); streams.delete(id); stream?.end(); }
      else return wrong(`kind ${kind}`);
    }
  });
};
const bluetooth = net.createServer(link => {
  if (away) return link.destroy();
  log('Link up');
  carry(link, 182);
});
/** The box calls the phone, every second until it answers. */
setInterval(() => {
  if (cord || away || pulled) return;
  const link = cord = net.connect(31417, '127.0.0.1');
  link.on('error', () => {});
  link.on('close', () => { if (cord === link) cord = null; });
  link.on('connect', () => { log('Cable up'); carry(link, 2048); });
}, 1000);

const port = +(process.argv[2] ?? 8080);
bluetooth.listen(port + 1);
server.listen(port, () => console.log(`A stand-in box is on port ${port}`));
