// kwant Life, life-prep-card-on-today: Today shows the real Prep card with its send block, and what a card does shows on
// Today: the list, the number in the greeting, Done quietly and the one status line. New data never closes a card the
// person is in the middle of. "Not sure" shows its question. The server here answers like today_routes.rs, routes.rs and
// send_routes.rs: same keys, same codes.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/today', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLFormElement', 'HTMLTextAreaElement', 'HTMLAnchorElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'SubmitEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.CSS ??= { escape: (s) => String(s).replace(/[^\w-]/g, (c) => `\\${c}`) };
window.CSS ??= g.CSS;
window.matchMedia = g.matchMedia = (q) => ({ media: q, matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { TodayPage } from './src/components/life/TodayPage';
  export { lifeStore } from './src/life/lifeStore';
  export * as fx from './src/life/sendFixture';
  export * as prep from './src/life/prepFixture';
`);

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await wait(0);
};
const until = async (fn, ms = 2500) => {
  for (const end = Date.now() + ms; Date.now() < end; await wait(5)) if (fn()) return true;
  return false;
};
const clone = (x) => JSON.parse(JSON.stringify(x));
const text = (e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();

// ── A small Life server ─────────────────────────────────────────────────────────────────────────

const trip = (over = {}) => ({ ...clone(m.prep.PREP_READY_TRIP), moment_id: 'lmom_trip', version: 2, state: 'ready', title: 'Your Lisbon trip is ready', uncertain: [], needs: null, changed: null, act_by: '2027-01-05', ...over });
const mum = (over = {}) => ({ ...clone(m.fx.sendCard()), ...over });
/** A card with nothing but its message: no gift line, no calendar item, no reminders. */
const note = (over = {}) => mum({ lines: mum().lines.filter((l) => l.send_id), after_yes: { calendar: 0, reminders: 0, pockets: 0, sends: 1, spends: 0 }, ...over });
/** The same card with its send step in this state, as life_steps has it: `doing` while it goes out, `ready` after Undo. */
const step = (c, state) => ({ ...c, lines: c.lines.map((l) => (l.send_id ? { ...l, state } : l)) });
const ask = (key, options, question) => ({ key, question: question ?? (options.length > 1 ? `Which one is right: ${options.join(' or ')}?` : `Is ${options[0]} right?`), options, quotes: [], held: '' });
const unsure = (uncertain) => trip({ moment_id: 'lmom_unsure', title: 'Your flight home', uncertain });
const NO_APPS = { step: 'done', skipped: [], done_at: '2026-12-20T09:00:00Z', life_on: true, can_quick_connect: { mode: 'none', reason: null }, tiles: [] };

function server(cards, { holdMs = 60_000, sends = [clone(m.fx.EMAIL_DRAFT)], onboarding = null, refuse = {} } = {}) {
  const s = { moments: new Map(cards.map((c) => [c.moment_id, clone(c)])), sends: new Map(sends.map((r) => [r.id, clone(r)])), done: [], calls: [], refuse, hold: null };
  let n = 0;
  const say = (status, data) => ({ ok: status < 300, status, json: async () => clone(data), clone() { return this; } });
  const no = (status, code, more = {}) => say(status, { error: `server words for ${code}`, code, ...more });
  const sendOf = (c) => s.sends.get(c.lines.find((l) => l.send_id)?.send_id);
  s.today = () => {
    const all = [...s.moments.values()];
    const ready = all.filter((c) => c.state === 'ready');
    const sending = all.filter((c) => (c.state === 'accepted' || c.state === 'doing') && sendOf(c) && sendOf(c).state !== 'sent');
    return { on: true, now: '2026-12-22T09:00:00Z', tz: 'Europe/Berlin', hello: { ready: ready.length, handled_today: s.done.length, name: 'Alex', first_time: false, next: null, brag: null }, live: [], ready, sending, coming: [], done_quietly: s.done, budget: { used: 0, max: 5 } };
  };
  const settleSend = (row) => {
    if (row?.state !== 'held' || Date.now() < Date.parse(row.send_at)) return;
    row.state = 'sent';
    const c = [...s.moments.values()].find((x) => x.lines.some((l) => l.send_id === row.id));
    if (c) finish(c, `Sent to ${row.to[0]}`);
  };
  const finish = (c, title) => {
    Object.assign(c, { state: 'done', version: c.version + 1 });
    s.done.unshift({ receipt_id: `rcp_${++n}`, summary: title, undo: 'not_undoable', detail: null });
  };
  g.fetch = window.fetch = async (url, init = {}) => {
    const u = new URL(String(url), 'http://localhost/');
    const method = init.method ?? 'GET';
    const body = init.body ? JSON.parse(init.body) : null;
    s.calls.push({ method, p: u.pathname, body });
    for (const row of s.sends.values()) settleSend(row);
    if (u.pathname === '/api/life/today') {
      const answer = say(200, s.today());
      const data = clone(s.today());
      if (s.hold) await s.hold;
      return { ...answer, json: async () => data };
    }
    if (u.pathname === '/api/life/onboarding') return onboarding ? say(200, onboarding) : no(404, 'not_found');
    const [, id, verb = ''] = u.pathname.match(/^\/api\/life\/moments\/([^/]+)(?:\/(.+))?$/) ?? [];
    if (id) {
      const c = s.moments.get(id);
      if (!c) return no(404, 'not_found');
      if (method === 'GET') return say(200, c);
      if (s.refuse[verb]) return no(s.refuse[verb].status, s.refuse[verb].code, { current_version: c.version });
      if (verb === 'accept') {
        if (body.version !== c.version) return no(409, 'changed', { current_version: c.version });
        finish(c, c.title);
        return say(200, c);
      }
      if (verb === 'not-now') {
        Object.assign(c, { state: 'snoozed', version: c.version + 1 });
        return say(200, c);
      }
      if (verb === 'facts') {
        c.uncertain = c.uncertain.filter((x) => x.key !== body.key);
        c.version += 1;
        return say(200, c);
      }
      if (verb === 'done') {
        for (const l of c.lines) if (s.sends.get(l.send_id)?.state === 'draft') s.sends.get(l.send_id).state = 'cancelled';
        Object.assign(c, { state: 'done', version: c.version + 1 });
        return say(200, c);
      }
      return no(404, 'not_found');
    }
    const [, sid, sverb = ''] = u.pathname.match(/^\/api\/life\/sends\/([^/]+)(?:\/(.+))?$/) ?? [];
    const row = s.sends.get(sid);
    if (!row) return no(404, 'not_found');
    const card = [...s.moments.values()].find((c) => c.lines.some((l) => l.send_id === sid));
    if (method === 'GET') return say(200, row);
    if (sverb === 'approve') {
      if (s.refuse.approve) return no(s.refuse.approve.status, s.refuse.approve.code);
      if (row.state !== 'draft') return no(409, 'already');
      if (body.hash !== row.hash) return no(409, 'changed');
      Object.assign(row, { state: 'held', send_at: new Date(Date.now() + holdMs).toISOString() });
      Object.assign(card, { ...step(card, 'doing'), state: 'accepted', version: card.version + 1 });
      return say(200, { state: 'held', send_at: row.send_at });
    }
    if (sverb === 'undo') {
      if (row.state !== 'held') return no(409, 'too_late');
      const next = { ...clone(row), id: `${row.id}_r${++n}`, state: 'draft', send_at: null };
      row.state = 'cancelled';
      s.sends.set(next.id, next);
      Object.assign(card.lines.find((l) => l.send_id), { send_id: next.id, state: 'ready' });
      return say(200, { state: 'cancelled', draft_id: next.id });
    }
    return no(404, 'not_found');
  };
  s.of = (re) => s.calls.filter((c) => re.test(c.p));
  s.reads = () => s.of(/\/today$/).length;
  return s;
}

let root = null;
test.afterEach(async () => {
  root?.unmount();
  root = null;
  await settle(4);
});
async function mount(props = {}) {
  root?.unmount();
  document.body.innerHTML = '';
  m.lifeStore._reset();
  const el = document.createElement('div');
  document.body.appendChild(el);
  root = m.createRoot(el);
  root.render(m.React.createElement(m.TodayPage, { spaceId: 'spc_1', phone: true, ...props }));
  await until(() => el.querySelector('[data-prep-card], [data-caught-up]'));
  await until(() => !el.querySelector('[data-send-state="loading"]'));
  await settle();
  const card = (id) => el.querySelector(`[data-prep-card="${id}"]`);
  return {
    el,
    card,
    ids: () => [...el.querySelectorAll('[data-prep-card]')].map((c) => c.dataset.prepCard),
    line: () => text(el.querySelector('[data-date-line]')),
    status: () => text(el.querySelector('[data-life-today] > [role="status"]')),
    sent: () => [...el.querySelectorAll('[data-sent-card]')].map((c) => [text(c.querySelector('h3')), text(c.querySelector('p'))]),
    /** Cards and "Sent to" rows, as they stand from top to bottom. */
    order: () => [...el.querySelectorAll('[data-prep-card], [data-sent-card]')].map((c) => c.dataset.prepCard ?? `sent ${c.dataset.sentCard}`),
    send: (id) => card(id)?.querySelector('[data-send-state]')?.dataset.sendState,
  };
}
const button = (el, name) => [...(el?.querySelectorAll('button') ?? [])].find((b) => text(b) === name || b.getAttribute('aria-label') === name);
const click = async (b, what = 'the button') => {
  assert.ok(b, `${what} is there`);
  b.focus();
  b.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
  await settle();
};
const type = async (input, words) => {
  assert.ok(input, 'the text field is there');
  input.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, words);
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await settle(4);
};
/** Sends what the card holds for its Undo time now, as when the phone puts the page away: no 10 second wait here. */
const letGo = async () => {
  window.dispatchEvent(new Event('pagehide'));
  await settle();
};
const news = async () => {
  m.lifeStore.event({ space_id: 'spc_1', moment_id: null, state: null });
  await settle();
};
const sendNow = async (t, id = 'lmom_mum') => {
  assert.ok(await until(() => t.card(id)?.querySelector('[data-send-now]:not([aria-disabled="true"])')), 'Send is there and awake');
  await click(t.card(id).querySelector('[data-send-now]'), 'Send');
};

// ── The real card ───────────────────────────────────────────────────────────────────────────────

test('a ready card on Today has its buttons: Send and Not now with a draft, Looks good, Change and Not now without', async () => {
  const s = server([mum(), trip()]);
  const t = await mount();
  assert.deepEqual(t.ids(), ['lmom_mum', 'lmom_trip'], 'earliest first');
  assert.ok(button(t.card('lmom_mum'), 'Send') && button(t.card('lmom_mum'), 'Not now'));
  for (const name of ['Looks good', 'Change', 'Not now']) assert.ok(button(t.card('lmom_trip'), name), name);
  assert.ok(!button(t.el, 'Edit') && !button(t.el, 'Prepare now'), 'no button without something behind it');
  assert.match(t.line(), /2 things are ready for you/);
  assert.equal(s.of(/approve|accept/).length, 0, 'opening Today approves nothing');
});

test('Send from Today is one approve with the hash on screen, and Undo brings the draft back', async () => {
  const s = server([mum()]);
  const t = await mount();
  await sendNow(t);
  assert.ok(await until(() => t.send('lmom_mum') === 'held'));
  await click(t.card('lmom_mum').querySelector('[data-send-state]') && button(t.card('lmom_mum'), 'Undo'), 'Undo');
  assert.ok(await until(() => t.send('lmom_mum') === 'draft'), 'a draft again');
  assert.deepEqual(s.of(/approve$/).map((c) => c.body.hash), [m.fx.EMAIL_DRAFT.hash]);
  assert.equal(s.of(/undo$/).length, 1);
  await news();
  assert.deepEqual(t.ids(), ['lmom_mum'], 'the draft stays on Today');
});

test('a sent card leaves the list, one row says who got it, and the number and Done quietly follow', async () => {
  server([mum(), trip()], { holdMs: 250 });
  const t = await mount({ phone: false });
  await sendNow(t);
  assert.ok(await until(() => t.ids().join() === 'lmom_trip', 5000), 'the sent card is off the list');
  assert.match(t.status(), /^Sent to /, 'and it was said');
  assert.deepEqual(t.sent().map((r) => r[0]), ['Mum’s birthday'], 'the row names the card, and no longer says it is ready');
  assert.equal(t.sent()[0][1], t.status(), 'with the words the status line said');
  assert.equal(t.el.querySelectorAll('[data-sent-card] button').length, 0, 'nothing to tap on it');
  assert.match(t.line(), /1 thing is ready/, 'and it isn’t counted');
  assert.ok(await until(() => text(t.el.querySelector('[data-done-quietly] li')) === 'Sent to mum@example.com'), 'Done quietly has it');
});

test('opening Today inside the 10 seconds shows the countdown with Undo again, and approves nothing', async () => {
  const s = server([step(mum({ state: 'accepted', version: 5 }), 'doing')], { sends: [{ ...clone(m.fx.EMAIL_DRAFT), state: 'held', send_at: new Date(Date.now() + 8000).toISOString() }] });
  const t = await mount();
  assert.equal(t.send('lmom_mum'), 'held');
  assert.ok(button(t.card('lmom_mum'), 'Undo'));
  assert.equal(s.of(/approve$/).length, 0);
  assert.match(t.line(), /Nothing needs you/, 'a send under way isn’t waiting for a yes');
});

test('an undone draft waits for the person again: 1 thing is ready, and nothing needs them while it goes out', async () => {
  const s = server([mum()]);
  const t = await mount({ phone: false });
  const count = () => text(t.el.querySelector('#life-ready')?.parentElement);
  await sendNow(t);
  assert.ok(await until(() => t.send('lmom_mum') === 'held'));
  assert.match(t.line(), /Nothing needs you/, 'the countdown doesn’t wait for a yes, even before new data');
  assert.equal(count(), 'Ready for you');
  await news();
  assert.match(t.line(), /Nothing needs you/, 'nor after it');
  await click(button(t.card('lmom_mum'), 'Undo'), 'Undo');
  assert.ok(await until(() => t.send('lmom_mum') === 'draft'));
  assert.ok(await until(() => /1 thing is ready/.test(t.line())), t.line());
  assert.equal(count(), 'Ready for you1You just say yes');
  await news();
  assert.match(t.line(), /1 thing is ready/, 'and it stays that way with new data');
  await sendNow(t);
  assert.ok(await until(() => t.send('lmom_mum') === 'held'));
  assert.match(t.line(), /Nothing needs you/, 'sent again');
  assert.equal(s.of(/approve$/).length, 2);
});

test('opening Today later still counts a draft that was undone or didn’t go through', async () => {
  for (const [state, row] of [['ready', {}], ['failed', { state: 'failed', result: 'I couldn’t reach Gmail' }]]) {
    server([step(mum({ state: 'accepted', version: 5 }), state)], { sends: [{ ...clone(m.fx.EMAIL_DRAFT), ...row }] });
    const t = await mount();
    assert.equal(t.send('lmom_mum'), row.state ?? 'draft');
    assert.match(t.line(), /1 thing is ready/, state);
    assert.equal(t.status(), '1 thing is ready', state);
  }
});

test('after Undo a card with only a message can be let go: Don’t send it', async () => {
  const s = server([note(), trip()]);
  const t = await mount();
  assert.ok(button(t.card('lmom_mum'), 'Not now') && !button(t.card('lmom_mum'), 'Don’t send it'), 'before the yes there is Not now');
  await sendNow(t);
  assert.ok(await until(() => t.send('lmom_mum') === 'held'));
  await click(button(t.card('lmom_mum'), 'Undo'), 'Undo');
  assert.ok(await until(() => button(t.card('lmom_mum'), 'Don’t send it')));
  assert.ok(!button(t.card('lmom_mum'), 'Not now'), 'the server takes no Not now after a yes');
  await click(button(t.card('lmom_mum'), 'Don’t send it'), 'Don’t send it');
  assert.ok(await until(() => t.ids().join() === 'lmom_trip'), 'the card is off the list');
  assert.equal(s.of(/lmom_mum\/done$/).length, 1);
  assert.equal(t.status(), 'OK, I won’t send it.');
  assert.match(t.line(), /1 thing is ready/);
  assert.deepEqual(t.sent(), [], 'nothing went out, so no row says so');
  assert.ok(t.card('lmom_trip').contains(document.activeElement), 'focus is on the next card');
  assert.ok(![...s.sends.values()].some((r) => r.state !== 'cancelled'), 'and no draft is left');
});

test('Don’t send it is there when Today is opened again, and never on a card whose other steps go ahead', async () => {
  server([step(note({ state: 'accepted', version: 5 }), 'ready')]);
  let t = await mount();
  assert.ok(button(t.card('lmom_mum'), 'Send') && button(t.card('lmom_mum'), 'Don’t send it'));
  server([step(mum({ state: 'accepted', version: 5 }), 'ready')]);
  t = await mount();
  assert.ok(button(t.card('lmom_mum'), 'Send') && !button(t.card('lmom_mum'), 'Don’t send it'), 'Done would take its reminders back');
});

test('the Sent to row stays where the card was until Today is opened again, and focus skips it', async () => {
  const first = trip({ moment_id: 'lmom_first', act_by: '2026-12-23' });
  const s = server([first, mum(), trip()], { holdMs: 250 });
  let t = await mount();
  assert.deepEqual(t.order(), ['lmom_first', 'lmom_mum', 'lmom_trip']);
  await sendNow(t);
  assert.ok(await until(() => t.order().join() === 'lmom_first,sent lmom_mum,lmom_trip', 5000), t.order().join());
  assert.ok(t.card('lmom_trip').contains(document.activeElement), 'focus is on the next card');
  s.moments.set('lmom_new', trip({ moment_id: 'lmom_new', act_by: '2026-12-22' }));
  await news();
  assert.ok(await until(() => t.order().join() === 'lmom_new,lmom_first,sent lmom_mum,lmom_trip'), t.order().join());
  s.moments.delete('lmom_trip');
  await news();
  assert.ok(await until(() => t.order().join() === 'lmom_new,lmom_first,sent lmom_mum'), t.order().join());
  t = await mount();
  assert.deepEqual(t.order(), ['lmom_new', 'lmom_first'], 'opened again, it is only in Done quietly');
});

test('when the last card is sent, its row stands above All caught up', async () => {
  server([mum()], { holdMs: 250 });
  const t = await mount();
  await sendNow(t);
  assert.ok(await until(() => t.sent().length === 1, 5000));
  const caught = t.el.querySelector('[data-caught-up]');
  assert.ok(caught, 'All caught up');
  assert.ok(t.el.querySelector('[data-sent-card]').compareDocumentPosition(caught) & Node.DOCUMENT_POSITION_FOLLOWING);
  assert.equal(t.el.querySelector('#life-ready'), null, 'no Ready for you with nothing in it');
  assert.equal(document.activeElement?.tagName, 'H1');
});

test('the labels of a draft can wrap, so large text never runs them into the address', async () => {
  server([mum()]);
  const t = await mount();
  const labels = [...t.card('lmom_mum').querySelectorAll('[data-send-content] dt')];
  assert.deepEqual(labels.map(text), ['To', 'Cc', 'Subject']);
  for (const dt of labels) {
    assert.match(dt.parentElement.className, /\bflex-wrap\b/);
    assert.doesNotMatch(dt.parentElement.className, /grid-cols-\[\d+px/, 'no label column in pixels');
    assert.match(dt.className, /\bw-16\b/);
  }
});

// ── What a card does shows on Today ─────────────────────────────────────────────────────────────

test('Looks good on one card: list, number and Done quietly follow, and the other card keeps its typed text', async () => {
  const s = server([trip(), unsure([ask('back', ['14:05', '14:55'])])]);
  const t = await mount({ phone: false });
  await click(button(t.card('lmom_unsure'), 'Neither'), 'Neither');
  const field = t.card('lmom_unsure').querySelector('form input');
  await type(field, 'It is 15:10');
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  assert.ok(button(t.card('lmom_trip'), 'Undo'));
  assert.equal(s.of(/accept$/).length, 0, 'nothing is done while Undo is there');
  await letGo();
  assert.ok(await until(() => t.ids().join() === 'lmom_unsure'), 'the card is off the list');
  assert.equal(s.of(/accept$/).length, 1);
  assert.match(t.line(), /1 thing is ready/);
  assert.ok(await until(() => text(t.el.querySelector('[data-done-quietly] li')) === 'Your Lisbon trip is ready'), 'Done quietly has it');
  assert.equal(t.card('lmom_unsure').querySelector('form input'), field, 'the same field');
  assert.equal(field.value, 'It is 15:10');
});

test('Not now takes the card off the list and the number follows', async () => {
  const s = server([trip(), mum({ act_by: '2027-02-01' })]);
  const t = await mount();
  await click(button(t.card('lmom_trip'), 'Not now'), 'Not now');
  const pick = [...document.querySelectorAll('[role="menuitem"]')][0];
  await click(pick, 'the first choice under Not now');
  await letGo();
  assert.ok(await until(() => t.ids().join() === 'lmom_mum'), 'the card is off the list');
  assert.equal(s.of(/not-now$/).length, 1);
  assert.match(t.line(), /1 thing is ready/);
});

test('Change on Today: a line left out goes along with Looks good, and the card leaves', async () => {
  const s = server([trip()]);
  const t = await mount();
  await click(button(t.card('lmom_trip'), 'Change'), 'Change');
  const box = t.card('lmom_trip').querySelector('[role="checkbox"], input[type="checkbox"]');
  await click(box, 'a line to tick off');
  await news();
  assert.equal(t.card('lmom_trip').querySelector('[role="checkbox"], input[type="checkbox"]'), box, 'new data doesn’t close Change');
  await click(button(t.card('lmom_trip'), 'Save changes'), 'Save changes');
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  await letGo();
  assert.ok(await until(() => t.ids().length === 0));
  assert.equal(s.of(/accept$/)[0].body.left_out.length, 1);
  assert.match(t.line(), /Nothing needs you/);
});

test('what a card says goes to Today’s one status line, and is there once', async () => {
  server([mum(), trip()]);
  const t = await mount();
  assert.equal(t.el.querySelectorAll('[aria-live], [role="status"]').length, 1, 'one status line on the page');
  assert.equal(t.status(), '2 things are ready');
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  assert.match(t.status(), /accepted\. Undo for 10 seconds\.$/);
  await sendNow(t);
  assert.ok(await until(() => /seconds to undo/.test(t.status())), 'the countdown is said there too');
  assert.equal(t.el.querySelectorAll('[aria-live], [role="status"]').length, 1);
});

test('when a card leaves, focus goes to the next card, and to the heading after the last one', async () => {
  server([trip(), trip({ moment_id: 'lmom_trip2', title: 'Your Porto trip is ready', act_by: '2027-02-05' })]);
  const t = await mount();
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  assert.equal(text(document.activeElement), 'Undo');
  await letGo();
  assert.ok(await until(() => t.ids().join() === 'lmom_trip2'));
  assert.ok(t.card('lmom_trip2').contains(document.activeElement), 'on the next card');
  await click(button(t.card('lmom_trip2'), 'Looks good'), 'Looks good');
  await letGo();
  assert.ok(await until(() => t.ids().length === 0));
  assert.equal(document.activeElement?.tagName, 'H1');
});

// ── New data ────────────────────────────────────────────────────────────────────────────────────

test('new data while one card counts down and another has typed text: nothing is lost and focus stays', async () => {
  const s = server([mum(), unsure([ask('back', ['14:05', '14:55'])])]);
  const t = await mount();
  await sendNow(t);
  assert.ok(await until(() => t.send('lmom_mum') === 'held'));
  await click(button(t.card('lmom_unsure'), 'Neither'), 'Neither');
  const field = t.card('lmom_unsure').querySelector('form input');
  await type(field, 'It is 15:10');
  s.moments.set('lmom_new', trip({ moment_id: 'lmom_new', act_by: '2026-12-23' }));
  await news();
  assert.ok(await until(() => t.ids().includes('lmom_new')), 'the new card is there');
  assert.deepEqual(t.ids(), ['lmom_mum', 'lmom_unsure', 'lmom_new'], 'and nothing moved under the person');
  assert.equal(document.activeElement, field, 'focus stays in the field');
  assert.equal(field.value, 'It is 15:10');
  assert.equal(t.send('lmom_mum'), 'held');
  assert.ok(button(t.card('lmom_mum'), 'Undo'));
  assert.equal(s.of(/approve$/).length, 1);
});

test('a card the server let go stays while the person types in it, and leaves once they stop', async () => {
  const s = server([unsure([ask('back', ['14:05', '14:55'])]), trip()]);
  const t = await mount();
  await click(button(t.card('lmom_unsure'), 'Neither'), 'Neither');
  await type(t.card('lmom_unsure').querySelector('form input'), 'It is');
  s.moments.delete('lmom_unsure');
  await news();
  assert.ok(t.card('lmom_unsure'), 'it isn’t closed under the person');
  await click(button(t.card('lmom_unsure'), 'Cancel'), 'Cancel');
  assert.ok(await until(() => t.ids().join() === 'lmom_trip'));
});

test('an answer from before the tap doesn’t bring the card back', async () => {
  const s = server([trip()]);
  const t = await mount();
  let open;
  s.hold = new Promise((r) => (open = r));
  await news();
  s.hold = null;
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  await letGo();
  assert.ok(await until(() => t.ids().length === 0));
  open();
  await settle(20);
  assert.deepEqual(t.ids(), []);
});

test('a card that is out of date loads again and says so', async () => {
  const s = server([trip()]);
  const t = await mount();
  Object.assign(s.moments.get('lmom_trip'), { version: 3, title: 'Your Lisbon trip moved to Friday' });
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  await letGo();
  assert.ok(await until(() => text(t.card('lmom_trip')).includes('moved to Friday')), 'the new card is on screen');
  assert.ok(s.of(/moments\/lmom_trip$/).length >= 1, 'read again');
  assert.equal(s.moments.get('lmom_trip').state, 'ready', 'nothing was accepted');
  assert.ok(button(t.card('lmom_trip'), 'Looks good'));
});

test('a card that changes during the Undo time: Looks good carries the version the person read, and the new card is shown', async () => {
  const changes = { 'new details': {}, 'a new question': { uncertain: [ask('back', ['14:05', '14:55'])] } };
  for (const [what, over] of Object.entries(changes)) {
    const s = server([trip()]);
    const t = await mount();
    await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
    Object.assign(s.moments.get('lmom_trip'), { version: 3, title: 'Your Lisbon trip moved to Friday', ...over });
    const reads = s.reads();
    await news();
    assert.ok(await until(() => s.reads() > reads && text(t.card('lmom_trip')).includes('moved to Friday')), `${what}: Today has the new version during the wait`);
    assert.equal(s.of(/accept$/).length, 0, `${what}: still inside the Undo time`);
    await letGo();
    assert.deepEqual(s.of(/accept$/).map((c) => c.body.version), [2], `${what}: the yes is for the card that was tapped`);
    assert.equal(s.moments.get('lmom_trip').state, 'ready', `${what}: nothing was accepted`);
    assert.ok(await until(() => button(t.card('lmom_trip'), over.uncertain ? 'Neither' : 'Looks good')), `${what}: the new card is open for an answer`);
    assert.match(text(t.card('lmom_trip')), /moved to Friday.*This card changed while you looked\. Here is the new one\./, `${what}: and it says why`);
    assert.match(t.line(), /1 thing is ready/, `${what}: it waits for the person again`);
  }
});

test('Looks good and Not now take the card out of the number at once, and Undo puts it back', async () => {
  server([trip(), trip({ moment_id: 'lmom_trip2', title: 'Your Porto trip is ready', act_by: '2027-02-05' })]);
  const t = await mount();
  const count = () => text(t.el.querySelector('#life-ready')?.parentElement);
  assert.match(t.line(), /2 things are ready/);
  await click(button(t.card('lmom_trip'), 'Looks good'), 'Looks good');
  assert.match(t.line(), /1 thing is ready/, 'a folded card doesn’t wait for a yes');
  assert.match(t.status(), /accepted\. Undo for 10 seconds\.$/, 'the status line keeps what the card said');
  await click(button(t.card('lmom_trip2'), 'Not now'), 'Not now');
  await click(document.querySelector('[role="menuitem"]'), 'the first choice under Not now');
  assert.ok(await until(() => /Nothing needs you/.test(t.line())), t.line());
  assert.equal(count(), 'Ready for you');
  await news();
  assert.match(t.line(), /Nothing needs you/, 'nor after new data');
  await click(button(t.card('lmom_trip'), 'Undo'), 'Undo');
  assert.match(t.line(), /1 thing is ready/, 'back after Undo');
});

test('Reconnect opens Your apps, and Back to Today finds everything as it was', async () => {
  const s = server([mum(), unsure([ask('back', ['14:05', '14:55'])])], { onboarding: NO_APPS, refuse: { approve: { status: 409, code: 'reconnect' } } });
  const t = await mount();
  await click(button(t.card('lmom_unsure'), 'Neither'), 'Neither');
  await type(t.card('lmom_unsure').querySelector('form input'), 'It is 15:10');
  await sendNow(t);
  assert.ok(await until(() => button(t.card('lmom_mum'), 'Reconnect')), 'the card offers Reconnect');
  await click(button(t.card('lmom_mum'), 'Reconnect'), 'Reconnect');
  const apps = t.el.querySelector('[data-life-onboarding="apps"]');
  assert.ok(apps, 'Your apps is open');
  assert.equal(apps.querySelectorAll('[data-ob-primary], [data-ob-quiet]').length, 0, 'only this step, no Next and no Skip');
  s.refuse = {};
  await click(button(apps, 'Back to Today'), 'Back to Today');
  assert.ok(!t.el.querySelector('[data-life-onboarding]'));
  assert.equal(s.calls.filter((c) => c.method === 'PUT').length, 0, 'nothing about Get to know you changed');
  assert.equal(t.card('lmom_unsure').querySelector('form input').value, 'It is 15:10');
  assert.ok(t.card('lmom_mum').contains(document.activeElement), 'back on the card it came from');
  assert.ok(await until(() => !button(t.card('lmom_mum'), 'Reconnect')), 'and Send is offered again');
});

// ── Not sure ────────────────────────────────────────────────────────────────────────────────────

/** The question as the person sees it, and the group it names. */
const question = (card) => {
  const group = card.querySelector('[role="group"][aria-labelledby]');
  assert.ok(group, 'the answers are a group named by text on screen');
  const by = document.getElementById(group.getAttribute('aria-labelledby'));
  assert.ok(by && !/sr-only/.test(by.className), 'the question is visible text');
  assert.ok(by.compareDocumentPosition(group) & Node.DOCUMENT_POSITION_FOLLOWING, 'it stands above the buttons');
  return { says: text(by), answers: [...group.querySelectorAll('button')].map(text), of: text(card.querySelector('[data-question-count]')) };
};

test('Not sure with one value asks if it is right: Yes and No', async () => {
  const s = server([unsure([ask('back', ['14:05'])])]);
  const t = await mount();
  assert.deepEqual(question(t.card('lmom_unsure')), { says: 'Is 14:05 right?', answers: ['Yes, 14:05', 'No'], of: '' });
  await click(button(t.card('lmom_unsure'), 'Yes, 14:05'));
  assert.deepEqual(s.of(/facts$/).map((c) => c.body), [{ key: 'back', value: '14:05' }]);
  assert.ok(await until(() => button(t.card('lmom_unsure'), 'Looks good')), 'the card is ready for a yes');
  assert.ok(t.card('lmom_unsure').contains(document.activeElement), 'focus stays on the card');
});

test('Not sure with two values asks which one is right', async () => {
  server([unsure([ask('back', ['14:05', '14:55'])])]);
  const t = await mount();
  assert.deepEqual(question(t.card('lmom_unsure')), { says: 'Which one is right: 14:05 or 14:55?', answers: ['14:05', '14:55', 'Neither'], of: '' });
});

test('Not sure with three values says None of these', async () => {
  server([unsure([ask('back', ['14:05', '14:55', '15:20'])])]);
  const t = await mount();
  assert.deepEqual(question(t.card('lmom_unsure')).answers, ['14:05', '14:55', '15:20', 'None of these']);
});

test('Not sure with four questions asks one at a time and says which one it is', async () => {
  server([unsure([ask('a', ['14:05', '14:55']), ask('b', ['Gate 4']), ask('c', ['May 7', 'May 8']), ask('d', ['LIS', 'OPO'])])]);
  const t = await mount();
  assert.deepEqual(question(t.card('lmom_unsure')), { says: 'Which one is right: 14:05 or 14:55?', answers: ['14:05', '14:55', 'Neither'], of: '1 of 4' });
  await click(button(t.card('lmom_unsure'), '14:55'));
  assert.ok(await until(() => text(t.card('lmom_unsure').querySelector('[data-question-count]')) === '2 of 4'));
  assert.deepEqual(question(t.card('lmom_unsure')), { says: 'Is Gate 4 right?', answers: ['Yes, Gate 4', 'No'], of: '2 of 4' });
  assert.equal(text(document.activeElement), 'Yes, Gate 4', 'focus is on the next question’s first answer');
});

test('Neither and No open the field with the hint and focus in it, and the words answer that question', async () => {
  for (const [options, no] of [[['14:05', '14:55'], 'Neither'], [['14:05'], 'No']]) {
    const s = server([unsure([ask('back', options)])]);
    const t = await mount();
    await click(button(t.card('lmom_unsure'), no), no);
    const field = t.card('lmom_unsure').querySelector('form input');
    assert.equal(document.activeElement, field, `${no}: focus is in the field`);
    assert.equal(field.placeholder, 'What’s the right one?');
    assert.equal(field.getAttribute('aria-label'), 'What’s the right one?');
    assert.ok(text(t.card('lmom_unsure').querySelector('[data-question]')).endsWith('?'), 'the question stays on screen');
    await type(field, '15:10');
    field.form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await settle();
    assert.deepEqual(s.of(/facts$/).map((c) => c.body), [{ key: 'back', value: '15:10' }]);
  }
});
