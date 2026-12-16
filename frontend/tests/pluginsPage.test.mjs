// plugins-page (brief: autonomy/plugins-page/brief.md): "Plugins & MCPs" is a row at the bottom of the space's own
// sidebar and a page of its own. The row, the phone's More row, the Settings line and the page's header say one count.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'CustomEvent', 'MutationObserver', 'DOMParser', 'localStorage', 'sessionStorage', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = globalThis.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.HTMLElement.prototype.scrollTo = function () {};
if (!globalThis.CSS) globalThis.CSS = { escape: (s) => String(s) };
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };

/** Every request, in order; `answers` maps an address to what it returns. Anything else is a 404. */
const asked = [];
let answers = {};
globalThis.fetch = dom.window.fetch = async (url, init = {}) => {
  asked.push(`${init.method ?? 'GET'} ${url}`);
  const a = answers[String(url)];
  const body = typeof a === 'function' ? await a() : a;
  if (body instanceof Response) return body;
  return body === undefined ? new Response('{}', { status: 404 }) : new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { PluginsPage } from './src/components/PluginsPage';
  import { PluginsRow, PluginsLine } from './src/components/PluginsRow';
  import { PhoneMore } from './src/components/PhoneTabs';
  import { Sidebar } from './src/components/Sidebar';
  import { SpaceSettings } from './src/components/SpaceSettings';
  import { hostedStore } from './src/hosted';
  import { usePluginCounts, pluginsStore } from './src/plugins';
  export * from './src/plugins';
  export { parseView, viewSegment } from './src/nav';
  const Counter = ({ space, refresh }) => {
    const c = usePluginCounts(space, refresh);
    return React.createElement('p', null, c ? c.on + ' on' : 'none');
  };
  const KINDS = { page: PluginsPage, row: PluginsRow, line: PluginsLine, more: PhoneMore, sidebar: Sidebar, counter: Counter, settings: SpaceSettings };
  const el = (kind, props, hosted) => {
    hostedStore.prime({ hosted: !!hosted, accountUrl: null });
    return React.createElement(KINDS[kind], props);
  };
  export const html = (kind, props, hosted) => renderToStaticMarkup(el(kind, props, hosted));
  export const mount = (kind, p, hosted) => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    const render = (q) => flushSync(() => root.render(el(kind, q, hosted)));
    render(p);
    return { host, render, unmount: () => { flushSync(() => root.unmount()); host.remove(); } };
  };
`);

/** A failed test must not leave its page behind for the next one. */
const mounted = new Set();
const mount = (...a) => {
  const v = m.mount(...a);
  mounted.add(v);
  return { ...v, unmount: () => mounted.delete(v) && v.unmount() };
};
afterEach(() => {
  for (const v of mounted) v.unmount();
  mounted.clear();
  m.pluginsStore.reset();
});

const NOW = new Date(2026, 11, 15, 14, 0).getTime();
const noop = () => {};
const ANN = { id: 'k1', name: 'Ann', avatar_sprite: 'mouse' };
const BEN = { id: 'k2', name: 'Ben', avatar_sprite: 'mouse' };
const by = (...ks) => ks.map(({ id, name }) => ({ id, name }));
const conn = (over = {}) => ({
  id: 'mcp:gh', kind: 'mcp', name: 'github', detail: 'api.githubcopilot.com', status: 'connected', status_detail: null,
  last_check: new Date(2026, 11, 15, 9, 12).toISOString(), used_by: by(ANN, BEN), logins_stored: 'kwnt', manage: '', ...over,
});
const composio = (over = {}) => ({
  id: 'composio', name: 'Composio', kind: 'composio', optional: true, on_by_default: false, added: true, enabled: true, connection_id: 'mcp:composio',
  mode: 'connect', can_search: true, can_connect: true, problem: null, apps_known: true, logins_stored: 'composio', warning: '',
  apps_connected: [{ slug: 'gmail', name: 'Gmail' }, { slug: 'slack', name: 'Slack' }], ...over,
});
const behind = (over = {}) => conn({ id: 'mcp:composio', name: 'Composio', logins_stored: 'composio', used_by: by(ANN), ...over });
const list = (connections = [], over = {}) => ({ connections, counts: {}, vault: { status: 'ok' }, catalog: [composio({ added: false, enabled: false, connection_id: null, apps_connected: [] })], ...over });
const OFF = conn({ id: 'mcp:old', name: 'old-db', status: 'off', used_by: [] });
const OUT = conn({ id: 'mcp:linear', name: 'Linear', status: 'needs_sign_in', detail: 'mcp.linear.app' });
/** 4 on, 1 off: github, Gmail, Slack, the mail of Loose ends, and a server that's off. */
const FULL = list([conn(), behind(), conn({ id: 'source:email', kind: 'email', name: 'Email', detail: 'ana@example.com @ imap.example.com', logins_stored: 'vault' }), OFF,
  conn({ id: 'account:p1', kind: 'account', name: 'Claude', status: 'needs_sign_in' }), conn({ id: 'login:k1:c1', kind: 'browser_login', name: 'shop.example.com', detail: '' })], { catalog: [composio()] });

const props = (over = {}) => ({ spaceId: 'spc', spaceName: 'My space', kwants: [ANN, BEN], now: NOW, data: FULL, onManageTools: noop, onAddServer: noop, onSignIn: noop, onOpenLooseEnds: noop, ...over });
const doc = (s) => new DOMParser().parseFromString(`<body>${s}</body>`, 'text/html').body;
const page = (over, hosted) => doc(m.html('page', props(over), hosted));
const text = (el) => el.textContent.replace(/\s+/g, ' ').trim();
const rowOf = (root, id) => root.querySelector(`[data-connection="${id}"]`);
const settle = async () => {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
};
const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8');

// ── The count ────────────────────────────────────────────────────────────────────────────────

test('the count is servers, apps on Composio and Loose ends sources; not accounts, logins or Composio’s own row', () => {
  assert.deepEqual(m.pluginItems(FULL).map((i) => [i.name, i.state]), [['github', 'on'], ['Gmail', 'on'], ['Slack', 'on'], ['Email for Loose ends', 'on'], ['old-db', 'off']]);
  assert.deepEqual(m.pluginCounts(m.pluginItems(FULL)), { on: 4, need: 0, off: 1 });
  assert.deepEqual(m.pluginCounts(m.pluginItems(list())), { on: 0, need: 0, off: 0 });
});

test('Composio: a refused key is one thing that needs you, not one per app; when kwant can’t list the apps it counts once', () => {
  const broken = list([behind()], { catalog: [composio({ problem: { message: 'Composio didn’t accept your key.', action: 'replace_key' } })] });
  assert.deepEqual(m.pluginItems(broken).map((i) => [i.name, i.state]), [['Composio', 'need']]);
  const unheard = list([behind()], { catalog: [composio({ apps_known: false, apps_connected: [] })] });
  assert.deepEqual(m.pluginItems(unheard).map((i) => [i.name, i.state]), [['Composio', 'on']]);
  const off = list([behind({ status: 'off' })], { catalog: [composio({ enabled: false })] });
  assert.deepEqual(m.pluginItems(off), []);
});

test('the words: header, row and screen reader', () => {
  assert.equal(m.headerLine('My space', { on: 4, need: 0, off: 1 }), 'What the bots in My space can use. 4 on, 1 off.');
  assert.equal(m.headerLine('My space', { on: 3, need: 1, off: 1 }), 'What the bots in My space can use. 3 on, 1 needs you, 1 off.');
  assert.equal(m.headerLine('My space', { on: 0, need: 2, off: 0 }), 'What the bots in My space can use. 2 need you.');
  assert.equal(m.headerLine('My space', { on: 0, need: 0, off: 0 }), 'What the bots in My space can use. Nothing connected yet.');
  assert.equal(m.headerLine('My space', null), 'What the bots in My space can use.');
  assert.equal(m.rowLabel({ on: 4, need: 0, off: 1 }), 'Plugins & MCPs, 4 on');
  assert.equal(m.rowLabel({ on: 3, need: 1, off: 0 }), 'Plugins & MCPs, 1 needs you');
  for (const c of [null, { on: 0, need: 0, off: 3 }]) assert.equal(m.rowLabel(c), 'Plugins & MCPs');
});

// ── The ways in ──────────────────────────────────────────────────────────────────────────────

const space = { id: 'spc', name: 'My space', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
const sidebar = (over = {}) => ({
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants: [], channels: [], teams: [], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true, onEditKwant: noop, onOpenAccounts: noop,
  onOpenPlugins: noop, pluginCounts: { on: 4, need: 0, off: 1 }, ...over,
});

test('the sidebar’s last group is the row, then the accounts line; one click opens the page', () => {
  let opened = 0;
  const v = mount('sidebar', sidebar({ onOpenPlugins: () => (opened += 1), clis: { claude: { installed: true, loggedIn: true } } }));
  const foot = v.host.querySelector('[data-sidebar-foot]');
  assert.ok(foot.firstElementChild.hasAttribute('data-plugins-row'), 'first in the footer, above the accounts line');
  assert.equal(foot.querySelectorAll('[data-plugins-row]').length, 1);
  assert.equal(v.host.querySelectorAll('[data-plugins-row]').length, 1, 'nowhere else in the sidebar');
  const row = foot.querySelector('[data-plugins-row]');
  assert.equal(row.getAttribute('aria-label'), 'Plugins & MCPs, 4 on');
  assert.equal(row.getAttribute('aria-current'), null);
  assert.equal(text(row), 'Plugins & MCPs4');
  row.click();
  assert.equal(opened, 1);
  v.render(sidebar({ pluginsActive: true }));
  assert.equal(v.host.querySelector('[data-plugins-row]').getAttribute('aria-current'), 'page');
  v.unmount();
});

test('the row shows amber only when something needs you, and no number for zero, loading or a failed list', () => {
  const row = (counts) => doc(m.html('row', { counts, active: false, className: '', onOpen: noop })).querySelector('button');
  const need = row({ on: 3, need: 1, off: 0 });
  assert.equal(need.querySelector('[data-plugins-count]').getAttribute('data-plugins-count'), 'need');
  assert.equal(text(need.querySelector('.plg-foot-long')), '1 needs you');
  assert.equal(text(need.querySelector('.plg-foot-short')), '1', 'a narrow sidebar: the triangle and the number');
  assert.ok(need.querySelector('.plg-foot-short svg'));
  assert.equal(row({ on: 4, need: 0, off: 0 }).querySelector('[data-plugins-count]').getAttribute('data-plugins-count'), 'on');
  for (const c of [null, { on: 0, need: 0, off: 2 }]) {
    assert.equal(row(c).querySelector('[data-plugins-count]'), null);
    assert.equal(text(row(c)), 'Plugins & MCPs');
  }
});

test('a phone has it in More under "This space", and Settings has one line', () => {
  let opened = 0;
  const v = mount('more', { spaceName: 'My space', onOpenSpaceSettings: noop, onOpenPlugins: () => (opened += 1), pluginCounts: { on: 3, need: 1, off: 0 }, onOpenAppSettings: noop, guide: null, onShowMeAround: noop, onThisPhone: noop });
  const here = v.host.querySelector('[aria-labelledby="kw-more-space"]');
  const row = [...here.querySelectorAll('button')].find((b) => /Plugins & MCPs/.test(b.textContent));
  assert.match(text(row), /1 needs you/);
  row.click();
  assert.equal(opened, 1);
  v.unmount();
  assert.equal(doc(m.html('sidebar', sidebar({ phone: true }))).querySelector('[data-plugins-row]'), null, 'not twice on a phone');
  const line = doc(m.html('line', { spaceName: 'My space', counts: { on: 4, need: 0, off: 1 }, onOpen: noop }));
  assert.match(text(line), /Plugins & MCPs\s*Apps, MCP servers and Telegram for My space\s*4 on/);
});

test('Settings › Apps & accounts draws its line and its accounts once, also after the app draws again', async () => {
  const space = { id: 'spc', name: 'My space', approvals: 'some' };
  const settings = (counts) => ({
    space, spaces: [space], kwants: [], channels: [], teams: [], archived: {}, isPhone: false, tab: 'apps', onTabChange: noop, scope: 'space', onScopeChange: noop,
    renderApp: () => null, pluginCounts: counts, onOpenPlugins: noop, onClose: noop, onBack: noop,
  });
  const v = mount('settings', settings(null));
  await settle();
  for (const on of [3, 4]) v.render(settings({ on, need: 0, off: 0 }));
  const lines = v.host.querySelectorAll('[data-plugins-line]');
  assert.equal(lines.length, 1);
  assert.match(text(lines[0]), /4 on$/);
  v.unmount();
});

test('old addresses land on the page', () => {
  assert.deepEqual(m.parseView('plugins'), { view: { kind: 'plugins' }, legacy: false });
  assert.equal(m.viewSegment({ kind: 'plugins' }), 'plugins');
  for (const old of ['connections', 'settings/connections', 'settings/tools']) assert.deepEqual(m.parseView(old), { view: { kind: 'plugins' }, legacy: true }, old);
});

// ── Drawing the sidebar costs nothing ─────────────────────────────────────────────────────────

test('the row reads only the stored list: on a space switch, a change and window focus; never the full one', async () => {
  m.pluginsStore.reset();
  answers = { '/api/connections?stored=1': { connections: [conn()], catalog: [] } };
  asked.length = 0;
  const v = mount('counter', { space: 'a', refresh: 0 });
  await settle();
  assert.equal(v.host.textContent, '1 on');
  assert.deepEqual(asked, ['GET /api/connections?stored=1']);
  // Another space: the old number goes at once, before the new list is here.
  let answer;
  answers['/api/connections?stored=1'] = () => new Promise((r) => (answer = () => r({ connections: [conn(), conn({ id: 'mcp:b' })], catalog: [] })));
  v.render({ space: 'b', refresh: 0 });
  await settle();
  assert.equal(v.host.textContent, 'none', 'never the last space’s number');
  answer();
  await settle();
  assert.equal(v.host.textContent, '2 on');
  // A list that can't be read is no number, and no error.
  answers = {};
  dom.window.dispatchEvent(new dom.window.Event('focus'));
  await settle();
  assert.equal(v.host.textContent, 'none');
  assert.ok(asked.every((a) => a === 'GET /api/connections?stored=1'), asked.join('\n'));
  v.unmount();
});

test('the open page shares its list with the row, so both say one number', async () => {
  m.pluginsStore.reset();
  answers = { '/api/connections': FULL, '/api/connections?stored=1': { connections: [], catalog: [] } };
  const c = mount('counter', { space: 'spc', refresh: 0 });
  const v = mount('page', props({ data: undefined }));
  await settle();
  assert.equal(c.host.textContent, '4 on');
  assert.match(text(v.host), /What the bots in My space can use\. 4 on, 1 off\./);
  dom.window.dispatchEvent(new dom.window.Event('focus'));
  await settle();
  assert.equal(c.host.textContent, '4 on', 'the stored list doesn’t replace the page’s fresher one');
  v.unmount();
  c.unmount();
  m.pluginsStore.reset();
});

// ── The page ─────────────────────────────────────────────────────────────────────────────────

const sections = (root) => [...root.querySelectorAll('h2')].map(text);

test('sections: Needs you only when something does, then Connected, Add an app, Chat from your phone, Other things', () => {
  assert.deepEqual(sections(page()), ['Connected', 'Add an app', 'Chat from your phone', 'Other things']);
  assert.deepEqual(sections(page({ data: list([OUT, conn()]) })), ['Needs you', 'Connected', 'Add an app', 'Chat from your phone', 'Other things']);
  assert.equal(text(page().querySelector('h1')), 'Plugins & MCPs');
});

test('a row says what it is, where its login is, who uses it and when it was checked, with quiet buttons', () => {
  const root = page();
  const gh = rowOf(root, 'mcp:gh');
  assert.equal(text(gh.querySelector('h3')), 'github');
  assert.equal(text(gh.querySelector('[data-status]')), 'Connected');
  assert.equal(text(gh.querySelector('[data-about]')), 'MCP server at api.githubcopilot.com. Its login is kept on this computer.');
  assert.equal(text(gh.querySelector('[data-used-by]')), 'Ann and Ben');
  assert.ok(gh.querySelector('[data-faces]').children.length === 2, 'their faces');
  assert.match(text(gh.querySelector('[data-checked]')), /^Checked today at 9:12/);
  assert.deepEqual([...gh.querySelectorAll('button')].map(text), ['Check now', 'Choose bots', 'Manage tools']);
  assert.equal(gh.querySelector('.bg-sky-600'), null, 'nothing to do here: no primary button');
  const gmail = rowOf(root, 'composio:gmail');
  assert.equal(text(gmail.querySelector('[data-about]')), 'App through Composio. Composio keeps its login.');
  assert.deepEqual([...gmail.querySelectorAll('button')].map(text), ['Choose bots']);
  const mail = rowOf(root, 'source:email');
  assert.equal(text(mail.querySelector('[data-about]')), 'Reads your mail for ana@example.com at imap.example.com. Its login is in your vault.');
  assert.deepEqual([...mail.querySelectorAll('button')].map(text), ['Open Loose ends']);
  const off = rowOf(root, 'mcp:old');
  assert.match(text(off), /Off.*No bot can use it until you turn it on in Manage tools\./);
  assert.equal(off.querySelector('[data-check-now]'), null);
  assert.ok(!root.querySelector('[data-plugins-connected]').textContent.includes('Claude'), 'AI accounts stay in Settings');
});

test('a local command waits behind Show command', async () => {
  const v = mount('page', props({ data: list([conn({ detail: '/usr/bin/python3' })]) }));
  assert.equal(v.host.querySelector('[data-command]'), null);
  const b = [...v.host.querySelectorAll('button')].find((x) => text(x) === 'Show command');
  b.click();
  await settle();
  assert.equal(text(v.host.querySelector('[data-command]')), '/usr/bin/python3');
  assert.equal(b.getAttribute('aria-expanded'), 'true');
  v.unmount();
});

test('Needs you: one card each, with the reason and one primary button', () => {
  const err = conn({ id: 'mcp:pg', name: 'postgres', status: 'error', status_detail: 'Connection refused.', used_by: by(ANN) });
  const root = page({ data: list([OUT, err, conn()]) });
  const need = root.querySelector('[data-plugins-need]');
  assert.equal(need.querySelectorAll('.plg-card').length, 2);
  const linear = rowOf(need, 'mcp:linear');
  assert.equal(text(linear.querySelector('[data-about]')), 'Linear signed kwant out. 2 bots can’t use it until you sign in again.');
  assert.deepEqual([...linear.querySelectorAll('.bg-sky-600')].map(text), ['Sign in again']);
  const pg = rowOf(need, 'mcp:pg');
  assert.equal(text(pg.querySelector('[data-about]')), 'Connection refused.');
  assert.deepEqual([...pg.querySelectorAll('.bg-sky-600')].map(text), ['Check now']);
  assert.equal(rowOf(root.querySelector('[data-plugins-connected]'), 'mcp:linear'), null, 'not listed twice');
});

test('Composio’s refused key: Replace key opens its form under Other things', async () => {
  const v = mount('page', props({ data: list([behind()], { catalog: [composio({ problem: { message: 'Composio didn’t accept your key.', action: 'replace_key' } })] }) }));
  const card = v.host.querySelector('[data-plugins-need]');
  assert.match(text(card), /Composio didn’t accept your key\./);
  const b = card.querySelector('.bg-sky-600');
  assert.equal(text(b), 'Replace key');
  assert.equal(v.host.querySelector('[data-other-panel="composio"]'), null);
  b.click();
  await settle();
  const panel = v.host.querySelector('[data-other-panel="composio"]');
  assert.ok(panel.querySelector('input'), 'the key field is open');
  v.unmount();
});

test('nothing connected: the bots say hello, no Connected section, and the apps are right there', () => {
  const root = page({ data: list() });
  assert.deepEqual(sections(root), ['Add an app', 'Chat from your phone', 'Other things']);
  assert.match(text(root.querySelector('[data-plugins-hello]')), /Pick an app\. You choose which bots get it\./);
  assert.match(text(root), /Nothing connected yet\./);
  assert.deepEqual([...root.querySelectorAll('[data-app-tile]')].map((t) => t.getAttribute('data-app-tile')).slice(0, 2).sort(), ['gmail', 'googlecalendar']);
});

test('a connected app is not offered again under Add an app', () => {
  const tiles = [...page().querySelectorAll('[data-app-tile]')].map((t) => t.getAttribute('data-app-tile'));
  for (const s of ['gmail', 'slack', 'github']) assert.ok(!tiles.includes(s), s);
  assert.ok(tiles.includes('notion'));
});

test('loading says so to a screen reader, then the list; an error keeps Add an app and has Retry', async () => {
  let arrive;
  answers = { '/api/connections': () => new Promise((r) => (arrive = r)) };
  const v = mount('page', props({ data: undefined }));
  await settle();
  assert.equal(v.host.querySelector('[data-plugins-connected]').getAttribute('aria-busy'), 'true');
  assert.match(text(v.host.querySelector('[data-plugins-loading]')), /Loading connections…/);
  assert.doesNotMatch(text(v.host), /Nothing connected yet/, 'never "nothing" before the list is here');
  arrive(new Response(JSON.stringify({ error: 'The database is busy.' }), { status: 500 }));
  await settle();
  const alert = v.host.querySelector('[data-plugins-error]');
  assert.equal(alert.getAttribute('role'), 'alert');
  assert.match(text(alert), /Couldn’t load connections: The database is busy\./);
  assert.ok(v.host.querySelector('[data-plugins-add]'));
  answers = { '/api/connections': FULL };
  [...alert.querySelectorAll('button')].find((b) => text(b) === 'Retry').click();
  await settle();
  assert.equal(v.host.querySelector('[data-plugins-error]'), null);
  assert.ok(rowOf(v.host, 'mcp:gh'));
  v.unmount();
  m.pluginsStore.reset();
});

test('someone who isn’t confirmed sees one button and nothing about the space’s connections', () => {
  const root = page({ data: undefined, needsConfirm: true });
  assert.match(text(root.querySelector('[data-plugins-confirm]')), /Only you can see connections\. Confirm it’s you to open them\.Confirm it’s you/);
  assert.deepEqual(sections(root), []);
  assert.equal(root.querySelector('[data-connection]'), null);
});

test('Check now calls that server’s check, then says what came of it on the row', async () => {
  answers = { '/api/connections': FULL, '/api/mcp/servers/gh/test': { ok: true, tools: [] } };
  const v = mount('page', props({ data: undefined }));
  await settle();
  asked.length = 0;
  rowOf(v.host, 'mcp:gh').querySelector('[data-check-now]').click();
  await settle();
  assert.ok(asked.includes('POST /api/mcp/servers/gh/test'), asked.join('\n'));
  assert.equal(text(rowOf(v.host, 'mcp:gh').querySelector('[data-row-said]')), 'github answered.');
  assert.equal(text(v.host.querySelector('[data-plugins-said]')), 'github answered.');
  v.unmount();
  m.pluginsStore.reset();
});

test('Other things: logins, Loose ends when not set up, Composio and where logins are kept', () => {
  const at = (root, id) => root.querySelector(`[data-other="${id}"]`);
  const full = page();
  assert.match(text(at(full, 'logins')), /1 saved\.\s*Show/);
  assert.equal(at(full, 'sources'), null, 'its mail is in Connected');
  assert.match(text(at(full, 'composio')), /On, with your own key\. 2 apps use it\.\s*Manage/);
  const fresh = page({ data: list() });
  assert.match(text(at(fresh, 'logins')), /None yet\. A bot asks before it saves one\./);
  assert.match(text(at(fresh, 'sources')), /Not connected\..*Set up/);
  assert.match(text(at(fresh, 'composio')), /Not set up\. Apps ask for it the first time\.\s*Set up/);
  assert.match(text(at(page({ data: list([], { vault: { status: 'locked' } }) }), 'logins')), /Unlock Bitwarden to list saved logins\.\s*Unlock Bitwarden/);
  assert.match(text(at(fresh, 'vault')), /In your own kwant on this computer/);
  assert.match(text(page({ initialOpen: 'logins' }).querySelector('[data-other-panel="logins"]')), /shop\.example\.com/);
});

test('kwant Cloud never says "this computer"', () => {
  const root = page({ data: list([conn(), conn({ id: 'mcp:py', name: 'py', detail: '/usr/bin/python3' })]) }, true);
  assert.match(text(rowOf(root, 'mcp:gh')), /Its login is kept on kwant Cloud\./);
  assert.match(text(rowOf(root, 'mcp:py')), /MCP server on kwant Cloud\./);
  assert.equal(text(root.querySelector('[data-own-server] p')), 'Paste its address.', 'a command server can’t start on Cloud: no Node or Python there');
  assert.match(text(root.querySelector('[data-other="vault"]')), /kept\s*Kept on kwant Cloud, unless a row says otherwise\. Secrets never show here\.$/);
  assert.doesNotMatch(text(root), /this computer|vault on kwant Cloud/);
});

test('Notes from bots agrees with the rows before its own count arrives', () => {
  const at = (root) => text(root.querySelector('[data-other="notes"]'));
  const noted = list([conn({ notes: { open: 2, broke: 0 } }), conn({ id: 'mcp:linear', name: 'Linear', notes: { open: 1, broke: 1 } })]);
  assert.match(at(page({ data: noted })), /3 open\.\s*Show/);
  assert.match(at(page({ data: noted, initialNoteCounts: { all: 4, fixed: 1 } })), /4 open, 1 fixed\./, 'the real count wins once it is in');
  assert.match(at(page({ data: noted, initialNoteCounts: { all: 0, fixed: 0 } })), /3 open\./, 'a count older than the list never says fewer than the rows');
  assert.match(at(page({ data: list([conn()]) })), /None yet\./);
});

test('every list, field and button has a name, and each row’s buttons say which row', async () => {
  const { default: axe } = await import('axe-core');
  const v = mount('page', props({ data: list([OUT, conn(), OFF, behind()], { catalog: [composio()] }) }));
  dom.window.eval(axe.source);
  const r = await dom.window.axe.run(v.host, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
  assert.deepEqual(r.violations.map((x) => `${x.id}: ${x.nodes.map((n) => n.html.slice(0, 120)).join(' | ')}`), []);
  const names = [...v.host.querySelectorAll('[data-choose-bots], [data-manage-tools], [data-check-now]')].map((b) => b.getAttribute('aria-label'));
  assert.equal(new Set(names).size, names.length, names.join('\n'));
  v.unmount();
});

test('colours are tokens: no hex in the new files, and Connected is never a holo', () => {
  for (const f of ['plugins.ts', 'components/PluginsPage.tsx', 'components/PluginsRow.tsx', 'styles/plugins.css']) {
    assert.doesNotMatch(src(f), /#[0-9a-f]{6}\b|#[0-9a-f]{3}\b(?![\w-])/i, f);
    assert.doesNotMatch(src(f), /Sticker|holo/i, f);
  }
});
