// cb1b memory-tidy-card (autonomy/memory-tidy-card/design.md): the Tidied memory card on a bot's Memory tab.
// What is drawn when, the words, the lists, Undo with its confirm and its refusal, Tidy now with its running look
// and its calm "skipped" lines, the off line and the quiet line. The API is faked with impl.md's shapes.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;
process.env.TZ = 'UTC';

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { MemoryTidyCard } from './src/components/MemoryTidyCard';
  export * as t from './src/memoryTidy';
`);
const h = m.React.createElement;
/**
 * Looks again every few ms until `check` gives something, so a busy machine only makes a test slower. Never a fixed
 * wait instead: when it is too short, the test fails for a reason that has nothing to do with the card. Where
 * something must NOT happen, wait for a sign that the step is over, then check.
 */
async function until(check, what, ms = 5000) {
  for (const end = Date.now() + ms; ; await new Promise((r) => setTimeout(r, 5))) {
    const got = check();
    if (got) return got;
    if (Date.now() > end) assert.fail(`waited ${ms / 1000} s and it never came: ${what}`);
  }
}
const NOW = new Date('2026-12-09T09:00:00Z');

const merged = (n) =>
  Array.from({ length: n }, (_, i) => ({
    kept_id: `k${i}`,
    removed_ids: [`r${i}a`],
    text: `Kept note ${i + 1}`,
    before: [
      { id: `k${i}`, text: `Before ${i + 1} a` },
      { id: `r${i}a`, text: `Before ${i + 1} b` },
    ],
  }));
const removed = (n) => Array.from({ length: n }, (_, i) => ({ id: `x${i}`, text: `Gone note ${i + 1}`, why: `Done: reason ${i + 1}` }));
const disagree = [
  { a: { id: 'n1', text: 'The shop opens at 7.', fact_id: 'f1' }, b: { id: 'n2', text: 'The shop opens at 8.', fact_id: 'f2' }, why: 'they name different times', dispute_id: 'd9' },
];
const run = (over = {}) => ({
  id: 'mt_1',
  kwant_id: 'k1',
  trigger: 'night',
  status: 'applied',
  error: null,
  memories_before: 100,
  memories_after: 35,
  changes: { merged: merged(5), removed: removed(4), disagreeing: disagree },
  started_at: '2026-12-09T03:02:00Z',
  finished_at: '2026-12-09T03:04:00Z',
  undone_at: null,
  can_undo: true,
  ...over,
});
const base = (over = {}) => ({ enabled: true, min_memories: 60, memories: 87, running: false, runs: [run()], ...over });

let server;
let calls;
const json = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url);
  const method = init.method ?? 'GET';
  calls.push(`${method} ${u}`);
  if (method === 'GET' && u.endsWith('/memory-tidy')) return server.get();
  if (method === 'POST' && u.endsWith('/memory-tidy/run')) return server.run();
  if (method === 'POST' && u.endsWith('/undo')) return server.undo();
  return json(404, { error: 'not found' });
};
function serve({ get = base(), run: r = () => json(202, { started: true, kwant_id: 'k1' }), undo = () => json(200, { undone: true }) } = {}) {
  calls = [];
  let cur = get;
  server = { get: () => (typeof cur === 'function' ? cur() : json(200, cur)), run: r, undo, set: (s) => (cur = s) };
  return server;
}

function put(props = {}) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const seen = { disputes: [], notes: [], settings: 0 };
  m.flushSync(() =>
    root.render(
      h(m.MemoryTidyCard, {
        kwantId: 'k1',
        kwantName: 'ShopHelper',
        now: NOW,
        notes: [{ id: 'n1', source: 'user' }, { id: 'n2', source: 'agent' }, { id: 'k0', source: 'agent' }],
        onOpenDispute: (id) => seen.disputes.push(id),
        onShowNote: (id) => seen.notes.push(id),
        onOpenSetting: () => seen.settings++,
        ...props,
      }),
    ),
  );
  return { host, seen, done: () => { root.unmount(); host.remove(); } };
}
async function mount(props) {
  const r = put(props);
  await until(() => q(r.host, '[data-memory-tidy]'), 'the card');
  return r;
}
// Never give an element to assert.equal: when it fails, it prints React's whole tree and takes 10 GB. Use assert.ok.
const q = (host, sel) => host.querySelector(sel);
const text = (el) => (el ? el.textContent.replace(/\s+/g, ' ').trim() : null);
const press = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
const click = (el, check, what) => { press(el); return until(check, what); };
const btn = (host, label) => [...host.querySelectorAll('button')].find((b) => text(b).startsWith(label));

test('the words: last night / today / a day, server sentences, a failed run, the note a refusal names', () => {
  const { tidyWhen, whenWords, whenTidy, whenTidyInline, asSentence, failedSummary, failedRow, noteNamedIn, tidyDraw } = m.t;
  const now = new Date('2026-12-09T15:00:00Z');
  assert.equal(whenWords(tidyWhen('2026-12-09T03:04:00Z', now)), 'last night');
  assert.equal(whenWords(tidyWhen('2026-12-08T22:30:00Z', now)), 'last night');
  assert.equal(whenWords(tidyWhen('2026-12-09T10:00:00Z', now)), 'today');
  assert.equal(whenWords(tidyWhen('2026-12-08T10:00:00Z', now)), 'on Dec 8');
  assert.equal(whenTidy(tidyWhen('2026-12-07T03:00:00Z', now)), 'The tidy on Dec 7');
  assert.equal(whenTidyInline(tidyWhen('2026-12-09T03:00:00Z', now)), 'last night’s tidy');
  assert.equal(asSentence('nothing changed in the bot\'s memories since its last tidy'), 'Nothing changed in the bot\'s memories since its last tidy.');
  assert.equal(asSentence('Already a sentence.'), 'Already a sentence.');
  assert.equal(failedSummary("the model's reply wasn't a tidy plan"), "The model's reply wasn't a tidy plan, so nothing changed.");
  assert.equal(failedSummary('it broke. Nothing changed.'), 'It broke. Nothing changed.');
  assert.equal(failedRow('the model timed out'), 'Didn’t run: the model timed out. Nothing changed.');
  const ids = new Set(['m_7']);
  assert.equal(noteNamedIn('the note “Flour” (m_7) changed after the tidy', ids), 'm_7');
  assert.equal(noteNamedIn('the note “Flour” (m_8) changed after the tidy', ids), null);
  assert.equal(tidyDraw(null), 'nothing');
  assert.equal(tidyDraw(base({ runs: [], memories: 40 })), 'nothing', 'too few notes: no card, no line');
  assert.equal(tidyDraw(base({ runs: [], enabled: false })), 'nothing');
  assert.equal(tidyDraw(base({ runs: [] })), 'quiet');
  assert.equal(tidyDraw(base()), 'card');
});

test('closed: title, local time, summary with the warn chip; no holo, no sticker', async () => {
  serve();
  const { host, done } = await mount();
  const card = q(host, '[data-memory-tidy]');
  assert.equal(card.getAttribute('data-memory-tidy'), 'applied');
  assert.equal(card.tagName, 'SECTION');
  assert.equal(text(q(host, 'h3')), 'Tidied 100 notes down to 35 last night');
  assert.equal(card.getAttribute('aria-labelledby'), q(host, 'h3').id);
  assert.equal(text(q(host, 'time')), '3:04 AM');
  assert.equal(text(q(host, '[data-tidy-summary]')), '5 merged, 4 removed 1 for you to decide');
  assert.ok(!q(host, '[data-tidy-body]'), 'closed by default');
  assert.equal(host.querySelectorAll('[class*="holo"], [data-sticker]').length, 0);
  assert.ok(q(host, '[data-px-broom]'), 'the pixel broom mark');
  // Tab order: Show changes, Undo, Tidy now.
  assert.deepEqual([...q(host, '[data-tidy-footer]').querySelectorAll('button')].map(text), ['Show changes', 'Undo', 'Tidy now']);
  done();
});

test('opened: disagree first with its ledger link, merged and removed show 3 then Show all, earlier tidies fold', async () => {
  serve({ get: base({ runs: [run(), run({ id: 'mt_0', status: 'undone', can_undo: false, memories_before: 92, memories_after: 70, finished_at: '2026-12-07T03:02:00Z', undone_at: '2026-12-07T09:12:00Z' }), run({ id: 'mt_f', status: 'failed', error: 'the model timed out', can_undo: false, finished_at: '2026-12-06T03:00:00Z' })] }) });
  const { host, seen, done } = await mount();
  const toggle = q(host, '[data-tidy-toggle]');
  assert.equal(toggle.getAttribute('aria-expanded'), 'false');
  await click(toggle, () => q(host, '[data-tidy-body]'), 'the opened card');
  assert.equal(toggle.getAttribute('aria-expanded'), 'true');
  assert.ok(document.getElementById(toggle.getAttribute('aria-controls')) === q(host, '[data-tidy-body]'));
  const heads = [...host.querySelectorAll('[data-tidy-body] > div > section h4')].map(text);
  assert.deepEqual(heads, ['These disagree, you decide 1', 'Merged 5', 'Removed 4']);
  const d = q(host, '[data-tidy-disagree] li');
  assert.deepEqual([...d.querySelectorAll('p')].map(text), ['You The shop opens at 7.', 'Bot The shop opens at 8.', 'They name different times. Both stay until you pick.']);
  await click(q(host, '[data-tidy-dispute]'), () => seen.disputes.length, 'the call that opens the dispute');
  assert.deepEqual(seen.disputes, ['d9']);
  assert.equal(host.querySelectorAll('[data-tidy-merged] > ul > li').length, 3);
  assert.equal(q(host, '[data-tidy-merged] > ul > li ul').getAttribute('aria-label'), 'Before: 2 notes');
  await click(btn(host, 'Show all 5 merges'), () => !btn(host, 'Show all 5 merges'), 'all merges');
  assert.equal(host.querySelectorAll('[data-tidy-merged] > ul > li').length, 5);
  assert.equal(host.querySelectorAll('[data-tidy-removed] > ul > li').length, 3);
  assert.deepEqual([...q(host, '[data-tidy-removed] li').querySelectorAll('p')].map(text), ['Gone note 1', 'Why: Done: reason 1']);
  await click(btn(host, 'Show all 4 removed'), () => !btn(host, 'Show all 4 removed'), 'all removed notes');
  assert.equal(host.querySelectorAll('[data-tidy-removed] > ul > li').length, 4);
  // Earlier tidies
  const earlier = btn(host, 'Earlier tidies');
  assert.equal(text(earlier), 'Earlier tidies 2');
  await click(earlier, () => q(host, '[data-tidy-run]'), 'the earlier tidies');
  const rows = [...host.querySelectorAll('[data-tidy-run]')].map(text);
  assert.deepEqual(rows, ['Dec 7, 3:02 AM Tidied 92 notes down to 70 Undone Show', 'Dec 6, 3:00 AM Didn’t run: the model timed out. Nothing changed.']);
  await click(q(host, '[data-tidy-run="mt_0"] button'), () => q(host, '[data-tidy-run="mt_0"] [data-tidy-merged]'), 'the older run’s lists');
  assert.ok(q(host, '[data-tidy-run="mt_0"] [data-tidy-merged]'), 'an older run opens its lists in place');
  assert.ok(!q(host, '[data-tidy-run] [data-tidy-undo]'), 'older runs never offer Undo');
  done();
});

test('without the Mission board the ledger link is not drawn', async () => {
  serve();
  const { host, done } = await mount({ onOpenDispute: undefined });
  await click(q(host, '[data-tidy-toggle]'), () => q(host, '[data-tidy-disagree]'), 'the disagreement');
  assert.ok(!q(host, '[data-tidy-dispute]'));
  assert.match(text(q(host, '[data-tidy-disagree]')), /Both stay until you pick\./);
  done();
});

test('Undo: inline confirm with focus on Keep, Esc keeps it, then 200 gives the undone look', async () => {
  const s = serve();
  const { host, done } = await mount();
  const keepHasFocus = () => q(host, '[role="alertdialog"]')?.contains(document.activeElement);
  await click(q(host, '[data-tidy-undo]'), keepHasFocus, 'the confirm, with the focus in it');
  const box = q(host, '[role="alertdialog"]');
  assert.ok(box);
  assert.equal(text(document.getElementById(box.getAttribute('aria-labelledby'))), 'Undo last night’s tidy?');
  assert.equal(text(document.getElementById(box.getAttribute('aria-describedby'))), 'All 100 notes come back as they were before 3:04 AM. Notes added since then stay. The open disagreement closes.');
  assert.equal(document.activeElement && text(document.activeElement), 'Keep the tidy');
  assert.ok(!q(host, '[data-tidy-footer]'), 'the confirm takes the footer’s place');
  box.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await until(() => q(host, '[data-tidy-undo]') && document.activeElement === q(host, '[data-tidy-undo]'), 'the focus back on Undo');
  assert.ok(!q(host, '[role="alertdialog"]'));
  assert.ok(document.activeElement === q(host, '[data-tidy-undo]'), 'focus back on Undo');
  await click(q(host, '[data-tidy-undo]'), keepHasFocus, 'the confirm again');
  s.set(base({ runs: [run({ status: 'undone', can_undo: false, undone_at: '2026-12-09T09:12:00Z' })] }));
  await click(q(host, '[data-tidy-undo-confirm]'), () => q(host, '[data-memory-tidy="undone"]'), 'the undone look');
  await until(() => document.activeElement === q(host, 'h3'), 'the focus on the title');
  assert.ok(calls.includes('POST /api/kwants/k1/memory-tidy/mt_1/undo'));
  assert.equal(q(host, '[data-memory-tidy]').getAttribute('data-memory-tidy'), 'undone');
  assert.equal(text(q(host, 'h3')), 'Tidy undone: all 100 notes are back');
  assert.equal(text(q(host, '[data-tidy-summary]')), 'Undone at 9:12 AM, by you');
  assert.ok(!q(host, '[data-tidy-undo]'));
  assert.ok(q(host, '[data-tidy-now]'), 'Tidy now stays');
  assert.ok(document.activeElement === q(host, 'h3'), 'focus on the title so the new state is read');
  await click(q(host, '[data-tidy-toggle]'), () => q(host, '[data-tidy-body]'), 'the opened card');
  assert.equal(text(q(host, '[data-tidy-body] > p')), 'What it had changed:');
  done();
});

test('Undo refused (409): a calm warn line with the server sentence and Show that note; Undo gone for this visit', async () => {
  serve({ undo: () => json(409, { error: 'the note “The shop opens at 7.” (n1) changed after the tidy, so Undo would overwrite that change. Nothing was restored' }) });
  const { host, seen, done } = await mount();
  await click(q(host, '[data-tidy-undo]'), () => q(host, '[data-tidy-undo-confirm]'), 'the confirm');
  await click(q(host, '[data-tidy-undo-confirm]'), () => q(host, '[data-tidy-calm]'), 'the refusal');
  const line = q(host, '[data-tidy-calm]');
  assert.equal(line.getAttribute('data-tidy-calm'), 'warn');
  assert.equal(line.getAttribute('role'), 'status');
  assert.equal(text(line), 'The note “The shop opens at 7.” (n1) changed after the tidy, so Undo would overwrite that change. Nothing was restored. Show that note');
  assert.ok(!q(host, '[data-tidy-undo]'));
  assert.equal(q(host, '[data-memory-tidy]').getAttribute('data-memory-tidy'), 'applied', 'nothing else changes');
  await click(btn(host, 'Show that note'), () => seen.notes.length, 'the call that shows the note');
  assert.deepEqual(seen.notes, ['n1']);
  done();
});

test('Tidy now: 202 shows the running look, polls, and the new run replaces it', async () => {
  const s = serve({ get: base({ runs: [] }) });
  const { host, done } = await mount();
  assert.equal(q(host, '[data-memory-tidy]').getAttribute('data-memory-tidy'), 'quiet');
  assert.equal(text(q(host, '[data-memory-tidy] p')), 'Each night ShopHelper tidies its 87 notes: it merges repeats and drops finished one-offs. You can undo it.');
  s.set(base({ runs: [], running: true }));
  await click(q(host, '[data-tidy-now]'), () => text(q(host, '[data-tidy-now]')) === 'Tidying…', 'the running look');
  assert.ok(calls.includes('POST /api/kwants/k1/memory-tidy/run'));
  const now = q(host, '[data-tidy-now]');
  assert.equal(text(now), 'Tidying…');
  assert.equal(now.getAttribute('aria-disabled'), 'true');
  assert.equal(text(q(host, '[data-tidy-running]')), 'ShopHelper is tidying its 87 notes. This can take a minute.');
  assert.equal(q(host, '[data-tidy-running]').getAttribute('role'), 'status');
  // Mira fix 2: one message inside the dashed box, the sentence swapped, no second running line under it.
  assert.equal(host.querySelectorAll('[role="status"]').length, 1);
  assert.ok(q(host, '[data-memory-tidy="quiet"] > div [data-tidy-running]'), 'the running sentence sits inside the dashed box');
  assert.equal(text(q(host, '[data-memory-tidy] p')), 'ShopHelper is tidying its 87 notes. This can take a minute.');
  s.set(base({ runs: [run({ trigger: 'now', finished_at: '2026-12-09T08:59:00Z' })] }));
  assert.equal(m.t.POLL_MS, 3000, 'it asks again after 3 s');
  await until(() => q(host, 'h3'), 'the new run, asked for by the card itself', 10_000);
  assert.equal(text(q(host, 'h3')), 'Tidied 100 notes down to 35 today');
  assert.ok(!q(host, '[data-tidy-running]'));
  assert.equal(text(q(host, '[data-tidy-now]')), 'Tidy now');
  done();
});

test('Tidy now while a run is listed: Undo is disabled while it runs', async () => {
  const s = serve();
  const { host, done } = await mount();
  s.set(base({ running: true }));
  await click(q(host, '[data-tidy-now]'), () => text(q(host, '[data-tidy-now]')) === 'Tidying…', 'the running look');
  assert.equal(q(host, '[data-tidy-undo]').getAttribute('aria-disabled'), 'true');
  // Nothing to wait for after a click that does nothing: Show changes, pressed after it, answers after it.
  const toggle = q(host, '[data-tidy-toggle]');
  press(q(host, '[data-tidy-undo]'));
  await click(toggle, () => q(host, '[data-tidy-body]'), 'the opened card');
  await new Promise((r) => setTimeout(r, 30));
  assert.ok(!q(host, '[role="alertdialog"]'), 'a disabled Undo opens nothing');
  done();
});

for (const [skipped, error] of [
  ['nothing_new', "nothing changed in the bot's memories since its last tidy"],
  ['busy', 'the bot is working right now; try again when it is idle'],
  ['too_few', 'the bot has 52 memories; a tidy needs at least 60'],
  ['no_budget', 'the bot has no budget left: the daily stop is reached'],
]) {
  test(`Tidy now refused (${skipped}): the server sentence as a calm info line, no error colour`, async () => {
    serve({ run: () => json(409, { error, skipped }) });
    const { host, done } = await mount();
    await click(q(host, '[data-tidy-now]'), () => q(host, '[data-tidy-calm]'), 'the calm line');
    const line = q(host, '[data-tidy-calm]');
    assert.equal(line.getAttribute('data-tidy-calm'), 'info');
    assert.equal(text(line), error.charAt(0).toUpperCase() + error.slice(1) + '.');
    assert.equal(host.querySelectorAll('[role="alert"], .text-bad').length, 0);
    done();
  });
}

test('Tidy now refused (off): Tidy now hides and the off line links to Settings', async () => {
  serve({ run: () => json(409, { error: 'memory tidy is off in Settings', skipped: 'off' }) });
  const { host, seen, done } = await mount();
  await click(q(host, '[data-tidy-now]'), () => q(host, '[data-tidy-calm]'), 'the off line');
  assert.ok(!q(host, '[data-tidy-now]'));
  assert.equal(text(q(host, '[data-tidy-calm="off"]')), 'Nightly tidying is off for all bots. Turn it on in Settings');
  assert.ok(q(host, '[data-tidy-undo]'), 'Undo of an applied run still works when off');
  await click(btn(host, 'Turn it on in Settings'), () => seen.settings, 'the call that opens Settings');
  assert.equal(seen.settings, 1);
  done();
});

test('a network failure on Tidy now is the calm “Couldn’t start” line', async () => {
  serve({ run: () => { throw new Error('offline'); } });
  const { host, done } = await mount();
  await click(q(host, '[data-tidy-now]'), () => q(host, '[data-tidy-calm]'), 'the calm line');
  assert.equal(text(q(host, '[data-tidy-calm]')), 'Couldn’t start the tidy. Try again in a moment.');
  done();
});

test('a failed run: its own title and summary, no lists, Show earlier tidies only', async () => {
  serve({ get: base({ runs: [run({ status: 'failed', error: "the model's reply wasn't a tidy plan", can_undo: false, changes: {} })] }) });
  const { host, done } = await mount();
  assert.equal(text(q(host, 'h3')), 'Last night’s tidy didn’t run');
  assert.equal(text(q(host, '[data-tidy-summary]')), "The model's reply wasn't a tidy plan, so nothing changed.");
  assert.ok(!q(host, '[data-tidy-toggle]'), 'nothing to open with no earlier tidies');
  assert.ok(!q(host, '[data-tidy-undo]'));
  done();
});

test('draws nothing on 403, on an older server, or below min_memories with no run', async () => {
  // Nothing to wait for either: a second card, asked after the first and with a normal answer, is drawn after it.
  const drawsNothing = async (get) => {
    const s = serve({ get });
    const first = put();
    await until(() => calls.length, 'the first card’s question');
    s.set(base());
    const second = await mount();
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(first.host.innerHTML, '');
    first.done();
    second.done();
  };
  await drawsNothing(() => json(403, { error: 'person_only' }));
  await drawsNothing(() => new Response('<html>', { status: 200 }));
  await drawsNothing(base({ runs: [], memories: 40 }));
});

test('Settings › Bots holds the one switch (global setting), saved as memory_tidy on/off; the card links there', async () => {
  const { readFileSync } = await import('node:fs');
  const settings = readFileSync(new URL('../src/components/SettingsModal.tsx', import.meta.url), 'utf8');
  assert.match(settings, /<SwitchRow\s+id="memory-tidy"\s+label="Bots tidy their memory at night"/);
  assert.match(settings, /hint="Once a night, each bot with many notes merges repeats and drops finished one-offs\. Notes that disagree come to you in the Truth Ledger\. Undo any tidy on the bot’s Memory tab\."/);
  assert.match(settings, /memoryTidy !== null \? \{ memory_tidy: memoryTidy \? 'on' : 'off' \} : \{\}/);
  assert.match(settings, /setMemoryTidy\(data\.memory_tidy === 'on' \? true : data\.memory_tidy === 'off' \? false : null\)/, 'hidden on a server without it');
  const nav = await loadBundled(`export { appSettingsPageForRow } from './src/nav';`);
  assert.equal(nav.appSettingsPageForRow('memory-tidy'), 'bots');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /setSettingsFocusRow\('memory-tidy'\);\s*openAppSettings\(appSettingsPageForRow\('memory-tidy'\)\)/);
  assert.match(app, /showPage\('board'\);\s*scrollToDispute\(id\)/);
});

test('design check fixes: chevron before the toggle label; calm-line links inline on desktop, own row on phone', async () => {
  serve({ run: () => json(409, { error: 'memory tidy is off in Settings', skipped: 'off' }) });
  const { host, done } = await mount();
  const toggle = q(host, '[data-tidy-toggle]');
  assert.equal(toggle.firstElementChild.tagName.toLowerCase(), 'svg', 'chevron comes first');
  assert.equal(text(toggle), 'Show changes');
  await click(q(host, '[data-tidy-now]'), () => btn(host, 'Turn it on in Settings'), 'the link to Settings');
  const link = btn(host, 'Turn it on in Settings');
  const cls = link.className.split(/\s+/);
  for (const c of ['inline', 'min-h-0', 'p-0', 'align-baseline', 'max-sm:flex', 'max-sm:w-fit', 'max-sm:min-h-[44px]', 'max-sm:items-center']) assert.ok(cls.includes(c), c);
  assert.ok(!cls.includes('inline-flex') && !cls.includes('min-h-[28px]'), 'calm links do not grow the line box');
  done();
});

test('a merged item without before does not crash the card (Rigel F4)', async () => {
  const bare = { kept_id: 'k9', removed_ids: ['r9'], text: 'Kept bare' };
  serve({ get: base({ runs: [run({ changes: { merged: [bare], removed: [], disagreeing: [] } })] }) });
  const { host, done } = await mount();
  await click(q(host, '[data-tidy-toggle]'), () => q(host, '[data-tidy-merged]'), 'the merged list');
  assert.equal(text(q(host, '[data-tidy-merged] li p')), 'Kept bare');
  assert.equal(q(host, '[data-tidy-merged] li ul').getAttribute('aria-label'), 'Before: 0 notes');
  done();
});

test('scrollToDispute lands focus on the dispute (Mira fix 4) and keeps the flash', async () => {
  g.CSS ??= { escape: (v) => String(v).replace(/["\\]/g, '\\$&') };
  const el = document.createElement('div');
  el.setAttribute('data-dispute', 'd9');
  el.scrollIntoView = () => {};
  document.body.appendChild(el);
  m.t.scrollToDispute('d9');
  await until(() => document.activeElement === el, 'the focus on the dispute');
  assert.equal(el.getAttribute('tabindex'), '-1');
  assert.ok(document.activeElement === el);
  assert.ok(el.classList.contains('kw-flash'));
  const own = document.createElement('button');
  own.setAttribute('data-dispute', 'd8');
  own.setAttribute('tabindex', '0');
  own.scrollIntoView = () => {};
  document.body.appendChild(own);
  m.t.scrollToDispute('d8');
  await until(() => document.activeElement === own, 'the focus on the second dispute');
  assert.equal(own.getAttribute('tabindex'), '0', 'an existing tabindex is kept');
  assert.ok(document.activeElement === own);
  el.remove();
  own.remove();
});
