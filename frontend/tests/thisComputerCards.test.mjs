// this-computer-cards (0.12.10, after #2024): the Quiz, Front desk and booking desk cards say "this Mac" only when
// kwant runs on a Mac (the Mac app's own window on 127.0.0.1), and "this computer" on the Linux app, a Docker or
// Windows box, or any server opened in a browser. One helper, placeChip.thisComputer, built on placeOf.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://127.0.0.1:8799/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'HTMLTextAreaElement', 'HTMLInputElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { thisComputer } from './src/placeChip';
  export { validPocket, RESULTS_DELETE } from './src/components/results/Pocket';
  export { DeskCard, deskKeep } from './src/components/results/PocketDesk';
  export { bookingKeepLine } from './src/components/results/PocketDeskBooking';
  export { DESK_FIXTURES, BOOKING_FIXTURES } from './src/components/results/fixtures';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const realFetch = g.fetch;
const mounted = new Set();
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  delete g.window.__KWANT_APP__;
  g.fetch = realFetch;
});
const json = (b) => new Response(JSON.stringify(b), { status: 200, headers: { 'content-type': 'application/json' } });
async function deskCard(fixtures, name) {
  g.fetch = async () => json({ items: [] });
  const b = m.validPocket(structuredClone(fixtures[name].results.blocks[0]));
  assert.ok(b, `${name} validates`);
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(h(m.DeskCard, { block: b, ask: () => {}, openGuest: null }));
  await settle();
  const v = { host, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const PLACES = [
  ['the Mac app', 'mac', 'this Mac'],
  ['the Linux app', 'linux', 'this computer'],
  ['a browser (Docker, Windows, a server)', undefined, 'this computer'],
];
const at = (mark) => (mark ? (g.window.__KWANT_APP__ = mark) : delete g.window.__KWANT_APP__);

test('thisComputer: "this Mac" only in the Mac app on this computer', () => {
  const w = (host, app) => ({ location: { host }, __KWANT_APP__: app });
  assert.equal(m.thisComputer(w('127.0.0.1:8799', 'mac')), 'this Mac');
  assert.equal(m.thisComputer(w('localhost:8799', 'mac')), 'this Mac');
  assert.equal(m.thisComputer(w('127.0.0.1:8799', 'linux')), 'this computer');
  assert.equal(m.thisComputer(w('127.0.0.1:8799', undefined)), 'this computer');
  // The Mac app showing a server (kwant-test is Docker on Linux): that box is not a Mac.
  assert.equal(m.thisComputer(w('kwant.jumpin.games', 'mac')), 'this computer');
  assert.equal(m.thisComputer(undefined), 'this computer');
});

for (const [where, mark, word] of PLACES) {
  const other = word === 'this Mac' ? /this computer/i : /this Mac/i;
  test(`Quiz Delete it all, on ${where}: says "${word}"`, () => {
    at(mark);
    const text = m.RESULTS_DELETE.text({ ended: { deletes_on: 'Dec 20' } });
    assert.match(text, new RegExp(`deleted from ${word} now, not on Dec 20\\.`));
    assert.equal(m.RESULTS_DELETE.done(), `Deleted. Players' names and answers are gone from ${word}.`);
    assert.doesNotMatch(text + m.RESULTS_DELETE.done(), other);
  });

  test(`Front desk and booking keep lines, on ${where}: say "${word}"`, () => {
    at(mark);
    assert.match(m.deskKeep(), new RegExp(`^Guest chats stay on ${word}\\.`));
    assert.match(m.bookingKeepLine(), new RegExp(`^Chats stay on ${word}\\.`));
  });

  test(`Front desk card as drawn, on ${where}: "${word}", never the other`, async () => {
    at(mark);
    const live = await deskCard(m.DESK_FIXTURES, 'live');
    assert.match(live.host.textContent, new RegExp(`Guest chats stay on ${word}\\.`));
    assert.doesNotMatch(live.host.textContent, other);
    const address = await deskCard(m.DESK_FIXTURES, 'address');
    const cap = word === 'this Mac' ? 'This Mac' : 'This computer';
    assert.match(address.host.textContent, new RegExp(`${cap} has no address that stays the same yet`));
    assert.doesNotMatch(address.host.textContent, other);
    const booking = await deskCard(m.BOOKING_FIXTURES, 'open');
    assert.match(booking.host.textContent, new RegExp(`Chats stay on ${word}\\.`));
    assert.doesNotMatch(booking.host.textContent, other);
  });
}
