// away-p1b-move-ui (Mira's p1-design §1-§3, p1b-contract.md): the Mac app's "Keep {space} running" move to the
// person's own kwant server. Helpers first (copy for every error code, the checklist, the tip's rules, the holo
// "Checked", reopening), then the real components rendered against faked 127.0.0.1 routes.
import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};
const opened = [];
dom.window.open = (url) => {
  opened.push(url);
  return null;
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * from './src/spaceMove';
  export { MoveTip, PlaceLine, MovedComposer, MovedInCard, SpaceMoveHost, resetMoveServers } from './src/components/SpaceMoveBits';
  export { default as MoveSpaceDialog } from './src/components/MoveSpaceDialog';
  export { SpaceSwitcher } from './src/components/Spaces';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import * as RX from 'react';
  import { ChannelHome } from './src/components/ChannelHome';
  import { BotHome } from './src/components/BotHome';
  export const channelHomeHtml = (p) => renderToStaticMarkup(RX.createElement(ChannelHome, p));
  export const botHomeHtml = (p) => renderToStaticMarkup(RX.createElement(BotHome, p));
`);
const h = m.React.createElement;
const settle = async (n = 20) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};

const W = { server: 'home-mini', space: 'Launch week' };
const memStore = () => {
  const d = new Map();
  return { getItem: (k) => (d.has(k) ? d.get(k) : null), setItem: (k, v) => d.set(k, String(v)), d };
};
const status = (o = {}) => ({
  state: 'none', move_id: null, server: null, started_at: null, waiting_for: [], rows_sent: false,
  files_done_bytes: 0, files_total_bytes: 0, counts: null, server_space_id: null, error: null, ...o,
});

// ---- Words ----

test('server names and lines: own name, else the host; reachability says only what we know', () => {
  assert.equal(m.serverName({ name: ' home-mini ', url: 'https://x.example' }), 'home-mini');
  assert.equal(m.serverName({ name: '', url: 'https://home-mini.example.net:8443/' }), 'home-mini.example.net');
  assert.equal(m.serverName(null), 'your server');
  assert.equal(m.shortHost('home-mini.example.net'), 'home-mini');
  assert.equal(m.shortHost('10.0.0.7'), '10.0.0.7');
  const s = { id: 's', url: 'https://h', name: 'home-mini', version: '0.12.0', reachable: true, signed_in: true, added_at: '', last_ok_at: null };
  assert.equal(m.serverLine(s), 'kwant 0.12.0, reachable');
  assert.equal(m.serverLine({ ...s, reachable: false }), 'kwant 0.12.0, not answering');
  assert.equal(m.serverLine({ ...s, signed_in: false }), 'kwant 0.12.0, signed out');
  assert.deepEqual(m.serverForUrl([s], 'https://h/'), { name: 'home-mini', server: s });
  assert.deepEqual(m.serverForUrl([], 'https://box.example.org/'), { name: 'box.example.org', server: null });
});

test('mbProgress and sizeLine: whole MB, one decimal under 10 MB', () => {
  assert.equal(m.mbProgress(140_000_000, 240_000_000), '140 of 240 MB');
  assert.equal(m.mbProgress(1_250_000, 4_000_000), '1.3 of 4 MB');
  assert.equal(m.mbProgress(-5, 4_000_000), '0 of 4 MB');
  assert.equal(m.mbProgress(9_000_000_000, 240_000_000), '240 of 240 MB');
  assert.equal(m.sizeLine(240_000_000), '240 MB');
  assert.equal(m.sizeLine(1_240_000_000), '1.2 GB');
  assert.equal(m.sizeLine(800_000), '800 KB');
  assert.equal(m.sizeLine(0), 'no files');
});

test('Add a server: each refused code gets its own line, link_used points at kwnt signin-link', () => {
  const codes = ['bad_link', 'unreachable', 'not_kwant', 'link_used', 'link_wrong'];
  const lines = codes.map((code) => m.addServerErrorCopy({ code }));
  assert.equal(new Set(lines).size, codes.length);
  assert.match(m.addServerErrorCopy({ code: 'link_used' }), /already used or has expired.*kwnt signin-link/);
  assert.doesNotMatch(m.addServerErrorCopy({ code: 'link_used' }), /Sign in another way below/);
  assert.equal(m.addServerErrorCopy({ code: 'internal', error: 'disk full' }), 'disk full');
  assert.equal(m.addServerErrorCopy({}), "Couldn't add that server. Try again.");
});

test('preview problems: Mira\'s copy, and only a name clash can be fixed here', () => {
  assert.equal(m.problemCopy({ code: 'too_old', error: '', server_version: '0.10.2', mac_version: '0.12.0' }, W), 'home-mini runs kwant 0.10.2. Update it to 0.12.0 or newer, then try again.');
  assert.equal(m.problemCopy({ code: 'name_clash', error: '' }, W), 'home-mini already has a space called Launch week. Rename one of them first.');
  assert.match(m.problemCopy({ code: 'unreachable', error: '' }, W), /^Can't reach home-mini/);
  assert.match(m.problemCopy({ code: 'signed_out', error: '' }, W), /new sign-in link/);
  assert.equal(m.problemCopy({ code: 'weird', error: 'raw' }, W), 'raw');
  assert.equal(m.fixableHere({ code: 'name_clash', error: '' }), true);
  assert.equal(m.fixableHere({ code: 'too_old', error: '' }), false);
});

test('screen 10: every job error code has a title, none says "error"', () => {
  const codes = ['name_clash', 'too_old', 'bad_archive', 'too_big', 'count_mismatch', 'changed_since_archive', 'unreachable', 'signed_out', 'interrupted', 'internal'];
  const titles = codes.map((code) => m.failureCopy({ state: 'failed', error: { code, error: 'x', server_version: '0.10', mac_version: '0.12' } }, W).title);
  assert.equal(new Set(titles).size, codes.length);
  for (const t of titles) assert.doesNotMatch(t, /error/i);
  assert.equal(
    m.failureCopy({ state: 'failed', error: { code: 'unreachable', error: '', files_done_bytes: 140_000_000, files_total_bytes: 240_000_000 } }, W).title,
    'home-mini stopped answering at 140 of 240 MB',
  );
  assert.deepEqual(m.failureCopy({ state: 'stopped', error: null }, W), { title: 'You stopped the move', meta: null });
});

// ---- Steps ----

test('stepForState: waiting..checking is step 3, done is 4, failed/stopped is the stopped screen', () => {
  assert.equal(m.stepForState('none'), 1);
  for (const s of ['waiting', 'pausing', 'uploading', 'checking']) assert.equal(m.stepForState(s), 3);
  assert.equal(m.stepForState('done'), 4);
  assert.equal(m.stepForState('failed'), 'stopped');
  assert.equal(m.stepForState('stopped'), 'stopped');
});

const marks = (rows) => rows.map((r) => `${r.key}:${r.mark}`).join(' ');

test('checklist: one row working at a time, keys row only when the space has keys', () => {
  const w = { ...W, keys: 2 };
  assert.equal(marks(m.checklist(status({ state: 'waiting', waiting_for: [{ kwant_id: 'k0', name: 'Fay' }, { kwant_id: 'k1', name: 'Ben' }] }), w)), 'paused:working rows:waiting files:waiting keys:waiting routines:waiting');
  assert.equal(m.checklist(status({ state: 'waiting', waiting_for: [{ kwant_id: 'k0', name: 'Fay' }, { kwant_id: 'k1', name: 'Ben' }] }), w)[0].meta, 'Fay and Ben are finishing a task first');
  assert.equal(marks(m.checklist(status({ state: 'uploading' }), w)), 'paused:done rows:working files:waiting keys:waiting routines:waiting');
  const up = m.checklist(status({ state: 'uploading', rows_sent: true, files_done_bytes: 60_000_000, files_total_bytes: 240_000_000 }), w);
  assert.equal(marks(up), 'paused:done rows:done files:working keys:waiting routines:waiting');
  assert.equal(up[2].meta, '60 of 240 MB');
  assert.equal(up[2].progress, 0.25);
  assert.equal(up[3].label, "2 keys: you'll enter them on home-mini");
  assert.equal(marks(m.checklist(status({ state: 'checking', rows_sent: true }), { ...W, keys: 0 })), 'paused:done rows:done files:done routines:working');
  assert.equal(marks(m.checklist(status({ state: 'done', rows_sent: true }), w)), 'paused:done rows:done files:done keys:done routines:done');
});

test('checklist on the stopped screen: the row that was working is the failed one', () => {
  const w = { ...W, keys: 0 };
  const failed = status({ state: 'failed', rows_sent: true, files_done_bytes: 140_000_000, files_total_bytes: 240_000_000, error: { code: 'unreachable', error: '', at: 'uploading' } });
  assert.equal(marks(m.checklist(failed, w)), 'paused:done rows:done files:failed routines:waiting');
  assert.equal(marks(m.checklist(status({ state: 'stopped' }), w)), 'paused:failed rows:waiting files:waiting routines:waiting');
  assert.equal(marks(m.checklist(status({ state: 'stopped', rows_sent: true }), w)), 'paused:done rows:done files:failed routines:waiting');
});

test('timeLeft only once the files have a pace', () => {
  const now = Date.parse('2026-12-06T10:00:30Z');
  const s = status({ state: 'uploading', rows_sent: true, started_at: '2026-12-06T10:00:00Z', files_total_bytes: 200, files_done_bytes: 100 });
  assert.equal(m.timeLeft(s, now), 'Less than a minute left.');
  assert.equal(m.timeLeft({ ...s, files_done_bytes: 20 }, now), 'About 5 minutes left.');
  assert.equal(m.timeLeft({ ...s, state: 'checking' }, now), null);
  assert.equal(m.timeLeft({ ...s, files_done_bytes: 0 }, now), null);
});

// ---- Done ----

test('the holo "Checked" is earned only by the count check', () => {
  assert.equal(m.earnedChecked(status({ state: 'done', counts: { bots: 7, messages: 1204, routines: 5 } })), true);
  assert.equal(m.earnedChecked(status({ state: 'done', counts: null })), false);
  assert.equal(m.earnedChecked(status({ state: 'done', counts: { bots: 7 } })), false);
  assert.equal(m.earnedChecked(status({ state: 'checking', counts: { bots: 7, messages: 1, routines: 0 } })), false);
  assert.equal(m.checkedLine({ bots: 7, messages: 1204, routines: 1 }, 'home-mini'), 'Checked on home-mini: 7 bots, 1,204 messages and 1 routine match.');
});

test('interim P1b copy: keeps working, composer placeholder, left to do', () => {
  assert.equal(m.keepsWorkingLine(W), 'Launch week keeps working on home-mini, even with this Mac off. Open it there to chat with its bots.');
  assert.equal(m.movedPlaceholder(W), 'Launch week runs on home-mini now. Open it there to send.');
  const preview = { header: { left_behind: { keys: [{ kind: 'env', name: 'STRIPE_KEY' }], tables: { llm_profiles: 2, mcp_servers: 0 }, folders: [], files: [] } } };
  assert.deepEqual(m.leftToDo(preview, 'home-mini').map((r) => [r.title, r.meta]), [
    ['Sign in to your AI accounts on home-mini', 'Until then, bots that use them wait and say so.'],
    ['Enter your STRIPE_KEY on home-mini', null],
  ]);
  const two = { header: { left_behind: { keys: [{ kind: 'env', name: 'OpenAI API key' }, { kind: 'channel', name: 'Shopify' }], tables: { llm_profiles: 0, mcp_servers: 0 }, folders: [], files: [] } } };
  assert.deepEqual(m.leftToDo(two, 'home-mini').map((r) => [r.title, r.meta]), [['Enter 2 saved keys on home-mini', 'OpenAI API key and Shopify']], 'design-check 4: the keys merge into one row');
  assert.deepEqual(m.leftToDo(null, 'x'), []);
  assert.equal(m.listNames(['Fay', 'Ben', 'Dana']), 'Fay, Ben and Dana');
});

test('whenLine and nextRoutine', () => {
  const now = new Date(2026, 11, 6, 20, 0);
  assert.equal(m.whenLine(new Date(2026, 11, 7, 9, 0).toISOString(), now), 'tomorrow at 9:00');
  assert.equal(m.whenLine(new Date(2026, 11, 6, 21, 30).toISOString(), now), 'today at 21:30');
  assert.equal(m.whenLine('nope', now), '');
  const r = m.nextRoutine([
    { name: 'off', enabled: false, next_run_at: '2026-12-07T01:00:00Z' },
    { name: 'later', enabled: true, next_run_at: '2026-12-08T09:00:00Z' },
    { name: 'soon', enabled: true, next_run_at: '2026-12-07T09:00:00Z' },
  ]);
  assert.equal(r.name, 'soon');
});

// ---- The tip ----

const LATE = "Ran late: kwant wasn't running at 9:00 on Sun 15 Mar (it ran at 9:42).";

test('tip: only P0 away notes, never the budget note', () => {
  assert.equal(m.isAwayNote(LATE), true);
  assert.equal(m.isAwayNote('Ran late: this computer was asleep at 9:00 on Sun 15 Mar.'), true);
  assert.equal(m.isAwayNote("Skipped: kwant wasn't running at 9:00 on Sun 15 Mar."), true);
  assert.equal(m.isAwayNote('Skipped: paused at its monthly budget.'), false);
  assert.equal(m.isAwayNote(null), false);
  assert.equal(m.noteTime(LATE), '9:00');
  assert.equal(m.tipRunId([{ id: 'a', note: null }, { id: 'b', note: LATE }, { id: 'c', note: LATE }]), 'b');
});

test('tip: Mac app only, not for a moved space, once per space', () => {
  const store = memStore();
  const base = { spaceId: 'spc_a', moved: null, note: LATE, desktop: true, store };
  assert.equal(m.shouldShowTip(base), true);
  assert.equal(m.shouldShowTip({ ...base, desktop: false }), false);
  assert.equal(m.shouldShowTip({ ...base, moved: { server_url: 'https://h' } }), false);
  assert.equal(m.shouldShowTip({ ...base, note: 'Skipped: paused at its monthly budget.' }), false);
  m.dismissTip('spc_a', store);
  assert.equal(m.shouldShowTip(base), false);
  assert.equal(m.shouldShowTip({ ...base, spaceId: 'spc_b' }), true);
});

test('opening from the tip dismisses it; from the menu it does not', () => {
  localStorage.clear();
  m.moveDialog.open({ spaceId: 'spc_menu', from: 'menu' });
  assert.equal(m.tipDismissed('spc_menu'), false);
  m.moveDialog.open({ spaceId: 'spc_tip', from: 'tip' });
  assert.equal(m.tipDismissed('spc_tip'), true);
  assert.deepEqual(m.moveDialog.get(), { spaceId: 'spc_tip', from: 'tip' });
  m.moveDialog.close();
  assert.equal(m.moveDialog.get(), null);
});

test('shouldReopen: a live move always, an ended one only if this Mac has not seen its end', () => {
  const store = memStore();
  assert.equal(m.shouldReopen('s', status({ state: 'uploading' }), store), true);
  assert.equal(m.shouldReopen('s', status({ state: 'none' }), store), false);
  assert.equal(m.shouldReopen('s', null, store), false);
  assert.equal(m.shouldReopen('s', status({ state: 'done', move_id: 'mv1' }), store), false);
  m.rememberMove('s', 'mv1', store);
  assert.equal(m.shouldReopen('s', status({ state: 'done', move_id: 'mv1' }), store), true);
  assert.equal(m.shouldReopen('s', status({ state: 'failed', move_id: 'mv0' }), store), false);
  m.forgetMove('s', store);
  assert.equal(m.shouldReopen('s', status({ state: 'done', move_id: 'mv1' }), store), false);
});

test('listServers reads the route\'s real shape { servers: [...] } (Rigel, qa at cdafc2fe)', async () => {
  const prev = globalThis.fetch;
  globalThis.fetch = async () => new Response(JSON.stringify({ servers: [{ id: 'srv1', name: 'home-mini', url: 'https://h', reachable: true }] }), { status: 200, headers: { 'Content-Type': 'application/json' } });
  assert.deepEqual((await m.moveApi.listServers()).map((s) => s.id), ['srv1']);
  globalThis.fetch = async () => new Response(JSON.stringify({}), { status: 200, headers: { 'Content-Type': 'application/json' } });
  assert.deepEqual(await m.moveApi.listServers(), []);
  globalThis.fetch = prev;
});

test('routes: only this Mac\'s 127.0.0.1 /api/move paths, errors keep their code', async () => {
  const seen = [];
  const prev = globalThis.fetch;
  globalThis.fetch = async (url, init = {}) => {
    seen.push(`${init.method} ${url}`);
    return new Response(JSON.stringify({ error: 'nope', code: 'link_used' }), { status: 400 });
  };
  await assert.rejects(() => m.moveApi.addServer('https://h/#code'), (e) => e instanceof m.MoveError && e.code === 'link_used' && e.status === 400 && e.message === 'nope');
  await m.moveApi.preview('spc a', 'srv1').catch(() => {});
  globalThis.fetch = prev;
  assert.deepEqual(seen, ['POST /api/move/servers', 'GET /api/spaces/spc%20a/move/preview?server=srv1']);
});

// ---- Rendered ----

const SPACE = { id: 'spc_lw', name: 'Launch week', icon: 'rocket', color: null, archived_at: null, created_at: '', moved: null, moved_in: null };
const SERVER = { id: 'srv1', url: 'https://home-mini.example.net/', name: 'home-mini', version: '0.12.0', reachable: true, signed_in: true, added_at: '', last_ok_at: null };
const KWANTS = ['Fay', 'Ben', 'Dana'].map((name, i) => ({ id: `k${i}`, name, avatar: null, color: null, mood: 'idle' }));
const PREVIEW = {
  header: {
    format: 1, kwant_version: '0.12.0',
    source: { space_id: 'spc_lw', name: 'Launch week', icon: 'rocket', color: null },
    counts: { bots: 3, threads: 4, messages: 1204, memories: 9, routines: 2, skills: 0, teams: 0, channels: 1, files: 12, file_bytes: 240_000_000 },
    left_behind: { keys: [{ kind: 'env', name: 'STRIPE_KEY' }], tables: { llm_profiles: 1, mcp_servers: 0 }, folders: [{ path: '~/Shop/exports', why: 'a folder on this Mac' }], files: [] },
  },
  server: SERVER, problems: [], running: [],
};

function routes(o) {
  const calls = [];
  globalThis.fetch = dom.window.fetch = async (url, init = {}) => {
    const u = String(url);
    calls.push(`${init.method ?? 'GET'} ${u}`);
    const json = (b, s = 200) => new Response(JSON.stringify(b), { status: s, headers: { 'Content-Type': 'application/json' } });
    if (u === '/api/move/servers' && (init.method ?? 'GET') === 'GET') return json({ servers: o.servers ?? [SERVER] });
    if (u === '/api/move/servers') return o.add ? o.add(JSON.parse(init.body)) : json(SERVER);
    if (u.includes('/move/preview')) return json(o.preview ?? PREVIEW);
    if (u.endsWith('/move/start')) return json({ move_id: 'mv1' });
    if (u.endsWith('/move/status')) return json(o.status());
    if (u.endsWith('/move/stop')) return o.stop ? o.stop(json) : json(null);
    if (u.endsWith('/move/now')) return o.now ? o.now(json) : json(null);
    if (u === '/api/routines') return json([{ id: 'r1', name: 'Morning digest', enabled: true, next_run_at: '2026-12-07T09:00:00Z', kwant_id: 'k0' }]);
    return json([]);
  };
  return calls;
}

function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(el);
  return { host, unmount: () => (root.unmount(), host.remove()) };
}
const click = (el) => el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));

test('dialog: server step → what moves (keys listed, no move back) → moving → Done with one holo Checked', async () => {
  localStorage.clear();
  let st = status();
  const calls = routes({ status: () => st });
  const { host, unmount } = mount(h(m.MoveSpaceDialog, { space: SPACE, kwants: KWANTS, onClose() {}, onMoved() {} }));
  await settle();
  const dialog = host.querySelector('[data-move-dialog]');
  assert.ok(dialog, 'the dialog renders');
  assert.equal(dialog.getAttribute('data-move-step'), '1');
  assert.match(host.textContent, /Keep Launch week running/);
  assert.ok(host.querySelector('[data-server-id="srv1"][aria-checked="true"]'));

  click(host.querySelector('[data-move-continue]'));
  await settle();
  assert.equal(host.querySelector('[data-move-step]').getAttribute('data-move-step'), '2');
  assert.match(host.textContent, /STRIPE_KEY/);
  assert.match(host.textContent, /You'll enter it again on home-mini after the move. The last step lists it./);
  assert.match(host.textContent, /AI accounts signed in on this Mac/, 'design-check 6: folders have their own rows');
  assert.match(host.textContent, /A folder on this Mac\. Bots on home-mini can't open it\./, 'design-check 5: capitalised');
  assert.doesNotMatch(host.textContent, /move it back/i);
  assert.equal(host.querySelectorAll('[role="radiogroup"] [role="radio"]').length === 0 || !host.querySelector('[data-move-keys] [role="radio"]'), true, 'keys: no segmented control in P1b');

  st = status({ state: 'uploading', move_id: 'mv1', rows_sent: true, files_done_bytes: 60_000_000, files_total_bytes: 240_000_000, server: { id: 'srv1', name: 'home-mini', url: SERVER.url } });
  click(host.querySelector('[data-move-start]'));
  await settle();
  assert.ok(calls.includes('POST /api/spaces/spc_lw/move/start'));
  assert.equal(localStorage.getItem('kwant:move-seen:spc_lw'), 'mv1');
  await new Promise((r) => setTimeout(r, 1100));
  await settle();
  assert.equal(host.querySelector('[data-move-step]').getAttribute('data-move-step'), '3');
  assert.match(host.querySelector('[data-move-checklist]').textContent, /60 of 240 MB/);
  assert.ok(host.querySelector('[role="progressbar"]'));
  assert.equal(host.querySelectorAll('[data-move-checked]').length, 0, 'no holo before the check');

  st = status({ state: 'done', move_id: 'mv1', rows_sent: true, files_done_bytes: 240_000_000, files_total_bytes: 240_000_000, counts: { bots: 3, messages: 1204, routines: 2 }, server: { id: 'srv1', name: 'home-mini', url: SERVER.url } });
  await new Promise((r) => setTimeout(r, 1100));
  await settle();
  assert.equal(host.querySelector('[data-move-step]').getAttribute('data-move-step'), '4');
  assert.equal(host.querySelectorAll('[data-move-checked]').length, 1, 'exactly one holo Checked');
  assert.match(host.textContent, /Launch week keeps working on home-mini, even with this Mac off/);
  assert.match(host.textContent, /Sign in to your AI accounts on home-mini/);
  assert.match(host.querySelector('[data-move-open]').textContent, /Open on home-mini/);
  assert.equal([...host.querySelectorAll('button')].filter((b) => /Open/.test(b.textContent)).length, 1, 'design-check 4: one Open button, no per-row ones');
  assert.doesNotMatch(host.textContent, /Move it back/);
  assert.equal(localStorage.getItem('kwant:move-seen:spc_lw'), '', 'the end was seen');
  unmount();
});

test('dialog: a spent link says so inline, Continue stays put', async () => {
  localStorage.clear();
  routes({
    servers: [],
    status: () => status(),
    add: () => new Response(JSON.stringify({ error: 'used', code: 'link_used' }), { status: 400 }),
  });
  const { host, unmount } = mount(h(m.MoveSpaceDialog, { space: SPACE, kwants: KWANTS, onClose() {}, onMoved() {} }));
  await settle();
  const input = host.querySelector('input[type="url"], input[type="text"]');
  assert.ok(input, 'with no servers, the link field shows');
  const set = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set;
  set.call(input, 'https://home-mini.example.net/signin#abc');
  input.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  click(host.querySelector('[data-move-continue]'));
  await settle();
  const err = host.querySelector('[data-move-link-error]');
  assert.ok(err);
  assert.equal(err.getAttribute('role'), 'alert');
  assert.match(err.textContent, /kwnt signin-link/);
  assert.doesNotMatch(err.textContent, /`/);
  assert.equal(err.querySelector('code')?.textContent, 'kwnt signin-link');
  assert.match(err.querySelector('code').className, /whitespace-nowrap/, 'design-check 7: the chip never breaks');
  assert.equal(host.querySelector('#move-link-hint'), null, 'design-check 7: the help line hides while the error shows');
  assert.equal(host.querySelector('[data-move-step]').getAttribute('data-move-step'), '1');
  unmount();
});

test('dialog: a failed move opens on the stopped screen with Try again', async () => {
  localStorage.clear();
  routes({ status: () => status({ state: 'failed', move_id: 'mv2', rows_sent: true, files_done_bytes: 140_000_000, files_total_bytes: 240_000_000, server: { id: 'srv1', name: 'home-mini', url: SERVER.url }, error: { code: 'unreachable', error: '', at: 'uploading', files_done_bytes: 140_000_000, files_total_bytes: 240_000_000 } }) });
  const { host, unmount } = mount(h(m.MoveSpaceDialog, { space: SPACE, kwants: KWANTS, onClose() {}, onMoved() {} }));
  await settle(40);
  assert.equal(host.querySelector('[data-move-step]').getAttribute('data-move-step'), 'stopped');
  assert.match(host.textContent, /The move stopped/);
  assert.match(host.textContent, /home-mini stopped answering at 140 of 240 MB/);
  assert.ok(host.querySelector('[data-move-retry]'));
  unmount();
});

// ---- Step 3's two buttons say when they fail (move-dialog-buttons-say-when-they-fail) ----

const ON_HOME_MINI = { id: 'srv1', name: 'home-mini', url: SERVER.url };
const uploading = () => status({ state: 'uploading', move_id: 'mv1', rows_sent: true, files_done_bytes: 60_000_000, files_total_bytes: 240_000_000, server: ON_HOME_MINI });
const waiting = () => status({ state: 'waiting', move_id: 'mv1', waiting_for: [{ kwant_id: 'k0', name: 'Fay' }], server: ON_HOME_MINI });
const moved = () => status({ state: 'done', move_id: 'mv1', rows_sent: true, files_done_bytes: 240_000_000, files_total_bytes: 240_000_000, counts: { bots: 3, messages: 1204, routines: 2 }, server: ON_HOME_MINI });
const keptHere = () => status({ state: 'stopped', move_id: 'mv1', rows_sent: true, files_done_bytes: 60_000_000, files_total_bytes: 240_000_000, server: ON_HOME_MINI });
/** Waits for the dialog's own once-a-second poll to show something; no fixed delay to be too short on a slow machine. */
const until = async (what, fn) => {
  const end = Date.now() + 10_000;
  while (!fn()) {
    assert.ok(Date.now() < end, `never happened: ${what}`);
    await new Promise((r) => setTimeout(r, 20));
  }
};
/** A route answer the test lets go when it wants to. */
const held = () => {
  let release;
  const answer = new Promise((r) => (release = r));
  return { answer, release };
};
const moving = async (o) => {
  localStorage.clear();
  const calls = routes(o);
  const { host, unmount } = mount(h(m.MoveSpaceDialog, { space: SPACE, kwants: KWANTS, onClose() {}, onMoved() {} }));
  await until('step 3 opens', () => host.querySelector('[data-move-step="3"] [data-move-stop]'));
  const step = () => host.querySelector('[data-move-step]').getAttribute('data-move-step');
  const alert = () => host.querySelector('[role="alert"]')?.textContent ?? null;
  const stopBtn = () => host.querySelector('[data-move-stop]');
  const nowBtn = () => [...host.querySelectorAll('button')].find((b) => /^\s*Move now\s*$/.test(b.textContent));
  const sent = (tail) => calls.filter((c) => c === `POST /api/spaces/spc_lw/move/${tail}`).length;
  return { host, unmount, step, alert, stopBtn, nowBtn, sent };
};
const BROKE = "kwant couldn't stop the move. Try again.";

test('moving: Stop that fails says the server\'s sentence, and pressing again clears it', async () => {
  let answer = (json) => json({ error: BROKE, code: 'internal' }, 500);
  const d = await moving({ status: uploading, stop: (json) => answer(json) });
  assert.equal(d.alert(), null);
  const shown = [];
  const proto = dom.window.Element.prototype;
  const scroll = proto.scrollIntoView;
  proto.scrollIntoView = function () {
    shown.push(this.getAttribute('role'));
  };
  click(d.stopBtn());
  await settle();
  proto.scrollIntoView = scroll;
  assert.equal(d.alert(), BROKE);
  assert.ok(shown.includes('alert'), 'a short window scrolls to the line');
  assert.equal(d.stopBtn().getAttribute('aria-disabled'), null, 'it can be pressed again');
  const wait = held();
  answer = () => wait.answer;
  click(d.stopBtn());
  await settle();
  assert.equal(d.sent('stop'), 2);
  assert.equal(d.alert(), null, 'the old error goes when the button is pressed again');
  wait.release(new Response('null'));
  await settle();
  d.unmount();
});

test('moving: Stop shows it is working, and a second press sends nothing', async () => {
  const wait = held();
  const d = await moving({ status: uploading, stop: () => wait.answer });
  click(d.stopBtn());
  await settle();
  assert.equal(d.sent('stop'), 1);
  assert.equal(d.stopBtn().getAttribute('aria-disabled'), 'true');
  assert.ok(d.stopBtn().querySelector('.kw-move-spin'), 'the spinner');
  click(d.stopBtn());
  await settle();
  assert.equal(d.sent('stop'), 1, 'one request');
  wait.release(new Response('null'));
  await settle();
  assert.equal(d.stopBtn().getAttribute('aria-disabled'), null);
  d.unmount();
});

test('moving: Stop too late is no error; the next check opens Done', async () => {
  let st = uploading();
  const d = await moving({
    status: () => st,
    stop: (json) => {
      st = moved();
      return json({ error: 'The move is done; the space runs on the server now.', code: 'too_late' }, 409);
    },
  });
  click(d.stopBtn());
  await settle();
  assert.equal(d.alert(), null);
  await until('Done', () => d.step() === '4');
  assert.equal(d.alert(), null);
  d.unmount();
});

test('moving: not_running and not_waiting are races too, no error line', async () => {
  const d = await moving({
    status: waiting,
    now: (json) => json({ error: "The move isn't waiting for anything.", code: 'not_waiting' }, 409),
    stop: (json) => json({ error: 'No move runs for this space.', code: 'not_running' }, 409),
  });
  click(d.nowBtn());
  await settle();
  assert.equal(d.sent('now'), 1);
  assert.equal(d.alert(), null);
  click(d.stopBtn());
  await settle();
  assert.equal(d.sent('stop'), 1);
  assert.equal(d.alert(), null);
  d.unmount();
});

test('moving: Move now that fails says so, and never blocks Stop', async () => {
  const wait = held();
  const d = await moving({ status: waiting, now: () => wait.answer });
  click(d.nowBtn());
  await settle();
  assert.equal(d.nowBtn().getAttribute('aria-disabled'), 'true');
  click(d.nowBtn());
  await settle();
  assert.equal(d.sent('now'), 1, 'one request');
  assert.equal(d.stopBtn().getAttribute('aria-disabled'), null, 'a pending Move now leaves Stop alone');
  wait.release(new Response(JSON.stringify({ error: "Fay's task didn't stop.", code: 'internal' }), { status: 500 }));
  await settle();
  assert.equal(d.alert(), "Fay's task didn't stop.");
  click(d.stopBtn());
  await settle();
  assert.equal(d.sent('stop'), 1, 'Stop still works');
  assert.equal(d.alert(), null);
  d.unmount();
});

test('moving: kwant not answering at all reads as a sentence, not a TypeError', async () => {
  const d = await moving({ status: uploading, stop: () => Promise.reject(new TypeError('Failed to fetch')) });
  click(d.stopBtn());
  await settle();
  assert.equal(d.alert(), 'Couldn’t reach kwant.');
  d.unmount();
});

test('moving: an error from step 3 is gone on Done', async () => {
  let st = uploading();
  const d = await moving({ status: () => st, stop: (json) => json({ error: BROKE, code: 'internal' }, 500) });
  click(d.stopBtn());
  await settle();
  assert.equal(d.alert(), BROKE);
  st = moved();
  await until('Done', () => d.step() === '4');
  await settle();
  assert.equal(d.alert(), null);
  d.unmount();
});

test('moving: an answer that comes after step 3 ended changes nothing', async () => {
  let st = uploading();
  const wait = held();
  const d = await moving({ status: () => st, stop: () => wait.answer });
  click(d.stopBtn());
  await settle();
  st = keptHere();
  await until('the stopped screen', () => d.step() === 'stopped');
  wait.release(new Response(JSON.stringify({ error: BROKE, code: 'internal' }), { status: 500 }));
  await settle();
  assert.equal(d.alert(), null);
  // Try again: the new move's Stop starts fresh
  st = uploading();
  click(d.host.querySelector('[data-move-retry]'));
  await until('step 3 again', () => d.step() === '3' && d.stopBtn());
  assert.equal(d.stopBtn().getAttribute('aria-disabled'), null);
  assert.equal(d.alert(), null);
  d.unmount();
});

test('the tip: copy, Not now, and starting the flow', async () => {
  localStorage.clear();
  let notNow = 0;
  const { host, unmount } = mount(h(m.MoveTip, { space: SPACE, routine: 'Morning digest', note: LATE, onNotNow: () => notNow++ }));
  await settle();
  assert.match(host.textContent, /Keep this space running while your Mac is off/);
  assert.match(host.textContent, /so Morning digest goes out at 9:00 even with this Mac closed\./);
  assert.doesNotMatch(host.textContent, /This Mac then shows/, 'design-check 1: no P1c promise');
  assert.match(host.textContent, /Shown once\. It's always in the space menu\./);
  assert.ok(host.querySelector('[data-pixel-server]'), 'the kit pixel server icon');
  const [go, later] = host.querySelectorAll('button');
  click(later);
  assert.equal(notNow, 1);
  click(go);
  assert.deepEqual(m.moveDialog.get(), { spaceId: 'spc_lw', from: 'tip' });
  assert.equal(m.tipDismissed('spc_lw'), true);
  m.moveDialog.close();
  unmount();
});

test('afterwards: place line and its details, composer off, phone card', async () => {
  const moved = { ...SPACE, moved: { server_url: SERVER.url, server_space_id: 'spc_srv', moved_at: '2026-12-05T18:40:00Z' } };
  const a = mount(h(m.PlaceLine, { space: moved, servers: [SERVER] }));
  await settle();
  const line = a.host.querySelector('[data-place-line]');
  assert.equal(line.getAttribute('aria-label'), 'Launch week runs on home-mini. Open details');
  assert.match(line.textContent, /Runs on home-mini/);
  click(line);
  await settle();
  const pop = a.host.querySelector('[data-place-details]');
  assert.ok(pop);
  assert.match(pop.textContent, /Reachable/);
  assert.match(pop.textContent, /home-mini, kwant 0\.12\.0/);
  assert.doesNotMatch(pop.textContent, /Move it back/);
  click([...pop.querySelectorAll('button')].find((b) => /Open home-mini in a browser/.test(b.textContent)));
  assert.equal(opened.at(-1), SERVER.url);
  a.unmount();

  const b = mount(h(m.MovedComposer, { space: moved, servers: [SERVER] }));
  await settle();
  assert.equal(b.host.querySelector('textarea').getAttribute('placeholder'), 'Launch week runs on home-mini now. Open it there to send.');
  assert.equal(b.host.querySelector('[aria-label="Send"]').getAttribute('aria-disabled'), 'true');
  assert.match(b.host.querySelector('[data-moved-open]').textContent, /Open home-mini in a browser/);
  const box = b.host.querySelector('.kw-composer');
  assert.doesNotMatch(box.className, /opacity-/, 'design-check 8: not faded');
  assert.match(box.className, /max-w-4xl/);
  assert.match(box.className, /mx-auto/);
  assert.match(box.querySelector('span').className, /text-ink2/);
  // composer-label-and-move-wrap: two lines on phones, so "Open it there to send." isn't cut off; one line from sm up.
  assert.match(box.querySelector('span').className, /line-clamp-2/);
  assert.match(box.querySelector('span').className, /sm:truncate/);
  assert.match(b.host.querySelector('[data-moved-open]').parentElement.className, /max-w-4xl/);
  b.unmount();

  const c = mount(h(m.MovedInCard, { space: SPACE, server: 'home-mini' }));
  await settle();
  assert.equal(c.host.querySelector('[data-moved-in-card] p').textContent, 'It keeps working while your Mac is off.');
  c.unmount();
});

test('the host: Mac app only, and it reopens a move in flight', async () => {
  localStorage.clear();
  m.moveDialog.close();
  routes({ status: () => status({ state: 'uploading', move_id: 'mv1', server: { id: 'srv1', name: 'home-mini', url: SERVER.url } }) });
  const web = mount(h(m.SpaceMoveHost, { space: SPACE, kwants: KWANTS, onMoved() {} }));
  await settle(40);
  assert.equal(m.moveDialog.get(), null, 'a browser never opens it');
  web.unmount();
  window.__KWANT_APP__ = 'mac';
  const mac = mount(h(m.SpaceMoveHost, { space: SPACE, kwants: KWANTS, onMoved() {} }));
  await settle(60);
  assert.deepEqual(m.moveDialog.get(), { spaceId: 'spc_lw', from: 'reopen' });
  mac.unmount();
  m.moveDialog.close();
  delete window.__KWANT_APP__;
});

test('space menu: "Keep running while this Mac is off" in the Mac app for a space still here, opens the dialog', async () => {
  localStorage.clear();
  routes({ status: () => status() });
  const noop = () => {};
  const props = (spaces, extra = {}) => ({ spaces, currentId: 'spc_lw', onSwitch: noop, onCreate: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onClose: noop, sheet: false, ...extra });
  const web = mount(h(m.SpaceSwitcher, props([SPACE])));
  await settle();
  assert.equal(web.host.querySelector('[data-space-move]'), null, 'not in a browser');
  web.unmount();
  window.__KWANT_APP__ = 'mac';
  const mac = mount(h(m.SpaceSwitcher, props([SPACE])));
  await settle();
  const item = mac.host.querySelector('[data-space-move]');
  assert.ok(item);
  assert.match(item.textContent, /Keep running while this Mac is off/);
  assert.match(item.textContent, /Move it to your kwant server/);
  click(item);
  assert.deepEqual(m.moveDialog.get(), { spaceId: 'spc_lw', from: 'menu' });
  m.moveDialog.close();
  mac.unmount();
  const moved = { ...SPACE, moved: { server_url: SERVER.url, server_space_id: 'x', moved_at: '2026-12-05T18:40:00Z' } };
  const after = mount(h(m.SpaceSwitcher, props([moved])));
  await settle();
  assert.equal(after.host.querySelector('[data-space-move]'), null, 'a moved space has no move item');
  assert.match(after.host.querySelector('[data-space-second]')?.textContent ?? '', /runs on home-mini/);
  after.unmount();
  delete window.__KWANT_APP__;
});

test('a name clash: the new name is checked with the server (&name=) and sent with the move', async () => {
  localStorage.clear();
  const clash = { ...PREVIEW, problems: [{ code: 'name_clash', error: 'taken' }] };
  const calls = routes({ status: () => status(), preview: clash });
  const { host, unmount } = mount(h(m.MoveSpaceDialog, { space: SPACE, kwants: KWANTS, onClose() {}, onMoved() {} }));
  await settle();
  click(host.querySelector('[data-move-continue]'));
  await settle();
  assert.match(host.querySelector('[data-move-problem]').textContent, /already has a space called Launch week/);
  const input = [...host.querySelectorAll('input')].find((i) => i.type !== 'radio');
  assert.ok(input, 'the name field shows');
  const set = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set;
  set.call(input, 'Launch week (Mac)');
  input.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  routes({ status: () => status(), preview: PREVIEW }).forEach(() => {});
  const seen = [];
  const prev = globalThis.fetch;
  globalThis.fetch = dom.window.fetch = async (url, init = {}) => {
    seen.push({ url: String(url), body: init.body });
    return prev(url, init);
  };
  click(host.querySelector('[data-move-continue]'));
  await settle();
  assert.ok(seen.some((c) => c.url.includes('/move/preview?server=srv1&name=Launch%20week%20(Mac)')), 'preview asked with the new name');
  assert.equal(host.querySelector('[data-move-step]').getAttribute('data-move-step'), '2');
  click(host.querySelector('[data-move-start]'));
  await settle();
  const start = seen.find((c) => c.url.endsWith('/move/start'));
  assert.deepEqual(JSON.parse(start.body), { server: 'srv1', name: 'Launch week (Mac)', when_idle: true });
  assert.ok(calls.length > 0);
  globalThis.fetch = dom.window.fetch = prev;
  unmount();
});

// ---- While a move waits: the busy bots by name, and a way out when kwant lost the move (move-window-names-busy-bots) ----

test('checklist: the waiting line names the bots the server sends as { kwant_id, name }', () => {
  const line = (waiting_for) => m.checklist(status({ state: 'waiting', waiting_for }), { ...W, keys: 0 })[0].meta;
  assert.equal(line([{ kwant_id: 'k0', name: 'Fay' }, { kwant_id: 'k1', name: 'Ben' }]), 'Fay and Ben are finishing a task first');
  assert.equal(line([{ kwant_id: 'k0', name: 'Fay' }]), 'Fay is finishing a task first');
  assert.equal(line([{ kwant_id: 'k0', name: 'Fay' }, { kwant_id: 'k1', name: '' }, { kwant_id: 'k2' }]), 'Fay is finishing a task first', 'a bot with no name is left out');
  assert.equal(line([]), null);
});

const FIVE = ['Fay', 'Ben', 'Dana', 'Hal', 'Gus'].map((name, i) => ({ id: `k${i}`, name, avatar: null, color: null, mood: 'idle' }));
const jobOnHomeMini = (o) => status({ move_id: 'mv1', server: { id: 'srv1', name: 'home-mini', url: SERVER.url }, ...o });
/** Opens the dialog and starts a move. `poll()` is the dialog's once-a-second check, run by hand: no real waiting. */
async function startedMove({ kwants = FIVE, preview = PREVIEW, first }) {
  localStorage.clear();
  const now = { status: status(), preview, closed: 0 };
  const calls = routes({ status: () => now.status, get preview() { return now.preview; } });
  const polls = new Map();
  const { setInterval: realSet, clearInterval: realClear } = dom.window;
  let id = 0;
  dom.window.setInterval = (fn) => (polls.set(--id, fn), id);
  dom.window.clearInterval = (i) => polls.delete(i);
  const { host, unmount } = mount(h(m.MoveSpaceDialog, { space: SPACE, kwants, onClose: () => now.closed++, onMoved() {} }));
  await settle();
  click(host.querySelector('[data-move-continue]'));
  await settle();
  now.status = first;
  click(host.querySelector('[data-move-start]'));
  await settle();
  const step = () => host.querySelector('[data-move-step]').getAttribute('data-move-step');
  assert.equal(step(), '3');
  assert.equal(polls.size, 1, 'one status check runs');
  return {
    host, now, calls, step, polls,
    poll: async () => {
      for (const fn of [...polls.values()]) fn();
      await settle();
    },
    end: () => {
      unmount();
      dom.window.setInterval = realSet;
      dom.window.clearInterval = realClear;
    },
  };
}
/** The bots at the top, by the name each avatar's tooltip starts with. */
const drawn = (host) => [...host.querySelectorAll('[data-move-head] [data-move-crew] .kw-avatar')].map((e) => e.getAttribute('title').split(' ')[0]);

test('dialog: a waiting move names and draws the bot it waits for, not the ones busy at the preview', async () => {
  const d = await startedMove({
    preview: { ...PREVIEW, running: FIVE.slice(0, 3).map((k) => ({ kwant_id: k.id, name: k.name })) },
    first: jobOnHomeMini({ state: 'waiting', waiting_for: [{ kwant_id: 'k4', name: 'Gus' }] }),
  });
  assert.match(d.host.querySelector('[data-move-checklist]').textContent, /Gus is finishing a task first/);
  assert.doesNotMatch(d.host.innerHTML, /\[object Object\]/);
  assert.deepEqual(drawn(d.host), ['Gus']);
  d.end();
});

test('dialog: a waiting move draws a bot outside the first three, and only it when two share a name', async () => {
  const twins = FIVE.map((k) => (k.id === 'k1' ? { ...k, name: 'Gus' } : k));
  const d = await startedMove({ kwants: twins, first: jobOnHomeMini({ state: 'waiting', waiting_for: [{ kwant_id: 'k4', name: 'Gus' }] }) });
  assert.match(d.host.querySelector('[data-move-checklist]').textContent, /Gus is finishing a task first/);
  assert.doesNotMatch(d.host.innerHTML, /\[object Object\]/);
  assert.deepEqual(drawn(d.host), ['Gus'], 'matched by id, not by name');
  d.end();
});

test('dialog: when kwant no longer knows the move, step 3 goes back to step 1, can be closed, and asks for a fresh preview', async () => {
  const d = await startedMove({ first: jobOnHomeMini({ state: 'waiting', waiting_for: [{ kwant_id: 'k4', name: 'Gus' }] }) });
  assert.equal(d.host.querySelector('[aria-label="Close"]'), null, 'a running move keeps the window open');
  d.now.status = status();
  await d.poll();
  assert.equal(d.step(), '1');
  assert.doesNotMatch(d.host.textContent, /The move stopped/);
  assert.equal(d.polls.size, 0, 'the status check ended');
  click(d.host.querySelector('[aria-label="Close"]'));
  assert.equal(d.now.closed, 1);
  // the preview from before the move is not reused: it would hide that the space did move
  d.now.preview = { ...PREVIEW, problems: [{ code: 'space_moved', error: 'moved' }] };
  click(d.host.querySelector('[data-move-continue]'));
  await settle();
  assert.equal(d.step(), '1');
  assert.match(d.host.querySelector('[data-move-problem]').textContent, /Launch week already runs on a server\./);
  d.end();
});

test('dialog: a move cut off by a restart still opens "The move stopped"', async () => {
  const d = await startedMove({ first: jobOnHomeMini({ state: 'pausing' }) });
  d.now.status = jobOnHomeMini({ state: 'failed', error: { code: 'interrupted', error: 'x', at: 'pausing' } });
  await d.poll();
  assert.equal(d.step(), 'stopped');
  assert.match(d.host.textContent, /The move stopped/);
  assert.match(d.host.textContent, /The app closed during the move/);
  d.end();
});

test('preview 413 too_big reads as a sentence', () => {
  assert.equal(m.problemCopy({ code: 'too_big', error: '' }, W), 'Launch week is too big for home-mini.');
});

test('design-check 2 and 3: no Suggested row above a turned-off composer; the desktop menu is 300 px', () => {
  const chat = fs.readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(chat, /suggestedShows\(\{[^}]*canRun: movedComposer \? false : canRun/);
  const spaces = fs.readFileSync(new URL('../src/components/Spaces.tsx', import.meta.url), 'utf8');
  assert.match(spaces, /absolute left-2 w-\[300px\] top-full/);
  assert.doesNotMatch(spaces, /absolute left-2 right-2 top-full/);
});

// bothome-starters-after-move (Mira's away-p1b-move-ui/design-check.md:242): in a moved space the composer is
// replaced, so a starter card that "fills the message box" would do nothing. Hide BotHome's and ChannelHome's starters.
test('bothome-starters-after-move: ChatView hides BotHome and ChannelHome starters when movedComposer is set', () => {
  const chat = fs.readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.ok(/<BotHome[^>]*?prompts=\{movedComposer \? \[\] : suggestions\}/.test(chat), 'BotHome gets prompts={movedComposer ? [] : suggestions}');
  assert.ok(/<ChannelHome [^>]*starters=\{!movedComposer\}/.test(chat), 'ChannelHome gets starters={!movedComposer}');
});

test('bothome-starters-after-move: BotHome with no prompts and ChannelHome with starters={false} show no Suggested prompts', () => {
  const bot = { id: 'k1', name: 'Pip', avatar_sprite: 'fox' };
  const channel = { name: 'Launch', members: [bot, { id: 'k2', name: 'Ola', avatar_sprite: 'owl' }], leadId: 'k1' };
  const on = m.channelHomeHtml({ channel, onPick: () => {}, canRun: true });
  assert.match(on, /data-channel-starter/, 'a normal channel home keeps its starters');
  const off = m.channelHomeHtml({ channel, onPick: () => {}, canRun: true, starters: false });
  assert.ok(!off.includes('Suggested prompts'), 'no starter group in a moved space');
  assert.ok(!off.includes('data-channel-starter'), 'no starter buttons in a moved space');
  assert.ok(!off.includes('For example'), 'no orphan heading');
  assert.match(off, /data-answer-line/, 'the rest of the channel home stays');
  const b = m.botHomeHtml({ home: { kind: 'bot', bot }, prompts: [], canRun: true, onPick: () => {} });
  assert.match(b, /data-bot-home="bot"/);
  assert.ok(!b.includes('Suggested prompts'), 'BotHome with no prompts has no starter group');
});
