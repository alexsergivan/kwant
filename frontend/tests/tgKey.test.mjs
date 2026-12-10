// pocket-telegram relay frame (impl-lin.md "Relay change"): the seat without the third-party cookie. guest/src/tg/key.ts
// keeps join/rejoin/host-signin's `session` per pocket code and sends it as X-Pocket-Key (guest), Authorization: Bearer
// (host/*) and the socket subprotocol; never in a URL; dropped on signed_out. The browser half is guest/e2e/tg-apps.mjs.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const { keyed } = await loadBundled(`export { keyed } from './guest/src/tg/key';`);
const KEY = 'AbC_def-0123456789xyz';

function mem() {
  const m = new Map();
  return { m, getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), removeItem: (k) => m.delete(k) };
}
function box(answers) {
  const seen = [];
  const fetch = async (url, init = {}) => {
    seen.push({ url, headers: Object.fromEntries(new Headers(init.headers).entries()) });
    const a = answers(url) ?? { status: 200, body: {} };
    return new Response(a.body === undefined ? null : JSON.stringify(a.body), { status: a.status, headers: { 'Content-Type': 'application/json' } });
  };
  return { fetch, seen };
}

test('join stores session per code; guest calls carry X-Pocket-Key; never in the URL', async () => {
  const s = mem();
  const b = box((u) => (u.endsWith('/join') ? { status: 201, body: { session: KEY, me: {} } } : undefined));
  const k = keyed('k7xq2m', s, b.fetch);
  await k.fetch('/api/pocket/k7xq2m/state');
  assert.equal(b.seen[0].headers['x-pocket-key'], undefined, 'no key before join');
  const r = await k.fetch('/api/pocket/k7xq2m/join', { method: 'POST', body: '{}' });
  assert.equal((await r.json()).session, KEY, 'the app still reads its own body');
  assert.equal(s.getItem('kwnt-pocket-key:k7xq2m'), KEY);
  await k.fetch('/api/pocket/k7xq2m/action', { method: 'POST', headers: { 'Content-Type': 'application/json' } });
  assert.equal(b.seen[2].headers['x-pocket-key'], KEY);
  assert.equal(b.seen[2].headers['content-type'], 'application/json', 'own headers kept');
  assert.equal(b.seen[2].headers.authorization, undefined);
  for (const x of b.seen) assert.ok(!x.url.includes(KEY), 'key never in a URL');
  // other pockets, other origins: untouched
  await k.fetch('/api/pocket/other1/state');
  await k.fetch('https://evil.example/api/pocket/k7xq2m/state');
  await k.fetch('//evil.example/api/pocket/k7xq2m/state');
  for (const x of b.seen.slice(3)) assert.equal(x.headers['x-pocket-key'], undefined, x.url);
});

test('a reload (new wrapper, same storage) keeps the seat; host routes use Bearer from host/signin', async () => {
  const s = mem();
  s.setItem('kwnt-pocket-key:k7xq2m', KEY);
  const b = box((u) => (u.endsWith('/host/signin') ? { status: 200, body: { session: 'HostKey_0123456789' } } : undefined));
  const k = keyed('k7xq2m', s, b.fetch);
  await k.fetch('/api/pocket/k7xq2m/state?since=3');
  assert.equal(b.seen[0].headers['x-pocket-key'], KEY);
  await k.fetch('/api/pocket/k7xq2m/host/signin', { method: 'POST' });
  assert.equal(b.seen[1].headers.authorization, undefined);
  await k.fetch('/api/pocket/k7xq2m/host/reset-pin', { method: 'POST' });
  assert.equal(b.seen[2].headers.authorization, 'Bearer HostKey_0123456789');
  assert.equal(b.seen[2].headers['x-pocket-key'], undefined, 'host routes never get the guest key');
  assert.equal(s.getItem('kwnt-pocket-key:k7xq2m'), KEY, 'host signin leaves the guest key');
});

test('signed_out drops the key; other 401s and bad keys are not kept', async () => {
  const s = mem();
  s.setItem('kwnt-pocket-key:k7xq2m', KEY);
  let ans = { status: 401, body: { error: 'pin_wrong' } };
  const b = box(() => ans);
  const k = keyed('k7xq2m', s, b.fetch);
  await k.fetch('/api/pocket/k7xq2m/rejoin', { method: 'POST' });
  assert.equal(s.getItem('kwnt-pocket-key:k7xq2m'), KEY, 'a wrong PIN is not a sign-out');
  ans = { status: 401, body: { error: 'signed_out' } };
  await k.fetch('/api/pocket/k7xq2m/state');
  assert.equal(s.getItem('kwnt-pocket-key:k7xq2m'), null);
  ans = { status: 201, body: { session: 'bad key<script>' } };
  await k.fetch('/api/pocket/k7xq2m/join', { method: 'POST' });
  assert.equal(s.getItem('kwnt-pocket-key:k7xq2m'), null, 'not base64url: not stored');
  s.setItem('kwnt-pocket-key:k7xq2m', 'a b');
  await k.fetch('/api/pocket/k7xq2m/state');
  assert.equal(b.seen.at(-1).headers['x-pocket-key'], undefined, 'a tampered store is not sent');
});

test('the socket offers kwnt-pocket + kwnt-key.<key> only with a key; view=host uses the host key', () => {
  const s = mem();
  const made = [];
  class WS { constructor(url, p) { made.push({ url, p }); } }
  const k = keyed('k7xq2m', s, box(() => undefined).fetch, WS);
  new k.WebSocket('wss://pocket.example/api/pocket/k7xq2m/ws');
  assert.equal(made[0].p, undefined, 'no key: as before');
  s.setItem('kwnt-pocket-key:k7xq2m', KEY);
  s.setItem('kwnt-pocket-host:k7xq2m', 'HostKey_0123456789');
  new k.WebSocket('wss://pocket.example/api/pocket/k7xq2m/ws');
  new k.WebSocket('wss://pocket.example/api/pocket/k7xq2m/ws?view=host');
  new k.WebSocket('wss://pocket.example/api/pocket/zz/ws');
  assert.deepEqual(made[1].p, ['kwnt-pocket', `kwnt-key.${KEY}`]);
  assert.deepEqual(made[2].p, ['kwnt-pocket', 'kwnt-key.HostKey_0123456789']);
  assert.equal(made[3].p, undefined);
  for (const x of made) assert.ok(!x.url.includes(KEY));
});

test('Wall uploads (XHR) get the header; photos become blob URLs only with a key', async () => {
  const s = mem();
  const set = [];
  class X { open(m, u) { this.u = u; } setRequestHeader(k, v) { set.push([this.u, k, v]); } }
  const b = box(() => ({ status: 200, body: { img: 1 } }));
  const k = keyed('k7xq2m', s, b.fetch, undefined, X, () => 'blob:pocket/1');
  const img = {};
  k.img(img, '/api/pocket/k7xq2m/photo/p1');
  assert.equal(img.src, '/api/pocket/k7xq2m/photo/p1', 'no key: the plain src, no fetch');
  assert.equal(b.seen.length, 0);
  new k.XHR().open('POST', '/api/pocket/k7xq2m/photo');
  assert.equal(set.length, 0);
  s.setItem('kwnt-pocket-key:k7xq2m', KEY);
  new k.XHR().open('POST', '/api/pocket/k7xq2m/photo');
  assert.deepEqual(set, [['/api/pocket/k7xq2m/photo', 'X-Pocket-Key', KEY]]);
  const img2 = {};
  k.img(img2, '/api/pocket/k7xq2m/photo/p2');
  for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r, 0));
  assert.equal(img2.src, 'blob:pocket/1');
  assert.equal(b.seen[0].headers['x-pocket-key'], KEY);
});

test('storage refused (Chromium blocks a framed page\'s storage with its cookies): the key lives in memory for this visit', async () => {
  const refused = { getItem() { throw new Error('SecurityError'); }, setItem() { throw new Error('SecurityError'); }, removeItem() { throw new Error('SecurityError'); } };
  for (const store of [refused, null]) {
    const b = box((u) => (u.endsWith('/join') ? { status: 201, body: { session: KEY } } : undefined));
    const k = keyed('k7xq2m', store, b.fetch);
    await k.fetch('/api/pocket/k7xq2m/join', { method: 'POST' });
    await k.fetch('/api/pocket/k7xq2m/state');
    assert.equal(b.seen[1].headers['x-pocket-key'], KEY);
    const again = keyed('k7xq2m', store, b.fetch);
    await again.fetch('/api/pocket/k7xq2m/state');
    assert.equal(b.seen[2].headers['x-pocket-key'], undefined, 'a reload starts without it');
  }
});
