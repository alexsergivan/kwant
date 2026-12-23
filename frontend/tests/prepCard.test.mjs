// kwant Life F2, the Prep card (autonomy/kwant-life/spec.md §5.1-5.2, §11 row F2; design/design.md, mockups 04 and 10).
// Red proof: a fact without a signal_id is never drawn (plan §9 "zero facts without a source"), and Looks good
// sends the card's `version` (a stale version gets 409 from the server).
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/today', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { PrepCard } from './src/components/life/PrepCard';
  export * as fx from './src/life/prepFixture';
`);
const { React, createRoot, fx } = m;
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const clone = (x) => JSON.parse(JSON.stringify(x));
const text = (e) => e.textContent.replace(/\s+/g, ' ').trim();

let calls = [];
const answer = (status, body) => async (url, init = {}) => {
  calls.push({ url: String(url), method: init.method ?? 'GET', body: init.body ? JSON.parse(init.body) : null, keepalive: init.keepalive === true });
  return { ok: status < 300, status, json: async () => body, clone() { return this; } };
};

// Each mount unmounts the one before, so a test that stopped early leaves no hold or Undo timer running into the next.
let lastRoot = null;
test.after(() => lastRoot?.unmount());
async function mount(card, props = {}) {
  lastRoot?.unmount();
  lastRoot = null;
  document.body.innerHTML = '';
  calls = [];
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  lastRoot = root;
  root.render(h(m.PrepCard, { card, ...props }));
  await settle();
  return { el, root, q: (x) => el.querySelector(x), qa: (x) => [...el.querySelectorAll(x)] };
}
const button = (el, name) => [...el.querySelectorAll('button')].find((b) => text(b) === name);

test('a fact without a signal_id is never drawn; the sourced facts are', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  const hotel = card.lines.find((l) => l.facts.some((f) => f.value === 'Casa do Rio'));
  const flight = card.lines.find((l) => l.facts.some((f) => f.value === 'TP 1235'));
  assert.ok(hotel && flight, 'the fixture has the flight and hotel lines');
  for (const f of hotel.facts) if (f.value === 'Casa do Rio') delete f.signal_id;
  const { el } = await mount(card);
  assert.ok(text(el).includes('TP 1235'), 'a sourced fact shows');
  assert.ok(!text(el).includes('Casa do Rio'), 'the unsourced fact is not on the card');
  // An empty or null signal_id counts as none.
  const card2 = clone(fx.PREP_READY_TRIP);
  for (const l of card2.lines) for (const f of l.facts) if (f.value === 'TP 1235') f.signal_id = '';
  const r2 = await mount(card2);
  assert.ok(!text(r2.el).includes('TP 1235'), 'an empty signal_id is no source');
  assert.ok(text(r2.el).includes('Casa do Rio'));
});

test('Looks good posts accept with the card version and the lines left out', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  card.version = 7;
  g.fetch = window.fetch = answer(200, { ...clone(card), version: 8, state: 'accepted' });
  const { el } = await mount(card, { undoMs: 0 });
  const yes = button(el, 'Looks good');
  assert.ok(yes, 'the ready card has Looks good');
  yes.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  const post = calls.find((c) => c.url.includes('/accept'));
  assert.ok(post, 'accept was posted');
  assert.equal(post.method, 'POST');
  assert.equal(post.url, `/api/life/moments/${card.moment_id}/accept`);
  assert.equal(post.body.version, 7);
  assert.deepEqual(post.body.left_out, []);
});

// ---- the rest of F2: every state draws from the fixture, and the actions send what the spec says ----

const click = async (b) => {
  b.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const EMOJI = /\p{Extended_Pictographic}/u;
const HEX = /#[0-9a-f]{3,8}\b/i;

test('every fixture state renders, with no emoji and no hex colour in the markup', async () => {
  const states = new Set();
  for (const { name, card } of fx.PREP_ALL) {
    const { el } = await mount(clone(card));
    const art = el.querySelector('article[data-life-state]');
    assert.ok(art, `${name} draws an article`);
    assert.ok(art.getAttribute('aria-labelledby'), `${name} is labelled by its title`);
    states.add(art.getAttribute('data-life-state'));
    assert.ok(!EMOJI.test(text(el)), `${name}: no emoji in copy`);
    // The pixel avatar is the shared ModernAvatar (its own palette); everything the card draws itself has no hex.
    const own = el.cloneNode(true);
    for (const av of own.querySelectorAll('[class*="kw-avatar"], svg')) av.remove();
    assert.ok(!HEX.test(own.innerHTML), `${name}: no hard-coded hex: ${own.innerHTML.match(/.{80}#[0-9a-f]{3,8}\b.{20}/i)?.[0]}`);
    assert.ok(el.querySelectorAll('.kw-sticker-holo').length <= 1, `${name}: at most one holo sticker`);
    if (name !== 'done') assert.equal(el.querySelectorAll('.kw-sticker-holo').length, 0, `${name}: holo only where a check earned it`);
  }
  for (const s of ['noticed', 'preparing', 'ready', 'accepted', 'doing', 'done', 'snoozed', 'never', 'needs-you', 'uncertain']) assert.ok(states.has(s), `state ${s} is covered`);
});

test('preparing and doing are busy and show real progress', async () => {
  const { el, q } = await mount(clone(fx.PREP_PREPARING_TRIP));
  assert.equal(q('article').getAttribute('aria-busy'), 'true');
  const bar = q('[role="progressbar"]');
  assert.equal(bar.getAttribute('aria-valuenow'), '3');
  assert.equal(bar.getAttribute('aria-valuemax'), '6');
  assert.ok(text(el).includes('Nomad is on it'));
  const d = await mount(clone(fx.PREP_DOING_TRIP));
  assert.equal(d.q('article').getAttribute('aria-busy'), 'true');
  assert.ok(text(d.el).includes('asks you first') && text(d.el).includes('on its own'));
});

test('the ready card: source chip with no forced ellipsis, after-yes line, never an outward verb before the yes', async () => {
  const { el } = await mount(clone(fx.PREP_READY_TRIP));
  const chip = [...el.querySelectorAll('button')].find((b) => text(b).startsWith('From your TAP email'));
  assert.ok(chip && !text(chip).endsWith('…'), 'the source chip only truncates when it overflows (CSS), never a literal …');
  const t = text(el);
  assert.ok(t.includes('After your yes: 6 calendar items, 3 reminders and 1 note. Nothing is sent or bought.'), t);
  assert.ok(button(el, 'See every step'));
  assert.ok(!/live traffic/i.test(t), 'no live traffic claim on the card');
});

test('the source chip opens the Why sheet with the quote; Escape closes it', async () => {
  const { el } = await mount(clone(fx.PREP_READY_TRIP));
  await click([...el.querySelectorAll('button')].find((b) => text(b).startsWith('From your TAP email')));
  const dlg = document.querySelector('[role="dialog"][data-life-sheet="why"]');
  assert.ok(dlg, 'the Why sheet is open');
  assert.equal(dlg.getAttribute('aria-modal'), 'true');
  assert.ok(text(dlg).includes('Why am I seeing this?'));
  assert.ok(text(dlg).includes('Booking confirmed: TP 1235 BER to LIS'), 'the quote is there');
  assert.ok(text(dlg).includes('Your TAP email, Dec 12'));
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle(30);
  assert.ok(!document.querySelector('[data-life-sheet="why"]'), 'Escape closes the sheet');
});

test('See every step lists the steps and draws the steps a smart-result block wrote', async () => {
  const { el } = await mount(clone(fx.PREP_READY_TRIP));
  await click(button(el, 'See every step'));
  const dlg = document.querySelector('[data-life-sheet="steps"]');
  assert.ok(dlg);
  assert.ok(text(dlg).includes('Every step after “Looks good”'));
  assert.equal(dlg.querySelectorAll('ol > li').length, 7);
  assert.ok(text(dlg).includes('Nothing is sent or bought without your yes.'));
  assert.ok(dlg.querySelector('[data-smart-result="facts"]'), 'the flights facts block uses the Facts renderer');
});

test('Change: tap a line to leave it out, then Looks good sends it in left_out', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  g.fetch = window.fetch = answer(200, { ...clone(card), version: 4, state: 'accepted' });
  const { el } = await mount(card, { undoMs: 0 });
  await click(button(el, 'Change'));
  assert.ok(text(el).includes('Changing'));
  const boxes = [...el.querySelectorAll('[role="checkbox"]')];
  const ooo = boxes.find((b) => text(b).includes('Out-of-office reply'));
  assert.equal(ooo.getAttribute('aria-checked'), 'true');
  await click(ooo);
  assert.equal(ooo.getAttribute('aria-checked'), 'false');
  await click(button(el, 'Save changes'));
  const struck = el.querySelector('[data-life-line="out_of_office"]');
  assert.ok(struck.className.includes('line-through'), 'the left-out line shows struck');
  await click(button(el, 'Looks good'));
  const post = calls.find((c) => c.url.endsWith('/accept'));
  assert.deepEqual(post.body.left_out, ['out_of_office']);
});

test('Change: words go to /change, never anywhere else', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  g.fetch = window.fetch = answer(200, { ...clone(card), version: 4, state: 'preparing' });
  const { el } = await mount(card);
  await click(button(el, 'Change'));
  const input = el.querySelector('input[aria-label="Say it in words"]');
  const set = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  set.call(input, 'Also book a table for Friday night');
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  await click(button(el, 'Save changes'));
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, `/api/life/moments/${card.moment_id}/change`);
  assert.deepEqual(calls[0].body, { text: 'Also book a table for Friday night' });
});

test('Not now: the menu has Tomorrow, Next week and Never; the snooze folds with Undo, then posts until', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  g.fetch = window.fetch = answer(200, { ...clone(card), state: 'snoozed' });
  let gone = 0;
  const { el } = await mount(card, { undoMs: 60, onGone: () => gone++ });
  const nn = button(el, 'Not now');
  assert.equal(nn.getAttribute('aria-haspopup'), 'menu');
  await click(nn);
  const items = [...el.querySelectorAll('[role="menuitem"]')].map(text);
  assert.deepEqual(items, ['Tomorrow', 'Next week', 'Never prepare trips']);
  await click([...el.querySelectorAll('[role="menuitem"]')][0]);
  assert.ok(text(el).includes('comes back tomorrow'));
  assert.ok([...el.querySelectorAll('button')].some((b) => text(b).includes('Undo')));
  assert.equal(calls.length, 0, 'nothing is sent inside the Undo time');
  await new Promise((r) => setTimeout(r, 120));
  await settle();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, `/api/life/moments/${card.moment_id}/not-now`);
  assert.deepEqual(calls[0].body, { until: 'tomorrow' });
  assert.equal(gone, 1);
});

test('Not now, then Undo inside the time: nothing is sent', async () => {
  g.fetch = window.fetch = answer(200, {});
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 80 });
  await click(button(el, 'Not now'));
  await click([...el.querySelectorAll('[role="menuitem"]')][2]);
  assert.ok(text(el).includes('I won’t prepare trips anymore'));
  await click([...el.querySelectorAll('button')].find((b) => text(b).includes('Undo')));
  await new Promise((r) => setTimeout(r, 150));
  assert.equal(calls.length, 0);
  assert.ok(button(el, 'Looks good'), 'the ready card is back');
});

test('a 409 shows one calm line and tells Today to reload', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  g.fetch = window.fetch = answer(409, { current_version: 9 });
  let stale = null;
  const { el } = await mount(card, { undoMs: 0, onStale: (_c, v) => (stale = v) });
  await click(button(el, 'Looks good'));
  assert.equal(stale, 9);
  assert.ok(text(el).includes('This card changed while you looked'));
});

const CHANGED = 'This card changed while you looked. Here is the new one.';
const refused = async (body) => {
  g.fetch = window.fetch = answer(409, body);
  const stale = [];
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 0, onStale: (_c, v) => stale.push(v) });
  await click(button(el, 'Looks good'));
  return { stale, said: text(el) };
};

test('a 409 with code "state" shows the server’s sentence, and the card still loads again', async () => {
  const error = 'This one is already done, so I can’t change it.';
  const { stale, said } = await refused({ code: 'state', error, current_version: 9 });
  assert.ok(said.includes(error));
  assert.ok(!said.includes(CHANGED));
  assert.deepEqual(stale, [9]);
});

test('every other 409 keeps the one calm line, whatever `error` holds, and the card loads again', async () => {
  for (const body of [{ code: 'version', error: 'version_conflict' }, { error: 'Something else.' }, { code: 'state' }, { code: 'state', error: ' ' }, { code: 'state', error: 7 }]) {
    const { stale, said } = await refused({ ...body, current_version: 9 });
    assert.ok(said.includes(CHANGED), JSON.stringify(body));
    assert.ok(typeof body.error !== 'string' || !body.error.trim() || !said.includes(body.error), 'only "state" speaks for itself');
    assert.deepEqual(stale, [9]);
  }
});

test('unsure: both quotes with the date marked; a pick PATCHes the fact', async () => {
  const card = clone(fx.PREP_UNSURE_TRIP);
  g.fetch = window.fetch = answer(200, { ...clone(fx.PREP_READY_TRIP), version: 5 });
  const { el } = await mount(card);
  assert.ok(text(el).includes('Not sure'));
  assert.deepEqual([...el.querySelectorAll('mark')].map(text), ['Thu 7 May', 'Fri 8 May']);
  assert.ok(text(el).includes('The return trip waits until you pick.'));
  await click(button(el, 'May 8'));
  assert.equal(calls[0].method, 'PATCH');
  assert.equal(calls[0].url, `/api/life/moments/${card.moment_id}/facts`);
  assert.deepEqual(calls[0].body, { key: 'flight_back_date', value: 'May 8' });
});

test('needs you: a plain amber chip, never holo; Ready without it leaves the failed step out', async () => {
  const card = clone(fx.PREP_NEEDS_TRIP);
  g.fetch = window.fetch = answer(200, { ...clone(card), state: 'accepted' });
  const { el, q } = await mount(card, { undoMs: 0 });
  assert.ok(q('.kw-chip-warn') && text(q('.kw-chip-warn')) === 'Needs you');
  assert.ok(q('article').className.includes('ring-warn'), 'needs you has the amber ring');
  assert.equal(el.querySelectorAll('.kw-sticker-holo, [data-tone="holo"]').length, 0);
  await click(button(el, 'Ready without it'));
  assert.deepEqual(calls[0].body.left_out, ['stay']);
});

test('done: one holo Checked sticker, receipts, the helper sign-off, and Undo all undoes in reverse', async () => {
  const card = clone(fx.PREP_DONE_TRIP);
  g.fetch = window.fetch = answer(200, null);
  const { el } = await mount(card);
  const holo = [...el.querySelectorAll('.kw-sticker-holo')];
  assert.equal(holo.length, 1, 'exactly one holo sticker');
  assert.equal(text(holo[0]), 'Checked');
  assert.ok(text(el).includes('Packed by Nomad. Have a lovely trip.'));
  assert.ok(text(el).includes('6 items in your calendar'));
  await click(button(el, 'Undo all'));
  assert.deepEqual(
    calls.map((c) => c.url),
    ['/api/life/receipts/r_pack/undo', '/api/life/receipts/r_rem/undo', '/api/life/receipts/r_cal/undo'],
    'undoable receipts only, newest first',
  );
});

test('outside links only open http(s); the parking-failed card keeps its Find parking links', async () => {
  const card = clone(fx.PREP_APPT_PARKFAIL);
  card.lines[1].parts.push(' ', { link: 'Bad', href: 'javascript:alert(1)' });
  const { el } = await mount(card);
  const hrefs = [...el.querySelectorAll('a')].map((a) => a.getAttribute('href'));
  assert.ok(hrefs.every((h) => /^https:/.test(h)), hrefs.join());
  assert.ok(text(el).includes('I couldn’t check parking'));
  assert.ok(text(el).includes('Bad'), 'a bad link is drawn as text');
});

test('the noticed card shows Prepare now only when Today gives the action', async () => {
  const a = await mount(clone(fx.PREP_NOTICED_TRIP));
  assert.ok(!button(a.el, 'Prepare now'));
  let asked = 0;
  const b = await mount(clone(fx.PREP_NOTICED_TRIP), { onPrepareNow: () => asked++ });
  await click(button(b.el, 'Prepare now'));
  assert.equal(asked, 1);
});

// ---- QA and design round 1 (qa.md D1-D5, design-check.md 1-6) ----

const later = (ms) => new Promise((r) => setTimeout(r, ms));
const slow = (ms, status, body) => async (url, init = {}) => {
  calls.push({ url: String(url), method: init.method ?? 'GET', body: init.body ? JSON.parse(init.body) : null, keepalive: init.keepalive === true });
  await later(ms);
  return { ok: status < 300, status, json: async () => body, clone() { return this; } };
};

test('Looks good folds at once with Undo, sends nothing inside the Undo time, then posts accept', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  card.version = 3;
  g.fetch = window.fetch = answer(200, { ...clone(card), version: 4, state: 'accepted', title: 'Lisbon trip is set up' });
  const said = [];
  const { el, q } = await mount(card, { undoMs: 400, onAnnounce: (t) => said.push(t) });
  await click(button(el, 'Looks good'));
  assert.ok(text(el).includes('On it.'), 'folded at once');
  const undo = [...el.querySelectorAll('button')].find((b) => text(b).includes('Undo'));
  assert.ok(undo, 'Undo is on the folded row');
  assert.equal(document.activeElement, undo, 'focus is on Undo, not the page');
  assert.equal(calls.length, 0, 'nothing is sent inside the Undo time');
  assert.ok(!q('[aria-live]'), 'with onAnnounce the card draws no live region of its own');
  assert.match(said[0], /accepted\. Undo for/);
  await later(500);
  await settle();
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].body, { version: 3, left_out: [] });
  assert.ok(text(el).includes('Lisbon trip is set up'), 'the server card shows');
  assert.ok(!button(el, 'Looks good'));
});

test('Looks good, then Undo: nothing is sent and focus goes back to Looks good', async () => {
  g.fetch = window.fetch = answer(200, {});
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 600 });
  await click(button(el, 'Looks good'));
  await click([...el.querySelectorAll('button')].find((b) => text(b).includes('Undo')));
  await later(700);
  await settle();
  assert.equal(calls.length, 0);
  assert.equal(document.activeElement, button(el, 'Looks good'));
});

test('Not now with a slow server: the card stays folded until the answer, then shows the snoozed card (D1)', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  g.fetch = window.fetch = slow(120, 200, { ...clone(card), state: 'snoozed', title: 'Lisbon trip', sub: 'Back tomorrow at 9:00' });
  let gone = 0;
  const { el } = await mount(card, { undoMs: 40, onGone: () => gone++ });
  await click(button(el, 'Not now'));
  await click([...el.querySelectorAll('[role="menuitem"]')][0]);
  for (let i = 0; i < 12; i++) {
    await later(20);
    assert.ok(!button(el, 'Looks good'), `the open card never comes back (t=${i * 20} ms)`);
  }
  await settle();
  assert.equal(calls.length, 1);
  assert.equal(gone, 1, 'onGone once, after the answer');
  assert.equal(el.querySelector('article').getAttribute('data-life-state'), 'snoozed');
  assert.ok(text(el).includes('Back tomorrow at 9:00'));
});

for (const [i, until] of [[1, 'next_week'], [2, 'never_kind']]) {
  test(`Not now posts until=${until}`, async () => {
    g.fetch = window.fetch = answer(200, { ...clone(fx.PREP_READY_TRIP), state: until === 'never_kind' ? 'never' : 'snoozed' });
    const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 0 });
    await click(button(el, 'Not now'));
    await click([...el.querySelectorAll('[role="menuitem"]')][i]);
    await settle();
    assert.deepEqual(calls[0].body, { until });
  });
}

test('Escape on the Not now menu puts focus back on Not now (D3)', async () => {
  const { el } = await mount(clone(fx.PREP_READY_TRIP));
  const nn = button(el, 'Not now');
  await click(nn);
  assert.ok(el.querySelector('[role="menu"]'));
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle(30);
  assert.ok(!el.querySelector('[role="menu"]'));
  assert.equal(document.activeElement, button(el, 'Not now'));
});

test('See every step drops the steps left out in Change (D2)', async () => {
  const { el } = await mount(clone(fx.PREP_READY_TRIP));
  await click(button(el, 'Change'));
  for (const name of ['Casa do Rio', 'Packing list']) await click([...el.querySelectorAll('[role="checkbox"]')].find((b) => text(b).includes(name)));
  await click(button(el, 'Save changes'));
  await click(button(el, 'See every step'));
  const dlg = document.querySelector('[data-life-sheet="steps"]');
  assert.equal(dlg.querySelectorAll('ol > li').length, 5);
  assert.ok(!text(dlg).includes('Add the hotel') && !text(dlg).includes('Save the packing list'));
});

test('Change mode: accent ring and the title without "is ready"; Change is an edged button', async () => {
  const { el, q } = await mount(clone(fx.PREP_READY_TRIP));
  assert.ok(button(el, 'Change').className.includes('kw-button-edge'));
  await click(button(el, 'Change'));
  assert.ok(q('article').className.includes('ring-accent'));
  assert.ok(!text(q('h3')).endsWith('is ready'), text(q('h3')));
});

// life-f2-hold-flush (Rigel F2 QA N1, N2, N3): a held Looks good or Not now goes out once when the page is hidden or
// closing, with a keepalive request; the unmount path sends it once too; nothing is ever sent twice.
let visibility = 'visible';
Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility });
const hide = async (how) => {
  if (how === 'pagehide') window.dispatchEvent(new window.Event('pagehide'));
  else {
    visibility = 'hidden';
    document.dispatchEvent(new window.Event('visibilitychange'));
  }
  await settle();
};
const show = async () => {
  visibility = 'visible';
  document.dispatchEvent(new window.Event('visibilitychange'));
  await settle();
};
const pickNotNow = async (el, i = 0) => {
  await click(button(el, 'Not now'));
  await click([...el.querySelectorAll('[role="menuitem"]')][i]);
};

for (const how of ['pagehide', 'visibilitychange']) {
  test(`Looks good, then ${how} inside the Undo: accept goes out at once with keepalive, once`, async () => {
    visibility = 'visible';
    const card = clone(fx.PREP_READY_TRIP);
    card.version = 6;
    g.fetch = window.fetch = answer(200, { ...clone(card), version: 7, state: 'accepted', title: 'Lisbon trip is set up' });
    const { el, root } = await mount(card, { undoMs: 300 });
    await click(button(el, 'Looks good'));
    assert.equal(calls.length, 0, 'nothing inside the Undo before the page hides');
    await hide(how);
    assert.equal(calls.length, 1, 'sent when the page hid');
    assert.match(calls[0].url, /\/accept$/);
    assert.deepEqual(calls[0].body, { version: 6, left_out: [] });
    assert.equal(calls[0].keepalive, true, 'keepalive, so it survives the page closing');
    await hide(how);
    await show();
    await hide(how === 'pagehide' ? 'visibilitychange' : 'pagehide');
    await later(400);
    await settle();
    assert.equal(calls.length, 1, 'no second request from a second hide, the return, the timer');
    assert.ok(text(el).includes('Lisbon trip is set up'), 'the server card shows the normal way');
    root.unmount();
    await settle();
    assert.equal(calls.length, 1, 'nor from the unmount');
    visibility = 'visible';
  });

  test(`Not now, then ${how} inside the Undo: not-now goes out at once with keepalive, once`, async () => {
    visibility = 'visible';
    const card = clone(fx.PREP_READY_TRIP);
    g.fetch = window.fetch = answer(200, { ...clone(card), state: 'snoozed' });
    let gone = 0;
    const { el, root } = await mount(card, { undoMs: 300, onGone: () => gone++ });
    await pickNotNow(el, 1);
    assert.equal(calls.length, 0);
    await hide(how);
    assert.equal(calls.length, 1);
    assert.match(calls[0].url, /\/not-now$/);
    assert.deepEqual(calls[0].body, { until: 'next_week' });
    assert.equal(calls[0].keepalive, true);
    await show();
    await later(400);
    await settle();
    root.unmount();
    await settle();
    assert.equal(calls.length, 1, 'never twice');
    assert.equal(gone, 1, 'onGone once');
    visibility = 'visible';
  });
}

test('Looks good with lines left out: the page-hide send keeps the left-out lines', async () => {
  visibility = 'visible';
  const card = clone(fx.PREP_READY_TRIP);
  g.fetch = window.fetch = answer(200, { ...clone(card), state: 'accepted' });
  const { el } = await mount(card, { undoMs: 300 });
  await click(button(el, 'Change'));
  const ooo = [...el.querySelectorAll('[role="checkbox"]')].find((b) => text(b).includes('Out-of-office reply'));
  await click(ooo);
  await click(button(el, 'Save changes'));
  await click(button(el, 'Looks good'));
  assert.equal(calls.length, 0);
  await hide('pagehide');
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].body.left_out, ['out_of_office'], 'the left-out line goes with it');
  visibility = 'visible';
});

test('a quick app switch with no hold sends nothing', async () => {
  visibility = 'visible';
  g.fetch = window.fetch = answer(200, {});
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 300 });
  await hide('visibilitychange');
  await show();
  await hide('pagehide');
  assert.equal(calls.length, 0);
  assert.ok(button(el, 'Looks good'));
  visibility = 'visible';
});

test('becoming visible again sends nothing; Undo after a quick switch still sends nothing', async () => {
  visibility = 'visible';
  g.fetch = window.fetch = answer(200, {});
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 400 });
  await click(button(el, 'Looks good'));
  await show();
  await click([...el.querySelectorAll('button')].find((b) => text(b).includes('Undo')));
  await later(500);
  await settle();
  assert.equal(calls.length, 0);
});

test('the timer sent it: a later page hide sends nothing more', async () => {
  visibility = 'visible';
  g.fetch = window.fetch = answer(200, { ...clone(fx.PREP_READY_TRIP), state: 'accepted' });
  const { el, root } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 30 });
  await click(button(el, 'Looks good'));
  await later(80);
  await settle();
  assert.equal(calls.length, 1, 'the timer sent it');
  assert.equal(calls[0].keepalive, false, 'the timer send is a normal request');
  await hide('pagehide');
  await hide('visibilitychange');
  root.unmount();
  await settle();
  assert.equal(calls.length, 1, 'no second request');
  visibility = 'visible';
});

test('the timer send is in flight: a page hide does not send it again', async () => {
  visibility = 'visible';
  g.fetch = window.fetch = slow(150, 200, { ...clone(fx.PREP_READY_TRIP), state: 'accepted' });
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 20 });
  await click(button(el, 'Looks good'));
  await later(50);
  assert.equal(calls.length, 1);
  await hide('pagehide');
  await later(200);
  await settle();
  assert.equal(calls.length, 1);
  visibility = 'visible';
});

for (const kind of ['accept', 'not_now']) {
  test(`the card leaves the page inside the Undo: ${kind} is sent once on unmount (N2)`, async () => {
    visibility = 'visible';
    const card = clone(fx.PREP_READY_TRIP);
    card.version = 2;
    g.fetch = window.fetch = answer(200, { ...clone(card), state: kind === 'accept' ? 'accepted' : 'snoozed' });
    const { el, root } = await mount(card, { undoMs: 300 });
    if (kind === 'accept') await click(button(el, 'Looks good'));
    else await pickNotNow(el, 0);
    assert.equal(calls.length, 0);
    root.unmount();
    await settle();
    assert.equal(calls.length, 1, 'sent on unmount');
    if (kind === 'accept') assert.deepEqual(calls[0].body, { version: 2, left_out: [] });
    else assert.deepEqual(calls[0].body, { until: 'tomorrow' });
    await later(400);
    await hide('pagehide');
    assert.equal(calls.length, 1, 'once');
    visibility = 'visible';
  });
}

test('the Undo ring fills from the hold\'s own window, not a fixed 10 s (N3)', async () => {
  visibility = 'visible';
  g.fetch = window.fetch = answer(200, {});
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 2000 });
  await click(button(el, 'Looks good'));
  const ring = [...el.querySelectorAll('span[aria-hidden="true"]')].find((s) => (s.getAttribute('style') ?? '').includes('conic-gradient'));
  assert.ok(ring, 'the ring is drawn');
  const pct = Number(/0 (\d+)%/.exec(ring.getAttribute('style'))?.[1]);
  assert.ok(pct >= 90, `a fresh 2 s hold starts near full, got ${pct}%`);
  await click([...el.querySelectorAll('button')].find((b) => text(b).includes('Undo')));
});

test('closing a tab fires visibilitychange and pagehide back to back: one request, not two', async () => {
  visibility = 'visible';
  g.fetch = window.fetch = answer(200, { ...clone(fx.PREP_READY_TRIP), state: 'accepted' });
  const { el } = await mount(clone(fx.PREP_READY_TRIP), { undoMs: 300 });
  await click(button(el, 'Looks good'));
  visibility = 'hidden';
  document.dispatchEvent(new window.Event('visibilitychange'));
  window.dispatchEvent(new window.Event('pagehide'));
  await settle();
  assert.equal(calls.length, 1, 'both events in one task send once');
  assert.equal(calls[0].keepalive, true);
  visibility = 'visible';
});
