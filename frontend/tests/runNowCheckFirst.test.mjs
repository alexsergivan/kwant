// run-now-says-check-first: when a routine's last run stopped at a step to check before it runs again, its row in
// Routines says so next to Run now, with History closed too, and Run now is described by that line.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/routines', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.fetch = async () => ({ ok: true, status: 200, json: async () => [], text: async () => '[]' });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { RoutineRow } from './src/components/RoutinesPanel';
  export { setBrowserWaits } from './src/browserOutageStore';
`);

const LINE = 'Check whether it went through before you run it again.';
// As the server stores it (src/server/busy_retry.rs), with a reason after it.
const CHECK = "the bot's turn failed: the browser was busy at `browser_click`, a step that may reach outside (a send, a post, a payment), so it wasn't run again by itself. Check whether it went through before running it again: API Error: 500 Internal server error";
const ORDINARY = "the bot's turn failed: API Error: 500 Internal server error";

const routine = (over = {}) => ({
  id: 'rt1', kwant_id: 'k1', channel_id: null, name: 'Daily post', instructions: 'Write the daily post and publish it',
  schedule: { type: 'daily', time: '09:00', tz: 'UTC' }, enabled: true, next_run_at: '2026-12-26T09:00:00Z', last_run_at: '2026-12-25T09:00:00Z',
  last_status: 'error', last_error: CHECK, created_at: '2026-12-01T09:00:00Z', ...over,
});
const settle = async () => {
  for (let i = 0; i < 12; i++) await new Promise((r) => setTimeout(r, 0));
};
function mount(over) {
  const host = document.body.appendChild(document.createElement('ul'));
  const root = m.createRoot(host);
  const show = (o) => m.flushSync(() => root.render(m.React.createElement(m.RoutineRow, { routine: routine(o), kwantName: 'Ann', placeLabel: 'Direct chat', tick: 0, onEdit: () => {}, onChanged: () => {} })));
  show(over);
  return { host, show, line: () => host.querySelector('[data-routine-check]'), run: () => host.querySelector('[data-routine-run]'), done: () => (root.unmount(), host.remove()) };
}
const says = (r, why) => {
  assert.equal(r.line()?.textContent, LINE, why);
  assert.ok(r.line().id, why);
  assert.equal(r.run().getAttribute('aria-describedby'), r.line().id, why);
};
const quiet = (r, why) => {
  assert.equal(r.line(), null, why);
  assert.equal(r.run().hasAttribute('aria-describedby'), false, why);
  assert.ok(!r.host.textContent.includes(LINE), why);
};

test('Run now, check first: the row says it for error and incomplete, History closed', () => {
  for (const last_status of ['error', 'incomplete']) {
    const r = mount({ last_status });
    assert.equal(r.host.querySelector('[aria-expanded]').getAttribute('aria-expanded'), 'false');
    says(r, last_status);
    r.done();
  }
});

test('Run now, check first: the last line of the text column, above the buttons, in the warning colour', () => {
  const r = mount();
  const line = r.line();
  assert.equal(line.parentElement.lastElementChild, line);
  assert.ok(line.parentElement.querySelector('[data-routine-next]'), 'in the column with the schedule');
  assert.ok(line.compareDocumentPosition(r.run()) & Node.DOCUMENT_POSITION_FOLLOWING);
  assert.match(line.className, /\btext-warn\b/);
  assert.equal(line.closest('[role="alert"], [role="status"], [aria-live]'), null, 'not announced by itself');
  r.done();
});

test('Run now, check first: also when the routine is paused', () => {
  const r = mount({ enabled: false });
  assert.ok(r.host.querySelector('[data-routine-paused]'));
  says(r);
  r.done();
});

test('Run now, check first: also when the row says Stopped', () => {
  m.setBrowserWaits([{
    kind: 'routine_run', id: 'r1', kwant_id: 'k1', kwant_name: 'Ann', title: 'Daily post', summary: '', status: 'error', timestamp: '2026-12-25T09:00:00Z',
    routine_id: 'rt1', link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' }, cause: 'browser_down', browser_down_since: null,
  }]);
  const r = mount();
  try {
    assert.ok(r.host.querySelector('[data-routine-browser-stopped]'));
    says(r);
  } finally {
    r.done();
    m.setBrowserWaits([]);
  }
});

test('Run now, check first: the line stays with History open', async () => {
  const r = mount();
  const history = r.host.querySelector('[aria-expanded]');
  history.click();
  await settle();
  assert.equal(history.getAttribute('aria-expanded'), 'true');
  says(r);
  r.done();
});

test('Run now, check first: a newer run takes the line and the description away', () => {
  const r = mount();
  says(r);
  r.show({ last_status: 'running', last_error: null });
  quiet(r, 'running');
  r.show({ last_status: 'ok', last_error: null });
  quiet(r, 'ok');
  r.done();
});

test('Run now, guard: no line for an ordinary failure, any other status or no run yet', () => {
  const others = [
    { last_error: ORDINARY }, { last_status: 'incomplete', last_error: ORDINARY }, { last_error: null }, { last_error: undefined },
    ...['ok', 'running', 'skipped', 'needs_you'].map((last_status) => ({ last_status })),
    { last_status: null, last_error: null, last_run_at: null },
  ];
  for (const over of others) {
    const r = mount(over);
    quiet(r, JSON.stringify(over));
    r.done();
  }
});

test('Run now, guard: its name, look and state are the same with and without the line', () => {
  const [a, b] = [mount(), mount({ last_error: ORDINARY })];
  for (const r of [a, b]) {
    assert.equal(r.run().textContent.trim(), 'Run now');
    assert.equal(r.run().hasAttribute('aria-label'), false);
    assert.equal(r.run().disabled, false);
  }
  assert.equal(a.run().className, b.run().className);
  a.done();
  b.done();
});
