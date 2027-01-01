// A card in Review says on the board who or what it waits for. Opened, it says the same while the Inbox has no review
// item for it: the Inbox hasn't loaded, or it leaves an older card out. It used to say "Waiting for the reviewer", also
// when nobody was going to review it. The real card and the real opened card, next to each other. Made-up words.
// Tests named "guard:" hold with and without it.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export * as store from './src/inboxStore';
  export { INBOX_FIXTURE, FIXTURE_REVIEW_ITEMS, verdictShort } from './src/api/inbox';
  export { TaskCard, TaskDetailBody } from './src/components/MissionBoardView';
`);
const h = m.React.createElement;
const { store } = m;
const NOW = Date.parse('2026-12-20T12:00:00Z');
const noop = () => {};

const sums = (over) => ({ status: 'not_checked', passed: 0, failed: 0, needs_approval: 0, required_needs_approval: 0, waiting: 0, total: 0, ...over });
const task = (over = {}) => ({
  id: 't1', space_id: 's1', mission_id: null, mission_title: null, title: 'Write the pricing copy', acceptance: '', state: 'review', priority: 1,
  owner_kwant_id: 'k1', owner_name: 'Ann', suggested_kwant_id: null, budget_tokens: 0, spent_tokens: 1200, attempts: 0, max_attempts: 3,
  blocked_reason: null, source_kind: 'delegation', source_id: 'd1', channel_id: null, direct_kwant_id: null, thread_id: null, created_by: 'k2',
  created_at: '2026-12-20T09:00:00Z', updated_at: '2026-12-20T11:00:00Z', finished_at: null, depends_on: [], waiting_on: [], claim: null,
  needs_you: [], flags: [], reviewer: null, checks_summary: sums({}), ...over,
});
const LEAD = { kwant_id: 'k2', name: 'Quill' };
const stopped = { kind: 'check_timed_out', id: 'c1', text: 'The store review didn’t answer in 72 h. Wait longer, or verify by hand.', actions: ['wait_more', 'verify'], wait_more_hours: 24 };

/** Every line the board has for a card in Review. */
const LINES = [
  ['Waiting for Quill to review', { reviewer: LEAD }],
  ['Bot says done. Not checked yet', {}],
  ['Waiting for you to allow 1 check', { checks_summary: sums({ status: 'pending', needs_approval: 1, required_needs_approval: 1, total: 1 }) }],
  ['Waiting for you to allow 2 checks', { checks_summary: sums({ status: 'pending', needs_approval: 2, required_needs_approval: 2, total: 2 }) }],
  ['Waiting for you: wait longer, or verify by hand', { needs_you: [stopped], checks_summary: sums({ status: 'pending', waiting: 1, total: 1 }) }],
  ['Bot says done', { checks_summary: sums({ status: 'pending', waiting: 1, total: 1 }) }],
  ['Bot says done. Checking', { checks_summary: sums({ status: 'pending', total: 1 }) }],
  ['Optional check waiting for your OK', { checks_summary: sums({ status: 'passed', passed: 1, needs_approval: 1, total: 2 }) }],
  ['2 optional checks waiting for your OK', { checks_summary: sums({ status: 'passed', passed: 1, needs_approval: 2, total: 3 }) }],
];

let roots = [];
const mount = (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  roots.push(root);
  m.flushSync(() => root.render(el));
  return host;
};
/** The card on the board and the same card opened. */
const both = (t) => {
  const host = mount(h('div', null,
    h('ul', null, h(m.TaskCard, { task: t, names: {}, now: NOW, onOpen: noop, onQuick: noop })),
    h(m.TaskDetailBody, { detail: { task: t, checks: [], evidence: [], events: [] }, names: {}, now: NOW, onAction: noop, onApproveCheck: noop })));
  return { board: host.querySelector('[data-task] > button'), row: () => host.querySelector('[data-drawer-review]'), line: () => host.querySelector('[data-drawer-verdict]')?.textContent };
};
const saysOnBoard = (card, line) => [...card.querySelectorAll('span')].some((s) => s.textContent === line);
const inbox = (...items) => ({ ...structuredClone(m.INBOX_FIXTURE), items: structuredClone(items), batch: null, batch_items: [] });
const setInbox = (data) => m.flushSync(() => store.inboxStore.patch({ data }));
const itemFor = (item, id = 't1') => ({ ...item, task_id: id });

const start = (data = null) => {
  store.inboxStore.reset({ data });
  store.inboxNav.go = noop;
};
afterEach(() => {
  roots.forEach((r) => r.unmount());
  roots = [];
  store.inboxNav.go = null;
  document.body.replaceChildren();
});

for (const [line, over] of LINES) {
  test(`opened, a card in Review says “${line}”, like the board`, () => {
    // Not loaded yet, and loaded without this card (an older one the Inbox leaves out).
    for (const data of [null, inbox(itemFor(m.FIXTURE_REVIEW_ITEMS.oneTap, 'another'))]) {
      start(data);
      const { board, line: opened, row } = both(task(over));
      assert.ok(saysOnBoard(board, line), `the board says it: ${board.textContent}`);
      assert.equal(opened(), line);
      assert.equal(row().querySelector('button').textContent.trim(), 'Review in Inbox');
    }
  });
}

test('a card open while its reviewer goes away stops naming them', () => {
  start();
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  roots.push(root);
  const show = (t) => m.flushSync(() => root.render(h(m.TaskDetailBody, { detail: { task: t, checks: [], evidence: [], events: [] }, names: {}, now: NOW, onAction: noop, onApproveCheck: noop })));
  const line = () => host.querySelector('[data-drawer-verdict]').textContent;
  show(task({ reviewer: LEAD }));
  assert.equal(line(), 'Waiting for Quill to review');
  show(task({ reviewer: null }));
  assert.equal(line(), 'Bot says done. Not checked yet');
});

test('guard: once the Inbox has the card, its verdict shows as before', () => {
  start();
  const { line } = both(task({ reviewer: LEAD }));
  const { oneTap, notChecked } = m.FIXTURE_REVIEW_ITEMS;
  const want = (i, word) => word + (i.verdict.line ? ` · ${i.verdict.line}` : '');
  setInbox(inbox(itemFor(notChecked)));
  assert.equal(line(), want(notChecked, 'Not checked yet'));
  setInbox(inbox(itemFor(oneTap)));
  assert.ok(m.verdictShort(oneTap.verdict));
  assert.equal(line(), want(oneTap, m.verdictShort(oneTap.verdict)));
});

test('guard: only a card in Review has the line, and only where there is an Inbox to open', () => {
  start();
  for (const state of ['ready', 'working', 'verified', 'failed']) assert.equal(both(task({ state })).row(), null, state);
  store.inboxNav.go = null;
  assert.equal(both(task()).row(), null);
});
