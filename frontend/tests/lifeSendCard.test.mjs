// kwant Life G1o (onboarding spec §5.7.5; design.md, mockups 13-send-*): the send block on the Prep card. The person
// sees exactly what goes out and every address in full, one tap sends once, and Undo works for 10 seconds. The server
// here answers like send_routes.rs: same keys, same codes. Nothing is ever approved without a tap on Send.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/today', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLAnchorElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
let still = false;
window.matchMedia = g.matchMedia = (q) => ({ media: q, matches: still && /reduced-motion/.test(q), addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });

/** Loads the block, or keeps why it didn't build: without G1o every test says so instead of the file dying. */
const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { PrepCard } from './src/components/life/PrepCard';
  export * as sc from './src/life/sendCard';
  export * as fx from './src/life/sendFixture';
  export * as pc from './src/life/prepCard';
`).catch((e) => ({ missing: String(e.message || e).split('\n').slice(0, 3).join(' ') }));
const need = () => assert.ok(!m.missing, `the send block isn't here: ${m.missing}`);

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await wait(0);
};
/** Waits for something to be true, at most `ms`; the assertion after it says what was missing. */
const until = async (fn, ms = 2000) => {
  for (const end = Date.now() + ms; Date.now() < end; await wait(5)) if (fn()) return true;
  return false;
};
const clone = (x) => JSON.parse(JSON.stringify(x));
const text = (e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();

/** The send routes over a few rows, with the server's own answers and codes. */
function server(rows, { card, holdMs = 300, onApprove, onRead, onUndo, onAgain, noRedraft = false } = {}) {
  const s = { rows: new Map(rows.map((r) => [r.id, clone(r)])), card, calls: [], holdMs, onApprove, onRead, onUndo, onAgain, href: 'mailto:mum@example.com?subject=Hi' };
  let n = 0;
  const say = (status, data) => ({ ok: status < 300, status, json: async () => clone(data), blob: async () => new Blob(['BEGIN:VCALENDAR']), clone() { return this; } });
  const no = (status, code) => say(status, { error: `server words for ${code}`, code });
  const redraft = (row) => {
    const next = { ...clone(row), id: `${row.id}_r${++n}`, state: 'draft', send_at: null, result: null };
    s.rows.set(next.id, next);
    return next;
  };
  g.fetch = window.fetch = async (url, init = {}) => {
    const u = new URL(String(url), 'http://localhost/');
    const method = init.method ?? 'GET';
    s.calls.push({ method, p: u.pathname, body: init.body ? JSON.parse(init.body) : null, version: init.headers?.['X-Life-Version'] ?? null });
    if (/^\/api\/life\/moments\/[^/]+$/.test(u.pathname)) return s.card ? say(200, s.card) : no(404, 'not_found');
    const [, id, verb = ''] = u.pathname.match(/^\/api\/life\/sends\/([^/]+)(?:\/(.+))?$/) ?? [];
    const row = s.rows.get(id);
    if (!row) return no(404, 'not_found');
    if (method === 'GET' && !verb) {
      const odd = await s.onRead?.(row, s);
      if (odd === 'down') throw new TypeError('network');
      return odd ?? say(200, row);
    }
    if (verb === 'mailto') return say(200, { href: s.href });
    if (verb === 'event.ics') return say(200, {});
    if (verb === 'approve') {
      const odd = await s.onApprove?.(row, s, JSON.parse(init.body));
      if (odd === 'down') throw new TypeError('network');
      if (odd) return typeof odd === 'object' && 'status' in odd && 'code' in odd ? no(odd.status, odd.code) : odd;
      if (row.state !== 'draft') return no(409, 'already');
      if (JSON.parse(init.body).hash !== row.hash) return no(409, 'changed');
      Object.assign(row, { state: 'held', send_at: new Date(Date.now() + s.holdMs).toISOString() });
      return say(200, { state: 'held', send_at: row.send_at });
    }
    if (verb === 'undo') {
      const odd = await s.onUndo?.(row, s);
      if (odd === 'down') throw new TypeError('network');
      if (row.state !== 'held') return no(409, 'too_late');
      row.state = 'cancelled';
      return say(200, { state: 'cancelled', draft_id: noRedraft ? null : redraft(row).id });
    }
    if (verb === 'again') {
      const odd = await s.onAgain?.(row, s);
      if (odd) return no(odd.status, odd.code);
      const next = redraft(row);
      next.check_sent_first = row.state === 'unknown';
      return say(200, { draft_id: next.id, state: 'draft' });
    }
    return no(404, 'not_found');
  };
  s.approves = () => s.calls.filter((c) => /\/approve$/.test(c.p));
  s.undos = () => s.calls.filter((c) => /\/undo$/.test(c.p));
  return s;
}

let lastRoot = null;
test.afterEach(() => {
  lastRoot?.unmount();
  lastRoot = null;
  still = false;
});
async function mount(card, props = {}) {
  lastRoot?.unmount();
  document.body.innerHTML = '';
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = (lastRoot = m.createRoot(el));
  const draw = (c, p = {}) => root.render(m.React.createElement(m.PrepCard, { card: c, sendArmMs: 0, sendPollMs: 15, ...props, ...p }));
  draw(card);
  await until(() => el.querySelector('article') && !el.querySelector('[data-send-state="loading"]'), 500);
  await settle(4);
  return { el, draw, $: (x) => el.querySelector(x), $$: (x) => [...el.querySelectorAll(x)], state: () => el.querySelector('[data-send-state]')?.dataset.sendState, live: () => text(el.querySelector('[data-send-live]')) };
}
const button = (el, name) => [...el.querySelectorAll('button')].find((b) => text(b) === name);
const tap = (b, detail = 1) => b.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail }));
const click = async (b) => {
  assert.ok(b, 'the button is there');
  tap(b);
  await settle();
};
const fx = (over = {}) => ({ ...clone(m.fx.EMAIL_DRAFT), ...over });
const ends = (row, state, result = null) => Object.assign(row, { state, result });

// ── What the person sees ────────────────────────────────────────────────────────────────────────

test('an email draft shows every address in full, the subject, the whole message and that nothing goes out yet', async () => {
  need();
  server([fx()]);
  const { el, $$, $, state } = await mount(m.fx.sendCard());
  assert.equal(state(), 'draft');
  const list = $$('[data-send-address] bdi').map((b) => b.textContent);
  assert.deepEqual(list, ['mum@example.com', m.fx.LONG_ADDR, 'jonas.weber@example.org']);
  for (const b of $$('[data-send-address] bdi')) assert.ok(!/truncate|line-clamp|nowrap/.test(b.className) && /overflow-wrap:anywhere/.test(b.className), 'an address wraps, it is never cut');
  assert.deepEqual($$('dt').map(text), ['To', 'Cc', 'Subject']);
  assert.ok(text(el).includes('Dinner for your birthday'));
  assert.equal($('[data-send-body]').textContent, m.fx.EMAIL_DRAFT.body);
  assert.ok(text(el).includes('Nothing goes out until you tap Send.'));
  assert.ok(button(el, 'Send') && button(el, 'Not now'));
  assert.ok(!button(el, 'Looks good'), 'Send is the one yes on this card');
});

test('New to you stands beside the new address only', async () => {
  need();
  server([fx()]);
  const { $$ } = await mount(m.fx.sendCard());
  const marked = $$('[data-send-address]').filter((li) => /New to you/.test(text(li)));
  assert.equal(marked.length, 1);
  assert.ok(text(marked[0]).startsWith('jonas.weber@example.org'));
});

test('an invite shows the event, when, where and every guest in full', async () => {
  need();
  server([clone(m.fx.INVITE_DRAFT)]);
  const { $$, el } = await mount(m.fx.sendCard({}, 'send_inv1'));
  assert.deepEqual($$('dt').map(text), ['Event', 'When', 'Where', 'Guests']);
  assert.deepEqual($$('[data-send-address] bdi').map((b) => b.textContent), m.fx.INVITE_DRAFT.event.guests);
  assert.ok(text(el).includes('Casa do Rio, Alfama'));
  assert.match(text(el), /May 4, 2027, 7:00\sPM to 9:00\sPM \(Lisbon time\)/);
  assert.ok(!el.querySelector('[data-send-body]'), 'an invite has no empty message box');
});

test('left-out addresses are counted, never named, and only when there are any', async () => {
  need();
  server([fx()]);
  assert.ok(!(await mount(m.fx.sendCard())).$('[data-send-dropped]'));
  server([fx({ dropped: 1 })]);
  assert.match(text((await mount(m.fx.sendCard())).$('[data-send-dropped]')), /^I left out 1 address\./);
  server([fx({ dropped: 3 })]);
  assert.match(text((await mount(m.fx.sendCard())).$('[data-send-dropped]')), /^I left out 3 addresses\. Mail only goes to your people, the sender, or who you type\.$/);
  server([{ ...clone(m.fx.INVITE_DRAFT), dropped: 1 }]);
  assert.match(text((await mount(m.fx.sendCard({}, 'send_inv1'))).$('[data-send-dropped]')), /^I left out 1 address\. Invites only go to your people, the sender, or who you type\.$/);
});

test('what comes from outside is plain text: no HTML, no links, no Markdown', async () => {
  need();
  const body = '<img src=x onerror=alert(1)> **bold** [tap](https://evil.example) https://evil.example';
  server([fx({ body, subject: '<b>Hi</b> https://evil.example', to: ['"<i>mum</i>"@example.com'], cc: [] })]);
  const { $, el } = await mount(m.fx.sendCard());
  const box = $('[data-send-content]');
  assert.equal(box.querySelectorAll('a, img, b, i, strong, em').length, 0);
  assert.equal($('[data-send-body]').textContent, body);
  assert.ok(el.textContent.includes('<b>Hi</b> https://evil.example') && el.textContent.includes('"<i>mum</i>"@example.com'));
});

test('a draft that can’t be read whole is no draft: an odd address, state or kind gives null', () => {
  need();
  assert.ok(m.sc.parseSend(fx()));
  for (const odd of [{ to: ['a@example.com', 7] }, { cc: null }, { state: 'maybe' }, { kind: 'sms' }, { hash: '' }, { id: '../x' }, { body: null }, { kind: 'calendar.invite', event: null }, { kind: 'calendar.invite', event: { ...m.fx.INVITE_DRAFT.event, guests: ['a@example.com', null] } }])
    assert.equal(m.sc.parseSend(fx(odd)), null, JSON.stringify(odd));
});

test('a new email (`email.new`, a birthday wish) parses and shows Send, on a card as the server writes it', async () => {
  need();
  // The kinds life_sends has, spelled out here: a fixture that repeats our own mistake would hide it.
  for (const kind of ['email.new', 'email.reply']) assert.equal(m.sc.parseSend(fx({ kind }))?.kind, kind);
  assert.equal(m.sc.parseSend(clone(m.fx.INVITE_DRAFT))?.kind, 'calendar.invite');
  assert.equal(m.sc.parseSend(fx({ kind: 'email.send' })), null, 'the playbook’s word for the step is no draft kind');

  const ask = { pill: 'asks you first', tone: 'ask' };
  const raw = {
    ...m.fx.sendCard(),
    lines: [
      { step: 'calendar', state: 'ready', mode: 'ask', draft: false, text: 'Add to calendar', parts: ['Add to calendar', ask], facts: [], line_icon: 'calendar' },
      { step: 'wish', state: 'ready', mode: 'ask', draft: true, text: 'Birthday message', parts: ['Birthday message', ask], facts: [], line_icon: 'mail', block: { kind: 'draft', text: 'Happy birthday! Have a lovely day.', sent: false }, send_id: 'lsend_1' },
    ],
  };
  const s = server([fx({ id: 'lsend_1', kind: 'email.new', to: ['mum@example.com'], cc: [], body: 'Happy birthday! Have a lovely day.' })], { holdMs: 9000, onApprove: () => ({ status: 409, code: 'changed' }) });
  s.card = { ...raw, version: 5, changed: 'The date moved to Friday.', changed_receipt_id: null };
  const { el, state, $ } = await mount(m.pc.cardFrom(raw));
  assert.equal(state(), 'draft');
  assert.ok(button(el, 'Send') && !button(el, 'Looks good'));
  assert.equal(text(el).split('Happy birthday! Have a lovely day.').length, 2, 'the message stands there once');
  assert.equal(text($('[data-life-line="calendar"]')), 'Add to calendar asks you first');
  assert.ok($('[data-life-line="calendar"] svg.lucide-calendar, [data-life-line="calendar"] svg[class*="calendar"]'), 'the line has its own icon, not the dot');
  const unsourced = m.pc.cardFrom({ ...raw, lines: [{ ...raw.lines[0], text: 'Stay at Casa Azul', parts: ['Stay at ', { fact: 'hotel' }], facts: [{ key: 'hotel', value: 'Casa Azul' }] }] }).lines[0];
  assert.equal(unsourced.label, undefined, 'a fact without a source never comes back as a label');
  // Reading the card again after a refusal goes through the same door: its `changed` words are there.
  await click(button(el, 'Send'));
  assert.ok(await until(() => text(el).includes('The date moved to Friday.')));
});

test('Edit waits for part 2: no button without its handler, and with one it gets this draft', async () => {
  need();
  server([fx()]);
  assert.ok(!button((await mount(m.fx.sendCard())).el, 'Edit'));
  let got = null;
  const { el } = await mount(m.fx.sendCard(), { onEdit: (v) => (got = v) });
  await click(button(el, 'Edit'));
  assert.equal(got.id, 'send_mum1');
});

// ── Send, once ──────────────────────────────────────────────────────────────────────────────────

test('Send posts the hash on screen with the card version, then counts down with Undo and ends sent', async () => {
  need();
  const s = server([fx()], { holdMs: 250, onRead: (r) => void (r.state === 'held' && Date.now() >= Date.parse(r.send_at) && ends(r, 'sent', 'gmail-id-123')) });
  s.card = { ...m.fx.sendCard(), state: 'doing' };
  const { el, $, state, live } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  assert.deepEqual(s.approves(), [{ method: 'POST', p: '/api/life/sends/send_mum1/approve', body: { hash: m.fx.EMAIL_DRAFT.hash }, version: '4' }]);
  assert.equal(state(), 'held');
  assert.match(text($('[data-send-countdown]')), /^Goes out in \d+ s$/);
  assert.match(live(), /^Sending to 3 people\. \d+ seconds to undo\.$/);
  assert.equal(document.activeElement, button(el, 'Undo'), 'focus goes to Undo');
  assert.ok(!button(el, 'Send') && !button(el, 'Not now'));
  assert.ok(await until(() => state() === 'sent'), 'it ends sent');
  await settle();
  assert.ok(!button(el, 'Send') && !button(el, 'Undo'));
  assert.ok(!text(el).includes('gmail-id-123'), 'the provider’s id is never shown');
  assert.equal(live(), 'Sent to mum@example.com and 2 more.');
  assert.equal(s.approves().length, 1);
  await wait(60);
  assert.equal(s.calls.filter((c) => /\/moments\//.test(c.p)).length, 1, 'the card is read again once, to move to Done');
});

test('a second tap, a double click or Enter held down sends nothing more', async () => {
  need();
  let free;
  const s = server([fx()], { onApprove: () => new Promise((r) => (free = r)) });
  const { el } = await mount(m.fx.sendCard());
  const b = button(el, 'Send');
  tap(b, 1);
  tap(b, 2);
  tap(b, 1);
  await settle();
  tap(button(el, 'Sending') ?? b, 1);
  await settle();
  assert.equal(s.approves().length, 1);
  free();
  await settle();
  // Enter held down: the browser clicks once per keydown unless the repeat is stopped.
  server([fx()]);
  const r2 = await mount(m.fx.sendCard());
  const first = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
  const held = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true, repeat: true });
  button(r2.el, 'Send').dispatchEvent(first);
  button(r2.el, 'Send').dispatchEvent(held);
  assert.equal(first.defaultPrevented, false);
  assert.equal(held.defaultPrevented, true);
});

test('a draft that just came on screen can’t be sent by a tap already on its way', async () => {
  need();
  const s = server([fx()]);
  const { el } = await mount(m.fx.sendCard(), { sendArmMs: 120 });
  const b = button(el, 'Send');
  assert.equal(b.getAttribute('aria-disabled'), 'true');
  await click(b);
  assert.equal(s.approves().length, 0);
  assert.ok(await until(() => !button(el, 'Send').hasAttribute('aria-disabled')));
  await click(button(el, 'Send'));
  assert.equal(s.approves().length, 1);
});

test('when the text changes between the look and the tap, the old hash never goes out for the new text', async () => {
  need();
  const s = server([fx()]);
  s.card = m.fx.sendCard({ version: 5 });
  const { el, $, state } = await mount(m.fx.sendCard());
  Object.assign(s.rows.get('send_mum1'), { hash: m.fx.OTHER_HASH, body: 'Another text' });
  await click(button(el, 'Send'));
  await until(() => $('[data-send-hint="note"]'));
  assert.equal(state(), 'draft');
  assert.equal($('[data-send-body]').textContent, 'Another text');
  assert.match(text($('[data-send-hint="note"]')), /This card changed/);
  assert.equal(s.approves().length, 1, 'the refused tap isn’t tried again on its own');
  await until(() => !button(el, 'Send').hasAttribute('aria-disabled'));
  await click(button(el, 'Send'));
  assert.deepEqual(s.approves().map((c) => [c.body.hash, c.version]), [[m.fx.EMAIL_DRAFT.hash, '4'], [m.fx.OTHER_HASH, '5']]);
});

test('a draft that changes while the card is open says so, and Send waits again', async () => {
  need();
  const s = server([fx()]);
  const { el, $, draw } = await mount(m.fx.sendCard(), { sendArmMs: 80 });
  await until(() => !button(el, 'Send').hasAttribute('aria-disabled'));
  Object.assign(s.rows.get('send_mum1'), { hash: m.fx.OTHER_HASH, body: 'Another text' });
  draw(m.fx.sendCard());
  await until(() => $('[data-send-body]')?.textContent === 'Another text');
  assert.equal(button(el, 'Send').getAttribute('aria-disabled'), 'true');
  tap(button(el, 'Send'));
  await settle();
  assert.equal(s.approves().length, 0);
  assert.match(text($('[data-send-hint="note"]')), /The draft changed/);
});

test('opening, closing and reloading never approve anything; a reload inside the 10 seconds shows Undo again', async () => {
  need();
  const s = server([fx()], { holdMs: 9000 });
  for (let i = 0; i < 3; i++) await mount(m.fx.sendCard());
  window.dispatchEvent(new Event('pagehide'));
  lastRoot.unmount();
  lastRoot = null;
  await settle();
  assert.equal(s.approves().length, 0);
  const { el } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  const after = await mount(m.fx.sendCard({ state: 'accepted' }));
  assert.equal(after.state(), 'held');
  assert.match(text(after.$('[data-send-countdown]')), /^Goes out in [89] s$/);
  assert.ok(button(after.el, 'Undo'));
  assert.equal(s.approves().length, 1);
});

// ── Undo ────────────────────────────────────────────────────────────────────────────────────────

test('Undo inside the 10 seconds ends with no send, and the new draft needs a new tap', async () => {
  need();
  const s = server([fx()], { holdMs: 9000 });
  const { el, state, live, $ } = await mount(m.fx.sendCard({ after_yes: { calendar: 0, reminders: 0, pockets: 0, sends: 1, spends: 0 } }));
  await click(button(el, 'Send'));
  await click(button(el, 'Undo'));
  assert.ok(await until(() => state() === 'draft'));
  assert.equal(s.undos().length, 1);
  assert.equal(s.rows.get('send_mum1').state, 'cancelled');
  assert.equal(live(), 'It didn’t go out. It’s a draft again.');
  assert.equal(document.activeElement, $('article'), 'focus stays on the card, not on Send');
  await wait(80);
  assert.equal(s.approves().length, 1, 'the new draft waits');
  await click(button(el, 'Send'));
  assert.equal(s.approves()[1].p, '/api/life/sends/send_mum1_r1/approve');
});

test('Undo when the server makes no new draft says only that it didn’t go out, and offers no draft that isn’t there', async () => {
  need();
  const s = server([fx()], { holdMs: 9000, noRedraft: true });
  const { el, $, state, live } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  await click(button(el, 'Undo'));
  assert.ok(await until(() => state() === 'cancelled'));
  await settle();
  assert.equal(live(), 'It didn’t go out.');
  assert.equal(text($('[data-send-hint="note"]')), 'It didn’t go out.');
  assert.ok(!/draft again|newer draft/i.test(text(el)) && !$('[data-problem]') && !button(el, 'Show it') && !button(el, 'Send'));
  assert.equal(s.calls.filter((c) => /\/moments\//.test(c.p)).length, 1, 'the card is read again once');
  assert.equal(document.activeElement, $('article'), 'focus stays on the card');
});

test('Undo on a card with other steps says they still go ahead, and doesn’t offer them or Not now again', async () => {
  need();
  const words = 'It didn’t go out. It’s a draft again. The other steps still go ahead.';
  const check = async (r, why) => {
    assert.ok(await until(() => r.state() === 'draft' && r.$('[data-send-hint="note"]')), why);
    await settle();
    assert.equal(text(r.$('[data-send-hint="note"]')), words, why);
    assert.equal(r.live(), words, why);
    assert.ok(!r.$('[data-send-also]') && !button(r.el, 'Not now'), `${why}: the yes to the rest is given`);
    assert.ok(button(r.el, 'Send'), why);
  };
  for (const read of ['accepted', 'fails', 'stale']) {
    const s = server([fx()], { holdMs: 9000 });
    s.card = read === 'fails' ? undefined : m.fx.sendCard({ state: read === 'accepted' ? 'accepted' : 'ready' });
    const r = await mount(m.fx.sendCard());
    assert.match(text(r.$('[data-send-also]')), /^Send also sets up 1 calendar item and 2 reminders\. See every step$/);
    await click(button(r.el, 'Send'));
    await click(button(r.el, 'Undo'));
    await check(r, read);
    assert.equal(s.calls.filter((c) => /\/moments\//.test(c.p)).length, 1, 'the card is read again once');
  }
  // After a reload inside the 10 seconds the card itself says the yes was given.
  server([fx({ state: 'held', send_at: new Date(Date.now() + 9000).toISOString() })]);
  const r = await mount(m.fx.sendCard({ state: 'accepted' }));
  await click(button(r.el, 'Undo'));
  await check(r, 'reload');
});

test('a card that changed after the tap waits for a new yes: Not now and its other steps are offered again', async () => {
  need();
  const s = server([fx()], { holdMs: 9000 });
  s.card = m.fx.sendCard({ version: 5 });
  const { el, $, state } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  await click(button(el, 'Undo'));
  assert.ok(await until(() => state() === 'draft' && button(el, 'Not now')));
  assert.ok($('[data-send-also]'));
});

test('a send that failed after the tap brings back the draft alone, not the steps that already started', async () => {
  need();
  const s = server([fx()], { holdMs: 20, onRead: (r) => void (r.state === 'held' && ends(r, 'failed', 'server words')) });
  const { el, $, state } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  assert.ok(await until(() => state() === 'failed'));
  await click(button(el, 'Back to draft'));
  assert.ok(await until(() => state() === 'draft'));
  assert.ok(!$('[data-send-also]') && !button(el, 'Not now'));
  assert.equal(s.approves().length, 1, 'Back to draft never sends');
});

test('an Undo that comes too late says it went out only when the draft says sent', async () => {
  need();
  const s = server([fx()], { holdMs: 9000, onUndo: (r) => void ends(r, 'sending') });
  const { el, state, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  await click(button(el, 'Undo'));
  await until(() => state() === 'sending');
  await settle();
  assert.match(text($('[data-send-hint="note"]')), /Too late to undo\. I’m checking/);
  assert.ok(!/already went out/.test(text(el)));
  ends(s.rows.get('send_mum1'), 'failed', 'Not sent. Check the card and try again.');
  assert.ok(await until(() => state() === 'failed'));
  assert.ok(!/already went out|Too late/.test(text(el)), 'a failed send never reads as sent');
  const s2 = server([fx()], { holdMs: 9000, onUndo: (r) => void ends(r, 'sent') });
  s2.card = m.fx.sendCard({ state: 'doing' });
  const r2 = await mount(m.fx.sendCard());
  await click(button(r2.el, 'Send'));
  await click(button(r2.el, 'Undo'));
  await until(() => r2.state() === 'sent');
  await settle();
  assert.match(text(r2.el), /It already went out\./);
});

test('an Undo that gets no answer stays there to tap again', async () => {
  need();
  let down = true;
  server([fx()], { holdMs: 9000, onUndo: () => (down ? 'down' : null) });
  const { el, state, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  await click(button(el, 'Undo'));
  await until(() => $('[data-send-hint="note"]'));
  assert.match(text($('[data-send-hint="note"]')), /Undo didn’t get through/);
  down = false;
  await click(button(el, 'Undo'));
  assert.ok(await until(() => state() === 'draft'));
});

// ── How it ends when it doesn't go out ──────────────────────────────────────────────────────────

test('unknown says to check the Sent folder above Back to draft, and so does the draft after it', async () => {
  need();
  const s = server([fx({ state: 'unknown', result: "I couldn't tell if it went out. Check your Sent folder before trying again." })]);
  const { el, $, $$, state } = await mount(m.fx.sendCard({ state: 'doing' }));
  assert.equal(state(), 'unknown');
  assert.equal($$('[role="alert"]').length, 1);
  assert.match(text($('[role="alert"]')), /Check your Sent folder before sending again\. ?Back to draft$/);
  assert.ok(!button(el, 'Send'));
  assert.ok(!button(el, 'Try again'), 'it makes a draft, it doesn’t send');
  await click(button(el, 'Back to draft'));
  await until(() => state() === 'draft');
  assert.match(text($('[data-send-hint="check-first"]')), /^Check your Sent folder before sending again\.$/);
  assert.ok($('[data-send-hint="check-first"]').compareDocumentPosition(button(el, 'Send')) & Node.DOCUMENT_POSITION_FOLLOWING);
  assert.equal(s.approves().length, 0, 'Back to draft never sends');
});

test('failed is one alert in our words with Back to draft; expired is calm and brings the draft back', async () => {
  need();
  server([fx({ state: 'failed', result: 'Not sent: Google refused it. Check the addresses and tap Try again.' })]);
  const r1 = await mount(m.fx.sendCard({ state: 'doing' }));
  assert.equal(r1.$$('[role="alert"]').length, 1);
  assert.match(text(r1.$('[role="alert"]')), /Google wouldn’t take it/);
  assert.ok(!/Google refused it/.test(text(r1.el)));
  assert.ok(!button(r1.el, 'Try again'));
  await click(button(r1.el, 'Back to draft'));
  assert.ok(await until(() => r1.state() === 'draft'));
  server([fx({ state: 'expired', result: 'Not sent: the draft expired.' })]);
  const r2 = await mount(m.fx.sendCard());
  assert.equal(r2.state(), 'expired');
  assert.ok(!r2.$('[role="alert"]') && !button(r2.el, 'Send'));
  assert.ok(!button(r2.el, 'Try again'));
  await click(button(r2.el, 'Bring it back'));
  assert.ok(await until(() => r2.state() === 'draft'));
});

test('the daily limit says it is over for today and offers the mail app, with no Send', async () => {
  need();
  const s = server([fx()], { onApprove: () => ({ status: 429, code: 'daily_cap' }) });
  const { el, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  assert.match(text($('[data-problem="cap"]')), /That’s a lot for today.*Send this one yourself, or come back to it tomorrow/);
  assert.ok(!button(el, 'Send') && button(el, 'Open in my mail app') && button(el, 'Not now'));
  assert.ok(!/held|daily_cap|server words|\d+ per day/i.test(text(el)));
  assert.equal(s.approves().length, 1);
});

test('no way to send it from here: the mail app for an email, the calendar file for an invite', async () => {
  need();
  const s = server([fx({ route: 'none' }), { ...clone(m.fx.INVITE_DRAFT), route: 'none' }]);
  const opened = [];
  const real = HTMLAnchorElement.prototype.click;
  HTMLAnchorElement.prototype.click = function () {
    opened.push([this.href.split(':')[0], this.download]);
  };
  URL.createObjectURL ??= () => 'blob:x';
  URL.revokeObjectURL ??= () => {};
  try {
    const r1 = await mount(m.fx.sendCard());
    assert.ok(!button(r1.el, 'Send'));
    assert.match(text(r1.$('[data-send-hint="no-route"]')), /Your mail app sends this one\. Free, no account\./);
    await click(button(r1.el, 'Open in my mail app'));
    assert.deepEqual(opened, [['mailto', '']]);
    assert.match(text(r1.$('[data-send-hint="note"]')), /It goes out when you send it there/);
    // Anything but a mailto: address is never opened.
    s.href = 'javascript:alert(1)';
    await click(button(r1.el, 'Open in my mail app'));
    assert.equal(opened.length, 1);
    const r2 = await mount(m.fx.sendCard({}, 'send_inv1'));
    assert.ok(!button(r2.el, 'Send'));
    await click(button(r2.el, 'Add to my calendar'));
    assert.equal(opened[1][1], 'kwant-invite.ics');
    // Refused at the tap (the route went away since the draft was read).
    server([fx()], { onApprove: () => ({ status: 409, code: 'no_route' }) });
    const r3 = await mount(m.fx.sendCard());
    await click(button(r3.el, 'Send'));
    assert.ok(!button(r3.el, 'Send') && button(r3.el, 'Open in my mail app'));
  } finally {
    HTMLAnchorElement.prototype.click = real;
  }
});

test('Google asking for a new sign-in says so; Reconnect shows only when it leads somewhere', async () => {
  need();
  server([fx()], { onApprove: () => ({ status: 409, code: 'reconnect' }) });
  const r1 = await mount(m.fx.sendCard());
  await click(button(r1.el, 'Send'));
  assert.equal(text(r1.$('[data-problem="reconnect"]')), 'Reconnect Google to send thisNothing went out. Your message is still here.');
  assert.ok(!/ran out/.test(text(r1.el)), 'Google may be turned off or on another account');
  assert.ok(!button(r1.el, 'Reconnect') && button(r1.el, 'Send'));
  let asked = 0;
  const r2 = await mount(m.fx.sendCard(), { onReconnect: () => asked++ });
  await click(button(r2.el, 'Send'));
  await click(button(r2.el, 'Reconnect'));
  assert.equal(asked, 1);
  server([clone(m.fx.INVITE_DRAFT)], { onApprove: () => ({ status: 409, code: 'reconnect' }) });
  const r3 = await mount(m.fx.sendCard({}, 'send_inv1'));
  await click(button(r3.el, 'Send'));
  assert.equal(text(r3.$('[data-problem="reconnect"]')), 'Reconnect Google to send thisNo invite went out. It’s all still here.');
  // The same words when the send itself ended that way, with the draft one tap away.
  server([fx({ state: 'failed', result: 'Not sent: reconnect your Google account.' })]);
  const r4 = await mount(m.fx.sendCard({ state: 'doing' }), { onReconnect: () => asked++ });
  assert.match(text(r4.$('[role="alert"]')), /Reconnect Google to send this ?Nothing went out\. Your message is still here\. ?Reconnect$/);
  assert.ok(button(r4.el, 'Back to draft') && !button(r4.el, 'Try again'));
});

test('a draft whose time is up at the tap (410) offers to bring it back', async () => {
  need();
  const s = server([fx()], { onApprove: (r) => (r.id === 'send_mum1' ? { status: 410, code: 'expired' } : null) });
  const { el, state } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  assert.equal(state(), 'expired');
  await click(button(el, 'Bring it back'));
  assert.ok(await until(() => state() === 'draft'));
  assert.equal(s.approves().length, 1);
});

test('a Send that gets no answer says nothing went out only when the draft still waits, and finds it if it was taken', async () => {
  need();
  const s = server([fx()], { onApprove: () => 'down' });
  const { el, state, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  await until(() => $('[data-send-hint="note"]'));
  assert.match(text($('[data-send-hint="note"]')), /That didn’t get through, and nothing went out/);
  // It arrived after all: the countdown shows, with Undo.
  Object.assign(s.rows.get('send_mum1'), { state: 'held', send_at: new Date(Date.now() + 8000).toISOString() });
  assert.ok(await until(() => state() === 'held'));
  assert.ok(button(el, 'Undo'));
  assert.ok(!$('[data-send-hint="note"]'), 'and it no longer says that nothing went out');
  assert.equal(s.approves().length, 1);
});

/** Moves the draft on the server, tells the card so (as Today does), and waits until the block shows it. */
const moves = async (s, page, card, state) => {
  const late = state === 'held' ? { send_at: new Date(Date.now() + 8000).toISOString() } : {};
  Object.assign(s.rows.get('send_mum1'), { state, ...late });
  page.draw(clone(card));
  assert.ok(await until(() => page.state() === state), `the card shows ${state}`);
  await settle();
};

test('after a Send that got no answer, “nothing went out” stands only while it is a draft: gone once held, going out, unknown or failed', async () => {
  need();
  for (const next of ['held', 'sending', 'unknown', 'failed']) {
    const card = m.fx.sendCard();
    const s = server([fx()], { onApprove: () => 'down' });
    const page = await mount(card);
    await click(button(page.el, 'Send'));
    await until(() => page.$('[data-send-hint="note"]'));
    page.draw(clone(card)); // Still a draft after another look: the line is true, so it stays.
    await wait(40);
    assert.equal(page.state(), 'draft');
    assert.equal(text(page.$('[data-send-hint="note"]')), m.sc.SAY.sendLost);
    assert.ok(button(page.el, 'Send'));
    await moves(s, page, card, next);
    assert.ok(!page.$('[data-send-hint="note"]'), `${next}: the line is gone`);
    assert.doesNotMatch(text(page.el), /nothing went out|Tap Send again/i, next);
    assert.equal(s.approves().length, 1);
  }
});

test('“Nothing went out. I need to know it’s you first.” is gone too once the draft was sent from somewhere else', async () => {
  need();
  for (const next of ['held', 'sending', 'unknown']) {
    const card = m.fx.sendCard();
    const s = server([fx()], { onApprove: () => ({ status: 403, code: 'person' }) });
    const page = await mount(card);
    await click(button(page.el, 'Send'));
    await until(() => page.$('[data-send-hint="note"]'));
    assert.equal(text(page.$('[data-send-hint="note"]')), m.sc.SAY.person);
    await moves(s, page, card, next);
    assert.doesNotMatch(text(page.el), /nothing went out/i, next);
  }
});

test('after an Undo that got no answer, “Tap it again” stands only beside Undo: gone once going out, unknown, failed or cancelled', async () => {
  need();
  for (const next of ['sending', 'unknown', 'failed', 'cancelled']) {
    const card = m.fx.sendCard();
    const s = server([fx()], { holdMs: 9000, onUndo: () => 'down' });
    const page = await mount(card);
    await click(button(page.el, 'Send'));
    await click(button(page.el, 'Undo'));
    await until(() => page.$('[data-send-hint="note"]'));
    page.draw(clone(card)); // Still held after another look: the line and Undo both stay.
    await wait(40);
    assert.equal(page.state(), 'held');
    assert.equal(text(page.$('[data-send-hint="note"]')), m.sc.SAY.undoLost);
    assert.ok(button(page.el, 'Undo'));
    await moves(s, page, card, next);
    assert.ok(!button(page.el, 'Undo'));
    assert.ok(!page.$('[data-send-hint="note"]'), `${next}: the line is gone`);
    assert.doesNotMatch(text(page.el), /Undo didn’t get through|Tap it again/, next);
    // The Undo did work: a screen reader hears it, as the screen says it.
    if (next === 'cancelled') assert.equal(page.live(), 'It didn’t go out.');
  }
});

test('a card that is already settled says it isn’t waiting anymore, with no Send', async () => {
  need();
  server([fx()], { onApprove: () => ({ status: 409, code: 'state' }) });
  const { el, state } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  await until(() => state() === 'gone');
  assert.match(text(el), /isn’t waiting to go out anymore/);
  assert.ok(!button(el, 'Send'));
});

test('when the draft doesn’t load there is no Send; Try again loads it', async () => {
  need();
  let down = true;
  const s = server([fx()], { onRead: () => (down ? 'down' : null) });
  const { el, state, $$ } = await mount(m.fx.sendCard());
  assert.equal(state(), 'error');
  assert.equal($$('[role="alert"]').length, 1);
  assert.ok(!button(el, 'Send') && !button(el, 'Looks good'));
  down = false;
  await click(button(el, 'Try again'));
  assert.ok(await until(() => state() === 'draft'));
  assert.equal(s.approves().length, 0);
});

test('losing the connection after the hold never claims an end, and keeps looking', async () => {
  need();
  let down = false;
  const s = server([fx()], { holdMs: 40, onRead: () => (down ? 'down' : null) });
  const { el, state, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  down = true;
  assert.ok(await until(() => $('[data-problem="lost"]')));
  assert.match(text($('[data-problem="lost"]')), /can’t tell yet if it went out/);
  assert.ok(!button(el, 'Send') && !button(el, 'Undo'));
  down = false;
  ends(s.rows.get('send_mum1'), 'sent');
  assert.ok(await until(() => state() === 'sent'));
});

// ── Which cards, and how they read ──────────────────────────────────────────────────────────────

test('done, gone, never and snoozed cards never show Send, nor does one with an open question', async () => {
  need();
  const s = server([fx()]);
  for (const over of [{ state: 'done' }, { state: 'gone' }, { state: 'never' }, { state: 'snoozed' }, { state: 'noticed' }, { state: 'preparing' }, { uncertain: [{ key: 'day', options: ['Mon', 'Tue'] }] }, { needs: { primary: 'Tell me' } }]) {
    const { el, $ } = await mount(m.fx.sendCard(over));
    assert.ok(!button(el, 'Send') && !$('[data-send-state]'), JSON.stringify(over));
  }
  assert.equal(s.calls.length, 0);
});

test('a card without a draft keeps Looks good', async () => {
  need();
  const s = server([]);
  const card = m.fx.sendCard();
  for (const l of card.lines) delete l.send_id;
  const { el } = await mount(card);
  assert.ok(button(el, 'Looks good') && !button(el, 'Send'));
  assert.equal(s.calls.length, 0);
});

test('reduced motion: the ring stands still and the seconds count in words', async () => {
  need();
  still = true;
  server([fx()], { holdMs: 1900 });
  const { el, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  const ring = $('[data-send-ring]');
  const look = ring.getAttribute('style');
  assert.equal(ring.dataset.sendRing, 'still');
  assert.equal(text($('[data-send-countdown]')), 'Goes out in 2 s');
  assert.ok(await until(() => text($('[data-send-countdown]')) === 'Goes out in 1 s'));
  assert.equal(ring.getAttribute('style'), look);
});

test('the countdown is one role=status that speaks at milestones; the visible seconds are not live', async () => {
  need();
  server([fx()], { holdMs: 9000 });
  const { el, $ } = await mount(m.fx.sendCard());
  await click(button(el, 'Send'));
  assert.equal($('[data-send-live]').getAttribute('role'), 'status');
  assert.ok(!$('[data-send-countdown]').closest('[role="status"], [aria-live]'));
  const said = text($('[data-send-live]'));
  await until(() => /in 8 s/.test(text($('[data-send-countdown]'))), 1500);
  assert.equal(text($('[data-send-live]')), said, 'nothing new is said each second');
});

test('the time of an event: its own zone, named when it isn’t the reader’s, and never a wrong one', () => {
  need();
  const e = { title: 'x', start: '2026-05-04T19:00:00+01:00', end: '2026-05-05T01:00:00+01:00', tz: 'Europe/Lisbon', place: null, guests: [] };
  const now = new Date('2026-04-01T00:00:00Z');
  assert.match(m.sc.whenText(e, now), /^Mon, May 4, 7:00\sPM to Tue, May 5, 1:00\sAM \(Lisbon time\)$/);
  assert.match(m.sc.whenText({ ...e, start: '2026-05-04T19:00:00Z', end: '2026-05-04T20:00:00Z', tz: 'UTC' }, now), /^Mon, May 4, 7:00\sPM to 8:00\sPM$/);
  assert.equal(m.sc.whenText({ ...e, tz: 'Mars/Base' }, now), `${e.start} to ${e.end}`);
  assert.equal(m.sc.clockSkew('Tue, 22 Dec 2026 06:00:01 GMT', Date.parse('2026-12-22T06:00:00Z')), 0);
  assert.equal(m.sc.clockSkew('Tue, 22 Dec 2026 06:01:00 GMT', Date.parse('2026-12-22T06:00:00Z')), 60000);
});
