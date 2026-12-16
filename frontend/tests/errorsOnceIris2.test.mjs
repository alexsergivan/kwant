// errors-once-iris PR 2 (Dec 7): the plain-words rows that waited on Pixel's shared block (errors-once-pixel PR 1,
// src/components/Message.tsx + src/plainWords.ts). Mira's audit rows IR-02 (pre-push "Ask … to try again" → 500),
// IR-04 (Needs you strip "Mark handled" → "database is locked") and IR-05 (Dev desk can't load: one place, plain
// headline, the load retry never hidden). Each test pins: one place, plain headline, raw text only behind Show
// details, and one retry.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo/dev', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'CustomEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
g.IS_REACT_ACT_ENVIRONMENT = false;

/** The server, per test: `route(method, url)` returns [status, body] or null for an empty 200. */
let route = () => null;
let calls = [];
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url);
  const method = init.method ?? 'GET';
  calls.push([method, u]);
  const r = route(method, u) ?? [200, u.includes('/dev/landed') ? { cards: [], rollup: { count: 0, areas: [] }, last_tag: null, last_merge: null } : u.includes('/dev/reviews') ? { cards: [] } : {}];
  return new Response(JSON.stringify(r[1]), { status: r[0], headers: { 'content-type': 'application/json' } });
};

const m = await loadBundled(`
  export * from './src/dev/prepush';
  export * as fx from './src/dev/prepushFixtures';
  export * as devFx from './src/dev/fixtures';
  export { PrepushCard } from './src/components/dev/PrepushCard';
  export { DevModeError, devStore, parseDevMode } from './src/devMode';
  export * as ask from './src/askHere';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { DevDeskView, DevDeskRow, deskStore, loadPlain, RESTART_TRY_MS, RESTART_TRIES } from './src/components/DevDesk';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const { fx } = m;
const h = m.createElement;

const settle = async (n = 20) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  mounted.clear();
  document.body.replaceChildren();
  route = () => null;
  calls = [];
  m.deskStore._reset();
  m.devStore._reset();
});
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(el);
  await settle();
  mounted.add(() => {
    root.unmount();
    host.remove();
  });
  return host;
};
const text = (el) => (el ? el.textContent.replace(/[^\S ]+/g, ' ').trim() : '');
const buttons = (host, t) => [...host.querySelectorAll('button')].filter((b) => text(b).startsWith(t));
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
/** What the block says out loud before Show details: headline and why. */
const said = (block) => `${text(block.querySelector('.kw-msg-head'))} ${text(block.querySelector('.kw-msg-why'))}`;
const RAW = /database is locked|HTTP \d{3}|Something went wrong|kwant is restarting \(|internal/;
// prepush-bots-fix: no "Ask Pike to try again" any more; the card's one press is the quiet Push anyway… form.
const pushAnyway = async (host, reason = 'the review engine is down today') => {
  await click(buttons(host, 'Push anyway')[0]);
  const area = host.querySelector('[data-override-form] textarea');
  Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set.call(area, reason);
  area.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  host.querySelector('[data-override-form]').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
};
const detailsOf = (block) => [...block.querySelectorAll('details.kw-msg-more')].find((d) => /Show details/.test(text(d.querySelector('summary'))));

// ------------------------------------------------------------------------------------- IR-02

for (const [raw, why] of [
  ['database is locked', 'kwant’s database was busy.'],
  ['Something went wrong (HTTP 500).', 'kwant hit an error. Show details has the log line.'],
]) {
  test(`IR-02: "Push anyway" fails with "${raw}": one plain block in the card, the form's button stays the one retry`, async () => {
    const onOverride = async () => {
      throw new m.DevModeError(raw, 500);
    };
    const c = m.parsePrepush(fx.PP_NEEDS_YOU);
    const host = await mount(h(m.PrepushCard, { card: c, bot: 'Pike', onOverride }));
    await pushAnyway(host);
    const blocks = host.querySelectorAll('[data-problem="prepush-action-failed"]');
    assert.equal(blocks.length, 1, 'one place');
    const block = blocks[0];
    assert.equal(block.getAttribute('role'), 'alert');
    assert.equal(text(block.querySelector('.kw-msg-head')), 'Couldn’t push it anyway.');
    assert.equal(text(block.querySelector('.kw-msg-why')), why);
    assert.doesNotMatch(said(block), RAW, 'raw text is never the headline or the why');
    const more = detailsOf(block);
    assert.ok(more, 'the raw text waits behind Show details');
    assert.equal(more.open, false);
    assert.match(text(more), new RegExp(raw.replace(/[()]/g, '\\$&')));
    assert.equal(block.querySelectorAll('button').length, 0, 'the block adds no second retry');
    assert.equal(buttons(host, 'Ask Pike').length, 0, 'prepush-bots-fix: no try-again button anywhere');
    assert.equal(host.querySelectorAll('[role="alert"]').length, 1, 'one alert');
  });
}


test('IR-02: a 409 ("This card moved on") is calm news in the server’s own words, never red', async () => {
  const moved = 'This card moved on in the meantime. It shows where it is now.';
  const onOverride = async () => {
    throw new m.DevModeError(moved, 409);
  };
  const host = await mount(h(m.PrepushCard, { card: m.parsePrepush(fx.PP_NEEDS_YOU), bot: 'Pike', onOverride }));
  await pushAnyway(host);
  const block = host.querySelector('[data-problem="prepush-action-failed"]');
  assert.ok(block);
  assert.equal(block.getAttribute('role'), 'status');
  assert.ok(block.classList.contains('kw-msg--info'));
  assert.equal(text(block.querySelector('.kw-msg-head')), moved);
  assert.equal(host.querySelectorAll('[role="alert"]').length, 0, 'nothing red');
});

// ------------------------------------------------------------------------------------- IR-04 / IR-18

const link = { thread_id: null, channel_id: null, direct_kwant_id: 'pike' };
const awayItem = (kind, over = {}) => ({
  kind, id: `${kind}-1`, kwant_id: 'pike', kwant_name: 'Pike', title: '', summary: 'Something needs you.', status: 'open',
  timestamp: '2026-12-07T10:00:00Z', link, ...over,
});

test('IR-04: "Mark handled" fails with "database is locked": plain words in the strip, raw behind Show details, no second button', async () => {
  const onDismiss = async () => {
    throw new Error('database is locked');
  };
  const host = await mount(h(m.NeedsYouStrip, { asks: [awayItem('delegation', { status: 'failed' })], onAction: async () => {}, onDismiss, onShow: async () => true }));
  await click(host.querySelector('[data-strip-dismiss]'));
  const box = host.querySelectorAll('[data-strip-error]');
  assert.equal(box.length, 1, 'one place');
  const block = box[0].querySelector('[data-problem="strip-mark-handled"]');
  assert.ok(block);
  assert.equal(text(block.querySelector('.kw-msg-head')), 'Couldn’t mark it handled.');
  assert.equal(text(block.querySelector('.kw-msg-why')), 'kwant’s database was busy.');
  assert.doesNotMatch(said(block), RAW);
  assert.match(text(detailsOf(block)), /database is locked/);
  assert.equal(block.querySelectorAll('button').length, 0, 'Mark handled itself is the one retry');
  assert.equal(buttons(host, 'Mark handled').length, 1);
});

test('IR-18 + IR-04: a failed "Run again" with an HTTP 500 says it plainly and names no second retry', async () => {
  const onAction = async () => {
    throw new Error('Something went wrong (HTTP 500).');
  };
  const host = await mount(h(m.NeedsYouStrip, { asks: [awayItem('routine_run', { status: 'error', routine_id: 'r1' })], onAction, onDismiss: async () => {}, onShow: async () => true }));
  const run = host.querySelector('[data-strip-action]') ?? buttons(host, 'Run again')[0];
  await click(run);
  const block = host.querySelector('[data-strip-error] [data-problem="strip-action-failed"]');
  assert.ok(block, 'the failure shows in the strip');
  assert.equal(text(block.querySelector('.kw-msg-head')), 'Couldn’t run it again.');
  assert.match(text(block.querySelector('.kw-msg-why')), /^kwant hit an error\. .*If it keeps failing, write to Pike\.$/);
  assert.doesNotMatch(said(block), RAW);
  assert.doesNotMatch(said(block), /Try again/);
  assert.equal(block.querySelectorAll('button').length, 0);
});

test('IR-04: an "already answered" or gone ask is calm news, never red', () => {
  const p = m.ask.failPlain('dismiss', { message: 'already answered', status: 409 }, 'Pike');
  assert.equal(p.tone, 'info');
  assert.equal(p.retry, false);
});

// ------------------------------------------------------------------------------------- IR-05

test('IR-05: the load words: a restart is calm with no button, a 500 is plain', () => {
  const r = m.loadPlain('kwant is restarting', 503);
  assert.deepEqual([r.kind, r.tone, r.head, r.retry], ['restarting', 'warn', 'kwant is restarting.', false]);
  const e = m.loadPlain('Something went wrong (HTTP 500).', 500);
  assert.equal(e.head, 'Couldn’t load the Dev desk.');
  assert.doesNotMatch(`${e.head} ${e.why}`, RAW);
  assert.equal(e.raw, 'Something went wrong (HTTP 500).');
});

const desk = () => h(m.DevDeskView, { spaceId: 'spc_demo', spaceName: 'Demo', now: m.devFx.FIXTURE_NOW });
const fails = (status, error) => (method, u) => (u.includes('/dev/landed') || u.includes('/dev/reviews') ? [status, { error }] : null);
const landedCalls = () => calls.filter(([, u]) => u.includes('/dev/landed')).length;

test('IR-05: the Dev desk can’t load: one plain block on the page with its one Try again; the sidebar row goes quiet', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  route = fails(500, 'database is locked');
  const host = await mount(desk());
  const blocks = host.querySelectorAll('[data-problem="devdesk-load"]');
  assert.equal(blocks.length, 1, 'one place on the page');
  const block = blocks[0];
  assert.equal(text(block.querySelector('.kw-msg-head')), 'Couldn’t load the Dev desk.');
  assert.equal(text(block.querySelector('.kw-msg-why')), 'kwant’s database was busy.');
  assert.doesNotMatch(said(block), RAW);
  assert.match(text(detailsOf(block)), /database is locked/);
  const again = [...block.querySelectorAll('button')];
  assert.deepEqual(again.map(text), ['Try again'], 'its one retry');
  const before = landedCalls();
  route = () => null;
  await click(again[0]);
  assert.equal(landedCalls(), before + 1, 'Try again loads the desk');
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 0, 'loaded: the block goes');

  // The sidebar row: "Couldn’t load" only while the page isn't open.
  m.deskStore._reset();
  route = fails(500, 'database is locked');
  const open = await mount(h(m.DevDeskRow, { spaceId: 'spc_demo', active: true, onOpen: () => {} }));
  assert.doesNotMatch(text(open), /Couldn’t load/, 'the page is the one place while it’s open');
  const closed = await mount(h(m.DevDeskRow, { spaceId: 'spc_demo', active: false, onOpen: () => {} }));
  assert.match(text(closed), /Couldn’t load/);
});

test('IR-05: an action’s failure never hides the load’s Try again (both say their own one thing)', () => {
  const dd = readFileSync(new URL('../src/components/DevDesk.tsx', import.meta.url), 'utf8');
  const at = dd.indexOf('data-dev-desk-problem');
  assert.ok(at > 0, 'the page has one problem area');
  const area = dd.slice(at, dd.indexOf('role="tabpanel"', at));
  assert.match(area, /\{desk\.error && \(\s*<PlainMessage[\s\S]*?problem="devdesk-load"[\s\S]*?retry=\{\{ label: 'Try again'/);
  assert.doesNotMatch(area, /!actionError/, 'the load retry doesn’t wait on the action');
  assert.match(area, /\{actionError && <PlainMessage error=\{plainError\(actionError\.err, \{ what: actionError\.what \}\)\} problem="devdesk-action" \/>\}/);
});

test('IR-05: "kwant is restarting" is calm amber with no button, and the page tries again by itself', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  route = fails(503, 'kwant is restarting');
  const host = await mount(desk());
  const block = host.querySelector('[data-problem="devdesk-load"]');
  assert.ok(block);
  assert.equal(block.getAttribute('role'), 'status', 'calm: kwant is handling it');
  assert.ok(block.classList.contains('kw-msg--warn'));
  assert.equal(text(block.querySelector('.kw-msg-head')), 'kwant is restarting.');
  assert.equal(block.querySelectorAll('button').length, 0);
  assert.equal(host.querySelectorAll('[role="alert"]').length, 0, 'nothing red');
  const before = landedCalls();
  route = () => null;
  await new Promise((r) => setTimeout(r, 5200));
  await settle();
  assert.ok(landedCalls() > before, 'it came back by itself');
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 0);
});

// ------------------------------------------------------------------------------------- Mira's check of #1838

test('M1: while the Dev desk can’t load, the header has no Refresh: the block’s Try again is the one retry', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  route = fails(500, 'database is locked');
  const host = await mount(desk());
  assert.ok(host.querySelector('[data-problem="devdesk-load"]'));
  assert.equal(host.querySelectorAll('[data-dev-refresh]').length, 0, 'not rendered, not just disabled');
  assert.equal(buttons(host, 'Try again').length, 1);
  route = () => null;
  await click(buttons(host, 'Try again')[0]);
  await settle();
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 0);
  assert.equal(host.querySelectorAll('[data-dev-refresh]').length, 1, 'Refresh is back once the desk loads');
});

// devdesk-gone-keeps-refresh (Rigel qa-pr2 F2): "This one is gone." has no Try again (retry false), so M1 must not hide
// the header Refresh then, or Reviews/Landed have nothing to click. A restart stays buttonless: it retries by itself.
test('M1 gone: a Dev desk load that 404s keeps the header Refresh, the one way forward', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  route = fails(404, 'Not found.');
  const host = await mount(desk());
  const blocks = host.querySelectorAll('[data-problem="devdesk-load"]');
  assert.equal(blocks.length, 1, 'one place on the page');
  assert.equal(text(blocks[0].querySelector('.kw-msg-head')), 'This one is gone.');
  assert.equal(blocks[0].querySelectorAll('button').length, 0, 'the block has no retry of its own');
  const refresh = host.querySelectorAll('[data-dev-refresh]');
  assert.equal(refresh.length, 1, 'the header keeps Refresh: never a dead end');
  const before = landedCalls();
  route = () => null;
  await click(refresh[0]);
  await settle();
  assert.equal(landedCalls(), before + 1, 'Refresh loads the desk');
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 0, 'loaded: the block goes');
});

// desk-guest-home-and-landed-empty (Rigel's "Seen, not blocking" on #2006): while the desk load block shows, the
// What landed empty under it ("Cards show up once there's a repo.", "Nothing new on main") must not say a second,
// contradicting thing. The not_connected empty keeps its Connect GitHub: that action may be the fix.
const devMode = (status) => m.devStore.set('spc_demo', m.parseDevMode({ on: true, repo: status === 'watching' ? 'acme/web' : null, branch: 'main', status, polled_at: '2026-12-13T06:00:00Z' }));
test('Landed: a desk load failure shows its block alone, no "Cards show up once there’s a repo." under it', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  devMode('no_repo');
  route = fails(404, 'Not found.');
  const host = await mount(desk());
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 1, 'the load block shows');
  assert.doesNotMatch(text(host), /Cards show up once there’s a repo\./, 'no repo empty under the load block');
  // Loaded again: the empty is back, the block is gone.
  route = () => null;
  await click(host.querySelector('[data-dev-refresh]'));
  await settle();
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 0);
  assert.match(text(host), /Cards show up once there’s a repo\./, 'with no error, the no-repo empty says why');
});

test('Landed: "Nothing new on main" goes while a reload fails, and comes back once it loads', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  devMode('watching');
  const host = await mount(desk());
  const emptyNow = text(host);
  assert.match(emptyNow, /Nothing new on main|No merges on main yet\./, 'loaded: the nothing-landed empty');
  route = fails(404, 'Not found.');
  await click(host.querySelector('[data-dev-refresh]'));
  await settle();
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 1, 'the load block shows');
  assert.doesNotMatch(text(host), /Nothing new on main|No merges on main yet\./, 'no "nothing landed" under the load block');
  route = () => null;
  await click(host.querySelector('[data-dev-refresh]'));
  await settle();
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 0);
  assert.match(text(host), /Nothing new on main|No merges on main yet\./, 'loaded again: the empty is back');
});

test('Landed: not_connected with a load failure keeps the Connect GitHub empty (an action that may be the fix)', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  devMode('not_connected');
  route = fails(404, 'Not found.');
  const host = await mount(desk());
  assert.equal(host.querySelectorAll('[data-problem="devdesk-load"]').length, 1);
  assert.equal(host.querySelectorAll('[data-dev-empty-connect]').length, 1, 'Connect GitHub stays');
});

test('M1 restarting: while "kwant is restarting" shows, the header has no Refresh (it comes back by itself)', async () => {
  localStorage.setItem('kwnt.dev.intro.spc_demo', '1');
  route = fails(503, 'kwant is restarting');
  const host = await mount(desk());
  assert.equal(text(host.querySelector('[data-problem="devdesk-load"] .kw-msg-head')), 'kwant is restarting.');
  assert.equal(host.querySelectorAll('[data-dev-refresh]').length, 0, 'no Refresh during a restart');
  // A retry in flight keeps the restart words up, so Refresh must not flash back while it loads.
  m.deskStore.load('spc_demo', null);
  assert.equal(host.querySelectorAll('[data-dev-refresh]').length, 0, 'still none while a try is loading');
  await settle();
  assert.equal(host.querySelectorAll('[data-dev-refresh]').length, 0);
});

test('S1: a restart retries every 5 s for at most 12 tries, then says plainly it hasn’t come back, with one Try again', () => {
  assert.equal(m.RESTART_TRY_MS, 5000);
  assert.equal(m.RESTART_TRIES, 12);
  const calm = m.loadPlain('kwant is restarting', 503);
  assert.equal(calm.tone, 'warn');
  const late = m.loadPlain('kwant is restarting', 503, true);
  assert.deepEqual([late.tone, late.head, late.why, late.retry], ['bad', 'kwant hasn’t come back yet.', 'It’s been over a minute. Try again, or check the server.', true]);
  assert.equal(late.raw, 'kwant is restarting');
  // Giving up only changes the restart words: a 500 stays a 500.
  assert.equal(m.loadPlain('Something went wrong (HTTP 500).', 500, true).head, 'Couldn’t load the Dev desk.');
  const dd = readFileSync(new URL('../src/components/DevDesk.tsx', import.meta.url), 'utf8');
  assert.match(dd, /restartTries >= RESTART_TRIES/, 'the timer stops at the cap');
});

test('F1 / prepush-bots-fix: the pre-push card has no violet primary any more; nothing on it is the ask', () => {
  const src = readFileSync(new URL('../src/components/dev/PrepushCard.tsx', import.meta.url), 'utf8');
  assert.doesNotMatch(src, /const PRIMARY =/);
  assert.doesNotMatch(src, /bg-accent/);
});
