// pocket-telegram (/home/maus/shared/ship-software-safely/pocket-telegram/spec.md): the kwant.si/tg/ launcher
// (site/tg/launch.js) and the guest bridge's k1 side (guest/src/tg/bridge.ts). The launcher sends a valid
// t.me/kwantAppsBot?startapp=k1... launch to https://<host>/p/<code> with Telegram's hash, and shows the calm page for
// anything else: http, an odd host, a bad code, script in the param. Both sides read k1 the same way; the bridge's
// Send in Telegram builds a link the launcher opens. The browser half is guest/e2e/tg-apps.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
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
  const slot = s.send('Join in: Team lunch');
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
  assert.equal(q.get('text'), 'Join in: Team lunch');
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
