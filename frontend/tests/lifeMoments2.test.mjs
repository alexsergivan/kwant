// kwant Life F5: the renewal, return and parked cards (autonomy/kwant-life/spec.md §13.3, slice F5; design/design.md
// "Moments cards", mockup 11-moments). Red proof: no geolocation call when the page is not a secure context (the note
// field shows instead), an untrusted cancel_url is text and never a link, a return without a quoted date asks "When did
// it arrive?" instead of showing a guessed date, and Done posts /done once with no body.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/today', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'InputEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { PrepCard } from './src/components/life/PrepCard';
  export { ParkedBar, showParkBar } from './src/components/life/Parked';
  export * as fx from './src/life/moments2Fixture';
`);
const { React, createRoot, fx } = m;
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const clone = (x) => JSON.parse(JSON.stringify(x));
const text = (e) => e.textContent.replace(/\s+/g, ' ').trim();
const EMOJI = /\p{Extended_Pictographic}/u;
const HEX = /#[0-9a-f]{3,8}\b/i;

let calls = [];
const answer = (status, body) => async (url, init = {}) => {
  calls.push({ url: String(url), method: init.method ?? 'GET', rawBody: init.body, body: init.body ? JSON.parse(init.body) : null });
  return { ok: status < 300, status, json: async () => body, clone() { return this; } };
};

async function render(el) {
  document.body.innerHTML = '';
  calls = [];
  const box = document.createElement('div');
  document.body.appendChild(box);
  const root = createRoot(box);
  root.render(el);
  await settle();
  return { el: box, root, q: (x) => box.querySelector(x), qa: (x) => [...box.querySelectorAll(x)] };
}
const mountCard = (card, props = {}) => render(h(m.PrepCard, { card, ...props }));
const button = (el, name) => [...el.querySelectorAll('button')].find((b) => text(b) === name);
const click = async (b) => {
  b.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
// React listens for input events and reads the value through the native setter.
const type = async (input, value) => {
  const set = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  set.call(input, value);
  input.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};

function geoStub(pos) {
  const stub = { calls: 0, getCurrentPosition(ok, _err) { stub.calls++; if (pos) ok(pos); } };
  Object.defineProperty(window.navigator, 'geolocation', { value: stub, configurable: true });
  return stub;
}
const secure = (v) => Object.defineProperty(window, 'isSecureContext', { value: v, configurable: true });

test('plain http: no geolocation call, the note field "Where did you park?" shows, and Save note posts only the note', async () => {
  const geo = geoStub({ coords: { latitude: 52.5, longitude: 13.4, accuracy: 12 } });
  secure(false);
  g.fetch = window.fetch = answer(200, clone(fx.M2_YOUR_CAR));
  const { el, q } = await render(h(m.ParkedBar, {}));
  assert.equal(geo.calls, 0, 'no geolocation call on a plain-http page');
  assert.ok(!button(el, 'I parked here'), 'no I parked here button without a secure page');
  assert.ok(text(el).includes('Where did you park?'));
  const note = q('input[aria-label="Where did you park?"]');
  assert.ok(note, 'the note field is labelled');
  await type(note, 'Level 3, row C');
  await click(button(el, 'Save note'));
  assert.equal(geo.calls, 0, 'still no geolocation call after saving');
  const post = calls.find((c) => c.url === '/api/life/parked');
  assert.ok(post, 'the note was posted to /api/life/parked');
  assert.equal(post.method, 'POST');
  assert.deepEqual(post.body, { note: 'Level 3, row C' });
});

test('a secure page: I parked here asks for the location once and posts it', async () => {
  const geo = geoStub({ coords: { latitude: 52.52, longitude: 13.405, accuracy: 15 } });
  secure(true);
  g.fetch = window.fetch = answer(200, clone(fx.M2_YOUR_CAR));
  const { el } = await render(h(m.ParkedBar, {}));
  assert.equal(geo.calls, 0, 'nothing is asked before the tap');
  await click(button(el, 'I parked here'));
  assert.equal(geo.calls, 1);
  const post = calls.find((c) => c.url === '/api/life/parked');
  assert.deepEqual(post.body, { lat: 52.52, lon: 13.405, accuracy_m: 15 });
  assert.ok(text(el).includes('Saved where you parked'));
});

test('a location over 500 m off sends no coordinates, only the note', async () => {
  geoStub({ coords: { latitude: 52.52, longitude: 13.405, accuracy: 900 } });
  secure(true);
  g.fetch = window.fetch = answer(200, clone(fx.M2_PARKED_ROUGH));
  const { el, q } = await render(h(m.ParkedBar, {}));
  await click(button(el, 'I parked here'));
  assert.equal(calls.filter((c) => c.url === '/api/life/parked').length, 0, 'nothing posted for a rough spot alone');
  assert.ok(text(el).includes('Location too rough'));
  await type(q('input[aria-label^="Note"]'), 'Level 3, row C');
  await click(button(el, 'Save'));
  const post = calls.find((c) => c.url === '/api/life/parked');
  assert.deepEqual(post.body, { note: 'Level 3, row C' });
});

test('an untrusted cancel_url is plain text with "check this link yourself", never a link', async () => {
  const { el, qa } = await mountCard(clone(fx.M2_TRIAL_UNTRUSTED));
  assert.ok(text(el).includes('streamco-billing.example/cancel'), 'the address is shown');
  assert.ok(text(el).includes('check this link yourself'));
  assert.equal(qa('a').filter((a) => /streamco-billing/.test(a.getAttribute('href') ?? '')).length, 0, 'no link to the untrusted host');
  assert.ok(!button(el, 'Cancel page') && !qa('a').some((a) => text(a) === 'Cancel page'), 'no Cancel page button');
  assert.ok(text(el).includes('Not sure'), 'a plain Not sure chip');
  // The rule is the fact's own flag: the trusted card with its cancel_url marked uncertain loses its link too.
  const t = clone(fx.M2_TRIAL);
  for (const l of t.lines) for (const f of l.facts) if (f.key === 'sub.cancel_url') f.uncertain = true;
  const r = await mountCard(t);
  assert.equal(r.qa('a[href*="streamco.example"]').length, 0, 'an uncertain cancel_url is never a link');
  assert.ok(text(r.el).includes('check this link yourself'));
});

test('a trusted cancel_url is a link to its page, and nothing says kwant cancels', async () => {
  const { el, qa } = await mountCard(clone(fx.M2_TRIAL));
  const links = qa('a[href^="https://streamco.example/"]');
  assert.ok(links.length >= 1, 'the cancel page is a link');
  assert.ok(links.every((a) => a.getAttribute('rel')?.includes('noopener')));
  assert.ok(button(el, 'Remind me'), 'the yes is Remind me');
  assert.ok(!/\b(I|kwant)('ll| will)? cancel/i.test(text(el)), 'no copy says kwant cancels');
});

test('a return without a quoted delivery date asks "When did it arrive?" and never shows a return-by date', async () => {
  const card = clone(fx.M2_RETURN);
  for (const l of card.lines) for (const f of l.facts) if (f.key === 'order.return_by' || f.key === 'order.delivered_on') f.uncertain = true;
  g.fetch = window.fetch = answer(200, clone(fx.M2_RETURN));
  const { el, q } = await mountCard(card);
  assert.match(text(el), /When did .*arrive\?/);
  assert.ok(!text(el).includes('Jan 9'), 'the guessed return-by date is not on the card');
  const day = q('input[type="date"]');
  assert.ok(day, 'a date field for the day it arrived');
  await type(day, '2026-12-10');
  await click(button(el, 'Save'));
  assert.equal(calls[0].method, 'PATCH');
  assert.equal(calls[0].url, `/api/life/moments/${card.moment_id}/facts`);
  assert.deepEqual(calls[0].body, { key: 'order.delivered_on', value: '2026-12-10' });
});

for (const [name, label] of [['M2_RENEWAL_ACCEPTED', 'Cancelled it'], ['M2_RETURN_ACCEPTED', 'Returned it'], ['M2_YOUR_CAR', 'Found my car']]) {
  test(`${label} posts /done once, with no body`, async () => {
    const card = clone(fx[name]);
    g.fetch = window.fetch = answer(200, { ...clone(card), state: 'done' });
    const { el } = await mountCard(card);
    const b = button(el, label);
    assert.ok(b, `${label} is on the card`);
    b.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    b.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await settle();
    const done = calls.filter((c) => c.url.endsWith('/done'));
    assert.equal(done.length, 1, 'one POST even after two taps');
    assert.equal(done[0].method, 'POST');
    assert.equal(done[0].url, `/api/life/moments/${card.moment_id}/done`);
    assert.equal(done[0].rawBody, undefined, 'no body');
  });
}

test('Your car: Walk there opens Maps on foot; without a pin there is no Walk there', async () => {
  const { el, qa } = await mountCard(clone(fx.M2_YOUR_CAR));
  const walk = qa('a').find((a) => text(a) === 'Walk there');
  assert.ok(walk, 'Walk there is a link');
  assert.match(walk.getAttribute('href'), /^https:\/\/www\.google\.com\/maps\/dir\/\?api=1&destination=[-0-9.]+,[-0-9.]+&travelmode=walking$/);
  assert.ok(text(el).includes('Saved 14:52'));
  const r = await mountCard(clone(fx.M2_PARKED_ROUGH));
  assert.ok(!r.qa('a').some((a) => text(a) === 'Walk there'), 'no pin, no Walk there');
  assert.ok(button(r.el, 'Found my car'));
});

test('phone Today shows I parked here or Your car, never both', () => {
  assert.equal(m.showParkBar([]), true);
  assert.equal(m.showParkBar([clone(fx.M2_TRIAL)]), true);
  assert.equal(m.showParkBar([clone(fx.M2_YOUR_CAR)]), false);
  assert.equal(m.showParkBar([{ ...clone(fx.M2_YOUR_CAR), state: 'done' }]), true);
});

test('every 11-moments cell renders, labelled, with no emoji, no hex and no holo', async () => {
  assert.equal(fx.MOMENTS2_ALL.length, 12, 'one entry per mockup cell');
  geoStub(null);
  for (const cell of fx.MOMENTS2_ALL) {
    secure(cell.bar ? cell.bar.secure : true);
    const { el } = cell.card ? await mountCard(clone(cell.card)) : await render(h(m.ParkedBar, {}));
    assert.ok(text(el).length > 0, `${cell.name} draws something`);
    const art = el.querySelector('article[data-life-state]') ?? el.querySelector('[data-life-parkbar]');
    assert.ok(art, `${cell.name} draws a card or the bar`);
    assert.ok(!EMOJI.test(text(el)), `${cell.name}: no emoji`);
    const own = el.cloneNode(true);
    for (const av of own.querySelectorAll('[class*="kw-avatar"], svg')) av.remove();
    assert.ok(!HEX.test(own.innerHTML), `${cell.name}: no hex`);
    assert.equal(el.querySelectorAll('.kw-sticker-holo').length, 0, `${cell.name}: no holo`);
  }
});
