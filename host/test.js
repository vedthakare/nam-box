// Runs the box with a recording for a guitar and controls it from two real browsers. Needs
// Playwright with Chromium:
//
//     cargo run -p ui -- --build && cargo build --release -p host && node host/test.js
'use strict';
const { chromium } = require('playwright');
const { spawn } = require('node:child_process');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const ROOT = path.join(__dirname, '..');
const MODELS = path.join(ROOT, 'engine/tests/fixtures/models');
const PORT = 8123, URL = `http://localhost:${PORT}`;
const data = fs.mkdtempSync(path.join(os.tmpdir(), 'nam-box-'));

let program;
async function start() {
  program = spawn(path.join(ROOT, 'target/release/nam-host'), ['--port', PORT, '--data', data,
    '--page', path.join(ROOT, 'target/nam-box.html'), '--amps', path.join(data, 'ready'), '--pretend', path.join(ROOT, 'engine/tests/fixtures/audio/example.wav')],
  { stdio: ['ignore', 'ignore', 'inherit'] });
  for (let i = 0; i < 100; i++) {
    try { await fetch(URL); return; } catch { await new Promise(done => setTimeout(done, 50)); }
  }
  throw new Error('the box did not start');
}
const stop = () => new Promise(done => { program.once('exit', done); program.kill(); });

const text = (page, selector) => page.locator(selector).textContent();
const kinds = page => page.$$eval('.stage', all => all.map(s => s.dataset.kind).join(' '));
const col = (page, kind, n = 0) => page.locator(`[data-kind=${kind}] .col`).nth(n);
const value = async (page, kind, n = 0) => +await col(page, kind, n).getAttribute('aria-valuenow');
/** Wait until `look` gives `want`. */
async function until(look, want, what) {
  let got;
  for (let i = 0; i < 100; i++) {
    got = await look();
    if (got === want) return;
    await new Promise(done => setTimeout(done, 50));
  }
  assert.equal(got, want, what);
}
async function pull(page, kind, dy) {
  // The other phone may be redrawing this one, so the stage can vanish for a moment.
  let box = null;
  while (!(box = await col(page, kind).boundingBox())) await page.waitForTimeout(20);
  const x = box.x + box.width / 2, y = box.y + box.height * 0.6;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + dy, { steps: 12 });
  await page.mouse.up();
}
const useRig = async (page, name) => { await page.click('#rigs'); await page.click(`#riglist >> text=${name}`); };

const tests = {
  async 'a phone shows the rig and the sound of the box'(a) {
    await until(() => text(a, '#rigname'), 'Plugged in');
    await until(() => text(a, '#live'), 'Live');
    // The picture moves because sound is playing.
    const shot = () => a.evaluate(() => document.getElementById('signal').toDataURL());
    const before = await shot();
    await until(async () => await shot() !== before, true, 'the picture moves');
    assert(!await a.locator('#riff').isVisible());
  },
  async 'both phones follow every change'(a, b) {
    await useRig(a, 'Stacked gain');
    await until(() => kinds(b), 'input gate boost drive amp cab room output');
    await pull(a, 'drive', -60);
    await until(() => value(b, 'drive'), await value(a, 'drive'));
    assert(await value(a, 'drive') > 25);
    await b.click('#scenes >> text=Clean');
    await until(() => a.locator('[data-kind=drive].off').count(), 1);
    await a.click('#scenes >> text=Rhythm');
    await until(() => b.locator('.stage.off').count(), 0);
    await until(() => value(b, 'drive'), await value(a, 'drive'));
    await a.click('#add');
    await a.locator('#kinds button', { hasText: 'Echo' }).click();
    await until(() => kinds(b), 'input gate boost drive amp cab echo room output');
    await a.click('#undo');
    await until(() => kinds(b), 'input gate boost drive amp cab room output');
  },
  async 'two people pulling at once end up with the same rig'(a, b) {
    await useRig(a, 'Stacked gain');
    await until(() => text(b, '#rigname'), 'Stacked gain');
    for (let i = 0; i < 4; i++) {
      await Promise.all([pull(a, 'drive', i % 2 ? -70 : 50), pull(b, 'drive', i % 2 ? 40 : -30), pull(a, 'drive', 1)]);
      if (i === 2) await Promise.all([useRig(a, 'Wall of fuzz'), pull(b, 'amp', -40)]).then(() => useRig(b, 'Stacked gain'));
    }
    const settings = page => page.$$eval('.col', all => all.map(c => c.getAttribute('aria-valuenow')).join());
    await a.waitForTimeout(400);
    await until(() => settings(b), await settings(a));
    // And that is what the box has.
    await a.reload();
    await a.waitForSelector('.stage');
    assert.equal(await settings(a), await settings(b));
  },
  async 'volume stays put when a rig loads, here and after a restart'(a, b) {
    await useRig(a, 'Edge of breakup');
    await pull(a, 'output', 40);
    const volume = await value(a, 'output');
    assert(volume < -6);
    await useRig(a, 'Tight metal');
    await until(() => text(b, '#rigname'), 'Tight metal');
    assert.equal(await value(b, 'output'), volume);
    await stop();
    await a.waitForSelector('#hint.bad');
    assert.match(await text(a, '#hint'), /Lost the box/);
    await start();
    await until(() => a.locator('#hint.bad').count(), 0);
    await until(() => text(a, '#rigname'), 'Tight metal');
    assert.equal(await value(a, 'output'), volume);
    await pull(a, 'output', -30);
    await until(() => value(b, 'output'), await value(a, 'output'));
  },
  async 'amps load onto the box, bad ones are refused, and deleting one is safe'(a, b) {
    await a.click('#amps');
    await a.setInputFiles('#ampfile', path.join(MODELS, 'lstm.nam'));
    await until(() => text(b, '[data-kind=amp] .col >> nth=0 >> b'), 'lstm');
    assert(fs.existsSync(path.join(data, 'captures/lstm.nam')));
    await a.setInputFiles('#ampfile', __filename.replace('test.js', 'Cargo.toml'));
    await until(async () => /did not load|will not load/.test(await text(a, '#ampsay')), true);
    const model = fs.readFileSync(path.join(MODELS, 'wavenet_a1_standard.nam'));
    await a.route('https://raw.githubusercontent.com/**', route => route.fulfill({ body: model, headers: { 'access-control-allow-origin': '*' } }));
    await a.click('#amptabs >> text=Clean');
    await a.click('#amplist >> text=Fender Twin Reverb');
    await until(() => text(b, '[data-kind=amp] .col >> nth=0 >> b'), 'Twin');
    await a.click('#amptabs >> text=Yours');
    const [copy] = await Promise.all([a.waitForEvent('download'), a.getByLabel('Copy lstm to this device').click()]);
    assert.equal(copy.suggestedFilename(), 'lstm.nam');
    assert.deepEqual(fs.readFileSync(await copy.path()), fs.readFileSync(path.join(MODELS, 'lstm.nam')));
    await a.getByLabel('Delete lstm').click();
    await until(async () => fs.existsSync(path.join(data, 'captures/lstm.nam')), false);
    await b.click('#amps');
    await b.click('#amptabs >> text=Yours');
    await until(() => b.locator('#amplist >> text=lstm').count(), 0);
    // The built-in captures keep their place in the lists.
    await b.click('#amptabs >> text=Crunch');
    assert.equal(await b.locator('#amplist .gone').count(), 0);
    await b.locator('#amplist button b').getByText('Crunch', { exact: true }).click();
    await until(() => text(a, '[data-kind=amp] .col >> nth=0 >> b'), 'Crunch');
    assert(await b.locator('#ampsize').isVisible(), 'it offers the light size');
  },
  async 'ready-made amps come from the box when there is no internet'(a, b) {
    await a.context().route(url => url.host !== `localhost:${PORT}`, route => route.abort());
    await a.click('#amps');
    await a.click('#amptabs >> text=Crunch');
    await a.click('#amplist >> text=Vox AC15');
    await until(() => text(b, '[data-kind=amp] .col >> nth=0 >> b'), 'AC15');
    for (const [file, status] of [['ac15.json', 200], ['twin.json', 404], ['ac15', 404], ['..%2Fnow.json', 404]]) {
      assert.equal((await fetch(`${URL}/amps/${file}`)).status, status, file);
    }
  },
  async 'over Bluetooth the page asks for little and still shows everything'(a, b) {
    const page = (await (await fetch(URL)).text()).replace('data-box>', 'data-box="slow">');
    await a.route(`${URL}/`, route => route.fulfill({ body: page, contentType: 'text/html' }));
    const sizes = [], sent = [];
    a.on('websocket', socket => socket.on('framereceived', ({ payload }) => { if (typeof payload !== 'string') sizes.push(payload.length); }));
    a.on('request', request => { if (/amps|captures/.test(request.url())) sent.push(`${request.method()} ${new global.URL(request.url()).pathname}`); });
    await a.goto(URL);
    await a.waitForSelector('.stage');
    await until(async () => sizes.length > 30, true, 'pictures arrive');
    const small = sizes.slice(5, 30);
    assert(Math.max(...small) < 1500, `pictures of ${small}`);
    // The same sound looks the same as on a fast connection: dark along the pipe, on every stage.
    const drawn = phone => phone.evaluate(() => {
      const c = document.getElementById('signal'), { data } = c.getContext('2d').getImageData(0, 0, c.width, c.height);
      const rows = new Set();
      let missing = 0;
      for (let x = Math.floor(c.width * 0.1); x < c.width * 0.9; x++) {
        let dark = false;
        for (let y = 0; y < c.height; y++) {
          const at = (y * c.width + x) * 4;
          if (data[at + 3] > 200 && data[at] < 60 && data[at + 1] < 40) { dark = true; rows.add(y); }
        }
        if (!dark) missing++;
      }
      return { missing, tall: rows.size };
    });
    // The recording has quiet moments, so wait for it to be loud.
    await until(async () => (await drawn(a)).tall > 10, true, 'the sound moves');
    const [slow, fast] = [await drawn(a), await drawn(b)];
    assert(slow.missing <= fast.missing + 5, JSON.stringify({ slow, fast }));
    await a.click('#amps');
    await a.click('#amptabs >> text=Clean');
    await a.click('#amplist >> text=JCM2000');
    await until(() => text(b, '[data-kind=amp] .col >> nth=0 >> b'), 'JCM clean');
    assert.deepEqual(sent, ['POST /amps/jcm2000-clean.json']);
    await a.click('#ampsheet >> text=Done');
    await a.click('header >> text=Tune');
    await until(async () => /^[A-G]/.test(await text(a, '#note')), true, 'the tuner hears a note');
    await a.click('#tuner >> text=Done');
    await a.click('#live');
    await a.click('#addphone');
    await until(async () => /two minutes/.test(await text(a, '#livenote')), true);
  },
  async 'the phone app can tell that this is the box'() {
    const hello = await (await fetch(`${URL}/hello`)).json();
    assert.equal(hello.box, 'nam-box');
    assert.equal(hello.version, 1);
  },
  async 'a cab file loads onto the box'(a, b) {
    const wav = Buffer.alloc(44 + 400);
    wav.write('RIFF', 0); wav.writeUInt32LE(436, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16);
    [1, 1].forEach((v, i) => wav.writeUInt16LE(v, 20 + i * 2)); wav.writeUInt32LE(48000, 24); wav.writeUInt32LE(96000, 28);
    wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write('data', 36); wav.writeUInt32LE(400, 40); wav.writeInt16LE(20000, 44);
    await a.setInputFiles('#irfile', { name: 'my cab.wav', mimeType: 'audio/wav', buffer: wav });
    await until(async () => /my cab.wav is your cab/.test(await text(a, '#hint')), true);
    await col(b, 'cab').click();
    await b.waitForTimeout(400);
    await b.click('[data-kind=cab] .name');
    await b.waitForSelector('#cablist [aria-current=true] >> text=my cab.wav');
    await a.waitForTimeout(400);
    await col(a, 'cab').click();
    await b.click('#cablist .gone');
    await until(() => b.locator('#cablist button').count(), 1);
    await until(async () => fs.existsSync(path.join(data, 'cabs/my cab.wav.f32')), false);
  },
  async 'saved rigs are shared'(a, b) {
    await a.click('#rigs');
    await a.fill('#newname', 'My <b>rig</b>');
    await a.click('text=Save rig');
    await until(() => text(b, '#rigname'), 'My <b>rig</b>');
    await b.click('#rigs');
    await b.getByLabel('Delete My <b>rig</b>').click();
    await a.click('#rigs');
    await until(() => a.locator('#riglist .gone').count(), 0);
  },
  async 'the output sheet lists the interface and the box says how it is doing'(a) {
    await a.click('#out');
    await a.waitForSelector('#outlist [aria-current=true]');
    assert(await a.locator('#outfind').isVisible());
    await a.click('#outsheet >> text=Done');
    await a.click('#live');
    assert.match(await text(a, '#livefacts'), /Processor \d+% busy/);
    await a.click('#livesheet >> text=Done');
    await a.click('#hush');
    assert.equal(await a.getAttribute('#hush', 'aria-pressed'), 'true');
    await a.setViewportSize({ width: 360, height: 740 });
    assert.equal(await a.evaluate(() => document.documentElement.scrollWidth), 360);
    const off = await a.$$eval('header button', all => all.filter(b => b.scrollWidth > b.clientWidth + 1 || b.getBoundingClientRect().right > 360).map(b => b.id));
    assert.deepEqual(off, []);
  },
};

(async () => {
  fs.mkdirSync(path.join(data, 'ready'));
  fs.copyFileSync(path.join(MODELS, 'A2.nam'), path.join(data, 'ready/ac15.json'));
  fs.copyFileSync(path.join(MODELS, 'wavenet_a1_standard.nam'), path.join(data, 'ready/jcm2000-clean.json'));
  await start();
  const browser = await chromium.launch({ args: ['--disable-features=LocalNetworkAccessChecks'] }); // one test swaps the page
  let failed = 0;
  for (const [name, test] of Object.entries(tests).filter(([name]) => name.includes(process.argv[2] ?? ''))) {
    const errors = [], phones = [];
    for (let i = 0; i < 2; i++) {
      const page = await (await browser.newContext({ viewport: { width: 844, height: 390 } })).newPage();
      page.on('pageerror', e => errors.push(e.message));
      page.setDefaultTimeout(10_000);
      phones.push(page);
    }
    try {
      for (const page of phones) { await page.goto(URL); await page.waitForSelector('.stage'); }
      await test(...phones);
      assert.deepEqual(errors, []);
      console.log(`ok    ${name}`);
    } catch (error) { failed++; console.log(`FAIL  ${name}\n      ${error.message}\n      ${errors}`); }
    if (process.env.SHOTS) await phones[0].screenshot({ path: `${process.env.SHOTS}/${name.slice(0, 12).replaceAll(' ', '-')}.png` });
    for (const page of phones) await page.context().close();
  }
  await browser.close();
  await stop();
  fs.rmSync(data, { recursive: true });
  process.exitCode = failed ? 1 : 0;
})();
