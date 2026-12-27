// A pre-push card shows where its push is now, also after the page missed a live event: the list is read again when
// live updates come back and when the window is in front again, and a replaced card leads to the push that counts.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><head><title>kwant</title></head><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.Image = dom.window.Image;
g.window.matchMedia = (q) => ({ matches: /min-width/.test(q), media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.CSS ??= { escape: (v) => String(v) };
/** The app's event streams, newest last; a test opens, drops and speaks on them. */
const streams = [];
g.EventSource = g.window.EventSource = class {
  constructor() { streams.push(this); }
  addEventListener() {}
  removeEventListener() {}
  close() {}
};

const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
/** What the server holds: the cards by id, and which of them its list has (all of them unless a test says so). */
let server = [];
let lists = 0;
const bot = (id, name) => ({ id, name, title: 'Producer', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const routes = {
  '/api/kwants': () => [bot('k_quant', 'Quant'), bot('k_pub', 'PressPrep')],
  '/api/channels': () => [{ id: 'ch1', name: 'general', kwant_ids: ['k_quant', 'k_pub'], created_at: '' }],
  '/api/engines': () => [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/settings': () => ({}),
  '/api/spaces/spc_default/dev_mode': () => ({ on: true, repo: 'acme/web', branch: 'main' }),
  '/api/spaces/spc_default/dev/prepush': () => (lists++, { cards: server }),
};
g.fetch = g.window.fetch = async (url, init) => {
  const u = new URL(String(url), 'http://localhost');
  if (u.pathname in routes) return json(routes[u.pathname]());
  const one = /^\/api\/dev\/prepush\/([^/]+)$/.exec(u.pathname);
  if (one) {
    const c = server.find((x) => x.id === one[1]);
    return c ? json(c) : json({ error: 'no such pre-push card' }, 404);
  }
  return json(init?.method === 'PUT' || init?.method === 'POST' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
  export * from './src/dev/prepush';
  export * as fx from './src/dev/prepushFixtures';
  export * from './src/components/dev/PrepushThread';
  export * from './src/components/dev/PrepushPointers';
  export { DevModeError, devStore } from './src/devMode';
  export { READ_LIMIT_MS } from './src/readWithin';
  export { REREAD_GAP_MS } from './src/threads';
`);
const { fx } = m;
const h = m.React.createElement;
const noop = () => {};
const card = (raw) => m.parsePrepush(raw);
const text = (el) => (el ? el.textContent.replace(/\s+/g, ' ').trim() : null);
const settle = async (n = 20) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const until = async (what, ok) => {
  const end = performance.now() + 5000;
  while (!ok()) {
    assert.ok(performance.now() < end, `waited for: ${what}`);
    await new Promise((r) => setTimeout(r, 5));
  }
};

// The clock moves only when a test says so; it starts at the real time.
const realNow = Date.now.bind(Date);
let ahead = 0;
Date.now = () => realNow() + ahead;

const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  mounted.clear();
  document.body.replaceChildren();
  shown(true);
  streams.length = 0;
  server = [];
  lists = 0;
});
const mount = async (C, props = {}) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(C, props));
  mounted.add(() => root.unmount());
  await settle();
  return host;
};
/** The tab shown or hidden, as the browser says it. */
function shown(yes) {
  Object.defineProperty(document, 'visibilityState', { value: yes ? 'visible' : 'hidden', configurable: true });
}

// The evening it happened: a push held at T0, pushed again 6 minutes later, cleared 3 minutes after that.
const T0 = realNow() - 3_600_000;
const MIN = 60_000;
const HELD = { ...fx.PP_BLOCKED, id: 'pp_old', space_id: 'spc_default', kwant_id: 'k_quant', branch: 'tilt-boss', created_at: T0, updated_at: T0 + MIN };
const REPLACED = { ...HELD, status: 'superseded', superseded_by: 'pp_new', updated_at: T0 + 6 * MIN + 5 };
const CLEARED = { ...fx.PP_CLEAR, id: 'pp_new', space_id: 'spc_default', kwant_id: 'k_quant', branch: 'tilt-boss', created_at: T0 + 6 * MIN, updated_at: T0 + 9 * MIN };
const phase = (host, id) => {
  const el = host.querySelector(`#prepush-${id}`);
  return el ? el.querySelector('[data-prepush-phase]')?.getAttribute('data-prepush-phase') : null;
};

const space = { id: 'spc_default', name: 'Default', icon: 'x', color: 'amber', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 2, ready_accounts: 1, unread: 0 } };
const openApp = async () => {
  m.devStore.setOn('spc_default', true);
  const host = await mount(m.SpaceApp, { space, spaces: [space], initialTarget: { botId: 'k_quant' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop });
  return host;
};

test('the app: live updates drop, the bot pushes again meanwhile, and the open chat catches up on reconnect', async () => {
  server = [HELD];
  const host = await openApp();
  await until('the first stream', () => streams.length === 1);
  streams[0].onopen(new Event('open'));
  await until('the held card', () => phase(host, 'pp_old') === 'P3');
  await settle();
  streams[0].onerror(new Event('error'));
  await until('a new stream', () => streams.length === 2);
  await settle();
  assert.equal(phase(host, 'pp_old'), 'P3');
  server = [CLEARED, REPLACED]; // its events went to nobody
  streams[1].onopen(new Event('open'));
  await until('the old card to say it was replaced', () => phase(host, 'pp_old') === 'SS');
  assert.equal(phase(host, 'pp_new'), 'P2b', 'the new card shows its own state, folded');
  assert.doesNotMatch(text(host), /is fixing it/);
});

test('the app: the window comes back to the front and the open chat catches up, with no event and no reconnect', async () => {
  server = [HELD];
  const host = await openApp();
  await until('the first stream', () => streams.length === 1);
  streams[0].onopen(new Event('open'));
  await until('the held card', () => phase(host, 'pp_old') === 'P3');
  await settle();
  server = [CLEARED, REPLACED];
  ahead += 60 * MIN;
  window.dispatchEvent(new Event('focus'));
  await until('the old card to say it was replaced', () => phase(host, 'pp_old') === 'SS');
  assert.equal(phase(host, 'pp_new'), 'P2b');
});

// ---------- The list on its own ----------

const gone = () => new m.DevModeError('no such pre-push card', 404);
/** The hook with a server the test writes: `list` and `get` answer from `held`, and every call is noted. */
const probe = async (first, over = {}) => {
  const box = { held: first, calls: [], state: null };
  const api = {
    list: async () => { box.calls.push('list'); return box.held.map(card); },
    get: async (id) => {
      box.calls.push(id);
      const c = box.held.find((x) => x.id === id);
      if (!c) throw gone();
      return card(c);
    },
    ...over,
  };
  const Probe = () => { box.state = m.usePrepushCards('spc_default', true, api); return null; };
  await mount(Probe);
  box.status = (id) => box.state.cards.find((c) => c.id === id)?.status;
  return box;
};
const back = () => window.dispatchEvent(new Event('focus'));
const event = (id) => window.dispatchEvent(new CustomEvent(m.PREPUSH_EVENT, { detail: { space_id: 'spc_default', id } }));
/** An answer the test gives by hand. */
const later = () => {
  let give, fail;
  const p = new Promise((a, b) => { give = a; fail = b; });
  return { p, give, fail };
};

test('list: the window back in front reads it again, at most once in 5 s', async () => {
  const s = await probe([HELD]);
  s.held = [CLEARED, REPLACED];
  back();
  await settle();
  assert.deepEqual(s.calls, ['list'], 'just read: not again at once');
  ahead += m.REREAD_GAP_MS;
  back();
  back();
  await settle();
  assert.deepEqual(s.calls, ['list', 'list']);
  assert.equal(s.status('pp_old'), 'superseded');
  assert.equal(s.status('pp_new'), 'clear');
  assert.equal(s.state.live.size, 0, 'cleared while nobody watched: folded, not shown as just now');
});

test('list: a tab shown again reads it again, a hidden one never', async () => {
  const s = await probe([HELD]);
  s.held = [CLEARED, REPLACED];
  ahead += 60 * MIN;
  shown(false);
  document.dispatchEvent(new Event('visibilitychange'));
  await settle();
  assert.deepEqual(s.calls, ['list']);
  shown(true);
  document.dispatchEvent(new Event('visibilitychange'));
  await settle();
  assert.equal(s.status('pp_old'), 'superseded');
});

test('list: asked for again while it loads, it is read once more after that', async () => {
  const waits = [];
  const s = await probe([HELD], { list: () => { const l = later(); waits.push(l); return l.p; } });
  assert.equal(waits.length, 1);
  s.state.reread();
  s.state.reread();
  await settle();
  assert.equal(waits.length, 1, 'one at a time');
  waits[0].give([card(HELD)]);
  await settle();
  assert.equal(waits.length, 2, 'the first answer may be from before the missed event');
  waits[1].give([card(CLEARED), card(REPLACED)]);
  await settle();
  assert.equal(waits.length, 2);
  assert.equal(s.status('pp_old'), 'superseded');
});

test('list: a read that never answers does not hold back the next one, and its late answer brings nothing old back', async (t) => {
  const waits = [];
  const s = await probe([HELD], { list: () => { const l = later(); waits.push(l); return l.p; } });
  waits[0].give([card(HELD)]);
  await settle();
  const real = window.setTimeout;
  let fire = null;
  window.setTimeout = (fn, ms, ...a) => (ms === m.READ_LIMIT_MS ? ((fire = fn), 0) : real.call(window, fn, ms, ...a));
  t.after(() => { window.setTimeout = real; });
  ahead += 60 * MIN;
  back();
  assert.equal(waits.length, 2);
  assert.ok(fire, 'the read has a limit');
  fire();
  back();
  assert.equal(waits.length, 3, 'read again');
  waits[2].give([card(CLEARED), card(REPLACED)]);
  await settle();
  waits[1].give([card(HELD)]);
  await settle();
  assert.equal(s.status('pp_old'), 'superseded');
  assert.equal(s.status('pp_new'), 'clear');
});

test('card: an answer overtaken by a newer one never puts the older state back', async () => {
  const waits = [];
  const s = await probe([HELD], { get: () => { const l = later(); waits.push(l); return l.p; } });
  event('pp_old');
  event('pp_old');
  waits[1].give(card(REPLACED));
  await settle();
  waits[0].give(card(HELD));
  await settle();
  assert.equal(s.status('pp_old'), 'superseded');
});

test('card: replaced by a push the page never heard of, that push is read too; one that is gone is asked for once', async () => {
  const s = await probe([HELD]);
  s.held = [CLEARED, REPLACED];
  event('pp_old');
  await settle();
  assert.equal(s.status('pp_new'), 'clear', "the new push's own event was missed");
  assert.deepEqual(s.calls, ['list', 'pp_old', 'pp_new']);

  const x = await probe([HELD]);
  x.held = [REPLACED];
  event('pp_old');
  await settle();
  event('pp_old');
  await settle();
  assert.equal(x.calls.filter((c) => c === 'pp_new').length, 1);
});

test('list: an open card too old for the list is read by itself', async () => {
  const s = await probe([HELD]);
  s.held = [REPLACED];
  const all = s.held;
  // The list holds the newest cards only; the old one is still there by its id.
  Object.defineProperty(s, 'held', { get: () => ({ map: () => [card(CLEARED)], find: (f) => all.find(f) }) });
  ahead += 60 * MIN;
  back();
  await settle();
  assert.equal(s.status('pp_old'), 'superseded');
});

test('guard: a card that clears while the page watches still says so', async () => {
  const s = await probe([{ ...fx.PP_CHECKING, id: 'pp_new', space_id: 'spc_default', updated_at: T0 }]);
  s.held = [CLEARED];
  event('pp_new');
  await settle();
  assert.ok(s.state.live.has('pp_new'));
});

// ---------- Where a card is drawn ----------

test('thread: a replaced card brings the push that counts, also when that card is older than the newest three', () => {
  const at = (id, n, over = {}) => card({ ...HELD, id, created_at: T0 + n, ...over });
  const revived = at('back', 0, { status: 'clear' });
  const cards = [revived, at('a', 1), at('b', 2), at('c', 3), at('d', 4, { status: 'superseded', superseded_by: 'back' })];
  assert.deepEqual(m.threadCards(cards, 'k_quant').map((c) => c.id), ['back', 'b', 'c', 'd']);
  assert.deepEqual(m.threadCards(cards.slice(0, 4), 'k_quant').map((c) => c.id), ['a', 'b', 'c'], 'else the newest three');
});

test("thread: the link to a push in another bot's chat opens it there", async () => {
  const theirs = card({ ...CLEARED, kwant_id: 'k_pub' });
  const old = card(REPLACED);
  const opened = [];
  const host = await mount(m.PrepushThread, { cards: [old], all: [old, theirs], bot: 'Quant', live: new Set(), onOpenCard: (c) => opened.push(c.id) });
  const link = host.querySelector('[data-superseded-by]');
  assert.ok(link, 'the replaced card has its link');
  link.click();
  await settle();
  assert.deepEqual(opened, ['pp_new']);
});

test('team chat: the line is about the push that counts, not the one it replaced', () => {
  const now = T0 + 12 * MIN;
  const line = (cards) => m.pointerLines(cards.map(card), ['k_quant'], now).lines.map((c) => c.id);
  const CHECKING = { ...CLEARED, status: 'checking', updated_at: T0 + 6 * MIN };
  assert.deepEqual(line([CHECKING, REPLACED]), ['pp_new']);
  assert.deepEqual(line([CLEARED, REPLACED]), ['pp_new']);
});
