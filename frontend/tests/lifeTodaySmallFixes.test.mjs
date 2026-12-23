// kwant Life, life-today-small-fixes: Today and Settings › Life say only what the server can keep. The page fills its
// area, Coming up says when a card will be ready, the text box sends (or isn't there), an empty Today names the apps it
// watches, large text wraps, "You just say yes" goes when a card asks, errors speak the server's sentence, and Reconnect
// promises no later step. Every answer below has the shape of today_routes.rs, tell_routes.rs and life_sources.rs.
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
  export { LifeSettings } from './src/components/life/LifeSettings';
  export { lifeStore } from './src/life/lifeStore';
  export * as st from './src/life/settings';
  export * as ob from './src/life/onboarding';
  export * as fx from './src/life/fixture';
  export * as prep from './src/life/prepFixture';
`);

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (n = 14) => {
  for (let i = 0; i < n; i++) await wait(0);
};
const clone = (x) => JSON.parse(JSON.stringify(x));
/** Not on the page. Never `assert.equal(element, null)`: when that fails it prints the whole page tree and runs out of memory. */
const gone = (e, msg) => assert.ok(!e, msg ?? 'it isn’t on the page');
const text = (e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();

// ── A small Life server ─────────────────────────────────────────────────────────────────────────

const APP_PAGE = { status: 200, page: true }; // what an unknown /api path answers: the app's own index.html
const ONBOARDING = { step: 'done', skipped: [], done_at: '2026-12-10T09:00:00Z', started_at: '2026-12-10T08:50:00Z', later_at: null, first_read_at: null, life_on: true, can_quick_connect: { mode: 'composio', reason: null }, tiles: [] };
const source = (kind, over = {}) => ({ id: `src_${kind}`, kind, label: kind, enabled: true, last_sync_at: null, last_status: 'ok', last_error: null, ...over });
/** hello as the server sends it: no name, no brag, no next. */
const hello = (over = {}) => ({ ready: 0, handled_today: 0, first_time: false, ...over });
const day = (over = {}) => ({ on: true, now: '2026-12-14T13:30:00Z', tz: 'Europe/Berlin', hello: hello(), live: [], ready: [], sending: [], coming: [], done_quietly: [], budget: { used: 0, max: 3 }, ...over });

let open = [];
test.afterEach(() => {
  for (const r of open) r.unmount();
  open = [];
  localStorage.clear();
});

function serve({ today = day(), onboarding = ONBOARDING, sources = [], facts = [{ key: 'name', value: 'Alex' }], tell = { status: 200, body: { signals: [{ signal_id: 'sig_1', moment_id: 'lmom_1' }] } }, hold = null } = {}) {
  const s = { calls: [], today, tell, hold };
  const say = (status, data, page = false) => ({ ok: status < 300, status, json: async () => (page ? JSON.parse('<!doctype html>') : clone(data)), clone() { return this; } });
  g.fetch = window.fetch = async (url, init = {}) => {
    const u = new URL(String(url), 'http://localhost/');
    const method = init.method ?? 'GET';
    s.calls.push({ method, p: u.pathname, body: init.body ? JSON.parse(init.body) : null });
    if (u.pathname === '/api/life/today') return say(200, s.today);
    if (u.pathname === '/api/life/onboarding') return onboarding ? say(200, onboarding) : say(200, null, true);
    if (u.pathname === '/api/life/sources') return sources ? say(200, { sources }) : say(500, { error: 'internal', message: 'Something broke.' });
    if (u.pathname === '/api/life/about') return say(200, { facts });
    if (u.pathname === '/api/life/tell') {
      if (s.tell === APP_PAGE) return say(200, null, true);
      if (method === 'GET') return say(405, {});
      if (s.hold) await s.hold;
      return say(s.tell.status, s.tell.body);
    }
    return say(200, null, true);
  };
  return s;
}

async function mount(props = {}) {
  document.body.innerHTML = '';
  m.lifeStore._reset();
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = m.createRoot(el);
  open.push(root);
  root.render(m.React.createElement(m.TodayPage, { spaceId: 'spc_1', phone: true, onOpenSettings: () => {}, ...props }));
  await settle(30);
  const q = (x) => el.querySelector(x);
  const qa = (x) => [...el.querySelectorAll(x)];
  return { el, q, qa, text: () => text(el), btn: (t) => qa('button').find((b) => text(b) === t), box: () => q('input[placeholder="Tell kwant what’s coming"]'), note: () => text(q('[data-tell-note]')), empty: () => q('[data-life-empty]') };
}
const click = async (b) => {
  assert.ok(b, 'the button is there');
  b.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  await settle();
};
async function say(t, words) {
  const input = t.box();
  assert.ok(input, 'the text box is there');
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(input, words);
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  input.closest('form').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await settle();
}

// ── 1 Width ─────────────────────────────────────────────────────────────────────────────────────

test('1: Today fills its area on the desktop, and so does Your apps', async () => {
  serve({ today: clone(m.fx.LIFE_TODAY) });
  const t = await mount({ phone: false });
  for (const c of ['w-full', 'min-w-0', 'flex-1']) assert.ok(t.q('[data-life-today]').classList.contains(c), c);
});

// ── 2 Coming up ─────────────────────────────────────────────────────────────────────────────────

const checkup = { moment_id: 'lmom_c', kind: 'appointment', date: '2026-12-19', title: 'Checkup, Dr. Weber', state: 'later', people: [], note: 'Bring the last results', ready_on: '2026-12-18' };
const row = (t, id = 'lmom_c') => t.q(`[data-coming="${id}"]`);

test('2: from a server that prepares cards, Coming up says when, under the title, and nothing at the right', async () => {
  serve({ today: day({ prepares: true, coming: [checkup, { ...checkup, moment_id: 'lmom_same', ready_on: checkup.date, note: null }] }) });
  const t = await mount();
  const lines = [...row(t).querySelectorAll('p')];
  assert.deepEqual(lines.map(text), ['Checkup, Dr. Weber', 'Bring the last results', 'I’ll have it ready by Dec 18']);
  assert.equal(lines[2].className, lines[1].className, 'the same style as the note');
  assert.equal(text(row(t)), '19Checkup, Dr. WeberBring the last resultsI’ll have it ready by Dec 18', 'no date at the right');
  assert.equal(text(row(t, 'lmom_same')), '19Checkup, Dr. Weber', 'ready on the day itself: no second date');
});

test('2: from a server that can’t prepare cards, only the event’s day', async () => {
  serve({ today: day({ coming: [checkup], hello: hello({ next: { title: 'Checkup', ready_on: '2026-12-18' } }) }) });
  const t = await mount();
  assert.equal(text(row(t)), '19Checkup, Dr. WeberBring the last results');
  assert.doesNotMatch(t.text(), /Dec 18|ready by/, 'no promise anywhere on the page');
  assert.match(text(t.q('[data-caught-up]')), /Next up: Checkup\. I’ll only nudge you/);
});

test('2: the caught-up card says "ready by"', async () => {
  serve({ today: { ...clone(m.fx.LIFE_TODAY_CAUGHT_UP), prepares: true } });
  const t = await mount();
  assert.match(text(t.q('[data-caught-up]')), /Next up: Anna’s gift ideas, ready by Dec 16\./);
});

// ── 3 The text box ──────────────────────────────────────────────────────────────────────────────

test('3: the text box sends, says so, empties and reads Today again', async () => {
  let go;
  const s = serve({ today: day({ coming: [checkup] }), hold: new Promise((r) => (go = r)) });
  const t = await mount();
  await say(t, '  Dentist Thursday 15:30 ');
  assert.deepEqual(s.calls.filter((c) => c.method === 'POST'), [{ method: 'POST', p: '/api/life/tell', body: { text: 'Dentist Thursday 15:30' } }]);
  assert.equal(t.note(), 'Sending…');
  assert.ok(t.box().readOnly, 'the words can’t change on their way');
  t.box().closest('form').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.equal(s.calls.filter((c) => c.method === 'POST').length, 1, 'sent once');
  const reads = s.calls.filter((c) => c.p === '/api/life/today').length;
  go();
  await settle();
  assert.equal(t.note(), 'Got it. I added it.', 'no promise to prepare from a server that can’t');
  assert.equal(t.box().value, '');
  assert.equal(s.calls.filter((c) => c.p === '/api/life/today').length, reads + 1);
  assert.ok(t.qa('[aria-live="polite"]').some((x) => text(x) === 'Got it. I added it.'), 'read out');
});

test('3: a server that prepares cards may promise it', async () => {
  serve({ today: day({ prepares: true, coming: [checkup] }) });
  const t = await mount();
  await say(t, 'Dentist Thursday 15:30');
  assert.equal(t.note(), 'Got it. I’ll prepare it and show you here.');
});

test('3: something noted without a card: no promise to prepare one, also from a server that prepares cards', async () => {
  const s = serve({ today: day({ prepares: true, coming: [checkup] }), tell: { status: 200, body: { signals: [{ signal_id: 'sig_1', moment_id: null }] } } });
  const t = await mount();
  await say(t, 'Dentist Thursday 15:30');
  assert.equal(t.note(), 'Got it. I added it.');
  assert.equal(t.box().value, '');
  s.tell = { status: 200, body: { signals: [{ signal_id: 'sig_2', moment_id: null }, { signal_id: 'sig_3', moment_id: 'lmom_3' }] } };
  await say(t, 'Dentist Thursday 15:30, and Anna’s birthday on Friday');
  assert.equal(t.note(), 'Got it. I’ll prepare it and show you here.', 'one of the two gets a card');
});

test('3: a failed send keeps the words and says the server’s sentence', async () => {
  const s = serve({ today: day({ coming: [checkup] }), tell: { status: 503, body: { error: 'I can’t read that right now. Try again in a minute.', code: 'read_later' } } });
  const t = await mount();
  await say(t, 'Dentist Thursday 15:30');
  assert.equal(t.note(), 'I can’t read that right now. Try again in a minute.');
  assert.equal(t.box().value, 'Dentist Thursday 15:30');
  assert.ok(!t.box().readOnly);
  s.tell = { status: 200, body: { signals: [] } };
  await say(t, 'Dentist some day');
  assert.match(t.note(), /^I couldn’t find a day in that\./, 'nothing found is not "Got it"');
  assert.equal(t.box().value, 'Dentist some day');
});

test('3: no connection: the words stay', async () => {
  serve({ today: day({ coming: [checkup] }) });
  const t = await mount();
  const real = g.fetch;
  g.fetch = window.fetch = async (url, init) => (String(url).startsWith('/api/life/tell') ? Promise.reject(new TypeError('Failed to fetch')) : real(url, init));
  await say(t, 'Dentist Thursday 15:30');
  assert.equal(t.note(), 'That didn’t go through. Try again.');
  assert.equal(t.box().value, 'Dentist Thursday 15:30');
});

test('3: a server without the route: no box, no examples, and no sentence that asks to be told', async () => {
  for (const today of [day(), day({ hello: hello({ first_time: true }) }), day({ live: [{ ...clone(m.fx.LIFE_DENTIST_LIVE) }] })]) {
    serve({ today, onboarding: null, tell: APP_PAGE });
    const t = await mount();
    gone(t.box());
    gone(t.q('form'));
    gone(t.btn('Dentist Thursday 15:30'));
    assert.doesNotMatch(t.text(), /\btell\b/i);
  }
});

test('3: the route turns out to be missing on the way: the box goes, the words don’t', async () => {
  const s = serve({ today: day({ coming: [checkup] }) });
  const t = await mount();
  s.tell = APP_PAGE;
  await say(t, 'Dentist Thursday 15:30');
  gone(t.box());
  assert.equal(t.note(), 'I can’t take notes here yet. You wrote: “Dentist Thursday 15:30”');
});

test('3: the leave-now strip has Go and no Running late: a note without a day adds nothing', async () => {
  for (const phone of [true, false]) {
    serve({ today: day({ live: [clone(m.fx.LIFE_DENTIST_LIVE)] }) });
    const t = await mount({ phone });
    const strip = t.q('[data-live-strip]');
    assert.ok(strip, 'the strip is there');
    assert.ok(t.box(), 'so is the text box');
    assert.deepEqual([...strip.querySelectorAll('a, button')].map(text), ['Go']);
    assert.doesNotMatch(t.text(), /running late/i);
  }
});

// ── 4 Settings › Life ───────────────────────────────────────────────────────────────────────────

test('4: Settings › Life is open, without the one control that has no route yet', async () => {
  assert.equal(m.st.lifeApi.ready, true);
  serve();
  Object.assign(m.st.lifeSettingsSource, { get: async () => m.st.parseLifeSettings({ on: true }) });
  document.body.innerHTML = '<div></div>';
  const root = m.createRoot(document.body.firstChild);
  open.push(root);
  root.render(m.React.createElement(m.LifeSettings, { spaceId: 'spc_1', phone: false }));
  await settle(30);
  const kinds = [...document.querySelectorAll('[data-life-group="prepares"] [role="switch"]')].map((x) => x.getAttribute('aria-label'));
  assert.deepEqual(kinds, ['Trips', 'My birthday', 'Friends’ birthdays', 'Appointments', 'Renewals and trials', 'Returns']);
});

// ── 5 Empty Today ───────────────────────────────────────────────────────────────────────────────

test('5: something connected: nothing needs you, and only the apps that are really read', async () => {
  const names = async (sources) => {
    serve({ sources });
    const t = await mount();
    assert.equal(text(t.empty()?.querySelector('h2')), 'Nothing needs you, Alex');
    gone(t.btn('Connect a calendar'));
    return text(t.empty().querySelector('h2 + p'));
  };
  assert.equal(await names([source('composio_gmail'), source('composio_calendar', { last_status: null })]), 'I’m watching your calendar and Gmail. Tell me one thing if it’s not there.');
  assert.equal(await names([source('ics', { label: 'Google Calendar · …a3f9' })]), 'I’m watching your calendar. Tell me one thing if it’s not there.');
  assert.equal(await names([source('ics', { label: 'Todoist' }), source('mailbox'), source('composio_outlook_mail'), source('people')]), 'I’m watching Outlook, your mailbox and Todoist. Tell me one thing if it’s not there.');
  assert.equal(await names([source('composio_gmail', { last_status: 'reconnect' }), source('ics')]), 'I’m watching your calendar. Tell me one thing if it’s not there.', 'an ended sign-in isn’t watched');
  assert.equal(await names([source('composio_gmail', { last_status: 'waiting' }), source('ics')]), 'I’m watching your calendar. Tell me one thing if it’s not there.', 'an app whose reads are used up isn’t watched');
});

test('5: every app waits for its next reads: it doesn’t claim to watch anything', async () => {
  serve({ sources: [source('composio_gmail', { last_status: 'waiting' })] });
  const t = await mount();
  assert.doesNotMatch(text(t.empty()), /watching|Nothing needs you/);
  assert.match(text(t.empty()), /I can’t read your apps right now\./);
});

test('5: every sign-in ended: it doesn’t claim to watch anything, nor that nothing needs you', async () => {
  serve({ sources: [source('composio_gmail', { last_status: 'reconnect' })] });
  const t = await mount();
  assert.doesNotMatch(text(t.empty()), /watching|Nothing needs you/);
  assert.match(text(t.empty()), /I can’t read your apps right now\. You can check them in Life settings\./);
});

test('5: nothing connected: one sentence and a button that opens Your apps', async () => {
  const s = serve({ sources: [source('vcard'), source('people')] });
  const t = await mount();
  assert.equal(text(t.empty().querySelector('h2')), 'Hi Alex. What’s coming up?');
  assert.equal(text(t.empty().querySelector('h2 + p')), 'Tell me one thing, or connect your calendar.');
  await click(t.btn('Connect a calendar'));
  assert.ok(t.q('[data-life-onboarding="apps"]'), 'Your apps is open');
  await click(t.btn('Back to Today'));
  gone(t.q('[data-life-onboarding]'));
  assert.equal(s.calls.filter((c) => c.method === 'PUT').length, 0);
});

test('5: nothing connected and no text box: the sentence doesn’t mention telling, and the button opens Settings', async () => {
  serve({ onboarding: null, tell: APP_PAGE });
  let opened = 0;
  const t = await mount({ onOpenSettings: () => opened++ });
  assert.equal(text(t.empty().querySelector('h2')), 'Hi Alex. Nothing coming up yet.');
  assert.equal(text(t.empty().querySelector('h2 + p')), 'Connect your calendar and I’ll show you what’s coming up.');
  await click(t.btn('Connect a calendar'));
  assert.equal(opened, 1);
});

test('5: the apps can’t be read: the page claims neither', async () => {
  serve({ sources: null });
  const t = await mount();
  assert.equal(text(t.empty().querySelector('h2')), 'Nothing needs you, Alex');
  assert.equal(text(t.empty().querySelector('h2 + p')), 'Tell me one thing that’s coming up.');
  gone(t.btn('Connect a calendar'));
});

// ── 6 Large text ────────────────────────────────────────────────────────────────────────────────
// What it looks like at 200% is checked in a real browser (e2e/life-today-small-fixes.mjs); here only what causes it.

test('6: titles break between words, rows wrap, and the hint is text that can wrap', async () => {
  serve({ today: day({ coming: [checkup], live: [clone(m.fx.LIFE_DENTIST_LIVE)] }) });
  const t = await mount();
  assert.equal(t.qa('h2, [data-coming] p, [data-live-strip] p').filter((x) => /overflow-wrap:anywhere/.test(x.className)).length, 0);
  assert.match(row(t).className, /flex-wrap/);
  assert.match(t.q('#life-coming').parentElement.className, /flex-wrap/);
  assert.equal(text(t.q('[data-tell-hint]')), 'Tell kwant what’s coming');
  assert.equal(t.q('[data-tell-hint]').getAttribute('aria-hidden'), 'true', 'read once, from the label');
});

// ── 7 Ready for you ─────────────────────────────────────────────────────────────────────────────

const trip = (over = {}) => ({ ...clone(m.prep.PREP_READY_TRIP), moment_id: 'lmom_trip', version: 2, state: 'ready', uncertain: [], needs: null, changed: null, act_by: '2027-01-05', ...over });
const head = (t) => text(t.q('#life-ready').parentElement);

test('7: Ready for you has no number, and "You just say yes" goes when a card asks something', async () => {
  serve({ today: day({ ready: [trip()] }) });
  assert.equal(head(await mount()), 'Ready for youYou just say yes');
  const unsure = [{ key: 'back', question: 'Which one is right: 14:05 or 14:55?', options: ['14:05', '14:55'], quotes: [], held: '' }];
  serve({ today: day({ ready: [trip(), trip({ moment_id: 'lmom_unsure', uncertain: unsure })] }) });
  assert.equal(head(await mount()), 'Ready for you');
});

test('7: a yes keeps the version that was tapped, leaves "You just say yes" at once, and a refusal shows the server’s sentence', async () => {
  const why = 'I’m still getting this one ready, so there’s nothing to say yes to yet.';
  const s = serve({ today: day({ ready: [trip()] }) });
  const today = g.fetch;
  const asked = [];
  g.fetch = window.fetch = async (url, init = {}) => {
    const { pathname } = new URL(String(url), 'http://localhost/');
    if (!pathname.startsWith('/api/life/moments/lmom_trip')) return today(url, init);
    const card = s.today.ready[0];
    const say = (status, data) => ({ ok: status < 300, status, json: async () => clone(data), clone() { return this; } });
    if (!pathname.endsWith('/accept')) return say(200, card);
    asked.push(JSON.parse(init.body).version);
    return say(409, { error: why, code: 'state', current_version: card.version });
  };
  const t = await mount();
  assert.equal(head(t), 'Ready for youYou just say yes');
  await click(t.btn('Looks good'));
  assert.equal(head(t), 'Ready for you', 'folded with Undo, it waits for nobody');
  s.today = day({ ready: [trip({ version: 3, title: 'Your Lisbon trip moved to Friday' })] });
  m.lifeStore.event({ space_id: 'spc_1', moment_id: null, state: null });
  await settle(30);
  assert.ok(t.text().includes('moved to Friday'), 'Today has the newer card during the wait');
  assert.deepEqual(asked, [], 'still inside the Undo time');
  window.dispatchEvent(new Event('pagehide'));
  await settle(30);
  assert.deepEqual(asked, [2], 'the yes is for the card that was read');
  assert.ok(t.text().includes(why), 'the server’s own sentence');
  assert.ok(!t.text().includes('This card changed while you looked'));
  assert.ok(t.btn('Looks good'), 'the new card is open for an answer');
  assert.equal(head(t), 'Ready for youYou just say yes', 'and waits for the person again');
});

// ── 8 Errors ────────────────────────────────────────────────────────────────────────────────────

test('8: an error is the server’s sentence, with its code kept for the app', async () => {
  const answer = (status, body) => (g.fetch = window.fetch = async () => ({ ok: false, status, json: async () => body, clone() { return this; } }));
  const fails = async (call) => call().then(() => assert.fail('it should fail'), (e) => [e.message, e.reason, e.status]);
  const del = () => m.st.lifeSettingsSource.removeSource('spc_1', 'src_1');
  answer(400, { error: 'public_only', message: 'That link only works on your own network.' });
  assert.deepEqual(await fails(del), ['That link only works on your own network.', 'public_only', 400]);
  answer(502, { error: 'composio_down', code: 'composio_down', message: 'Composio didn’t answer. Try again.' });
  assert.deepEqual(await fails(del), ['Composio didn’t answer. Try again.', 'composio_down', 502]);
  assert.deepEqual(await fails(() => m.ob.onboardingSource.get('spc_1')), ['Composio didn’t answer. Try again.', 'composio_down', 502], 'Get to know you too');
  answer(400, { error: 'Nudges a day must be 0 to 10.', code: 'bad_quiet_max' });
  assert.deepEqual(await fails(del), ['Nudges a day must be 0 to 10.', 'bad_quiet_max', 400]);
  answer(500, null);
  assert.deepEqual(await fails(del), ['That didn’t work. Try again in a moment.', null, 500]);
});

// ── 9 Reconnect ─────────────────────────────────────────────────────────────────────────────────

const tile = (over) => ({ id: 'gmail', group: 'email', kind: 'composio_gmail', name: 'Gmail', reads: 'Only bookings, tickets and receipts', sends: true, kept: 'composio', route: 'quick', meta: 'Reads to learn', state: 'connected', source_id: 'src_2', ...over });
const TILES = [
  tile({ id: 'google_calendar', group: 'calendar', kind: 'composio_calendar', name: 'Google Calendar', source_id: 'src_1', seen: { events: 12 } }),
  tile({ state: 'reconnect_to_send' }),
];

test('9: opened from Today for the apps alone, no tile promises a later step; the whole flow still does', async () => {
  serve({ onboarding: { ...ONBOARDING, tiles: TILES } });
  let t = await mount({ phone: false });
  await click(t.btn('Connect a calendar'));
  assert.match(t.text(), /I see 12 events\./);
  assert.doesNotMatch(t.text(), /when we’re done here|at the end\./);
  const act = [...t.q('[data-problem="reconnect_to_send"]').querySelectorAll('button')].find((b) => text(b) === 'Reconnect');
  assert.ok(act.closest('.kw-msg-body'), 'the button has its own line under the text');
  assert.ok(act.compareDocumentPosition(t.q('[data-problem="reconnect_to_send"] .kw-msg-why')) & Node.DOCUMENT_POSITION_PRECEDING);

  serve({ onboarding: { ...ONBOARDING, step: 'apps', done_at: null, later_at: '2026-12-10T09:00:00Z', tiles: TILES } });
  t = await mount({ phone: false });
  await click(t.btn('Continue'));
  assert.match(t.text(), /I see 12 events\. More when we’re done here\./);
});

// ── 10 Get to know you on Today ─────────────────────────────────────────────────────────────────

test('10: with the start card the examples wait for its last step; without it they are there', async () => {
  const fresh = { ...ONBOARDING, step: 'hello', done_at: null, started_at: null };
  serve({ onboarding: fresh, today: day({ hello: hello({ first_time: true }) }) });
  let t = await mount();
  assert.ok(t.q('#ob-start'), 'the start card');
  assert.equal(t.qa('[data-tell-example]').length, 0);
  assert.ok(t.box(), 'the text box stays');
  serve({ onboarding: fresh, sources: [source('ics')] });
  t = await mount();
  gone(t.q('#ob-start'), 'an app is connected already, so no start card');
  assert.ok(t.qa('[data-tell-example]').length > 0, 'and nothing else shows the examples');
});

test('10: leaving Get to know you puts the focus on Today’s heading', async () => {
  serve({ onboarding: { ...ONBOARDING, step: 'apps', done_at: null, later_at: '2026-12-10T09:00:00Z', tiles: TILES } });
  for (const phone of [true, false]) {
    const t = await mount({ phone });
    await click(t.btn('Continue'));
    await click(t.btn('Finish later') ?? t.q('[aria-label="Finish later"]'));
    gone(t.q('[data-life-onboarding]'));
    assert.equal(document.activeElement?.tagName, 'H1');
    assert.equal(text(document.activeElement), 'Today');
  }
});
