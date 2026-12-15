// pa12 P1: the frame page's static half (autonomy/pocket-apps/pa12/P1/brief.md). The guest CSP in the fake server is
// guest.rs's own (G2: frame-src 'self', object-src 'none', worker-src 'self'); the view keeps L5's numeric version and
// P1's `custom`/`by`/`from`; the frame is handed only the pocket/1 keys; the frame's attributes are exactly the three;
// the fake app document is versions.rs's (same prelude, same hashes). The browser half is guest/e2e/made-frame.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { createHash } from 'node:crypto';
import { JSDOM } from 'jsdom';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';
import { CSP } from '../guest/fake/views.mjs';
import { appDocument, serveApp, PRELUDE, HELLO, HELLO_WITHIN } from '../guest/fake/made-app.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/p/made-custom' });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'SVGElement', 'MessageEvent']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
const m = await loadBundled(`
  export { madeFrom } from './guest/src/made/view';
  export { stateFor, messageSize, FRAME_ATTRS, AppFrame, MAX_MESSAGE, MAX_PER_SECOND, LOAD_MS, phoneStrip, screenStrip, stoppedPanel, failedPanel, updatedLine } from './guest/src/made/frame';
  export { RETRY_SECS } from './guest/src/made/app';
`);
const rs = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), 'utf8');

test('G2: the fake server serves guest.rs CSP, which names frames, objects and workers', () => {
  const rust = rs('src/pocket/guest.rs').match(/pub const CSP: &str =\s*"([^"]+)";/)[1];
  assert.equal(CSP, rust);
  const parts = CSP.split('; ');
  for (const d of ["frame-src 'self'", "object-src 'none'", "worker-src 'self'", "frame-ancestors 'none'", "default-src 'self'"]) assert.ok(parts.includes(d), d);
});

test('view: L5 numeric version, custom surfaces, by and from', () => {
  const env = (app) => ({ api: 'pocket/1', version: 1, viewer: 'guest', pocket: { kit: 'made' }, view: { title: 'T', blocks: [], app } });
  const v = m.madeFrom(env({ version: 3, custom: ['phone', 'screen', 'remote', 7], by: 'Oleks', from: 'file' })).view;
  assert.equal(v.version, '3');
  assert.deepEqual(v.custom, ['phone', 'screen']);
  assert.equal(v.by, 'Oleks');
  assert.equal(v.from, 'file');
  const w = m.madeFrom(env({ version: 0, custom: 'phone', from: 'evil' })).view;
  assert.equal(w.version, '');
  assert.deepEqual(w.custom, []);
  assert.equal(w.by, null);
  assert.equal(w.from, 'bot');
});

test('bridge: the frame gets only type/api/version/viewer/pocket/me/view', () => {
  const s = m.stateFor({ api: 'pocket/1', version: 2, viewer: 'guest', pocket: {}, me: { id: 'g1' }, view: {}, notices: ['x'], key: 'secret', type: 'other' });
  assert.deepEqual(Object.keys(s).sort(), ['api', 'me', 'pocket', 'type', 'version', 'view', 'viewer']);
  assert.equal(s.type, 'state');
  assert.equal(m.stateFor(null), null);
  assert.equal(m.stateFor([1]), null);
  assert.deepEqual(m.FRAME_ATTRS, { sandbox: 'allow-scripts', allow: '', referrerpolicy: 'no-referrer' });
  assert.equal(m.MAX_MESSAGE, 4096);
  assert.equal(m.MAX_PER_SECOND, 10);
});

test('bridge: message size is bounded before any stringify (P1/qa.md F1)', () => {
  const ok = { type: 'act', name: 'vote', body: { collection: 'picks', values: { pick: 's2' } } };
  assert.equal(m.messageSize(ok), JSON.stringify(ok).length);
  const t0 = Date.now();
  assert.equal(m.messageSize({ type: 'act', body: { a: new Array(2 ** 26) } }), Infinity, 'sparse huge array');
  assert.ok(Date.now() - t0 < 100, 'refused without walking it');
  assert.equal(m.messageSize({ a: [1, , 3] }), Infinity, 'holes');
  assert.equal(m.messageSize({ a: new ArrayBuffer(8) }), Infinity, 'ArrayBuffer');
  assert.equal(m.messageSize({ a: new Map() }), Infinity, 'Map');
  assert.equal(m.messageSize({ a: new Date(0) }), Infinity, 'Date');
  assert.equal(m.messageSize({ a: NaN }), Infinity, 'NaN');
  assert.equal(m.messageSize({ a: 'x'.repeat(5000) }), Infinity, 'long string');
  let deep = {};
  for (let i = 0; i < 10; i++) deep = { d: deep };
  assert.equal(m.messageSize(deep), Infinity, 'deeper than 8');
  assert.equal(m.messageSize({ a: Array.from({ length: 1001 }, () => 0) }), Infinity, 'over 1000 items');
  const cyc = {};
  cyc.self = cyc;
  assert.equal(m.messageSize(cyc), Infinity, 'cycle');
  assert.equal(m.messageSize({ a: 1n }), Infinity, 'BigInt');
});

test('frame: built with exactly the three attributes, src set last; destroy removes it', () => {
  const f = new m.AppFrame('/p/c/app/3/phone', 'phone', 'Book swap', { act: async () => null, stopped: () => {}, opened: () => {}, failed: () => {} });
  const names = [...f.el.attributes].map((a) => a.name);
  assert.deepEqual(names, ['sandbox', 'allow', 'referrerpolicy', 'title', 'class', 'src']);
  assert.ok(!f.el.getAttribute('sandbox').includes('same-origin'));
  document.body.append(f.el);
  f.destroy();
  assert.equal(f.el.isConnected, false);
  assert.equal(f.alive, false);
});

test('words: the strip, the stopped panel and the update line', () => {
  assert.equal(m.phoneStrip('Oleks', 'bot').textContent, "Made by Oleks's bot.Never type a password here.");
  assert.equal(m.phoneStrip(null, 'bot').textContent, "Made by the host's bot.Never type a password here.");
  assert.equal(m.phoneStrip('Oleks', 'file').textContent, 'From an app file Oleks added.Never type a password here.');
  assert.equal(m.screenStrip('Oleks', 'bot').textContent, "Made by Oleks's bot");
  assert.equal(m.phoneStrip('<b>x</b>', 'bot').querySelectorAll('b b').length, 0, 'a name is text');
  const s = m.stoppedPanel('Oleks');
  assert.equal(s.getAttribute('role'), 'alert');
  assert.equal(s.textContent, "This app stopped: it tried something it isn't allowed to.kwant closed it. Nothing else on this page changed.");
  assert.equal(m.stoppedPanel(null).textContent, s.textContent, 'the same sentence with or without a host name');
  assert.equal(m.updatedLine(null), "The host's bot updated this app.");
});

test('fake app document: versions.rs prelude and hash-only policy; only for an iframe and the live version', () => {
  const { doc, csp } = appDocument('phone');
  const sha = createHash('sha256').update(PRELUDE, 'utf8').digest('base64');
  assert.ok(doc.includes(`<script>${PRELUDE}</script>`));
  assert.ok(csp.startsWith('sandbox allow-scripts;'));
  assert.ok(csp.includes(`'sha256-${sha}'`));
  assert.ok(!/unsafe|\*/.test(csp));
  const box = { appLive: { version: 3, custom: ['phone'] } };
  assert.ok(serveApp(box, '3', 'phone', 'iframe', 'same-origin'));
  assert.equal(serveApp(box, '3', 'phone', 'iframe', 'cross-site'), null, 'a navigation the frame started (S1)');
  assert.equal(serveApp(box, '3', 'phone', 'iframe'), null);
  assert.equal(serveApp(box, '3', 'phone', 'document', 'same-origin'), null);
  assert.equal(serveApp(box, '2', 'phone', 'iframe', 'same-origin'), null);
  assert.equal(serveApp(box, '3', 'screen', 'iframe', 'same-origin'), null);
  assert.equal(serveApp(box, '03', 'phone', 'iframe', 'same-origin'), null);
});

// made-frame-guards (pa12 should-fix #7, #12, #15 and IM8 note 3).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A frame in the page, its hooks' calls, and a way to post as the frame's window. */
function rig(opts = {}) {
  const calls = { act: [], stopped: [], opened: 0, failed: 0 };
  const f = new m.AppFrame('/p/c/app/3/phone', 'phone', 'Book swap', {
    act: async (name) => (calls.act.push(name), null),
    stopped: (what) => calls.stopped.push(what),
    opened: () => calls.opened++,
    failed: () => calls.failed++,
  }, { loadMs: 40, ...opts });
  document.body.append(f.el);
  const from = (data, source = f.el.contentWindow) => window.dispatchEvent(new MessageEvent('message', { data, origin: 'null', source }));
  return { f, calls, from };
}
const act = { type: 'act', name: 'vote', body: {} };

test('guard: one hello opens the frame; a second hello is a new document and ends it before its act', async () => {
  const { f, calls, from } = rig();
  from({ type: 'hello' });
  assert.equal(calls.opened, 1);
  from(act);
  assert.deepEqual(calls.act, ['vote'], 'the first document acts');
  from({ type: 'hello' });
  from(act);
  assert.deepEqual(calls.stopped, ['navigate']);
  assert.deepEqual(calls.act, ['vote'], 'nothing from the second document');
  assert.equal(f.alive, false);
  await sleep(60);
  assert.equal(calls.failed, 0, 'a stopped frame never also fails');
});

test('guard: nothing is taken before the hello, and a hello after anything else ends the frame', () => {
  const { f, calls, from } = rig();
  from(act);
  assert.deepEqual(calls.act, [], 'an act before the hello is dropped');
  from({ type: 'hello' });
  assert.deepEqual(calls.stopped, ['navigate']);
  assert.equal(calls.opened, 0);
  f.destroy();
});

test('guard: a hello from another window counts for nothing', () => {
  const { f, calls, from } = rig();
  from({ type: 'hello' }, window);
  from({ type: 'hello' });
  assert.equal(calls.opened, 1);
  assert.deepEqual(calls.stopped, []);
  f.destroy();
});

test('guard: a version from before the hello opens on load and acts without one; a hello after its act ends it', () => {
  const { f, calls, from } = rig({ noHello: true });
  f.el.dispatchEvent(new Event('load'));
  assert.equal(calls.opened, 1);
  from(act);
  assert.deepEqual(calls.act, ['vote']);
  from({ type: 'hello' });
  assert.deepEqual(calls.stopped, ['navigate'], 'a document with the new prelude after an old one is a navigation');
});

test('load failure: no hello in time is "failed", the frame is gone; a load alone (an error page) does not count', async () => {
  const { f, calls } = rig();
  f.el.dispatchEvent(new Event('load'));
  assert.equal(calls.opened, 0, 'an error page loads too');
  await sleep(80);
  assert.equal(calls.failed, 1);
  assert.equal(f.alive, false);
  assert.equal(f.el.isConnected, false);
  const ok = rig();
  ok.from({ type: 'hello' });
  await sleep(80);
  assert.equal(ok.calls.failed, 0);
  ok.f.destroy();
  const old = rig({ noHello: true });
  await sleep(80);
  assert.equal(old.calls.failed, 1, 'from before the hello: fails only when not even load came');
});

test('load failure: the panel words, its role and the button; the back-off', () => {
  assert.equal(m.LOAD_MS, 8000);
  assert.deepEqual([...m.RETRY_SECS], [2, 5, 15]);
  let taps = 0;
  const p = m.failedPanel(5, () => taps++);
  assert.equal(p.getAttribute('role'), 'alert');
  assert.equal(p.textContent, "Couldn't load the app.Trying again in 5 s.Try now");
  const b = p.querySelector('button');
  assert.equal(b.getAttribute('type'), 'button');
  b.click();
  assert.equal(taps, 1);
  assert.equal(m.failedPanel(null, () => {}).textContent, "Couldn't load the app.Check your signal and try again. If it still won't open, tell the host.Try again", 'after the last automatic try');
  assert.equal(p.querySelector('svg').getAttribute('aria-hidden'), 'true');
});

test('view: no_hello is read only when true', () => {
  const env = (app) => ({ api: 'pocket/1', version: 1, viewer: 'guest', pocket: { kit: 'made' }, view: { title: 'T', blocks: [], app } });
  assert.equal(m.madeFrom(env({ version: 3, custom: ['phone'], no_hello: true })).view.noHello, true);
  assert.equal(m.madeFrom(env({ version: 3, custom: ['phone'] })).view.noHello, false);
  assert.equal(m.madeFrom(env({ version: 3, custom: ['phone'], no_hello: 'yes' })).view.noHello, false);
});

test('fake app document: the prelude ends with the hello; an old one has none', () => {
  assert.ok(PRELUDE.endsWith(`${HELLO}})();`));
  assert.equal(HELLO, 'P.postMessage({type:"hello"},"*")');
  const now = appDocument('phone').doc;
  const old = appDocument('phone', undefined, { old: true }).doc;
  assert.ok(HELLO_WITHIN >= 4096, `${HELLO_WITHIN}`);
  assert.ok(now.indexOf(HELLO) > 0 && now.indexOf(HELLO) + HELLO.length <= HELLO_WITHIN, 'in the head the server looks at');
  assert.ok(!old.includes(HELLO));
});
