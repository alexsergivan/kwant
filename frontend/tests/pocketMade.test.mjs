// pa12 P3: the made-app part of the card (results/PocketMade.tsx) and My kits (PocketKits.tsx). Words come from
// Mira's pa12/style-guide.md section 6; the routes from Lin's L5 (app/versions, app/rollback) and L8 (#1542: app/check,
// app/live, /api/pocket-kits). Checked is the one holo and only while a bot-made version is Live; an imported app
// takes two taps (Check it, then Share) and never calls app/live before its version passed; an import refusal is the
// server's sentence as is.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'File', 'Blob', 'FileList']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { Pocket, validPocket } from './src/components/results/Pocket';
  export { madeView, versionLabel, reasonOf, liveLine, savedToast, MadeSection, useMadeApp, CHECKING_LINE, IMPORTED_LINE, TRY_LINE } from './src/components/results/PocketMade';
  export { MyKits, nearCap } from './src/components/PocketKits';
  export { appVersions, kitApi, KIT_TOO_BIG } from './src/pocketApi';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const realFetch = g.fetch;
const mounted = new Set();
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  g.fetch = realFetch;
});

const at = (n) => `2026-12-02T1${n}:00:00Z`;
const V = (version, state, extra = {}) => ({ version, state, report: null, made_by: 'b0b', created_at: at(version), ...extra });
const list = (...versions) => ({ live: versions.find((v) => v.state === 'live')?.version ?? null, versions });

// The six moments Mira's table names, as the server's versions list says them.
const LIVE = list(V(3, 'live', { checked_at: '2026-12-02T14:05:00Z' }), V(2, 'retired'), V(1, 'failed', { report: 'the vote button did nothing on 2 phones' }));
const CHECKING = list(V(2, 'checking'), V(1, 'failed', { report: 'x' }));
const NEW_CHECKING = list(V(3, 'checking'), V(2, 'live'), V(1, 'retired'));
const NEW_FAILED = list(V(3, 'failed', { report: 'the vote button did nothing on 2 phones.' }), V(2, 'live'), V(1, 'retired'));
const ROLLED = list(V(3, 'failed', { report: 'Rolled back by the person.' }), V(2, 'live'), V(1, 'retired'));
const IMP_DRAFT = list(V(1, 'draft', { made_by: 'kit:imported' }));
const IMP_CHECKING = list(V(1, 'checking', { made_by: 'kit:imported' }));
const IMP_PASSED = list(V(1, 'passed', { made_by: 'kit:imported' }));
const IMP_LIVE = list(V(1, 'live', { made_by: 'kit:imported' }));
const now = new Date('2026-12-02T15:00:00Z');
const view = (a, extra = {}) => m.madeView(m.appVersions({ ...a, ...extra }), now);
const texts = (v) => v.rows.map((r) => r.text);

test('each state row says the style guide words', () => {
  const live = view(LIVE);
  assert.deepEqual(live.chips, ['live']);
  assert.deepEqual(texts(live), ['Live: version 3 · checked 2:05 PM']);

  const checking = view(CHECKING);
  assert.deepEqual(checking.chips, ['checking']);
  assert.deepEqual(texts(checking), ['Checking version 2: 30 pretend players and 3 phones try every step.']);

  assert.deepEqual(texts(view(NEW_CHECKING)), ['Live: version 2 · checked', 'Version 3 is being checked. Guests stay on version 2 until it passes.']);
  assert.equal(view(NEW_CHECKING).rows[1].tone, 'info');

  const failed = view(NEW_FAILED);
  assert.deepEqual(failed.chips, ['live']);
  assert.equal(texts(failed)[1], "Version 3 didn't pass, so guests stay on version 2. The vote button did nothing on 2 phones.");
  assert.equal(failed.rows[1].tone, 'warn');
  assert.equal(failed.rows[1].see, 3, 'See what failed');

  const rolled = view(ROLLED);
  assert.deepEqual(rolled.chips, ['rolled_back']);
  assert.deepEqual(texts(rolled), ['Rolled back to version 2. Guests moved to it on their next screen. Version 3 is kept in Versions.']);

  const stopped = view(LIVE, { stopped: { phones: 4, what: 'it tried to open a web page' } });
  assert.equal(texts(stopped).at(-1), "Stopped on 4 phones: it tried something it isn't allowed to (it tried to open a web page). Roll back, or ask your bot to fix it.");
  assert.equal(stopped.rows.at(-1).rollBack, true);
  assert.deepEqual(stopped.chips, ['live'], 'a warn row, no chip change');

  const imp = view(IMP_DRAFT);
  assert.deepEqual(imp.chips, ['imported']);
  // The Imported line follows the version's state: never "checked" before the check ran (Mira must-fix 2).
  assert.deepEqual(texts(imp), ["Someone else made this. kwant checks it like new code first. It isn't live until you share it."]);
  assert.deepEqual(texts(view(IMP_CHECKING)), [m.IMPORTED_LINE.pending, m.CHECKING_LINE(1)]);
  assert.deepEqual(texts(view(IMP_PASSED)), ["Someone else made this. kwant checked it like new code, and it passed. It isn't live until you share it."]);
  assert.equal(texts(view(list(V(1, 'failed', { made_by: 'kit:imported', report: 'The vote button never answered.' }))))[0], "Someone else made this. kwant checked it like new code. It isn't live until you share it.");
  assert.deepEqual(view(IMP_LIVE).chips, ['live', 'imported']);
});

test('Versions rows and {reason} as one plain sentence', () => {
  assert.deepEqual(m.appVersions(LIVE).versions.map(m.versionLabel), ['Version 3 · live · checked', 'Version 2 · checked', "Version 1 · didn't pass"]);
  assert.equal(m.versionLabel(ROLLED.versions[0]), 'Version 3 · rolled back');
  assert.equal(m.reasonOf('the vote button did nothing on 2 phones'), 'The vote button did nothing on 2 phones.');
  assert.equal(m.reasonOf("TypeError: x is undefined\n    at vote (app.js:3)"), "The check didn't say why.", 'never a stack');
  assert.equal(m.reasonOf('it hung.\nmore detail'), 'It hung.');
  assert.equal(m.reasonOf(null), "The check didn't say why.");
});

test('the Checked holo only while a bot-made version is Live', () => {
  assert.equal(view(LIVE).checked, true);
  assert.equal(view(NEW_CHECKING).checked, true, 'still Live on version 2');
  assert.equal(view(NEW_FAILED).checked, true, 'guests stay on a version that passed');
  for (const [name, a] of Object.entries({ CHECKING, ROLLED, IMP_DRAFT, IMP_PASSED, IMP_LIVE })) assert.equal(view(a).checked, false, name);
  assert.equal(view(LIVE, { stopped: { phones: 1, what: 'x' } }).checked, false, 'stopped is never holo');
});

test('a broken versions answer is refused, not half drawn', () => {
  assert.throws(() => m.appVersions({ versions: [{ version: 1, state: 'shipped', created_at: at(1) }] }));
  assert.throws(() => m.appVersions({ versions: [{ version: 0, state: 'live', created_at: at(1) }] }));
  assert.throws(() => m.appVersions({ live: 'x', versions: [] }));
  assert.throws(() => m.appVersions(null));
});

// ---- rendered ----

function box(routes) {
  const calls = [];
  g.fetch = async (url, init = {}) => {
    const method = init.method ?? 'GET';
    const body = typeof init.body === 'string' ? init.body : null;
    calls.push([method, String(url), body]);
    const json = (b, status = 200) => new Response(status === 204 ? null : JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
    for (const [match, answer] of routes) {
      if (`${method} ${url}`.startsWith(match)) {
        const a = typeof answer === 'function' ? answer(body) : answer;
        return json(a.body, a.status ?? 200);
      }
    }
    return json({ error: 'nope', message: `No route ${method} ${url}` }, 404);
  };
  return calls;
}

async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  const v = { host, root, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const click = async (el) => {
  assert.ok(el, 'button exists');
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const act = (v, name) => v.host.querySelector(`[data-action="${name}"]`);

const Section = ({ code, joinUrl }) => {
  const app = m.useMadeApp(code, true);
  return h(m.MadeSection, { code, app, joinUrl, now });
};

test('Live: the sticker, Try as a player in a new tab with noopener, and no frame', async () => {
  box([['GET /api/pockets/mk7app/app/versions', { body: LIVE }]]);
  const opened = [];
  window.open = (...a) => (opened.push(a), null);
  const v = await mount(h(Section, { code: 'mk7app', joinUrl: 'http://192.168.1.20:7480/p/mk7app' }));
  assert.match(v.host.textContent, /Live: version 3 · checked 2:05 PM/);
  assert.equal(v.host.querySelectorAll('.kw-sticker, [class*="kw-sticker"]').length > 0, true, 'Checked sticker');
  assert.match(v.host.textContent, /Checked/);
  assert.match(v.host.textContent, new RegExp(m.TRY_LINE.replace(/[.:]/g, '\\$&')));
  assert.equal(m.TRY_LINE, 'See it as guests do: opens the guest page in a new tab. You join like any guest.', 'no "pretend player" until the box has one');
  assert.equal([...v.host.querySelectorAll('[data-made-row] .whitespace-nowrap')].map((x) => x.textContent).join(), 'checked 2:05 PM', '"PM" never wraps alone');
  await click(act(v, 'try-as-player'));
  assert.deepEqual(opened, [['http://192.168.1.20:7480/p/mk7app', '_blank', 'noopener,noreferrer']]);
  assert.equal(v.host.querySelector('iframe'), null);
});

test('Roll back sends {from: the live version}, then shows what the box says; 409 shows its sentence', async () => {
  const calls = box([
    ['GET /api/pockets/mk7app/app/versions', { body: LIVE }],
    ['POST /api/pockets/mk7app/app/rollback', { body: list(V(3, 'failed', { report: 'Rolled back by the person.' }), V(2, 'live'), V(1, 'failed', { report: 'x' })) }],
  ]);
  const v = await mount(h(Section, { code: 'mk7app', joinUrl: null }));
  await click(act(v, 'versions'));
  assert.deepEqual([...v.host.querySelectorAll('[data-version] p:first-child')].map((p) => p.textContent), ['Version 3 · live · checked', 'Version 2 · checked', "Version 1 · didn't pass"]);
  assert.match(v.host.querySelector('[data-versions]').textContent, /The vote button did nothing on 2 phones\./);
  await click(act(v, 'roll-back'));
  const rb = calls.find((c) => c[0] === 'POST');
  assert.equal(rb[1], '/api/pockets/mk7app/app/rollback');
  assert.deepEqual(JSON.parse(rb[2]), { from: 3 });
  assert.match(v.host.textContent, /Rolled back to version 2\. Guests moved to it on their next screen\. Version 3 is kept in Versions\./);
  assert.equal(v.host.textContent.includes('Checked') && !!v.host.querySelector('[class*="kw-sticker"]'), false, 'the sticker leaves once not Live');

  const w = box([
    ['GET /api/pockets/mk7app/app/versions', { body: LIVE }],
    ['POST /api/pockets/mk7app/app/rollback', { status: 409, body: { error: 'live_changed', message: 'The live version has changed since: look at the list again.' } }],
  ]);
  const v2 = await mount(h(Section, { code: 'mk7app', joinUrl: null }));
  await click(act(v2, 'versions'));
  await click(act(v2, 'roll-back'));
  assert.equal(v2.host.querySelector('[data-made-msg="error"]').textContent, 'The live version has changed since: look at the list again.');
  assert.ok(w.length >= 2);
});

test('Imported: Check it, then Share; app/live is never called before the version passed', async () => {
  let state = IMP_DRAFT;
  const calls = box([
    ['GET /api/pockets/kit0001/app/versions', () => ({ body: state })],
    ['POST /api/pockets/kit0001/app/check', (b) => (assert.deepEqual(JSON.parse(b), { version: 1 }), (state = IMP_CHECKING), { status: 202, body: IMP_CHECKING })],
    ['POST /api/pockets/kit0001/app/live', (b) => (assert.deepEqual(JSON.parse(b), { version: 1 }), (state = IMP_LIVE), { body: IMP_LIVE })],
  ]);
  const v = await mount(h(Section, { code: 'kit0001', joinUrl: null }));
  assert.match(v.host.textContent, /Someone else made this\. kwant checks it like new code first\. It isn't live until you share it\./);
  assert.doesNotMatch(v.host.textContent, /checked it/, 'nothing says checked before the check ran');
  assert.equal(act(v, 'share'), null, 'no Share on a draft');
  await click(act(v, 'check'));
  assert.match(v.host.textContent, /Checking version 1: 30 pretend players and 3 phones try every step\./);
  assert.equal(act(v, 'share'), null, 'no Share while checking');
  assert.equal(act(v, 'check'), null);
  assert.equal(calls.some((c) => c[1].endsWith('/app/live')), false);
  // The check passes on the box; the card's next read shows Share.
  state = IMP_PASSED;
  v.root.render(h(Section, { code: 'kit0001', joinUrl: null, key: 'again' }));
  await settle();
  assert.match(v.host.textContent, /kwant checked it like new code, and it passed\./);
  assert.equal(calls.some((c) => c[1].endsWith('/app/live')), false, 'still not live on its own');
  await click(act(v, 'share'));
  assert.equal(calls.filter((c) => c[1].endsWith('/app/live')).length, 1);
  assert.match(v.host.textContent, /Live: version 1/);
  assert.equal(v.host.querySelector('[class*="kw-sticker"]'), null, 'imported is never holo');
});

test('Save as my kit: the toast with the kit title, and a 409 sentence as is', async () => {
  const kit = { id: 'a'.repeat(32), title: 'Book swap', version: 3, source: 'mine', created_at: at(3) };
  const calls = box([
    ['GET /api/pockets/mk7app/app/versions', { body: LIVE }],
    ['POST /api/pocket-kits', { status: 201, body: kit }],
  ]);
  const v = await mount(h(Section, { code: 'mk7app', joinUrl: null }));
  await click(act(v, 'save-kit'));
  assert.deepEqual(JSON.parse(calls.find((c) => c[0] === 'POST')[2]), { code: 'mk7app' });
  assert.equal(v.host.querySelector('[data-made-msg="ok"]').textContent, 'Saved to My kits as "Book swap".');
  box([
    ['GET /api/pockets/mk7app/app/versions', { body: LIVE }],
    ['POST /api/pocket-kits', { status: 409, body: { error: 'too_many_kits', message: 'You have 50 saved kits, the most kwant keeps: delete one to save another.' } }],
  ]);
  await click(act(v, 'save-kit'));
  assert.equal(v.host.querySelector('[data-made-msg="error"]').textContent, 'You have 50 saved kits, the most kwant keeps: delete one to save another.');
});

test('the card: a made pocket gets the made chips and rows; other kits never read app/versions', async () => {
  const calls = box([['GET /api/pockets/mk7app/app/versions', { body: NEW_FAILED }], ['GET /api/pockets/mk7app', { body: { pocket: { code: 'mk7app', kit: 'made', title: 'Book swap', state: 'live' }, summary: null, removed: 0 } }]]);
  const block = m.validPocket({ id: 'p', type: 'pocket', source: { kind: 'slot' }, provenance: { kind: 'reply_text' }, code: 'mk7app', kit: 'made', name: 'Book swap', state: 'live' });
  assert.ok(block);
  const v = await mount(h(m.Pocket, { block, ask: () => {} }));
  assert.ok(v.host.querySelector('[data-made]'));
  assert.ok(v.host.querySelector('[data-made-chips] [data-chip="live"]'));
  assert.match(v.host.textContent, /Version 3 didn't pass, so guests stay on version 2\. The vote button did nothing on 2 phones\./);
  assert.ok(calls.some((c) => c[1] === '/api/pockets/mk7app/app/versions'));
  // Mira must-fix 1: a made app's card never uses the quiz's words, its End included.
  assert.match(v.host.textContent, /This box stays awake until you end it\./);
  assert.doesNotMatch(v.host.textContent, /quiz/i, 'a made card says nothing about a quiz');
  assert.equal(act(v, 'end').textContent.trim(), 'End it');
  await click(act(v, 'end'));
  const confirm = v.host.querySelector('[data-confirm="end"]');
  assert.equal(confirm.getAttribute('aria-label'), 'End Book swap?');
  assert.equal(confirm.querySelector('p').textContent, "End Book swap? The link closes now, and guests can't open the app any more.");
  assert.deepEqual([...confirm.querySelectorAll('button')].map((x) => x.textContent.trim()), ['End it', 'Keep going']);
  assert.doesNotMatch(v.host.textContent, /quiz|winners|scores/i);

  const quiz = box([['GET /api/pockets/fq7k2m', { body: { pocket: { code: 'fq7k2m', kit: 'quiz', title: 'Q', state: 'live' }, summary: null, removed: 0 } }]]);
  const qb = m.validPocket({ id: 'q', type: 'pocket', source: { kind: 'slot' }, provenance: { kind: 'reply_text' }, code: 'fq7k2m', kit: 'quiz', name: 'Quiz', state: 'live' });
  const q = await mount(h(m.Pocket, { block: qb, ask: () => {} }));
  assert.equal(q.host.querySelector('[data-made]'), null);
  assert.match(q.host.textContent, /until the quiz ends/, 'the quiz keeps its own words');
  assert.equal(act(q, 'end').textContent.trim(), 'End quiz');
  assert.equal(quiz.some((c) => c[1].includes('/app/')), false);
});

test('an Ended made card: no quiz actions, no Live row or sticker, Versions and Save stay; the quiz Ended card is unchanged (Rigel M1)', async () => {
  box([['GET /api/pockets/mk7app/app/versions', { body: LIVE }], ['GET /api/pockets/mk7app', { body: { pocket: { code: 'mk7app', kit: 'made', title: 'Book swap', state: 'ended' }, summary: null, removed: 0 } }]]);
  const block = m.validPocket({ id: 'p', type: 'pocket', source: { kind: 'slot' }, provenance: { kind: 'reply_text' }, code: 'mk7app', kit: 'made', name: 'Book swap', state: 'ended' });
  const v = await mount(h(m.Pocket, { block, ask: () => {} }));
  const text = v.host.textContent;
  for (const w of [/results/i, /Run it again/, /Keep the results/, /Live:/, /quiz/i, /Names and answers/]) assert.doesNotMatch(text, w);
  assert.match(text, /The link is closed, and guests can't open the app any more\./);
  assert.equal(v.host.querySelector('[class*="kw-sticker"]'), null, 'nothing is live, so no Checked holo');
  for (const a of ['results', 'again', 'try-as-player', 'roll-back', 'check', 'share']) assert.equal(act(v, a), null, a);
  assert.ok(act(v, 'versions'));
  assert.ok(act(v, 'save-kit'));
  await click(act(v, 'versions'));
  assert.equal(act(v, 'roll-back'), null, 'no Roll back in Versions once ended');

  box([['GET /api/pockets/fq7k2m', { body: { pocket: { code: 'fq7k2m', kit: 'quiz', title: 'Q', state: 'ended' }, summary: null, removed: 0 } }]]);
  const qb = m.validPocket({ id: 'q', type: 'pocket', source: { kind: 'slot' }, provenance: { kind: 'reply_text' }, code: 'fq7k2m', kit: 'quiz', name: 'Quiz', state: 'ended' });
  const q = await mount(h(m.Pocket, { block: qb, ask: () => {} }));
  assert.ok(act(q, 'results'));
  assert.ok(act(q, 'again'));
  assert.match(q.host.textContent, /Keep the results/);
  assert.match(q.host.textContent, /Names and answers are deleted 7 days after the quiz\./);
});

// ---- My kits ----

const KITS = {
  kits: [
    { id: 'b'.repeat(32), title: 'Pub quiz night', version: 1, source: 'imported', created_at: '2026-12-01T10:00:00Z' },
    { id: 'c'.repeat(32), title: 'Book swap', version: 3, source: 'mine', created_at: '2026-11-30T10:00:00Z' },
  ],
  max: 50,
};

async function pickFile(v, text, name = 'kit.json') {
  const input = v.host.querySelector('[data-kit-file]');
  const f = new File([text], name, { type: 'application/json' });
  if (typeof f.text !== 'function') f.text = async () => text; // JSDOM's File has no text(); every browser has
  Object.defineProperty(input, 'files', { value: [f], configurable: true });
  input.dispatchEvent(new window.Event('change', { bubbles: true }));
  await settle();
}

test('My kits: the list with the Imported chip, Download link, and Make a pocket opens its card as a draft', async () => {
  const calls = box([
    ['GET /api/pocket-kits', { body: KITS }],
    ['POST /api/pocket-kits/' + 'b'.repeat(32) + '/pocket', { status: 201, body: { pocket: { code: 'kit0001', kit: 'made', title: 'Pub quiz night', state: 'live', imported: true }, host_key: 'hk', version: 1 } }],
    ['GET /api/pockets/kit0001/app/versions', { body: IMP_DRAFT }],
  ]);
  const v = await mount(h(m.MyKits, {}));
  const rows = [...v.host.querySelectorAll('[data-kit-id]')];
  assert.equal(rows.length, 2);
  assert.ok(rows[0].querySelector('[data-chip="imported"]'));
  assert.equal(rows[1].querySelector('[data-chip="imported"]'), null);
  assert.match(rows[0].textContent, /Version 1 · Dec 1, 2026/);
  assert.equal(rows[0].querySelector('[data-action="download"]').getAttribute('href'), `/api/pocket-kits/${'b'.repeat(32)}/file`);
  assert.equal(v.host.querySelector('[data-kit-cap]'), null, 'not near the cap');
  await click(rows[0].querySelector('[data-action="make-pocket"]'));
  const card = v.host.querySelector('[data-made-card="kit0001"]');
  assert.ok(card);
  assert.match(card.textContent, /Someone else made this/);
  assert.ok(card.querySelector('[data-action="check"]'));
  assert.equal(calls.some((c) => c[1].endsWith('/app/live')), false);
  assert.equal(m.nearCap(41, 50), '41 of 50 kits');
  assert.equal(m.nearCap(39, 50), null);
});

test('Import: the 512 KB check before upload, and the server refusal sentence as is', async () => {
  const sentence = 'It used its own colour; use kwant\'s colour names.';
  const calls = box([
    ['GET /api/pocket-kits', { body: { kits: [], max: 50 } }],
    ['POST /api/pocket-kits/import', { status: 400, body: { error: 'lint_refused', message: sentence } }],
  ]);
  const v = await mount(h(m.MyKits, {}));
  assert.ok(v.host.querySelector('[data-kits-empty]'));
  await pickFile(v, 'x'.repeat(512 * 1024 + 1));
  assert.equal(v.host.querySelector('[data-kits-msg="error"]').textContent, 'A kit file can be at most 512 KB.');
  assert.equal(calls.some((c) => c[1].endsWith('/import')), false, 'nothing uploaded');
  const file = JSON.stringify({ format: 'made-kit/1', spec: {}, screens: {} });
  await pickFile(v, file);
  const up = calls.find((c) => c[1].endsWith('/import'));
  assert.equal(up[2], file, 'the file as is');
  assert.equal(v.host.querySelector('[data-kits-msg="error"]').textContent, sentence);
});

test('Delete: Undo first, then the DELETE after the window', async () => {
  const calls = box([['GET /api/pocket-kits', { body: KITS }], ['DELETE /api/pocket-kits/', { status: 204, body: null }]]);
  const v = await mount(h(m.MyKits, {}));
  await click(v.host.querySelector('[data-kit-id] [data-action="delete-kit"]'));
  assert.match(v.host.textContent, /Deleted "Pub quiz night"\. Pockets made from it keep their copy\./);
  assert.equal(calls.some((c) => c[0] === 'DELETE'), false, 'nothing sent in the Undo window');
  await click([...v.host.querySelectorAll('[data-undo] button')][0]);
  assert.equal(v.host.querySelectorAll('[data-kit-id]').length, 2);
});
