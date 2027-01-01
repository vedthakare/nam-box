// Uses the built page in a real browser, listens to what it plays, and checks that the
// controls change the sound. Needs Playwright with Chromium:
//
//     cargo run -p ui -- --build && node ui/test.js
'use strict';
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const PAGE = 'file://' + path.join(__dirname, '../target/nam-box.html');
const MODELS = path.join(__dirname, '../engine/tests/fixtures/models');

// Tap whatever reaches the speakers.
function listen() {
  const connect = AudioNode.prototype.connect;
  AudioNode.prototype.connect = function (to, ...rest) {
    if (to instanceof AudioDestinationNode) {
      window.ear = new AnalyserNode(this.context, { fftSize: 32768 });
      connect.call(this, window.ear);
    }
    return connect.call(this, to, ...rest);
  };
}
const level = page => page.evaluate(() => {
  const x = new Float32Array(32768);
  window.ear.getFloatTimeDomainData(x);
  return 10 * Math.log10(x.reduce((s, v) => s + v * v, 0) / x.length + 1e-12);
});
const text = (page, selector) => page.locator(selector).textContent();
const kinds = page => page.$$eval('.stage', all => all.map(s => s.dataset.kind).join(' '));
const col = (page, kind, n = 0) => page.locator(`[data-kind=${kind}] .col`).nth(n);
const value = async (page, kind, n = 0) => +await col(page, kind, n).getAttribute('aria-valuenow');
async function pull(page, kind, dx, dy, n = 0) {
  const box = await col(page, kind, n).boundingBox(), x = box.x + box.width / 2, y = box.y + box.height * 0.6;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y + dy, { steps: 6 });
  await page.mouse.up();
}

const tests = {
  async 'pulling and tapping change the right things'(page) {
    const drive = await value(page, 'drive');
    await pull(page, 'drive', 0, -60);
    const more = await value(page, 'drive');
    assert(more > drive + 5, `${drive} then ${more}`);
    await page.click('#undo');
    assert.equal(await value(page, 'drive'), drive);
    assert.equal(await page.textContent('#hint'), '', 'the hint goes once you know');
    await col(page, 'drive').click();
    await page.waitForTimeout(500);
    await pull(page, 'drive', 0, 60, 1);
    assert(await value(page, 'drive', 1) < 5);
    assert.equal(await value(page, 'drive'), drive);
    await col(page, 'drive', 1).dblclick();
    assert.equal(await value(page, 'drive', 1), 5);
    await col(page, 'drive', 1).press('ArrowUp');
    assert(await value(page, 'drive', 1) > 5);
  },
  async 'stages can be added, moved, turned off, removed and undone'(page) {
    const start = await kinds(page);
    await page.click('#add');
    await page.locator('#kinds button', { hasText: 'Echo' }).click();
    assert.equal(await kinds(page), 'input gate boost drive amp cab echo room output');
    await page.click('#undo');
    // With a stage open, the new one goes right after it.
    await col(page, 'drive').click();
    await page.click('#add');
    await page.locator('#kinds button', { hasText: 'Boost' }).click();
    assert.equal(await kinds(page), 'input gate boost drive boost amp cab room output');
    await page.click('#tools >> text=Earlier');
    assert.equal(await kinds(page), 'input gate boost boost drive amp cab room output');
    await page.click('text=Turn off');
    assert.equal(await page.locator('.stage.off').count(), 1);
    await page.locator('#tools').getByText('Remove').click();
    assert.equal(await kinds(page), start);
    for (let i = 0; i < 4; i++) await page.click('#undo');
    assert.equal(await kinds(page), start);
    assert(await page.locator('#undo').isDisabled());
  },
  async 'the sound follows the controls'(page) {
    await page.click('#riff');
    await page.waitForTimeout(1500);
    const loud = await level(page);
    assert(loud > -45, `riff plays at ${loud} dB`);
    await col(page, 'output').press('Home');
    await page.waitForTimeout(1200);
    const quiet = await level(page);
    assert(quiet < loud - 25, `${loud} dB then ${quiet} dB`);
    await page.click('#undo');
    await page.waitForTimeout(1200);
    assert(Math.abs(await level(page) - loud) < 12);
    await page.click('#tune');
    await page.waitForTimeout(1000);
    assert(await level(page) < -100, 'the tuner is silent');
    assert.match(await text(page, '#note'), /^[A-G]/);
    await page.click('#tuner >> text=Done');
    await page.click('#riff');
    assert.equal(await page.getAttribute('#riff', 'aria-pressed'), 'false');
  },
  async 'sound still works where the audio thread is forbidden'(page) {
    await page.evaluate(() => { AudioWorklet.prototype.addModule = () => Promise.reject(new Error('forbidden')); });
    await page.click('#riff');
    await page.waitForTimeout(1500);
    assert(await level(page) > -45);
  },
  async 'a guitar input reaches the speakers after the headphones note'(page) {
    await page.click('#guitar');
    await page.waitForSelector('#input[open]');
    await page.waitForTimeout(1300);
    assert(await level(page) < -100, 'silent until Play');
    assert(await page.locator('#device option').count() > 0);
    await page.click('#input >> text=Play');
    await page.waitForTimeout(1500);
    assert(await level(page) > -60);
  },
  async 'captures load, last through a reload, and bad files are refused'(page) {
    await col(page, 'amp').click();
    await page.click('#amps');
    await page.setInputFiles('#ampfile', path.join(MODELS, 'lstm.nam'));
    await page.waitForFunction(() => document.querySelector('[data-kind=amp]').dataset.id && localStorage.rig.includes('lstm.nam'));
    await page.waitForTimeout(300);
    await page.setInputFiles('#ampfile', path.join(__dirname, 'test.js'));
    await page.waitForSelector('#ampsay:not(:empty)');
    assert.match(await text(page, '#ampsay'), /will not load/);
    await page.reload();
    await page.waitForSelector('.stage');
    assert.match(await text(page, '[data-kind=amp] .col >> nth=0 >> b'), /lstm/);
  },
  async 'ready-made amps download once, change the sound and work offline after'(page) {
    let asked = 0;
    const model = fs.readFileSync(path.join(MODELS, 'wavenet_a1_standard.nam'));
    await page.route('https://raw.githubusercontent.com/**', route => { asked++; return asked === 1 ? route.abort() : route.fulfill({ body: model, headers: { 'access-control-allow-origin': '*' } }); });
    await page.click('#amps');
    assert.equal(await page.locator('#amplist button b').count(), 7);
    await page.click('#amptabs >> text=Clean');
    assert.equal(await page.locator('#amplist button b').count(), 3);
    await page.click('#amplist >> text=Fender Twin Reverb');
    await page.waitForFunction(() => /did not load/.test(document.getElementById('ampsay').textContent));
    await page.click('#amplist >> text=Fender Twin Reverb');
    await page.waitForSelector('#amplist [aria-current=true] >> text=Fender Twin Reverb');
    assert.equal(await text(page, '[data-kind=amp] .col >> nth=0 >> b'), 'Twin');
    await page.waitForTimeout(500);
    await page.reload();
    await page.waitForSelector('.stage');
    assert.equal(await text(page, '[data-kind=amp] .col >> nth=0 >> b'), 'Twin');
    assert.equal(asked, 2);
  },
  async 'an amp file can be dropped on the page, even with no amp in the rig'(page) {
    await col(page, 'amp').click();
    await page.locator('#tools').getByText('Remove').click();
    const files = await page.evaluateHandle(body => {
      const carry = new DataTransfer();
      carry.items.add(new File([body], 'Dropped amp.nam'));
      return carry;
    }, fs.readFileSync(path.join(MODELS, 'lstm.nam'), 'utf8'));
    await page.dispatchEvent('main', 'drop', { dataTransfer: files });
    await page.waitForFunction(() => document.querySelector('[data-kind=amp] .col b')?.textContent === 'Dropped amp');
    assert.equal(await kinds(page), 'input gate boost drive amp cab room output');
  },
  async 'scenes keep their own settings and the volume stays put'(page) {
    const rhythm = await value(page, 'drive'), volume = await value(page, 'output');
    await page.click('#scenes >> text=Clean');
    assert(await page.locator('[data-kind=drive].off').count());
    await pull(page, 'amp', 0, -50);
    await pull(page, 'output', 0, 40);
    const clean = await value(page, 'amp'), quiet = await value(page, 'output');
    assert(quiet < volume);
    await page.click('#scenes >> text=Rhythm');
    assert.equal(await page.locator('.stage.off').count(), 0);
    assert.equal(await value(page, 'drive'), rhythm);
    assert.equal(await value(page, 'output'), quiet);
    await page.reload();
    await page.waitForSelector('.stage');
    await page.keyboard.press('1');
    assert.equal(await value(page, 'amp'), clean);
    await page.click('#rigs');
    await page.click('#riglist >> text=Wall of fuzz');
    assert.equal(await value(page, 'output'), quiet);
  },
  async 'the output can be chosen and is remembered'(page) {
    // The test browser has no speakers, so give it two and note where sound is sent.
    await page.addInitScript(() => {
      window.sent = [];
      const real = navigator.mediaDevices.enumerateDevices.bind(navigator.mediaDevices);
      navigator.mediaDevices.enumerateDevices = async () => [...(await real()).filter(d => d.kind !== 'audiooutput'),
        { kind: 'audiooutput', deviceId: 'usb', label: 'Headphones (USB)' }, { kind: 'audiooutput', deviceId: 'bt', label: 'Party Box (Bluetooth)' }];
      AudioContext.prototype.setSinkId = async function (id) { window.sent.push(id); };
    });
    await page.reload();
    await page.waitForSelector('.stage');
    await page.click('#out');
    await page.waitForSelector('#outlist >> text=Party Box');
    assert.equal(await page.locator('#outlist button').count(), 3);
    await page.click('#outlist >> text=Party Box');
    await page.waitForSelector('#outlist [aria-current=true] >> text=Party Box');
    assert.match(await text(page, '#outsay'), /delay/);
    await page.click('#outsheet >> text=Done');
    await page.click('#riff');
    await page.waitForFunction(() => window.sent.includes('bt'));
    await page.reload();
    await page.waitForSelector('.stage');
    await page.click('#out');
    await page.waitForSelector('#outlist [aria-current=true] >> text=Party Box');
  },
  async 'a cab file loads'(page) {
    await col(page, 'cab').click();
    const wav = Buffer.alloc(44 + 400);
    wav.write('RIFF', 0); wav.writeUInt32LE(436, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16);
    [1, 1].forEach((v, i) => wav.writeUInt16LE(v, 20 + i * 2)); wav.writeUInt32LE(48000, 24); wav.writeUInt32LE(96000, 28);
    wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write('data', 36); wav.writeUInt32LE(400, 40); wav.writeInt16LE(20000, 44);
    await page.setInputFiles('#irfile', { name: 'my cab.wav', mimeType: 'audio/wav', buffer: wav });
    await page.waitForFunction(() => /my cab.wav is your cab/.test(document.getElementById('hint').textContent));
    await page.waitForTimeout(400);
    await page.reload();
    await page.waitForSelector('.stage');
    await col(page, 'cab').click();
    await page.click('[data-kind=cab] .name');
    await page.waitForSelector('#cablist [aria-current=true] >> text=my cab.wav');
    await page.click('#cablist >> text=Built-in cab');
    await page.waitForSelector('#cablist [aria-current=true] >> text=Built-in cab');
    await page.click('#cablist .gone');
    assert.equal(await page.locator('#cablist button').count(), 1);
  },
  async 'rigs switch, save and survive a reload'(page) {
    await page.click('#rigs');
    await page.click('#riglist >> text=Wall of fuzz');
    assert.equal(await kinds(page), 'input gate fuzz tone amp cab room output');
    await pull(page, 'fuzz', 0, -40);
    const gain = await value(page, 'fuzz');
    await page.click('#rigs');
    await page.fill('#newname', 'My <b>fuzz</b>');
    await page.click('text=Save rig');
    await page.reload();
    await page.waitForSelector('.stage');
    assert.equal(await text(page, '#rigname'), 'My <b>fuzz</b>');
    assert.equal(await value(page, 'fuzz'), gain);
    await page.click('#rigs');
    assert.equal(await page.locator('#riglist .gone').count(), 1);
  },
  async 'a damaged save falls back to a working rig'(page) {
    for (const bad of ['{"stages":[{"kind":"nope","p":[1]}]}', '{"stages":4}', 'rubbish', '{"stages":[null]}']) {
      await page.evaluate(v => localStorage.setItem('rig', v), bad);
      await page.reload();
      await page.waitForSelector('.stage');
      assert((await kinds(page)).startsWith('input'), bad);
    }
  },
  async 'an iPhone plays past its silent switch, recovers after a call and keeps pulls to itself'(page) {
    // What Safari has and lacks there.
    await page.addInitScript(() => {
      navigator.audioSession = { type: 'auto' };
      delete AudioContext.prototype.setSinkId;
      const Real = AudioContext;
      window.AudioContext = class extends Real { constructor(o) { super(o); window.context = this; } };
    });
    await page.reload();
    await page.waitForSelector('.stage');
    await page.click('#riff');
    await page.waitForTimeout(500);
    assert.equal(await page.evaluate(() => navigator.audioSession.type), 'playback');
    await page.evaluate(() => context.suspend()); // as a phone call does
    await page.click('#riff');
    await page.waitForFunction(() => context.state === 'running');
    assert.equal(await page.getAttribute('#riff', 'aria-pressed'), 'true');
    await page.click('#out');
    assert.match(await text(page, '#outsay'), /Bluetooth settings/);
    assert.equal(await page.locator('#outfind').isVisible(), false);
    await page.click('#outsheet >> text=Done');
    const kept = x => page.$eval('[data-kind=drive] .col', (node, clientX) => {
      const touches = [new Touch({ identifier: 1, target: node, clientX, clientY: 200 })];
      return !node.dispatchEvent(new TouchEvent('touchstart', { touches, bubbles: true, cancelable: true }));
    }, x);
    assert.deepEqual([await kept(10), await kept(200)], [true, false]);
    await page.click('#guitar');
    await page.waitForSelector('#input[open]');
    assert.equal(await page.evaluate(() => navigator.audioSession.type), 'play-and-record');
  },
  async 'upright phones pull sideways and nothing overflows'(page) {
    await page.setViewportSize({ width: 360, height: 740 });
    await page.waitForTimeout(500); // the stages ease into their new places
    const drive = await value(page, 'drive');
    await pull(page, 'drive', 60, 0);
    assert(await value(page, 'drive') > drive + 5);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 360);
    for (const kind of ['drive', 'amp', 'cab']) {
      await col(page, kind).click();
      await page.waitForTimeout(400);
      assert(await page.$eval('#tools', t => t.scrollWidth <= t.clientWidth), `every ${kind} tool is in reach`);
      await page.click('#tools .done');
    }
    const off = await page.$$eval('header button', all => all.filter(b => b.scrollWidth > b.clientWidth + 1 || b.getBoundingClientRect().right > 360).map(b => b.id));
    assert.deepEqual(off, []);
  },
};

(async () => {
  const browser = await chromium.launch({ args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', '--autoplay-policy=no-user-gesture-required'] });
  let failed = 0;
  const run = async ([name, test]) => {
    const context = await browser.newContext({ viewport: { width: 844, height: 390 } });
    const page = await context.newPage(), errors = [];
    page.on('pageerror', e => errors.push(e.message));
    page.setDefaultTimeout(10_000);
    try {
      await page.addInitScript(listen);
      await page.goto(PAGE);
      await page.waitForSelector('.stage');
      await page.waitForTimeout(300);
      await test(page);
      assert.deepEqual(errors, []);
      console.log(`ok    ${name}`);
    } catch (error) { failed++; console.log(`FAIL  ${name}\n      ${error.message}\n      ${errors}`); }
    await context.close();
  };
  // Two at a time: more would starve the audio thread and spoil the listening.
  const queue = Object.entries(tests).filter(([name]) => name.includes(process.argv[2] ?? ''));
  await Promise.all([0, 1].map(async () => { while (queue.length) await run(queue.shift()); }));
  await browser.close();
  process.exitCode = failed ? 1 : 0;
})();
