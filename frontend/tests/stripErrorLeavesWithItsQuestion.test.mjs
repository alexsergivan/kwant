// The "needs you" strip keeps what a press did with its own question: stepping to another one takes no error, "Sent"
// or spinner along, and an answer that comes late goes to the question it belongs to.
// Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'getComputedStyle']) {
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.window.matchMedia = (q) => ({ matches: q.includes('prefers-reduced-motion'), media: q, addEventListener() {}, removeEventListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
`);
const h = m.React.createElement;

const WAIT = 60_000; // The hold after a send. Its timer is fired by hand (`endWait`), so no test waits for it.
const item = (id, kwant_name, over = {}) => ({ kind: 'stopped', id, kwant_id: kwant_name.toLowerCase(), kwant_name, title: `${kwant_name} stopped.`, summary: `${kwant_name} stopped.`,
  status: 'open', timestamp: '2026-12-27T08:00:00Z', message_id: `m-${id}`, retry: null, link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_name.toLowerCase() }, ...over });
const ann = item('w1', 'Ann');
const ben = item('w2', 'Ben');
const RUN_AGAIN = { kind: 'routine_run', status: 'error', routine_id: 'r1' };

const settle = async () => { for (let i = 0; i < 8; i += 1) await new Promise((r) => setImmediate(r)); };
/** A promise the test ends itself. */
const held = () => { let ok, no; const p = new Promise((a, b) => { ok = a; no = b; }); return { p, ok, no }; };

/** The strip on screen with Ann's and Ben's question; `calls` lists every press that went out. */
function strip(t, props = {}, asks = [ann, ben]) {
  const waits = [];
  const real = window.setTimeout;
  window.setTimeout = (fn, ms, ...rest) => (ms === WAIT ? waits.push({ fn, on: true }) + 1e6 : real(fn, ms, ...rest));
  const realClear = window.clearTimeout;
  window.clearTimeout = (id) => (id > 1e6 ? void (waits[id - 1e6 - 1].on = false) : realClear(id));
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  t.after(() => { root.unmount(); host.remove(); window.setTimeout = real; window.clearTimeout = realClear; });
  const calls = [];
  const { onAction, onDismiss, ...other } = props;
  const all = {
    sentWaitMs: WAIT, ...other,
    onAction: async (it, a) => { calls.push(`${a}:${it.id}`); return onAction?.(it, a); },
    onDismiss: async (it) => { calls.push(`handled:${it.id}`); return onDismiss?.(it); },
  };
  const draw = async (list) => { m.flushSync(() => root.render(h(m.NeedsYouStrip, { ...all, asks: list }))); await settle(); };
  m.flushSync(() => root.render(h(m.NeedsYouStrip, { ...all, asks })));
  let turns = 0;
  const q = (s) => host.querySelector(s);
  const press = async (s) => { m.flushSync(() => q(s).click()); await settle(); };
  return {
    q, draw, calls,
    /** The phone is turned past 768 px: the app draws the chat anew, in one go. */
    turn: async () => { m.flushSync(() => root.render(h(m.NeedsYouStrip, { key: turns += 1, ...all, asks }))); await settle(); },
    /** Out of the chat, and in again. */
    leave: async () => { m.flushSync(() => root.render(null)); await settle(); m.flushSync(() => root.render(h(m.NeedsYouStrip, { ...all, asks }))); await settle(); },
    next: () => press('[aria-label="Next ask"]'),
    back: () => press('[aria-label="Previous ask"]'),
    retry: () => press('[data-strip-action]'),
    handled: () => press('[data-strip-dismiss]'),
    on: () => q('[data-needs-you-strip]').getAttribute('data-needs-you-strip'),
    state: () => q('[data-needs-you-strip]').getAttribute('data-strip-state'),
    error: () => q('[data-strip-error]')?.textContent ?? null,
    hint: () => q('[data-strip-hint]').textContent,
    live: () => q('[data-needs-you-live]').textContent,
    /** The waits after a send that are still running are over. */
    endWait: async () => { for (const w of waits.splice(0, waits.length, ...waits.map((x) => ({ ...x, on: false })))) if (w.on) w.fn(); await settle(); },
  };
}
/** The question on screen shows nothing of another one, and both its buttons can be pressed. */
const clean = (s, id) => {
  assert.equal(s.on(), id);
  assert.equal(s.state(), 'idle');
  assert.equal(s.error(), null);
  assert.doesNotMatch(s.hint(), /Sent\.|Started\.|already running|isn’t in this chat/);
  for (const b of ['[data-strip-dismiss]', '[data-strip-action]']) assert.equal(s.q(b).disabled, false, b);
};
const fails = async () => { throw new Error('database is locked'); };

test('turning the phone keeps the question on screen and its error', async (t) => {
  const s = strip(t, { hereKey: 'd:ann', onDismiss: () => Promise.reject(new Error('HTTP 500')) });
  await s.next();
  await s.handled();
  const said = s.error();
  assert.ok(said);
  for (let i = 0; i < 2; i += 1) {
    await s.turn();
    assert.deepEqual([s.on(), s.error()], ['w2', said]);
  }
  await s.back();
  assert.equal(s.error(), null);
});

test('turning the phone during a press leaves no button that waits forever', async (t) => {
  const press = held();
  const s = strip(t, { hereKey: 'd:ann', onDismiss: () => press.p });
  await s.next();
  await s.handled();
  assert.equal(s.state(), 'clearing');
  await s.turn();
  assert.deepEqual([s.on(), s.state(), s.q('[data-strip-dismiss]').disabled], ['w2', 'idle', false]);
  press.ok();
  await settle();
});

test('guard: leaving the chat and coming back starts at its first question, without the error', async (t) => {
  const s = strip(t, { hereKey: 'd:ann', onDismiss: () => Promise.reject(new Error('HTTP 500')) });
  await s.next();
  await s.handled();
  assert.ok(s.error());
  await s.leave();
  assert.deepEqual([s.on(), s.error()], ['w1', null]);
});

test('Mark handled fails, then a step: the error stays behind, and stepping back finds the question ready to try again', async (t) => {
  const s = strip(t, { onDismiss: fails });
  await s.handled();
  assert.match(s.error(), /Couldn’t mark it handled/);
  await s.next();
  clean(s, 'w2');
  await s.back();
  clean(s, 'w1');
  await s.handled();
  assert.deepEqual(s.calls, ['handled:w1', 'handled:w1']);
  assert.match(s.error(), /Couldn’t mark it handled/);
});

test('Retry fails, then a step: the error stays behind', async (t) => {
  const s = strip(t, { onAction: fails });
  await s.retry();
  assert.match(s.error(), /Couldn’t retry/);
  await s.next();
  clean(s, 'w2');
  await s.back();
  clean(s, 'w1');
});

test('“Sent” stays behind too', async (t) => {
  const s = strip(t);
  await s.retry();
  await s.endWait();
  assert.equal(s.hint(), 'Sent. This clears once Ann answers.');
  // It is true until Ann's question closes, so it is there again after every step back.
  for (let i = 0; i < 2; i += 1) {
    await s.next();
    clean(s, 'w2');
    await s.back();
    assert.equal(s.on(), 'w1');
    assert.equal(s.hint(), 'Sent. This clears once Ann answers.');
    assert.equal(s.q('[data-strip-action]').disabled, false);
  }
});

test('“Sent” comes back without the error of a later press', async (t) => {
  const s = strip(t, { onDismiss: fails });
  await s.retry();
  await s.endWait();
  await s.handled();
  assert.match(s.error(), /Couldn’t mark it handled/);
  await s.next();
  clean(s, 'w2');
  await s.back();
  assert.equal(s.error(), null);
  assert.equal(s.hint(), 'Sent. This clears once Ann answers.');
});

test('guard: a question that closes takes its “Sent” along', async (t) => {
  const s = strip(t);
  await s.retry();
  await s.endWait();
  await s.next();
  await s.draw([ben]);
  await s.draw([ann, ben]);
  await s.back();
  clean(s, 'w1');
});

test('so do “already running”, a missing card and a refused Mark handled', async (t) => {
  const runs = strip(t, { onAction: async () => 'skipped' }, [item('w1', 'Ann', RUN_AGAIN), ben]);
  await runs.retry();
  assert.match(runs.hint(), /already running/);
  await runs.next();
  clean(runs, 'w2');

  const lost = strip(t, { onShow: (_, o) => !!o?.quiet }, [item('w1', 'Ann', { kind: 'question' }), ben]);
  await lost.retry();
  assert.equal(lost.q('[data-strip-action]').textContent, 'Open in Inbox');
  await lost.next();
  clean(lost, 'w2');
  assert.equal(lost.q('[data-strip-action]').textContent, 'Retry');

  const refused = strip(t, { onDismiss: async () => ({ use: 'answer' }) });
  await refused.handled();
  assert.ok(!refused.q('[data-strip-dismiss]'));
  await refused.next();
  clean(refused, 'w2');
});

test('Mark handled fails after the step: the error waits at its own question and shows there once', async (t) => {
  const h1 = held();
  const s = strip(t, { onDismiss: () => h1.p });
  await s.handled();
  await s.next();
  clean(s, 'w2');
  h1.no(new Error('database is locked'));
  await settle();
  clean(s, 'w2');
  await s.back();
  assert.match(s.error(), /Couldn’t mark it handled/);
  assert.equal(s.q('[data-strip-dismiss]').disabled, false);
  await s.next();
  await s.back();
  clean(s, 'w1');
});

test('Retry fails after the step: the same', async (t) => {
  const h1 = held();
  const s = strip(t, { onAction: () => h1.p });
  await s.retry();
  await s.next();
  clean(s, 'w2');
  h1.no(new Error('database is locked'));
  await settle();
  clean(s, 'w2');
  await s.back();
  assert.match(s.error(), /Couldn’t retry/);
  assert.equal(s.q('[data-strip-action]').disabled, false);
});

test('away and back while Mark handled runs: still busy, nothing goes out twice, and it comes free at the end', async (t) => {
  const h1 = held();
  const s = strip(t, { onDismiss: (it) => (it.id === 'w1' ? h1.p : undefined) });
  await s.handled();
  await s.next();
  clean(s, 'w2');
  await s.back();
  assert.equal(s.state(), 'clearing');
  assert.equal(s.q('[data-strip-dismiss]').disabled, true);
  await s.handled();
  await s.retry();
  assert.deepEqual(s.calls, ['handled:w1']);
  h1.ok();
  await settle();
  clean(s, 'w1');
});

test('away and back while Retry runs, then while it waits for the answer: still busy, sent once, then free', async (t) => {
  const h1 = held();
  const s = strip(t, { onAction: () => h1.p });
  const busy = async () => {
    await s.next();
    clean(s, 'w2');
    await s.back();
    assert.equal(s.state(), 'busy');
    await s.retry();
    assert.deepEqual(s.calls, ['retry:w1']);
  };
  await s.retry();
  await busy();
  h1.ok();
  await settle();
  await busy();
  await s.endWait();
  assert.equal(s.q('[data-strip-action]').disabled, false);
  assert.equal(s.hint(), 'Sent. This clears once Ann answers.');
});

test('each question has its own locks: the end of one press never frees or marks the other', async (t) => {
  const one = held(), two = held();
  const s = strip(t, { onDismiss: (it) => (it.id === 'w1' ? one.p : two.p) });
  await s.handled();
  await s.next();
  await s.handled();
  assert.deepEqual(s.calls, ['handled:w1', 'handled:w2']);
  one.ok();
  await settle();
  assert.equal(s.on(), 'w2');
  assert.equal(s.state(), 'clearing');
  await s.handled();
  assert.deepEqual(s.calls, ['handled:w1', 'handled:w2']);
  await s.draw([ben]);
  assert.equal(s.live(), 'Marked handled.');
  two.no(new Error('database is locked'));
  await settle();
  assert.match(s.error(), /Couldn’t mark it handled/);
});

test('the 5 seconds after a Retry end on another question: that one doesn’t change', async (t) => {
  const two = held();
  const s = strip(t, { onAction: (it) => (it.id === 'w2' ? two.p : undefined) });
  await s.retry();
  await s.next();
  await s.retry();
  assert.equal(s.state(), 'busy');
  await s.endWait();
  assert.equal(s.state(), 'busy');
  assert.doesNotMatch(s.hint(), /Sent/);
  await s.retry();
  assert.deepEqual(s.calls, ['retry:w1', 'retry:w2']);
});

test('a late answer takes no focus and says nothing while another question is on screen', async (t) => {
  const no = held(), go = held();
  const s = strip(t, { onDismiss: () => no.p, onAction: () => go.p }, [ann, item('w2', 'Ben', RUN_AGAIN), item('w3', 'Cleo')]);
  await s.handled();
  await s.next();
  const said = s.live();
  s.q('[aria-label="Next ask"]').focus();
  no.ok({ use: 'answer' });
  await settle();
  assert.ok(document.activeElement === s.q('[aria-label="Next ask"]'), 'the focus stays');
  assert.equal(s.q('[data-strip-action]').textContent, 'Run again');
  await s.retry();
  await s.next();
  go.ok();
  await settle();
  clean(s, 'w3');
  assert.equal(s.live(), said);
  await s.back();
  assert.equal(s.hint(), 'Started.');
  assert.equal(s.q('[data-strip-action]').disabled, true);
});

test('phone: the busy Mark handled button says “Marking…” and its spinner keeps its size', async (t) => {
  const s = strip(t, { phone: true, onDismiss: () => new Promise(() => {}) });
  await s.handled();
  assert.equal(s.q('[data-strip-dismiss]').textContent, 'Marking…');
  assert.ok(s.q('[data-strip-dismiss] svg').classList.contains('shrink-0'));
});

test('guard: a desktop keeps “Marking handled…”, and both keep the button’s name', async (t) => {
  for (const phone of [false, true]) {
    const s = strip(t, { phone, onDismiss: () => new Promise(() => {}) });
    const name = s.q('[data-strip-dismiss]').getAttribute('aria-label');
    await s.handled();
    if (!phone) assert.equal(s.q('[data-strip-dismiss]').textContent, 'Marking handled…');
    assert.equal(s.q('[data-strip-dismiss]').getAttribute('aria-label'), name);
  }
});

test('guard: a question that closes takes its error along, and one that comes back starts clean', async (t) => {
  const s = strip(t, { onDismiss: fails });
  await s.handled();
  await s.draw([ben]);
  clean(s, 'w2');
  await s.retry();
  assert.equal(s.state(), 'busy');
  await s.draw([]);
  await s.draw([ben]);
  clean(s, 'w2');
});

test('guard: a step moves neither the live line nor the count’s own words, and an error is an alert once', async (t) => {
  const s = strip(t, { onDismiss: fails });
  await s.handled();
  assert.equal(document.querySelectorAll('[data-strip-error] [role="alert"]').length, 1);
  const said = s.live();
  await s.next();
  assert.equal(s.live(), said);
  assert.equal(s.q('[data-strip-count]').textContent, '2 of 2');
});
