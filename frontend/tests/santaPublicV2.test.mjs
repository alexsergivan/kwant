// santa-public v2 (santa-public/plan.md, Iris's part in the guest bundle): the box's `made_with` strip, the desk's
// "Your Secret Santa is ready" card (Lin's `card: {kind: "santa_ready", ...}`), the Secret Santa organizer page on
// /p/<code>#host=<key>, the end card after the reveal, and the Santa pages with Santa asks off. Fakes:
// guest/fake/desk.mjs (desk-santa*), santa.mjs (santa-v2-*), santa-host.mjs (santahost-*). The browser half is
// guest/e2e/santa-v2.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import { DeskBox } from '../guest/fake/desk.mjs';
import { SantaBox } from '../guest/fake/santa.mjs';
import { SantaHostBox, HOST_KEY } from '../guest/fake/santa-host.mjs';

const dom = new JSDOM('<!doctype html><html><body><div id="app"></div></body></html>', { url: 'http://localhost/p/t', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SVGElement', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
if (!g.CSS) g.CSS = { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };

const m = await loadBundled(`
  export { madeWithFrom, madeStrip, madeCard } from './guest/src/madewith';
  export { cardFrom, deskFrom } from './guest/src/desk/view';
  export { santaCard } from './guest/src/desk/santa-card';
  export { DeskApp } from './guest/src/desk/app';
  export { SantaApp } from './guest/src/santa/app';
  export { SantaHost } from './guest/src/santa-remote/app';
  export { santaHostFrom } from './guest/src/santa-remote/view';
  export { hostKey, remoteToken } from './guest/src/remote/link';
`);
const flush = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};

/** A fake box behind `fetch`, like the deskGuest harness; `signed` follows host/signin's cookie. */
function harness(Box, name, App, opts = {}) {
  const calls = [];
  const box = new Box(name, { code: 't' });
  let signed = false;
  const fetch = async (url, init = {}) => {
    const path = url.split('/api/pocket/t/')[1] ?? '';
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ path, body });
    const r = box.handle(path, body ?? {}, { signed, seated: true });
    if (r.cookie) signed = true;
    return { ok: r.status < 400, status: r.status, json: async () => (r.body === null ? Promise.reject(new SyntaxError('empty')) : r.body) };
  };
  const store = new Map(opts.store ?? []);
  const env = {
    fetch,
    WebSocket: undefined,
    setTimeout: () => 0,
    clearTimeout: () => {},
    setInterval: () => 0,
    clearInterval: () => {},
    now: () => Date.parse('2026-12-05T10:00:00Z'),
    location: { pathname: '/p/t', protocol: 'https:', host: 'santa.kwant.si' },
    store: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
  };
  const root = document.getElementById('app');
  root.replaceChildren();
  const app = new App(root, env, 't', opts.key, ...(opts.as ? [opts.as] : []));
  return { app, root, box, calls, $: (s) => root.querySelector(s), $$: (s) => [...root.querySelectorAll(s)], text: () => root.textContent.replace(/\s+/g, ' ') };
}
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.click();
  await flush();
};

// ---------- made_with ----------

test('made_with: text and an https link only; anything else is no strip', () => {
  const ok = m.madeWithFrom({ made_with: { text: '  Made with   kwant.\n Make your own ', url: 'https://kwant.si/santa' } });
  assert.deepEqual(ok, { text: 'Made with kwant. Make your own', url: 'https://kwant.si/santa' });
  for (const bad of [
    {},
    { made_with: null },
    { made_with: { text: 'x', url: 'http://kwant.si' } },
    { made_with: { text: 'x', url: 'javascript:alert(1)' } },
    { made_with: { text: 'x', url: 'https://u:p@kwant.si' } },
    { made_with: { text: '   ', url: 'https://kwant.si' } },
    { made_with: { text: 'x'.repeat(141), url: 'https://kwant.si' } },
    { made_with: { text: 7, url: 'https://kwant.si' } },
  ])
    assert.equal(m.madeWithFrom(bad), undefined, JSON.stringify(bad));
});

test('made_with: the strip links out safely and shows the text as text; without it, the old plain footer', () => {
  const s = m.madeStrip({ text: '<b>Made</b> with kwant', url: 'https://kwant.si/santa' });
  const a = s.querySelector('a');
  assert.equal(s.hasAttribute('data-made-with'), true);
  assert.equal(a.getAttribute('href'), 'https://kwant.si/santa');
  assert.equal(a.getAttribute('rel'), 'noopener noreferrer');
  assert.equal(s.querySelector('b'), null, 'never parsed as HTML');
  assert.match(a.textContent, /kwant<b>Made<\/b> with kwant/);
  const plain = m.madeStrip(undefined);
  assert.equal(plain.className, 'madewith');
  assert.equal(plain.hasAttribute('data-made-with'), false);
  const card = m.madeCard({ text: 'Made with kwant.', url: 'https://kwant.si/santa' });
  assert.equal(card.hasAttribute('data-made-card'), true);
  assert.equal(card.querySelector('a').textContent, 'See what kwant does');
});

// ---------- the ready card ----------

const goodCard = { kind: 'santa_ready', code: 'k7m2q9', title: 'Office Santa', join_url: 'https://santa.kwant.si/p/k7m2q9', organizer_url: 'https://santa.kwant.si/p/k7m2q9#host=abcdefabcdefabcdef', gift_on: '2026-12-18', budget: '€25', reveal: true };

test('card: Lin\'s santa_ready shape is read as given; bad links, other kinds and guest messages carry none', () => {
  assert.deepEqual(m.cardFrom(goodCard), goodCard);
  const { organizer_url, budget, ...noOrg } = goodCard;
  assert.deepEqual(m.cardFrom(noOrg), noOrg, 'no organizer_url and no budget: left out');
  assert.equal(m.cardFrom({ ...goodCard, kind: 'other' }), undefined);
  assert.equal(m.cardFrom({ ...goodCard, join_url: 'http://santa.kwant.si/p/k7m2q9' }), undefined);
  assert.equal(m.cardFrom({ ...goodCard, join_url: 'javascript:alert(1)' }), undefined);
  assert.equal(m.cardFrom({ ...goodCard, organizer_url: 'javascript:x' }).organizer_url, undefined);
  assert.equal(m.cardFrom({ ...goodCard, gift_on: 'soon' }).gift_on, undefined);
  assert.equal(m.cardFrom({ ...goodCard, reveal: false }).reveal, false);
  const env = new DeskBox('desk-santa', { code: 't' }).env();
  const msgs = m.deskFrom(env).view.messages;
  assert.equal(msgs.filter((x) => x.card).length, 1);
  assert.equal(msgs.find((x) => x.card).from, 'bot');
  env.view.messages[0].card = goodCard; // a guest's message never carries one
  assert.equal(m.deskFrom(env).view.messages[0].card, undefined);
});

test('card: QR drawn here, invite link, copy, share; organizer link only for its maker', async () => {
  const copied = [];
  const shared = [];
  const nav = { clipboard: { writeText: async (t) => copied.push(t) }, share: async (d) => shared.push(d) };
  const el = m.santaCard(goodCard, { nav });
  document.body.append(el);
  await flush();
  assert.match(el.getAttribute('aria-label'), /Your Secret Santa is ready: Office Santa/);
  const qr = el.querySelector('.sc-qr');
  assert.equal(qr.getAttribute('role'), 'img');
  assert.ok(qr.querySelector('svg path').getAttribute('d').length > 100, 'the QR is drawn in the page');
  assert.deepEqual([...el.querySelectorAll('.sc-f li')].map((x) => x.textContent), ['Gifts on Fri, Dec 18', 'Budget €25', 'Reveal at the end']);
  assert.equal(el.querySelector('.sc-url').getAttribute('href'), goodCard.join_url);
  const btn = (t) => [...el.querySelectorAll('button,a')].find((b) => b.textContent === t);
  await click(btn('Share invite'));
  assert.equal(shared[0].url, goodCard.join_url);
  await click(btn('Copy invite link'));
  assert.deepEqual(copied, [goodCard.join_url]);
  assert.equal(el.querySelector('.sc-said').textContent, 'Copied');
  await click(btn('Copy organizer link'));
  assert.equal(copied[1], goodCard.organizer_url);
  assert.equal(btn('Open organizer page').getAttribute('href'), goodCard.organizer_url);
  assert.equal(btn('Open organizer page').getAttribute('rel'), 'noopener noreferrer');
  el.remove();

  const { organizer_url, ...theirs } = goodCard;
  const other = m.santaCard({ ...theirs, title: '<img src=x onerror=alert(1)>' }, { nav: {} });
  assert.equal(other.querySelector('.sc-org'), null, 'no organizer link in anyone else\'s copy');
  assert.equal(other.querySelector('img'), null, 'the title is text');
  assert.equal([...other.querySelectorAll('button')].map((b) => b.textContent).join('|'), 'Copy invite link', 'no Share button without navigator.share');
});

test('desk: the card sits under Santa\'s message, with the made_with strip; without made_with the plain footer', async () => {
  const t = harness(DeskBox, 'desk-santa', m.DeskApp);
  await t.app.start(null);
  await flush();
  assert.ok(t.$('.gmc [data-santa-card] .sc-org'), 'card with the organizer link');
  assert.ok(t.$('.gmc .gm [data-id="s4"]') || t.$('.gmc [data-id="s4"]'), 'under message s4');
  assert.ok(t.$('[data-made-with]'), 'made_with strip shown in the chat');
  const u = harness(DeskBox, 'desk-santa-noorg', m.DeskApp);
  await u.app.start(null);
  await flush();
  assert.ok(u.$('[data-santa-card]'));
  assert.equal(u.$('.sc-org'), null);
  assert.equal(u.$('[data-made-with]'), null);
});

// ---------- Santa pages with made_with and asks off ----------

test('santa: asks off draws no asks section, no ask form and never calls seen_asks; the strip shows', async () => {
  const t = harness(SantaBox, 'santa-v2-match', m.SantaApp, { store: [['kp-santa-open:t:p1', '1']] });
  await t.app.start(null);
  await flush();
  assert.match(t.text(), /You're buying for/);
  assert.equal(t.$('[aria-label="Santa asks"]'), null);
  assert.equal(t.$('[data-ask-form]'), null);
  assert.equal(t.calls.filter((c) => c.body?.name === 'seen_asks').length, 0);
  assert.match(t.text(), /No wish list\./);
  assert.doesNotMatch(t.text(), /ask Jonas/i);
  assert.ok(t.$('[data-made-with]'));
});

test('santa: the end card follows the reveal when made_with is on; the plain footer when it is off', async () => {
  const t = harness(SantaBox, 'santa-v2-reveal', m.SantaApp);
  await t.app.start(null);
  await flush();
  assert.ok(t.$('[data-made-card]'), 'end card');
  assert.equal(t.$('[data-made-with]'), null);
  const u = harness(SantaBox, 'santa-v2-reveal-plain', m.SantaApp);
  await u.app.start(null);
  await flush();
  assert.equal(u.$('[data-made-card]'), null);
  assert.ok(u.$('.madewith'));
});

// ---------- the organizer page ----------

test('host link: #host=<key> is read once and wiped; a reload of the tab stays the organizer page', () => {
  const flags = new Map();
  let url = '/p/k7m2q9#host=abc-DEF_123';
  const w = {
    location: { get hash() { return url.includes('#') ? url.slice(url.indexOf('#')) : ''; }, pathname: '/p/k7m2q9', search: '' },
    history: { replaceState: (_a, _b, u) => (url = u) },
    sessionStorage: { getItem: (k) => flags.get(k) ?? null, setItem: (k, v) => flags.set(k, v) },
  };
  assert.equal(m.hostKey(w, 'k7m2q9'), 'abc-DEF_123');
  assert.equal(url, '/p/k7m2q9');
  assert.equal(m.hostKey(w, 'k7m2q9'), '', 'reload: the cookie signs in');
  assert.equal(m.remoteToken(w, 'k7m2q9'), undefined, 'the quiz remote flag is separate');
});

test('host view: names, ticks and counts as the box sends them; never a match', () => {
  const v = m.santaHostFrom(new SantaHostBox('santahost-drawn').env()).view;
  assert.equal(v.phase, 'drawn');
  assert.deepEqual(v.counts, { joined: 5, looked: 4, gifts_ready: 2 });
  assert.equal(v.people[4].locked, true);
  assert.deepEqual(v.keep_apart, [['Mia', 'Sam']]);
  assert.equal(m.santaHostFrom({ ...new SantaHostBox('santahost-drawn').env(), viewer: 'guest' }), undefined);
});

test('organizer: signs in with the key, then people, couples apart and Draw; Draw asks first', async () => {
  const t = harness(SantaHostBox, 'santahost-office', m.SantaHost, { key: HOST_KEY });
  await t.app.start(null);
  await flush();
  assert.deepEqual(t.calls[0], { path: 'host/signin', body: { key: HOST_KEY } });
  assert.match(t.text(), /Organizer page/);
  assert.match(t.text(), /5 of 8 joined/);
  assert.match(t.text(), /Not in yet: Ola, Ben, Kim/);
  assert.ok(t.$('.sh-qr svg path'), 'join QR drawn here');
  assert.match(t.text(), /Mia and Sam/);
  assert.ok(t.$('[data-made-with]'));
  // Keep apart: two different names.
  const [pa, pb] = [t.$('#sh-pa'), t.$('#sh-pb')];
  pa.value = 'Jonas';
  pa.dispatchEvent(new Event('change'));
  pb.value = 'Priya';
  pb.dispatchEvent(new Event('change'));
  await click(t.$('[data-k="pair-add"]'));
  assert.deepEqual(t.box.actions.at(-1), ['add_pair', { a: 'Jonas', b: 'Priya' }]);
  assert.match(t.text(), /Jonas and Priya/);
  // Remove asks first.
  await click(t.$('[data-k="rm-p2"]'));
  assert.equal(t.box.actions.filter((a) => a[0] === 'remove').length, 0);
  await click(t.$('[data-k="rmy-p2"]'));
  assert.deepEqual(t.box.actions.at(-1), ['remove', 'p2']);
  assert.match(t.text(), /4 of 8 joined/);
  // Reset PIN shows the box's code.
  await click(t.$('[data-k="rp-p1"]'));
  assert.equal(t.$('[data-code]').textContent, '4801-71');
  // Draw: confirm, then the box draws.
  await click(t.$('[data-k="draw"]'));
  assert.equal(t.box.actions.filter((a) => a[0] === 'draw_now').length, 0);
  assert.match(t.text(), /Nobody can join after the draw/);
  await click(t.$('[data-k="draw-yes"]'));
  assert.equal(t.box.v.phase, 'drawn');
  assert.match(t.text(), /Names are drawn/);
  assert.match(t.text(), /0 of 4 gifts ready/);
});

test('organizer: a blocked draw says the box\'s reason and stays off; after the draw, reveal now or keep it secret', async () => {
  const t = harness(SantaHostBox, 'santahost-blocked', m.SantaHost, { key: HOST_KEY });
  await t.app.start(null);
  await flush();
  const draw = t.$('[data-k="draw"]');
  assert.equal(draw.disabled, true);
  assert.equal(draw.getAttribute('aria-describedby'), 'sh-why');
  assert.equal(t.$('#sh-why').textContent, 'These pairs leave no way to draw. Remove one.');
  const d = harness(SantaHostBox, 'santahost-drawn', m.SantaHost, { key: HOST_KEY });
  await d.app.start(null);
  await flush();
  assert.match(d.text(), /2 of 5 gifts ready/);
  assert.match(d.text(), /4 of 5 opened their match/);
  assert.match(d.text(), /Locked out: too many PIN tries/);
  assert.equal(d.$('[data-k^="rm-"]'), null, 'no Remove after the draw');
  await click(d.$('[data-k="reveal"]'));
  assert.equal(d.box.v.phase, 'revealed');
  assert.match(d.text(), /Everyone can see who gave to whom/);
});

test('organizer: the existing host remote link (#remote=<token>) signs in with {token}', async () => {
  const t = harness(SantaHostBox, 'santahost-office', m.SantaHost, { key: HOST_KEY, as: 'token' });
  await t.app.start(null);
  await flush();
  assert.deepEqual(t.calls[0], { path: 'host/signin', body: { token: HOST_KEY } });
  assert.match(t.text(), /Organizer page/);
});

test('organizer: a wrong key, a throttled sign-in and no made_with', async () => {
  const t = harness(SantaHostBox, 'santahost-office', m.SantaHost, { key: 'nope-nope-nope-nope' });
  await t.app.start(null);
  await flush();
  assert.match(t.text(), /This organizer link doesn't work/);
  const s = harness(SantaHostBox, 'santahost-slow', m.SantaHost, { key: HOST_KEY });
  await s.app.start(null);
  await flush();
  assert.match(s.text(), /Too many tries/);
  const b = harness(SantaHostBox, 'santahost-blocked', m.SantaHost, { key: HOST_KEY });
  await b.app.start(null);
  await flush();
  assert.equal(b.$('[data-made-with]'), null);
  assert.ok(b.$('.madewith'));
});
