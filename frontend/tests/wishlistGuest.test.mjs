// F4 red proof (kwant Life spec §11 row F4): the wishlist guest and owner pages on Lin's S11 kit, against the fake box
// in guest/fake/wishlist.mjs. The owner's page never shows a claimer and does not change when guests claim or unclaim
// (Rigel's s11/qa.md rule), and without a socket it polls with `seen` only, never a full download every 2 s. A guest
// can undo only their own claim. Only an https address becomes a link, with rel="noopener noreferrer nofollow".
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';
import { WishBox, HOST_KEY } from '../guest/fake/wishlist.mjs';

const dom = new JSDOM('<!doctype html><html><body><div id="app"></div></body></html>', { url: 'http://localhost/p/wish-demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SVGElement', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
if (!g.CSS) g.CSS = { escape: (s) => String(s).replace(/[^A-Za-z0-9_-]/g, (c) => `\\${c}`) };

const m = await loadBundled(`
  export { wishFrom, wishHostFrom, linkFrom } from './guest/src/wishlist/view';
  export { Claims, newToken } from './guest/src/wishlist/claims';
  export { WishlistApp } from './guest/src/wishlist/app';
  export { WishlistHost, POLL_HOST_MS } from './guest/src/wishlist/host';
  export { POLL_MS } from './guest/src/api';
`);

const settle = () => new Promise((r) => setTimeout(r, 0));
const flush = async () => {
  for (let i = 0; i < 10; i++) await settle();
};
let seed = 1;
const random = (b) => {
  for (let i = 0; i < b.length; i++) b[i] = (seed = (seed * 1103515245 + 12345) & 0x7fffffff) & 0xff;
  return b;
};
const memStore = () => {
  const s = new Map();
  return { getItem: (k) => s.get(k) ?? null, setItem: (k, v) => s.set(k, String(v)), removeItem: (k) => s.delete(k), map: s };
};

/** Timers the test runs by hand: the pages' polls never fire on their own. */
function clock() {
  const timers = new Map();
  let n = 0;
  return {
    setTimeout: (f, ms) => (timers.set(++n, { f, ms }), n),
    clearTimeout: (id) => timers.delete(id),
    timers,
    async fire() {
      const due = [...timers.entries()];
      timers.clear();
      for (const [, t] of due) await t.f();
      await flush();
      return due.map(([, t]) => t.ms);
    },
  };
}

const envFor = (client, c, extra = {}) => ({ fetch: client.fetch, WebSocket: undefined, setTimeout: c.setTimeout, clearTimeout: c.clearTimeout, location: { pathname: '/p/wish-demo', protocol: 'http:', host: 'localhost' }, ...extra });

async function guestPage(box, store = memStore()) {
  const root = document.createElement('div');
  document.body.append(root);
  const client = box.client();
  const c = clock();
  const app = new m.WishlistApp(root, envFor(client, c, { store, random }), box.code);
  await app.start();
  await flush();
  return { root, client, c, app, store };
}

async function hostPage(box) {
  const root = document.createElement('div');
  document.body.append(root);
  const client = box.client();
  const c = clock();
  const app = new m.WishlistHost(root, envFor(client, c), box.code, HOST_KEY);
  await app.start();
  await flush();
  return { root, client, c, app };
}

const row = (root, id) => root.querySelector(`[data-item="${id}"]`);
const click = async (el) => {
  assert.ok(el, 'the button is there');
  el.click();
  await flush();
};
const claim = async (p, id, note) => {
  await click(row(p.root, id).querySelector(`[data-k="claim-${id}"]`));
  if (note) {
    const i = p.root.querySelector('[data-k="note"]');
    i.value = note;
    i.dispatchEvent(new window.Event('input'));
  }
  await click(p.root.querySelector('[data-k="claim-yes"]'));
};

// ---------- the owner's page never shows a claimer, and claims never change it ----------

test('host: the page never shows a claimer, a claim, a guest note or a per-guest count', async () => {
  const box = new WishBox();
  const host = await hostPage(box);
  const anna = await guestPage(box);
  await claim(anna, 'grinder', 'Anna, we are 3 chipping in');
  await host.c.fire();
  const text = host.root.textContent;
  assert.match(text, /Hand coffee grinder/);
  for (const leak of [/Anna/, /chipping/, /claimed by/i, /\d+ (gifts? |wishes )?(are |is )?claimed/i, /Someone's got this/, /You're getting/, /Taken\b/, /\bp1\b/, /claims? left/i]) assert.doesNotMatch(text, leak, `owner page shows ${leak}`);
  assert.equal(host.root.querySelectorAll('[data-k^="undo-"], [data-k^="reset-"]').length, 0);
});

test('host: a guest claiming and unclaiming changes nothing on the owner page (no count, version, timing or animation)', async () => {
  const box = new WishBox();
  const anna = await guestPage(box);
  const ben = await guestPage(box);
  const host = await hostPage(box);
  const before = host.root.innerHTML;
  const polls = host.client.seen.length;
  await claim(anna, 'grinder');
  const ms1 = await host.c.fire();
  await claim(ben, 'kindle', 'from the climbing club');
  await click(row(anna.root, 'grinder').querySelector('[data-k="undo-grinder"]'));
  const ms2 = await host.c.fire();
  assert.equal(host.root.innerHTML, before, 'the owner page is byte-for-byte the same');
  // The poll waits the same whatever guests do, and every answer was 204 (no view).
  assert.deepEqual([...ms1, ...ms2], [m.POLL_HOST_MS, m.POLL_HOST_MS]);
  assert.ok(m.POLL_HOST_MS >= 10_000);
  assert.equal(host.client.seen.length - polls, 2);
  // And the page has no live region that a claim could tick: it only speaks after the owner's own actions.
  assert.equal(host.root.querySelector('[role="status"]')?.textContent ?? '', '');
});

test('host: without a socket the page asks host/state with its seen tag alone, never since and never the full state', async () => {
  const box = new WishBox();
  const host = await hostPage(box);
  await host.c.fire();
  await host.c.fire();
  const polls = host.client.seen.filter((s) => s.startsWith('GET host/state'));
  assert.ok(polls.length >= 2, polls.join('\n'));
  for (const p of polls) {
    assert.match(p, /^GET host\/state\?seen=[0-9a-f]{16}$/, p);
    assert.doesNotMatch(p, /since=/);
  }
  assert.equal(host.app.api.version, undefined, 'the host never learns a version');
});

test('host: the owner sees "opened by" (guests join as they open, never at a claim)', async () => {
  const box = new WishBox();
  const host = await hostPage(box);
  assert.match(host.root.textContent, /Nobody has opened it yet/);
  const anna = await guestPage(box);
  assert.equal(box.players.length, 1, 'opening the page takes a seat, with no name');
  assert.deepEqual(box.log.find((l) => l.path === 'join').body, {});
  await host.c.fire();
  assert.match(host.root.textContent, /Opened by 1 friend(?!s)/);
  const seats = box.players.length;
  await claim(anna, 'grinder');
  assert.equal(box.players.length, seats, 'a claim takes no new seat');
});

test('host: with show_claimed_to_owner the owner sees taken or not, still never by whom', async () => {
  const box = new WishBox({ show: true });
  const anna = await guestPage(box);
  await claim(anna, 'grinder', 'Anna here');
  const host = await hostPage(box);
  assert.match(row(host.root, 'grinder').textContent, /Taken/);
  assert.match(row(host.root, 'kindle').textContent, /Not taken yet/);
  assert.doesNotMatch(host.root.textContent, /Anna/);
});

test('host: with show_claimed_to_owner off, no wish row carries a Taken or Not taken flag', async () => {
  const box = new WishBox();
  const anna = await guestPage(box);
  await claim(anna, 'grinder');
  const host = await hostPage(box);
  assert.equal(host.root.querySelectorAll('.wl-flag').length, 0);
  assert.doesNotMatch(host.root.textContent, /Not taken yet|Taken/);
});

test('host view: built only from what the owner may see; guest fields in a reply are never read', () => {
  const env = { pocket: { kit: 'wishlist' }, view: { kind: 'wishlist', title: 'T', owner_name: 'O', closed: false, guests: 2, show_claimed_to_owner: false, items: [{ id: 'a', title: 'A', claimed: true, status: 'claimed', guest_note: 'Anna', claimer: 'Anna', by: 'Anna' }], claims_left: 3, removed: [{ id: 'x', title: 'X', by: 'Anna' }] } };
  const v = m.wishHostFrom(env).view;
  assert.deepEqual(Object.keys(v.items[0]).sort(), ['id', 'link', 'note', 'price', 'title']);
  assert.equal(JSON.stringify(v).includes('Anna'), false);
  assert.equal(m.wishHostFrom(env).version, undefined);
});

// ---------- a guest can only undo their own claim ----------

test('guest: only this phone\'s own claim has an Undo; another guest\'s shows "Someone\'s got this" with no button', async () => {
  const box = new WishBox();
  const anna = await guestPage(box);
  const ben = await guestPage(box);
  await claim(anna, 'grinder');
  assert.match(row(anna.root, 'grinder').textContent, /You're getting this/);
  assert.ok(row(anna.root, 'grinder').querySelector('[data-k="undo-grinder"]'));
  await ben.c.fire();
  const r = row(ben.root, 'grinder');
  assert.match(r.textContent, /Someone's got this/);
  assert.equal(r.querySelectorAll('button').length, 0, 'no Undo, no claim button on someone else\'s claim');
  assert.doesNotMatch(ben.root.textContent, /You're getting this/);
});

test('guest: the box refuses another token (403 not_yours) and the page says so, keeping the claim', async () => {
  const box = new WishBox();
  const anna = await guestPage(box);
  await claim(anna, 'grinder');
  // Ben's phone was told (wrongly) that the grinder is his: its stored ids say so, its token does not match.
  const store = memStore();
  store.setItem(`kp-wish:${box.code}`, JSON.stringify({ t: 'ab'.repeat(16), ids: ['grinder'] }));
  const ben = await guestPage(box, store);
  const undo = row(ben.root, 'grinder').querySelector('[data-k="undo-grinder"]');
  await click(undo);
  assert.ok(box.claims.has('grinder'), 'Anna still has it');
  assert.match(ben.root.textContent, /Only the phone that claimed it can undo it/);
  assert.equal(JSON.parse(store.getItem(`kp-wish:${box.code}`)).ids.includes('grinder'), false, 'the wrong mark is dropped');
});

test('guest: a claim sends this phone\'s token; Undo frees it; the token and ids survive a reload', async () => {
  const box = new WishBox();
  const store = memStore();
  const a = await guestPage(box, store);
  await claim(a, 'kindle', 'we are 3 chipping in');
  const sent = box.log.find((l) => l.body?.name === 'claim').body.body;
  assert.match(sent.token, /^[0-9a-f]{32}$/);
  assert.equal(sent.note, 'we are 3 chipping in');
  const again = await guestPage(box, store);
  assert.match(row(again.root, 'kindle').textContent, /You're getting this/);
  await click(row(again.root, 'kindle').querySelector('[data-k="undo-kindle"]'));
  assert.equal(box.claims.has('kindle'), false);
  assert.ok(row(again.root, 'kindle').querySelector('[data-k="claim-kindle"]'));
});

test('guest: another guest\'s note shows as words; a taken claim is refused kindly', async () => {
  const box = new WishBox();
  const anna = await guestPage(box);
  const ben = await guestPage(box);
  await claim(anna, 'bonsai', '<img src=x onerror=alert(1)>');
  await claim(ben, 'bonsai');
  assert.match(ben.root.textContent, /Someone just claimed this one/);
  assert.match(row(ben.root, 'bonsai').textContent, /<img src=x onerror=alert\(1\)>/);
  assert.equal(ben.root.querySelector('img'), null);
});

// ---------- links ----------

test('links: only https becomes a link, with rel="noopener noreferrer nofollow"; anything else is plain words', async () => {
  for (const bad of ['http://shop.example.com/x', 'javascript:alert(1)', 'data:text/html,hi', 'ftp://x.example', '//evil.example', 'shop.example.com', 'https://user:pw@example.com/']) {
    const l = m.linkFrom(bad);
    assert.equal(l.href, null, bad);
    assert.equal(l.label, bad);
  }
  assert.deepEqual(m.linkFrom('https://www.example.org/kindle'), { href: 'https://www.example.org/kindle', label: 'example.org' });
  assert.equal(m.linkFrom(''), null);
  assert.equal(m.linkFrom(42), null);

  const box = new WishBox({ items: [{ id: 'a', title: 'Safe', url: 'https://shop.example.com/a' }, { id: 'b', title: 'Plain', url: 'http://shop.example.com/b' }, { id: 'c', title: 'Script', url: 'javascript:alert(1)' }] });
  for (const p of [await guestPage(box), await hostPage(box)]) {
    const links = [...p.root.querySelectorAll('a[href]')].filter((a) => a.getAttribute('href') !== 'https://kwant.si');
    assert.deepEqual(links.map((a) => a.getAttribute('href')), ['https://shop.example.com/a']);
    assert.equal(links[0].getAttribute('rel'), 'noopener noreferrer nofollow');
    assert.equal(links[0].getAttribute('target'), '_blank');
    assert.equal(row(p.root, 'b').querySelector('a'), null);
    assert.match(row(p.root, 'b').textContent, /http:\/\/shop\.example\.com\/b/);
    assert.equal(row(p.root, 'c').querySelector('a'), null);
  }
});

// ---------- the rest of the guest page ----------

test('guest view: junk is dropped, never shown', () => {
  const v = m.wishFrom({ pocket: { kit: 'wishlist' }, version: 4, view: { kind: 'wishlist', title: 7, owner_name: 'Oleks', closed: 'yes', items: [{ id: 'a', title: 'A', status: 'claimed', guest_note: 5 }, { id: 'b c', title: 'B' }, { title: 'no id' }, null, { id: 'd', title: '' }], removed: [{ id: 'x' }], claims_left: -1 } });
  assert.deepEqual(v.view.items.map((i) => i.id), ['a']);
  assert.equal(v.view.items[0].guest_note, '');
  assert.equal(v.view.closed, false);
  assert.equal(v.view.claims_left, null);
  assert.deepEqual(v.view.removed, []);
  assert.equal(v.version, 4);
  assert.equal(m.wishFrom({ view: { kind: 'santa' } }), undefined);
});

test('guest: the claim sheet is a labelled dialog; Escape closes it and focus goes back', async () => {
  const box = new WishBox();
  const p = await guestPage(box);
  const btn = row(p.root, 'grinder').querySelector('[data-k="claim-grinder"]');
  btn.focus();
  await click(btn);
  const d = p.root.querySelector('[role="dialog"]');
  assert.equal(d.getAttribute('aria-modal'), 'true');
  const label = d.getAttribute('aria-labelledby').split(' ').map((id) => p.root.querySelector(`#${id}`).textContent).join(' ');
  assert.equal(label, "You're getting Hand coffee grinder", 'the title exactly as the owner wrote it');
  assert.equal(d.querySelector('h2').textContent, 'Hand coffee grinder');
  assert.match(d.textContent, /Oleks won't see it's you/);
  assert.ok(p.root.querySelector('main').hasAttribute('inert'));
  d.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await flush();
  assert.equal(p.root.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement?.getAttribute('data-k'), 'claim-grinder');
});

test('guest: a refused join (409 full or not_open_yet) says so in the server\'s words, never "gone"', async () => {
  for (const r of [{ status: 409, error: 'full', message: "It's full." }, { status: 409, error: 'not_open_yet', message: "It isn't open yet." }, { status: 403, error: 'nope' }]) {
    const box = new WishBox();
    box.refuse = r;
    const p = await guestPage(box);
    const t = p.root.textContent;
    assert.match(t, /Can't open this wishlist right now/);
    if (r.message) assert.ok(t.includes(r.message));
    assert.doesNotMatch(t, /gone|deleted/i);
  }
});

test('guest: a closed list shows no claim buttons; the page opens with no name', async () => {
  const box = new WishBox();
  box.done = true;
  const p = await guestPage(box);
  assert.equal(p.root.querySelectorAll('[data-k^="claim-"]').length, 0);
  assert.match(p.root.textContent, /This wishlist has closed/);
});

test('claims: a fresh token is 32 lowercase hex; a broken store is ignored', () => {
  assert.match(m.newToken(random), /^[0-9a-f]{32}$/);
  const s = memStore();
  s.setItem('kp-wish:x', '{not json');
  const c = new m.Claims('x', s, random);
  assert.match(c.token, /^[0-9a-f]{32}$/);
  s.setItem('kp-wish:y', JSON.stringify({ t: 'NOT-HEX', ids: ['ok', 3, 'bad id'] }));
  const d = new m.Claims('y', s, random);
  assert.notEqual(d.token, 'NOT-HEX');
  assert.ok(d.mine('ok'));
  assert.equal(d.mine('bad id'), false);
});

// ---------- tokens and source ----------

test('tokens: wish.css light block matches Lantern light (look.json); no hex outside it', () => {
  const css = readFileSync(new URL('../guest/src/wishlist/wish.css', import.meta.url), 'utf8');
  const look = JSON.parse(readFileSync(new URL('../src/styles/look.json', import.meta.url), 'utf8'));
  const c = look.color.light;
  const x = look.extra.light;
  const start = css.indexOf('@media (prefers-color-scheme: light)');
  const end = css.indexOf('\n}\n', start);
  const block = css.slice(start, end);
  const vars = Object.fromEntries([...block.matchAll(/--([a-z0-9-]+):\s*([^;]+);/g)].map((v) => [v[1], v[2].trim()]));
  let checked = 0;
  for (const scale of ['zinc', 'sky'])
    for (const [step, hex] of Object.entries(look.ramps.light[scale])) {
      if (!vars[`${scale}-${step}`]) continue;
      assert.equal(vars[`${scale}-${step}`], hex, `${scale}-${step}`);
      checked++;
    }
  const want = { 'kw-hairline': c.hairline, 'kw-hairline-strong': x.hairlineStrong, 'kw-ok': c.ok, 'kw-warn': c.warn, 'kw-bad': c.bad, 'kw-info': c.accentInk };
  for (const s of ['Rail', 'Side', 'Main', 'Raised', 'Overlay']) want[`kw-surface-${s.toLowerCase()}`] = c[x[`surface${s}`]];
  const norm = (s) => s.replace(/\s+/g, '');
  for (const [k, v] of Object.entries(vars).filter(([k]) => k.startsWith('kw-'))) {
    assert.ok(k in want, `--${k} has a Lantern source`);
    assert.equal(norm(v), norm(want[k]), `--${k}`);
    checked++;
  }
  assert.ok(checked >= 27, `checked ${checked}`);
  assert.doesNotMatch(css.slice(0, start) + css.slice(end), /#[0-9a-fA-F]{3,8}\b/);
  assert.match(css, /prefers-reduced-motion: reduce[^}]*\.wl-sheet \{ animation: none; \}/);
});

test('source: the wishlist pages never write HTML or style attributes', () => {
  for (const f of ['app.ts', 'host.ts', 'view.ts', 'claims.ts', 'look.ts']) {
    const s = readFileSync(new URL(`../guest/src/wishlist/${f}`, import.meta.url), 'utf8');
    assert.doesNotMatch(s, /innerHTML|outerHTML|insertAdjacentHTML|setAttribute\(\s*['"]style/, f);
  }
});

test('css: the page root is .wsh, never guest.css .wl (Santa\'s wish list: margin 0 and grid would un-centre the page)', () => {
  for (const f of ['app.ts', 'host.ts']) assert.doesNotMatch(readFileSync(new URL(`../guest/src/wishlist/${f}`, import.meta.url), 'utf8'), /class: 'g wl\b/, f);
  assert.doesNotMatch(readFileSync(new URL('../guest/src/wishlist/wish.css', import.meta.url), 'utf8'), /\.wl[ ,{]/);
});

test('css: the guest item title is 16/22/600 and beats guest.css .g h2 (22/29/700) by specificity', () => {
  const css = readFileSync(new URL('../guest/src/wishlist/wish.css', import.meta.url), 'utf8');
  assert.match(css, /\n\.wsh \.wl-title \{ font-size: 16px; line-height: 22px; font-weight: 600;/);
  assert.doesNotMatch(css, /\n\.wl-title \{/, 'a bare .wl-title loses to .g h2 on the guest page');
});
