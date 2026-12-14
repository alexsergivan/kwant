// pocket-telegram on the kit cards (pocket-telegram/spec.md "Any pocket app (kits and bot-made apps)"; design.md
// item 1): the trip split, Secret Santa and Gather chat cards show Send in Telegram (the Share sheet's row) when the
// box sends `join.telegram_url`, the stays sentence when the pocket is Wi-Fi only (these kits take no quick tunnel,
// so there is no button), and nothing with Open in Telegram off or on a box older than 0.12.5. The join parsers keep
// `telegram_url` only beside an address that stays. And the cards say "this computer", never "this Mac": a kwant box
// can be a Linux server (kwant-test runs in Docker).
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'InputEvent', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
localStorage.setItem('kwnt_sfx_muted', 'true');

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { validSantaJoin } from './src/components/results/PocketSanta';
  export { forgetTelegramSetting } from './src/components/PocketShareSheet';
  export { TELEGRAM_STAYS_WHY, TELEGRAM_STAYS_WHY_CARD, telegramText } from './src/pocketShare';
  export { SPLIT_VIEWS, splitBlock } from './src/components/results/splitFixtures';
  export { SANTA_FIXTURES, GATHER_FIXTURES } from './src/components/results/fixtures';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
const realFetch = g.fetch;
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  m.forgetTelegramSetting();
  g.fetch = realFetch;
});

const TG = 'https://t.me/kwantAppsBot?startapp=k1b2xla3MtYm94LnRhaWw0YjJlLnRzLm5ldC9saXNib24';
const OWN = 'https://t.me/lisbontrips_bot?startapp=lisbon';
const FUN = (c) => `https://oleks-box.tail4b2e.ts.net/p/${c}`;
const DOCKER = (c) => `http://172.18.0.3:8800/p/${c}`;
const tgJoin = (c, link = TG) => ({ mode: 'anywhere', anywhere_kind: 'funnel', anywhere_url: FUN(c), wifi_url: DOCKER(c), quick_tunnel: false, telegram_url: link });
const wifiJoin = (c) => ({ mode: 'wifi', anywhere_kind: null, anywhere_url: null, wifi_url: DOCKER(c), quick_tunnel: false, telegram_url: null });
const oldJoin = (c) => ({ mode: 'wifi', anywhere_kind: null, anywhere_url: null, wifi_url: DOCKER(c) });

/** The box: /api/settings says pocket_telegram; a pocket read answers `read` (or 503). */
function box({ telegram = 'on', read = null } = {}) {
  const calls = [];
  g.fetch = async (url) => {
    calls.push(String(url));
    const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
    if (String(url).includes('/api/settings')) return json({ pocket_telegram: telegram });
    if (read && String(url).includes('/api/pockets/')) return json(read);
    return json({ error: 'offline', message: 'x' }, 503);
  };
  return calls;
}
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  const v = { host, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const render = (content, results, id) => mount(h(m.MarkdownRenderer, { content, results, messageId: id }));

function splitCard(join) {
  const b = structuredClone(m.splitBlock('made'));
  b.split.join = join;
  const v = structuredClone(m.SPLIT_VIEWS.made);
  const { summary, ...host_view } = v;
  box.read = { pocket: { code: 'lisbon', kit: 'split', title: 'Lisbon trip', state: 'live', ended_at: null, expires_at: null }, summary, removed: 0, host_view, join };
  return { results: { version: 1, blocks: [b] }, read: box.read };
}
function santaCard(join) {
  const f = structuredClone(m.SANTA_FIXTURES.collecting);
  f.results.blocks[0].santa.join = join;
  return f;
}
function gatherCard(join) {
  const f = structuredClone(m.GATHER_FIXTURES.rsvpOpen);
  f.results.blocks[0].gather.join = join;
  return f;
}
const row = (v) => v.host.querySelector('[data-telegram-row]');
const openRow = (v) => v.host.querySelector('[data-telegram-open]');
const tgBox = (v) => v.host.querySelector('[data-telegram-box]');
const shareParams = (a) => new URL(a.getAttribute('href')).searchParams;

// ---------------------------------------------------------------------------------------------------
// The join parser

test('validSantaJoin keeps telegram_url beside an address that stays, and only a plain t.me Mini App link', () => {
  const j = m.validSantaJoin(tgJoin('lisbon'));
  assert.equal(j.telegram_url, TG);
  assert.equal(j.quick_tunnel, false);
  assert.equal(m.validSantaJoin(tgJoin('lisbon', OWN)).telegram_url, OWN, 'an own bot link');
  assert.equal(m.validSantaJoin({ ...wifiJoin('lisbon'), telegram_url: TG }).telegram_url, null, 'no address that stays: no Telegram link');
  assert.equal(m.validSantaJoin(tgJoin('lisbon', 'https://evil.example/t.me/x')).telegram_url, null, 'not a t.me link');
  assert.equal(m.validSantaJoin(tgJoin('lisbon', 'https://t.me/kwantAppsBot?startapp=k1x#host=a')).telegram_url, null, 'a #host= link');
  const old = m.validSantaJoin(oldJoin('lisbon'));
  assert.ok(!('telegram_url' in old) && !('quick_tunnel' in old), 'an older box: the fields stay absent');
  assert.equal(m.validSantaJoin({ ...tgJoin('lisbon'), quick_tunnel: true }), undefined, 'a quick tunnel is still refused');
});

test('the Telegram text drops the link and a colon left dangling before it', () => {
  assert.equal(m.telegramText('Open this on your phone, then add what you paid: https://a.example/p/x', 'https://a.example/p/x'), 'Open this on your phone, then add what you paid');
  assert.equal(m.TELEGRAM_STAYS_WHY_CARD, 'Telegram needs an address that stays: your own https address or Tailscale Funnel.');
  assert.ok(m.TELEGRAM_STAYS_WHY.startsWith(m.TELEGRAM_STAYS_WHY_CARD));
});

// ---------------------------------------------------------------------------------------------------
// The trip split card

test('trip split: a Telegram link shows Send in Telegram under Copy link, with the trip invite and no settings read', async () => {
  const { results, read } = splitCard(tgJoin('lisbon'));
  const calls = box({ read });
  const v = await render('Your Lisbon trip is open.', results, 'm-split-tg');
  const a = row(v);
  assert.ok(a, 'the row');
  assert.equal(a.tagName, 'A');
  assert.equal(a.getAttribute('target'), '_blank');
  assert.match(a.textContent, /Send in Telegram/);
  assert.match(a.textContent, /Pick a chat\. Friends join right in Telegram, name filled in\./);
  const q = shareParams(a);
  assert.equal(q.get('text'), null, 'the whole draft rides in url, so Telegram keeps the link last');
  assert.equal(
    q.get('url'),
    `You're invited to split costs for Lisbon trip. Tap the link to open it right in Telegram, pick your name and a 4-digit PIN, then add what you paid:\n${TG}`,
  );
  assert.doesNotMatch(q.get('url'), /on your phone/, 'Telegram words');
  assert.ok(!q.get('url').includes(FUN('lisbon')), 'the guest link is not repeated');
  const open = openRow(v);
  assert.equal(open?.getAttribute('href'), TG, 'Open in Telegram opens the Mini App link itself');
  assert.match(open.textContent, /^Open in Telegram/);
  assert.ok(open.compareDocumentPosition(a) & dom.window.Node.DOCUMENT_POSITION_FOLLOWING, 'Open first, Send second');
  const join = v.host.querySelector('[data-join="full"]');
  const copy = join.querySelector('[data-copy-link]');
  assert.ok(copy.compareDocumentPosition(a) & dom.window.Node.DOCUMENT_POSITION_FOLLOWING, 'the row comes after Copy link');
  assert.ok(join.contains(a), 'inside the join box, above Copy invite');
  assert.equal(v.host.querySelectorAll('.kw-btn-primary').length, 1, 'Copy invite stays the one primary');
  assert.ok(!calls.some((u) => u.includes('/api/settings')), 'a link needs no settings read');
  assert.doesNotMatch(v.host.textContent, /\bMac\b/);
});

test('trip split: an own bot names it on the row', async () => {
  const { results, read } = splitCard(tgJoin('lisbon', OWN));
  box({ read });
  const v = await render('Your Lisbon trip is open.', results, 'm-split-own');
  assert.equal(row(v).dataset.telegramRow, 'own');
  assert.equal(openRow(v).dataset.telegramOpen, 'own');
  assert.equal(openRow(v).getAttribute('href'), OWN);
  assert.match(openRow(v).textContent, /Opens in @lisbontrips_bot in your Telegram\./);
  assert.match(row(v).textContent, /Friends join in @lisbontrips_bot, name filled in\./);
});

test('trip split: Wi-Fi only says what Telegram needs, with no button, and never "this Mac"', async () => {
  const { results, read } = splitCard(wifiJoin('lisbon'));
  box({ read });
  const v = await render('Your Lisbon trip is open.', results, 'm-split-stays');
  assert.equal(row(v), null);
  const b = tgBox(v);
  assert.equal(b?.dataset.telegramBox, 'stays');
  assert.match(b.textContent, /Open in Telegram/);
  assert.ok(b.textContent.includes(m.TELEGRAM_STAYS_WHY_CARD));
  assert.equal(b.querySelector('button'), null, 'no Turn on join from anywhere: these kits take no quick tunnel');
  const t = v.host.textContent;
  assert.match(t, /No address that stays the same is set up on this computer\./);
  assert.match(t, /A quick link isn't offered: it changes when the computer restarts/);
  assert.doesNotMatch(t, /\bMac\b/);
});

test('trip split: Open in Telegram off, or an older box, shows nothing about Telegram', async () => {
  for (const [name, join, telegram] of [['off', wifiJoin('lisbon'), 'off'], ['older box', oldJoin('lisbon'), 'on']]) {
    const { results, read } = splitCard(join);
    box({ telegram, read });
    const v = await render('Your Lisbon trip is open.', results, `m-split-${name}`);
    assert.equal(row(v), null, `${name}: no row`);
    assert.equal(tgBox(v), null, `${name}: no box`);
    assert.doesNotMatch(v.host.textContent, /Telegram/, `${name}: no Telegram words`);
    v.done();
    mounted.delete(v);
    m.forgetTelegramSetting();
  }
});

// ---------------------------------------------------------------------------------------------------
// Secret Santa and Gather

test('Santa: the row carries the Santa invite; Wi-Fi only gets the stays sentence', async () => {
  box();
  const f = santaCard(tgJoin('sn4tq9'));
  const v = await render(f.reply, f.results, 'm-santa-tg');
  const q = shareParams(row(v));
  assert.equal(q.get('text'), null);
  assert.match(q.get('url'), /^You're invited to Family Secret Santa \(.+\)\. Tap the link to open it right in Telegram, then pick a creature and a 4-digit PIN:\n/);
  assert.ok(q.get('url').endsWith(`\n${TG}`), 'the Telegram link last');
  assert.equal(openRow(v)?.getAttribute('href'), TG);
  assert.doesNotMatch(v.host.textContent, /\bMac\b/);
  const w = santaCard(wifiJoin('sn4tq9'));
  const v2 = await render(w.reply, w.results, 'm-santa-stays');
  assert.equal(tgBox(v2)?.dataset.telegramBox, 'stays');
  assert.match(v2.host.textContent, /set up on this computer\./);
  assert.doesNotMatch(v2.host.textContent, /\bMac\b/);
});

test('Gather: the row and the stays sentence, and "this computer" in the Wi-Fi line', async () => {
  box();
  const f = gatherCard(tgJoin('runclub'));
  const v = await render(f.reply, f.results, 'm-gather-tg');
  const q = shareParams(row(v));
  assert.equal(q.get('text'), null);
  assert.equal(q.get('url'), `Dinner RSVP: tap the link to answer right in Telegram. No sign-up.\n${TG}`);
  assert.equal(openRow(v)?.getAttribute('href'), TG);
  const w = gatherCard(wifiJoin('runclub'));
  const v2 = await render(w.reply, w.results, 'm-gather-stays');
  assert.equal(tgBox(v2)?.dataset.telegramBox, 'stays');
  assert.match(v2.host.textContent, /Members on the same Wi-Fi as this computer can answer/);
  assert.doesNotMatch(v.host.textContent + v2.host.textContent, /\bMac\b/);
});

// ---------------------------------------------------------------------------------------------------
// pocket-whatsapp: Send in WhatsApp under Send in Telegram on the kit cards

const waRow = (v) => v.host.querySelector('[data-whatsapp-row]');
const waText = (a) => new URL(a.getAttribute('href')).searchParams.get('text');

test('kit cards: Send in WhatsApp under the Telegram row with the card invite and its from-anywhere link', async () => {
  const { results, read } = splitCard(tgJoin('lisbon'));
  box({ read });
  const v = await render('Your Lisbon trip is open.', results, 'm-split-wa');
  const a = waRow(v);
  assert.ok(a);
  assert.ok(new URL(a.getAttribute('href')).href.startsWith('https://wa.me/?text='));
  const t = waText(a);
  assert.ok(t.endsWith(FUN('lisbon')), 'the from-anywhere link, whole');
  assert.equal(t, `You're invited to split costs for Lisbon trip. Open this on your phone, pick your name and a 4-digit PIN, then add what you paid: ${FUN('lisbon')}`, 'WhatsApp words unchanged');
  assert.ok(!t.includes('172.18.0.3'), 'never the Wi-Fi link');
  assert.ok(t.length <= 300);
  assert.ok(row(v).compareDocumentPosition(a) & dom.window.Node.DOCUMENT_POSITION_FOLLOWING, 'under Send in Telegram');
  assert.equal(v.host.querySelectorAll('.kw-btn-primary').length, 1, 'Copy invite stays the one primary');

  box();
  const f = santaCard(tgJoin('sn4tq9'));
  const s = await render(f.reply, f.results, 'm-santa-wa');
  assert.ok(waText(waRow(s)).endsWith(FUN('sn4tq9')));
  const gf = gatherCard(tgJoin('g4th3r'));
  const gv = await render(gf.reply, gf.results, 'm-gather-wa');
  const gt = waText(waRow(gv));
  assert.ok(gt.endsWith(FUN('g4th3r')), 'Gather: the default invite carries the link');
  assert.match(gt, /^Join /);
});

test('kit cards: Wi-Fi only, Telegram off or an older box: no WhatsApp row and no WhatsApp words', async () => {
  for (const [name, join, telegram] of [['wifi', wifiJoin('lisbon'), 'on'], ['off', wifiJoin('lisbon'), 'off'], ['older box', oldJoin('lisbon'), 'on']]) {
    const { results, read } = splitCard(join);
    box({ telegram, read });
    const v = await render('Your Lisbon trip is open.', results, `m-split-wa-${name}`);
    assert.equal(waRow(v), null, `${name}: no row`);
    assert.doesNotMatch(v.host.textContent, /WhatsApp/, `${name}: no words`);
    v.done();
    mounted.delete(v);
    m.forgetTelegramSetting();
  }
});
