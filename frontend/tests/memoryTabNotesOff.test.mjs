// memory-tab-notes-off: a bot with its notes off (memory_mode "off") must not be told it reads, adds to or tidies
// them on its Memory tab. These render the real bot editor on that tab; the routes are faked to the server's shapes.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'SubmitEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
if (g.window.HTMLMediaElement) g.window.HTMLMediaElement.prototype.play = () => Promise.resolve();
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { NewAgentModal } from './src/components/NewAgentModal';
`);
const settle = (ms = 40) => new Promise((r) => setTimeout(r, ms));
const text = (el) => (el ? el.textContent.replace(/\s+/g, ' ').trim() : null);

const run = (over = {}) => ({
  id: 'mt_1', kwant_id: 'k1', trigger: 'night', status: 'applied', error: null, memories_before: 100, memories_after: 35,
  changes: { merged: [], removed: [{ id: 'x1', text: 'Gone note', why: 'done' }], disagreeing: [] },
  started_at: '2026-12-09T03:02:00Z', finished_at: '2026-12-09T03:04:00Z', undone_at: null, can_undo: true, ...over,
});
const tidy = (over = {}) => ({ enabled: true, min_memories: 60, memories: 72, running: false, runs: [], ...over });
const note = (i) => ({ id: `m${i}`, text: `Note ${i}`, source: 'agent', pinned: false, created_at: '2026-12-01T09:00:00Z', updated_at: '2026-12-01T09:00:00Z' });

let state;
let calls;
let notes;
// Unmounts after each test, also a failed one: two editors at once would share ids and timers.
let unmount = null;
afterEach(() => unmount?.());
const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url);
  calls.push(`${init.method ?? 'GET'} ${u}`);
  if (u.endsWith('/memory-tidy')) return json(state);
  if (u.endsWith('/undo')) {
    state = { ...state, runs: [run({ status: 'undone', can_undo: false, undone_at: '2026-12-09T08:00:00Z' })] };
    return json({ undone: true });
  }
  if (u.endsWith('/memories')) return json(notes);
  if (u.includes('/mcp-servers')) return json({ server_ids: [] });
  if (u.startsWith('/api/capabilities')) return json({ flight_school: false });
  return json([]);
};

/** The bot editor on its Memory tab. `extra` is what the server sent for the bot beside the usual fields. */
async function open(extra, tidyState = tidy(), list = [note(1), note(2)]) {
  unmount?.();
  state = tidyState;
  notes = list;
  calls = [];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  unmount = () => {
    root.unmount();
    host.remove();
    unmount = null;
  };
  const initial = { id: 'k1', name: 'Nora', title: '', persona_prompt: 'Say hi', soul: '', avatar_sprite: 'architect', preferred_model: 'auto', ...extra };
  root.render(m.React.createElement(m.NewAgentModal, { isOpen: true, onClose: () => {}, onSubmit: () => {}, initial, kwantId: 'k1', initialTab: 'memory' }));
  // The notes and the tidy are asked for together: once the list is drawn, one more pause settles the card.
  for (let i = 0; i < 200 && !host.querySelector(list.length ? '#memory-list' : '#agent-panel-memory p.text-center'); i++) await settle(10);
  await settle();
  const panel = () => host.querySelector('#agent-panel-memory');
  const $ = (sel) => host.querySelector(sel);
  const click = async (el) => {
    el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await settle();
  };
  // has: compares as a boolean, because a failed assert on a DOM node prints the whole tree.
  return { host, panel, $, has: (sel) => !!$(sel), click, intro: () => text(panel().querySelector('p')) };
}

const OFF_INTRO = 'Notes are off for Nora, so it can’t see or add to these. You can still edit them. Turn Notes on in Profile, under More options.';
const ON_INTRO =
  'Nora reads these at the start of every turn and can add to them itself. Pinned notes always load first; when the list gets long, the newest of the rest are shown and Nora can search the others.';
const OFF = { memory_mode: 'off' };
const EMPTY = tidy({ memories: 0 });
const RULE = { ...note(1), text: 'Never post on Sundays', suggest_pin: true };

test('notes off: the intro says so, no "Each night" row, no Tidy now, and the notes stay editable', async () => {
  const v = await open(OFF);
  assert.equal(v.intro(), OFF_INTRO);
  assert.equal(v.has('[data-memory-tidy]'), false, 'no quiet row');
  assert.doesNotMatch(text(v.panel()), /Each night|start of every turn/);
  assert.equal(v.has('[data-tidy-now]'), false);
  assert.equal(v.host.querySelectorAll('#memory-list > li').length, 2, 'the notes are still listed');
  assert.equal(v.$('#memory-new').disabled, false, 'a person can still add one');
});

test('notes off: a past tidy keeps its result and a working Undo, without Tidy now', async () => {
  const v = await open(OFF, tidy({ runs: [run()] }));
  assert.equal(v.intro(), OFF_INTRO);
  assert.equal(v.$('[data-memory-tidy]').getAttribute('data-memory-tidy'), 'applied');
  assert.match(text(v.$('[data-memory-tidy] h3')), /^Tidied 100 notes down to 35/);
  assert.deepEqual([...v.$('[data-tidy-footer]').querySelectorAll('button')].map(text), ['Show changes', 'Undo']);
  await v.click(v.$('[data-tidy-undo]'));
  await v.click(v.$('[data-tidy-undo-confirm]'));
  assert.ok(calls.includes('POST /api/kwants/k1/memory-tidy/mt_1/undo'), 'Undo reaches the server');
  assert.equal(v.$('[data-memory-tidy]').getAttribute('data-memory-tidy'), 'undone');
  assert.equal(v.has('[data-tidy-now]'), false);
});

test('notes off: a failed tidy with nothing to show or undo leaves no empty footer bar', async () => {
  const v = await open(OFF, tidy({ runs: [run({ status: 'failed', error: 'the model timed out', can_undo: false, changes: {} })] }));
  assert.equal(v.$('[data-memory-tidy]').getAttribute('data-memory-tidy'), 'failed');
  assert.equal(v.has('[data-tidy-footer]'), false);
});

test('notes off while a first tidy runs: it says it is running, with no button', async () => {
  const v = await open(OFF, tidy({ running: true }));
  assert.equal(text(v.$('[data-tidy-running]')), 'Nora is tidying its 72 notes. This can take a minute.');
  assert.equal(v.has('[data-tidy-now]'), false);
});

test('notes off, nothing remembered: it does not say to ask the bot', async () => {
  const v = await open(OFF, EMPTY, []);
  assert.equal(text(v.$('#agent-panel-memory p.text-center')), 'Nothing remembered yet. Add something above.');
});

test('notes off: no "Keep this always?" box, but the note keeps its Pin button, and nothing is dismissed', async () => {
  const v = await open(OFF, tidy(), [RULE, note(2)]);
  assert.equal(v.has('[data-pin-hint]'), false);
  assert.doesNotMatch(text(v.panel()), /Keep this always|reads pinned notes/);
  assert.equal(v.has('[data-memory-id="m1"] button[aria-label="Pin memory"]'), true);
  assert.deepEqual(calls.filter((c) => !c.startsWith('GET ')), [], 'the suggestion is still there when notes go back on');
});

test('notes off, after Undo: the footer has no empty button row', async () => {
  const v = await open(OFF, tidy({ runs: [run({ status: 'undone', can_undo: false, undone_at: '2026-12-09T08:00:00Z' })] }));
  const footer = v.$('[data-tidy-footer]');
  assert.deepEqual([...footer.querySelectorAll('button')].map(text), ['Show changes']);
  assert.equal([...footer.children].filter((el) => !el.childNodes.length && !el.classList.contains('empty:hidden')).length, 0);
});

test('the saved setting counts: flipping the switch without saving changes nothing on the Memory tab', async () => {
  const v = await open({ memory_mode: 'on' });
  await v.click(v.$('#agent-tab-profile'));
  await v.click(v.$('#agent-memory-mode'));
  assert.equal(v.$('#agent-memory-mode').getAttribute('aria-checked'), 'false', 'flipped, not saved');
  await v.click(v.$('#agent-tab-memory'));
  assert.equal(v.intro(), ON_INTRO);
  assert.equal(v.has('[data-tidy-now]'), true);
});

for (const [name, extra] of [['missing', {}], ['null', { memory_mode: null }], ['"on"', { memory_mode: 'on' }]]) {
  test(`notes on (${name}): the tab is as before`, async () => {
    let v = await open(extra);
    assert.equal(v.intro(), ON_INTRO);
    assert.match(text(v.$('[data-memory-tidy="quiet"]')), /^Each night Nora tidies its 72 notes: it merges repeats and drops finished one-offs\. You can undo it\.\s?Tidy now$/);
    v = await open(extra, tidy({ runs: [run()] }));
    assert.deepEqual([...v.$('[data-tidy-footer]').querySelectorAll('button')].map(text), ['Show changes', 'Undo', 'Tidy now']);
    v = await open(extra, tidy({ runs: [run({ status: 'failed', error: 'the model timed out', can_undo: false, changes: {} })] }));
    assert.deepEqual([...v.$('[data-tidy-footer]').querySelectorAll('button')].map(text), ['Tidy now']);
    v = await open(extra, EMPTY, []);
    assert.equal(text(v.$('#agent-panel-memory p.text-center')), 'Nothing remembered yet. Add something above, or ask Nora to remember it.');
    v = await open(extra, tidy(), [RULE, note(2)]);
    assert.match(text(v.$('[data-memory-id="m1"] [data-pin-hint]')), /^Keep this always\?.*Nora reads pinned notes every turn, even in a long list\.$/);
  });
}
