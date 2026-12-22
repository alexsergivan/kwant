// search-finds-everything (#1812): Ctrl K also finds bots, teams, channels and pages, grouped above the message
// results; the empty box lists recent chats; Enter opens the first hit, and the arrow keys move through every group.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';
const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'https://kwant.example/', pretendToBeVisual: true });
Object.defineProperty(dom.window.navigator, 'userAgent', { value: IPHONE, configurable: true });
Object.defineProperty(dom.window.navigator, 'maxTouchPoints', { value: 5, configurable: true });
Object.defineProperty(dom.window, 'isSecureContext', { value: true, configurable: true });
dom.window.matchMedia = (q) => ({ matches: /max-width: 767px/.test(q), media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const calls = [];
let routes = {};
g.fetch = g.window.fetch = async (url, init) => {
  const u = String(url);
  calls.push({ url: u, method: init?.method ?? 'GET' });
  const path = u.split('?')[0];
  const r = routes[`${init?.method ?? 'GET'} ${path}`] ?? routes[path];
  return r ? r(u) : json({});
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SearchModal } from './src/components/SearchModal';
  export * from './src/searchPlaces';
`);
const { React, createRoot } = m;
const h = React.createElement;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (n = 10) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};

const bot = (id, name, title = '') => ({ id, name, title, persona_prompt: '', avatar_sprite: 'chef', driver_type: 'llm', preferred_model: 'auto' });
const kwants = [bot('k1', 'Baker', 'Bread and pastry'), bot('k2', 'Ada', 'Tech lead'), bot('k3', 'Rigel', 'QA for the backend')];
const teams = [{ id: 't1', name: 'Bakery crew', icon: 'users', lead_kwant_id: 'k1', member_kwants: ['k1'] }];
const channels = [
  { id: 'c1', name: 'general', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' },
  { id: 'c2', name: 'bake-off', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' },
  // Team "Bakery crew"'s own chat: the server names it `team-<team name>`.
  { id: 'c3', name: 'team-Bakery crew', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' },
];
const pages = m.searchPages({ missionBoard: true, devDesk: true, plugins: true });
const HIT = { message_id: 'msg1', channel_id: 'c1', channel_name: 'general', kwant_id: null, author: 'Baker', snippet: 'the <mark>board</mark> meeting', created_at: '2026-11-30T08:00:00Z' };

let mounted = null;
async function mount(props = {}) {
  // A failed test never leaves its rows for the next one.
  mounted?.unmount();
  document.body.innerHTML = '';
  const root = createRoot(document.body.appendChild(document.createElement('div')));
  const opened = [];
  const jumps = [];
  root.render(
    h(m.SearchModal, {
      isOpen: true,
      onClose() {},
      kwants,
      teams,
      channels,
      pages,
      onJump: (x) => jumps.push(x),
      onOpenPlace: (p) => opened.push(p),
      ...props,
    }),
  );
  await settle();
  mounted = root;
  return { root, opened, jumps };
}

const input = () => document.querySelector('input[role="combobox"]');
function typeNow(text) {
  const set = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  set.call(input(), text);
  input().dispatchEvent(new window.Event('input', { bubbles: true }));
}
async function type(text) {
  typeNow(text);
  await wait(320);
  await settle(20);
}
const key = async (k) => {
  input().dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true }));
  await settle();
};
const groupNames = () => [...document.querySelectorAll('#search-results [role="group"]')].map((x) => x.getAttribute('aria-label'));

test('searchPages: sidebar pages only when on, every Settings tab with where it sits', () => {
  const off = m.searchPages({});
  assert.ok(!off.some((p) => p.id === 'board'), 'no Mission board when it is off');
  assert.ok(!off.some((p) => p.id === 'dev'), 'no Dev desk outside Dev mode');
  assert.ok(!off.some((p) => p.id === 'settings-life'), 'no Life tab when Life is off');
  const board = pages.find((p) => p.id === 'board');
  assert.deepEqual(board.view, { kind: 'board' });
  assert.deepEqual(pages.find((p) => p.id === 'routines').view, { kind: 'settings', scope: 'space', tab: 'routines' });
  const teamsTab = pages.find((p) => p.id === 'settings-teams');
  assert.equal(teamsTab.label, 'Teams');
  assert.equal(teamsTab.path, 'Settings › This space');
  assert.equal(pages.find((p) => p.id === 'settings-app-usage').path, 'Settings › All spaces');
  assert.equal(pages.filter((p) => p.id === 'routines' || p.id === 'settings-routines').length, 1, 'Routines once');
});

test('matchPlaces: name starts first, then a word, then inside; a team chat is not a channel twice', () => {
  const g = m.matchPlaces('bak', { kwants, teams, channels, pages });
  assert.deepEqual(g.bots.map((r) => r.key), ['team-t1', 'bot-k1'], 'team and bot that start with it, team first');
  assert.deepEqual(g.channels.map((r) => r.key), ['channel-c2'], 'the team chat team-Bakery crew is found as the team');
  assert.equal(m.matchPlaces('@bak', { kwants, teams }).bots[0].key, 'team-t1', '@ is how the sidebar writes a team');
  assert.equal(m.matchPlaces('backend', { kwants }).bots[0].key, 'bot-k3', 'a role matches too');
  assert.equal(m.matchPlaces('lead', { kwants }).bots[0].key, 'bot-k2');
  assert.equal(m.matchPlaces('#gen', { kwants, channels }).channels[0].key, 'channel-c1', 'the # label matches');
  assert.equal(m.matchPlaces('tasks', { kwants, pages }).pages[0].key, 'page-board', 'other words for a page');
  assert.equal(m.matchPlaces('usage', { kwants, pages }).pages[0].page.path, 'Settings › All spaces');
  assert.equal(m.matchPlaces('settings usage', { kwants, pages }).pages[0].page.id, 'settings-app-usage', 'path and name together');
  assert.ok(!m.matchPlaces('ba', { kwants, pages }).pages.some((r) => r.page.id === 'board'), 'a hidden word matches only from its start');
  assert.deepEqual(m.matchPlaces('  ', { kwants, teams, channels, pages }), { bots: [], channels: [], pages: [] });
  assert.equal(m.matchRank('a.b', 'xa.b'), 3, 'the term is text, never a pattern');
  const many = Array.from({ length: 9 }, (_, i) => bot(`b${i}`, `Bot ${i}`));
  assert.equal(m.matchPlaces('bot', { kwants: many }).bots.length, m.PLACE_ROWS);
});

test('an unowned team- channel is a channel; a team chat is kept out, even in other case (search-unowned-team-channel)', () => {
  // The server names a team's chat `team-<team name>` (db/mod.rs), so team "Bakery crew" chats in "team-Bakery crew".
  const crew = [{ id: 't1', name: 'Bakery crew', icon: 'users', lead_kwant_id: 'k1', member_kwants: ['k1'] }];
  const lunch = { id: 'c4', name: 'team-lunch', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' };
  const chat = { id: 'c5', name: 'team-Bakery crew', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' };
  const all = [...channels, lunch, chat];
  // No team is called lunch, so the sidebar lists team-lunch under Channels, and search finds it there.
  assert.deepEqual(m.matchPlaces('lunch', { kwants, teams: crew, channels: all, pages }).channels.map((r) => r.key), ['channel-c4']);
  assert.deepEqual(m.matchPlaces('@lunch', { kwants, teams: crew, channels: all }).channels.map((r) => r.key), ['channel-c4'], 'as the sidebar writes it');
  const g = m.matchPlaces('bakery', { kwants, teams: crew, channels: all, pages });
  assert.deepEqual(g.bots.map((r) => r.key), ['team-t1'], 'the team chat comes up as the team');
  assert.ok(!g.channels.some((r) => r.key === 'channel-c5'), 'and not again under Channels');
  // A team renamed by an older version kept its chat under another case; it is still that team's chat.
  const renamed = [{ id: 't2', name: 'bakery-crew', icon: 'users', lead_kwant_id: 'k1', member_kwants: ['k1'] }];
  const old = { id: 'c6', name: 'team-Bakery-Crew', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' };
  assert.deepEqual(m.matchPlaces('bakery', { kwants, teams: renamed, channels: [old] }).channels, [], 'case aside');
  // A chat carrying its team's id is that team's chat whatever its name.
  const byId = { id: 't2', name: 'team-ovens', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' };
  assert.deepEqual(m.matchPlaces('ovens', { kwants, teams: renamed, channels: [byId] }).channels, [], 'id match');
  // With no teams loaded no channel is a team chat, the same as the sidebar.
  assert.deepEqual(m.matchPlaces('lunch', { kwants, channels: [lunch] }).channels.map((r) => r.key), ['channel-c4'], 'no teams');
});

test('F2: a whole name typed ranks above a longer name that starts with it, bot or team', () => {
  const crew = [{ id: 't2', name: 'bakery-crew', icon: 'users', lead_kwant_id: 'k1', member_kwants: ['k1'] }];
  assert.deepEqual(m.matchPlaces('baker', { kwants, teams: crew }).bots.map((r) => r.key), ['bot-k1', 'team-t2'], 'the bot Baker first');
  assert.deepEqual(m.matchPlaces('BAKER ', { kwants, teams: crew }).bots.map((r) => r.key), ['bot-k1', 'team-t2'], 'case and spaces aside');
  assert.deepEqual(m.matchPlaces('bakery-crew', { kwants, teams: crew }).bots.map((r) => r.key), ['team-t2'], 'and the team when its whole name is typed');
  assert.equal(m.matchRank('baker', 'Baker'), 0);
  assert.equal(m.matchRank('baker', 'bakery-crew'), 1);
});

test('rememberChat keeps the newest five, once each, per space', () => {
  localStorage.clear();
  for (const id of ['a', 'b', 'c', 'd', 'e', 'f']) m.rememberChat('s1', { kind: 'bot', id });
  m.rememberChat('s1', { kind: 'bot', id: 'c' });
  assert.deepEqual(m.readRecentChats('s1').map((r) => r.id), ['c', 'f', 'e', 'd', 'b']);
  assert.deepEqual(m.readRecentChats('s2'), []);
  localStorage.setItem('kwant.search.recent.s3', '{not json');
  assert.deepEqual(m.readRecentChats('s3'), []);
  const rows = m.recentRows([{ kind: 'channel', id: 'gone' }, { kind: 'team', id: 't1' }, { kind: 'bot', id: 'k2' }], { kwants, teams, channels });
  assert.deepEqual(rows.map((r) => r.key), ['recent-team-t1', 'recent-bot-k2'], 'a deleted chat drops out');
});

test('groups sit above the message results, in order: Bots & teams, Channels, Pages, then chats', async () => {
  routes = { '/api/search': () => json([HIT]), '/api/search/extra': () => json({ notes: [], files: [] }) };
  const { root } = await mount();
  await type('ba');
  const names = groupNames();
  assert.deepEqual(names.slice(0, 2), ['Bots & teams', 'Channels']);
  assert.ok(names.length >= 3, 'chat results follow');
  await type('board');
  assert.deepEqual(groupNames().slice(0, 1), ['Pages']);
  assert.ok(groupNames().length >= 2, 'the message hit is still listed under the pages');
  const first = document.querySelector('[role="option"]');
  assert.match(first.textContent, /Mission board/);
  assert.equal(first.dataset.index, '0');
  root.unmount();
});

test('Enter opens the first hit at once, before the server answers', async () => {
  routes = { '/api/search': () => new Promise(() => {}), '/api/search/extra': () => new Promise(() => {}) };
  const { root, opened } = await mount();
  typeNow('rig');
  await settle();
  await key('Enter');
  assert.equal(opened.length, 1);
  assert.equal(opened[0].kind, 'bot');
  assert.equal(opened[0].kwant.id, 'k3');
  root.unmount();
});

test('arrow keys move through every group and wrap; Enter opens the highlighted row', async () => {
  routes = { '/api/search': () => json([HIT]), '/api/search/extra': () => json({ notes: [], files: [] }) };
  const { root, opened, jumps } = await mount();
  await type('ba');
  const opts = () => [...document.querySelectorAll('[role="option"]')];
  const n = opts().length;
  assert.ok(n >= 3);
  assert.equal(input().getAttribute('aria-activedescendant'), opts()[0].id);
  await key('ArrowDown');
  assert.equal(input().getAttribute('aria-activedescendant'), opts()[1].id);
  const firstChannel = opts().findIndex((o) => o.dataset.place === 'channel');
  assert.ok(firstChannel > 1);
  for (let i = 1; i < firstChannel; i++) await key('ArrowDown');
  assert.equal(opts()[firstChannel].getAttribute('aria-selected'), 'true', 'into the Channels group');
  await key('Enter');
  assert.equal(opened.at(-1).kind, 'channel');
  assert.equal(opened.at(-1).channel.id, 'c2');
  for (let i = 0; i <= firstChannel; i++) await key('ArrowUp');
  assert.equal(opts()[n - 1].getAttribute('aria-selected'), 'true', 'up from the top wraps to the last row');
  await key('Enter');
  assert.equal(jumps.at(-1).message_id, 'msg1', 'the last row is the chat line');
  root.unmount();
});

test('a team row opens the team, a page row its view; ids never collide', async () => {
  routes = { '/api/search': () => json([]), '/api/search/extra': () => json({ notes: [], files: [] }) };
  const { root, opened } = await mount();
  await type('bakery');
  const opts = [...document.querySelectorAll('[role="option"]')];
  assert.equal(new Set(opts.map((o) => o.id)).size, opts.length);
  opts[0].dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  assert.equal(opts[0].textContent, '@Bakery crewTeam', 'the team reads as in the sidebar');
  assert.ok(opts[0].className.includes('flex items-center'), 'the row centres its line in the 44 px phone box');
  assert.equal(opened[0].kind, 'team');
  assert.equal(opened[0].team.id, 't1');
  await type('dev desk');
  document.querySelector('[role="option"]').dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  assert.equal(opened[1].kind, 'page');
  assert.deepEqual(opened[1].page.view, { kind: 'dev' });
  assert.equal(document.querySelector('#search-results [role="status"]'), null, 'a place hit is not "Nothing matches"');
  root.unmount();
});

test('the empty box lists recent chats; Enter opens the newest', async () => {
  routes = {};
  const { root, opened } = await mount({ recent: [{ kind: 'bot', id: 'k2' }, { kind: 'channel', id: 'c1' }, { kind: 'bot', id: 'gone' }] });
  assert.deepEqual(groupNames(), ['Recent chats']);
  const opts = [...document.querySelectorAll('[role="option"]')];
  assert.equal(opts.length, 2);
  assert.match(opts[0].textContent, /Ada/);
  assert.match(opts[1].textContent, /#general/);
  await key('Enter');
  assert.equal(opened[0].kind, 'bot');
  assert.equal(opened[0].kwant.id, 'k2');
  root.unmount();
});

// search-enter-skips-open-chat (Radar sweep 67 pick 4, #1812 QA N3): the chat on screen now is always the newest
// recent chat, so Ctrl K then Enter re-opened it. The empty box leaves it out; Enter goes back to the previous chat.
test('search-enter-skips-open-chat: the empty box leaves out the open chat; Enter opens the previous one', async () => {
  routes = {};
  const { root, opened } = await mount({ recent: [{ kind: 'bot', id: 'k2' }, { kind: 'channel', id: 'c1' }], openChat: { kind: 'bot', id: 'k2' } });
  assert.deepEqual(groupNames(), ['Recent chats']);
  const opts = [...document.querySelectorAll('[role="option"]')];
  assert.equal(opts.length, 1);
  assert.match(opts[0].textContent, /#general/);
  await key('Enter');
  assert.equal(opened.length, 1);
  assert.equal(opened[0].kind, 'channel');
  assert.equal(opened[0].channel.id, 'c1');
  root.unmount();
});

test('search-enter-skips-open-chat: with no open chat nothing is dropped', async () => {
  routes = {};
  const { root } = await mount({ recent: [{ kind: 'bot', id: 'k2' }, { kind: 'channel', id: 'c1' }], openChat: null });
  const opts = [...document.querySelectorAll('[role="option"]')];
  assert.deepEqual(opts.map((o) => (/Ada/.test(o.textContent) ? 'k2' : /#general/.test(o.textContent) ? 'c1' : '?')), ['k2', 'c1']);
  root.unmount();
});

test('search-enter-skips-open-chat: the open chat as the only recent one leaves no Recent chats header', async () => {
  routes = {};
  const { root, opened } = await mount({ recent: [{ kind: 'team', id: 't1' }], openChat: { kind: 'team', id: 't1' } });
  assert.deepEqual(groupNames(), []);
  assert.equal(document.querySelectorAll('[data-search-group="recent"]').length, 0);
  assert.equal(document.querySelectorAll('[role="option"]').length, 0);
  assert.match(document.querySelector('#search-results').textContent, /Type a word to find a bot, team, channel or page/);
  await key('Enter');
  assert.equal(opened.length, 0);
  root.unmount();
});

test('search-enter-skips-open-chat: a typed query still finds the open chat, ranked as before', async () => {
  routes = { '/api/search': () => json([]), '/api/search/extra': () => json({ notes: [], files: [] }) };
  const { root, opened } = await mount({ recent: [{ kind: 'bot', id: 'k2' }, { kind: 'channel', id: 'c1' }], openChat: { kind: 'bot', id: 'k2' } });
  await type('ada');
  assert.ok(!groupNames().includes('Recent chats'));
  assert.equal(groupNames()[0], 'Bots & teams');
  await key('Enter');
  assert.equal(opened[0].kind, 'bot');
  assert.equal(opened[0].kwant.id, 'k2');
  root.unmount();
});

test('search-enter-skips-open-chat: recentRows leaves out only the open chat, matched by kind and id', () => {
  const recent = [{ kind: 'bot', id: 'k2' }, { kind: 'team', id: 't1' }, { kind: 'channel', id: 'c1' }];
  const ids = (rows) => rows.map((r) => r.kwant?.id ?? r.team?.id ?? r.channel?.id);
  assert.deepEqual(ids(m.recentRows(recent, { kwants, teams, channels }, { kind: 'team', id: 't1' })), ['k2', 'c1']);
  assert.deepEqual(ids(m.recentRows(recent, { kwants, teams, channels }, { kind: 'channel', id: 'k2' })), ['k2', 't1', 'c1']);
  assert.deepEqual(ids(m.recentRows(recent, { kwants, teams, channels }, null)), ['k2', 't1', 'c1']);
  assert.deepEqual(ids(m.recentRows(recent, { kwants, teams, channels })), ['k2', 't1', 'c1']);
});

test('search-enter-skips-open-chat: shownChat names the chat on screen, and nothing while it is covered', () => {
  assert.equal(typeof m.shownChat, 'function');
  const chat = { page: 'chat', settingsOpen: false, threadOpen: false, phoneList: false, selectedId: 'k2', isChannel: false, teamId: null };
  assert.deepEqual(m.shownChat(chat), { kind: 'bot', id: 'k2' });
  assert.deepEqual(m.shownChat({ ...chat, selectedId: 'c1', isChannel: true }), { kind: 'channel', id: 'c1' });
  // A team's own channel is listed as the team, as rememberChat keeps it.
  assert.deepEqual(m.shownChat({ ...chat, selectedId: 'c3', isChannel: true, teamId: 't1' }), { kind: 'team', id: 't1' });
  assert.equal(m.shownChat({ ...chat, page: 'board' }), null);
  assert.equal(m.shownChat({ ...chat, settingsOpen: true }), null);
  assert.equal(m.shownChat({ ...chat, threadOpen: true }), null);
  assert.equal(m.shownChat({ ...chat, phoneList: true }), null);
  assert.equal(m.shownChat({ ...chat, selectedId: '' }), null);
});

test('search-enter-skips-open-chat: App passes the chat on screen to search', async () => {
  const fs = await import('node:fs');
  const app = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const modal = app.slice(app.indexOf('<SearchModal'), app.indexOf('/>', app.indexOf('onOpenNote=', app.indexOf('<SearchModal'))));
  assert.match(modal, /openChat=\{shownChat\(\{ page, settingsOpen: !!spaceSettingsTab, threadOpen: !!openThreadId, /);
});

test('without onOpenPlace search stays as it was: no place groups, no recent list', async () => {
  routes = { '/api/search': () => json([HIT]), '/api/search/extra': () => json({ notes: [], files: [] }) };
  const { root } = await mount({ onOpenPlace: undefined, recent: [{ kind: 'bot', id: 'k2' }] });
  assert.deepEqual(groupNames(), []);
  await type('ba');
  assert.ok(!groupNames().includes('Bots & teams'));
  root.unmount();
});

// F1 (#1812 QA): a chat picked from search while Settings is up must close Settings, or it changes underneath.
const settingsSpy = (settingsOpen) => {
  const log = [];
  return {
    log,
    to: {
      settingsOpen,
      closeSettings: () => log.push('close settings'),
      openPlace: (t) => log.push(`open ${t.kind} ${t.kwant?.id ?? t.team?.id ?? t.channel?.id ?? t.page?.id}`),
      jump: (hit) => log.push(`jump ${hit.message_id}`),
    },
  };
};

test('F1: a bot, team, channel or message picked while Settings is up closes Settings first', () => {
  for (const [place, opened] of [
    [{ kind: 'bot', kwant: kwants[0] }, 'open bot k1'],
    [{ kind: 'team', team: teams[0] }, 'open team t1'],
    [{ kind: 'channel', channel: channels[1] }, 'open channel c2'],
  ]) {
    const s = settingsSpy(true);
    m.openSearchPick({ place }, s.to);
    assert.deepEqual(s.log, ['close settings', opened], place.kind);
  }
  const hit = settingsSpy(true);
  m.openSearchPick({ hit: HIT }, hit.to);
  assert.deepEqual(hit.log, ['close settings', 'jump msg1'], 'a message hit too');
  const page = settingsSpy(true);
  m.openSearchPick({ place: { kind: 'page', page: pages.find((p) => p.id === 'settings-app-usage') } }, page.to);
  assert.deepEqual(page.log, ['open page settings-app-usage'], 'a page opens its own view, Settings or not');
  const closed = settingsSpy(false);
  m.openSearchPick({ place: { kind: 'bot', kwant: kwants[0] } }, closed.to);
  assert.deepEqual(closed.log, ['open bot k1'], 'nothing to close when Settings is not up');
});

test('F1: from Settings, Ctrl K "baker" Enter closes Settings and opens the bot Baker', async () => {
  const s = settingsSpy(true);
  await mount({
    teams: [...teams, { id: 't2', name: 'bakery-crew', icon: 'users', lead_kwant_id: 'k1', member_kwants: ['k1'] }],
    onOpenPlace: (place) => m.openSearchPick({ place }, s.to),
    onJump: (hit) => m.openSearchPick({ hit }, s.to),
  });
  await type('baker');
  await key('Enter');
  assert.deepEqual(s.log, ['close settings', 'open bot k1']);
});

test('F1: App sends every search pick through openSearchPick, with Settings open or closed', async () => {
  const { readFileSync } = await import('node:fs');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const modal = app.slice(app.indexOf('<SearchModal'), app.indexOf('/>', app.indexOf('onOpenNote=', app.indexOf('<SearchModal'))));
  assert.match(modal, /onOpenPlace=\{\(place: PlaceTarget\) => openSearchPick\(\{ place \}, searchPickTo\)\}/);
  assert.match(modal, /onJump=\{\(hit\) => openSearchPick\(\{ hit \}, searchPickTo\)\}/);
  assert.match(app, /settingsOpen: !!spaceSettingsTab,\s+closeSettings: closeSpaceSettings,/);
});
