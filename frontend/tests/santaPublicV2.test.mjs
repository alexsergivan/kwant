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
  export { madeWithFrom, madeStrip } from './guest/src/madewith';
  export { madeCard } from './guest/src/santa/endcard';
  export { cardFrom, deskFrom } from './guest/src/desk/view';
  export { santaCard } from './guest/src/desk/santa-card';
  export { bell, dIcon } from './guest/src/desk/look';
  export { DeskApp } from './guest/src/desk/app';
  export { SantaApp } from './guest/src/santa/app';
  export { SantaHost } from './guest/src/santa-remote/app';
  export { santaHostFrom } from './guest/src/santa-remote/view';
  export { hostKey, remoteToken } from './guest/src/remote/link';
`);
/** The card as the desk draws it: the desk's icons and Santa's face handed in. */
const santaCard = (c, e = {}) => m.santaCard(c, { icon: m.dIcon, face: () => m.bell(28), ...e });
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
    now: () => opts.now ?? Date.parse('2026-12-05T10:00:00Z'),
    location: { pathname: '/p/t', protocol: 'https:', host: 'santa.kwant.si' },
    store: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) },
    card: async () => ({ santaCard: m.santaCard }),
  };
  const root = document.getElementById('app');
  root.replaceChildren();
  const app = new App(root, env, 't', opts.key, ...(opts.as ? [opts.as] : []));
  return { app, root, box, calls, store, $: (s) => root.querySelector(s), $$: (s) => [...root.querySelectorAll(s)], text: () => root.textContent.replace(/\s+/g, ' ') };
}
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.click();
  await flush();
};

// ---------- made_with ----------

test('made_with: text and an https link only; anything else is no strip', () => {
  const ok = m.madeWithFrom({ made_with: { text: '  Set up by a kwant bot\n from   one message ', url: 'https://kwant.si' } });
  assert.deepEqual(ok, { text: 'Set up by a kwant bot from one message', url: 'https://kwant.si/' });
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

test('made_with: the strip (D6) links out with ref=santa and shows the text as text; without it, the old plain footer', () => {
  const s = m.madeStrip({ text: '<b>Set</b> up by a kwant bot', url: 'https://kwant.si/' });
  const a = s.querySelector('a');
  assert.equal(s.hasAttribute('data-made-with'), true);
  assert.equal(a.getAttribute('href'), 'https://kwant.si/?ref=santa');
  assert.equal(a.getAttribute('rel'), 'noopener noreferrer');
  assert.equal(a.getAttribute('target'), '_blank');
  assert.equal(s.querySelector('.mk-t b').textContent, '<b>Set</b> up by a kwant bot', 'never parsed as HTML');
  assert.match(a.textContent, /Get your own team of bots → kwant\.si/);
  assert.equal(s.querySelector('.mk-logo').getAttribute('aria-hidden'), 'true');
  assert.equal(m.madeStrip({ text: 'x', url: 'https://kwant.si/' }, 'Santa is a kwant bot').querySelector('.mk-t b').textContent, 'Santa is a kwant bot');
  const plain = m.madeStrip(undefined);
  assert.equal(plain.className, 'madewith');
  assert.equal(plain.hasAttribute('data-made-with'), false);
});

test('made_with: the end card (D8): Mira\'s copy, crew, get-your-own with ref=santa-end, start another on /santa', () => {
  const card = m.madeCard({ text: 'Set up by a kwant bot from one message', url: 'https://kwant.si/' });
  assert.equal(card.hasAttribute('data-made-card'), true);
  assert.equal(card.querySelector('h3').textContent, 'Santa set this up from one message');
  const links = [...card.querySelectorAll('a')];
  assert.deepEqual(links.map((a) => a.textContent), ['Get your own team of bots →', 'Start another Secret Santa']);
  assert.equal(links[0].getAttribute('href'), 'https://kwant.si/?ref=santa-end');
  assert.equal(links[1].getAttribute('href'), 'https://kwant.si/santa');
  assert.ok(links.every((a) => a.getAttribute('rel') === 'noopener noreferrer'));
  assert.equal(m.madeCard(undefined).className, 'madewith');
});

// ---------- the ready card ----------

const goodCard = {
  kind: 'santa_ready',
  code: 'k7m2q9',
  title: 'Office Santa',
  join_url: 'https://santa.kwant.si/p/k7m2q9',
  organizer_url: 'https://santa.kwant.si/p/k7m2q9#host=abcdefabcdefabcdef',
  reveal: true,
  reveal_at: '2026-12-18T18:00:00Z',
  keep_apart: [['Mia', 'Sam']],
  gift_on: '2026-12-18',
  budget: '€25',
  delete_on: '2026-12-25',
};

test('card: Lin\'s santa_ready shape is read as given; bad links, other kinds and guest messages carry none', () => {
  assert.deepEqual(m.cardFrom({ ...goodCard, qr: goodCard.join_url }), goodCard);
  const { organizer_url, budget, delete_on, ...noOrg } = goodCard;
  assert.deepEqual(m.cardFrom(noOrg), noOrg, 'no organizer_url, budget or delete_on: left out');
  assert.equal(m.cardFrom({ ...goodCard, kind: 'other' }), undefined);
  assert.equal(m.cardFrom({ ...goodCard, join_url: 'http://santa.kwant.si/p/k7m2q9' }), undefined, 'http only as a /p/ path on this host');
  assert.equal(m.cardFrom({ ...goodCard, join_url: 'javascript:alert(1)' }), undefined);
  assert.equal(m.cardFrom({ ...goodCard, join_url: '//evil.example/p/x' }), undefined);
  assert.equal(m.cardFrom({ ...goodCard, organizer_url: 'javascript:x' }).organizer_url, undefined);
  assert.equal(m.cardFrom({ ...goodCard, gift_on: 'soon', delete_on: 'later' }).gift_on, undefined);
  assert.equal(m.cardFrom({ ...goodCard, delete_on: 'later' }).delete_on, undefined);
  assert.equal(m.cardFrom({ ...goodCard, reveal: false }).reveal, false);
  assert.equal(m.cardFrom({ ...goodCard, reveal: false }).reveal_at, undefined, 'no reveal time without a reveal');
  assert.equal(m.cardFrom({ ...goodCard, reveal_at: 'tonight' }).reveal_at, undefined);
  assert.deepEqual(m.cardFrom({ ...goodCard, keep_apart: [['Mia'], ['A', ' '], ['A', 'B'], 'x'] }).keep_apart, [['A', 'B']]);
  assert.deepEqual(m.cardFrom({ ...goodCard, keep_apart: undefined }).keep_apart, []);
  const env = new DeskBox('desk-santa', { code: 't' }).env();
  const v = m.deskFrom(env).view;
  assert.equal(v.make, true, 'make: "santa"');
  assert.equal(v.messages.filter((x) => x.card).length, 1);
  assert.equal(v.messages.find((x) => x.card).from, 'bot');
  env.view.messages[0].card = goodCard; // a guest's message never carries one
  assert.equal(m.deskFrom(env).view.messages[0].card, undefined);
});

const memStore = (init = []) => {
  const s = new Map(init);
  return { map: s, getItem: (k) => s.get(k) ?? null, setItem: (k, v) => s.set(k, v) };
};

test('card: organizer link first and masked; the key is never in the page; copy and open use the real link', async () => {
  const copied = [];
  const opened = [];
  const store = memStore();
  const nav = { clipboard: { writeText: async (t) => copied.push(t) } };
  const el = santaCard(goodCard, { nav, store, open: (u) => opened.push(u) });
  document.body.append(el);
  await flush();
  const key = 'abcdefabcdefabcdef';
  assert.equal(el.outerHTML.includes(key), false, 'no key in text or attributes');
  const mask = el.querySelector('.sc-key');
  assert.equal(mask.textContent, `santa.kwant.si/p/k7m2q9#host=${'•'.repeat(12)}`);
  assert.equal(mask.getAttribute('aria-label'), 'Organizer link, private');
  const kids = [...el.children].map((x) => x.className || x.tagName);
  assert.ok(kids.indexOf('sc-org') < kids.indexOf('sc-qr'), 'organizer step before the invite');
  const btn = (t) => [...el.querySelectorAll('button,a')].find((b) => b.textContent === t);
  await click(btn('Copy link'));
  assert.deepEqual(copied, [goodCard.organizer_url]);
  assert.equal(el.querySelector('[role="status"]').textContent, 'Copied');
  await click(btn('Open page'));
  assert.deepEqual(opened, [goodCard.organizer_url]);
  // I've saved it: folds this Santa's step on this phone and keeps focus on Open.
  const box = el.querySelector('.sc-cbx');
  assert.equal(box.closest('label').textContent, "I've saved it");
  box.checked = true;
  box.dispatchEvent(new Event('change'));
  assert.equal(store.map.get('kw-santa-saved:k7m2q9'), '1');
  assert.match(el.querySelector('.sc-fold').textContent, /Organizer link saved/);
  assert.equal(el.querySelector('.sc-key'), null);
  assert.equal(document.activeElement.getAttribute('aria-label'), 'Open your organizer page');
  await click(document.activeElement);
  assert.equal(opened.length, 2);
  el.remove();
  const again = santaCard(goodCard, { nav, store });
  assert.ok(again.querySelector('.sc-fold'), 'folded next time for this code');
  assert.ok(santaCard({ ...goodCard, code: 'other1' }, { nav, store }).querySelector('.sc-key'), 'another Santa is not folded');
});

test('card: facts as pills, QR drawn here, Copy invite, Share, Join yourself, the delete-on note; no organizer step for others', async () => {
  const copied = [];
  const shared = [];
  const nav = { clipboard: { writeText: async (t) => copied.push(t) }, share: async (d) => shared.push(d) };
  const el = santaCard(goodCard, { nav, store: memStore() });
  document.body.append(el);
  await flush();
  assert.match(el.getAttribute('aria-label'), /Your Secret Santa is ready: Office Santa/);
  const qr = el.querySelector('.sc-qr');
  assert.equal(qr.getAttribute('role'), 'img');
  assert.equal(qr.getAttribute('aria-label'), 'QR code to join Office Santa');
  assert.ok(qr.querySelector('svg path').getAttribute('d').length > 100, 'the QR is drawn in the page');
  const pills = [...el.querySelectorAll('.sc-f li')].map((x) => x.textContent);
  assert.equal(pills[0], '€25 each');
  assert.match(pills[1], /Dec 18/);
  assert.match(pills[2], /^Reveal /);
  assert.equal(pills[3], 'Mia & Sam apart');
  assert.equal(el.querySelector('.sc-url').firstChild.textContent, 'santa.kwant.si/p/k7m2q9');
  const btn = (t) => [...el.querySelectorAll('button,a')].find((b) => b.textContent === t);
  await click(btn('Share'));
  assert.equal(shared[0].url, goodCard.join_url);
  await click(btn('Copy invite'));
  assert.deepEqual(copied, [goodCard.join_url]);
  const join = btn('Join yourself');
  assert.equal(join.getAttribute('href'), goodCard.join_url);
  assert.equal(join.getAttribute('rel'), 'noopener noreferrer');
  assert.match(el.querySelector('.keep').textContent, /^Deleted on .*Dec 25.*\.$/);
  assert.equal(santaCard({ ...goodCard, delete_on: undefined }, { nav }).querySelector('.keep'), null);
  assert.deepEqual([...santaCard({ ...goodCard, reveal: false, reveal_at: undefined, keep_apart: [] }, { nav }).querySelectorAll('.sc-f li')].map((x) => x.textContent).slice(2), ['No reveal']);
  el.remove();

  const { organizer_url, ...theirs } = goodCard;
  const other = santaCard({ ...theirs, title: '<img src=x onerror=alert(1)>' }, { nav: {} });
  assert.equal(other.querySelector('.sc-org'), null, 'no organizer link in anyone else\'s copy');
  assert.equal(other.querySelector('img'), null, 'the title is text');
  await click([...other.querySelectorAll('button')].find((b) => b.textContent === 'Copy invite'));
  assert.equal(other.querySelector('[role="status"]').textContent, "Copy didn't work in this browser.");
});

test('desk: the card sits under Santa\'s message, with the strip; Santa\'s face; without made_with the plain footer', async () => {
  const t = harness(DeskBox, 'desk-santa', m.DeskApp);
  await t.app.start(null);
  await flush();
  assert.ok(t.$('.gmc [data-santa-card] .sc-org'), 'card with the organizer link');
  assert.equal(t.root.innerHTML.includes('fake-host-key'), false, 'the key never reaches the page');
  assert.ok(t.$('[data-made-with]'), 'made_with strip shown in the chat');
  assert.equal(t.$('[data-made-with] .mk-t b').textContent, 'Santa is a kwant bot');
  const u = harness(DeskBox, 'desk-santa-noorg', m.DeskApp);
  await u.app.start(null);
  await flush();
  assert.ok(u.$('[data-santa-card]'));
  assert.equal(u.$('.sc-org'), null);
  assert.equal(u.$('[data-made-with]'), null);
});

test('desk: in a make desk a starter fills the composer and sends nothing', async () => {
  const t = harness(DeskBox, 'desk-santa-greet', m.DeskApp);
  await t.app.start(null);
  await flush();
  const before = t.calls.length;
  const chip = [...t.$$('button')].find((b) => b.textContent.startsWith('Office party'));
  assert.ok(chip, 'starter shown');
  await click(chip);
  assert.equal(t.$('#d-say').value, 'Office party, 8 people, €25, gifts on Dec 18');
  assert.equal(t.calls.slice(before).filter((c) => c.body?.name === 'say' || /say/.test(c.path)).length, 0, 'not sent');
  assert.equal(document.activeElement, t.$('#d-say'));
  assert.match(t.text(), /I'm Santa, a kwant bot\. Tell me about your group in one message: how many people, the budget and the gift day\. I'll do the rest\./, 'the page\'s own hello is Santa\'s');
  assert.doesNotMatch(t.text(), /the stay/);
});

test('desk: ?say= waits in the composer once, at most 1,000 characters, is wiped from the URL and never sent', async () => {
  const long = 'Family Santa, 6 people. ' + 'x'.repeat(1200);
  dom.reconfigure({ url: `http://localhost/p/t?say=${encodeURIComponent(long)}&a=1` });
  const had = { location: g.location, history: g.history };
  Object.defineProperty(g, 'location', { value: dom.window.location, configurable: true, writable: true });
  Object.defineProperty(g, 'history', { value: dom.window.history, configurable: true, writable: true });
  try {
    const t = harness(DeskBox, 'desk-santa-greet', m.DeskApp);
    await t.app.start(null);
    await flush();
    assert.equal(dom.window.location.href, 'http://localhost/p/t?a=1', 'stripped, the rest kept');
    const v = t.$('#d-say').value;
    assert.equal([...v].length, 1000);
    assert.ok(v.startsWith('Family Santa, 6 people.'));
    assert.equal(t.calls.filter((c) => c.body?.text !== undefined).length, 0, 'never auto-sent');
    const t2 = harness(DeskBox, 'desk-santa-greet', m.DeskApp);
    await t2.app.start(null);
    await flush();
    assert.equal(t2.$('#d-say').value, '', 'only once');
  } finally {
    Object.defineProperty(g, 'location', { value: had.location, configurable: true, writable: true });
    Object.defineProperty(g, 'history', { value: had.history, configurable: true, writable: true });
    dom.reconfigure({ url: 'http://localhost/p/t' });
  }
});

const HOTEL = /stay|check-out|check-in|Wi-Fi|parking|extra night|house guide|late/i;
const typeIn = async (el, v) => {
  assert.ok(el, 'element to type in');
  el.value = v;
  el.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await flush();
};
const joinAs = async (t, name) => {
  await typeIn(t.$('#d-name'), name);
  t.$('form').dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await flush();
};

test('M1: a make desk\'s join screen has no hotel copy: Mira\'s D1 lines, no PIN, no "I\'ve joined before"', async () => {
  const t = harness(DeskBox, 'desk-santa-join', m.DeskApp);
  await t.app.start(null);
  await flush();
  const txt = t.text();
  assert.doesNotMatch(txt, HOTEL, 'no hotel words on the Santa desk');
  assert.match(txt, /Santa and kwant can read this chat\./);
  assert.match(txt, /A kwant bot that makes your Secret Santa/);
  assert.equal(t.$('.say').textContent, "Tell me about your group in one message. I'll make it and give you one QR code for everyone.");
  assert.equal(t.$('#name-why').textContent, 'your group sees it');
  assert.deepEqual(t.$$('.ginfo').map((p) => p.textContent), [
    'Santa is a bot. To reply it sends your messages to an AI model. No email, no account.',
    "Santa only makes Secret Santas. It can't see or share anyone's match, not even yours.",
  ]);
  assert.equal(t.$('#d-pin'), null, 'no PIN on a make desk');
  assert.equal(t.$('[data-to-rejoin]'), null, 'no name-only rejoin on a make desk');
  assert.ok(t.$('[data-made-with]'), 'the strip');
});

test('M1: an ordinary desk keeps its own join copy and rejoin link', async () => {
  const t = harness(DeskBox, 'desk-join', m.DeskApp);
  await t.app.start(null);
  await flush();
  assert.match(t.$('.say').textContent, /Ask me anything about your stay/);
  assert.equal(t.$$('.ginfo').length, 2);
  assert.ok(t.$('[data-to-rejoin]'));
});

test('B1: the desk shows the name the join returns ("Ana 2"), not the one typed', async () => {
  const t = harness(DeskBox, 'desk-santa-join-taken', m.DeskApp);
  await t.app.start(null);
  await flush();
  await joinAs(t, 'Ana');
  const join = t.calls.find((c) => /join/.test(c.path));
  assert.equal(join.body.pin, undefined, 'no PIN sent');
  assert.match(t.text(), /Hi Ana 2! I'm Santa, a kwant bot\./);
  assert.doesNotMatch(t.text(), HOTEL);
});

test('B1: a 403 no_rejoin and a 429 each show their sentence, never the code', async () => {
  const a = harness(DeskBox, 'desk-santa-join-norejoin', m.DeskApp);
  await a.app.start(null);
  await flush();
  await joinAs(a, 'Ana');
  assert.equal(a.$('[data-problem]').textContent, 'This chat opens only on the phone that started it.Join with a new name to start another.');
  assert.doesNotMatch(a.text(), /no_rejoin|403/);
  const b = harness(DeskBox, 'desk-santa-join-slow', m.DeskApp);
  await b.app.start(null);
  await flush();
  await joinAs(b, 'Ana');
  assert.equal(b.$('[data-problem]').textContent, 'Too many tries just now.Wait a minute, then try again.');
  assert.doesNotMatch(b.text(), /slow_down|429/);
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

test('M2: with made_with the friends\' keep line names the page\'s host, never the organizer\'s computer', async () => {
  const t = harness(SantaBox, 'santa-v2-join', m.SantaApp);
  await t.app.start(null);
  await flush();
  assert.match(t.$('[data-keep]').textContent, /^Kept on santa\.kwant\.si until .+, then deleted\.$/);
  assert.doesNotMatch(t.text(), /computer/);
  const u = harness(SantaBox, 'santa-v2-join-plain', m.SantaApp);
  await u.app.start(null);
  await flush();
  assert.match(u.$('[data-keep]').textContent, /^Kept on \S+ computer until /, 'a private box still says whose computer');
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
  assert.deepEqual(t.calls.find((c) => c.path === 'host/signin'), { path: 'host/signin', body: { key: HOST_KEY } });
  assert.deepEqual(t.calls.find((c) => c.path === 'info'), { path: 'info', body: undefined }, 'made_with from the public info, no key sent');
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
  assert.deepEqual(t.calls.find((c) => c.path === 'host/signin'), { path: 'host/signin', body: { token: HOST_KEY } });
  assert.deepEqual(t.calls.find((c) => c.path === 'info'), { path: 'info', body: undefined }, 'made_with from the public info, no key sent');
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

// ---------- live box fixes (Ada, Dec 1, santa.kwant.si) ----------

test('live 1: a desk-made Santa (retention 0 days after keep_until) has no "0 days after" bracket; a usual one keeps its count', async () => {
  const t = harness(SantaBox, 'santa-v2-join-keep', m.SantaApp);
  await t.app.start(null);
  await flush();
  const line = t.$('[data-keep]').textContent;
  assert.match(line, /^Kept on santa\.kwant\.si until [^()]+, then deleted\.$/);
  assert.doesNotMatch(line, /0 days|computer/);
  const u = harness(SantaBox, 'santa-v2-join', m.SantaApp);
  await u.app.start(null);
  await flush();
  assert.match(u.$('[data-keep]').textContent, /\(7 days after the (reveal|gift day)\), then deleted\.$/);
});

test('live 4: the tab title is the desk\'s, the Santa\'s and the organizer\'s own, never "Join the quiz"', async () => {
  document.title = 'Join the quiz';
  const d = harness(DeskBox, 'desk-santa', m.DeskApp);
  await d.app.start(null);
  await flush();
  assert.equal(document.title, 'Secret Santa');
  document.title = 'Join the quiz';
  const s = harness(SantaBox, 'santa-v2-join', m.SantaApp);
  await s.app.start(null);
  await flush();
  assert.equal(document.title, 'Office Secret Santa');
  document.title = 'Join the quiz';
  const o = harness(SantaHostBox, 'santahost-office', m.SantaHost, { key: HOST_KEY });
  await o.app.start(null);
  await flush();
  assert.equal(document.title, 'Organizer · Office Secret Santa');
});

test('live 2: with the reveal off the organizer page says "No reveal" and offers no way to turn it on', async () => {
  const t = harness(SantaHostBox, 'santahost-noreveal', m.SantaHost, { key: HOST_KEY });
  await t.app.start(null);
  await flush();
  assert.match(t.$('.sh-head .sh-hint').textContent, /No reveal$/);
  const o = harness(SantaHostBox, 'santahost-office', m.SantaHost, { key: HOST_KEY });
  await o.app.start(null);
  await flush();
  assert.doesNotMatch(o.$('.sh-head .sh-hint').textContent, /No reveal/);
});

test('live 3: "End this Secret Santa" asks first, Keep it going backs out, End it posts host/end and shows the ended card', async () => {
  const t = harness(SantaHostBox, 'santahost-office', m.SantaHost, { key: HOST_KEY });
  await t.app.start(null);
  await flush();
  await click(t.$('[data-k="end"]'));
  assert.equal(t.calls.filter((c) => c.path === 'host/end').length, 0, 'nothing ends before the confirm');
  assert.match(t.text(), /End this Secret Santa\?\s*Nobody can join, draw or open a match after this, and you can't undo it\./);
  assert.equal(document.activeElement, t.$('[data-k="end-no"]'), 'focus on the safe choice');
  await click(t.$('[data-k="end-no"]'));
  assert.ok(t.$('[data-k="end"]'));
  assert.equal(t.calls.filter((c) => c.path === 'host/end').length, 0);
  await click(t.$('[data-k="end"]'));
  await click(t.$('[data-k="end-yes"]'));
  assert.deepEqual(t.box.actions.at(-1), ['end']);
  assert.match(t.text(), /This Secret Santa has ended/);
  assert.equal(t.$('[data-k="end"]'), null, 'no End once ended');
  assert.equal(t.$('[data-k="draw"]'), null);
  const d = harness(SantaHostBox, 'santahost-drawn', m.SantaHost, { key: HOST_KEY });
  await d.app.start(null);
  await flush();
  assert.ok(d.$('[data-k="end"]'), 'End is there after the draw too');
});

// ---------- santa-desk-come-back (Rigel's should-fix items from #1527/#1528 QA) ----------

const ORG = 'https://santa.kwant.si/p/santahost-office#host=fake-host-key-0123456789abcdef';
/** The seat lapses (401 signed_out): the box no longer knows this phone, and the next state call finds out. */
const lapse = async (t) => {
  t.box.seat = null;
  t.app.wake();
  await flush();
};

test('come back 1: a make desk whose sign-in lapses (401) lands on its join screen, never the hotel "Welcome back"', async () => {
  const t = harness(DeskBox, 'desk-santa', m.DeskApp);
  await t.app.start(null);
  await flush();
  assert.equal(t.app.screenNow(), 'chat');
  await lapse(t);
  assert.equal(t.app.screenNow(), 'join');
  assert.equal(t.$('[data-screen]').getAttribute('data-screen'), 'join');
  assert.doesNotMatch(t.text(), /Welcome back|Open my chat|on any phone/);
  assert.equal(t.$('[data-to-rejoin]'), null);
  assert.equal(t.$('[data-rejoin]'), null);
  assert.ok(t.$('#d-name'), 'name field of the join screen');
  assert.equal(t.calls.filter((c) => /rejoin/.test(c.path)).length, 0, 'never asks the box to rejoin (it would be 403 no_rejoin)');
  t.app.stop();
});

test('come back 1: a hotel desk whose sign-in lapses (401) still opens "Welcome back" as before', async () => {
  const t = harness(DeskBox, 'desk-first', m.DeskApp);
  await t.app.start(null);
  await flush();
  assert.equal(t.app.screenNow(), 'chat');
  await lapse(t);
  assert.equal(t.app.screenNow(), 'rejoin');
  assert.match(t.text(), /Welcome back/);
  assert.ok(t.$('[data-rejoin]'));
  t.app.stop();
});

test('come back 2: the organizer step keeps {code, organizer_url, delete_on} on this phone only; nothing is sent', async () => {
  const t = harness(DeskBox, 'desk-santa', m.DeskApp);
  await t.app.start(null);
  await flush();
  assert.deepEqual(JSON.parse(t.store.get('kw-santa-org:t')), { code: 'santahost-office', organizer_url: ORG, delete_on: '2026-12-25' });
  assert.equal(JSON.stringify(t.calls).includes('fake-host-key'), false, 'the key never goes to the box');
  t.app.stop();
});

test('come back 2: after a lapse the join screen shows one quiet line to the organizer page; the key only in its href', async () => {
  const t = harness(DeskBox, 'desk-santa', m.DeskApp);
  await t.app.start(null);
  await flush();
  // "I've saved it" folds the step; the kept link stays (it is only a fallback).
  const box = t.$('.sc-cbx');
  box.checked = true;
  box.dispatchEvent(new dom.window.Event('change'));
  await flush();
  assert.ok(t.store.get('kw-santa-org:t'));
  await lapse(t);
  const line = t.$('[data-org-back]');
  assert.ok(line, 'the line on the join screen');
  assert.equal(line.textContent, 'Running this Secret Santa? Open your organizer page');
  const a = line.querySelector('a');
  assert.equal(a.getAttribute('href'), ORG);
  a.removeAttribute('href');
  assert.equal(t.root.innerHTML.includes('fake-host-key'), false, 'the key is nowhere else in the page');
  t.app.stop();
});

test('come back 2: a new visit on the same phone shows the line; another phone (no card kept) never does', async () => {
  const kept = [['kw-santa-org:t', JSON.stringify({ code: 'santahost-office', organizer_url: ORG, delete_on: '2026-12-25' })]];
  const t = harness(DeskBox, 'desk-santa-join', m.DeskApp, { store: kept });
  await t.app.start(null);
  await flush();
  assert.ok(t.$('[data-org-back] a'));
  const other = harness(DeskBox, 'desk-santa-join', m.DeskApp);
  await other.app.start(null);
  await flush();
  assert.equal(other.$('[data-org-back]'), null, 'nothing kept, no line');
  // A guest whose card has no organizer link (anyone but the maker) keeps nothing.
  const guest = harness(DeskBox, 'desk-santa-noorg', m.DeskApp);
  await guest.app.start(null);
  await flush();
  assert.equal(guest.store.size, 0);
  await lapse(guest);
  assert.equal(guest.$('[data-org-back]'), null);
  // A hotel desk never shows it, even with an entry under its code.
  const hotel = harness(DeskBox, 'desk-join', m.DeskApp, { store: kept });
  await hotel.app.start(null);
  await flush();
  assert.equal(hotel.$('[data-org-back]'), null);
  for (const x of [t, other, guest, hotel]) x.app.stop();
});

test('come back 2: the line shows through the delete day and is dropped the day after (fake clock)', async () => {
  const kept = () => [['kw-santa-org:t', JSON.stringify({ code: 'santahost-office', organizer_url: ORG, delete_on: '2026-12-25' })]];
  const last = harness(DeskBox, 'desk-santa-join', m.DeskApp, { store: kept(), now: new Date(2026, 11, 25, 23, 0).getTime() });
  await last.app.start(null);
  await flush();
  assert.ok(last.$('[data-org-back]'), 'still there on the delete day');
  const after = harness(DeskBox, 'desk-santa-join', m.DeskApp, { store: kept(), now: new Date(2026, 11, 26, 0, 30).getTime() });
  await after.app.start(null);
  await flush();
  assert.equal(after.$('[data-org-back]'), null);
  assert.equal(after.store.has('kw-santa-org:t'), false, 'the expired entry is dropped');
  for (const x of [last, after]) x.app.stop();
});

test('come back 2: a kept entry that isn\'t an organizer link (or is junk) is dropped and never drawn', async () => {
  for (const bad of [
    'not json',
    JSON.stringify({ code: 'x', organizer_url: 'javascript:alert(1)#host=k', delete_on: '2026-12-25' }),
    JSON.stringify({ code: 'x', organizer_url: 'https://santa.kwant.si/p/x', delete_on: '2026-12-25' }),
    JSON.stringify({ code: 'x', organizer_url: 'https://u:p@santa.kwant.si/p/x#host=k', delete_on: '2026-12-25' }),
    JSON.stringify({ code: 'x', organizer_url: ORG, delete_on: 'soon' }),
  ]) {
    const t = harness(DeskBox, 'desk-santa-join', m.DeskApp, { store: [['kw-santa-org:t', bad]] });
    await t.app.start(null);
    await flush();
    assert.equal(t.$('[data-org-back]'), null, bad);
    assert.equal(t.store.has('kw-santa-org:t'), false, bad);
    t.app.stop();
  }
});

test('come back 3: a make desk keeps "1 day" (singular) and never says "0 days"; hotel desks unchanged', async () => {
  const one = harness(DeskBox, 'desk-santa-1day', m.DeskApp);
  await one.app.start(null);
  await flush();
  assert.equal(one.$('[data-keep]').textContent, 'Santa and kwant can read this chat. Messages are deleted 1 day after your last one.');
  const zero = harness(DeskBox, 'desk-santa-0day', m.DeskApp);
  await zero.app.start(null);
  await flush();
  assert.equal(zero.$('[data-keep]').textContent, 'Santa and kwant can read this chat. Messages are deleted after your last one.');
  assert.doesNotMatch(zero.text(), /0 days/);
  const hotel = harness(DeskBox, 'desk-join', m.DeskApp);
  await hotel.app.start(null);
  await flush();
  assert.match(hotel.$('[data-keep]').textContent, /Messages are deleted 7 days after your last one\./);
  for (const x of [one, zero, hotel]) x.app.stop();
});
