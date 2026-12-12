// pocket-telegram (/home/maus/shared/ship-software-safely/pocket-telegram/spec.md): the kwant.si/tg/ launcher
// (site/tg/launch.js) and the guest bridge's k1 side (guest/src/tg/bridge.ts). The launcher frames a valid
// t.me/kwantAppsBot?startapp=k1... launch as https://<host>/p/<code> with Telegram's hash and relays an allowlist of
// bridge events both ways; it shows the calm page for anything else: http, an odd host, a bad code, script in the
// param, and a quiet "no link" page when opened without one. Both sides read k1 the same way; the bridge's
// Send in Telegram builds a link the launcher opens. The browser half is guest/e2e/tg-apps.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import * as launcher from '../../site/tg/launch.js';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'https://pocket.example.com/p/k7xq2m' });
for (const k of ['window', 'document', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent']) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });

const b = await loadBundled(`export { k1Encode, k1Decode, plainHost, sharePath, linkFrom, Sender, startTelegram, SHARED_BOT } from './guest/src/tg/bridge';`);
const flush = async () => { for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r, 0)); };

const b64 = (s) => Buffer.from(s, 'utf8').toString('base64').replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const k1 = (s) => 'k1' + b64(s);
const HASH = '#tgWebAppData=query_id%3DAAH%26user%3D%257B%257D%26start_param%3Dx&tgWebAppVersion=8.0&tgWebAppPlatform=ios';
const go = (param) => launcher.target(`?tgWebAppStartParam=${encodeURIComponent(param)}`, HASH);

test('a valid link goes to https://<host>/p/<code> with the launch hash', () => {
  assert.equal(go(k1('pocket.example.com/k7xq2m')), `https://pocket.example.com/p/k7xq2m${HASH}`);
  assert.equal(go(k1('box-7.tunnel.kwant.si:8443/abcdef')), `https://box-7.tunnel.kwant.si:8443/p/abcdef${HASH}`);
  assert.equal(go(k1('Pocket.Example.COM:443/k7xq2m')), `https://pocket.example.com/p/k7xq2m${HASH}`, 'case and :443 fold');
  assert.equal(go(k1('xn--80ak6aa92e.com/k7xq2m')), `https://xn--80ak6aa92e.com/p/k7xq2m${HASH}`, 'punycode is a plain host');
});

test('the start param also comes from start_param inside tgWebAppData', () => {
  const data = new URLSearchParams({ query_id: 'AAH', start_param: k1('pocket.example.com/k7xq2m') }).toString();
  const hash = `#${new URLSearchParams({ tgWebAppData: data, tgWebAppVersion: '8.0' })}`;
  assert.equal(launcher.target('', hash), `https://pocket.example.com/p/k7xq2m${hash}`);
});

test('http, an odd host, a bad code and script in the param all show the calm page', () => {
  const bad = [
    ['http', k1('http://pocket.example.com/k7xq2m')],
    ['scheme in host', k1('https://pocket.example.com/k7xq2m')],
    ['javascript', k1('javascript:alert(1)//x/k7xq2m')],
    ['script tag', k1('<script>alert(1)</script>/k7xq2m')],
    ['raw script', '<script>alert(1)</script>'],
    ['ip', k1('192.168.1.20/k7xq2m')],
    ['ip with port', k1('127.0.0.1:8080/k7xq2m')],
    ['single label', k1('localhost/k7xq2m')],
    ['userinfo', k1('evil@pocket.example.com/k7xq2m')],
    ['path in host', k1('pocket.example.com/evil/k7xq2m')],
    ['query', k1('pocket.example.com?x=1/k7xq2m')],
    ['backslash', k1('pocket.example.com\\@evil.com/k7xq2m')],
    ['space', k1('pocket example.com/k7xq2m')],
    ['unicode host', k1('почта.рф/k7xq2m')],
    ['port 0', k1('pocket.example.com:0/k7xq2m')],
    ['port too big', k1('pocket.example.com:70000/k7xq2m')],
    ['leading hyphen', k1('-pocket.example.com/k7xq2m')],
    ['numeric top label', k1('pocket.123/k7xq2m')],
    ['code too short', k1('pocket.example.com/k7xq2')],
    ['code with l', k1('pocket.example.com/k7xq2l')],
    ['code upper', k1('pocket.example.com/K7XQ2M')],
    ['code with dots', k1('pocket.example.com/../../x')],
    ['no code', k1('pocket.example.com')],
    ['not k1', 'k2' + b64('pocket.example.com/k7xq2m')],
    ['bare code', 'k7xq2m'],
    ['bad base64', 'k1!!!!'],
    ['empty', ''],
    ['too long', k1(`${'a'.repeat(400)}.com/k7xq2m`)],
  ];
  for (const [why, p] of bad) assert.equal(go(p), null, why);
  assert.equal(launcher.target('', ''), null, 'no param');
  assert.equal(launcher.target('', '#tgWebAppVersion=8.0'), null, 'no data');
});

test('the bridge and the launcher read k1 alike, and the bridge writes what the launcher opens', () => {
  const cases = ['pocket.example.com/k7xq2m', 'a.b:1/abcdef', 'a.b:65535/abcdef', 'x.y.z.example.org:8443/zzzzzz', '1.2.3.4/abcdef', 'localhost/abcdef', 'a.b:65536/abcdef', 'a.b/abcdeO', 'a_b.com/abcdef', `${'a'.repeat(63)}.com/abcdef`, `${'a'.repeat(64)}.com/abcdef`];
  for (const c of cases) {
    const p = k1(c);
    const l = launcher.k1Decode(p);
    assert.deepEqual(b.k1Decode(p) ?? null, l, c);
    assert.equal(b.plainHost(c.split('/')[0]), launcher.plainHost(c.split('/')[0]), c);
  }
  assert.equal(b.k1Encode('pocket.example.com', 'k7xq2m'), k1('pocket.example.com/k7xq2m'));
  const share = b.sharePath('kwantAppsBot', 'https://pocket.example.com/p/k7xq2m', 'Team lunch');
  const url = new URL(decodeURIComponent(new URLSearchParams(share.split('?')[1]).get('url')));
  assert.equal(url.origin + url.pathname, 'https://t.me/kwantAppsBot');
  assert.equal(launcher.target(`?tgWebAppStartParam=${url.searchParams.get('startapp')}`, ''), 'https://pocket.example.com/p/k7xq2m');
  assert.equal(b.sharePath('kwantAppsBot', 'http://pocket.example.com/p/k7xq2m', 'x'), undefined, 'no k1 for http');
});

test('Send in Telegram: hidden until /info names a link, then one labelled button to the share picker', async () => {
  const opened = [];
  let answer;
  const info = new Promise((r) => (answer = r));
  const s = new b.Sender(document, (p) => opened.push(p), info);
  const slot = s.send('Are you coming to Team lunch?');
  document.body.append(slot);
  assert.equal(slot.hidden, true);
  assert.equal(slot.children.length, 0);
  const link = `https://t.me/kwantAppsBot?startapp=${k1('pocket.example.com/k7xq2m')}`;
  answer({ pocket: {}, telegram: { bot: 'kwantAppsBot', link } });
  await flush();
  const btn = slot.querySelector('button');
  assert.equal(slot.hidden, false);
  assert.equal(btn.type, 'button');
  assert.equal(btn.textContent, 'Send in Telegram');
  btn.click();
  assert.equal(opened.length, 1);
  const q = new URLSearchParams(opened[0].split('?')[1]);
  assert.ok(opened[0].startsWith('/share/url?'));
  assert.equal(q.get('url'), link);
  assert.equal(q.get('text'), 'Are you coming to Team lunch? It opens right in Telegram, no sign-up.');
  // A slot drawn after the answer fills at once.
  assert.equal(s.send('x').querySelector('button').textContent, 'Send in Telegram');
});

test('Send in Telegram stays away when /info has no link, a bad link or fails', async () => {
  for (const info of [() => Promise.resolve(null), () => Promise.resolve({ telegram: { bot: 'kwantAppsBot' } }), () => Promise.resolve({ telegram: { link: 'https://evil.example/kwantAppsBot?startapp=x' } }), () => Promise.resolve({ telegram: { link: 'javascript:alert(1)' } }), () => Promise.reject(new Error('offline'))]) {
    const s = new b.Sender(document, () => assert.fail('opened'), info());
    const slot = s.send('x');
    document.body.append(slot);
    await flush();
    assert.equal(slot.hidden, true);
    assert.equal(slot.children.length, 0);
  }
});

const tgWin = (path, param, host = 'pocket.example.com') => {
  const replaced = [];
  const data = new URLSearchParams({ query_id: 'AAH', user: JSON.stringify({ id: 1, first_name: 'Olena' }), auth_date: '1765300000', start_param: param, hash: 'x' });
  const store = new Map();
  return {
    replaced,
    w: {
      document,
      location: { hash: `#${new URLSearchParams({ tgWebAppData: data.toString(), tgWebAppVersion: '8.0', tgWebAppPlatform: 'ios' })}`, search: '', pathname: path, host, href: `https://${host}${path}`, replace: (u) => replaced.push(u) },
      history: { replaceState: () => undefined },
      sessionStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) },
      TelegramWebviewProxy: { postEvent: () => undefined },
      addEventListener: () => undefined,
      parent: null,
      getComputedStyle: () => ({ getPropertyValue: () => '#0c0a1c' }),
    },
  };
};

test('k1 routing: the same host moves to its code; another host or a broken k1 is ignored', () => {
  let t = tgWin('/p/abcdef', k1('pocket.example.com/k7xq2m'));
  assert.equal(b.startTelegram(t.w, 'abcdef').routed, true);
  assert.deepEqual(t.replaced, ['/p/k7xq2m']);
  t = tgWin('/p/abcdef', k1('pocket.example.com:443/k7xq2m'));
  b.startTelegram(t.w, 'abcdef');
  assert.deepEqual(t.replaced, ['/p/k7xq2m'], ':443 is this host');
  t = tgWin('/p/abcdef', k1('other.example.com/k7xq2m'));
  assert.equal(b.startTelegram(t.w, 'abcdef').routed, false);
  assert.deepEqual(t.replaced, []);
  t = tgWin('/p/abcdef', k1('pocket.example.com/../x'));
  assert.equal(b.startTelegram(t.w, 'abcdef').routed, false);
  t = tgWin('/p/k7xq2m', k1('pocket.example.com/k7xq2m'));
  assert.equal(b.startTelegram(t.w, 'k7xq2m').routed, false, 'already there');
  assert.deepEqual(t.replaced, []);
});

test('state: no start param is the "no link" page, a bad one the broken page, a good one the frame', () => {
  assert.deepEqual(launcher.state('', ''), { kind: 'empty' });
  assert.deepEqual(launcher.state('', '#tgWebAppVersion=8.0'), { kind: 'empty' });
  assert.deepEqual(launcher.state('?tgWebAppStartParam=k1zzzz', HASH), { kind: 'broken' });
  assert.deepEqual(launcher.state(`?tgWebAppStartParam=${k1('pocket.example.com:8443/k7xq2m')}`, HASH), { kind: 'frame', src: `https://pocket.example.com:8443/p/k7xq2m${HASH}`, host: 'pocket.example.com:8443', origin: 'https://pocket.example.com:8443' });
});

test('relay up: only the allowlisted events, rebuilt with only the data each needs', () => {
  const up = (eventType, eventData) => launcher.upEvent(JSON.stringify({ eventType, eventData }));
  assert.deepEqual(up('web_app_ready'), { type: 'web_app_ready', data: '' });
  assert.deepEqual(up('web_app_expand', { x: 1 }), { type: 'web_app_expand', data: '' });
  assert.deepEqual(up('web_app_close'), { type: 'web_app_close', data: '' });
  assert.deepEqual(up('web_app_set_header_color', { color: '#141029', extra: 1 }), { type: 'web_app_set_header_color', data: { color: '#141029' } });
  assert.deepEqual(up('web_app_open_tg_link', { path_full: '/share/url?url=x&text=y', force_request: true }), { type: 'web_app_open_tg_link', data: { path_full: '/share/url?url=x&text=y' } });
  for (const [t, d] of [
    ['web_app_open_link', { url: 'https://evil.example' }],
    ['web_app_request_phone', {}],
    ['web_app_data_send', { data: 'x' }],
    ['web_app_invoke_custom_method', {}],
    ['web_app_open_tg_link', { path_full: '/kwantAppsBot?startapp=x' }],
    ['web_app_open_tg_link', { path_full: '/share/urlevil' }],
    ['web_app_open_tg_link', {}],
    ['web_app_set_background_color', { color: 'red' }],
    ['web_app_set_header_color', { color_key: 'bg_color' }],
    ['__proto__', {}],
  ]) assert.equal(up(t, d), null, t);
  assert.equal(launcher.upEvent('{not json'), null);
  assert.equal(launcher.upEvent({ eventType: 'web_app_ready' }), null, 'only strings');
  assert.equal(launcher.upEvent('null'), null);
});

/** The launcher's window with a stubbed framed pocket and a stubbed Telegram (proxy or web.telegram.org parent). */
function relayWin({ proxy }) {
  const toTg = [];
  const toFrame = [];
  const frame = { postMessage: (data, origin) => toFrame.push({ data: JSON.parse(data), origin }) };
  const parent = { postMessage: (data, origin) => toTg.push({ via: 'parent', data: JSON.parse(data), origin }) };
  const w = { parent: proxy ? null : parent };
  w.parent = proxy ? w : parent;
  if (proxy) w.TelegramWebviewProxy = { postEvent: (type, data) => toTg.push({ via: 'proxy', data: { eventType: type, eventData: JSON.parse(data) } }) };
  const r = launcher.relay(w, () => frame, 'https://pocket.example.com');
  return { r, w, frame, parent, toTg, toFrame };
}

test('relay up: from the framed pocket at its own origin only, then to Telegram (app proxy or web.telegram.org)', () => {
  for (const proxy of [true, false]) {
    const t = relayWin({ proxy });
    const share = JSON.stringify({ eventType: 'web_app_open_tg_link', eventData: { path_full: '/share/url?url=x' } });
    t.r.onMessage({ source: t.frame, origin: 'https://evil.example', data: share });
    t.r.onMessage({ source: t.frame, origin: 'http://pocket.example.com', data: share });
    t.r.onMessage({ source: {}, origin: 'https://pocket.example.com', data: share });
    t.r.onMessage({ source: t.frame, origin: 'https://pocket.example.com', data: JSON.stringify({ eventType: 'web_app_open_link', eventData: { url: 'https://evil.example' } }) });
    assert.equal(t.toTg.length, 0, 'wrong origin, wrong source and unknown events are dropped');
    t.r.onMessage({ source: t.frame, origin: 'https://pocket.example.com', data: share });
    assert.equal(t.toTg.length, 1);
    assert.equal(t.toTg[0].via, proxy ? 'proxy' : 'parent');
    assert.deepEqual(t.toTg[0].data, { eventType: 'web_app_open_tg_link', eventData: { path_full: '/share/url?url=x' } });
    if (!proxy) assert.equal(t.toTg[0].origin, 'https://web.telegram.org');
    assert.equal(t.toFrame.length, 0, 'nothing echoes back down');
  }
});

test('relay down: theme, viewport and safe area from Telegram reach the frame at the pocket\'s origin; nothing else', () => {
  const t = relayWin({ proxy: false });
  const theme = JSON.stringify({ eventType: 'theme_changed', eventData: { theme_params: { bg_color: '#ffffff' } } });
  t.r.onMessage({ source: t.parent, origin: 'https://evil.example', data: theme });
  t.r.onMessage({ source: {}, origin: 'https://web.telegram.org', data: theme });
  t.r.onMessage({ source: t.parent, origin: 'https://web.telegram.org', data: JSON.stringify({ eventType: 'invoice_closed', eventData: {} }) });
  t.r.onMessage({ source: t.frame, origin: 'https://pocket.example.com', data: theme });
  assert.equal(t.toFrame.length, 0);
  t.r.onMessage({ source: t.parent, origin: 'https://web.telegram.org', data: theme });
  assert.deepEqual(t.toFrame, [{ data: { eventType: 'theme_changed', eventData: { theme_params: { bg_color: '#ffffff' } } }, origin: 'https://pocket.example.com' }]);
  // The apps call receiveEvent on the launcher's window; the page passes those through the same allowlist.
  const a = relayWin({ proxy: true });
  a.r.down('viewport_changed', { height: 600 });
  a.r.down('safe_area_changed', { top: 0 });
  a.r.down('phone_requested', {});
  assert.deepEqual(a.toFrame.map((x) => x.data.eventType), ['viewport_changed', 'safe_area_changed']);
  assert.ok(a.toFrame.every((x) => x.origin === 'https://pocket.example.com'));
});

/** The launcher page (site/tg/index.html's body) opened by Telegram's app, with fake timers. */
async function launchPage(param, t) {
  const html = fs.readFileSync(new URL('../../site/tg/index.html', import.meta.url), 'utf8').replace('<body>', '<body style="background: rgb(20, 16, 41)">').replace(/<script[^>]*><\/script>/, '');
  const q = param === null ? '' : `?tgWebAppStartParam=${param}`;
  const d = new JSDOM(html, { url: `https://kwant.si/tg/${q}${param === null ? '#tgWebAppVersion=8.0' : HASH}` });
  const w = d.window;
  t.mock.timers.enable({ apis: ['setTimeout'] });
  w.setTimeout = globalThis.setTimeout;
  w.clearTimeout = globalThis.clearTimeout;
  const toTg = [];
  w.TelegramWebviewProxy = { postEvent: (type, data) => toTg.push([type, JSON.parse(data)]) };
  launcher.start(w, w.document);
  const root = w.document.documentElement;
  const f = w.document.querySelector('iframe');
  const say = (data, origin = 'https://pocket.example.com', source = f.contentWindow) => w.dispatchEvent(new w.MessageEvent('message', { data, origin, source }));
  return { w, root, f, toTg, say, st: () => root.getAttribute('data-state'), shown: () => [...w.document.querySelectorAll('.st')].filter((e) => e.matches(`[data-state='${root.getAttribute('data-state')}'] .st-${root.getAttribute('data-state')}`)).map((e) => e.textContent.replace(/\s+/g, ' ').trim()) };
}
const READY = JSON.stringify({ eventType: 'web_app_ready', eventData: '' });
// The Send texts and labels each app passes (Mira's design check, fixes 2 and 4).
const apps = await loadBundled(`export { TG_TAIL } from './guest/src/tg/bridge'; export { gatherInvite } from './guest/src/gather/app';`);

test('frame state: the launcher says ready and expand on first paint, in its own colours, before the pocket says anything', async (t) => {
  const p = await launchPage(k1('pocket.example.com/k7xq2m'), t);
  assert.equal(p.st(), 'opening');
  assert.equal(p.f.getAttribute('src'), `https://pocket.example.com/p/k7xq2m${HASH}`);
  assert.deepEqual(p.toTg, [
    ['web_app_set_background_color', { color: '#141029' }],
    ['web_app_set_header_color', { color: '#141029' }],
    ['web_app_ready', ''],
    ['web_app_expand', ''],
  ]);
  // The pocket's own ready still goes up (a duplicate is harmless) and opens the frame.
  p.say(READY);
  assert.equal(p.st(), 'open');
  assert.deepEqual(p.toTg.slice(4), [['web_app_ready', '']]);
  t.mock.timers.tick(20000);
  assert.equal(p.st(), 'open', 'no quiet screen once the pocket answered');
});

test('broken and no-link states also say ready on first paint, and frame nothing', async (t) => {
  for (const param of ['k1zzzz', null]) {
    const p = await launchPage(param, t);
    assert.equal(p.st(), param ? 'broken' : 'empty');
    assert.equal(p.f, null);
    assert.deepEqual(p.toTg.map(([x]) => x), ['web_app_set_background_color', 'web_app_set_header_color', 'web_app_ready', 'web_app_expand']);
    t.mock.timers.tick(20000);
    assert.equal(p.st(), param ? 'broken' : 'empty', 'no quiet screen without a frame');
    t.mock.timers.reset();
  }
});

test('15 s without a word from the pocket shows the quiet screen; the frame stays, and a late answer opens it', async (t) => {
  const p = await launchPage(k1('pocket.example.com/k7xq2m'), t);
  // Noise does not count as an answer: another origin, another window, an event off the allowlist.
  p.say(READY, 'https://evil.example');
  p.say(READY, 'https://pocket.example.com', null);
  p.say(JSON.stringify({ eventType: 'web_app_open_link', eventData: { url: 'https://evil.example' } }));
  t.mock.timers.tick(14999);
  assert.equal(p.st(), 'opening');
  t.mock.timers.tick(1);
  assert.equal(p.st(), 'quiet');
  assert.deepEqual(p.shown(), ['This app isn’t answering. Its owner’s computer may be asleep or offline. Try again']);
  assert.ok(p.w.document.querySelector('.st-quiet h1') && p.w.document.querySelector('.st-quiet .moon') === null, 'h1; the moon sits by the creature, not in the words');
  assert.equal(p.w.document.activeElement, p.w.document.body, 'focus does not move');
  assert.equal(p.w.document.querySelector('.st-quiet').getAttribute('role'), 'status');
  assert.ok(p.f.isConnected, 'the frame stays');
  assert.equal(p.toTg.filter(([x]) => x === 'web_app_ready').length, 1, 'only the launcher\'s own ready so far');
  p.say(READY);
  assert.equal(p.st(), 'open');
  assert.equal(p.toTg.filter(([x]) => x === 'web_app_ready').length, 2);
});

test('Try again: back to opening in a new frame with a fresh 15 s; the old window no longer counts; a late answer opens', async (t) => {
  const p = await launchPage(k1('pocket.example.com/k7xq2m'), t);
  const old = p.f;
  const oldWin = old.contentWindow;
  t.mock.timers.tick(15000);
  assert.equal(p.st(), 'quiet');
  const btn = p.w.document.getElementById('again');
  assert.equal(btn.textContent, 'Try again');
  assert.equal(btn.type, 'button');
  btn.click();
  assert.equal(p.st(), 'opening');
  const frames = p.w.document.querySelectorAll('iframe');
  assert.equal(frames.length, 1, 'one frame');
  assert.notEqual(frames[0], old, 'a new element, not the same src set again');
  assert.equal(old.isConnected, false);
  assert.equal(frames[0].getAttribute('src'), `https://pocket.example.com/p/k7xq2m${HASH}`);
  // The old window's ready (from the frame that failed) is dropped.
  p.say(READY, 'https://pocket.example.com', oldWin);
  assert.equal(p.st(), 'opening');
  t.mock.timers.tick(14999);
  assert.equal(p.st(), 'opening', 'the 15 s start again');
  t.mock.timers.tick(1);
  assert.equal(p.st(), 'quiet');
  p.say(READY, 'https://pocket.example.com', frames[0].contentWindow);
  assert.equal(p.st(), 'open');
  t.mock.timers.tick(60000);
  assert.equal(p.st(), 'open');
});

test('no link: an h1 and a p; inside Telegram "Make your own" opens with web_app_open_link, outside the href stays', async (t) => {
  const p = await launchPage(null, t);
  const doc = p.w.document;
  assert.equal(doc.querySelector('.st-empty h1').textContent, 'Nothing to open yet.');
  assert.equal(doc.querySelector('.st-empty p').textContent, 'Tap a kwant link someone shared in a chat, and the app opens here.');
  assert.equal(doc.querySelector('.st-empty').getAttribute('role'), null, 'nothing went wrong: no role');
  const a = doc.getElementById('own');
  const ev = new p.w.MouseEvent('click', { bubbles: true, cancelable: true });
  a.dispatchEvent(ev);
  assert.equal(ev.defaultPrevented, true);
  assert.deepEqual(p.toTg.at(-1), ['web_app_open_link', { url: 'https://kwant.si/' }]);
  t.mock.timers.reset();
  // Outside Telegram (no proxy, no parent): nothing to post, the link opens as a link.
  const html = fs.readFileSync(new URL('../../site/tg/index.html', import.meta.url), 'utf8').replace(/<script[^>]*><\/script>/, '');
  const d = new JSDOM(html, { url: 'https://kwant.si/tg/' });
  launcher.start(d.window, d.window.document);
  const ev2 = new d.window.MouseEvent('click', { bubbles: true, cancelable: true });
  d.window.document.getElementById('own').dispatchEvent(ev2);
  assert.equal(ev2.defaultPrevented, false);
  assert.equal(launcher.post(d.window, 'web_app_open_link', { url: 'https://kwant.si/' }), false);
});

test('invite texts: the app gives one sentence, the Sender adds TG_TAIL; Gather has a line for each face', async () => {
  assert.equal(apps.TG_TAIL, 'It opens right in Telegram, no sign-up.');
  assert.equal(apps.gatherInvite('rsvp', 'Team lunch'), 'Are you coming to Team lunch?');
  assert.equal(apps.gatherInvite('rsvp'), 'Are you coming?');
  assert.equal(apps.gatherInvite('vote', 'Pizza'), 'Vote in Pizza!');
  assert.equal(apps.gatherInvite('vote', '  '), 'Cast your vote!');
  assert.equal(apps.gatherInvite('signup', 'Bake sale'), 'Pick a slot in Bake sale!');
  assert.equal(apps.gatherInvite('signup'), 'Pick a slot!');
  const opened = [];
  const s = new b.Sender(document, (p) => opened.push(p), Promise.resolve({ telegram: { bot: 'kwantAppsBot', link: 'https://t.me/kwantAppsBot?startapp=k1abc' } }));
  const slot = s.send('Vote in Pizza!');
  document.body.append(slot);
  await flush();
  slot.querySelector('button').click();
  assert.equal(new URLSearchParams(opened[0].split('?')[1]).get('text'), 'Vote in Pizza! It opens right in Telegram, no sign-up.');
  slot.remove();
});

test('Send options: label and quiet; the default stays "Send in Telegram", filled', async () => {
  const s = new b.Sender(document, () => undefined, Promise.resolve({ telegram: { bot: 'kwantAppsBot', link: 'https://t.me/kwantAppsBot?startapp=k1abc' } }));
  const a = s.send('x');
  const q = s.send('x', { label: 'Invite friends', quiet: true });
  const f = s.send('x', { label: 'Invite friends' });
  document.body.append(a, q, f);
  await flush();
  assert.equal(a.querySelector('button').textContent, 'Send in Telegram');
  assert.equal(a.querySelector('button').className, 'tg-send');
  assert.equal(q.querySelector('button').textContent, 'Invite friends');
  assert.equal(q.querySelector('button').className, 'tg-send quiet');
  assert.equal(f.querySelector('button').className, 'tg-send');
});
