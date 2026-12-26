// A task's last step may have gone through, and the person starts the task again. Every place that does it shows what
// to look at first: the strip above the message box, a hand-off's own thread, its Inbox row, the board's task panel
// and the board's card. "Not now" leaves everything as it was. The real app in jsdom with a faked server that answers
// 409 `check_first` only when asked with `?ask_first=1`. Made-up words. Tests named "guard:" hold with and without it.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/b/k1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'Image', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.EventSource = g.window.EventSource = class {
  constructor() {
    setTimeout(() => this.onopen?.(), 0);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {}
};
g.CSS ??= { escape: (v) => String(v) };
// A card's action waits 6 s for Undo; here that is short, or never over in a test that holds it.
let undoHeld = false;
const realTimeout = g.window.setTimeout.bind(g.window);
g.window.setTimeout = (fn, ms, ...rest) => (ms !== 6000 ? realTimeout(fn, ms, ...rest) : undoHeld ? 0 : realTimeout(fn, 30));

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
  export { ChatView } from './src/components/ChatView';
  export { InboxNew } from './src/components/InboxNew';
  export * as dialogs from './src/components/CheckFirstDialog';
  export * as missions from './src/missions';
  export * as fx from './src/doneAwayFixture';
  export * as store from './src/inboxStore';
`);
const h = m.React.createElement;
const { missions, fx, store } = m;

const at = (i) => new Date(Date.now() - 600_000 + i * 60_000).toISOString();
const QUESTION = 'The last step of “Post the autumn numbers” may already have gone through. See if it did before you run the task again.';
const WHY = 'If it went through, running the task again could do it twice.';
const task = (over = {}) => ({
  id: 't1', space_id: 'spc_default', mission_id: null, mission_title: null, title: 'Post the autumn numbers', acceptance: '',
  state: 'failed', priority: 1, owner_kwant_id: 'k1', owner_name: 'Ann', suggested_kwant_id: null, budget_tokens: 0, spent_tokens: 0,
  attempts: 1, max_attempts: 3, blocked_reason: null, source_kind: 'person', source_id: null, channel_id: null, direct_kwant_id: 'k1',
  thread_id: null, created_by: 'person', created_at: at(0), updated_at: at(1), finished_at: at(1), depends_on: [], waiting_on: [],
  claim: null, needs_you: [], checks_summary: { status: 'not_checked', passed: 0, failed: 0, total: 0 }, ...over,
});

// ---- the faked server ----
let tasks = {};
let toCheck = new Set(); // tasks whose last step has to be looked at first
let knowsAsking = true; // false: a server from before this, which ignores ask_first
let posts = [];
let failed = [];
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const routes = {
  '/api/kwants': [{ id: 'k1', name: 'Ann', title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }],
  '/api/teams': [],
  '/api/settings': { mission_board: true },
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/missions': { missions: [] },
  '/api/risks': { risks: [] },
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
};
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = new URL(String(url), 'http://localhost');
  const again = u.pathname.match(/^\/api\/tasks\/([^/]+)\/(retry|unblock)$/);
  if (again) {
    const [, id, what] = again;
    const asks = u.searchParams.get('ask_first') === '1';
    posts.push(`${what} ${id}${asks ? ' ask' : ''}${init.keepalive ? ' leaving' : ''}`);
    const t = tasks[id];
    if (!t) return json({ error: 'not found' }, 404);
    if (knowsAsking && asks && toCheck.has(id)) {
      const question = QUESTION.replace('Post the autumn numbers', t.title);
      return json({ error: `Check this first: ${question}`, code: 'check_first', question }, 409);
    }
    tasks[id] = { ...t, state: 'ready', blocked_reason: null };
    failed = failed.filter((i) => i.task_id !== id);
    return json(tasks[id]);
  }
  const one = u.pathname.match(/^\/api\/tasks\/([^/]+)$/);
  if (one && init.method === 'PATCH') {
    posts.push(`limit ${one[1]}`);
    tasks[one[1]] = { ...tasks[one[1]], ...JSON.parse(init.body) };
    return json(tasks[one[1]]);
  }
  if (/^\/api\/tasks\/[^/]+\/(risks|verdicts)$/.test(u.pathname)) return json({ error: 'not found' }, 404);
  if (one) return json({ task: tasks[one[1]], checks: [], evidence: [], events: [] });
  if (u.pathname === '/api/tasks') return json({ tasks: Object.values(tasks) });
  if (u.pathname === '/api/health') return json({ status: 'ok', app: 'kwnt', version: '0.12.44' });
  if (u.pathname === '/api/auth/status') return json({ auth_required: false, authenticated: true });
  if (u.pathname === '/api/channels/k1/messages') return json([{ id: 'm1', direct_kwant_id: 'k1', sender_role: 'user', sender_id: 'user', text: 'Hello', meta: null, created_at: at(0) }]);
  if (u.pathname === '/api/away') return json({ since: at(0), last_seen: at(0), now: at(9), stuck_after_minutes: 30, waiting: [], finished: [], failed, unseen: { total: failed.length, waiting: 0, failed: failed.length, finished: 0 } });
  return json(u.pathname in routes ? routes[u.pathname] : init.method === 'PUT' ? {} : []);
};

const noop = () => {};
const settle = async (n = 40) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const until = async (what, find) => {
  for (let i = 0; i < 200; i++) {
    const found = find();
    if (found) return found;
    await new Promise((r) => setTimeout(r, 25));
  }
  assert.fail(`never came: ${what}`);
};
let unmount = noop;
afterEach(() => {
  unmount();
  unmount = noop;
  undoHeld = false;
  knowsAsking = true;
  document.body.replaceChildren();
});
const $ = (q) => document.querySelector(q);
const dialog = () => $('[role="alertdialog"]');
const words = (el) => el.textContent.replace(/\s+/g, ' ').trim();
const press = async (el) => {
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const named = (root, name) => [...root.querySelectorAll('button')].find((b) => words(b) === name);
const answer = async (name) => press(named(await until('the question', dialog), name));
const asksIt = async () => {
  const text = words(await until('the question', dialog));
  assert.ok(text.includes(`Check this first: ${QUESTION}`), text);
  assert.ok(text.includes(WHY), text);
  assert.ok(named(dialog(), 'Run again') && named(dialog(), 'Not now'), text);
};

const start = (list, check = list.map((t) => t.id)) => {
  tasks = Object.fromEntries(list.map((t) => [t.id, t]));
  toCheck = new Set(check);
  posts = [];
  failed = [];
};
const render = (...children) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  unmount = () => root.unmount();
  root.render(h(m.React.Fragment, null, ...children));
};
const space = { id: 'spc_default', name: 'Default', icon: 'x', color: 'amber', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 1, unread: 0 } };
const openApp = (over) => render(h(m.SpaceApp, { space, spaces: [space], initialTarget: null, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop, ...over }));
const host = () => (m.dialogs.CheckFirstHost ? h(m.dialogs.CheckFirstHost) : null);
const handOff = () => ({
  kind: 'delegation', id: 'd1', kwant_id: 'k1', kwant_name: 'Ann', title: 'Post the autumn numbers', summary: 'Ann couldn’t finish.', status: 'failed',
  timestamp: at(3), link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' }, group: 'failed_or_stuck', sort_key: [1, 0, 1, 'Ann', 'd1'],
  task_id: 't1', action: 'retry', dismissable: true,
});

// ---- the places ----
const strip = async () => {
  start([task()]);
  failed = [handOff()];
  openApp({ initialTarget: { botId: 'k1' } });
  return () => $('[data-strip-action="retry"]');
};
const thread = async () => {
  start([task()]);
  const turn = { id: 'n1', sender_role: 'kwant', sender_id: 'Ann', text: 'Ann couldn’t finish.', meta: JSON.stringify({ kind: 'turn_failed', kwant_name: 'Ann' }), created_at: at(3) };
  const mine = { id: 'u1', sender_role: 'user', sender_id: 'Assistant', text: 'Post the autumn numbers', meta: null, created_at: at(1) };
  render(h(m.ChatView, {
    title: 'Ann', messages: [mine, turn], streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [], onSendMessage: async () => assert.fail('no message is sent'),
    onResolveApproval: noop, kwants: [{ id: 'k1', name: 'Ann', status: 'idle' }], teams: [], threadKind: 'delegation', handOffTaskId: 't1',
  }), host());
  return () => $('[data-interrupted="failed"] button');
};
const inboxRow = async () => {
  start([task()]);
  const data = JSON.parse(JSON.stringify(fx.AWAY_INBOX));
  data.items = [handOff()];
  sessionStorage.clear();
  store.inboxStore.reset();
  store.inboxSource.get = async () => data;
  store.inboxStore.patch({ data });
  render(h(m.InboxNew, { onOpen: noop, noLoad: true, wide: false, now: Date.parse(data.now), placeName: fx.awayPlaceName }), host());
  return () => $('[data-handoff-retry="d1"]');
};
const openBoard = () => openApp({ initialView: { kind: 'board' } });
const panel = (over, name) => async () => {
  start([task(over)]);
  openBoard();
  await press(await until('the card', () => $('[data-task="t1"] button')));
  return () => {
    const actions = $('[data-actions]');
    return actions && named(actions, name);
  };
};
const card = async () => {
  start([task()]);
  openBoard();
  return () => $('[data-card-action="retry"]');
};
const PLACES = {
  'the strip above the message box': [strip, 'retry'],
  'a hand-off’s own thread': [thread, 'retry'],
  'the Inbox row': [inboxRow, 'retry'],
  'the board’s task panel, Try again': [panel({}, 'Try again'), 'retry'],
  'the board’s task panel, Unblock': [panel({ state: 'blocked', blocked_reason: 'The connection dropped.' }, 'Unblock'), 'unblock'],
  'the board’s card': [card, 'retry'],
};
const quiet = (where) => {
  const lines = [...document.querySelectorAll('[data-strip-state="error"], [role="alert"]:not([data-perf-error]), [data-inbox-notice]')].map((el) => el.outerHTML.slice(0, 300));
  assert.deepEqual(lines, [], `${where}: no error and no line`);
  assert.doesNotMatch(document.body.textContent, /Couldn’t (do|retry)|Sent again|wasn’t started|Check this first/, where);
};

for (const [where, [open, what]] of Object.entries(PLACES)) {
  test(`${where}: asks, Not now leaves it as it was, Run again starts the task once`, async () => {
    const button = await open();
    const label = words(await until('the button', button));
    await settle();
    const before = tasks.t1.state;

    await press(button());
    await asksIt();
    assert.deepEqual(posts, [`${what} t1 ask`]);

    await answer('Not now');
    assert.equal(dialog() === null, true);
    assert.deepEqual(posts, [`${what} t1 ask`], 'Not now sends nothing');
    assert.equal(tasks.t1.state, before);
    const back = await until('the button again', button);
    assert.equal(words(back), label);
    assert.equal(back.disabled, false);
    quiet(where);
    if (where !== 'the board’s card') assert.equal(document.activeElement === back, true, 'the button has focus again');

    await press(back);
    await answer('Run again');
    assert.equal(dialog() === null, true);
    assert.deepEqual(posts.slice(1), [`${what} t1 ask`, `${what} t1`]);
    assert.equal(tasks.t1.state, 'ready');
  });

  test(`guard: ${where}: a task with nothing to check starts at once, on an older server too`, async () => {
    for (const older of [false, true]) {
      const button = await open();
      if (older) knowsAsking = false;
      else toCheck = new Set();
      await until('the button', button);
      await settle();
      await press(button());
      await until('the task to start', () => tasks.t1.state === 'ready');
      assert.equal(dialog() === null, true);
      assert.equal(posts.length, 1);
      unmount();
      document.body.replaceChildren();
    }
  });
}

test('a blocked task at its token limit asks too; Not now keeps the new limit and says the task is still blocked', async () => {
  start([task({ state: 'blocked', blocked_reason: 'budget', budget_tokens: 1000, spent_tokens: 1200 })]);
  openBoard();
  await press(await until('the card', () => $('[data-task="t1"] button')));
  const remove = () => $('[data-remove-limit-continue]');
  await press(await until('the limit', remove));
  await asksIt();
  await answer('Not now');
  assert.deepEqual(posts, ['limit t1', 'unblock t1 ask']);
  assert.equal(tasks.t1.state, 'blocked');
  await until('what was done', () => document.body.textContent.includes('No limit now. It can use as many tokens as it needs. The task is still blocked.'));
});

test('a card asks even when the person has gone to another page by then', async () => {
  undoHeld = true;
  const button = await card();
  await press(await until('the button', button));
  assert.deepEqual(posts, [], 'it still waits for Undo');
  await press(named(document, 'Routines'));
  await until('another page', () => !$('[data-undo-toast]'));
  await asksIt();
  await answer('Not now');
  assert.deepEqual(posts, ['retry t1 ask']);
});

test('a page that closes sends nothing on: the task stays failed, and a board still there says why', async () => {
  undoHeld = true;
  const button = await card();
  await press(await until('the button', button));
  window.dispatchEvent(new Event('pagehide'));
  await settle();
  assert.deepEqual(posts, ['retry t1 ask leaving']);
  assert.equal(dialog() === null, true, 'nobody is there to answer');
  assert.equal(tasks.t1.state, 'failed');
  const line = await until('the line', () => [...document.querySelectorAll('p')].find((p) => words(p) === '“Post the autumn numbers” wasn’t started: check its last step first, then try it again.'));
  assert.equal(line.getAttribute('role'), 'alert', 'not shown as something that worked');
  assert.ok(button(), 'the card is back');
});

// The board has no "try several again" yet, so what it would send and say is checked on its own.
test('several cards: the ones with nothing to check start, and the line says how many were left', async () => {
  const list = ['a', 'b', 'c', 'd', 'e'].map((id) => task({ id, title: `Task ${id}` }));
  for (const [check, line] of [
    [['b', 'd'], '2 of 5 weren’t started: check their last steps first, then try them again one at a time.'],
    [['b'], '1 of 5 wasn’t started: check its last step first, then try it again.'],
    [[], null],
  ]) {
    for (const leaving of [false, true]) {
      start(list, check);
      const started = [];
      render(host());
      await settle();
      const sent = await missions.sendCardActions(list, 'retry', undefined, { leaving, onTask: (t) => started.push(t.id) });
      assert.equal(dialog() === null, true, 'no dialogs one after another');
      assert.deepEqual(started.sort(), list.map((t) => t.id).filter((id) => !check.includes(id)));
      assert.ok(posts.every((p) => p.includes(' ask')), 'nothing goes out unasked');
      assert.equal(missions.cardActionsText(sent, list), line);
      unmount();
    }
  }
  assert.equal(missions.cardActionsText({ errors: [new Error('The server is restarting.')], left: 2 }, list), '1 of 5 didn’t go through: The server is restarting. 2 of 5 weren’t started: check their last steps first, then try them again one at a time.');
});

test('the app going away with the question open is Not now', async () => {
  const button = await card();
  await press(await until('the button', button));
  await asksIt();
  unmount();
  unmount = noop;
  await settle();
  assert.deepEqual(posts, ['retry t1 ask']);
});
