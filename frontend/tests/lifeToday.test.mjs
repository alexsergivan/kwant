// kwant Life F1 (autonomy/kwant-life/spec.md §5.1, §11 F1; design 01-today, 02-empty, 03-caught-up): the Today screen
// renders the fixture in the mockups' order and words, and there is no Today row, tile or page while Life is off. Copy: no live-traffic claims, nothing sends, pays or books by itself.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'SubmitEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
if (!g.window.matchMedia) g.window.matchMedia = g.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;
const fetched = [];
// The notes route takes only POST: asked with GET it says 405, which is how the page knows it is there.
g.fetch = async (url) => (fetched.push(String(url)), { ok: false, status: String(url).startsWith('/api/life/tell') ? 405 : 404, json: async () => ({}), clone() { return this; } });

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { Sidebar } from './src/components/Sidebar';
  import { PhonePinned } from './src/components/PhoneTabs';
  export { React };
  export { createRoot } from 'react-dom/client';
  export * as fx from './src/life/fixture';
  export * as today from './src/life/today';
  export * as life from './src/life/lifeStore';
  export { TodayPage } from './src/components/life/TodayPage';
  export const sidebar = (p) => renderToStaticMarkup(React.createElement(Sidebar, p));
  export const pinned = (p) => renderToStaticMarkup(React.createElement(PhonePinned, p));
`);
const { React, createRoot, fx, today: t, life } = m;
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const clone = (x) => JSON.parse(JSON.stringify(x));

// A page left mounted by a failed test polls forever, and the run never ends.
const mounted = [];
test.afterEach(() => mounted.splice(0).forEach((r) => r.unmount()));

async function mountToday(data, props = {}) {
  document.body.innerHTML = '';
  life.lifeStore._reset();
  life.todaySource.get = async () => clone(data);
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  mounted.push(root);
  root.render(h(m.TodayPage, { spaceId: 'spc_1', phone: true, ...props }));
  await settle();
  return { el, root, q: (x) => el.querySelector(x), qa: (x) => [...el.querySelectorAll(x)], text: () => el.textContent.replace(/\s+/g, ' ') };
}

test('words: greeting by the hour in the person’s zone, the date line and the ready count', () => {
  assert.equal(t.greeting(fx.LIFE_NOW, fx.LIFE_TZ, 'Oleks'), 'Good afternoon, Oleks', '14:30 in Berlin');
  assert.equal(t.greeting('2026-12-14T07:00:00Z', fx.LIFE_TZ, null), 'Good morning');
  assert.equal(t.greeting('2026-12-14T19:00:00Z', fx.LIFE_TZ, ''), 'Good evening');
  assert.equal(t.dateLine(fx.LIFE_NOW, fx.LIFE_TZ), 'Monday, Dec 14');
  assert.deepEqual(t.readyLine(3), { bold: '3 things are ready', rest: ' for you' });
  assert.deepEqual(t.readyLine(1), { bold: '1 thing is ready', rest: ' for you' });
});

test('live strip words: an estimate by car, parking from tags or a Find parking link, and the MET Norway credit', () => {
  assert.equal(t.minutesToLeave(fx.LIFE_NOW, fx.LIFE_TZ, '14:55'), 25);
  assert.equal(t.minutesToLeave('2026-12-14T14:00:00Z', fx.LIFE_TZ, '14:55'), 0, 'past leave-by reads 0, never negative');
  assert.equal(t.driveText(18), 'about 18 min by car');
  assert.equal(t.driveText(null), null);
  assert.deepEqual(t.parkingText(fx.LIFE_DENTIST_LIVE.parking), { text: 'Garage Mitte, about 3 min walk, from OpenStreetMap', kind: 'found' });
  assert.deepEqual(t.parkingText(fx.LIFE_PHYSIO_NO_PARKING.parking), { text: 'No parking info found nearby', kind: 'none' });
  assert.deepEqual(t.parkingText({ status: 'failed' }), { text: 'Parking not checked', kind: 'failed' });
  assert.equal(t.weatherText('rain at 15:00'), 'Rain at 15:00');
  assert.equal(t.WEATHER_CREDIT, 'Data from MET Norway');
  // From 2 hours before the start until 15 minutes after.
  assert.equal(t.liveShown(fx.LIFE_DENTIST_LIVE, fx.LIFE_NOW), true);
  assert.equal(t.liveShown(fx.LIFE_DENTIST_LIVE, '2026-12-14T12:29:00Z'), false);
  assert.equal(t.liveShown(fx.LIFE_DENTIST_LIVE, '2026-12-14T14:46:00Z'), false);
});

test('order: Ready by act_by, earliest first; Coming up grouped by month in date order', () => {
  assert.deepEqual(t.readyCards(fx.LIFE_TODAY).map((c) => c.moment_id), ['m-lisbon', 'm-bday-mine', 'm-bday-anna']);
  const g2 = t.comingByMonth(fx.LIFE_TODAY.coming);
  assert.deepEqual(g2.map((x) => x.month), ['December', 'January', 'May']);
  assert.deepEqual(g2[0].items.map((x) => x.date), ['2026-12-16', '2026-12-19', '2026-12-20', '2026-12-23']);
  assert.equal(t.todayMode(fx.LIFE_TODAY), 'full');
  assert.equal(t.todayMode(fx.LIFE_TODAY_EMPTY), 'empty');
  assert.equal(t.todayMode(fx.LIFE_TODAY_CAUGHT_UP), 'caught_up');
});

test('Today renders the fixture (mockup 01): greeting, live strip, Ready, Coming up, Done quietly and the Tell box', async () => {
  const v = await mountToday(fx.LIFE_TODAY);
  const all = v.text();
  assert.match(all, /Good afternoon, Oleks/);
  assert.match(v.q('[data-date-line]').textContent, /Monday, Dec 14\s*\|\s*3 things are ready for you/);
  assert.ok(v.q('[data-mood-glyph="star"]'), 'the buddy wears the star while cards are ready');

  const strip = v.q('[data-live-strip="m-dentist"]');
  assert.ok(strip, 'the dentist is within 2 hours');
  const s = strip.textContent.replace(/\s+/g, ' ');
  assert.match(s, /Dentist at 15:30\. Leave by 14:55/);
  assert.match(s, /25 ?min/);
  assert.match(s, /about 18 min by car/);
  assert.match(s, /Garage Mitte, about 3 min walk, from OpenStreetMap/);
  assert.match(s, /Rain at 15:00/);
  assert.match(s, /Data from MET Norway/);
  const go = [...strip.querySelectorAll('a')].find((a) => a.textContent.trim() === 'Go');
  assert.ok(go && go.href.startsWith('https://www.google.com/maps/dir/'), 'Go hands off to Maps');
  assert.ok([...strip.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Running late'));

  // Section order and Ready's order.
  const heads = v.qa('h2').map((x) => x.textContent.trim());
  assert.deepEqual(heads.slice(1), ['Ready for you', 'Coming up']);
  assert.deepEqual(v.qa('[data-prep-card]').map((x) => x.getAttribute('data-prep-card')), ['m-lisbon', 'm-bday-mine', 'm-bday-anna']);
  assert.match(all, /You just say yes/);
  assert.deepEqual(v.qa('[data-month]').map((x) => x.getAttribute('data-month')), ['2026-12', '2027-01', '2027-05']);
  assert.equal(v.qa('[data-coming]').length, 6);
  assert.match(v.q('[data-coming="m-checkup"]').textContent, /I’ll have it ready by Dec 18/, 'a later row says when it will be ready');
  assert.match(v.q('[data-coming="m-xmas"]').textContent, /preparing/);
  assert.match(v.q('[data-coming="m-lisbon"]').textContent, /\+1/, 'two people: the first letter and +1');

  const done = v.q('[data-done-quietly]');
  assert.ok(done && !done.open, 'Done quietly is folded on a phone');
  assert.match(done.textContent, /Done quietly\s*5 today/);
  assert.equal(v.qa('input[placeholder="Tell kwant what’s coming"]').length, 1);
  assert.equal(v.qa('[aria-live]').length, 1, 'one live region');

  // Design check: nothing earned here, so no holo "done" ring on the buddy; the date line can wrap at the bar (QA D1).
  assert.ok(!v.q('section[aria-label="Greeting"] [data-state="done"]'), 'no holo ring on the buddy');
  const dl = v.q('[data-date-line]');
  assert.match(dl.className, /flex-wrap/);
  assert.equal(dl.querySelectorAll(':scope > .whitespace-nowrap').length, 2, 'date and ready line are separate break units');
  assert.match(dl.textContent, /Dec 14 \| 3 things are ready for you/);
  assert.match(dl.querySelectorAll(':scope > .whitespace-nowrap')[1].textContent, /^\| 3 things/, 'the bar leads line 2 on a phone (QA O1)');

  // Copy rules: an estimate, never live traffic; nothing sends, pays or books by itself.
  assert.doesNotMatch(all, /traffic/i);
  assert.doesNotMatch(all, /\b(I|kwant|Life) (will )?(sent|send|sends|paid|pay|pays|booked|book|books)\b/i);
  v.root.unmount();
});

test('desktop: Done quietly is open in the right column; the Physio strip offers Find parking links', async () => {
  const data = clone(fx.LIFE_TODAY);
  data.live = [fx.LIFE_PHYSIO_NO_PARKING];
  data.now = '2026-12-15T08:20:00Z';
  const v = await mountToday(data, { phone: false });
  assert.ok(v.q('[data-done-quietly]').open);
  const strip = v.q('[data-live-strip="m-physio"]');
  assert.match(strip.textContent, /No parking info found nearby/);
  const links = [...strip.querySelectorAll('a')].map((a) => a.textContent.trim());
  assert.ok(links.includes('Google Maps') && links.includes('Apple Maps'));
  for (const a of strip.querySelectorAll('[data-find-parking] a')) assert.match(a.className, /min-h-\[44px\]/, 'Find parking links are 44 px targets (QA D3)');
  for (const a of strip.querySelectorAll('[data-find-parking] a')) assert.doesNotMatch(a.className, /(^| )underline( |$)/, 'the Find parking pills read as buttons, not underlined links');
  assert.match(strip.querySelector('p').className, /overflow-wrap:break-word/, 'a long title wraps (QA D2)');
  assert.ok(!v.q('header [aria-label="Menu"]'), 'no phone menu on desktop');
  v.root.unmount();
});

test('empty (mockup 02) and caught up (mockup 03)', async () => {
  let v = await mountToday(fx.LIFE_TODAY_EMPTY);
  assert.match(v.text(), /Hi Oleks\. What’s coming up\?/);
  assert.match(v.text(), /Everything stays in your kwant\. Nothing is sent or bought without you\./);
  assert.equal(v.q('[data-life-empty] ul').children.length, 5, 'five kinds: Where I parked waits for its button');
  assert.equal(v.qa('[data-life-empty] [data-kind] svg').length, 5, 'each kind has its icon tile');
  assert.match(v.text(), /drop\u2011off/, 'non-breaking hyphen');
  const ex = [...v.el.querySelectorAll('button')].find((b) => b.textContent === 'Dentist Thursday 15:30');
  ex.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  assert.equal(v.q('input').value, 'Dentist Thursday 15:30', 'an example fills the Tell box');
  v.root.unmount();

  v = await mountToday(fx.LIFE_TODAY_CAUGHT_UP);
  assert.match(v.q('[data-date-line]').textContent, /Nothing needs you right now/);
  assert.match(v.q('section[aria-label="Greeting"] h2').textContent, /Good afternoon, Oleks/, 'the greeting stays when caught up');
  assert.ok(v.q('[data-mood-glyph="moon"]'));
  assert.doesNotMatch(v.q('section[aria-label="Greeting"] .kw-avatar').className, /kw-avatar-resting/, 'the buddy is not dimmed');
  assert.match(v.q('[data-caught-up]').textContent, /All caught up.*Next up: Anna’s gift ideas, ready by Dec 16\./);
  assert.match(v.text(), /Your helpers are resting\./);
  assert.equal(v.qa('[data-coming]').length, 4, 'Coming up stays');
  assert.ok(!v.q('[data-live-strip]'));
  v.root.unmount();
});

test('error: one Try again in place of Ready, and Coming up hidden', async () => {
  document.body.innerHTML = '';
  let calls = 0;
  life.todaySource.get = async () => {
    calls++;
    if (calls === 1) throw new Error('down');
    return clone(fx.LIFE_TODAY);
  };
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  mounted.push(root);
  root.render(h(m.TodayPage, { spaceId: 'spc_1', phone: true }));
  await settle();
  assert.match(el.textContent, /Today didn’t load\./);
  assert.ok(!el.querySelector('[data-coming]'));
  [...el.querySelectorAll('button')].find((b) => b.textContent === 'Try again').dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  assert.equal(el.querySelectorAll('[data-prep-card]').length, 3);
  root.unmount();
});

test('a life event on the space stream refreshes Today in place', async () => {
  const v = await mountToday(fx.LIFE_TODAY);
  const fewer = clone(fx.LIFE_TODAY);
  fewer.ready = fewer.ready.slice(0, 1);
  fewer.hello.ready = 1;
  life.todaySource.get = async () => fewer;
  life.lifeStore.event(life.lifeEventOf({ space_id: 'spc_1', moment_id: 'm-lisbon', state: 'accepted' }));
  await settle();
  assert.equal(v.qa('[data-prep-card]').length, 1);
  assert.match(v.q('[data-date-line]').textContent, /1 thing is ready/);
  assert.equal(life.lifeEventOf({ nope: 1 }), null);
  v.root.unmount();
});

const noop = () => {};
const space = { id: 'spc_1', name: 'Default', icon: '💼', color: 'x', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
const sideProps = (over = {}) => ({
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants: [], channels: [], teams: [], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenRoutines: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true,
  onOpenIdeaJar: noop, onDropIdea: async () => {}, ...over,
});
const pinProps = (over = {}) => ({ spaceId: 'spc_1', ideaJarCount: 0, onOpenIdeaJar: noop, devOn: false, onOpenDevDesk: noop, devTeams: [], onOpenPocketApps: noop, onOpenRoutines: noop, ...over });

test('Life off: a switch that can’t be read counts as off, and there is no Today row, tile or page', async () => {
  life.lifeStore._reset();
  fetched.length = 0;
  await life.lifeStore.load('spc_1');
  assert.equal(life.lifeStore.isOn('spc_1'), false, 'no answer: Life is off');
  assert.deepEqual(fetched, ['/api/spaces/spc_1/life'], 'the server was asked, once');

  assert.doesNotMatch(m.sidebar(sideProps()), /data-today-row/);
  assert.doesNotMatch(m.pinned(pinProps()), /data-pinned-tile="today"|>Today</);
  // Life on (from the server, or an event that flips it): the row and the tile appear.
  assert.match(m.sidebar(sideProps({ onOpenToday: noop })), /data-today-row/);
  assert.match(m.pinned(pinProps({ onOpenToday: noop })), />Today</);
  life.lifeStore.event({ space_id: 'spc_1', on: true });
  assert.equal(life.lifeStore.isOn('spc_1'), true);
  life.lifeStore.event({ space_id: 'spc_1', on: false });
  assert.equal(life.lifeStore.isOn('spc_1'), false);
});
