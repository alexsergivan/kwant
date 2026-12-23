// screen-control-s4b: the strip that says who uses this Mac's screen, its Stop, and the note after it, in the real app.
// Events as src/drivers/events.rs sends them (#2236). Made-up names only.
import assert from 'node:assert/strict';
import test, { afterEach, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/b/k1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'Image', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.ResizeObserver = dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.CSS ??= { escape: (v) => String(v) };
const sources = [];
class FakeEvents {
  constructor(url) {
    this.url = String(url);
    this.on = {};
    sources.push(this);
  }
  addEventListener(t, f) {
    (this.on[t] ??= []).push(f);
  }
  removeEventListener() {}
  close() {
    this.closed = true;
  }
}
g.EventSource = g.window.EventSource = FakeEvents;

const bot = (id, name) => ({ id, name, title: 'Helper', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
let answer;
let posts;
/** GET /api/screen, as src/server/screen.rs answers since #2689; null: a server without that. */
let screen;
let reads;
let turns;
const OLD_SERVER = {
  available: true, reason: null, os: null, enabled: true, bots_on: ['k1'],
  helper: { state: 'ready', got_mb: 12, total_mb: 12, error: null },
  permissions: { accessibility: 'granted', screen_recording: 'granted' },
};
const lists = (...sessions) => () => json({ ...OLD_SERVER, sessions });
/** An answer that waits until the test lets it go. */
const held = (make) => {
  let go;
  const wait = new Promise((r) => (go = r));
  return { get: () => wait.then(make), go: async () => { go(); await settle(); } };
};
const routes = {
  '/api/kwants': () => [bot('k1', 'Mia'), bot('k2', 'Lin')],
  '/api/channels': () => [{ id: 'ch1', name: 'general', kwant_ids: ['k1', 'k2'], created_at: '' }],
  '/api/teams': () => [],
  '/api/turns': () => ({ turns }),
  '/api/away': () => ({ unseen: { total: 0 }, items: [], groups: {} }),
  '/api/engines': () => [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/automation-discovery': () => ({ setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} }),
};
g.fetch = g.window.fetch = async (url, init) => {
  const u = new URL(String(url), 'http://localhost');
  if (u.pathname === '/api/screen/stop') {
    posts.push([init?.method, JSON.parse(init.body)]);
    return answer();
  }
  if (u.pathname === '/api/screen') {
    reads += 1;
    return screen();
  }
  return json(u.pathname in routes ? routes[u.pathname]() : init?.method === 'PUT' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
// Apart, so without the module each test fails by its own name.
const s = await loadBundled(`export * from './src/screenSession';`).catch(() => null);
const noop = () => {};
const settle = async (n = 25) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const space = { id: 'spc_default', name: 'Default', icon: '', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 2, ready_accounts: 1, unread: 0 } };
let root = null;
const open = async (botId = 'k1') => {
  const host = document.createElement('div');
  document.body.append(host);
  root = m.createRoot(host);
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await settle(40);
};
beforeEach(() => {
  posts = [];
  reads = 0;
  turns = [];
  screen = () => json(OLD_SERVER);
  answer = () => json({ ok: true, stopped: true, cleared_grants: [] });
});
afterEach(() => {
  root?.unmount();
  root = null;
  document.body.replaceChildren();
  sources.length = 0;
});
const send = async (type, data) => {
  const live = sources.filter((x) => !x.closed && x.onmessage);
  assert.ok(live.length > 0, 'the app listens to the server');
  for (const x of live) x.onmessage({ data: JSON.stringify({ type, data }) });
  await settle();
};
/** The stream opens, for the first time or again. */
const connect = async () => {
  for (const x of sources.filter((y) => !y.closed && y.onmessage)) x.onopen({});
  await settle();
};
/** The connection drops, and the app has asked for a new one (after about a second; here at once). */
const drop = async () => {
  const real = g.setTimeout;
  g.setTimeout = (f, ms, ...rest) => real(f, ms >= 500 && ms < 3000 ? 0 : ms, ...rest);
  try {
    const was = sources.length;
    for (const x of sources.filter((y) => !y.closed && y.onmessage)) x.onerror({});
    await settle();
    assert.ok(sources.length > was, 'the app reconnects');
  } finally {
    g.setTimeout = real;
  }
};
const session = (over = {}) => ({ agent_id: 'k1', turn_id: 't1', apps: ['TextEdit'], actions: 1, waiting: false, ...over });
const ended = (over = {}) => ({ agent_id: 'k1', turn_id: 't1', reason: 'finished', cleared_grants: [], ...over });
const strip = () => document.querySelector('[data-screen-strip]');
const line = () => strip()?.querySelector('[data-screen-strip-line]').textContent;
const note = () => document.querySelector('[data-screen-stopped]')?.textContent.trim() ?? null;
const stopButton = () => strip().querySelector('[data-screen-stop]');
const press = async () => {
  stopButton().focus();
  stopButton().click();
  await settle();
};

test('the strip comes with the first event, counts, waits, and goes when the run ends', async () => {
  await open();
  assert.ok(!strip());
  await send('screen_session', session());
  assert.ok(strip().textContent.includes('Mia is using your screen'));
  assert.equal(line(), 'TextEdit, 1 action.');
  await send('screen_session', session({ apps: ['TextEdit', 'Safari'], actions: 5, waiting: true }));
  assert.equal(line(), 'TextEdit and Safari, 5 actions. Waiting for you.');
  assert.equal(document.querySelectorAll('[data-screen-strip]').length, 1);
  await send('screen_session', session({ apps: ['TextEdit', 'Safari'], actions: 6 }));
  assert.equal(line(), 'TextEdit and Safari, 6 actions.');
  await send('screen_session_ended', ended());
  assert.ok(!strip());
  assert.equal(note(), null, 'a run that just ended leaves no note');
});

test('it sits right above the message box', async () => {
  await open();
  await send('screen_session', session());
  const box = document.querySelector('textarea');
  assert.ok(strip().compareDocumentPosition(box) & 4, 'the box follows the strip');
  assert.ok(!strip().closest('[role="log"]'), 'not in the conversation, so it never scrolls away');
});

test('Stop asks the server, says so only once it answers, and names the app that is cleared', async () => {
  await open();
  await send('screen_session', session());
  let release;
  answer = () => new Promise((r) => (release = () => r(json({ ok: true, stopped: true, cleared_grants: ['TextEdit'] }))));
  await press();
  assert.deepEqual(posts, [['POST', { agent_id: 'k1' }]]);
  assert.equal(stopButton().textContent.trim(), 'Stopping…');
  assert.equal(note(), null, 'nothing says stopped yet');
  await press();
  assert.equal(posts.length, 1, 'a second press while it waits sends nothing');
  release();
  await settle();
  assert.ok(!strip());
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too, and “Always allow in TextEdit” is cleared.');
  assert.ok(document.querySelector('[data-screen-stopped]').closest('[role="status"]'));
  assert.ok(document.activeElement.contains(document.querySelector('[data-screen-stopped]')) && document.activeElement !== document.body, 'the keyboard is at the note');
});

test('the server’s event and its answer make one note, in either order, and a late event brings no strip back', async () => {
  await open();
  await send('screen_session', session());
  let release;
  answer = () => new Promise((r) => (release = () => r(json({ ok: true, stopped: true, cleared_grants: [] }))));
  await press();
  await send('screen_session_ended', ended({ reason: 'stopped', cleared_grants: ['TextEdit', 'Safari'] }));
  const want = 'Screen control stopped. Mia’s run stopped too, and “Always allow” is cleared for TextEdit and Safari.';
  assert.equal(note(), want);
  release();
  await settle();
  assert.equal(note(), want);
  await send('screen_session', session({ actions: 9 }));
  assert.ok(!strip(), 'that turn is over');
  await send('turn_started', { kwant_id: 'k1', turn_id: 't2', context_id: 'k1' });
  assert.equal(note(), null, 'the note goes with the bot’s next run');
});

for (const [what, fail] of [
  ['an error', () => json({ error: 'no' }, 500)],
  ['no connection', () => Promise.reject(new TypeError('Failed to fetch'))],
  ['an answer that isn’t a yes', () => new Response('<html></html>', { headers: { 'Content-Type': 'text/html' } })],
]) {
  test(`Stop failing (${what}): the strip stays, says so, and can be pressed again`, async () => {
    await open();
    await send('screen_session', session());
    answer = fail;
    await press();
    assert.equal(document.querySelector('[data-screen-stop-failed]').textContent.trim(), 'Couldn’t stop Mia, so Mia may still be using your screen. Press Stop again.');
    assert.equal(document.querySelector('[data-screen-stop-failed]').getAttribute('role'), 'alert');
    assert.equal(note(), null, 'never “stopped” before the server says so');
    assert.equal(stopButton().textContent.trim(), 'Stop');
    answer = () => json({ ok: true, stopped: true, cleared_grants: [] });
    await press();
    assert.equal(posts.length, 2);
    assert.ok(!strip());
    assert.equal(note(), 'Screen control stopped. Mia’s run stopped too.');
  });
}

test('the switch turned off while no run stopped says only what is cleared', async () => {
  await open();
  await send('screen_session_ended', ended({ turn_id: null, reason: 'switched_off', cleared_grants: ['TextEdit'] }));
  assert.equal(note(), 'Screen control stopped. Mia’s “Always allow in TextEdit” is cleared.');
});

test('a run that was cut off or stopped elsewhere says what is cleared, in whichever order its ends come', async () => {
  await open();
  const cut = ended({ cleared_grants: ['TextEdit'] });
  const want = 'Screen control stopped. Mia’s run stopped too, and “Always allow in TextEdit” is cleared.';
  await send('screen_session', session());
  await send('screen_session_ended', cut);
  assert.ok(!strip());
  assert.equal(note(), want);
  await send('turn_ended', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' });
  assert.equal(note(), want, 'the run’s own end takes no words away');
  await send('turn_started', { kwant_id: 'k1', turn_id: 't2', context_id: 'k1' });
  assert.equal(note(), null, 'the note goes with the bot’s next run');
  await send('screen_session', session({ turn_id: 't2' }));
  await send('turn_ended', { kwant_id: 'k1', turn_id: 't2', context_id: 'k1' });
  assert.equal(note(), null);
  await send('screen_session_ended', ended({ turn_id: 't2', cleared_grants: ['TextEdit', 'Safari'] }));
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too, and “Always allow” is cleared for TextEdit and Safari.');
});
test('a run this page never held says what is cleared too; one with nothing cleared says nothing', async () => {
  await open();
  await send('screen_session_ended', ended());
  assert.equal(note(), null);
  await send('screen_session_ended', ended({ cleared_grants: 'TextEdit' }));
  assert.equal(note(), null, 'a list it can’t read is no list');
  await send('screen_session_ended', ended({ cleared_grants: ['TextEdit'] }));
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too, and “Always allow in TextEdit” is cleared.');
});
test('a cut-off that is told after the bot’s next run began leaves that run’s strip alone', () => {
  const run = (turn_id, over = {}) => ({ agent_id: 'k1', turn_id, apps: ['TextEdit'], actions: 1, waiting: false, ...over });
  let u = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', run('t1'));
  u = s.applyScreenEvent(u, 'screen_session', run('t2', { actions: 4 }));
  u = s.applyScreenEvent(u, 'screen_session', run('t3', { agent_id: 'k2' }));
  u = s.applyScreenEvent(u, 'screen_session_ended', { agent_id: 'k1', turn_id: 't1', reason: 'finished', cleared_grants: ['TextEdit'] });
  assert.deepEqual(u.sessions.map((x) => [x.botId, x.turnId, x.actions]), [['k1', 't2', 4], ['k2', 't3', 1]]);
  assert.ok(!('k1' in u.stopped), 'no "stopped" beside a strip that runs, nor when that run ends well');
  u = s.applyScreenEvent(u, 'screen_session_ended', { agent_id: 'k1', turn_id: 't2', reason: 'finished', cleared_grants: ['TextEdit'] });
  assert.deepEqual(u.stopped, { k1: { runStopped: true, cleared: ['TextEdit'] } });
  assert.deepEqual(u.sessions.map((x) => x.turnId), ['t3']);
});

test('another bot’s strip stays out of this chat', async () => {
  await open('k1');
  await send('screen_session', session({ agent_id: 'k2' }));
  assert.ok(!strip());
  await send('screen_session', session());
  assert.equal(strip().getAttribute('data-screen-strip'), 'k1');
});

test('after a dropped connection, a session whose run ended unheard is gone', () => {
  const one = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', session());
  assert.equal(one.sessions.length, 1);
  assert.equal(s.connectionBack(one, {}).sessions.length, 0);
  assert.equal(s.connectionBack(one, { t1: {} }).sessions.length, 1);
  assert.equal(s.turnsRead(one, { t1: {} }, {}).sessions.length, 0);
  assert.equal(s.turnsRead(one, {}, {}).sessions.length, 1, 'a turn this page never followed is not known to be over');
});

// ---- after a page load or a reconnect: GET /api/screen lists what runs (#2689)

test('a page loaded in the middle of a session shows the strip at once, and its Stop works', async () => {
  screen = lists(session({ apps: ['TextEdit'], actions: 3, waiting: true }));
  await open();
  await connect();
  assert.ok(strip(), 'no event was needed');
  assert.equal(line(), 'TextEdit, 3 actions. Waiting for you.');
  await press();
  assert.deepEqual(posts, [['POST', { agent_id: 'k1' }]]);
  assert.ok(!strip());
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too.');
});

test('it is read with screen control off too, since a session can still run', async () => {
  screen = () => json({ ...OLD_SERVER, available: false, reason: 'vm', enabled: false, sessions: [session()] });
  await open();
  await connect();
  assert.ok(strip());
});

test('a run that ends while the list is on its way stays ended', async () => {
  for (const [type, data] of [
    ['screen_session_ended', ended()],
    ['turn_ended', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' }],
    ['screen_session_ended', ended({ reason: 'switched_off' })],
    ['screen_session_ended', ended({ turn_id: null, reason: 'stopped' })],
  ]) {
    const slow = held(lists(session()));
    screen = slow.get;
    reads = 0;
    await open();
    await connect();
    assert.equal(reads, 1, 'the list is asked for');
    await send(type, data);
    await slow.go();
    assert.ok(!strip(), `${type} ${data.reason ?? ''}: the list is older than the end`);
    root.unmount();
    document.body.replaceChildren();
    sources.length = 0;
  }
});

test('Stop pressed while the list is on its way: the strip doesn’t come back, and the note stays', async () => {
  const slow = held(lists(session()));
  screen = slow.get;
  await open();
  await connect();
  await send('screen_session', session());
  await press();
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too.');
  await slow.go();
  assert.ok(!strip());
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too.');
});

test('an event heard while the list is on its way is newer than the list', async () => {
  for (const list of [lists(session({ actions: 2 })), lists()]) {
    const slow = held(list);
    screen = slow.get;
    await open();
    await connect();
    await send('screen_session', session({ apps: ['TextEdit', 'Safari'], actions: 5 }));
    await slow.go();
    assert.equal(line(), 'TextEdit and Safari, 5 actions.');
    root.unmount();
    document.body.replaceChildren();
    sources.length = 0;
  }
});

test('after a dropped connection the list says what runs: one that ended unheard goes, one that began unheard comes', async () => {
  turns = [{ turn_id: 't1', kwant_id: 'k1', context_id: 'k1', state: 'running', started_at: '2026-12-22T10:00:00Z' }];
  screen = lists(session());
  await open();
  await connect();
  assert.equal(line(), 'TextEdit, 1 action.');
  await drop();
  screen = lists(session({ turn_id: 't2', apps: ['Notes'], actions: 4 }));
  await connect();
  assert.equal(reads, 2, 'asked once per connect');
  assert.equal(document.querySelectorAll('[data-screen-strip]').length, 1);
  assert.equal(line(), 'Notes, 4 actions.');
  await drop();
  screen = lists();
  await connect();
  assert.ok(!strip(), 'an empty list means nothing runs');
});

test('only the newest connect’s list counts, whichever answer comes first', async () => {
  const first = held(lists(session({ actions: 1 })));
  const second = held(lists(session({ actions: 8 })));
  screen = first.get;
  await open();
  await connect();
  await drop();
  screen = second.get;
  await connect();
  await first.go();
  assert.ok(!strip(), 'asked before the connection dropped');
  await second.go();
  assert.equal(line(), 'TextEdit, 8 actions.');
});

test('a server that doesn’t list sessions, or fails, takes no strip away', async () => {
  turns = [{ turn_id: 't1', kwant_id: 'k1', context_id: 'k1', state: 'running', started_at: '2026-12-22T10:00:00Z' }];
  screen = lists(session());
  await open();
  await connect();
  for (const unknown of [
    () => json(OLD_SERVER),
    () => json({ ...OLD_SERVER, sessions: null }),
    () => json({ error: 'no' }, 500),
    () => new Response('<!doctype html>', { headers: { 'Content-Type': 'text/html' } }),
    () => Promise.reject(new TypeError('Failed to fetch')),
  ]) {
    await drop();
    screen = unknown;
    await connect();
    assert.ok(strip(), 'not known is not “nothing runs”');
  }
  assert.equal(reads, 6);
});

test('a session dropped as unknown on reconnect comes back with the list', () => {
  const one = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', session());
  const back = s.sessionsAsked(s.connectionBack(one, {}));
  assert.equal(back.sessions.length, 0);
  assert.equal(s.sessionsRead(back, [session()]).sessions.length, 1);
  assert.equal(s.sessionsRead(s.sessionsAsked(s.applyScreenEvent(one, 'screen_session_ended', ended())), [session()]).sessions.length, 0, 'one heard to end does not');
});

test('a turn that starts while the running turns are read keeps its strip', async () => {
  const slow = held(() => json({ turns: [] }));
  const before = g.fetch;
  g.fetch = g.window.fetch = (url, init) => (new URL(String(url), 'http://localhost').pathname === '/api/turns' ? slow.get() : before(url, init));
  try {
    await open();
    await connect();
    await send('turn_started', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' });
    await send('screen_session', session());
    await slow.go();
    assert.ok(strip());
  } finally {
    g.fetch = g.window.fetch = before;
  }
});

test('the list: the last started is the one shown, and an entry it can’t read is skipped', () => {
  const u = s.sessionsRead(s.sessionsAsked(s.NO_SCREEN_USE), [session(), null, { agent_id: 'k1' }, session({ turn_id: 't2' }), session({ agent_id: 'k2', turn_id: 't3' })]);
  assert.deepEqual(u.sessions.map((x) => x.turnId), ['t1', 't2', 't3']);
  assert.equal(u.reading, null);
});

test('an end this page didn’t hold is remembered too: a late update brings no strip', async () => {
  for (const [type, end] of [
    ['screen_session_ended', ended()],
    ['screen_session_ended', ended({ reason: 'stopped' })],
    ['turn_ended', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' }],
  ]) {
    // The list still has it: it was read just before the end
    const slow = held(lists(session()));
    screen = slow.get;
    await open();
    await connect();
    await send(type, end);
    await send('screen_session', session({ actions: 2 }));
    assert.ok(!strip(), `${type}, while the list is on its way`);
    await slow.go();
    assert.ok(!strip(), `${type}, once the list is here`);
    await send('screen_session', session({ actions: 3 }));
    assert.ok(!strip(), `${type}, later`);
    await send('screen_session', session({ turn_id: 't2' }));
    assert.ok(strip(), 'the bot’s next run shows');
    root.unmount();
    document.body.replaceChildren();
    sources.length = 0;
  }
});

test('Stop’s late answer ends only the turns it was pressed for: the bot’s next turn keeps its strip', () => {
  const run = (turn_id, actions = 1) => ({ agent_id: 'k1', turn_id, apps: ['TextEdit'], actions, waiting: false });
  let u = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', run('t1'));
  const pressed = s.turnsOf(u, 'k1');
  u = s.applyScreenEvent(u, 'screen_session_ended', { agent_id: 'k1', turn_id: 't1', reason: 'stopped', cleared_grants: [] });
  u = s.applyScreenEvent(u, 'turn_started', { kwant_id: 'k1', turn_id: 't2' });
  u = s.applyScreenEvent(u, 'screen_session', run('t2'));
  const yes = { ok: true, stopped: true, cleared: ['TextEdit'] };
  u = s.applyStopAnswer(u, 'k1', yes, pressed);
  u = s.applyScreenEvent(u, 'screen_session', run('t2', 2));
  assert.deepEqual(u.sessions.map((x) => [x.turnId, x.actions]), [['t2', 2]]);
  assert.ok(!('k1' in u.stopped), 'no "stopped" beside a strip that runs');
  // The first turn's end never came: the answer still ends it, and only it
  let v = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', run('t1'));
  v = s.applyStopAnswer(s.applyScreenEvent(v, 'screen_session', run('t2')), 'k1', yes, ['t1']);
  assert.deepEqual(v.sessions.map((x) => x.turnId), ['t2']);
  assert.ok(v.over.includes('t1'));
});
test('ends heard twice are kept once, and only the newest are kept', () => {
  const end = (u, t) => s.applyScreenEvent(s.applyScreenEvent(u, 'screen_session_ended', ended({ turn_id: t })), 'turn_ended', { turn_id: t });
  const u = Array.from({ length: 60 }, (_, i) => `t${i}`).reduce(end, s.NO_SCREEN_USE);
  assert.equal(u.over.length, 50);
  assert.equal(u.over.at(-1), 't59');
  assert.equal(u.over[0], 't10');
});

test('events it can’t read change nothing', () => {
  for (const [type, data] of [['screen_session', null], ['screen_session', { agent_id: 'k1' }], ['screen_session', []], ['screen_session_ended', {}], ['screen_session_paused', session()]]) {
    assert.equal(s.applyScreenEvent(s.NO_SCREEN_USE, type, data), s.NO_SCREEN_USE);
  }
  const odd = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', session({ apps: ['Notes', 4, null], actions: 'many', waiting: 'yes' })).sessions[0];
  assert.deepEqual([odd.apps, odd.actions, odd.waiting], [['Notes'], 0, false]);
  assert.equal(s.sessionLine(odd), 'Notes, no actions yet.');
});

test('guard: a server without these events shows no strip, no note and no gap', async () => {
  await open();
  await send('turn_started', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' });
  await send('turn_ended', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' });
  await connect();
  assert.ok(!document.querySelector('[data-screen-use]'));
  assert.equal(posts.length, 0);
});
