// tg-mini-app (santa-public/telegram-mini-app.md, Iris's PR 2): santa.kwant.si as a Telegram Mini App. Our own bridge
// (guest/src/tg/bridge.ts, a lazy chunk) with a stubbed TelegramWebviewProxy and a stubbed web.telegram.org parent
// frame; start-param routing; the join name prefill and the never-sent rule; Telegram's share path_full; and the page
// unchanged outside Telegram. /info.telegram is Lin's PR 1 contract, stubbed by the fakes (desk-santa-tg). The browser
// half is guest/e2e/telegram.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, existsSync, readdirSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import { DeskBox } from '../guest/fake/desk.mjs';
import { SantaBox } from '../guest/fake/santa.mjs';

const dom = new JSDOM('<!doctype html><html><body><div id="app"></div></body></html>', { url: 'http://localhost/p/t', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SVGElement', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
if (!g.CSS) g.CSS = { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };

const m = await loadBundled(`
  export { tgLaunched, TG_KEY } from './guest/src/tg/launch';
  export { startTelegram, readLaunch, sharePath, isDark, atLeast, query, Bridge, TG_ORIGIN, BOT } from './guest/src/tg/bridge';
  export { santaCard } from './guest/src/desk/santa-card';
  export { bell, dIcon } from './guest/src/desk/look';
  export { DeskApp } from './guest/src/desk/app';
  export { SantaApp } from './guest/src/santa/app';
  export { Api } from './guest/src/api';
`);
const flush = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};

// ---------- a stubbed Telegram ----------

const RAIL = { dark: '#0c0a1c', light: '#f3f1f9' };
const USER = { id: 987654321, first_name: 'Olena', last_name: 'K', username: 'olena_secret', language_code: 'uk', photo_url: 'https://t.me/i/userpic/320/olena.jpg' };
const THEME = { light: { bg_color: '#ffffff', text_color: '#000000', button_color: '#2481cc' }, dark: { bg_color: '#17212b', text_color: '#f5f5f5', button_color: '#5288c1' } };

/** The hash Telegram opens a Mini App with (encoded like Telegram does: tgWebAppData is itself a query string). */
function launchHash({ user = USER, start, version = '8.0', platform = 'android', theme = THEME.dark } = {}) {
  const data = new URLSearchParams({ query_id: 'AAHdF6IQAAAAAN0XohDhrOrc', user: JSON.stringify(user), auth_date: '1765300000', ...(start ? { start_param: start } : {}), hash: 'c501b71e775f74ce10e377dea85a7ea24ecd640b223ea86dfe453e0eaed2e2b2' });
  const p = new URLSearchParams({ tgWebAppData: data.toString(), tgWebAppVersion: version, tgWebAppPlatform: platform, ...(theme ? { tgWebAppThemeParams: JSON.stringify(theme) } : {}) });
  return `#${p.toString()}`;
}

/** A window as the bridge sees it: in Telegram's app (proxy) or in web.telegram.org's iframe (parent). */
function tgWin({ hash = '', search = '', path = '/p/k7xq2m', proxy = true, iframe = false, session } = {}) {
  const posted = [];
  const sent = [];
  const replaced = [];
  const listeners = [];
  const ss = session ?? new Map();
  const html = document.documentElement;
  html.removeAttribute('data-tg');
  const w = {
    location: { hash, search, pathname: path, href: `https://santa.kwant.si${path}${search}${hash}`, replace: (u) => replaced.push(u) },
    history: { replaceState: (_d, _t, url) => {
      const u = new URL(url, 'http://x');
      w.location.hash = u.hash;
      w.location.search = u.search;
      w.location.href = `https://santa.kwant.si${u.pathname}${u.search}${u.hash}`;
    } },
    sessionStorage: { getItem: (k) => ss.get(k) ?? null, setItem: (k, v) => ss.set(k, v), removeItem: (k) => ss.delete(k) },
    document,
    getComputedStyle: () => ({ getPropertyValue: (k) => (k === '--kw-surface-rail' ? RAIL[html.getAttribute('data-tg') === 'light' ? 'light' : 'dark'] : '') }),
    addEventListener: (t, f) => listeners.push([t, f]),
  };
  const parent = { postMessage: (data, origin) => sent.push({ data, origin }) };
  w.parent = iframe ? parent : w;
  if (proxy) w.TelegramWebviewProxy = { postEvent: (type, data) => posted.push([type, JSON.parse(data)]) };
  const fire = (data, { origin = m.TG_ORIGIN, source = parent } = {}) => {
    for (const [t, f] of listeners) if (t === 'message') f({ data, origin, source });
  };
  return { w, posted, sent, replaced, ss, parent, fire, html };
}

// ---------- launch: who loads the bridge ----------

test('launch: only a Telegram launch (hash params, ?tgWebAppStartParam=, or an earlier Telegram page in this tab) loads the bridge', () => {
  const w = (hash, search = '', kept = null) => ({ location: { hash, search }, sessionStorage: { getItem: () => kept } });
  assert.equal(m.tgLaunched(w(launchHash())), true);
  assert.equal(m.tgLaunched(w('#tgWebAppVersion=8.0')), true);
  assert.equal(m.tgLaunched(w('', '?tgWebAppStartParam=k7xq2m')), true);
  assert.equal(m.tgLaunched(w('', '', '{"v":"8.0"}')), true, 'routed or reloaded inside Telegram');
  for (const [h, s] of [['', ''], ['#host=abcdef', ''], ['#screen=1', ''], ['', '?say=hi'], ['#xtgWebApp=1', ''], ['', '?xtgWebAppStartParam=1']]) assert.equal(m.tgLaunched(w(h, s)), false, `${h}${s}`);
  assert.equal(m.tgLaunched({ location: { hash: '', search: '' }, sessionStorage: null }), false, 'no sessionStorage');
  assert.equal(m.TG_KEY, 'kw-tg');
});

// ---------- the stubbed proxy (Telegram's apps) ----------

test('proxy: ready, expand, and Telegram\'s header and background take the page\'s own background (dark)', () => {
  const t = tgWin({ hash: launchHash() });
  const r = m.startTelegram(t.w, 'k7xq2m');
  assert.equal(r.routed, false);
  assert.equal(t.html.getAttribute('data-tg'), 'dark');
  assert.deepEqual(t.posted, [
    ['web_app_set_background_color', { color: RAIL.dark }],
    ['web_app_set_header_color', { color: RAIL.dark }],
    ['web_app_ready', ''],
    ['web_app_expand', ''],
  ]);
  assert.equal(t.sent.length, 0, 'the proxy wins over a parent frame');
  assert.ok(!t.posted.some(([, d]) => /#(?:17212b|2481cc|5288c1|ffffff)/i.test(JSON.stringify(d))), 'never Telegram\'s own colours');
});

test('proxy: a light Telegram turns the kwant tokens light; old versions get only what they support', () => {
  const t = tgWin({ hash: launchHash({ theme: THEME.light }) });
  m.startTelegram(t.w, 'k7xq2m');
  assert.equal(t.html.getAttribute('data-tg'), 'light');
  assert.deepEqual(t.posted.slice(0, 2), [['web_app_set_background_color', { color: RAIL.light }], ['web_app_set_header_color', { color: RAIL.light }]]);
  const old = tgWin({ hash: launchHash({ version: '6.2' }) });
  m.startTelegram(old.w, 'k7xq2m');
  assert.deepEqual(old.posted.map(([e]) => e), ['web_app_set_background_color', 'web_app_ready', 'web_app_expand'], '6.2: no free header colour (6.9+)');
  const older = tgWin({ hash: launchHash({ version: '6.0' }) });
  m.startTelegram(older.w, 'k7xq2m');
  assert.deepEqual(older.posted.map(([e]) => e), ['web_app_ready', 'web_app_expand'], '6.0: no colours at all');
  const none = tgWin({ hash: launchHash({ theme: null }) });
  m.startTelegram(none.w, 'k7xq2m');
  assert.equal(none.html.getAttribute('data-tg'), null, 'no theme: the page keeps its own dark');
  assert.deepEqual(none.posted[0], ['web_app_set_background_color', { color: RAIL.dark }]);
});

test('proxy: theme_changed from the app switches light and dark; other events are ignored', () => {
  const t = tgWin({ hash: launchHash() });
  m.startTelegram(t.w, 'k7xq2m');
  t.posted.length = 0;
  t.w.Telegram.WebView.receiveEvent('theme_changed', { theme_params: THEME.light });
  assert.equal(t.html.getAttribute('data-tg'), 'light');
  assert.deepEqual(t.posted, [['web_app_set_background_color', { color: RAIL.light }], ['web_app_set_header_color', { color: RAIL.light }]]);
  t.w.TelegramGameProxy.receiveEvent('theme_changed', { theme_params: THEME.dark });
  assert.equal(t.html.getAttribute('data-tg'), 'dark', 'older apps call TelegramGameProxy');
  t.w.Telegram.WebView.receiveEvent('viewport_changed', { height: 400 });
  t.w.Telegram.WebView.receiveEvent('theme_changed', { theme_params: { bg_color: 'not a colour' } });
  assert.equal(t.html.getAttribute('data-tg'), 'dark');
  assert.equal(JSON.parse(t.ss.get('kw-tg')).c, 'dark', 'kept for the next page in this tab');
});

test('proxy: Send in Telegram opens t.me/share/url through web_app_open_tg_link; before 6.1 it navigates to t.me', () => {
  const t = tgWin({ hash: launchHash() });
  const r = m.startTelegram(t.w, 'k7xq2m');
  t.posted.length = 0;
  const p = r.invite('kwantSantaBot', 'https://santa.kwant.si/p/k7xq2m', 'Office Santa');
  r.open(p);
  assert.deepEqual(t.posted, [['web_app_open_tg_link', { path_full: p }]]);
  r.open('https://evil.example/');
  assert.equal(t.posted.length, 1, 'only a t.me path');
  const old = tgWin({ hash: launchHash({ version: '6.0' }) });
  m.startTelegram(old.w, 'k7xq2m').open(p);
  assert.equal(old.w.location.href, `https://t.me${p}`);
});

// ---------- the stubbed parent frame (web.telegram.org) ----------

test('iframe: events go to the parent frame as {eventType, eventData}, named to web.telegram.org and the kwant.si launcher only', () => {
  const t = tgWin({ hash: launchHash({ version: '7.0' }), proxy: false, iframe: true });
  const r = m.startTelegram(t.w, 'k7xq2m');
  // pocket-telegram: each event goes out twice, once per origin; the browser drops the one that doesn't match the parent.
  assert.deepEqual([...new Set(t.sent.map((s) => s.origin))], ['https://web.telegram.org', 'https://kwant.si']);
  for (let i = 0; i < t.sent.length; i += 2) assert.equal(t.sent[i].data, t.sent[i + 1].data);
  t.sent.splice(0, t.sent.length, ...t.sent.filter((s) => s.origin === 'https://web.telegram.org'));
  assert.deepEqual(t.sent.map((s) => JSON.parse(s.data)), [
    { eventType: 'web_app_set_background_color', eventData: { color: RAIL.dark } },
    { eventType: 'web_app_set_header_color', eventData: { color: RAIL.dark } },
    { eventType: 'web_app_ready', eventData: '' },
    { eventType: 'web_app_expand', eventData: '' },
  ]);
  t.sent.length = 0;
  r.open('/share/url?url=x');
  assert.deepEqual(JSON.parse(t.sent[0].data), { eventType: 'web_app_open_tg_link', eventData: { path_full: '/share/url?url=x' } });
});

test('iframe with a proxy (Telegram Android injects TelegramWebviewProxy into every frame): the parent hears it, the proxy nothing', () => {
  const t = tgWin({ hash: launchHash(), proxy: true, iframe: true });
  const r = m.startTelegram(t.w, 'k7xq2m');
  assert.deepEqual(t.posted, [], 'a framed pocket never calls the proxy');
  const up = t.sent.filter((s) => s.origin === 'https://kwant.si').map((s) => JSON.parse(s.data).eventType);
  assert.deepEqual(up.slice(-2), ['web_app_ready', 'web_app_expand'], 'the launcher hears the ready');
  r.open('/share/url?url=x');
  assert.deepEqual(t.posted, []);
  assert.deepEqual(JSON.parse(t.sent.at(-1).data), { eventType: 'web_app_open_tg_link', eventData: { path_full: '/share/url?url=x' } });
});

test('top frame with a proxy (a box\'s own bot in Telegram\'s apps): the proxy, and no postMessage', () => {
  const t = tgWin({ hash: launchHash(), proxy: true, iframe: false });
  m.startTelegram(t.w, 'k7xq2m');
  assert.deepEqual(t.posted.map(([x]) => x).slice(-2), ['web_app_ready', 'web_app_expand']);
  assert.deepEqual(t.sent, []);
});

test('iframe: theme_changed from the parent switches the scheme; another origin, another source or bad JSON is ignored', () => {
  const t = tgWin({ hash: launchHash(), proxy: false, iframe: true });
  m.startTelegram(t.w, 'k7xq2m');
  const light = JSON.stringify({ eventType: 'theme_changed', eventData: { theme_params: THEME.light } });
  t.fire(light, { origin: 'https://evil.example' });
  t.fire(light, { source: {} });
  t.fire('{not json');
  t.fire({ eventType: 'theme_changed' });
  assert.equal(t.html.getAttribute('data-tg'), 'dark');
  t.fire(light);
  assert.equal(t.html.getAttribute('data-tg'), 'light');
  // pocket-telegram: the kwant.si/tg/ launcher relays Telegram's theme_changed down from its own origin.
  t.fire(JSON.stringify({ eventType: 'theme_changed', eventData: { theme_params: THEME.dark } }), { origin: 'https://kwant.si' });
  assert.equal(t.html.getAttribute('data-tg'), 'dark');
  t.fire(light, { origin: 'https://kwant.si.evil.example' });
  assert.equal(t.html.getAttribute('data-tg'), 'dark');
});

test('outside both (no proxy, not framed): nothing is posted and nothing throws', () => {
  const t = tgWin({ hash: launchHash(), proxy: false, iframe: false });
  const r = m.startTelegram(t.w, 'k7xq2m');
  assert.equal(t.sent.length + t.posted.length, 0);
  r.open('/share/url?url=x');
  assert.equal(t.w.location.href, 'https://t.me/share/url?url=x', 'falls back to t.me like Telegram\'s script');
});

// ---------- start-param routing ----------

test('start param: another valid join code moves the tab to /p/<code> (replace), keeping the Telegram params', () => {
  const t = tgWin({ hash: launchHash({ start: 'q2m9ab' }), path: '/p/k7xq2m' });
  const r = m.startTelegram(t.w, 'k7xq2m');
  assert.equal(r.routed, true);
  assert.deepEqual(t.replaced, ['/p/q2m9ab']);
  assert.equal(t.posted.length, 0, 'the next page says ready');
  const kept = JSON.parse(t.ss.get('kw-tg'));
  assert.deepEqual(kept, { v: '8.0', p: 'android', n: 'Olena', c: 'dark' }, 'params ride along; the start param is used');
  // The next page in the tab: no hash, but the kept params; no second routing.
  const next = tgWin({ path: '/p/q2m9ab', session: t.ss });
  assert.equal(m.tgLaunched(next.w), true);
  const r2 = m.startTelegram(next.w, 'q2m9ab');
  assert.equal(r2.routed, false);
  assert.equal(r2.name, 'Olena');
  assert.equal(next.html.getAttribute('data-tg'), 'dark');
  assert.deepEqual(next.posted.map(([e]) => e), ['web_app_set_background_color', 'web_app_set_header_color', 'web_app_ready', 'web_app_expand']);
});

test('start param: ?tgWebAppStartParam= works too and wins over start_param; the same code, bad values and the organizer key are ignored', () => {
  const q = tgWin({ hash: launchHash({ start: 'aaaaaa' }), search: '?tgWebAppStartParam=q2m9ab' });
  assert.equal(m.startTelegram(q.w, 'k7xq2m').routed, true);
  assert.deepEqual(q.replaced, ['/p/q2m9ab']);
  const only = tgWin({ search: '?tgWebAppStartParam=q2m9ab' });
  assert.equal(m.startTelegram(only.w, 'k7xq2m').routed, true);
  for (const s of ['k7xq2m', 'K7XQ2M', 'k7xq2', 'k7xq2mm', 'k7xq1m', 'k7xqom', '../x', '%2Fp%2Fx', 'abc#host=x', 'host=abcdef', '']) {
    const t = tgWin({ hash: launchHash({ start: s }) });
    const r = m.startTelegram(t.w, 'k7xq2m');
    assert.equal(r.routed, false, JSON.stringify(s));
    assert.deepEqual(t.replaced, [], JSON.stringify(s));
  }
});

test('start param: used once, so a reload or a back to the first page does not route again', () => {
  const t = tgWin({ hash: launchHash({ start: 'q2m9ab' }) });
  m.startTelegram(t.w, 'k7xq2m');
  const back = tgWin({ session: t.ss });
  assert.equal(m.startTelegram(back.w, 'k7xq2m').routed, false);
  assert.deepEqual(back.replaced, []);
});

// ---------- privacy: id, username, photo and raw tgWebAppData never sent, stored or logged ----------

test('privacy: this tab keeps only the first name, version, platform and scheme; the address bar loses the Telegram params', () => {
  const logs = [];
  const orig = { log: console.log, info: console.info, warn: console.warn, error: console.error, debug: console.debug };
  for (const k of Object.keys(orig)) console[k] = (...a) => logs.push(a);
  let t;
  try {
    t = tgWin({ hash: launchHash({ start: 'k7xq2m' }), search: '?tgWebAppStartParam=k7xq2m&say=hi' });
    m.startTelegram(t.w, 'k7xq2m');
  } finally {
    Object.assign(console, orig);
  }
  assert.deepEqual(logs, [], 'nothing logged');
  const stored = [...t.ss.values()].join(' ');
  assert.deepEqual(JSON.parse(t.ss.get('kw-tg')), { v: '8.0', p: 'android', n: 'Olena', c: 'dark' });
  for (const secret of ['987654321', 'olena_secret', 'userpic', 'query_id', 'AAHdF6IQ', 'auth_date', 'c501b71e', 'tgWebAppData', 'last_name', 'language_code']) {
    assert.equal(stored.includes(secret), false, `sessionStorage holds ${secret}`);
    assert.equal(t.w.location.href.includes(secret), false, `address bar holds ${secret}`);
    assert.equal(JSON.stringify(t.posted).includes(secret), false, `posted ${secret}`);
  }
  assert.equal(t.w.location.hash, '');
  assert.equal(t.w.location.search, '?say=hi', 'other params stay');
});

test('privacy: the bridge source never fetches, logs or writes to localStorage or cookies', () => {
  for (const f of ['bridge.ts', 'launch.ts']) {
    const s = readFileSync(new URL(`../guest/src/tg/${f}`, import.meta.url), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    assert.doesNotMatch(s, /\bfetch\(|XMLHttpRequest|sendBeacon|WebSocket|console\.|localStorage|document\.cookie|\.id\b|username|photo_url/, f);
  }
});

test('first name: trimmed, one line, at most 20 characters; anything else is no prefill', () => {
  const name = (user) => {
    const t = tgWin({ hash: launchHash({ user }) });
    return m.startTelegram(t.w, 'k7xq2m').name;
  };
  assert.equal(name({ id: 1, first_name: '  Olena \n  Maria ' }), 'Olena Maria');
  assert.equal(name({ id: 1, first_name: 'Aleksandra-Konstantyna Long' }), 'Aleksandra-Konstanty');
  assert.equal([...name({ id: 1, first_name: 'Аня'.repeat(10) })].length, 20);
  assert.equal(name({ id: 1, first_name: '   ' }), undefined);
  assert.equal(name({ id: 1, first_name: 7 }), undefined);
  assert.equal(name({ id: 1, username: 'x' }), undefined);
  assert.equal(name('not an object'), undefined);
});

// ---------- the share path ----------

test('share: /share/url with t.me/<bot>?startapp=<join code> and the invite line, each encoded once', () => {
  assert.equal(
    m.sharePath('kwantSantaBot', 'https://santa.kwant.si/p/k7xq2m', 'Office & Friends Santa'),
    '/share/url?url=https%3A%2F%2Ft.me%2FkwantSantaBot%3Fstartapp%3Dk7xq2m&text=Join%20Office%20%26%20Friends%20Santa!%20It%20opens%20right%20in%20Telegram%2C%20no%20sign-up.',
  );
  assert.equal(m.sharePath('kwantSantaBot', '/p/k7xq2m', 'Secret Santa'), '/share/url?url=https%3A%2F%2Ft.me%2FkwantSantaBot%3Fstartapp%3Dk7xq2m&text=Join%20our%20Secret%20Santa!%20It%20opens%20right%20in%20Telegram%2C%20no%20sign-up.');
  const p = new URLSearchParams(m.sharePath('kwantSantaBot', 'https://santa.kwant.si/p/k7xq2m', 'Office Santa').split('?')[1]);
  assert.equal(p.get('url'), 'https://t.me/kwantSantaBot?startapp=k7xq2m');
  assert.equal(p.get('text'), 'Join Office Santa! It opens right in Telegram, no sign-up.');
});

test('share: the organizer link never goes into Telegram; bad bots and bad codes give no Send in Telegram', () => {
  const org = m.sharePath('kwantSantaBot', 'https://santa.kwant.si/p/k7xq2m#host=abcdefabcdefabcdef', 'Office Santa');
  assert.doesNotMatch(org, /host|abcdefabcdef/);
  assert.match(org, /startapp%3Dk7xq2m&/);
  for (const bot of ['kwantSanta', '1kwantBot', 'ab', 'kwant Santa Bot', 'kwant/SantaBot', `${'a'.repeat(30)}Bot`, '']) assert.equal(m.sharePath(bot, '/p/k7xq2m', 't'), undefined, bot);
  for (const url of ['https://santa.kwant.si/p/santahost-office', 'https://santa.kwant.si/x/k7xq2m', 'https://santa.kwant.si/p/K7XQ2M', 'javascript:alert(1)', '']) assert.equal(m.sharePath('kwantSantaBot', url, 't'), undefined, url);
});

// ---------- /info.telegram (Lin's PR 1 contract) ----------

test('api: /info.telegram.bot is read only when it is a Telegram bot username (Lin\'s pocket_telegram_bot rule)', () => {
  const bot = (telegram) => {
    const a = new m.Api({}, 't', (j) => j);
    a.take({ ...(telegram === undefined ? {} : { telegram }) });
    return a.tgBot;
  };
  assert.equal(bot({ bot: 'kwantSantaBot' }), 'kwantSantaBot');
  assert.equal(bot({ bot: 'santa_helper_bot' }), 'santa_helper_bot');
  for (const bad of [undefined, null, 'kwantSantaBot', { bot: 'off' }, { bot: '' }, { bot: 'kwantSanta' }, { bot: '1kwantBot' }, { bot: `${'a'.repeat(30)}Bot` }, { bot: 'a/Bot' }, { bot: 7 }]) assert.equal(bot(bad), undefined, JSON.stringify(bad));
  const env = new DeskBox('desk-santa-tg', { code: 't' }).env(false);
  assert.deepEqual(env.telegram, { bot: 'kwantSantaBot' }, 'the fake carries the contract on the public info');
  assert.equal(new DeskBox('desk-santa', { code: 't' }).env(false).telegram, undefined);
});

// ---------- the ready card ----------

const goodCard = {
  kind: 'santa_ready',
  code: 'k7xq2m',
  title: 'Office Santa',
  join_url: 'https://santa.kwant.si/p/k7xq2m',
  organizer_url: 'https://santa.kwant.si/p/k7xq2m#host=abcdefabcdefabcdef',
  reveal: true,
  reveal_at: '2026-12-18T18:00:00Z',
  keep_apart: [],
  gift_on: '2026-12-18',
};
const santaCard = (c, e = {}) => m.santaCard(c, { icon: m.dIcon, face: () => m.bell(28), ...e });
const btns = (el) => [...el.querySelectorAll('button,a')];

test('card: in Telegram with a bot, Send in Telegram is the primary button; Copy invite still copies the plain link', async () => {
  const opened = [];
  const copied = [];
  const t = tgWin({ hash: launchHash() });
  const real = m.startTelegram(t.w, 'k7xq2m');
  const tg = { ...real, open: (p) => opened.push(p) };
  const el = santaCard(goodCard, { tg, bot: 'kwantSantaBot', nav: { clipboard: { writeText: async (x) => copied.push(x) } } });
  document.body.replaceChildren(el);
  const send = btns(el).find((b) => b.textContent === 'Send in Telegram');
  assert.ok(send, 'Send in Telegram');
  assert.equal(send.tagName, 'BUTTON', 'keyboard reachable');
  assert.ok(send.classList.contains('pri'));
  assert.deepEqual(btns(el).filter((b) => b.classList.contains('pri')).map((b) => b.textContent), ['Send in Telegram'], 'one primary');
  send.click();
  assert.deepEqual(opened, ['/share/url?url=https%3A%2F%2Ft.me%2FkwantSantaBot%3Fstartapp%3Dk7xq2m&text=Join%20Office%20Santa!%20It%20opens%20right%20in%20Telegram%2C%20no%20sign-up.']);
  assert.doesNotMatch(opened[0], /host/);
  btns(el).find((b) => b.textContent === 'Copy invite').click();
  await flush();
  assert.deepEqual(copied, ['https://santa.kwant.si/p/k7xq2m'], 'the plain santa.kwant.si link');
  assert.equal(el.outerHTML.includes('abcdefabcdefabcdef'), false);
});

test('card: outside Telegram, or with no bot, or a code Telegram cannot carry, the card is unchanged', () => {
  const t = tgWin({ hash: launchHash() });
  const tg = m.startTelegram(t.w, 'k7xq2m');
  const plain = santaCard(goodCard, {}).outerHTML;
  assert.equal(santaCard(goodCard, { bot: 'kwantSantaBot' }).outerHTML, plain, 'no bridge: as before');
  // Inside Telegram with no /info.telegram: no Send in Telegram, and (Ada, #1912) no Share either; Copy invite is primary.
  const noBot = santaCard(goodCard, { tg });
  assert.deepEqual(btns(noBot).map((b) => b.textContent).filter((x) => /Telegram|Copy invite|Share/.test(x)), ['Copy invite']);
  assert.ok(btns(noBot).find((b) => b.textContent === 'Copy invite').classList.contains('pri'));
  // A code Telegram cannot carry: no Send in Telegram, so the card is the in-Telegram card without a bot (no Share).
  assert.equal(santaCard({ ...goodCard, join_url: 'https://santa.kwant.si/p/santahost-office' }, { tg, bot: 'kwantSantaBot' }).outerHTML.replaceAll('santahost-office', 'k7xq2m'), santaCard(goodCard, { tg }).outerHTML);
  assert.doesNotMatch(plain, /Telegram/);
  const el = santaCard(goodCard, {});
  assert.ok(btns(el).find((b) => b.textContent === 'Copy invite').classList.contains('pri'), 'Copy invite stays primary outside Telegram');
});

test('card: Share is hidden only inside Telegram; outside Telegram it is still there and still shares', async () => {
  const t = tgWin({ hash: launchHash() });
  const tg = m.startTelegram(t.w, 'k7xq2m');
  // The invite row is the card's last .sc-row (the organizer step above has its own Copy link / Open page row).
  const invite = (el) => [...[...el.querySelectorAll('.sc-row')].at(-1).querySelectorAll('button')].map((b) => b.textContent);
  // Inside Telegram, with and without a bot on the box.
  assert.deepEqual(invite(santaCard(goodCard, { tg, bot: 'kwantSantaBot' })), ['Copy invite'], 'in Telegram: Copy invite only');
  assert.equal(btns(santaCard(goodCard, { tg, bot: 'kwantSantaBot' })).some((b) => b.textContent === 'Share'), false);
  assert.deepEqual(invite(santaCard(goodCard, { tg })), ['Copy invite'], 'in Telegram, no bot: Copy invite only');
  // Outside Telegram (no bridge), with and without a bot: Share is there and calls navigator.share as before.
  const shared = [];
  const out = santaCard(goodCard, { bot: 'kwantSantaBot', nav: { share: async (d) => shared.push(d) } });
  assert.deepEqual(invite(out), ['Copy invite', 'Share'], 'outside Telegram: Copy invite and Share');
  assert.deepEqual(invite(santaCard(goodCard, {})), ['Copy invite', 'Share']);
  btns(out).find((b) => b.textContent === 'Share').click();
  await flush();
  assert.deepEqual(shared, [{ title: 'Office Santa', url: 'https://santa.kwant.si/p/k7xq2m' }]);
});

test('card css: a lone Copy invite spans the row', () => {
  const css = readFileSync(new URL('../guest/src/desk/santa-card.css', import.meta.url), 'utf8');
  assert.match(css, /\.sc-row > :only-child \{ grid-column: 1 \/ -1; \}/);
});

// ---------- the desk and the Santa page in Telegram ----------

function harness(Box, name, App, extra = {}) {
  const calls = [];
  const box = new Box(name, { code: 't' });
  let signed = false;
  const fetch = async (url, init = {}) => {
    const path = url.split('/api/pocket/t/')[1] ?? '';
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ url, path, body, init });
    const r = box.handle(path, body ?? {}, { signed, seated: true });
    if (r.cookie) signed = true;
    return { ok: r.status < 400, status: r.status, json: async () => (r.body === null ? Promise.reject(new SyntaxError('empty')) : r.body) };
  };
  const store = new Map();
  const env = {
    fetch,
    WebSocket: undefined,
    setTimeout: () => 0,
    clearTimeout: () => {},
    setInterval: () => 0,
    clearInterval: () => {},
    now: () => Date.parse('2026-12-05T10:00:00Z'),
    location: { pathname: '/p/t', protocol: 'https:', host: 'santa.kwant.si' },
    store: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) },
    card: async () => ({ santaCard: m.santaCard }),
    ...extra,
  };
  const root = document.getElementById('app') ?? document.body.appendChild(Object.assign(document.createElement('div'), { id: 'app' }));
  root.replaceChildren();
  const app = new App(root, env, 't');
  return { app, root, calls, store, $: (s) => root.querySelector(s), text: () => root.textContent.replace(/\s+/g, ' ') };
}
const typeIn = async (el, v) => {
  el.value = v;
  el.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await flush();
};
const telegram = () => m.startTelegram(tgWin({ hash: launchHash() }).w, 't');

test('desk join: the name is prefilled with the Telegram first name and stays editable; only the typed name is sent', async () => {
  const t = harness(DeskBox, 'desk-santa-join-tg', m.DeskApp, { tg: telegram() });
  await t.app.start(null);
  await flush();
  const input = t.$('#d-name');
  assert.equal(input.value, 'Olena');
  assert.equal(input.readOnly || input.disabled, false);
  await typeIn(input, 'Lena');
  t.$('form').dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await flush();
  const join = t.calls.find((c) => /join/.test(c.path));
  assert.equal(join.body.name, 'Lena');
  const wire = JSON.stringify(t.calls.map((c) => [c.url, c.body, c.init.headers ?? null]));
  for (const secret of ['987654321', 'olena_secret', 'userpic', 'query_id', 'tgWebApp', 'auth_date', 'Olena']) assert.equal(wire.includes(secret), false, `sent ${secret}`);
  assert.equal([...t.store.values()].join(' ').includes('987654321'), false);
});

test('desk join: the prefilled name is sent as is when the guest keeps it, and nothing else from Telegram', async () => {
  const t = harness(DeskBox, 'desk-santa-join-tg', m.DeskApp, { tg: telegram() });
  await t.app.start(null);
  await flush();
  t.$('form').dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await flush();
  const join = t.calls.find((c) => /join/.test(c.path));
  assert.equal(join.body.name, 'Olena');
  const wire = JSON.stringify(t.calls.map((c) => [c.url, c.body]));
  for (const secret of ['987654321', 'olena_secret', 'userpic', 'query_id', 'tgWebApp', 'android']) assert.equal(wire.includes(secret), false, `sent ${secret}`);
});

test('desk: in Telegram the ready card leads with Send in Telegram; the same desk outside Telegram is unchanged', async () => {
  const opened = [];
  const real = telegram();
  const t = harness(DeskBox, 'desk-santa-tg', m.DeskApp, { tg: { ...real, open: (p) => opened.push(p) } });
  await t.app.start(null);
  await flush();
  const send = [...t.root.querySelectorAll('[data-santa-card] button')].find((b) => b.textContent === 'Send in Telegram');
  assert.ok(send, 'Send in Telegram on the desk card');
  send.click();
  assert.match(opened[0], /^\/share\/url\?url=https%3A%2F%2Ft\.me%2FkwantSantaBot%3Fstartapp%3Dk7xq2m&text=/);
  assert.equal([...t.root.querySelectorAll('[data-santa-card] button')].some((b) => b.textContent === 'Share'), false, 'no Share in Telegram');
  const plain = harness(DeskBox, 'desk-santa-tg', m.DeskApp);
  await plain.app.start(null);
  await flush();
  assert.doesNotMatch(plain.text(), /Telegram/, 'no bridge: no Telegram button even with /info.telegram');
  assert.ok([...plain.root.querySelectorAll('[data-santa-card] .pri')].some((b) => b.textContent === 'Copy invite'));
  assert.ok([...plain.root.querySelectorAll('[data-santa-card] button')].some((b) => b.textContent === 'Share'), 'Share outside Telegram');
  const noBot = harness(DeskBox, 'desk-santa', m.DeskApp, { tg: telegram() });
  await noBot.app.start(null);
  await flush();
  assert.doesNotMatch(noBot.text(), /Send in Telegram/, 'no /info.telegram: no Telegram button');
});

test('Santa page: the join name is prefilled from Telegram and editable; outside Telegram it starts empty', async () => {
  const t = harness(SantaBox, 'santa-v2-join', m.SantaApp, { tg: telegram() });
  await t.app.start(null);
  await flush();
  const input = t.$('#s-name');
  assert.ok(input, 'name field');
  assert.equal(input.value, 'Olena');
  assert.equal(input.readOnly || input.disabled, false);
  const plain = harness(SantaBox, 'santa-v2-join', m.SantaApp);
  await plain.app.start(null);
  await flush();
  assert.equal(plain.$('#s-name').value, '');
});

// ---------- tokens and the built bundle ----------

test('tg.css: Telegram light takes Lantern light from look.json; only tokens change, never a Telegram colour', () => {
  const css = readFileSync(new URL('../guest/src/tg/tg.css', import.meta.url), 'utf8');
  const look = JSON.parse(readFileSync(new URL('../src/styles/look.json', import.meta.url), 'utf8'));
  const block = css.match(/:root\[data-tg='light'\]\s*\{([^}]*)\}/)[1];
  const vars = Object.fromEntries([...block.matchAll(/--([a-z0-9-]+):\s*([^;]+);/g)].map((x) => [x[1], x[2].trim().toLowerCase()]));
  const c = look.color.light;
  const want = { 'kw-surface-rail': c.canvas, 'kw-surface-main': c.panel, 'kw-surface-raised': c.raised, 'kw-surface-overlay': c.overlay, 'kw-ok': c.ok, 'kw-on-accent': c.onAccent };
  for (const [k, v] of Object.entries(want)) assert.equal(vars[k], v.toLowerCase(), k);
  for (const [k, v] of Object.entries(look.ramps?.light ?? {})) {
    for (const [step, hex] of Object.entries(v)) if (vars[`${k}-${step}`]) assert.equal(vars[`${k}-${step}`], String(hex).toLowerCase(), `${k}-${step}`);
  }
  assert.doesNotMatch(css, /#(?:2481cc|5288c1|17212b)\b/i, 'never Telegram\'s colours');
  // Outside the two token blocks the file sets only var() values.
  const rest = css.replace(/\/\*[\s\S]*?\*\//g, '').replace(/:root\[data-tg='(?:light|dark)'\]\s*\{[^}]*\}/, '').replace(/:root\[data-tg='dark'\]\s*\{[^}]*\}/, '');
  assert.doesNotMatch(rest, /#[0-9a-f]{3,8}\b/i, 'no hex outside the token block');
  assert.match(css, /\.sc-qr \{ background: var\(--kw-surface-main\); color: var\(--zinc-50\);/, 'the QR keeps dark modules on light');
  // White ink only where the base rule uses zinc-50 on a sky fill; never on .gbtn (its disabled and ghost states keep
  // their own ink) and never on a disabled or off send arrow (Mira, #1912).
  const ink = css.replace(/\/\*[\s\S]*?\*\//g, '').match(/([^{}]*)\{\s*color: var\(--kw-on-accent\);\s*\}/)[1];
  const sels = ink.split(',').map((x) => x.trim().replace(/^:root\[data-tg='light'\]\s*/, ''));
  assert.deepEqual(sels, ['.sc-b.pri', '.sc-cbx:checked + .sc-box', '.send:not(:disabled):not(.off)']);
});

test('isDark and atLeast match Telegram\'s isColorDark and versionAtLeast', () => {
  assert.equal(m.isDark('#ffffff'), false);
  assert.equal(m.isDark('#17212b'), true);
  assert.equal(m.isDark('#18222d'), true);
  assert.equal(m.isDark('#777777'), true, 'HSP 119 is dark');
  assert.equal(m.isDark('#797979'), false, 'HSP 121 is not');
  assert.equal(m.isDark('#000'), true);
  assert.equal(m.isDark('nope'), undefined);
  assert.equal(m.atLeast('8.0', '6.1'), true);
  assert.equal(m.atLeast('6.10', '6.9'), true);
  assert.equal(m.atLeast('6.1', '6.1'), true);
  assert.equal(m.atLeast('6.0', '6.1'), false);
  assert.equal(m.atLeast('', '6.1'), false);
});

const dist = new URL('../dist/pocket/', import.meta.url);
const built = existsSync(new URL('index.html', dist));
const needBuild = { skip: !built && !process.env.CI ? 'dist/pocket not built here (npm run build:guest)' : false };

test('built: the bridge and tg.css are a lazy chunk, never in index.html or the entry\'s static imports', needBuild, () => {
  const manifest = JSON.parse(readFileSync(new URL('manifest.json', dist), 'utf8'));
  const tg = Object.entries(manifest).find(([k]) => k.endsWith('src/tg/bridge.ts'))?.[1];
  assert.ok(tg, 'bridge.ts is its own chunk');
  const html = readFileSync(new URL('index.html', dist), 'utf8');
  assert.equal(html.includes(tg.file), false, 'not preloaded');
  for (const css of tg.css ?? []) assert.equal(html.includes(css), false, 'its CSS is not in the first load');
  const entry = Object.values(manifest).find((x) => x.isEntry);
  assert.equal((entry.imports ?? []).some((i) => manifest[i]?.file === tg.file), false, 'not a static import');
  assert.ok((entry.dynamicImports ?? []).some((i) => i.endsWith('src/tg/bridge.ts')), 'imported lazily');
  const files = readdirSync(dist);
  assert.ok(files.includes(tg.file));
  assert.doesNotMatch(readFileSync(new URL(entry.file, dist), 'utf8'), /web_app_ready|web\.telegram\.org/, 'no bridge code in the entry');
});
