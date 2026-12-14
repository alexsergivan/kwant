// pocket-telegram (pocket-telegram/spec.md "Pixel"; design/design.md items 1 and 2, mocks 01-06 and 10-13):
// Send in Telegram in the Share sheet (a described row, t.me/share/url with the box's telegram_url and the invite
// without its own link), the Wi-Fi-only box with its one fix (Turn on join from anywhere: starting, on, failed),
// the stays-only sentence, nothing on an older box or with the setting off; and Settings › Pocket apps › Open in
// Telegram with the folded own-bot field.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'HTMLTextAreaElement', 'HTMLInputElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
localStorage.setItem('kwnt_sfx_muted', 'true');
const clipboard = { text: null, writeText: async (t) => void (clipboard.text = t) };
Object.defineProperty(g.navigator, 'clipboard', { value: clipboard, configurable: true });

// Every fetch goes through `impl`, which each test's server sets.
let impl = async () => ({ ok: false, status: 404, json: async () => ({}) });
dom.window.fetch = (...a) => impl(...a);
g.fetch = (...a) => impl(...a);

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * from './src/pocketShare';
  export { PocketShareSheet, forgetTelegramSetting } from './src/components/PocketShareSheet';
  export { PocketAppsSetting, TelegramSetting } from './src/components/SettingsModal';
`);
const h = m.React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  m.forgetTelegramSetting();
  impl = async () => ({ ok: false, status: 404, json: async () => ({}) });
});
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(el);
  await settle();
  const v = { host, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const $ = (sel) => document.body.querySelector(sel);
const typeIn = async (el, value) => {
  Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(el, value);
  el.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
};
const json = (status, body) => ({ ok: status < 400, status, json: async () => body });

/** A fake box: settings (pocket_telegram), the pocket read and the tunnel. Records every call. */
function server({ telegram = 'on', read = null, tunnel = null, save = 200 } = {}) {
  const calls = [];
  impl = async (url, init = {}) => {
    const u = String(url);
    const method = init.method ?? 'GET';
    calls.push({ url: u, method, body: init.body ? JSON.parse(init.body) : undefined });
    if (u === '/api/settings' && method === 'GET') return json(200, { pocket_telegram: telegram });
    if (u === '/api/settings') return save === 200 ? json(200, { status: 'saved' }) : json(save, { error: 'pocket_telegram_bot must be off or a Telegram bot username' });
    if (u.endsWith('/tunnel')) return typeof tunnel === 'function' ? tunnel() : tunnel;
    if (/\/api\/pockets\/[a-z0-9]+$/.test(u)) return json(200, typeof read === 'function' ? read() : read);
    return json(404, {});
  };
  return calls;
}

const CODE = '23wwfw';
const ANY = `https://lisbon-demo.trycloudflare.com/p/${CODE}`;
const WIFI = `http://192.168.1.23:8790/p/${CODE}`;
const TG = 'https://t.me/kwantAppsBot?startapp=k1bGlzYm9uLWRlbW8udHJ5Y2xvdWRmbGFyZS5jb20vMjN3d2Z3';
const OWN = `https://t.me/lisbontrips_bot?startapp=${CODE}`;
const J_ANY = { mode: 'anywhere', anywhere_url: ANY, wifi_url: WIFI, telegram_url: TG };
const J_WIFI = { mode: 'wifi', anywhere_url: null, wifi_url: WIFI, telegram_url: null, quick_tunnel: true, tunnel: { state: 'off', url: null, note: null } };
const POCKET = { code: CODE, title: 'Lisbon trip', kit: 'split' };
const sheet = (join, phone = false) => h(m.PocketShareSheet, { pocket: { ...POCKET, join }, onClose: () => {}, phone });
const readOf = (join) => ({ pocket: { code: CODE, kit: 'split', title: 'Lisbon trip', state: 'open' }, summary: null, removed: 0, join });

// ---------------------------------------------------------------------------------------------------
// The pure parts

test('telegramLink keeps only a plain t.me Mini App link; telegramOwnBot names an own bot only', () => {
  assert.equal(m.telegramLink(J_ANY), TG);
  assert.equal(m.telegramLink({ ...J_ANY, telegram_url: OWN }), OWN);
  for (const bad of ['http://t.me/kwantAppsBot?startapp=abc', 'https://t.me/kwantAppsBot?startapp=a#host=x', 'https://evil.example/?startapp=x', 'https://t.me/share/url?url=x', 'javascript:alert(1)', 42, null]) {
    assert.equal(m.telegramLink({ ...J_ANY, telegram_url: bad }), null, String(bad));
  }
  assert.equal(m.telegramOwnBot(TG), null, 'the shared bot is not an own bot');
  assert.equal(m.telegramOwnBot(OWN), 'lisbontrips_bot');
  assert.equal(m.telegramRowLine(null), 'Pick a chat. Friends join right in Telegram, name filled in.');
  assert.equal(m.telegramRowLine('lisbontrips_bot'), 'Pick a chat. Friends join in @lisbontrips_bot, name filled in.');
  assert.equal(m.telegramOpenLine(null), 'Opens in your Telegram, the way friends see it.');
  assert.equal(m.telegramOpenLine('lisbontrips_bot'), 'Opens in @lisbontrips_bot in your Telegram.');
});

test('the share href: the whole draft in `url` (sentence first, Telegram link last), no `text`, encoded', () => {
  const msg = m.inviteMessage('Lisbon trip', ANY);
  assert.equal(m.telegramText(msg, ANY), 'Join Lisbon trip!');
  assert.equal(m.telegramText(`Come along & bring snacks ${ANY} ok?`, ANY), 'Come along & bring snacks  ok?');
  assert.equal(m.telegramMessage(TG, 'Join Lisbon trip!'), `Join Lisbon trip!\n${TG}`);
  const href = m.telegramShareHref(TG, m.telegramText(msg, ANY));
  assert.equal(href, `https://t.me/share/url?url=${encodeURIComponent(`Join Lisbon trip!\n${TG}`)}`);
  const q = new URL(href).searchParams;
  assert.equal(q.get('text'), null, 'no text: every client puts `url` first, so the link would lead again');
  assert.ok(q.get('url').endsWith(`\n${TG}`), 'the Telegram link is last, on its own line');
  assert.ok(!href.includes('trycloudflare'), 'the plain link never rides along');
  assert.equal(m.telegramShareHref(TG, ''), `https://t.me/share/url?url=${encodeURIComponent(TG)}`, 'nothing left: the link alone');
  assert.equal(m.telegramShareHref(TG, '  '), `https://t.me/share/url?url=${encodeURIComponent(TG)}`);
});

test('telegramInvite: Telegram words per kit, the link fits after it within 300, a long name is shortened, the link never cut', () => {
  assert.equal(m.telegramInvite('split', 'Lisbon trip', null, TG), "You're invited to split costs for Lisbon trip. Tap the link to open it right in Telegram, pick your name and a 4-digit PIN, then add what you paid:");
  assert.equal(m.telegramInvite('split', '  ', null, TG), "You're invited to split costs. Tap the link to open it right in Telegram, pick your name and a 4-digit PIN, then add what you paid:");
  assert.equal(m.telegramInvite('santa', 'Family Santa', 'Fri, Dec 18', TG), "You're invited to Family Santa (Fri, Dec 18). Tap the link to open it right in Telegram, then pick a creature and a 4-digit PIN:");
  assert.equal(m.telegramInvite('gather', 'Dinner RSVP', null, TG), 'Dinner RSVP: tap the link to answer right in Telegram. No sign-up.');
  assert.equal(m.telegramInvite('quiz', 'Pub quiz', 'Fri 7:30 PM', TG), 'Join Pub quiz, Fri 7:30 PM! Tap the link to play right in Telegram, no sign-up.');
  assert.equal(m.telegramInvite('wall', 'Wedding wall', null, TG), 'Join Wedding wall! Tap the link to add your photos right in Telegram, no sign-up.');
  assert.equal(m.telegramInvite('queue', 'Bakery', null, TG), 'Join Bakery! Tap the link to take a number right in Telegram, no sign-up.');
  assert.equal(m.telegramInvite('desk', 'Cafe Lua', null, TG), 'Questions about Cafe Lua? Tap the link to ask right in Telegram, no sign-up.');
  assert.equal(m.telegramInvite('made', '', null, TG), 'Join my pocket app! Tap the link to open it right in Telegram, no sign-up.');
  assert.equal(m.telegramInvite('someday-kit', 'Thing', null, TG), 'Join Thing! Tap the link to open it right in Telegram, no sign-up.', 'an unknown kit');
  for (const kit of ['split', 'santa', 'gather', 'quiz', 'wall', 'queue', 'desk', 'made']) {
    const t = m.telegramInvite(kit, 'x', 'Fri', TG);
    assert.doesNotMatch(t, /on your phone|Scan the QR|https?:/, kit);
    const long = m.telegramInvite(kit, 'L'.repeat(400), 'Fri', TG);
    assert.ok(long.includes('…'), `${kit}: shortened`);
    assert.ok(m.telegramMessage(TG, long).length <= 300, `${kit}: within 300`);
    assert.ok(m.telegramMessage(TG, long).endsWith(`\n${TG}`), `${kit}: link whole and last`);
  }
  const huge = `https://t.me/kwantAppsBot?startapp=${'a'.repeat(300)}`;
  assert.equal(m.telegramInvite('split', 'Lisbon trip', null, huge), '', 'no room: the link alone');
});

test('emoji names: no cut ends on half an emoji, so the Telegram and WhatsApp links always build (Rigel QA F1)', () => {
  const titles = ['🌴'.repeat(80), [...`a${'🌴'.repeat(79)}`].slice(0, 80).join(''), '👨‍👩‍👧‍👦'.repeat(20), [...`${'é'.repeat(3)}${'😀'.repeat(77)}`].slice(0, 80).join('')];
  for (const kit of ['split', 'santa', 'gather', 'quiz', 'wall', 'queue', 'desk', 'made']) {
    for (const title of titles) {
      for (const when of [null, 'Fri, Dec 18', 'Fri 7:30 PM']) {
        // Every link length moves the cut by one unit, so some land inside an emoji.
        for (let pad = 0; pad < 4; pad++) {
          const link = `${TG}${'x'.repeat(pad)}`;
          const t = m.telegramInvite(kit, title, when, link);
          assert.doesNotMatch(t, /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/, `${kit}: no lone surrogate`);
          let href;
          assert.doesNotThrow(() => (href = m.telegramShareHref(link, t)), `${kit} ${pad}: no URIError`);
          const msg = m.telegramMessage(link, t);
          assert.ok(msg.length <= 300, `${kit}: within 300`);
          assert.ok(msg.endsWith(`\n${link}`), `${kit}: link whole and last`);
          assert.equal(new URL(href).searchParams.get('url'), msg);
        }
      }
    }
  }
  for (let n = 280; n < 300; n++) {
    const url = `https://a.trycloudflare.com/${'p'.repeat(300 - n)}`;
    const inv = m.inviteMessage('🌴'.repeat(80), url, 'Fri');
    assert.doesNotThrow(() => m.whatsappHref(inv), 'WhatsApp invite builds');
    assert.ok(inv.endsWith(url) && inv.length <= 300);
  }
  // A pasted message over 300 is cut by the textarea's clamp, never mid-emoji.
  for (const pre of ['', 'a']) {
    const c = m.clampInvite(`${pre}${'🌴'.repeat(200)}`);
    assert.ok(c.length <= 300);
    assert.doesNotThrow(() => encodeURIComponent(c));
  }
  assert.equal(m.cutUnits('a🌴', 2), 'a', 'never half an emoji');
  assert.equal(m.cutUnits('a🌴', 3), 'a🌴');
  assert.equal(m.cutUnits('abc', 0), '');
  // Even a name that already ends on half an emoji never throws: the half becomes U+FFFD.
  assert.equal(m.encodeSafe('a\uD83C'), 'a%EF%BF%BD');
  assert.equal(m.encodeSafe('🌴'), encodeURIComponent('🌴'));
  assert.doesNotThrow(() => m.whatsappHref('x\uDF34y'));
});

test('telegramPlace: row, wifi, stays, or nothing (old box, off, from-anywhere without a link, no link)', () => {
  assert.equal(m.telegramPlace(J_ANY, true), 'row');
  assert.equal(m.telegramPlace(J_ANY, false), 'row', 'an own bot link wins even when off (the box decides)');
  assert.equal(m.telegramPlace(J_WIFI, true), 'wifi');
  assert.equal(m.telegramPlace({ ...J_WIFI, quick_tunnel: false }, true), 'stays');
  assert.equal(m.telegramPlace(J_WIFI, false), null, 'Open in Telegram off');
  const { telegram_url, ...old } = J_WIFI;
  assert.equal(m.telegramPlace(old, true), null, 'a box before 0.12.5 sends no field: nothing changes');
  assert.equal(m.telegramPlace({ ...J_ANY, telegram_url: null }, true), null, 'from anywhere over http: no Telegram');
  assert.equal(m.telegramPlace({ mode: 'none', anywhere_url: null, wifi_url: null, telegram_url: null }, true), null);
  assert.equal(m.telegramPlace(null, true), null);
});

test('cleanBotName follows the server rule; savedOwnBot, miniAppAddress, telegramSettingOn', () => {
  assert.equal(m.cleanBotName('@lisbontrips_bot'), 'lisbontrips_bot');
  assert.equal(m.cleanBotName(' https://t.me/LisbonBot '), 'LisbonBot');
  assert.equal(m.cleanBotName('t.me/x_bot'), 'x_bot', '5 characters is the shortest');
  assert.equal(m.cleanBotName('abot'), null, '4 is too short');
  for (const bad of ['', 'lisbon', 'bot', '1shop_bot', 'shop-bot', 'shopBOT', `a${'x'.repeat(29)}bot`]) assert.equal(m.cleanBotName(bad), null, bad);
  assert.equal(m.savedOwnBot('off'), null);
  assert.equal(m.savedOwnBot(''), null);
  assert.equal(m.savedOwnBot('lisbontrips_bot'), 'lisbontrips_bot');
  assert.equal(m.miniAppAddress('https://lisbon-demo.example.com'), 'https://lisbon-demo.example.com/tg/');
  assert.equal(m.miniAppAddress('https://lisbon-demo.example.com/'), 'https://lisbon-demo.example.com/tg/');
  assert.equal(m.miniAppAddress(''), null);
  assert.equal(m.miniAppAddress('http://x.example'), null);
  assert.equal(m.telegramSettingOn(undefined), true, 'on by default');
  assert.equal(m.telegramSettingOn('off'), false);
});

// ---------------------------------------------------------------------------------------------------
// The Share sheet

test('from anywhere: Open in Telegram, then Send in Telegram, between the link and the invite; Copy invite stays the one primary', async () => {
  const calls = server();
  await mount(sheet(J_ANY));
  const open = $('[data-telegram-open]');
  assert.ok(open, 'Open in Telegram');
  assert.equal(open.tagName, 'A');
  assert.equal(open.dataset.telegramOpen, 'shared');
  assert.equal(open.getAttribute('href'), TG, 'opens the Mini App link itself, no chat picker');
  assert.equal(open.getAttribute('target'), '_blank');
  assert.match(open.getAttribute('rel'), /noopener/);
  assert.match(open.textContent, /^Open in Telegram/);
  assert.match(open.textContent, /Opens in your Telegram, the way friends see it\./);
  const group = $('[data-telegram-group]');
  assert.ok(group.contains(open) && group.contains($('[data-telegram-row]')), 'one Telegram group');
  assert.equal(group.firstElementChild, open, 'Open first');
  const row = $('[data-telegram-row]');
  assert.ok(open.compareDocumentPosition(row) & dom.window.Node.DOCUMENT_POSITION_FOLLOWING, 'Open first, Send second');
  assert.ok(row, 'the row');
  assert.equal(row.tagName, 'A');
  assert.equal(row.dataset.telegramRow, 'shared');
  assert.equal(row.getAttribute('target'), '_blank');
  assert.match(row.getAttribute('rel'), /noopener/);
  assert.equal(row.getAttribute('href'), `https://t.me/share/url?url=${encodeURIComponent(`You\'re invited to split costs for Lisbon trip. Tap the link to open it right in Telegram, pick your name and a 4-digit PIN, then add what you paid:\n${TG}`)}`, 'the default invite: the kit\'s Telegram words');
  assert.match(row.textContent, /Send in Telegram/);
  assert.match(row.textContent, /Pick a chat/);
  // Order: link field, then the row, then the invite message.
  const order = [...$('[data-share-sheet]').querySelectorAll('[data-telegram-open], [data-telegram-row], textarea[data-invite]')].map((e) => e.tagName);
  assert.deepEqual(order, ['A', 'A', 'TEXTAREA']);
  assert.ok($('[data-invite]').value.includes(ANY), 'the invite box keeps its link');
  assert.equal(calls.filter((c) => c.url === '/api/settings').length, 0, 'no settings read when the box gave a link');
  assert.equal(row.className.includes('min-h-[52px]'), true, 'desktop height');
});

test('the sheet renders for every kit with an 80-character emoji title (Rigel QA F1: no URIError, link last, ≤300)', async () => {
  server();
  for (const kit of ['split', 'santa', 'gather', 'quiz', 'wall', 'queue', 'desk', 'made']) {
    for (const title of ['🌴'.repeat(80), `a${'🌴'.repeat(39)}`]) {
      const v = await mount(h(m.PocketShareSheet, { pocket: { code: CODE, kit, title, join: J_ANY }, onClose: () => {}, phone: false }));
      const row = $('[data-telegram-row]');
      assert.ok(row && $('[data-telegram-open]'), `${kit}: the Telegram group rendered`);
      const draft = new URL(row.getAttribute('href')).searchParams.get('url');
      assert.ok(draft.length <= 300, `${kit}: within 300`);
      assert.ok(draft.endsWith(`\n${TG}`), `${kit}: link whole and last`);
      if (title.length === 160) assert.ok(draft.includes('…'), `${kit}: name shortened`);
      v.done();
      mounted.delete(v);
    }
  }
});

test('an own bot names itself; a phone gets the 60 high row', async () => {
  server();
  await mount(sheet({ ...J_ANY, telegram_url: OWN }, true));
  const row = $('[data-telegram-row]');
  assert.equal(row.dataset.telegramRow, 'own');
  const open = $('[data-telegram-open]');
  assert.equal(open.dataset.telegramOpen, 'own');
  assert.equal(open.getAttribute('href'), OWN);
  assert.match(open.textContent, /Opens in @lisbontrips_bot in your Telegram\./);
  assert.match(row.textContent, /Pick a chat\. Friends join in @lisbontrips_bot, name filled in\./);
  assert.ok(row.className.includes('min-h-[60px]'));
  assert.ok(open.className.includes('min-h-[60px]'));
});

test('an edited invite goes to Telegram first, with its own link out and the Telegram link last', async () => {
  server();
  await mount(sheet(J_ANY));
  const ta = $('[data-invite]');
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(ta, `Pastéis on me! ${ANY}`);
  ta.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  assert.equal($('[data-telegram-row]').getAttribute('href'), `https://t.me/share/url?url=${encodeURIComponent(`Pastéis on me!\n${TG}`)}`);
  assert.equal($('[data-telegram-open]').getAttribute('href'), TG, 'Open is the same whatever the invite says');
});

test('an older box (no telegram_url field) and Open in Telegram off: the sheet is as before', async () => {
  const { telegram_url, ...old } = J_WIFI;
  server();
  const a = await mount(sheet(old));
  assert.equal($('[data-telegram-row]'), null);
  assert.equal($('[data-telegram-box]'), null);
  a.done();
  mounted.delete(a);
  m.forgetTelegramSetting();
  server({ telegram: 'off' });
  await mount(sheet(J_WIFI));
  assert.equal($('[data-telegram-box]'), null, 'off: nothing');
});

test('Wi-Fi only: the dashed box with its one fix; tapping turns the box into the row in place, focus follows', async () => {
  const calls = server({ tunnel: () => json(200, readOf(J_ANY)) });
  await mount(sheet(J_WIFI, true));
  const box = $('[data-telegram-box]');
  assert.equal(box.dataset.telegramBox, 'wifi');
  assert.match(box.textContent, /Telegram needs a link that works away from your Wi-Fi\./);
  const btn = $('[data-action="turn-on-anywhere"]');
  assert.equal(btn.textContent, 'Turn on join from anywhere');
  assert.ok(btn.className.includes('w-full'), 'full width on phone');
  btn.focus();
  await click(btn);
  const post = calls.find((c) => c.url.endsWith('/tunnel'));
  assert.deepEqual(post && { method: post.method, body: post.body }, { method: 'POST', body: { on: true } });
  assert.equal($('[data-telegram-box]'), null);
  const row = $('[data-telegram-open]');
  assert.ok(row, 'Open in Telegram took its place');
  assert.ok($('[data-telegram-row]'), 'with Send in Telegram under it');
  assert.equal($('[data-share-sheet] [data-link-field], [data-share-sheet] input[readonly]')?.value ?? ANY, ANY);
  assert.ok($('[data-invite]').value.includes(ANY), 'the invite switched to the new link');
  assert.ok(!$('[data-invite]').value.includes(WIFI));
  assert.equal(document.activeElement, row, 'focus moved from the button to Open in Telegram');
});

test('starting: "Turning on…", disabled, a status line; then the re-read brings the row', async () => {
  let reads = 0;
  server({
    tunnel: () => json(200, readOf({ ...J_WIFI, tunnel: { state: 'starting', url: null, note: null } })),
    read: () => (reads++, readOf(J_ANY)),
  });
  await mount(sheet(J_WIFI));
  await click($('[data-action="turn-on-anywhere"]'));
  const btn = $('[data-action="turn-on-anywhere"]');
  assert.equal(btn.disabled, true);
  assert.equal(btn.textContent, 'Turning on…');
  assert.equal($('[data-telegram-box]').dataset.telegramBox, 'starting');
  assert.equal($('[data-telegram-status]').getAttribute('role'), 'status');
  assert.equal($('[data-telegram-status]').textContent, m.TELEGRAM_STARTING);
  await new Promise((r) => setTimeout(r, 1700));
  await settle();
  assert.ok(reads >= 1);
  assert.ok($('[data-telegram-row]'), 'the row arrived');
});

test('failed: one red block, the note behind Show details, one Try again (the box button hidden)', async () => {
  let fail = true;
  const calls = server({
    tunnel: () => (fail ? json(200, readOf({ ...J_WIFI, tunnel: { state: 'failed', url: null, note: 'cloudflared exited: no network' } })) : json(200, readOf(J_ANY))),
  });
  await mount(sheet(J_WIFI));
  await click($('[data-action="turn-on-anywhere"]'));
  const block = $('[data-telegram-failed]');
  assert.equal(block.getAttribute('role'), 'alert');
  assert.match(block.textContent, /Couldn’t turn on join from anywhere\./);
  assert.equal($('[data-telegram-note]').textContent, 'cloudflared exited: no network');
  assert.equal($('[data-action="turn-on-anywhere"]'), null, 'one retry only');
  assert.match($('[data-telegram-box]').textContent, /Telegram needs a link that works away/, 'the why stays');
  fail = false;
  await click($('[data-action="telegram-retry"]'));
  assert.equal(calls.filter((c) => c.url.endsWith('/tunnel')).length, 2);
  assert.ok($('[data-telegram-row]'));
});

test('a tunnel call that errors shows the failed block with the box’s message', async () => {
  server({ tunnel: () => json(409, { error: 'Quick links are off on this box.' }) });
  await mount(sheet(J_WIFI));
  await click($('[data-action="turn-on-anywhere"]'));
  assert.ok($('[data-telegram-failed]'));
  assert.ok($('[data-telegram-note]').textContent.length > 0, 'pocketApi’s own line goes behind Show details');
  assert.ok($('[data-action="telegram-retry"]'));
});

test('stays-only kits: the sentence, no button', async () => {
  server();
  await mount(sheet({ ...J_WIFI, quick_tunnel: false }));
  const box = $('[data-telegram-box]');
  assert.equal(box.dataset.telegramBox, 'stays');
  assert.match(box.textContent, /an address that stays: your own https address or Tailscale Funnel/);
  assert.equal(box.querySelector('button'), null);
});

// ---------------------------------------------------------------------------------------------------
// Settings › Pocket apps › Open in Telegram

const TG_SET = { value: 'on', bot: 'off', publicUrl: '' };
const sw = (id) => $(`[data-switch="${id}"]`);

test('the switch is a child of Pocket apps: shown only while Pocket apps is on, and only when the box knows it', async () => {
  server();
  const a = await mount(h(m.PocketAppsSetting, { value: 'on', kits: [], telegram: TG_SET }));
  assert.ok(sw('pocket-telegram'));
  assert.equal($('#pocket-telegram-label').textContent, 'Open in Telegram');
  assert.equal($('#pocket-telegram-hint').textContent, m.TELEGRAM_HINT_ON);
  await click(sw('pocket-apps'));
  assert.equal(sw('pocket-telegram'), null, 'Pocket apps off hides it');
  a.done();
  mounted.delete(a);
  await mount(h(m.PocketAppsSetting, { value: 'on', kits: [] }));
  assert.equal(sw('pocket-telegram'), null, 'an older box sends no pocket_telegram');
});

test('flipping saves only pocket_telegram; off hides the fold; a failed save puts it back', async () => {
  const calls = server();
  await mount(h(m.TelegramSetting, TG_SET));
  assert.ok($('[data-own-bot]'));
  assert.equal($('[data-own-bot]').open, false, 'folded by default');
  await click(sw('pocket-telegram'));
  assert.deepEqual(calls.at(-1), { url: '/api/settings', method: 'POST', body: { pocket_telegram: 'off' } });
  assert.equal(sw('pocket-telegram').getAttribute('aria-checked'), 'false');
  assert.equal($('#pocket-telegram-hint').textContent, m.TELEGRAM_HINT_OFF);
  assert.equal($('[data-own-bot]'), null, 'off: no fold');
  server({ save: 500 });
  await click(sw('pocket-telegram'));
  assert.equal(sw('pocket-telegram').getAttribute('aria-checked'), 'false', 'put back');
  assert.equal($('#pocket-telegram-error').getAttribute('role'), 'alert');
  assert.match($('#pocket-telegram-error').textContent, /still off/);
});

test('own bot: a bad name stays local with an alert; a good one saves and shows the saved line; Use shared bot clears it', async () => {
  const calls = server();
  await mount(h(m.TelegramSetting, TG_SET));
  const input = $('#pocket-telegram-bot');
  assert.equal(input.getAttribute('placeholder'), 'yourshop_bot');
  await typeIn(input, 'lisbon');
  await click($('[data-action="save-own-bot"]'));
  assert.equal($('#pocket-telegram-bot-error').textContent, m.OWN_BOT_BAD);
  assert.equal($('#pocket-telegram-bot-error').getAttribute('role'), 'alert');
  assert.equal(input.getAttribute('aria-invalid'), 'true');
  assert.match(input.getAttribute('aria-describedby'), /pocket-telegram-bot-error/);
  assert.equal(calls.filter((c) => c.method === 'POST').length, 0, 'nothing saved');
  await typeIn(input, '@lisbontrips_bot');
  input.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await settle();
  assert.deepEqual(calls.at(-1).body, { pocket_telegram_bot: 'lisbontrips_bot' });
  assert.equal($('[data-own-bot-saved]').getAttribute('role'), 'status');
  assert.equal($('[data-own-bot-saved]').textContent, 'Saved. New Telegram links open in @lisbontrips_bot.');
  assert.equal($('[data-own-bot-name]').textContent, '@lisbontrips_bot');
  await click($('[data-action="use-shared-bot"]'));
  assert.deepEqual(calls.at(-1).body, { pocket_telegram_bot: '' });
  assert.equal($('[data-own-bot-name]'), null);
  assert.equal($('#pocket-telegram-bot').value, '');
});

test('the Main Mini App address with Copy, or the needs-an-address line', async () => {
  server();
  const a = await mount(h(m.TelegramSetting, { ...TG_SET, bot: 'lisbontrips_bot', publicUrl: 'https://lisbon-demo.example.com' }));
  assert.equal($('[data-mini-app-address]').textContent, 'https://lisbon-demo.example.com/tg/');
  assert.equal($('[data-own-bot-name]').textContent, '@lisbontrips_bot');
  assert.ok($('[data-action="use-shared-bot"]'), 'a saved bot offers the way back');
  await click($('[data-action="copy-mini-app-address"]'));
  assert.equal(clipboard.text, 'https://lisbon-demo.example.com/tg/');
  assert.match($('[data-action="copy-mini-app-address"]').textContent, /Copied/);
  a.done();
  mounted.delete(a);
  await mount(h(m.TelegramSetting, TG_SET));
  assert.equal($('[data-mini-app-none]').textContent, m.OWN_BOT_NO_ADDRESS);
});

// ---------------------------------------------------------------------------------------------------
// pocket-whatsapp (pocket-whatsapp/research.md option A): Send in WhatsApp beside Send in Telegram

test('whatsappHref: wa.me/?text= with the whole invite encoded (spaces, new lines, &, ?, #, emoji)', () => {
  const text = `Join Tapas & wine #2?, Fri 8 PM! 🍷\nScan the QR or open:\n${ANY}`;
  const href = m.whatsappHref(text);
  assert.ok(href.startsWith('https://wa.me/?text='));
  assert.equal(href, `https://wa.me/?text=${encodeURIComponent(text)}`);
  assert.doesNotMatch(href.slice('https://wa.me/?text='.length), /[ \n&?#]/, 'nothing left that splits the query');
  assert.equal(new URL(href).searchParams.get('text'), text, 'WhatsApp reads back exactly the invite');
});

test('whatsappText: at most 300 characters, the link is never cut', () => {
  const noQr = (t) => t.replace('\nScan the QR or open:\n', '\n');
  assert.equal(m.whatsappText(m.inviteMessage('Lisbon trip', ANY), ANY, 'Lisbon trip'), `Join Lisbon trip!\n${ANY}`, 'no QR line in a chat');
  // The person's own edited text goes as it is.
  assert.equal(m.whatsappText(`Come split the Lisbon costs: ${ANY}`, ANY, 'Lisbon trip'), `Come split the Lisbon costs: ${ANY}`);
  const long = 'A very long trip name '.repeat(30);
  const t = m.whatsappText('', ANY, long, 'Fri 8 PM');
  assert.ok(t.length <= m.INVITE_MAX, `${t.length} <= 300`);
  assert.ok(t.endsWith(ANY), 'the link is whole, at the end');
  assert.match(t, /…, Fri 8 PM!/, 'the name is shortened instead');
  assert.doesNotMatch(t, /Scan the QR/);
  // A card text without the link (Gather's) gets the default invite with it.
  assert.equal(m.whatsappText('Games night: open it on your phone and answer.', ANY, 'Games night'), noQr(m.inviteMessage('Games night', ANY)));
  // Over the cap: the default invite, not a cut message.
  const over = `${'x'.repeat(290)} ${ANY}`;
  assert.equal(m.whatsappText(over, ANY, 'Lisbon trip'), noQr(m.inviteMessage('Lisbon trip', ANY)));
  // A link so long even "Join!" won't fit beside it: the link alone, whole.
  const huge = `https://p.kwant.jumpin.games/p/${'a'.repeat(290)}`;
  assert.equal(m.whatsappText('', huge, 'Lisbon trip'), huge);
});

test('whatsappUrl: only a from-anywhere https link; Wi-Fi only, http or nothing gives null', () => {
  assert.equal(m.whatsappUrl(J_ANY), ANY);
  assert.equal(m.whatsappUrl(J_WIFI), null);
  assert.equal(m.whatsappUrl({ anywhere_url: 'http://box.example/p/x', wifi_url: WIFI }), null);
  assert.equal(m.whatsappUrl({ anywhere_url: 'javascript:alert(1)', wifi_url: null }), null);
  assert.equal(m.whatsappUrl(null), null);
});

test('the sheet: Send in WhatsApp sits under Send in Telegram, quiet tone, a new tab, with the edited invite', async () => {
  server();
  await mount(sheet(J_ANY));
  const wa = $('[data-whatsapp-row]');
  assert.ok(wa, 'the row');
  assert.equal(wa.tagName, 'A');
  assert.equal(wa.getAttribute('target'), '_blank');
  assert.match(wa.getAttribute('rel'), /noopener/);
  assert.equal(wa.getAttribute('href'), m.whatsappHref(`Join Lisbon trip!\n${ANY}`), 'the invite without the QR line');
  assert.match($('textarea[data-invite]').value, /Scan the QR or open:/, 'the sheet keeps it: its QR is on screen');
  assert.doesNotMatch(wa.className, /bg-surface-rail/, 'a button, not an input');
  assert.match(wa.textContent, /Send in WhatsApp/);
  assert.match(wa.textContent, /Pick a chat\. Friends open it in their phone’s browser\./);
  const order = [...$('[data-share-sheet]').querySelectorAll('[data-telegram-row], [data-whatsapp-row], textarea[data-invite]')].map((e) => e.dataset.telegramRow ? 'tg' : e.hasAttribute('data-whatsapp-row') ? 'wa' : 'invite');
  assert.deepEqual(order, ['tg', 'wa', 'invite']);
  assert.ok(!wa.className.includes('bg-accent-soft'), 'not a second accent row');
  assert.deepEqual([...$('[data-share-sheet]').querySelectorAll('.bg-sky-600')].filter((e) => e.tagName === 'BUTTON').map((e) => e.dataset.action), ['copy-invite'], 'Copy invite stays the one primary');
  const ta = $('[data-invite]');
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(ta, `Pastéis on me! ${ANY}`);
  ta.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  assert.equal($('[data-whatsapp-row]').getAttribute('href'), m.whatsappHref(`Pastéis on me! ${ANY}`));
});

test('the sheet: Wi-Fi only shows no WhatsApp row and no new reason line; Telegram off still shows it with a from-anywhere link', async () => {
  server();
  const a = await mount(sheet(J_WIFI));
  assert.equal($('[data-whatsapp-row]'), null);
  assert.doesNotMatch($('[data-share-sheet]').textContent, /WhatsApp/);
  a.done();
  mounted.delete(a);
  m.forgetTelegramSetting();
  server({ telegram: 'off' });
  await mount(sheet({ ...J_ANY, telegram_url: null }, true));
  assert.equal($('[data-telegram-row]'), null);
  const wa = $('[data-whatsapp-row]');
  assert.ok(wa, 'WhatsApp needs no Telegram');
  assert.ok(wa.className.includes('min-h-[60px]'), 'phone height');
});
