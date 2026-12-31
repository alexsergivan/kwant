// new-look-panel-tools B2c (autonomy/new-look-panel-tools/brief.md): Panel › Tools in a direct chat. This bot's tool
// servers with the same switch as Edit bot (both write the same server_ids through saveKwantMcpServers), save on
// toggle with a saving/saved/failed line and the switch going back on failure, each server's state and Manage
// servers, the empty / failed / loading states, and the tool log from this chat's tool_calls (newest first, last 20,
// Full log, a click shows its reply).
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.WebSocket = g.window.WebSocket = class { static OPEN = 1; constructor() { this.readyState = 0; } send() {} close() {} };
Object.defineProperty(window, 'innerWidth', { value: 1440, configurable: true, writable: true });

// The servers and this bot's ids the fake kwnt answers with; flip `fail` to make the lists fail.
const SERVERS = [
  { id: 'srv_shop', name: 'shop-admin', transport: 'stdio', enabled: true, args: [], env: {}, headers: {}, command: 'shop', url: null, timeout_secs: 30, created_at: null },
  { id: 'srv_gh', name: 'github', transport: 'http', enabled: true, args: [], env: {}, headers: {}, command: null, url: 'https://x.test', timeout_secs: 30, created_at: null, oauth: { connected: true, expires_at: null } },
  { id: 'srv_old', name: 'old-crm', transport: 'stdio', enabled: false, args: [], env: {}, headers: {}, command: 'crm', url: null, timeout_secs: 30, created_at: null },
];
// `byKwant` gives another bot its own ids; `gate` holds that bot's ids until released (a slow load).
const api = { servers: SERVERS, ids: ['srv_shop', 'srv_gh'], fail: false, calls: [], byKwant: {}, gate: null };
const json = (v, status = 200) => new Response(JSON.stringify(v), { status, headers: { 'Content-Type': 'application/json' } });
g.fetch = dom.window.fetch = async (url, init = {}) => {
  api.calls.push([String(url), init.method || 'GET']);
  if (api.fail && /mcp/.test(String(url))) return json({ error: 'no' }, 500);
  if (String(url) === '/api/mcp/servers') return json(api.servers);
  const k = String(url).match(/\/api\/kwants\/([^/]+)\/mcp-servers$/);
  if (k) {
    if (api.gate && api.gate.kwant === k[1]) await api.gate.p;
    return json({ server_ids: api.byKwant[k[1]] ?? api.ids });
  }
  if (String(url) === '/api/settings') return json({});
  return json([]);
};

const m = await loadBundled(`
  export * as panel from './src/panel';
  export * as mcp from './src/mcp';
  export { PanelTools, SAVED_CLEAR_MS } from './src/components/PanelTools';
  export { KwantToolsPicker } from './src/components/KwantToolsPicker';
  export { ChatView } from './src/components/ChatView';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const P = m.panel;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const act = async (fn) => { m.flushSync(fn); await tick(); await tick(); };
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const click = async (el) => { el.dispatchEvent(new window.MouseEvent('click', { bubbles: true })); await tick(); await tick(); };
const reset = () => { api.servers = SERVERS; api.ids = ['srv_shop', 'srv_gh']; api.fail = false; api.calls = []; api.byKwant = {}; api.gate = null; };

const toolsProps = (over = {}) => ({
  kwantId: 'k_fay', botName: 'Fay', model: 'auto', approvalsOff: false,
  save: async () => undefined, onManageServers: noop, onAddServer: noop, refreshKey: 0, log: [], onJump: noop, ...over,
});

const call = (name, args, status = 'ok', duration_ms = 1200) => ({ name, arguments: args, status, duration_ms });
const msg = (id, calls, at = '2026-12-04T12:00:00Z') => ({ id, sender_role: 'kwant', sender_id: 'Fay', text: 'ok', created_at: at, tool_calls: calls ? JSON.stringify(calls) : null });

// ---- the shared switch ----

test('serverSwitch / toggleServerId: one rule for Edit bot and the tab (paused keeps its choice, flip appends or drops)', () => {
  assert.deepEqual(m.mcp.serverSwitch({ id: 'a', enabled: true }, ['a']), { on: true, paused: false });
  assert.deepEqual(m.mcp.serverSwitch({ id: 'a', enabled: false }, ['a']), { on: false, paused: true });
  assert.deepEqual(m.mcp.toggleServerId(['a', 'b'], 'a'), ['b']);
  assert.deepEqual(m.mcp.toggleServerId(['b'], 'a'), ['b', 'a']);
  const picker = readFileSync(new URL('../src/components/KwantToolsPicker.tsx', import.meta.url), 'utf8');
  const tab = readFileSync(new URL('../src/components/PanelTools.tsx', import.meta.url), 'utf8');
  for (const src of [picker, tab]) {
    assert.match(src, /serverSwitch\(s, /);
    assert.match(src, /toggleServerId\(/);
  }
});

test('toggling in the tab and in Edit bot write the same server_ids, both through saveKwantMcpServers', async () => {
  reset();
  // Edit bot: the picker hands its list to the form, which saves it with saveKwantMcpServers on Save.
  let fromEdit = null;
  const edit = await mount(h(m.KwantToolsPicker, { model: 'auto', selected: [...api.ids], onChange: (ids) => { fromEdit = ids; } }));
  await tick(5);
  await click(edit.host.querySelector('[role=switch][aria-label]:not([disabled])') ?? [...edit.host.querySelectorAll('[role=switch]')].find((b) => b.textContent.includes('shop-admin')));
  edit.done();
  // The tab: the same switch saves at once.
  const saved = [];
  const tab = await mount(h(m.PanelTools, toolsProps({ save: async (id, ids) => { saved.push([id, ids]); } })));
  await tick(5);
  await click(tab.host.querySelector('[data-tool-switch="srv_shop"]'));
  assert.deepEqual(fromEdit, ['srv_gh']);
  assert.deepEqual(saved, [['k_fay', ['srv_gh']]], 'the same body Edit bot sends');
  // And both reach the one PUT in App.
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /saveKwantMcpServers\(updated\.id, mcp_server_ids\)/, 'Edit bot saves through it');
  assert.match(app, /save: \(id: string, ids: string\[\]\) => saveKwantMcpServers\(id, ids\)/, 'the tab saves through it');
  assert.match(app, /`\/api\/kwants\/\$\{kwantId\}\/mcp-servers`,\s*\{\s*method: 'PUT'/);
  tab.done();
});

test('tab: switches show the loaded state, the count, a paused server is disabled, Saving… then Saved', async () => {
  reset();
  let release;
  const { host, done } = await mount(h(m.PanelTools, toolsProps({ save: () => new Promise((r) => { release = r; }) })));
  await tick(5);
  const sw = (id) => host.querySelector(`[data-tool-switch="${id}"]`);
  assert.equal(sw('srv_shop').getAttribute('aria-checked'), 'true');
  assert.equal(sw('srv_old').disabled, true);
  assert.match(sw('srv_old').getAttribute('aria-label'), /paused in Tools/);
  assert.match(host.textContent, /Fay’s tools2 on/);
  assert.match(host.textContent, /Asks you before each use/);
  await click(sw('srv_gh'));
  assert.equal(sw('srv_gh').getAttribute('aria-checked'), 'false', 'flips at once');
  assert.equal(host.querySelector('[data-tools-save]').getAttribute('data-tools-save'), 'saving');
  assert.equal(host.querySelector('[role=status]').textContent, 'Saving…');
  release();
  await tick(); await tick();
  assert.equal(host.querySelector('[data-tools-save]').textContent, 'Saved');
  assert.match(host.textContent, /Fay’s tools1 on/);
  await tick(m.SAVED_CLEAR_MS + 100);
  assert.equal(host.querySelector('[data-tools-save]').getAttribute('data-tools-save'), 'idle', 'Saved goes after 4 s');
  assert.equal(host.querySelector('[data-tools-save]').textContent, '');
  done();
});

test('tab: a failed save puts the switch back and says so; a thrown one too', async () => {
  reset();
  const { host, done } = await mount(h(m.PanelTools, toolsProps({ save: async () => 'Saved, but the tool servers couldn’t be updated (HTTP 500).' })));
  await tick(5);
  const sw = host.querySelector('[data-tool-switch="srv_shop"]');
  await click(sw);
  await tick();
  assert.equal(sw.getAttribute('aria-checked'), 'true', 'back to on');
  assert.match(host.querySelector('[role=status]').textContent, /Couldn’t save, so the switch went back\. The tool servers couldn’t be updated \(HTTP 500\)\./);
  done();
  const t2 = await mount(h(m.PanelTools, toolsProps({ save: async () => { throw new Error('net'); } })));
  await tick(5);
  await click(t2.host.querySelector('[data-tool-switch="srv_gh"]'));
  await tick();
  assert.equal(t2.host.querySelector('[data-tool-switch="srv_gh"]').getAttribute('aria-checked'), 'true');
  assert.match(t2.host.textContent, /Couldn’t reach kwant\./);
  t2.done();
});

test('tab: only the newest of two quick saves decides; an older failure does not undo a newer switch', async () => {
  reset();
  const pending = [];
  const { host, done } = await mount(h(m.PanelTools, toolsProps({ save: (_id, ids) => new Promise((r) => pending.push({ ids, r })) })));
  await tick(5);
  await click(host.querySelector('[data-tool-switch="srv_shop"]'));
  await click(host.querySelector('[data-tool-switch="srv_gh"]'));
  assert.deepEqual(pending.map((p) => p.ids), [['srv_gh'], []]);
  pending[0].r('HTTP 500');
  await tick(); await tick();
  assert.equal(host.querySelector('[data-tool-switch="srv_gh"]').getAttribute('aria-checked'), 'false', 'the newer state stays');
  pending[1].r();
  await tick(); await tick();
  assert.equal(host.querySelector('[data-tools-save]').getAttribute('data-tools-save'), 'saved');
  done();
});

test('tab: an older save accepted, a newer one refused → the switches show what the server holds (QA D3)', async () => {
  reset();
  const pending = [];
  const { host, done } = await mount(h(m.PanelTools, toolsProps({ save: (_id, ids) => new Promise((r) => pending.push({ ids, r })) })));
  await tick(5);
  await click(host.querySelector('[data-tool-switch="srv_shop"]'));
  await click(host.querySelector('[data-tool-switch="srv_gh"]'));
  assert.deepEqual(pending.map((p) => p.ids), [['srv_gh'], []]);
  pending[0].r();
  await tick(); await tick();
  pending[1].r('HTTP 500');
  await tick(); await tick();
  const on = (id) => host.querySelector(`[data-tool-switch="${id}"]`).getAttribute('aria-checked');
  assert.equal(on('srv_shop'), 'false', 'the older, accepted save switched shop off');
  assert.equal(on('srv_gh'), 'true', 'the refused newer save goes back to the accepted list, not the first one');
  assert.match(host.querySelector('[role=status]').textContent, /Couldn’t save, so the switch went back\. HTTP 500/);
  done();
});

test('tab: switching bots mid-load never shows or saves the previous bot’s switches under the new name (QA H)', async () => {
  reset();
  const pending = [];
  const save = (id, ids) => new Promise((r) => pending.push({ id, ids, r }));
  const a = await mount(h(m.PanelTools, toolsProps({ save })));
  await tick(5);
  await click(a.host.querySelector('[data-tool-switch="srv_shop"]'));
  assert.deepEqual(pending.map((p) => [p.id, p.ids]), [['k_fay', ['srv_gh']]], 'a save for Fay is on the way');

  let release;
  api.byKwant.k_pike = ['srv_shop', 'srv_old'];
  api.gate = { kwant: 'k_pike', p: new Promise((r) => (release = r)) };
  await act(() => a.root.render(h(m.PanelTools, toolsProps({ kwantId: 'k_pike', botName: 'Pike', save }))));
  assert.match(a.host.querySelector('h3').textContent, /Pike’s tools/);
  assert.equal(a.host.querySelector('[data-tool-switch]'), null, 'no switches until Pike’s own ids arrive');
  assert.ok(a.host.querySelector('[data-tools-loading]'));
  assert.doesNotMatch(a.host.querySelector('h3').textContent, /on$/, 'no count from Fay’s list');

  pending[0].r('HTTP 500'); // Fay's save fails after the switch: nothing of it lands on Pike
  await tick(); await tick();
  assert.notEqual(a.host.querySelector('[data-tools-save]').getAttribute('data-tools-save'), 'failed');

  release();
  await tick(5);
  const on = (id) => a.host.querySelector(`[data-tool-switch="${id}"]`).getAttribute('aria-checked');
  assert.equal(on('srv_shop'), 'true');
  assert.equal(on('srv_gh'), 'false', 'Pike’s list, not Fay’s');
  await click(a.host.querySelector('[data-tool-switch="srv_gh"]'));
  assert.deepEqual([pending[1].id, pending[1].ids], ['k_pike', ['srv_shop', 'srv_old', 'srv_gh']], 'a flip saves Pike’s own list to Pike');
  pending[1].r();
  await tick(); await tick();
  a.done();
});

test('tab: built-in Browser and Terminal are read-only rows with the approval wording', async () => {
  reset();
  const html = m.renderToStaticMarkup(h(m.PanelTools, toolsProps({ approvalsOff: true })));
  assert.match(html, /data-tool-builtin="browser"/);
  assert.match(html, /data-tool-builtin="terminal"[^]*Runs without asking \(approvals off\)/);
  assert.match(html, /Runs them without asking \(approvals off\)/);
  const asks = m.renderToStaticMarkup(h(m.PanelTools, toolsProps()));
  assert.match(asks, /Asks you first, every time/);
  assert.doesNotMatch(asks.match(/data-tool-builtin="terminal"[^]*?<\/li>/)[0], /role="switch"/, 'no switch for built-ins');
});

test('tab: servers list with state and Manage servers; none → "No tool servers yet" + Add one; a failed load → Retry', async () => {
  reset();
  let manage = 0, add = 0;
  const a = await mount(h(m.PanelTools, toolsProps({ onManageServers: () => manage++, onAddServer: () => add++ })));
  await tick(5);
  const row = (id) => a.host.querySelector(`[data-server-row="${id}"]`).textContent;
  assert.match(row('srv_shop'), /shop-adminOn this computer/);
  assert.match(row('srv_gh'), /githubSigned in/);
  assert.match(row('srv_old'), /old-crmPaused/);
  await click(a.host.querySelector('[data-manage-servers]'));
  assert.equal(manage, 1);
  a.done();

  api.servers = []; api.ids = [];
  const b = await mount(h(m.PanelTools, toolsProps({ onManageServers: () => manage++, onAddServer: () => add++ })));
  await tick(5);
  assert.match(b.host.querySelector('[data-panel-empty="servers"]').textContent, /No tool servers yet/);
  assert.equal(b.host.querySelector('[data-manage-servers]'), null);
  await click(b.host.querySelector('[data-add-server]'));
  assert.equal(add, 1);
  b.done();

  reset(); api.fail = true;
  const c = await mount(h(m.PanelTools, toolsProps()));
  await tick(5);
  assert.match(c.host.querySelector('[data-tools-error]').textContent, /Couldn’t load the tool servers\./);
  assert.equal(c.host.querySelector('[data-tool-switch]'), null, 'no switches without this bot’s ids (an empty save would switch all off)');
  api.fail = false;
  const retry = [...c.host.querySelectorAll('button')].find((x) => x.textContent === 'Retry');
  retry.focus();
  await click(retry);
  await tick(5);
  assert.ok(c.host.querySelector('[data-tool-switch="srv_shop"]'));
  assert.equal(document.activeElement, c.host.querySelector('[data-tool-switch="srv_shop"]'), 'focus lands on the first switch, not the page (QA G2b)');
  c.done();

  // No servers after a Retry: focus goes to the Servers heading
  api.fail = true;
  const e = await mount(h(m.PanelTools, toolsProps()));
  await tick(5);
  api.fail = false; api.servers = []; api.ids = [];
  await click([...e.host.querySelectorAll('button')].find((x) => x.textContent === 'Retry'));
  await tick(5);
  assert.match(document.activeElement.textContent, /^Servers/);
  e.done();
});

test('tab: a new refreshKey (Edit bot or the servers screen closed) loads the switches again', async () => {
  reset();
  const a = await mount(h(m.PanelTools, toolsProps()));
  await tick(5);
  api.ids = ['srv_gh'];
  await act(() => a.root.render(h(m.PanelTools, toolsProps({ refreshKey: 1 }))));
  await tick(5);
  assert.equal(a.host.querySelector('[data-tool-switch="srv_shop"]').getAttribute('aria-checked'), 'false');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  // Edit bot, the servers screen, and the way from that screen to Plugins & MCPs
  assert.equal((app.match(/setToolsRefresh\(\(n\) => n \+ 1\)/g) || []).length, 3);
  a.done();
});

// ---- the log ----

test('toolLog: newest first across and inside messages; keys unique; argument line short', () => {
  const log = P.toolLog([
    msg('m1', [call('read_file', { path: 'boulder.csv' })]),
    msg('m2', null),
    msg('m3', [call('mcp__shop-admin__stock', { store: 'denver' }), call('web_search', '{"q":"tent supplier prices"}', 'error')]),
  ]);
  assert.deepEqual(log.map((e) => [e.messageId, e.call.tool]), [['m3', 'web_search'], ['m3', 'stock'], ['m1', 'read_file']]);
  assert.equal(new Set(log.map((e) => e.key)).size, 3);
  assert.equal(log[1].call.server, 'shop-admin');
  assert.equal(P.toolArgLine('{"q":"tent supplier prices"}'), 'tent supplier prices');
  assert.equal(P.toolArgLine({ n: 3 }), '{"n":3}');
  assert.equal(P.toolArgLine({}), '');
  assert.equal(P.toolArgLine('x'.repeat(80)).length, 60);
});

test('tab log: rows name, args, failed, seconds; 20 then Full log; a click shows its reply; empty state', async () => {
  reset();
  const msgs = Array.from({ length: 25 }, (_, i) => msg(`m${i}`, [call(i === 24 ? 'web_search' : 'read_file', { path: `f${i}.csv` }, i === 24 ? 'error' : 'ok', 2000)]));
  const jumped = [];
  const { host, done } = await mount(h(m.PanelTools, toolsProps({ log: P.toolLog(msgs), onJump: (id) => jumped.push(id) })));
  const rows = () => host.querySelectorAll('[data-tool-log-row]');
  assert.equal(rows().length, 20);
  assert.match(rows()[0].textContent, /web_search f24\.csvFailed2\.0 s/);
  assert.match(rows()[1].textContent, /read_file f23\.csv2\.0 s/);
  // WCAG 2.5.3: no aria-label; the name is the visible text first, then the status and time for screen readers
  assert.equal(rows()[0].getAttribute('aria-label'), null);
  // time-reads-one-way: the time is drawn "2.0 s" (aria-hidden) and said "2 seconds".
  assert.match(rows()[0].textContent, /^web_search f24\.csvFailed2\.0 s2 seconds, .+\. Show its reply$/);
  assert.match(rows()[1].textContent, /^read_file f23\.csv2\.0 s2 seconds, Done, .+\. Show its reply$/);
  assert.match([...rows()[1].querySelectorAll('.sr-only')].at(-1).textContent, /^, Done, /);
  const fullBtn = host.querySelector('[data-full-log]');
  assert.equal(fullBtn.getAttribute('aria-expanded'), 'false');
  assert.match(fullBtn.textContent, /Full log \(25\)/);
  await click(fullBtn);
  assert.equal(rows().length, 25);
  await click(rows()[3]);
  assert.deepEqual(jumped, ['m21']);
  done();
  const denied = m.renderToStaticMarkup(h(m.PanelTools, toolsProps({ log: P.toolLog([msg('d1', [call('run_shell', { cmd: 'rm x' }, 'denied', 0)])]) })));
  assert.match(denied, /<span class="shrink-0 text-meta text-zinc-400">Denied<\/span>/, 'a denied call says so where Failed goes');
  const empty = m.renderToStaticMarkup(h(m.PanelTools, toolsProps()));
  assert.match(empty, /No tool calls yet/);
  assert.match(empty, /When Fay uses a tool in this chat, it shows up here\./);
  assert.doesNotMatch(empty, /data-full-log/);
});

// ---- ChatView ----

const chatProps = (over = {}) =>
  new Proxy(
    { title: 'Fay', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [], teams: [], canRun: true, teamId: 'k-tools', spaceId: 'spc_t', ...over },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );

test('ChatView: a Tools tab only when the chat has one bot (panelTools set); a remembered tools view opens it', () => {
  const { log, onJump, ...tools } = toolsProps();
  const direct = m.renderToStaticMarkup(h(m.ChatView, chatProps({ isVmPaneOpen: true, panelTools: tools })));
  assert.match(direct, /data-panel-tabbtn="tools"/);
  const team = m.renderToStaticMarkup(h(m.ChatView, chatProps({ isVmPaneOpen: true, panelTools: null })));
  assert.doesNotMatch(team, /data-panel-tabbtn="tools"/);
  P.rememberPanelView('k-tools2', { tab: 'tools', logins: false });
  const opened = m.renderToStaticMarkup(h(m.ChatView, chatProps({ teamId: 'k-tools2', isVmPaneOpen: true, panelTools: tools, messages: [msg('m1', [call('read_file', { path: 'a.csv' })])] })));
  assert.match(opened, /data-panel-tools=""/);
  assert.match(opened, /data-tool-log-row="m1"[^]*read_file<span[^>]*> a\.csv/);
  P.rememberPanelView('k-tools3', { tab: 'tools', logins: false });
  const fellBack = m.renderToStaticMarkup(h(m.ChatView, chatProps({ teamId: 'k-tools3', isVmPaneOpen: true, panelTools: null })));
  assert.doesNotMatch(fellBack, /data-panel-tools=""/, 'a team chat falls back to Browser');
});

test('Edit bot keeps its tools section: same heading, approvals line, small switch', () => {
  const html = m.renderToStaticMarkup(h(m.KwantToolsPicker, { model: 'auto', selected: [], onChange: noop }));
  assert.match(html, /Tools this bot can use/);
  assert.match(html, /asks you before each use/);
  const src = readFileSync(new URL('../src/components/KwantToolsPicker.tsx', import.meta.url), 'utf8');
  assert.match(src, /<SwitchTrack on=\{on\} \/>/, 'the small track, as before');
  assert.match(src, /w-8 h-\[18px\] rounded-full transition-colors \$\{on \? 'bg-sky-600' : 'bg-zinc-700'\}/);
  // Mira M1: the Panel's larger off track meets 3:1 (zinc-600); Edit bot's small one is B2d's
  assert.match(src, /w-10 h-6 rounded-full[^`]*\$\{on \? 'bg-sky-600' : 'bg-zinc-600'\}/);
  const tools = readFileSync(new URL('../src/components/PanelTools.tsx', import.meta.url), 'utf8');
  assert.equal((tools.match(/className="ml-auto -mr-2\.5"/g) || []).length, 2, 'Manage servers and Full log line up with the state column');
});
