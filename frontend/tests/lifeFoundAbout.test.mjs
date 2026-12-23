// kwant Life G1k (onboarding spec §2.5, §6, §8.3; design.md "6 What I found", "Step 6 states", "What I know about you
// (10)"): step 6's first read and the About you rows. The first read's shape and words, the source chips, forget with a
// 6 s Undo (nothing is sent until it runs out), Cancel sends nothing, the icon buttons' names, the line that names what
// stays at Composio, and the Facts card that sends an About fact back to About you instead of offering Keep.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLSelectElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'SubmitEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.CSS ??= {};
g.CSS.escape ??= (s) => String(s).replace(/[^a-zA-Z0-9_-]/g, (c) => `\\${c}`);
g.window.CSS = g.CSS;
g.window.matchMedia = g.matchMedia = (query) => ({ media: query, matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;
/** Every request the code makes, answered by `answers[method path]` (or 404). */
const fetched = [];
let answers = {};
g.fetch = async (url, init = {}) => {
  const u = new URL(String(url), 'http://localhost/');
  const method = init.method ?? 'GET';
  fetched.push({ method, p: u.pathname, search: u.search, body: init.body ? JSON.parse(init.body) : null, keepalive: init.keepalive === true });
  const a = answers[`${method} ${u.pathname}`];
  const status = a?.status ?? (a ? 200 : 404);
  const data = a?.data ?? (a ? a : { error: 'not here' });
  return { ok: status < 300, status, json: async () => data, clone() { return this; } };
};

/** Loads a bundle, or keeps why it didn't build: on a branch without G1k every test says so instead of the file dying. */
const load = async (src) => {
  try {
    return await loadBundled(src);
  } catch (e) {
    return { missing: String(e.message || e).split('\n').slice(0, 3).join(' ') };
  }
};
const k = await load(`
  import React, { useState } from 'react';
  export { React };
  export { createRoot } from 'react-dom/client';
  export * as ay from './src/life/aboutYou';
  export * as ob from './src/life/onboarding';
  export * as st from './src/life/settings';
  export { FoundStep } from './src/components/life/onboarding/FoundStep';
  export { AboutYou, ComposioLeft } from './src/components/life/about/AboutYou';
  import { AboutList, UndoToast, useForgetUndo } from './src/components/life/about/AboutRows';
  /** The You rows as step 6 and Settings draw them, with a short Undo so the test needn't wait 6 s. */
  export function Rows({ facts: start, ms }) {
    const [facts, setFacts] = useState(start);
    const undo = useForgetUndo(ms);
    return (
      <section aria-labelledby="t-head">
        <h3 id="t-head">You</h3>
        <button type="button" data-elsewhere>Elsewhere</button>
        <AboutList spaceId="sp1" facts={facts} setFacts={setFacts} forget={undo.forget} data="t" />
        <UndoToast {...(undo.toast ?? { shown: undo.shown, err: undo.err, onUndo: undo.undo })} />
      </section>
    );
  }
`);
const fl = await load(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { DisputeCard } from './src/components/FactsLedger';
  export const cardHtml = (p) => renderToStaticMarkup(React.createElement('ul', null, React.createElement(DisputeCard, p)));
`);
const need = (b) => assert.ok(!b.missing, `G1k isn't here: ${b.missing}`);

const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
/** Focus, compared by identity: a failed assert.equal on two elements prints the whole page. */
const focused = (el, msg) => assert.ok(!!el && document.activeElement === el, `${msg ?? 'focus is elsewhere'} (it is on ${document.activeElement?.outerHTML?.slice(0, 90)})`);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const click = (el) => el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();

async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = k.createRoot(host);
  root.render(el);
  await settle();
  return {
    host,
    $: (s) => host.querySelector(s),
    $$: (s) => [...host.querySelectorAll(s)],
    text: () => host.textContent.replace(/\s+/g, ' '),
    done: () => {
      root.unmount();
      host.remove();
    },
  };
}

const card = (id, title, source, kind = 'trip') => ({
  moment_id: id, version: 1, kind, state: 'ready', title, summary: 'Thu 08:10 from Ljubljana', why: { source, quote: null, rule: 'trip' }, lines: [], uncertain: [], changed: null,
  after_yes: { calendar: [], reminders: [], pockets: [], sends: [], spends: [] }, act_by: null,
});
const READ = {
  state: 'done',
  sources: [
    { id: 'src_google_calendar', kind: 'composio_calendar', label: 'Google Calendar', status: 'ok', signals: 14, line: '' },
    { id: 'src_gmail', kind: 'composio_gmail', label: 'Gmail', status: 'ok', signals: 3, line: '' },
  ],
  moments: [card('m1', 'Lisbon trip', 'from Gmail'), card('m2', 'Anna’s birthday', 'from your people', 'birthday_theirs'), card('m3', 'Dentist', 'from your calendar', 'appointment')],
  about: [{ key: 'home', statement: 'Lives in Ljubljana', source: 'you told me' }],
  people: { count: 2, next_birthday: { name: 'Anna', date: '12-23' } },
  line: null,
};
const FACTS = [
  { key: 'name', value: 'Oleks', statement: 'Call me Oleks', source: 'you told me' },
  { key: 'home', value: 'Ljubljana', statement: 'Lives in Ljubljana', source: 'you told me' },
  { key: 'travel', value: 'TAP', statement: 'Flies TAP', source: 'from Gmail' },
];

// ── The first read and its words ────────────────────────────────────────────────────────────────

test('the first read is read defensively: unknown states are refused, at most 3 moments, odd sources say error', () => {
  need(k);
  const r = k.ay.parseFirstRead(READ);
  assert.equal(r.state, 'done');
  assert.equal(r.moments.length, 3);
  assert.deepEqual(r.people, { count: 2, next_birthday: { name: 'Anna', date: '12-23' } });
  assert.equal(k.ay.parseFirstRead({ state: 'maybe' }), null);
  assert.equal(k.ay.parseFirstRead(null), null);
  const odd = k.ay.parseFirstRead({ state: 'partial', sources: [{ id: 's', status: 'weird' }], moments: [...READ.moments, card('m4', 'Four', 'x')] });
  assert.equal(odd.sources[0].status, 'error');
  assert.equal(odd.sources[0].label, 'An app');
  assert.equal(odd.moments.length, 3);
});

test('step 6 says what came back in design.md’s words; the count is the list it sits above', () => {
  need(k);
  assert.equal(k.ay.foundSub(3), '3 things coming up. I’ll start getting them ready.');
  assert.equal(k.ay.foundSub(1), '1 thing coming up. I’ll start getting it ready.');
  assert.equal(k.ay.foundMoment(k.ay.parseFirstRead(READ)), 'found');
  assert.equal(k.ay.foundMoment(k.ay.parseFirstRead({ ...READ, moments: [] })), 'calm');
  assert.equal(k.ay.momentChip(READ.moments[0]), 'From Gmail');
  assert.equal(k.ay.chipText(''), 'You told me');
});

/** What step 6 says for these sources with nothing to show. `state` is the server's: "empty" is nothing within 120 days. */
const NOW = new Date('2026-12-14T12:00:00Z');
const CAL = { id: 'cal', kind: 'composio_calendar', label: 'Google Calendar', status: 'ok', signals: 0, line: '' };
const MAIL = { id: 'gmail', kind: 'composio_gmail', label: 'Gmail', status: 'ok', signals: 0, line: '' };
const NOTION = { id: 'notion', kind: 'composio_notion', label: 'Notion', status: 'ok', signals: 0, line: '' };
const YOURS = { id: 'people', kind: 'people', label: 'Your people', status: 'ok', signals: 0, line: '' };
const words = (sources, over = {}) => {
  need(k);
  assert.equal(typeof k.ay.foundWords, 'function', 'step 6 does not choose its words by each source’s status');
  return k.ay.foundWords(k.ay.parseFirstRead({ ...READ, state: 'empty', sources, moments: [], people: { count: 0, next_birthday: null }, ...over }), NOW);
};
const is = (s, status, line = '') => ({ ...s, status, line });
const CLEAR = 'I found nothing in your calendar to get ready for in the next 3 months.';

test('nothing found, an app is slow: "Still reading", never "Nothing to get ready yet"', () => {
  assert.deepEqual(words([is(MAIL, 'timeout')]), { head: 'Still reading', sub: 'Gmail is taking longer than usual. What I find shows up in Today.', notes: [] });
  assert.equal(words([is(MAIL, 'timeout'), is(NOTION, 'timeout')]).sub, 'Gmail and Notion are taking longer than usual. What I find shows up in Today.');
  assert.deepEqual(words([CAL, is(MAIL, 'timeout')]), { head: 'Still reading', sub: `${CLEAR} I’m still reading Gmail; what I find shows up in Today.`, notes: [] });
  // Something is 60 to 120 days away: then nothing is said about the calendar.
  assert.equal(words([CAL, is(MAIL, 'timeout')], { state: 'partial' }).sub, 'Gmail is taking longer than usual. What I find shows up in Today.');
  const part = words([is(MAIL, 'waiting', 'Google let kwant read only part of it.')]);
  assert.equal(part.head, 'Still reading');
  assert.deepEqual(part.notes, [{ id: 'gmail', head: 'Gmail is connected, but I haven’t read it all yet', why: 'Google let kwant read only part of it.' }]);
});

test('nothing found, an app failed: the heading says which, a sign-in offers Reconnect, and failed wins over slow', () => {
  const sign = words([CAL, is(MAIL, 'reconnect', 'x')]);
  assert.equal(sign.head, 'I couldn’t read Gmail');
  assert.deepEqual(sign.notes, [{ id: 'gmail', head: 'Gmail needs you to sign in again', why: 'Until then I can’t see your bookings there.', reconnect: true }]);
  assert.deepEqual(words([is(MAIL, 'error', "kwant couldn't read this one yet.")]), { head: 'I couldn’t read Gmail', sub: 'Nothing is lost. I’ll try again in the background.', notes: [] });
  assert.equal(words([is(MAIL, 'error', 'Add the mailbox again.')]).sub, 'Add the mailbox again.', 'the server’s own way out is hidden');
  const mixed = words([is(NOTION, 'timeout'), is(MAIL, 'reconnect')]);
  assert.equal(mixed.head, 'I couldn’t read Gmail');
  assert.deepEqual(mixed.notes.map((n) => n.head), ['Still reading Notion', 'Gmail needs you to sign in again']);
  const many = words([is(CAL, 'error'), is(MAIL, 'reconnect')]);
  assert.equal(many.head, 'I couldn’t read everything');
  assert.deepEqual(many.notes.map((n) => n.head), ['I couldn’t read Google Calendar', 'Gmail needs you to sign in again']);
});

test('"Nothing to get ready yet" only when every app was read to the end, and it says only what was read', () => {
  const says = (...a) => words(...a);
  assert.deepEqual(says([CAL, MAIL, YOURS]), { head: 'Nothing to get ready yet', sub: 'I found no bookings, and nothing in your calendar to get ready for in the next 3 months. I’ll keep watching.', notes: [] });
  assert.equal(says([CAL]).sub, `${CLEAR} I’ll keep watching.`);
  assert.equal(says([MAIL]).sub, 'I found no bookings in your email. I’ll keep watching.');
  assert.equal(says([NOTION]).sub, 'I read what you connected. I’ll keep watching.');
  // Mail did hold bookings (all past or far off): "no bookings" would be untrue.
  assert.equal(says([{ ...MAIL, signals: 3 }]).sub, 'I read what you connected. I’ll keep watching.');
  // An odd status from a newer server is a failure, never "nothing".
  assert.notEqual(says([is(MAIL, 'weird')]).head, 'Nothing to get ready yet');
});

test('read to the end but the first thing is far off: "Nothing in the next two months", unless a birthday is nearer', () => {
  const far = words([CAL, MAIL], { state: 'done' });
  assert.deepEqual(far, { head: 'Nothing in the next two months', sub: 'What comes later shows up in Today when it’s time.', notes: [] });
  const bday = (date) => words([CAL], { state: 'done', people: { count: 1, next_birthday: { name: 'Anna', date } } }).head;
  assert.equal(bday('12-23'), 'Nothing new yet');
  assert.equal(bday('01-20'), 'Nothing new yet', 'a birthday over New Year is not near');
  assert.equal(bday('03-30'), 'Nothing in the next two months');
});

test('no app connected: "I haven’t read anything yet", with a way to connect one; your people are not an app', () => {
  for (const sources of [[], [YOURS]]) assert.deepEqual(words(sources), { head: 'I haven’t read anything yet', sub: 'Connect an app and I’ll look for what’s coming up.', notes: [], connect: true });
});

test('found something while an app is slow or signed out: the find leads, and the app keeps its own row', () => {
  const w = words([CAL, is(MAIL, 'timeout'), is(NOTION, 'reconnect')], { state: 'partial', moments: READ.moments });
  assert.equal(w.head, 'Here’s what I found');
  assert.equal(w.sub, '3 things coming up. I’ll start getting them ready.');
  assert.deepEqual(w.notes[0], { id: 'gmail', head: 'Still reading Gmail', why: 'What I find shows up in Today.' });
  assert.equal(w.notes[1].reconnect, true);
});

test('the Forget copy names what stays at Composio, word for word', () => {
  need(k);
  assert.equal(k.ay.composioLeftLine('gmail'), 'Remove kwant Life’s Gmail at composio.dev too');
  assert.equal(k.ay.composioLeftLine('googlecalendar'), 'Remove kwant Life’s Google Calendar at composio.dev too');
  assert.deepEqual(k.ob.leftOf(['gmail', 'notion', 3, '<b>x</b>', 'a'.repeat(41)]), ['gmail', 'notion']);
  assert.deepEqual(k.ob.leftOf(undefined), []);
});

test('an About fact is one mirrored from About you, matched as the server’s case-sensitive GLOB does', () => {
  need(k);
  assert.equal(k.ay.isAboutFact({ source_ref: 'life_about:name' }), true);
  for (const ref of ['LIFE_ABOUT:1', 'lifeXabout:1', 'life_aboutx1', null, undefined]) assert.equal(k.ay.isAboutFact({ source_ref: ref }), false, String(ref));
  assert.equal(k.ay.isAboutFact(null), false);
});

test('"See all in About you" asks Settings to open on About you once', () => {
  need(k);
  k.ay.openAboutYouNext();
  assert.equal(k.ay.takeAboutYouAsk(), true);
  assert.equal(k.ay.takeAboutYouAsk(), false);
});

// ── Network shapes ──────────────────────────────────────────────────────────────────────────────

test('first read is one POST; forgetting a key is one DELETE; disconnect hands back composio_left', async () => {
  need(k);
  fetched.length = 0;
  answers = {
    'POST /api/life/onboarding/first-read': READ,
    'DELETE /api/life/about/home': { facts: [FACTS[0]] },
    'DELETE /api/life/sources/src_gmail': { composio_left: ['gmail'] },
    'PATCH /api/life/people/p1': { id: 'p1', name: 'Anna', email: 'anna@example.com' },
  };
  assert.equal((await k.ob.onboardingSource.firstRead('sp1')).state, 'done');
  assert.deepEqual(await k.ob.onboardingSource.forgetAbout('sp1', 'home'), [FACTS[0]]);
  assert.deepEqual(await k.ob.onboardingSource.removeSource('sp1', 'src_gmail', true), { composio_left: ['gmail'] });
  assert.equal((await k.ob.onboardingSource.patchPerson('sp1', 'p1', { email: 'anna@example.com' })).email, 'anna@example.com');
  assert.deepEqual(fetched.map((f) => `${f.method} ${f.p}`), ['POST /api/life/onboarding/first-read', 'DELETE /api/life/about/home', 'DELETE /api/life/sources/src_gmail', 'PATCH /api/life/people/p1']);
  assert.match(fetched[2].search, /forget=true/);
  assert.deepEqual(fetched[3].body, { email: 'anna@example.com' });
});

test('Forget my Life data keeps the Composio apps the server names, and only then', async () => {
  need(k);
  answers = { 'DELETE /api/spaces/sp1/life/data': { on: false, forgot: { facts: 3, composio_left: ['gmail'] } } };
  assert.deepEqual(await k.st.lifeSettingsSource.forget('sp1'), { on: false, composio_left: ['gmail'] });
  answers = { 'DELETE /api/spaces/sp1/life/data': { on: false, forgot: { facts: 3 } } };
  assert.deepEqual(await k.st.lifeSettingsSource.forget('sp1'), { on: false });
  const m = await mount(k.React.createElement(k.ComposioLeft, { left: ['gmail'] }));
  assert.equal(m.$('[data-composio-left]').getAttribute('role'), 'status');
  assert.match(m.text(), /Remove kwant Life’s Gmail at composio\.dev too/);
  m.done();
});

// ── Rows: names, forget + Undo, Cancel ──────────────────────────────────────────────────────────

test('every row’s icon buttons have names; travel and notes are forget-only', async () => {
  need(k);
  const m = await mount(k.React.createElement(k.Rows, { facts: FACTS, ms: 6000 }));
  const names = m.$$('button').map((b) => b.getAttribute('aria-label')).filter(Boolean);
  assert.deepEqual(names, ['Change: Call me Oleks', 'Forget: Call me Oleks', 'Change: Lives in Ljubljana', 'Forget: Lives in Ljubljana', 'Forget: Flies TAP']);
  assert.ok(m.$$('[data-source-chip]').some((c) => c.textContent.includes('From Gmail')));
  m.done();
});

test('forget hides the row at once and sends nothing; Undo puts it back and still nothing is sent', async () => {
  need(k);
  fetched.length = 0;
  const m = await mount(k.React.createElement(k.Rows, { facts: FACTS, ms: 6000 }));
  click(m.$('[data-about-row="travel"] [data-row-forget]'));
  await settle();
  assert.ok(!m.$('[data-about-row="travel"]'), 'the forgotten row is still on screen');
  assert.match(m.$('[data-undo-toast]').textContent, /Forgot “Flies TAP”/);
  click(m.$('[data-undo]'));
  await settle();
  assert.ok(m.$('[data-about-row="travel"]'), 'Undo did not put the row back');
  assert.ok(!m.$('[data-undo-toast]'));
  assert.deepEqual(fetched, [], 'forget + Undo sent a request');
  m.done();
  await settle();
  assert.deepEqual(fetched, [], 'leaving after Undo sent a request');
});

test('when the Undo time runs out the DELETE goes, once', async () => {
  need(k);
  fetched.length = 0;
  answers = { 'DELETE /api/life/about/travel': { facts: FACTS.slice(0, 2) } };
  const m = await mount(k.React.createElement(k.Rows, { facts: FACTS, ms: 60 }));
  click(m.$('[data-about-row="travel"] [data-row-forget]'));
  await settle();
  assert.deepEqual(fetched, []);
  // Focus is on Undo now, which holds the time: leave it.
  m.$('[data-elsewhere]').focus();
  await wait(120);
  await settle();
  assert.deepEqual(fetched.map((f) => `${f.method} ${f.p}`), ['DELETE /api/life/about/travel']);
  assert.ok(!m.$('[data-undo-toast]'));
  assert.ok(!m.$('[data-about-row="travel"]'));
  m.done();
});

test('a refused forget puts the row back and says why', async () => {
  need(k);
  answers = { 'DELETE /api/life/about/travel': { status: 500, data: { error: 'The store is busy.' } } };
  const m = await mount(k.React.createElement(k.Rows, { facts: FACTS, ms: 20 }));
  click(m.$('[data-about-row="travel"] [data-row-forget]'));
  await settle();
  m.$('[data-elsewhere]').focus();
  await wait(80);
  await settle();
  assert.ok(m.$('[data-about-row="travel"]'), 'the row did not come back');
  assert.equal(m.$('[data-problem="forget"]').getAttribute('role'), 'alert');
  assert.match(m.$('[data-problem="forget"]').textContent, /“Flies TAP” is still here/);
  m.done();
});

const forgetTravel = async (ms) => {
  need(k);
  fetched.length = 0;
  answers = { 'DELETE /api/life/about/travel': { facts: FACTS.slice(0, 2) } };
  const m = await mount(k.React.createElement(k.Rows, { facts: FACTS, ms }));
  const b = m.$('[data-about-row="travel"] [data-row-forget]');
  b.focus();
  click(b);
  await settle();
  return m;
};
const sentNow = () => fetched.map((f) => `${f.method} ${f.p}`);
const pointer = (el, type) => el.dispatchEvent(new MouseEvent(type, { bubbles: true }));

test('after Forget focus is on Undo, and after Undo it is back on that row’s Forget', async () => {
  const m = await forgetTravel(6000);
  focused(m.$('[data-undo]'), 'focus did not go to Undo');
  click(m.$('[data-undo]'));
  await settle();
  focused(m.$('[data-about-row="travel"] [data-row-forget]'), 'focus did not go back to the row');
  m.done();
});

test('the Undo time stands still while Undo has focus or the pointer, then goes on', async () => {
  const m = await forgetTravel(60);
  await wait(160);
  assert.ok(m.$('[data-undo-toast]'), 'the toast left while Undo had focus');
  pointer(m.$('[data-undo]'), 'pointerover');
  m.$('[data-elsewhere]').focus();
  await wait(160);
  assert.ok(m.$('[data-undo-toast]'), 'the toast left while the pointer was on Undo');
  assert.deepEqual(sentNow(), []);
  pointer(m.$('[data-undo]'), 'pointerout');
  await wait(160);
  assert.ok(!m.$('[data-undo-toast]'), 'the toast stays for good');
  assert.deepEqual(sentNow(), ['DELETE /api/life/about/travel']);
  focused(m.$('[data-elsewhere]'), 'the toast took focus along when it left');
  m.done();
});

test('a tap elsewhere starts the time again on a phone, and focus never falls to the page when the toast goes', async () => {
  const m = await forgetTravel(60);
  // A phone's tap on plain text leaves focus where it was.
  pointer(m.$('#t-head'), 'pointerdown');
  focused(m.$('[data-undo]'));
  await wait(160);
  await settle();
  assert.deepEqual(sentNow(), ['DELETE /api/life/about/travel']);
  focused(m.$('#t-head'), 'focus is not on the section the row was in');
  m.done();
});

test('closing the page while Undo holds the time still sends the forget, once', async () => {
  const m = await forgetTravel(6000);
  window.dispatchEvent(new Event('pagehide'));
  await settle();
  assert.deepEqual(sentNow(), ['DELETE /api/life/about/travel']);
  m.done();
  await settle();
  assert.equal(sentNow().length, 1);
});

test('a mouse Forget is sent after the Undo time with nothing else touched, though focus is on Undo', async () => {
  // jsdom calls any focus :focus-visible. A browser doesn't after a mouse click, so say so here.
  const matches = dom.window.Element.prototype.matches;
  dom.window.Element.prototype.matches = function (s) {
    return s === ':focus-visible' ? false : matches.call(this, s);
  };
  try {
    const m = await forgetTravel(60);
    focused(m.$('[data-undo]'), 'focus did not go to Undo');
    await wait(160);
    assert.deepEqual(sentNow(), ['DELETE /api/life/about/travel'], 'focus on Undo held a mouse Forget');
    assert.ok(!m.$('[data-undo-toast]'), 'the toast stays for good');
    m.done();
  } finally {
    dom.window.Element.prototype.matches = matches;
  }
});

test('the send on leaving has keepalive: closing or hiding the page, an About fact and a person', async () => {
  const hide = () => {
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    delete document.visibilityState;
  };
  const close = () => window.dispatchEvent(new Event('pagehide'));
  for (const [how, leave] of [['closing', close], ['hiding', hide]]) {
    const m = await forgetTravel(6000);
    leave();
    await settle();
    assert.deepEqual(fetched.map((f) => [f.method, f.p, f.keepalive]), [['DELETE', '/api/life/about/travel', true]], `${how} the page with a fact waiting`);
    // Closing fires both events: nothing goes twice.
    close();
    m.done();
    await settle();
    assert.equal(fetched.length, 1, `${how} the page sent it twice`);

    const s = await aboutYou({}, [{ id: 'p2', name: 'Ben', birthday: null, origin: 'person' }]);
    fetched.length = 0;
    answers['DELETE /api/life/people/p2'] = {};
    click(s.m.$('[aria-label="Forget Ben"]'));
    await settle();
    leave();
    await settle();
    assert.deepEqual(fetched.filter((f) => f.method === 'DELETE').map((f) => [f.p, f.keepalive]), [['/api/life/people/p2', true]], `${how} the page with a person waiting`);
    s.m.done();
    s.restore();
  }
});

test('Change opens the row inline; Cancel sends nothing and focus goes back to the pencil', async () => {
  need(k);
  fetched.length = 0;
  const m = await mount(k.React.createElement(k.Rows, { facts: FACTS, ms: 6000 }));
  click(m.$('[data-about-row="home"] [data-row-change]'));
  await settle();
  const ed = m.$('[data-about-editor="home"]');
  assert.ok(ed, 'no inline editor');
  assert.equal(ed.getAttribute('aria-label'), 'Change: Lives in Ljubljana');
  assert.ok(ed.contains(document.activeElement), 'focus did not move into the editor');
  assert.ok(m.$('[data-edit-save]') && m.$('[data-edit-cancel]'));
  click(m.$('[data-edit-cancel]'));
  await settle();
  assert.ok(!m.$('[data-about-editor]'));
  focused(m.$('[data-about-row="home"] [data-row-change]'), 'focus did not go back to the pencil');
  assert.deepEqual(fetched, [], 'Cancel sent a request');
  m.done();
});

// ── Step 6 ──────────────────────────────────────────────────────────────────────────────────────

const TILES = [
  { id: 'google_calendar', group: 'calendar', kind: 'composio_calendar', name: 'Google Calendar', reads: 'Your events and invitations', state: 'connected', source_id: 'src_google_calendar' },
  { id: 'gmail', group: 'email', kind: 'composio_gmail', name: 'Gmail', reads: 'Only bookings, tickets and receipts', state: 'connected', source_id: 'src_gmail' },
  { id: 'notion', group: 'notes', kind: 'composio_notion', name: 'Notion', reads: 'Only the pages you pick', state: 'not_connected' },
];
async function step6(first, about = FACTS, props = {}) {
  let release;
  const gate = new Promise((r) => (release = r));
  const labels = [];
  const real = { ...k.ob.onboardingSource };
  Object.assign(k.ob.onboardingSource, { firstRead: async () => (await gate, first()), about: async () => about });
  const headingRef = k.React.createRef();
  const m = await mount(k.React.createElement(k.FoundStep, { spaceId: 'sp1', phone: true, headingRef, tiles: TILES, setPrimaryLabel: (l) => labels.push(l), onSeeAll: () => {}, ...props }));
  return { m, labels, release, restore: () => Object.assign(k.ob.onboardingSource, real) };
}

test('step 6 reads first: "Having a look", one row per connected app and your people, primary "Skip to Today"', async () => {
  need(k);
  const s = await step6(() => READ);
  assert.equal(s.m.$('[data-found]').getAttribute('data-found'), 'reading');
  assert.equal(s.m.$('h1').textContent, 'Having a look');
  assert.deepEqual(s.m.$$('[data-reading]').map((e) => e.getAttribute('data-reading')), ['google_calendar', 'gmail', 'people']);
  assert.equal(s.labels.at(-1), 'Skip to Today');
  s.release();
  await settle();
  assert.equal(s.m.$('h1').textContent, 'Here’s what I found');
  assert.equal(s.m.$('[data-found]').getAttribute('data-found'), 'done');
  assert.deepEqual(s.m.$$('li[data-moment]').map((e) => e.getAttribute('data-moment')), ['m1', 'm2', 'm3']);
  assert.deepEqual(s.m.$$('li[data-moment] [data-source-chip]').map((e) => e.textContent.trim().replace(/^Why do I know this\? /, '')), ['From Gmail', 'From your people', 'From your calendar']);
  assert.ok(s.m.$('.ring-done'), 'the host has no done ring after a real find');
  assert.equal(s.labels.at(-1), 'Open Today');
  assert.ok(s.m.$('[data-know] [data-about-list="found"]'), 'no "What I know about you" rows');
  assert.equal(s.m.$('[data-see-all]').textContent.trim(), 'See all in About you');
  s.m.done();
  s.restore();
});

test('step 6 partial: a calm warn line per app that didn’t answer, then what did come', async () => {
  need(k);
  const s = await step6(() => ({ ...READ, state: 'partial', sources: [READ.sources[0], { ...READ.sources[1], status: 'timeout' }], moments: READ.moments.slice(0, 1) }));
  s.release();
  await settle();
  const w = s.m.$('[data-partial="src_gmail"]');
  assert.ok(w, 'no warn line for Gmail');
  assert.equal(w.getAttribute('role'), 'status');
  assert.match(w.textContent, /Still reading Gmail\s*What I find shows up in Today\./);
  assert.match(s.m.text(), /1 thing coming up/);
  s.m.done();
  s.restore();
});

test('step 6 empty: "Nothing to get ready yet", the try chips, no done ring', async () => {
  need(k);
  const s = await step6(() => ({ ...READ, state: 'empty', sources: [READ.sources[0]], moments: [] }), []);
  s.release();
  await settle();
  assert.equal(s.m.$('h1').textContent, 'Nothing to get ready yet');
  assert.match(s.m.text(), /nothing in your calendar to get ready for in the next 3 months/);
  assert.deepEqual(s.m.$$('[data-try]').map((b) => b.textContent), ['I fly to Lisbon May 3', 'Dentist Thursday 15:30']);
  assert.ok(!s.m.$('.ring-done'));
  assert.ok(s.m.$('[data-know-empty]'), 'no "nothing yet" line for an empty About');
  s.m.done();
  s.restore();
});

test('step 6: Reconnect and Connect an app both go back to Your apps', async () => {
  need(k);
  for (const [sources, sel, head] of [[[is(MAIL, 'reconnect')], '[data-reconnect]', 'I couldn’t read Gmail'], [[YOURS], '[data-connect-app]', 'I haven’t read anything yet']]) {
    let asked = 0;
    const s = await step6(() => ({ ...READ, state: 'empty', sources, moments: [] }), [], { onApps: () => (asked += 1) });
    s.release();
    await settle();
    assert.equal(s.m.$('h1').textContent, head);
    assert.ok(s.m.$(sel), `no ${sel} button`);
    click(s.m.$(sel));
    assert.equal(asked, 1);
    s.m.done();
    s.restore();
  }
});

test('step 6 error: the red block with "Look again", which asks once more', async () => {
  need(k);
  let n = 0;
  const s = await step6(() => {
    n += 1;
    if (n === 1) throw new k.st.LifeApiError('boom', 500);
    return READ;
  });
  s.release();
  await settle();
  const bad = s.m.$('[data-problem="first-read"]');
  assert.ok(bad, 'no error block');
  assert.equal(bad.getAttribute('role'), 'alert');
  assert.match(bad.textContent, /I couldn’t read your apps just now/);
  assert.equal(s.labels.at(-1), 'Open Today');
  click([...bad.querySelectorAll('button')].find((b) => b.textContent === 'Look again'));
  await settle();
  assert.equal(n, 2);
  assert.equal(s.m.$('[data-found]').getAttribute('data-found'), 'done');
  s.m.done();
  s.restore();
});

// ── About you: add later, and where focus starts ────────────────────────────────────────────────

async function aboutYou(props = {}, start = []) {
  need(k);
  const real = { ...k.ob.onboardingSource };
  const asked = { about: 0, people: 0, get: 0 };
  const people = [...start];
  Object.assign(k.ob.onboardingSource, {
    about: async () => (asked.about++, []),
    people: async () => (asked.people++, [...people]),
    get: async () => (asked.get++, { step: 'done', skipped: [], tiles: TILES.map((t) => ({ ...t, meta: 'Reads only · stays in your kwant', sends: false, kept: 'kwant', route: 'quick', state: 'not_connected', source_id: undefined })), can_quick_connect: { mode: 'own', reason: null } }),
  });
  const m = await mount(k.React.createElement(k.AboutYou, { spaceId: 'sp1', phone: true, ...props }));
  return { m, asked, people, restore: () => Object.assign(k.ob.onboardingSource, real) };
}

test('About you, empty: "Nobody yet." and "Nothing yet. What you tell me shows up here."', async () => {
  const a = await aboutYou();
  assert.match(a.m.$('[data-about-group="people"]').textContent, /Nobody yet\.(?! Add)/);
  assert.match(a.m.$('[data-about-group="you"]').textContent, /Nothing yet\. What you tell me shows up here\./);
  a.m.done();
  a.restore();
});

for (const [step, label] of [['people', 'Add a person'], ['apps', 'Add an app']]) {
  test(`About you: "${label}" opens that step again; Done reads the lists again and focus is back on the button`, async () => {
    let apps = 0;
    const a = await aboutYou({ onAppsChanged: () => (apps += 1) });
    const b = a.m.$(`[data-about-group="${step}"] [data-about-add="${step}"]`);
    assert.ok(b, `no "${label}" button in its group`);
    assert.equal(b.textContent.trim(), label);
    b.focus();
    click(b);
    await settle();
    const d = document.querySelector(`[role="dialog"][data-about-again="${step}"]`);
    assert.ok(d, 'the step did not open');
    assert.equal(d.getAttribute('aria-modal'), 'true');
    assert.ok(d.contains(document.activeElement), 'focus is not in the step');
    const before = { ...a.asked };
    a.people.push({ id: 'p9', name: 'Zoe', relation: 'Friend', birthday: '01-03', origin: 'typed' });
    click([...d.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Done'));
    await settle();
    assert.ok(!document.querySelector('[data-about-again]'), 'Done did not close the step');
    focused(a.m.$(`[data-about-add="${step}"]`), 'focus is not back on the button');
    assert.ok(a.asked.people > before.people && a.asked.get > before.get, 'the lists were not read again');
    assert.match(a.m.$('[data-about-group="people"]').textContent, /Zoe/);
    assert.equal(apps, step === 'apps' ? 1 : 0);
    a.m.done();
    a.restore();
  });
}

test('arriving from "See all in About you" puts focus on the heading once; opening the tab does not', async () => {
  let done = 0;
  const a = await aboutYou({ arrived: true, onArrived: () => (done += 1) });
  assert.equal(document.activeElement?.tagName, 'H2');
  assert.equal(document.activeElement.textContent.trim(), k.ay.ABOUT_HEAD);
  assert.equal(done, 1);
  a.m.done();
  a.restore();
  const b = await aboutYou();
  assert.notEqual(document.activeElement?.tagName, 'H2');
  b.m.done();
  b.restore();
});

// ── Facts: an About fact changes in About you ───────────────────────────────────────────────────

const fact = (over = {}) => ({
  id: 'f1', space_id: 'sp1', scope: 'space', scope_id: 'sp1', statement: 'Home is Ljubljana.', subject: 'home', source_kind: 'bot', source_ref: null,
  author_kwant_id: 'k_sandy', trust: 'bot', status: 'disputed', superseded_by: null, valid_from: '2026-12-01T12:00:00Z', valid_until: null, memory_id: null,
  pinned: false, decided_by: null, decided_at: null, created_at: '2026-12-01T12:00:00Z', updated_at: '2026-12-01T12:00:00Z', ...over,
});
const dispute = (A, B) => ({ id: 'd1', fact_a: A.id, fact_b: B.id, cause: 'numbers_differ', status: 'open', winner: null, resolved_by: null, created_at: '2026-12-02T11:00:00Z', resolved_at: null, facts: [A, B] });

test('a dispute with an About fact: the other side says "Change it in About you" in place of Keep; Not a conflict stays', () => {
  need(fl);
  const A = fact({ id: 'fa', source_kind: 'person', source_ref: 'life_about:home', statement: 'Home is Ljubljana.' });
  const B = fact({ id: 'fb', statement: 'Home is Berlin.', author_kwant_id: 'k_cody' });
  const html = fl.cardHtml({ dispute: dispute(A, B), names: { k_sandy: 'Sandy', k_cody: 'Cody' }, onKeep() {}, onDismiss() {} });
  assert.match(html, /data-change-in-about="fb"/, 'side B does not point to About you');
  assert.match(text(html), /Change it in About you/);
  assert.equal((html.match(/data-keep=/g) ?? []).length, 1, 'more than one Keep button');
  assert.match(html, /data-keep="fa"/, 'the About fact itself lost its Keep');
  assert.match(text(html), /Not a conflict/);
  const plain = fl.cardHtml({ dispute: dispute(fact({ id: 'fa' }), fact({ id: 'fb', statement: 'Home is Berlin.' })), names: {}, onKeep() {}, onDismiss() {} });
  assert.equal((plain.match(/data-keep=/g) ?? []).length, 2, 'a dispute without an About fact lost a Keep');
  assert.doesNotMatch(plain, /data-change-in-about/);
});
