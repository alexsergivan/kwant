// sign-in-ends-soon (autonomy/sign-in-ends-soon, brief.md and design.md): the days before a Claude sign-in ends, on
// the account's row in Settings and as one Needs you item. One rule decides both. A date that's missing or can't be
// read says nothing, and "Not now" holds for that date only.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { afterEach, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

process.env.TZ = 'UTC';
const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.CSS ??= { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};

// Without the change the modules don't exist: every test then fails under its own name, not the file as a whole.
const m = await loadBundled(`
  export * from './src/signInEnds';
  export { useSignInEnds } from './src/useSignInEnds';
  export { hostedStore, NOT_HOSTED } from './src/hosted';
  export { SignInEndsNeedsYou } from './src/components/SignInEndsNeedsYou';
  export { AppsAccounts } from './src/components/AppsAccounts';
  export { EnginesPanel } from './src/components/EnginesPanel';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`).catch((e) => new Proxy({}, { get: (_, k) => (k === 'then' ? undefined : () => { throw e; }) }));
const h = (...a) => m.createElement(...a);
const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8');

const realNow = Date.now;
const realFetch = g.fetch;
beforeEach(() => {
  process.env.TZ = 'UTC';
  localStorage.clear();
  g.fetch = async (url) => {
    throw new Error(`no call expected: ${url}`);
  };
});
afterEach(() => {
  Date.now = realNow;
  g.fetch = realFetch;
});

const profile = (over) => ({
  id: 'sys', engine: 'claude', name: 'This machine', kind: 'system', enabled: true, is_default: false, priority: 10,
  home_dir: null, has_key: false, signed_in: true, account_label: null, limited_until: null, last_error: null, sign_in_ends: null, ...over,
});
const sys = (sign_in_ends, over = {}) => profile({ sign_in_ends, ...over });
const added = (id, name, sign_in_ends, over = {}) => profile({ id, name, kind: 'cli_home', priority: 20, sign_in_ends, ...over });
const engine = (id, over = {}) => ({ id, name: id, kind: 'cli', status: 'ready', detail: null, version: '1', models: [], checked_at: null, enabled: true, ready: true, uses: null, ...over });
const ENGINES = [engine('claude', { name: 'Claude' }), engine('codex', { name: 'Codex' })];
const ANN = { id: 'ann', name: 'Ann', preferred_model: 'claude' };
/** Friday, Dec 25 2026, noon. */
const NOW = Date.parse('2026-12-25T12:00:00Z');
const ends = (accounts, over = {}) => m.signInEnds({ accounts, engines: ENGINES, bots: [ANN], now: NOW, ...over });
const plain = (s) => s?.replaceAll('\u00a0', ' ');
const itemText = (r) => plain(r.item?.text) ?? null;
const rowText = (r, id = 'sys') => plain(r.hints[id]?.text) ?? null;

// ── The days ───────────────────────────────────────────────────────────────────────────────────

test('eight days before nothing, from seven the row, from three the row in amber and the item', () => {
  const at = (day) => ends([sys(`2026-12-${day}T10:00:00Z`)]);
  assert.deepEqual(ends([sys('2027-01-02T10:00:00Z')]), { hints: {}, item: null }, '8 days');
  for (const [r, days, date] of [[ends([sys('2027-01-01T10:00:00Z')]), 7, 'Fri, Jan 1'], [at(29), 4, 'Tue, Dec 29']]) {
    assert.equal(rowText(r), `This sign-in ends by ${date}. After that, bots can’t use it.`);
    assert.equal(r.hints.sys.urgent, false, `calm at ${days} days`);
    assert.equal(r.item, null, `no item at ${days} days`);
  }
  for (const [day, date] of [[28, 'Mon, Dec 28'], [27, 'Sun, Dec 27']]) {
    const r = at(day);
    assert.equal(r.hints.sys.urgent, true);
    assert.equal(rowText(r), `This sign-in ends by ${date}. After that, bots can’t use it.`);
    assert.equal(itemText(r), `The Claude sign-in on this computer ends by ${date}.`);
    assert.equal(r.item.status, 'Ends soon');
    assert.equal(r.item.sub, 'After that, bots that use it stop until you sign in again.');
    assert.ok(r.item.notNow);
  }
});

test('the last two days say the time and can’t be put away', () => {
  const tomorrow = ends([sys('2026-12-26T02:00:00Z')]);
  assert.equal(tomorrow.item.status, 'Ends tomorrow');
  assert.equal(itemText(tomorrow), 'The Claude sign-in on this computer ends by 2:00 AM tomorrow.');
  assert.equal(rowText(tomorrow), 'This sign-in ends by 2:00 AM tomorrow. After that, bots can’t use it.');
  assert.equal(tomorrow.item.notNow, null);
  const today = ends([sys('2026-12-25T18:40:00Z')]);
  assert.equal(today.item.status, 'Ends today');
  assert.equal(itemText(today), 'The Claude sign-in on this computer ends by 6:40 PM today.');
  assert.equal(rowText(today), 'This sign-in ends by 6:40 PM today. After that, bots can’t use it.');
  assert.equal(today.item.notNow, null);
  // Dates and times never split over two lines.
  assert.ok(today.item.text.includes('6:40\u00a0PM'));
  assert.ok(ends([sys('2026-12-28')]).item.text.includes('Mon,\u00a0Dec\u00a028'));
});

test('a date that passed while still signed in says so for a week, then counts as wrong', () => {
  const earlier = ends([sys('2026-12-25T11:59:00Z')]);
  assert.equal(itemText(earlier), 'The Claude sign-in on this computer was due to end by 11:59 AM today.');
  assert.equal(rowText(earlier), 'This sign-in was due to end by 11:59 AM today. It still works, but it can stop at any time.');
  const yesterday = ends([sys('2026-12-24T10:00:00Z')]);
  assert.equal(yesterday.item.status, 'Can stop any time');
  assert.equal(itemText(yesterday), 'The Claude sign-in on this computer was due to end on Thu, Dec 24.');
  assert.equal(yesterday.item.sub, 'It still works, but it can stop at any time.');
  assert.equal(yesterday.item.notNow.line, 'Put away.');
  assert.equal(rowText(yesterday), 'This sign-in was due to end on Thu, Dec 24. It still works, but it can stop at any time.');
  assert.equal(yesterday.hints.sys.urgent, true);
  assert.ok(ends([sys('2026-12-18T10:00:00Z')]).item, 'seven days later it still shows');
  assert.deepEqual(ends([sys('2026-12-17T10:00:00Z')]), { hints: {}, item: null }, 'eight days later nothing');
});

test('a plain date is that calendar day west and east of London', () => {
  for (const tz of ['America/Los_Angeles', 'UTC', 'Asia/Tokyo', 'Pacific/Kiritimati']) {
    process.env.TZ = tz;
    const at = (h, min = 0) => new Date(2026, 11, 25, h, min).getTime();
    for (const now of [at(0, 1), at(23, 59)]) {
      assert.equal(itemText(ends([sys('2026-12-28')], { now })), 'The Claude sign-in on this computer ends by Mon, Dec 28.', tz);
      assert.equal(itemText(ends([sys('2026-12-26')], { now })), 'The Claude sign-in on this computer ends tomorrow.', tz);
      const today = ends([sys('2026-12-25')], { now });
      assert.equal(itemText(today), 'The Claude sign-in on this computer ends today.', tz);
      assert.equal(rowText(today), 'This sign-in ends today. After that, bots can’t use it.', tz);
      assert.equal(itemText(ends([sys('2026-12-24')], { now })), 'The Claude sign-in on this computer was due to end on Thu, Dec 24.', tz);
      assert.equal(ends([sys('2026-12-29')], { now }).item, null, `${tz}: four days`);
    }
  }
});

test('a time is the day it falls on here, and a night the clocks change is one day', () => {
  // 3:00 UTC on the 28th is still the 27th in Los Angeles.
  process.env.TZ = 'America/Los_Angeles';
  assert.equal(itemText(ends([sys('2026-12-28T03:00:00Z')])), 'The Claude sign-in on this computer ends by Sun, Dec 27.');
  process.env.TZ = 'Asia/Tokyo';
  assert.equal(itemText(ends([sys('2026-12-27T20:00:00Z')])), 'The Claude sign-in on this computer ends by Mon, Dec 28.');
  // Berlin, March 28 2027: a day of 23 hours. October 31 2027: one of 25.
  process.env.TZ = 'Europe/Berlin';
  for (const [y, mo, d, end] of [[2027, 2, 27, '2027-03-30'], [2027, 9, 30, '2027-11-02']]) {
    for (const hour of [0, 23]) {
      const r = ends([sys(end)], { now: new Date(y, mo, d, hour, 30).getTime() });
      assert.equal(r.item?.status, 'Ends soon', `${end} at ${hour}:30 is three days away`);
      assert.equal(ends([sys(end)], { now: new Date(y, mo, d - 1, hour, 30).getTime() }).item, null, 'and four the day before');
    }
  }
});

test('no date, or one that can’t be read, says nothing', () => {
  for (const bad of [null, undefined, '', 'soon', 'null', '2026-13-40', '2026-02-30', '2026-12-28T99:00:00Z', '2026-12-28T10:00:00', 'Mon, Dec 28', 1798452000000, {}]) {
    assert.deepEqual(ends([sys(bad)]), { hints: {}, item: null }, String(bad));
  }
});

test('nothing for other AIs, API keys, custom services, accounts that are off or signed out, or while the AIs load', () => {
  const end = '2026-12-27';
  const none = { hints: {}, item: null };
  assert.deepEqual(ends([sys(end, { engine: 'codex' })], { bots: [{ ...ANN, preferred_model: 'codex' }] }), none);
  assert.deepEqual(ends([sys(end, { kind: 'api_key', has_key: true })]), none);
  assert.deepEqual(ends([sys(end, { kind: 'custom_api', has_key: true })]), none);
  assert.deepEqual(ends([sys(end, { enabled: false })]), none);
  assert.deepEqual(ends([sys(end, { signed_in: false })]), none);
  assert.deepEqual(ends([sys(end)], { engines: [engine('claude', { enabled: false })] }), none);
  assert.deepEqual(ends([sys(end)], { engines: null }), none);
});

// ── Who takes over ─────────────────────────────────────────────────────────────────────────────

test('with an account that lasts longer only the row says it', () => {
  const end = '2026-12-27T10:00:00Z';
  for (const [why, other] of [
    ['a later date', added('work', 'Work', '2027-03-01T10:00:00Z')],
    ['the next day', added('work', 'Work', '2026-12-28T10:00:00Z')],
    ['no date', added('work', 'Work', null)],
    ['another AI', profile({ id: 'cdx', engine: 'codex', priority: 20 })],
  ]) {
    const r = ends([sys(end), other]);
    assert.ok(r.hints.sys, why);
    assert.notEqual(r.item?.accountId, 'sys', why);
  }
  // Not one that is off, signed out or past its own date.
  for (const other of [added('work', 'Work', null, { enabled: false }), added('work', 'Work', null, { signed_in: false })]) {
    assert.equal(ends([sys(end), other]).item?.accountId, 'sys');
  }
  assert.equal(ends([sys('2026-12-24'), added('work', 'Work', '2026-12-31')]).item, null, 'one past its date, the other has six days');
});

test('a bot set to stay on the ending account asks, whatever else is there', () => {
  const accounts = [sys('2027-03-01'), added('work', 'Work', '2026-12-27')];
  assert.equal(ends(accounts, { bots: [{ ...ANN, profile_id: 'work', profile_failover: true }] }).item, null, 'it may move');
  const r = ends(accounts, { bots: [{ ...ANN, profile_id: 'work', profile_failover: false }] });
  assert.equal(itemText(r), 'The sign-in for the Claude account “Work” ends by Sun, Dec 27.');
  // Without an account of its own it stays on the first of its AI's.
  assert.equal(ends([sys('2026-12-27'), added('work', 'Work', null)], { bots: [{ ...ANN, profile_id: null, profile_failover: false }] }).item?.accountId, 'sys');
});

test('no bot that uses an account: the row only', () => {
  for (const bots of [[], [{ ...ANN, preferred_model: 'local_ollama' }], [{ ...ANN, preferred_model: 'ollama/qwen3' }]]) {
    const r = ends([sys('2026-12-27')], { bots });
    assert.ok(r.hints.sys);
    assert.equal(r.item, null);
  }
});

test('two that end together are one item, the first to end named first', () => {
  const two = (a, b, over) => ends([sys(a), added('work', 'Work', b)], over);
  const r = two('2026-12-28T15:00:00Z', '2026-12-28T09:00:00Z');
  assert.equal(itemText(r), '2 Claude sign-ins end by Mon, Dec 28: “Work” and this computer.');
  assert.equal(r.item.accountId, 'work', 'Sign in again opens the first one named');
  assert.equal(r.item.sub, 'After that, bots that use them stop until you sign in again.');
  assert.equal(itemText(two('2026-12-26T02:00:00Z', '2026-12-26T09:00:00Z')), '2 Claude sign-ins end tomorrow, the first by 2:00 AM: this computer and “Work”.');
  assert.equal(itemText(two('2026-12-25T18:40:00Z', '2026-12-25T20:00:00Z')), '2 Claude sign-ins end today, the first by 6:40 PM: this computer and “Work”.');
  assert.equal(itemText(two('2026-12-26', '2026-12-26T09:00:00Z')), '2 Claude sign-ins end tomorrow: “Work” and this computer.', 'one has no time');
  const past = two('2026-12-24', '2026-12-23');
  assert.equal(itemText(past), '2 Claude sign-ins are past their end date: “Work” and this computer.');
  assert.equal(past.item.sub, 'They still work, but they can stop at any time.');
  const three = ends([sys('2026-12-28'), added('work', 'Work', '2026-12-28'), added('home', 'Home', '2026-12-28', { priority: 30 })]);
  assert.equal(itemText(three), '3 Claude sign-ins end by Mon, Dec 28: this computer, “Work” and “Home”.');
  // Different days: the later one takes over, and it is the one that would stop the bots.
  assert.equal(itemText(two('2026-12-26', '2026-12-28')), 'The sign-in for the Claude account “Work” ends by Mon, Dec 28.');
});

// ── Not now ────────────────────────────────────────────────────────────────────────────────────

test('Not now holds until the day before the end, for that date only', () => {
  const end = '2026-12-28T10:00:00Z';
  const { notNow } = ends([sys(end)]).item;
  assert.equal(plain(notNow.line), 'Put away until Sun, Dec 27.');
  const later = (day, date = end) => ends([sys(date)], { now: Date.parse(`2026-12-${day}T12:00:00Z`), putAway: notNow.put });
  assert.equal(later(25).item, null);
  assert.ok(later(25).hints.sys, 'the row still says it');
  assert.equal(later(26).item, null, 'two days before');
  assert.equal(later(27).item?.status, 'Ends tomorrow', 'back the day before');
  assert.equal(later(28, '2026-12-28T10:00:00Z').item?.status, 'Can stop any time', 'and once it passed');
  assert.equal(later(25, '2026-12-27T10:00:00Z').item?.status, 'Ends soon', 'a new date starts fresh');
});

test('Not now after the date passed is for good, and doesn’t hide an account next to it', () => {
  const { notNow } = ends([sys('2026-12-24')]).item;
  assert.equal(ends([sys('2026-12-24')], { putAway: notNow.put, now: NOW + 5 * 86_400_000 }).item, null);
  // Work passes its date too: only Work is asked about.
  const r = ends([sys('2026-12-24'), added('work', 'Work', '2026-12-23')], { putAway: notNow.put });
  assert.equal(itemText(r), 'The sign-in for the Claude account “Work” was due to end on Wed, Dec 23.');
});

test('what was put away is read back, and a broken or blocked store counts as nothing', () => {
  const put = { sys: { end: '2026-12-28', stage: 'before' } };
  m.savePutAway(put);
  assert.deepEqual(m.readPutAway(), put);
  const key = localStorage.key(0);
  for (const bad of ['{', 'null', '[]', '"x"', '{"sys":3}', '{"sys":{"end":1,"stage":"before"}}', '{"sys":{"end":"2026-12-28","stage":"forever"}}']) {
    localStorage.setItem(key, bad);
    assert.deepEqual(m.readPutAway(), {}, bad);
  }
});

// ── On the page ────────────────────────────────────────────────────────────────────────────────

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
async function mount(t, el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  t.after(() => (root.unmount(), host.remove()));
  root.render(el);
  await settle();
  return { host, render: async (next) => (root.render(next), settle()) };
}
const button = (host, name) => [...host.querySelectorAll('button')].find((b) => plain(b.textContent).trim().startsWith(name));

/** The item as App.tsx wires it, with what it told the page. */
function Page({ accounts, bots = [ANN], log }) {
  const { item, putAway } = m.useSignInEnds(accounts, ENGINES, bots);
  log.item = item;
  return h(m.SignInEndsNeedsYou, {
    item,
    onSignIn: (id) => log.signIn.push(id),
    onPutAway: putAway,
    onOpened: () => log.opened++,
    onWaiting: (n) => (log.waiting = n),
  });
}
const newLog = () => ({ signIn: [], opened: 0, waiting: 0, item: null });

test('the item counts as one, opens the account, and Not now leaves a quiet line with the focus', async (t) => {
  Date.now = () => NOW;
  const log = newLog();
  const accounts = [sys('2026-12-28T10:00:00Z')];
  const { host, render } = await mount(t, h(Page, { accounts, log }));
  assert.equal(host.querySelector('h3').textContent, 'Needs you: Claude sign-in');
  assert.ok(host.querySelector('[data-needs-you]'));
  assert.equal(log.waiting, 1);
  assert.equal(log.opened, 1, 'the accounts are read again when Needs you opens with it');
  button(host, 'Sign in again').click();
  assert.deepEqual(log.signIn, ['sys']);

  button(host, 'Not now').click();
  await settle();
  assert.equal(log.waiting, 0, 'the count drops at once');
  assert.ok(!host.querySelector('[data-needs-you]'));
  assert.equal(plain(document.activeElement.textContent), 'Put away until Sun, Dec 27.');
  assert.ok(!button(host, 'Sign in again'));

  // The next visit has no line, and on the day before the end it is back.
  await render(h(Page, { key: 'again', accounts, log }));
  assert.equal(host.textContent, '');
  Date.now = () => Date.parse('2026-12-27T08:00:00Z');
  window.dispatchEvent(new window.Event('focus'));
  await settle();
  assert.equal(log.item?.status, 'Ends tomorrow');
  assert.ok(!button(host, 'Not now'));
  // A new sign-in clears it.
  await render(h(Page, { key: 'again', accounts: [sys('2027-01-26T10:00:00Z')], log }));
  assert.equal(host.textContent, '');
  assert.equal(log.waiting, 0);
});

test('when the choice can’t be saved it still holds until the page is reloaded', async (t) => {
  Date.now = () => NOW;
  const proto = Object.getPrototypeOf(localStorage);
  const { setItem } = proto;
  proto.setItem = () => {
    throw new Error('full');
  };
  t.after(() => (proto.setItem = setItem));
  const log = newLog();
  const { host } = await mount(t, h(Page, { accounts: [sys('2026-12-28')], log }));
  button(host, 'Not now').click();
  await settle();
  assert.equal(log.waiting, 0);
});

test('the words change by themselves at midnight and when the time passes, with no call', async (t) => {
  const timers = [];
  const { setTimeout: real } = window;
  window.setTimeout = (fn, ms) => timers.push({ fn, ms });
  t.after(() => (window.setTimeout = real));
  Date.now = () => NOW;
  const end = '2026-12-26T10:00:00Z';
  assert.equal(m.nextSignInChange([sys(end)], NOW), Date.parse('2026-12-26T00:00:00Z'));
  assert.equal(m.nextSignInChange([sys(end)], Date.parse('2026-12-26T00:00:00Z')), Date.parse(end));
  const log = newLog();
  await mount(t, h(Page, { accounts: [sys(end)], log }));
  assert.equal(log.item.status, 'Ends tomorrow');
  for (const [at, status] of [['2026-12-26T00:00:00Z', 'Ends today'], [end, 'Can stop any time']]) {
    const wait = timers.at(-1);
    assert.equal(Date.now() + wait.ms, Date.parse(at));
    Date.now = () => Date.parse(at);
    wait.fn();
    await settle();
    assert.equal(log.item.status, status);
  }
});

test('kwant Cloud shows nothing, even with a date', async (t) => {
  Date.now = () => NOW;
  m.hostedStore.prime({ hosted: true, accountUrl: null });
  t.after(() => m.hostedStore.prime(m.NOT_HOSTED));
  const log = newLog();
  const { host } = await mount(t, h(Page, { accounts: [sys('2026-12-27')], log }));
  assert.equal(log.item, null);
  assert.equal(host.textContent, '');
});

const settings = (accounts, over = {}) => {
  const state = { profiles: accounts, error: null, reload: async () => {} };
  return h(m.AppsAccounts, {
    spaceName: 'Home', spaceMode: 'ask', kwants: [ANN],
    data: { connections: accounts.map((a) => ({ id: `account:${a.id}`, kind: 'account', status: 'connected', used_by: [], name: a.name })), counts: {}, vault: { status: 'ok' }, catalog: [] },
    profiles: accounts, engines: ENGINES,
    manageAccounts: (shared) => h(m.EnginesPanel, { api: { ...shared.engines, engines: ENGINES, reload: async () => {} }, accounts: over.accounts ?? state, signInEnds: shared.signInEnds, hideRoutes: true }),
    ...over.props,
  });
};
const card = (host, id) => host.querySelector(`[data-manage-accounts] [data-profile-id="${id}"]`);
const row = (host, id) => host.querySelector(`[data-account-order] [data-account="${id}"]`);

test('the row says it, and its button opens that account’s own Sign in again', async (t) => {
  Date.now = () => NOW;
  const { host } = await mount(t, settings([sys('2026-12-31T10:00:00Z'), added('work', 'Work', '2026-12-27T10:00:00Z')]));
  assert.equal(row(host, 'sys').querySelector('[data-sign-in-ends]').dataset.signInEnds, 'calm');
  assert.equal(row(host, 'work').querySelector('[data-sign-in-ends]').dataset.signInEnds, 'urgent');
  assert.equal(plain(row(host, 'work').querySelector('[data-sign-in-ends]').textContent), 'This sign-in ends by Sun, Dec 27. After that, bots can’t use it.');
  for (const id of ['work', 'sys']) {
    const details = host.querySelector('[data-manage-accounts]');
    if (details.open) {
      details.open = false;
      await settle();
    }
    row(host, id).querySelector('[data-row-sign-in-again]').click();
    await settle();
    assert.ok(card(host, id).contains(document.activeElement), id);
    assert.equal(document.activeElement.textContent.trim(), 'Sign in again');
    assert.ok(!host.querySelector('[data-row-sign-in-again]'), 'one such button at a time');
    assert.ok(row(host, id).querySelector('[data-sign-in-ends]'), 'the sentence stays');
  }
  // This computer: next to Sign out.
  assert.ok(button(card(host, 'sys'), 'Sign out'));
});

test('from Needs you, Settings opens at the account with its Sign in again focused', async (t) => {
  Date.now = () => NOW;
  const { host } = await mount(t, settings([sys('2026-12-27')], { props: { section: 'accounts', sectionSeq: 1, focusAccount: 'sys' } }));
  assert.ok(host.querySelector('[data-manage-accounts]').open);
  assert.ok(document.activeElement.hasAttribute('data-sign-in-again'));
  assert.ok(card(host, 'sys').contains(document.activeElement));
});

test('without an end date the cards stay as they are', async (t) => {
  Date.now = () => NOW;
  const { host } = await mount(t, settings([sys(null), added('work', 'Work', '2027-02-01')], { props: { section: 'accounts', sectionSeq: 1, focusAccount: 'sys' } }));
  assert.ok(!host.querySelector('[data-manage-accounts]').open);
  assert.ok(row(host, 'sys').contains(document.activeElement), 'the row, as before');
  assert.ok(!host.querySelector('[data-sign-in-ends], [data-row-sign-in-again]'));
  host.querySelector('[data-manage-accounts]').open = true;
  await settle();
  assert.ok(!button(card(host, 'sys'), 'Sign in again'));
  assert.ok(!host.querySelector('[data-sign-in-again]'));
});

test('signing in again on this computer clears the row and puts the focus back on it', async (t) => {
  Date.now = () => NOW;
  window.open = () => null;
  const calls = [];
  g.fetch = async (url, init = {}) => {
    calls.push(`${init.method ?? 'GET'} ${url}`);
    if (!String(url).startsWith('/api/engines/claude/login')) return { ok: true, status: 200, json: async () => ({}) };
    const state = String(url).endsWith('/code') ? 'done' : 'waiting_for_code';
    return { ok: true, status: 200, json: async () => ({ session_id: 's1', state, detail: null, url: 'https://claude.ai/oauth/authorize', expires_at: '' }) };
  };
  let page;
  const show = (end) => {
    const accounts = [sys(end)];
    return settings(accounts, { accounts: { profiles: accounts, error: null, reload: async () => void (await page.render(show('2027-01-25T10:00:00Z'))) } });
  };
  page = await mount(t, show('2026-12-27'));
  const { host } = page;
  row(host, 'sys').querySelector('[data-row-sign-in-again]').click();
  await settle();
  document.activeElement.click();
  await settle();
  const code = host.querySelector('input[placeholder="Paste the code"]');
  assert.equal(document.activeElement, code);
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(code, 'made-up-code');
  code.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  button(host, 'Finish sign-in').click();
  await settle();
  await settle();
  assert.ok(calls.includes('POST /api/engines/claude/login/s1/code'), calls.join('\n'));
  assert.ok(!calls.some((c) => c.includes('logout')), 'never signs out first');
  assert.ok(!host.querySelector('[data-sign-in-ends], [data-sign-in-again]'));
  assert.equal(document.activeElement, row(host, 'sys').querySelector('[data-row-menu]'));
});

test('the one Needs you number takes the item on every page', () => {
  const app = src('App.tsx');
  assert.match(app, /stripsNeeds = Math\.max\([^;]*signInEnds\.item \? 1 : 0[^;]*, stripsWaiting\)/);
  assert.match(app, /stripsWaiting = [^;]*\bendRows\b/);
  assert.match(app, /<SignInEndsNeedsYou item=\{signInEnds\.item\} onSignIn=\{openSettings\}/);
});
