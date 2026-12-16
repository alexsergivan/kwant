// live-steps-keep-open (autonomy/live-steps-keep-open/brief.md): the live steps row stays open, and keeps focus, until
// the person closes it. Opened while the bot works, it stays open when the live row changes form (the steps card of a
// turn that waited on the person, then the working scene once words start) and when the reply lands (the saved
// reply's row opens too). Focus moves to the landed row's toggle only when the live toggle had it.
import assert from 'node:assert/strict';
import test, { after, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
let phoneNow = false;
g.window.matchMedia = (q) => ({ matches: /max-width/.test(q) ? phoneNow : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.fetch = dom.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};

const m = await loadBundled(`
  export { ChatView } from './src/components/ChatView';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
beforeEach(() => { for (const d of mounted) d(); phoneNow = false; });
const act = async (fn) => { m.flushSync(fn); await new Promise((r) => setTimeout(r, 0)); };

const bot = { id: 'wren', name: 'Wren', title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' };
const T0 = '2026-12-16T00:00:00Z';
const step = (id, status = 'running', kind = 'tool') => ({ id, kind, status, title: id === 'a' ? 'Run a command' : 'Read the notes', started_at: T0 });
const ask = { id: 'u1', sender_role: 'user', sender_id: 'me', text: 'Check the build', created_at: T0 };
const reply = (steps) => ({
  id: 'r1', sender_role: 'kwant', sender_id: 'wren', text: 'The build passes.', created_at: T0,
  meta: JSON.stringify({ activity: { steps: steps.map((s) => ({ ...s, status: 'ok' })) } }),
});
const live = (steps, turnId = 't1') => ({ turnId, steps, thinking: {} });
const props = (over) =>
  new Proxy(
    { title: 'Wren', subtitle: '', messages: [ask], pendingApprovals: [], isStreaming: true, kwants: [bot], teams: [], canRun: true, streamingSpeakerName: 'Wren', ...over },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );

async function chat(over) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(h(m.ChatView, props(over))));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, show: (o) => act(() => root.render(h(m.ChatView, props(o)))) };
}
/** Tap a toggle the way a keyboard or a finger does: it has focus, then it is pressed. */
const tap = async (btn) => { await act(() => { btn.focus(); btn.click(); }); };
/** The live toggle in either form: the working scene's "Steps n", or the steps card's row. */
const liveToggle = (host) => host.querySelector('[data-scene-steps]') ?? host.querySelector('section[aria-label="What the bot is doing"] button[aria-expanded]');
const liveOpen = (host) => {
  const scene = host.querySelector('[data-scene-steps-list]');
  if (scene) return !scene.hidden;
  return liveToggle(host)?.getAttribute('aria-expanded') === 'true';
};
/** The landed reply's steps row; on main it sits inside Details, so it is only there once Details is open. */
const savedToggle = (host) => host.querySelector('[data-message-id="r1"] [data-steps-summary]')?.closest('button') ?? null;
/** The landed reply's Details toggle (its first toggle on the name line). */
const detailsToggle = (host) => host.querySelector('[data-message-id="r1"] [data-reply-time]')?.parentElement.querySelector('button[aria-expanded]') ?? null;

const working = [step('a', 'ok'), step('b')];
/** True when `el` exists and has focus (a yes/no, so a failure prints a line, not the whole page). */
const isFocused = (el) => !!el && document.activeElement === el;

test('phone: open the steps of a turn that waited on you, then words start: the scene\'s steps are still open', async () => {
  phoneNow = true;
  const waiting = [step('a', 'waiting', 'approval')];
  const { host, show } = await chat({ liveActivity: live(waiting) });
  const card = host.querySelector('[data-steps-compact] button[aria-expanded]');
  assert.ok(card, 'the compact steps row while the turn waits on the person');
  await tap(card);
  assert.equal(card.getAttribute('aria-expanded'), 'true');
  await show({ liveActivity: live([step('a', 'ok', 'approval'), step('b')]), streamingText: 'The build' });
  assert.ok(host.querySelector('[data-scene-steps]'), 'words started: the working scene shows');
  assert.equal(liveOpen(host), true, 'the list the person opened is still open');
  assert.ok(isFocused(host.querySelector('[data-scene-steps]')), 'and its toggle keeps focus');
});

test('phone and desktop: the scene opened before words start stays open once they start', async () => {
  for (const phone of [true, false]) {
    phoneNow = phone;
    const { host, show } = await chat({ liveActivity: live(working) });
    await tap(liveToggle(host));
    await show({ liveActivity: live(working), streamingText: 'The build' });
    assert.equal(liveOpen(host), true, phone ? 'phone' : 'desktop');
    for (const d of [...mounted]) d();
  }
});

for (const phone of [false, true]) {
  const where = phone ? 'phone' : 'desktop';
  test(`${where}: open the live row with its toggle focused, the reply lands: the saved row is open and has focus`, async () => {
    phoneNow = phone;
    const { host, show } = await chat({ liveActivity: live(working) });
    await tap(liveToggle(host));
    await show({ liveActivity: live(working), streamingText: 'The build passes.' });
    await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
    const saved = savedToggle(host);
    assert.equal(detailsToggle(host)?.getAttribute('aria-expanded'), 'true', 'Details lands open');
    assert.ok(saved, 'with the steps row in it');
    assert.equal(saved.getAttribute('aria-expanded'), 'true', 'and that lands open too');
    assert.ok(isFocused(saved), 'focus is on its toggle, not the page');
  });

  test(`${where}: the reply arrives a moment before the live row goes: still open, focus still handed over`, async () => {
    phoneNow = phone;
    const { host, show } = await chat({ liveActivity: live(working) });
    await tap(liveToggle(host));
    await show({ liveActivity: live(working), streamingText: 'The build passes.', messages: [ask, reply(working)] });
    await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
    const saved = savedToggle(host);
    assert.equal(saved?.getAttribute('aria-expanded'), 'true');
    assert.ok(isFocused(saved));
  });
}

test('not focused: open the live row, focus moves elsewhere, the reply lands: it opens and focus stays where it was', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await tap(liveToggle(host));
  const elsewhere = document.createElement('button');
  document.body.append(elsewhere);
  elsewhere.focus();
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  assert.equal(savedToggle(host)?.getAttribute('aria-expanded'), 'true', 'opened, as the person left it');
  assert.ok(isFocused(elsewhere), 'focus is never taken');
  elsewhere.remove();
});

test('closed live row: the reply lands closed, as today; a focused closed toggle still hands focus over', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  const t = liveToggle(host);
  await tap(t);
  await tap(t); // opened and closed again
  assert.equal(liveOpen(host), false);
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  assert.equal(detailsToggle(host)?.getAttribute('aria-expanded'), 'false', 'Details lands closed');
  assert.equal(savedToggle(host), null, 'so the steps row is folded away, as today');
  assert.ok(isFocused(detailsToggle(host)), 'the keyboard user keeps their place: Details, where the steps are');
});

test('never opened, never focused: lands closed and focus is not moved', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  assert.equal(detailsToggle(host)?.getAttribute('aria-expanded'), 'false');
  assert.equal(savedToggle(host), null);
  assert.ok(!host.contains(document.activeElement), 'focus is not moved into the chat');
});

test('the next turn starts closed after an opened one landed', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await tap(liveToggle(host));
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  const ask2 = { ...ask, id: 'u2', text: 'And the tests?' };
  await show({ liveActivity: live([step('c')], 't2'), messages: [ask, reply(working), ask2] });
  assert.equal(liveOpen(host), false, 'a new turn: its steps start closed');
  assert.equal(savedToggle(host)?.getAttribute('aria-expanded'), 'true', 'the landed reply keeps what the person opened');
});

// Round 2 (qa.md, Rigel's ADV cases): the landed reply is the working bot's reply below the turn's start, latched once.
const detailsOf = (host, id) => host.querySelector(`[data-message-id="${id}"] [data-reply-time]`)?.parentElement.querySelector('button[aria-expanded]') ?? null;
const old = (id, who = 'wren') => ({ ...reply(working), id, sender_id: who, created_at: '2026-12-01T00:00:00Z' });
const oldAsk = { ...ask, id: 'o1', created_at: '2026-12-01T00:00:00Z' };

test('ADV-A: after an opened turn landed, older history that loads in above stays closed', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await tap(liveToggle(host));
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  assert.equal(detailsOf(host, 'r1')?.getAttribute('aria-expanded'), 'true');
  await show({ isStreaming: false, liveActivity: null, messages: [oldAsk, old('o2'), ask, reply(working)] });
  assert.equal(detailsOf(host, 'o2')?.getAttribute('aria-expanded'), 'false', 'older reply stays closed');
  assert.equal(detailsOf(host, 'r1')?.getAttribute('aria-expanded'), 'true', 'landed reply unchanged');
});

test('ADV-A2: older history loads in while the opened turn is live; the real reply is the one that opens', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await tap(liveToggle(host));
  await show({ liveActivity: live(working), messages: [oldAsk, old('o2'), ask] });
  await show({ isStreaming: false, liveActivity: null, messages: [oldAsk, old('o2'), ask, reply(working)] });
  assert.equal(detailsOf(host, 'o2')?.getAttribute('aria-expanded'), 'false', 'older reply stays closed');
  assert.equal(detailsOf(host, 'r1')?.getAttribute('aria-expanded'), 'true', 'landed reply opens');
});

test('ADV-B: another bot\'s reply with steps lands during the turn; only the working bot\'s reply opens', async () => {
  const { host, show } = await chat({ liveActivity: live(working), kwants: [bot, { ...bot, id: 'ada', name: 'Ada' }] });
  await tap(liveToggle(host));
  await show({ liveActivity: live(working), messages: [ask, old('x1', 'ada')] });
  assert.equal(detailsOf(host, 'x1')?.getAttribute('aria-expanded'), 'false', 'the other bot\'s reply stays closed');
  await show({ isStreaming: false, liveActivity: null, messages: [ask, old('x1', 'ada'), reply(working)] });
  assert.equal(detailsOf(host, 'x1')?.getAttribute('aria-expanded'), 'false', 'the other bot\'s reply stays closed');
  assert.equal(detailsOf(host, 'r1')?.getAttribute('aria-expanded'), 'true', 'the working bot\'s reply opens');
});

test('ADV-C: the turn ends with no reply while the toggle had focus; a reply that lands later neither opens nor takes focus', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await tap(liveToggle(host));
  await show({ isStreaming: false, liveActivity: null, messages: [ask] });
  assert.ok(document.activeElement === document.body || document.activeElement === null, 'focus fell to the page');
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  assert.equal(detailsToggle(host)?.getAttribute('aria-expanded'), 'false', 'a later reply lands closed');
  assert.ok(document.activeElement !== detailsToggle(host), 'focus is not moved to it');
  assert.ok(document.activeElement === document.body || document.activeElement === null);
});

test('the live row goes first and the reply lands while the chat still streams: it still opens and takes focus', async () => {
  const { host, show } = await chat({ liveActivity: live(working) });
  await tap(liveToggle(host));
  await show({ isStreaming: true, liveActivity: null, messages: [ask] });
  await show({ isStreaming: false, liveActivity: null, messages: [ask, reply(working)] });
  assert.equal(detailsToggle(host)?.getAttribute('aria-expanded'), 'true');
  assert.ok(isFocused(savedToggle(host)), 'focus is on the landed steps row');
});
