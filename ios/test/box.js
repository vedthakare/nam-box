// A stand-in for the box on a Mac, where the real program does not build. It serves the page and
// speaks enough of host/src/server.rs to show a rig, take changes and draw a moving picture. It
// plays nothing. Muting it the first time makes it vanish for 20 seconds, as if someone pulled the plug.
//
//     node ios/test/box.js [port]        (default 8080)
'use strict';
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
let away = false, goneBefore = false;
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
  if (pathname === '/amps/twin.json') return say(200, 'application/json', '{}');
  if (pathname === '/captures' && ask.method === 'POST') {
    for await (const _ of ask);
    const key = searchParams.get('key');
    captures = [...captures.filter(c => c.key !== key), { key, mine: true, name: key, sizes: false }];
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
function picture() {
  const stages = rig.stages.length, points = 3072, out = Buffer.alloc(4 + stages * (8 + points * 2)), now = Date.now() / 90;
  out.writeUInt32LE(stages, 0);
  for (let i = 0; i < stages; i++) {
    out.writeFloatLE(i * 3, 4 + i * 4);
    out.writeFloatLE(0.8, 4 + (stages + i) * 4);
    for (let k = 0; k < points; k++) out.writeInt16LE(Math.round(Math.sin(k / 9 + now) * Math.sin(k / 170 + now / 7) * 32000), 4 + stages * 8 + (i * points + k) * 2);
  }
  return out;
}
function obey(socket, { seq, ask }) {
  if (ask === 'picture') return send(socket, 2, picture());
  if (ask.mute === undefined || ask.mute) log('ASK', JSON.stringify(ask).slice(0, 200));
  if (ask.set) { const [id, n, value] = ask.set; rig.stages.find(s => s.id === id).p[n] = value; }
  if (ask.rig) rig = ask.rig;
  if (seq) send(socket, 1, JSON.stringify({ ack: seq }));
  if (ask.mute && !goneBefore) { // once, because a phone that comes back asks to stay muted
    goneBefore = true;
    away = true;
    log('Gone');
    for (const phone of phones) phone.destroy();
    setTimeout(() => { away = false; log('Back'); }, 20_000);
  }
}
server.on('upgrade', (ask, socket) => {
  if (away) return socket.destroy();
  const key = crypto.createHash('sha1').update(ask.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${key}\r\n\r\n`);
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
      if (kind === 1) obey(socket, JSON.parse(body.toString()));
    }
  });
});
const port = +(process.argv[2] ?? 8080);
server.listen(port, () => console.log(`A stand-in box is on port ${port}`));
