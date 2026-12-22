// work-transparency slice 1 (work-transparency/design.md, s1-contract.md): the Panel's Work tab and the phone's Work
// sheet. The model reads Lin's plan object exactly (order as given, dropped hidden, Step N of M from the plan's own
// numbers, Codex with no current item shows Now from the live steps); every state renders (empty, loading, error,
// no plan, stopped, a check failed, finished); holo only on a finished job kwant checked; keys Up/Down/Enter/Esc;
// 44 px phone targets; Work is the Panel's first tab.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import axe from 'axe-core';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * as model from './src/components/work/workModel';
  export { chatWorkInput } from './src/components/work/chatWork';
  export { WorkTab } from './src/components/work/WorkTab';
  export { WorkSheet, WorkButton } from './src/components/work/WorkSheet';
  export { openWork, onOpenWork } from './src/components/work/openWork';
  export { PANEL_TABS } from './src/components/Panel';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const M = m.model;
const fx = JSON.parse(readFileSync(new URL('./fixtures/workPlan.json', import.meta.url), 'utf8'));
const midPlan = fx.mid_plan.sse_activity_event.data.plan;
const midSteps = fx.mid_plan.sse_activity_event.data.steps ?? [];

const derivedLine = (view) => {
  const c = M.stepCounts(view);
  return `${M.stepLine(view)}${c?.next ? ` | Next: ${c.next}` : ''}`;
};

test('mid plan: order as given, dropped hidden, Step 4 of 7 and the next pending after current', () => {
  const plan = M.parsePlan(midPlan);
  assert.ok(plan);
  assert.equal(plan.total, 7);
  assert.equal(plan.done, 3);
  const view = M.workView({ plan, activity: midSteps, running: true });
  assert.deepEqual(
    view.steps.map((s) => s.id),
    ['p1', 'p2', 'p3', 'p4', 'p5', 'p7', 'p6'],
    'p7 stays before p6 (the bot moved it), p8 dropped is not shown',
  );
  assert.equal(view.steps.find((s) => s.status === 'now')?.id, 'p4');
  assert.equal(derivedLine(view), fx.mid_plan._derived.step_line);
  assert.equal(view.state, 'working');
});

test('a finished reply’s saved meta.activity.plan feeds the tab (the fixture marks it as the same plan object)', () => {
  const meta = { activity: { ...fx.mid_plan.saved_reply_meta.activity, plan: midPlan } };
  const input = m.chatWorkInput({
    messages: [
      { id: 'u1', sender_role: 'user', text: 'Fix the checkout total\n(SHOP-212)', created_at: '2026-12-19T13:40:00.000Z' },
      { id: 'r1', sender_role: 'kwant', text: 'Working on it', meta: JSON.stringify(meta), created_at: '2026-12-19T14:10:00.000Z' },
    ],
    streaming: false,
  });
  assert.equal(input.plan.total, 7);
  assert.equal(input.messageId, 'r1');
  assert.equal(input.job.title, 'Fix the checkout total (SHOP-212)', 'one plain line');
  const live = m.chatWorkInput({ messages: [{ id: 'u1', sender_role: 'user', text: 'Go' }], live: { turnId: 't', steps: [], thinking: {}, plan: midPlan }, streaming: true });
  assert.equal(live.running, true);
  assert.equal(live.plan.current, 'p4');
});

test('Codex: current is null, so Now comes from the live steps and the plan items stay as they are', () => {
  const plan = M.parsePlan(fx.codex_mid_plan.plan);
  const activity = [{ id: 's9', kind: 'tool', status: 'running', title: 'Editing parser.rs', started_at: '2026-12-19T14:20:01.000Z' }];
  const view = M.workView({ plan, activity, running: true });
  assert.equal(derivedLine(view), fx.codex_mid_plan._derived.step_line);
  const now = view.steps.filter((s) => s.status === 'now');
  assert.equal(now.length, 1);
  assert.equal(now[0].id, 'live');
  assert.equal(now[0].text, 'Editing parser.rs');
  assert.deepEqual(
    view.steps.filter((s) => s.id !== 'live').map((s) => s.status),
    ['done', 'next', 'next'],
    'no plan item is guessed as in progress',
  );
});

test('no plan key, an unknown version or junk all read as no plan: never invented steps', () => {
  assert.equal(M.parsePlan(undefined), null);
  assert.equal(M.parsePlan({ ...midPlan, v: 2 }), null);
  assert.equal(M.parsePlan({ v: 1, items: [{ id: 'x', text: '', status: 'pending' }] }), null);
  const np = fx.no_plan.saved_reply_meta;
  const input = m.chatWorkInput({ messages: [{ id: 'u1', sender_role: 'user', text: 'Find hotels' }, { id: 'r1', sender_role: 'kwant', text: 'ok', meta: JSON.stringify(np) }], streaming: false });
  assert.equal(input.plan, null);
  const view = M.workView(input);
  assert.equal(view.state, 'no_plan');
  assert.equal(M.stepLine(view), `${view.steps.length} steps so far`);
  assert.equal(M.stepCounts(view), null);
});

test('masked plan text arrives masked and stays plain; the Now row reads active_text while running', () => {
  const plan = M.parsePlan(fx.masked.plan);
  const view = M.workView({ plan, activity: [], running: true });
  const all = view.steps.map((s) => s.text).join(' ');
  assert.doesNotMatch(all, /ghp_|hunter2|\/home\/oleks/);
  assert.equal(view.steps[0].text, 'Pushing to origin');
});

test('counts: nothing started reads "M steps planned", all done reads "Last job: M of M steps done"', () => {
  const pending = { ...midPlan, current: null, items: midPlan.items.map((i) => ({ ...i, status: i.status === 'dropped' ? 'dropped' : 'pending' })) };
  const v0 = M.workView({ plan: M.parsePlan(pending), running: false });
  assert.equal(M.stepLine(v0), '7 steps planned');
  const done = { ...midPlan, current: null, items: midPlan.items.map((i) => ({ ...i, status: i.status === 'dropped' ? 'dropped' : 'completed' })) };
  const v1 = M.workView({ plan: M.parsePlan(done), running: false, job: { title: 'Ship it', checked: true } });
  assert.equal(v1.state, 'finished');
  assert.equal(M.stepLine(v1), 'Last job: 7 of 7 steps done');
});

test('plan text is one plain line, capped, with no markup or links rendered', () => {
  const plan = M.parsePlan({ v: 1, items: [{ id: 'p1', n: 1, text: '<b>Open</b>\n https://evil.example  [x](y)'.padEnd(400, 'z'), status: 'in_progress' }] });
  assert.ok(plan.items[0].text.length <= M.TEXT_CAP);
  const html = m.renderToStaticMarkup(h(m.WorkTab, { view: M.workView({ plan, running: true }), botName: 'Quant' }));
  assert.doesNotMatch(html, /<a\s|<b>/);
});

// ----- rendering -----

const render = (view, extra = {}) => m.renderToStaticMarkup(h(m.WorkTab, { view, botName: 'Quant', botId: 'b1', ...extra }));
const job = { title: 'Fix the checkout total', key: 'SHOP-212', startedAt: '2026-12-19T13:40:00.000Z' };

test('states: empty, loading, error, no plan, stopped, failed, finished', () => {
  const empty = render(M.workView({}));
  assert.match(empty, /data-work-state="empty"/);
  assert.match(empty, /No work yet/);

  const loading = render(M.workView({ loading: true }));
  assert.match(loading, /role="status"[^>]*>Loading the work/);

  const error = render(M.workView({ error: { request: 'GET /api/turns', status: '502' } }), { onRetry() {} });
  assert.match(error, /role="alert"/);
  assert.match(error, /Couldn’t load the work\./);
  assert.match(error, /Try again/);

  const noPlan = render(M.workView({ activity: [{ id: 's1', kind: 'tool', status: 'ok', title: 'Searching the web' }], job }));
  assert.match(noPlan, /what comes next isn’t known/);
  assert.doesNotMatch(noPlan, /data-work-status="next"/, 'no Next without a plan');

  const plan = M.parsePlan(midPlan);
  const stopped = render(M.workView({ plan, job, stopped: true }));
  assert.match(stopped, /data-work-state="stopped"/);
  assert.match(stopped, /You stopped it at step 4 of 7/);
  assert.match(stopped, /Say “carry on” in the chat to pick it up\./);
  assert.match(stopped, /Not started/);

  const failed = render(M.workView({ plan, job, running: true, checkFailed: { stepId: 'p4', note: 'kwant ran them: 2 of 14 failed' } }));
  assert.match(failed, /data-work-state="failed"/);
  assert.match(failed, /2 of 14 failed/);

  const working = render(M.workView({ plan, job, running: true }));
  assert.match(working, /Step 4 of 7/);
  assert.match(working, /It can change as the work goes\./);
});

test('holo shows only on a finished job kwant checked, never on any other state', () => {
  const plan = M.parsePlan(midPlan);
  const done = M.parsePlan({ ...midPlan, current: null, items: midPlan.items.map((i) => ({ ...i, status: i.status === 'dropped' ? 'dropped' : 'completed' })) });
  const holo = /holo/;
  assert.match(render(M.workView({ plan: done, job: { ...job, checked: true } })), holo);
  assert.doesNotMatch(render(M.workView({ plan: done, job: { ...job, checked: false } })), holo, 'finished but not checked');
  assert.doesNotMatch(render(M.workView({ plan, job: { ...job, checked: true }, running: true })), holo, 'working, even if marked');
  assert.doesNotMatch(render(M.workView({ plan, job: { ...job, checked: true }, stopped: true })), holo, 'stopped');
  assert.doesNotMatch(render(M.workView({ plan, job: { ...job, checked: true }, checkFailed: { stepId: 'p4', note: 'x' } })), holo, 'failed');
});

test('the Now row carries the bot creature; motion only behind motion-safe', () => {
  const html = render(M.workView({ plan: M.parsePlan(midPlan), job, running: true }));
  const now = html.slice(html.indexOf('data-work-status="now"'));
  assert.match(now.slice(0, 1500), /<svg|<img|avatar/i);
  for (const cls of html.match(/animate-[a-z-]+/g) ?? []) assert.ok(/motion-safe:animate|motion-reduce:animate-none/.test(html), cls);
});

test('no hard-coded hex colours in the Work components', () => {
  for (const f of ['WorkTab.tsx', 'WorkPath.tsx', 'WorkSheet.tsx']) {
    const src = readFileSync(new URL(`../src/components/work/${f}`, import.meta.url), 'utf8');
    assert.doesNotMatch(src, /#[0-9a-fA-F]{3,8}\b(?![^'"`]*\})/, f);
  }
});

// ----- DOM: keys, sheet, axe -----

const mount = (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(el));
  return { host, root, done: () => { root.unmount(); host.remove(); } };
};
const key = (el, k) => el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));

test('keys: Up/Down move between steps, Enter shows the step’s message, Esc goes back to chat', () => {
  const shown = [];
  let back = 0;
  const plan = M.parsePlan(midPlan);
  const view = M.workView({ plan, job, running: true, messageId: 'r9' });
  const { host, done } = mount(h(m.WorkTab, { view, botName: 'Quant', botId: 'b1', onShowMessage: (id) => shown.push(id), onBackToChat: () => back++ }));
  const rows = () => [...host.querySelectorAll('[data-work-step]')];
  const nowRow = rows().find((r) => r.getAttribute('data-work-status') === 'now');
  assert.equal(nowRow.tabIndex, 0, 'roving tabindex starts on Now');
  nowRow.focus();
  key(nowRow, 'ArrowDown');
  assert.equal(document.activeElement, rows()[rows().indexOf(nowRow) + 1]);
  key(document.activeElement, 'ArrowUp');
  key(document.activeElement, 'ArrowUp');
  assert.equal(document.activeElement, rows()[rows().indexOf(nowRow) - 1]);
  // Iris's path: the row above Now is the fold of done steps. Enter opens it (focus stays on it); Enter on a step
  // row shows that step's message (s1-frontend-seam.md, Iris adds).
  const fold = document.activeElement;
  assert.equal(fold.dataset.workStep, 'fold');
  m.flushSync(() => key(fold, 'Enter'));
  assert.equal(fold.getAttribute('aria-expanded'), 'true');
  assert.deepEqual(shown, [], 'the fold only opens');
  key(document.activeElement, 'ArrowDown');
  assert.equal(document.activeElement.dataset.workStatus, 'done');
  key(document.activeElement, 'Enter');
  assert.deepEqual(shown, ['r9']);
  const esc = new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  document.activeElement.dispatchEvent(esc);
  assert.equal(back, 1);
  assert.equal(esc.defaultPrevented, true, 'the Panel and the sheet leave this Esc alone');
  assert.match(host.innerHTML, /focus-visible:outline-focus/);
  done();
});

test('phone sheet: a dialog with a 44 px close, Esc closes and focus returns to the Work button', () => {
  let open = true;
  const btn = { current: null };
  const ui = () =>
    h('div', null, h(m.WorkButton, { open, onClick() {}, buttonRef: btn }), h(m.WorkSheet, { open, onClose: () => (open = false), returnFocus: btn }, h('p', null, 'body')));
  const { host, root, done } = mount(ui());
  const sheet = host.querySelector('[data-work-sheet]');
  assert.equal(sheet.getAttribute('role'), 'dialog');
  assert.equal(sheet.getAttribute('aria-modal'), 'true');
  const close = host.querySelector('[data-work-sheet-close]');
  assert.match(close.className, /w-11 h-11/);
  // work-tab-labels N2/A1: sized like Edit and Browser (ChatView's headPhone): a stacked 44 x 44 target below 640 px,
  // their short pill from 640 to 767 px (no bare h-11), and a visible "Work" caption.
  const workBtn = host.querySelector('[data-work-button]');
  for (const c of ['max-sm:flex-col', 'max-sm:gap-0.5', 'max-sm:h-11', 'max-sm:min-w-11', 'max-sm:px-1', 'py-1']) assert.ok(workBtn.classList.contains(c), c);
  assert.ok(!workBtn.classList.contains('h-11') && !workBtn.classList.contains('min-w-11'), 'no 44 px box at 640-767 px');
  const head = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(head, /const headPhone = 'max-sm:flex-col max-sm:gap-0\.5 max-sm:h-11 max-sm:min-w-11 max-sm:px-1';/, 'the neighbours still size this way');
  assert.equal(workBtn.textContent, 'Work', 'the label shows, not only the icon');
  assert.equal(workBtn.getAttribute('aria-label'), 'Work', 'the accessible name is the visible word');
  assert.ok(workBtn.querySelector('[data-head-caption]'), 'the caption uses the header captions hook');
  assert.equal(document.activeElement, close);
  key(close, 'Escape');
  m.flushSync(() => root.render(ui()));
  assert.equal(open, false);
  assert.equal(host.querySelector('[data-work-sheet]'), null);
  assert.equal(document.activeElement, btn.current);
  done();
});

test('phone rows and buttons keep 44 px targets; the keys footer is desktop only', () => {
  const view = M.workView({ plan: M.parsePlan(midPlan), job, running: true });
  const phone = render(view, { phone: true });
  assert.doesNotMatch(phone, /data-work-keys/);
  assert.match(render(view), /data-work-keys/);
  for (const row of phone.match(/<[^>]*data-work-step[^>]*>/g)) assert.match(row, /min-h-\[44px\]|min-h-11/);
});

test('axe: no violations on working, no plan, error and empty', async () => {
  const plan = M.parsePlan(midPlan);
  const views = [
    M.workView({ plan, job, running: true }),
    M.workView({ activity: [{ id: 's1', kind: 'tool', status: 'ok', title: 'Searching' }], job }),
    M.workView({ error: { request: 'GET /api/turns', status: '502' } }),
    M.workView({}),
  ];
  for (const view of views) {
    const { host, done } = mount(h('main', null, h(m.WorkTab, { view, botName: 'Quant', botId: 'b1', onRetry() {} })));
    const r = await axe.run(host, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
    assert.deepEqual(r.violations.map((v) => `${v.id}: ${v.nodes.length}`), [], view.state);
    done();
  }
});

test('Work is the Panel’s first tab; openWork reaches a listener', () => {
  assert.equal(Object.keys(m.PANEL_TABS)[0], 'work');
  assert.equal(m.PANEL_TABS.work.label, 'Work');
  const src = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(src, /const tabs: PanelTab\[\] = \['work', 'browser', 'terminal', 'files'\]/);
  let hits = 0;
  const off = m.onOpenWork(() => hits++);
  m.openWork();
  off();
  m.openWork();
  assert.equal(hits, 1);
});

// QA #2411 (Rigel, qa-pixel-s1.md) F1-F5 and Mira's must-fixes 1-4 (design-check-pixel-s1.md).
test('F1: a turn that ended with the plan open is Paused, no Now row, the clock stops at the reply', () => {
  const plan = M.parsePlan(midPlan);
  const ended = { title: 'Fix the checkout total', startedAt: '2026-12-19T13:17:00.000Z', endedAt: '2026-12-19T13:32:00.000Z' };
  const view = M.workView({ plan, job: ended, running: false });
  assert.equal(view.state, 'paused');
  assert.equal(view.steps.some((s) => s.status === 'now'), false, 'nothing is drawn as worked on');
  assert.equal(M.stepLine(view), 'Paused at step 4 of 7');
  const html = render(view);
  assert.match(html, /data-work-chip="paused"/);
  assert.doesNotMatch(html, /Working/);
  assert.match(html, /Paused at step 4 of 7, \d\d:\d\d/);
  const sub = (x) => /data-work-sub="">(.*?)<\/p>/.exec(x)[1];
  assert.doesNotMatch(sub(html), /\d+ (h|min)\b/, 'no duration that keeps counting');
  assert.match(html, /carry on/);
  // Running again: Working, Now on p4.
  assert.equal(M.workView({ plan, job: ended, running: true }).state, 'working');
});

test('F2: the plan carries over to the same bot’s next turn, saved and live; another bot’s reply does not take it', () => {
  const planMeta = JSON.stringify({ activity: { ...fx.mid_plan.saved_reply_meta.activity, plan: midPlan } });
  const plainMeta = JSON.stringify({ activity: { steps: [{ id: 'x1', kind: 'tool', status: 'ok', title: 'Reading README.md' }] } });
  const base = [
    { id: 'u1', sender_role: 'user', text: 'Fix the checkout total', created_at: '2026-12-19T13:17:00.000Z' },
    { id: 'r1', sender_role: 'kwant', sender_id: 'b1', text: 'On it', meta: planMeta, created_at: '2026-12-19T13:32:00.000Z' },
    { id: 'u2', sender_role: 'user', text: 'What does README say?', created_at: '2026-12-19T13:40:00.000Z' },
  ];
  const follow = [...base, { id: 'r2', sender_role: 'kwant', sender_id: 'b1', text: 'It says…', meta: plainMeta, created_at: '2026-12-19T13:41:00.000Z' }];
  const saved = m.chatWorkInput({ messages: follow, streaming: false });
  assert.equal(saved.plan?.total, 7, 'saved follow-up keeps the plan');
  assert.equal(saved.job.title, 'Fix the checkout total', 'under the ask that started the plan');
  const v = M.workView(saved);
  assert.notEqual(v.state, 'no_plan');
  assert.doesNotMatch(render(v), /didn’t write a plan/);
  // Live follow-up, also before its first event and with thinking only.
  for (const live of [null, { turnId: 't2', steps: [{ id: 'k', kind: 'thinking', status: 'running', title: 'Thinking' }], thinking: {} }]) {
    const run = m.chatWorkInput({ messages: base, live, streaming: true, liveBotId: 'b1' });
    assert.equal(run.plan?.total, 7);
    assert.equal(M.workView(run).state, 'working');
  }
  // Another bot's reply after it: its own job, no borrowed plan.
  const other = [...base, { id: 'r3', sender_role: 'kwant', sender_id: 'b2', text: 'Hi', meta: plainMeta }];
  assert.equal(m.chatWorkInput({ messages: other, streaming: false }).plan, null);
  // A newer plan wins over the carried one.
  assert.equal(m.chatWorkInput({ messages: base, live: { turnId: 't', steps: [], thinking: {}, plan: fx.codex_mid_plan.plan }, streaming: true, liveBotId: 'b1' }).plan.total, M.parsePlan(fx.codex_mid_plan.plan).total);
});

test('F4: Space on a step acts like Enter', () => {
  const shown = [];
  const view = M.workView({ plan: M.parsePlan(midPlan), job, running: false, messageId: 'r9' });
  const { host, done } = mount(h(m.WorkTab, { view, botName: 'Quant', botId: 'b1', onShowMessage: (id) => shown.push(id) }));
  const row = host.querySelector('[data-work-step]:not([data-work-step="fold"])');
  row.focus();
  const ev = new window.KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true });
  row.dispatchEvent(ev);
  assert.deepEqual(shown, ['r9']);
  assert.equal(ev.defaultPrevented, true, 'the list does not scroll');
  done();
});

test('F3: Tab and Shift+Tab stay inside the phone sheet', () => {
  const ui = () => h('div', null, h('button', { id: 'behind' }, 'behind'), h(m.WorkSheet, { open: true, onClose() {} }, h('p', null, 'body')));
  const { host, done } = mount(ui());
  const close = host.querySelector('[data-work-sheet-close]');
  assert.equal(document.activeElement, close);
  for (const shiftKey of [false, true]) {
    const ev = new window.KeyboardEvent('keydown', { key: 'Tab', shiftKey, bubbles: true, cancelable: true });
    close.dispatchEvent(ev);
    assert.equal(ev.defaultPrevented, true, 'the browser never moves focus out');
    assert.ok(host.querySelector('[data-work-sheet]').contains(document.activeElement));
  }
  done();
});

test('F5 and Mira 1-2: last step in progress reads Step 7 of 7; no plan has no live lines; stopped shows its time', () => {
  const items = M.parsePlan(midPlan).items.filter((p) => p.status !== 'dropped').map((p, i, a) => ({ ...p, status: i === a.length - 1 ? 'in_progress' : 'completed' }));
  const last = M.parsePlan({ ...midPlan, items, current: items[items.length - 1].id });
  assert.equal(M.stepLine(M.workView({ plan: last, running: true })), `Step ${last.total} of ${last.total}`);
  const np = M.workView({ activity: [{ id: 'a', kind: 'tool', status: 'running', title: 'Reading x' }], running: true });
  assert.equal(np.live, undefined);
  const stopped = M.workView({ plan: M.parsePlan(midPlan), stopped: true, job: { title: 'T', startedAt: '2026-12-19T13:17:00.000Z', endedAt: '2026-12-19T13:32:00.000Z' } });
  const html = render(stopped);
  assert.match(html, /You stopped it at step 4 of 7, \d\d:\d\d/);
  assert.doesNotMatch(/data-work-sub="">(.*?)<\/p>/.exec(html)[1], /\d+ min/);
});

test('F2 by name: a saved reply that names its bot, and a running follow-up whose bot id is a different string, both read the plan', () => {
  const planMeta = JSON.stringify({ activity: { ...fx.mid_plan.saved_reply_meta.activity, plan: midPlan } });
  const plainMeta = JSON.stringify({ activity: { steps: [{ id: 'x1', kind: 'tool', status: 'ok', title: 'Reading README.md' }] } });
  // Saved replies carry the bot's NAME; the 1:1 chat knows its bot by an id that is not that name.
  const base = [
    { id: 'u1', sender_role: 'user', text: 'Fix the checkout total', created_at: '2026-12-19T13:17:00.000Z' },
    { id: 'r1', sender_role: 'kwant', sender_id: 'Quant', text: 'On it', meta: planMeta, created_at: '2026-12-19T13:32:00.000Z' },
    { id: 'u2', sender_role: 'user', text: 'What does README say?', created_at: '2026-12-19T13:40:00.000Z' },
  ];
  const ids = { liveBotId: '7b2657fd-54d1-465b-ab37-5269eb1ed456', liveBotName: 'Quant' };
  for (const live of [null, { turnId: 't2', steps: [{ id: 'k', kind: 'tool', status: 'running', title: 'Reading README.md' }], thinking: {} }]) {
    const run = m.chatWorkInput({ messages: base, live, streaming: true, ...ids });
    assert.equal(run.plan?.total, 7, 'running follow-up keeps the plan (matched on the name)');
    const v = M.workView(run);
    assert.equal(v.state, 'working');
    assert.doesNotMatch(render(v), /didn’t write a plan/);
    // The clock is this turn's own: from the follow-up's ask, never from the plan's older ask.
    assert.equal(run.job.startedAt, '2026-12-19T13:40:00.000Z');
    assert.equal(run.job.title, 'Fix the checkout total');
  }
  // Room: only the speaker's name is known while it runs.
  assert.equal(m.chatWorkInput({ messages: base, streaming: true, liveBotName: 'Quant' }).plan?.total, 7);
  // Saved follow-up: one reply holds the id, the earlier one the name; the chat's bot ties them together.
  const mixed = [...base, { id: 'r2', sender_role: 'kwant', sender_id: ids.liveBotId, text: 'It says…', meta: plainMeta, created_at: '2026-12-19T13:41:00.000Z' }];
  assert.equal(m.chatWorkInput({ messages: mixed, streaming: false, ...ids }).plan?.total, 7);
  // Another bot by name never borrows it.
  assert.equal(m.chatWorkInput({ messages: base, streaming: true, liveBotId: 'b2', liveBotName: 'Other' }).plan, null);
});

test('F12: a finished plan is the last job, never the current one; a new job starts empty until it sends its own plan', () => {
  const done = { ...midPlan, current: null, items: midPlan.items.map((i) => ({ ...i, status: i.status === 'dropped' ? 'dropped' : 'completed' })) };
  const doneMeta = JSON.stringify({ activity: { steps: [{ id: 'd1', kind: 'tool', status: 'ok', title: 'Running the tests' }], plan: done } });
  const plainMeta = JSON.stringify({ activity: { steps: [{ id: 'x1', kind: 'tool', status: 'ok', title: 'Searching the web' }] } });
  const base = [
    { id: 'u1', sender_role: 'user', text: 'Fix the checkout total', created_at: '2026-12-18T09:00:00.000Z' },
    { id: 'r1', sender_role: 'kwant', sender_id: 'b1', text: 'Done', meta: doneMeta, created_at: '2026-12-18T09:10:00.000Z' },
  ];
  // No turn running: the finished plan reads as the last job, a static "finished … ago", no clock, no Working.
  const lastIn = m.chatWorkInput({ messages: base, streaming: false, liveBotId: 'b1' });
  const lastView = M.workView(lastIn);
  assert.equal(lastView.state, 'finished');
  const html = m.renderToStaticMarkup(h(m.WorkTab, { view: lastView, botName: 'Quant', botId: 'b1' }));
  const sub = /data-work-sub="">(.*?)<\/p>/.exec(html)[1];
  assert.match(sub, /^Last job: 7 of 7 steps done, finished \d+ (h|days) ago$/);
  assert.doesNotMatch(sub, /started|\d+ min\b/);
  assert.doesNotMatch(html, /data-work-chip="working"/);

  // A new, unrelated question afterwards: its own job, never the old plan.
  const next = [...base, { id: 'u2', sender_role: 'user', text: 'Find a hotel in Lisbon', created_at: '2026-12-19T14:00:00.000Z' }];
  for (const live of [null, { turnId: 't2', steps: [], thinking: {} }]) {
    const run = m.chatWorkInput({ messages: next, live, streaming: true, liveBotId: 'b1', liveBotName: 'Quant' });
    assert.equal(run.plan, null, 'a finished plan never carries');
    assert.equal(run.job.title, 'Find a hotel in Lisbon');
    assert.equal(M.workView(run).state, 'empty', 'starts empty until it sends a plan');
  }
  const answered = [...next, { id: 'r2', sender_role: 'kwant', sender_id: 'b1', text: 'Here', meta: plainMeta, created_at: '2026-12-19T14:09:00.000Z' }];
  const saved = m.chatWorkInput({ messages: answered, streaming: false, liveBotId: 'b1' });
  assert.equal(saved.plan, null);
  assert.equal(saved.job.title, 'Find a hotel in Lisbon');
  assert.equal(saved.job.startedAt, '2026-12-19T14:00:00.000Z', 'never counted from yesterday’s ask');
  assert.doesNotMatch(m.renderToStaticMarkup(h(m.WorkTab, { view: M.workView(saved), botName: 'Quant', botId: 'b1' })), /Fix the checkout total|\d+ h \d+ min/);
});

test('Mira A: a job stopped with no plan reads "You stopped it after 3 steps"; the stopped step is not Done', () => {
  const activity = [
    { id: 'a1', kind: 'tool', status: 'ok', title: 'Reading booking.com' },
    { id: 'a2', kind: 'tool', status: 'ok', title: 'Listing hotels' },
    { id: 'a3', kind: 'tool', status: 'stopped', title: 'Comparing 6 hotels' },
  ];
  const view = M.workView({ activity, stopped: true, job: { title: 'Find a hotel', startedAt: '2026-12-19T14:00:00.000Z', endedAt: '2026-12-19T14:19:00.000Z' } });
  assert.equal(view.state, 'stopped');
  assert.equal(M.stepLine(view), 'You stopped it after 3 steps');
  const stoppedStep = view.steps.find((s) => s.id === 'a3');
  assert.notEqual(stoppedStep.status, 'done');
  assert.equal(stoppedStep.note, 'Stopped here');
  const html = render(view);
  assert.match(html, /You stopped it after 3 steps, \d\d:\d\d/);
  assert.match(html, /data-work-step="a3" data-work-status="next"/);
  assert.doesNotMatch(html, /Done, bot says: <\/span><span[^>]*>Comparing 6 hotels/);
  assert.match(html, /Stopped here/);
  assert.doesNotMatch(html, /Not started/, 'a no-plan row never reads Not started');
  assert.match(html, /carry on/);
});
