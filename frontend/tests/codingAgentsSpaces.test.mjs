// Settings → Coding agents: the Connect form opened before the spaces have loaded. It says they are loading,
// ticks the current space when they arrive, offers Retry when they don't, and never overrides the person's choice.
// The same for one space's bots under "Only the bots I pick": "No bots in" is only for a space that really has none.
// And for the rows of the connections: an archived space is "Home (archived)", and "a removed space" is only for one
// that is in neither list once both are here.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

// The DOM exists before react-dom loads, so its event system is on.
const dom = new JSDOM('<!doctype html><body></body>', { url: 'https://kwant.example/settings', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'sessionStorage']) {
  Object.defineProperty(globalThis, k, { value: k === 'window' ? dom.window : dom.window[k], configurable: true, writable: true });
}
globalThis.requestAnimationFrame = (cb) => setTimeout(cb, 0);
globalThis.cancelAnimationFrame = (id) => clearTimeout(id);
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  import React from 'react';
  import { CodingAgents, NewConnectionForm } from './src/components/CodingAgents';
  export { React, CodingAgents, NewConnectionForm };
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
`);

const doc = dom.window.document;
const $ = (sel) => doc.querySelector(sel);
const WORK = { id: 'spc_default', name: 'Work', archived_at: null };
const HOME = { id: 'spc_home', name: 'Home', archived_at: null };
const LOADING = 'Loading your spaces…';
const FAILED = 'Couldn’t load your spaces.';
const EMPTY = 'No spaces to connect yet.';

/** Waits for the thing the next step needs, 5 s at most, and says what was missing. */
async function until(what, get) {
  const end = Date.now() + 5000;
  for (;;) {
    const got = get();
    if (got) return got;
    if (Date.now() > end) assert.fail(`waited 5 s, still missing: ${what}`);
    await new Promise((r) => setTimeout(r, 5));
  }
}

const form = () => $('[data-agent-new]');
const says = (line) => form().textContent.includes(line);
const box = (name) => [...form().querySelectorAll('input[type="checkbox"]')].find((i) => i.closest('label').textContent.trim() === name);
const button = (name) => [...form().querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const nameInput = () => form().querySelector('input:not([type])');
const click = (el) => m.flushSync(() => el.click());
const type = (value) => {
  const input = nameInput();
  Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(input, value);
  m.flushSync(() => input.dispatchEvent(new dom.window.Event('input', { bubbles: true })));
};

function mount(t, element) {
  const host = doc.body.appendChild(doc.createElement('div'));
  const root = m.createRoot(host);
  t.after(() => {
    root.unmount();
    host.remove();
  });
  const render = (el) => m.flushSync(() => root.render(el));
  render(element);
  return render;
}

/** The whole card with its form open. Every ask for the spaces, or for the archived ones, waits until the test answers it; `bots(spaceId)` answers for the bots. */
async function openCard(t, currentSpace, bots = () => [200, [{ id: 'kw_1', name: 'Vega' }]], connections = []) {
  const waiting = [];
  const waitingArchived = [];
  const asked = [];
  const posted = [];
  const reply = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
  const send = async (url, init = {}) => {
    asked.push(url);
    if (url === '/api/spaces?archived=1') return new Promise((resolve, reject) => waitingArchived.push({ resolve, reject }));
    if (url === '/api/spaces') return new Promise((resolve, reject) => waiting.push({ resolve, reject }));
    if (url.startsWith('/api/kwants')) return reply(...(await bots(new URL(url, 'https://kwant.example').searchParams.get('space'))));
    if (init.method === 'POST') {
      posted.push(JSON.parse(init.body));
      return reply(400, { error: 'Not in this test.' });
    }
    return reply(200, { connections, max: 10 });
  };
  mount(t, m.React.createElement(m.CodingAgents, { send, currentSpace, origin: 'https://kwant.example' }));
  click(await until('the button that adds one', () => $('[data-agent-add]:not(:disabled)')));
  await until('the form', form);
  const next = () => until('a request for the spaces', () => waiting.shift());
  const nextArchived = () => until('a request for the archived spaces', () => waitingArchived.shift());
  return {
    posted,
    askedArchived: () => asked.filter((url) => url.includes('archived')).length,
    arriveArchived: async (spaces) => (await nextArchived()).resolve(reply(200, spaces)),
    failArchived: async () => (await nextArchived()).resolve(reply(500, { error: 'busy' })),
    dropArchived: async () => (await nextArchived()).reject(new TypeError('Failed to fetch')),
    arrive: async (spaces) => (await next()).resolve(reply(200, spaces)),
    fail: async () => (await next()).resolve(reply(500, { error: 'busy' })),
    drop: async () => (await next()).reject(new TypeError('Failed to fetch')),
  };
}

test('opened before the spaces arrive: it says so, then ticks the current space, and Create works', async (t) => {
  const card = await openCard(t, 'spc_home');
  assert.ok(says(LOADING), 'the loading line');
  assert.ok(!says(EMPTY), 'not "no spaces" while they load');
  type('Cursor');
  const input = nameInput();
  input.focus();
  assert.ok(button('Create').disabled, 'nothing to connect to yet');

  await card.arrive([WORK, HOME]);
  await until('the spaces', () => box('Home'));
  assert.ok(box('Home').checked, 'the current space is ticked');
  assert.ok(!box('Work').checked, 'and only that one');
  assert.ok(!says(LOADING), 'the loading line is gone');
  assert.equal(nameInput(), input, 'the same field');
  assert.equal(input.value, 'Cursor', 'the typed name stays');
  assert.equal(doc.activeElement, input, 'focus stays in the name');

  assert.ok(!button('Create').disabled, 'Create can be pressed');
  click(button('Create'));
  await until('the create call', () => card.posted.length);
  assert.deepEqual(card.posted, [{ name: 'Cursor', space_ids: ['spc_home'], bots: 'all' }]);
});

test('no current space: the first is ticked, and once the person unticks it a new list leaves it unticked', async (t) => {
  const space = (s) => ({ id: s.id, name: s.name, bots: [] });
  const el = (spaces, spacesState) =>
    m.React.createElement(m.NewConnectionForm, { spaces, spacesState, busy: false, error: null, onCreate() {}, onCancel() {}, initialSpace: null });
  const render = mount(t, el([], 'loading'));
  render(el([space(WORK), space(HOME)], 'ready'));
  assert.ok(box('Work').checked, 'the first space is ticked');
  assert.ok(!box('Home').checked);
  click(box('Work'));
  assert.ok(!box('Work').checked, 'unticked by the person');
  render(el([], 'loading'));
  render(el([space(WORK), space(HOME)], 'ready'));
  assert.ok(!box('Work').checked, 'still unticked');
  assert.ok(!box('Home').checked, 'and nothing else is ticked instead');
});

for (const [how, breaks] of [['the server answers with an error', 'fail'], ['the network drops', 'drop']]) {
  test(`the spaces fail to load (${how}): the sentence and Retry, which keeps the name and focus`, async (t) => {
    const card = await openCard(t, 'spc_default');
    type('Codex');
    await card[breaks]();
    const retry = await until('Retry', () => button('Retry'));
    assert.ok(says(FAILED), 'says what failed');
    assert.ok(!says(EMPTY), 'not "no spaces" when we don’t know');
    retry.focus();
    click(retry);
    await until('the loading line again', () => says(LOADING));
    assert.ok(form().contains(doc.activeElement), 'focus stays in the form when Retry goes');

    await card.arrive([WORK, HOME]);
    await until('the spaces', () => box('Work'));
    assert.ok(box('Work').checked, 'the current space is ticked');
    assert.equal(nameInput().value, 'Codex', 'the typed name stays');
    assert.equal(doc.activeElement, form().querySelector('[data-agent-spaces]'), 'focus is on the group of spaces');
    assert.ok(!button('Create').disabled, 'Create can be pressed');
  });
}

test('really no spaces: only then "No spaces to connect yet."', async (t) => {
  const card = await openCard(t, null);
  assert.ok(!says(EMPTY), 'not while they load');
  await card.arrive([{ ...HOME, archived_at: '2026-12-01T00:00:00Z' }]);
  await until('the empty line', () => says(EMPTY));
  assert.ok(!says(LOADING) && !says(FAILED));
  assert.ok(!button('Retry'), 'nothing to retry');
  assert.ok(button('Create').disabled);
});

const NO_BOTS = 'No bots in';
const BOTS_FAILED = 'Couldn’t load the bots in Work.';
const BOTS_LOADING = 'Loading the bots in Work…';
const PIP = [200, [{ id: 'kw_pip', name: 'Pip' }]];
const VEGA = [200, [{ id: 'kw_vega', name: 'Vega' }]];
const radio = (name) => [...form().querySelectorAll('input[type="radio"]')].find((i) => i.closest('label').textContent.trim() === name);

for (const [how, broken] of [
  ['the server answers with an error', async () => [500, { error: 'busy' }]],
  ['the network drops', async () => { throw new TypeError('Failed to fetch'); }],
  ['the answer is not a list', async () => [200, { error: 'busy' }]],
]) {
  test(`one space's bots fail to load (${how}): the sentence and Retry, which loads them and keeps the rest`, async (t) => {
    const asked = [];
    let work = broken;
    const card = await openCard(t, 'spc_default', async (space) => {
      asked.push(space);
      return space === 'spc_default' ? work() : PIP;
    });
    type('Codex');
    await card.arrive([WORK, HOME]);
    await until('the spaces', () => box('Work'));
    click(box('Home'));
    click(radio('Only the bots I pick'));
    assert.ok(says(BOTS_FAILED), 'says which bots didn’t load');
    assert.ok(!says(NO_BOTS), 'not "no bots" when we don’t know');
    click(box('Pip'));
    assert.deepEqual(asked, ['spc_default', 'spc_home']);

    // Retry that fails again: the sentence comes back.
    click(button('Retry'));
    await until('the sentence again', () => says(BOTS_FAILED) && button('Retry'));

    let answer;
    work = () => new Promise((resolve) => (answer = resolve));
    const retry = button('Retry');
    retry.focus();
    click(retry);
    await until('the loading line', () => says(BOTS_LOADING));
    assert.ok(!says(NO_BOTS) && !says(BOTS_FAILED), 'only the loading line while it asks');
    assert.equal(doc.activeElement?.getAttribute('aria-label'), 'Bots in Work', 'focus is on that space’s group');
    await until('the request', () => answer);
    answer(VEGA);
    await until('the bots', () => box('Vega'));

    assert.deepEqual(asked, ['spc_default', 'spc_home', 'spc_default', 'spc_default'], 'Retry asks for that space only');
    assert.ok(!says(BOTS_LOADING) && !button('Retry'));
    assert.equal(doc.activeElement?.getAttribute('aria-label'), 'Bots in Work', 'focus stays there');
    assert.equal(nameInput().value, 'Codex', 'the typed name stays');
    assert.ok(box('Work').checked && box('Home').checked, 'the ticked spaces stay');
    assert.ok(radio('Only the bots I pick').checked);
    assert.ok(box('Pip').checked, 'the bot ticked in the other space stays');
    assert.ok(!box('Vega').checked, 'the new ones start unticked');
    click(box('Vega'));
    click(button('Create'));
    await until('the create call', () => card.posted.length);
    assert.deepEqual(card.posted, [{ name: 'Codex', space_ids: ['spc_default', 'spc_home'], bots: ['kw_pip', 'kw_vega'] }]);
  });
}

test('a space that really has no bots says so, with nothing to retry', async (t) => {
  const card = await openCard(t, 'spc_default', () => [200, []]);
  await card.arrive([WORK]);
  await until('the space', () => box('Work'));
  click(radio('Only the bots I pick'));
  assert.ok(says('No bots in Work yet.'));
  assert.ok(!says(BOTS_FAILED) && !button('Retry'));
});

test('"All bots in these spaces" connects also when the list of bots didn’t load', async (t) => {
  const card = await openCard(t, 'spc_default', () => [500, { error: 'busy' }]);
  type('Cursor');
  await card.arrive([WORK]);
  await until('the space', () => box('Work'));
  assert.ok(!says(BOTS_FAILED), 'nothing to say while the list isn’t needed');
  click(button('Create'));
  await until('the create call', () => card.posted.length);
  assert.deepEqual(card.posted, [{ name: 'Cursor', space_ids: ['spc_default'], bots: 'all' }]);
});

const conn = (id, space_ids, bots) => ({ id, name: id, space_ids, bots, created_at: '2026-12-01T10:00:00Z', last_used_at: null });
const CONNECTIONS = [conn('agc_one', ['spc_default'], ['kw_1']), conn('agc_two', ['spc_default', 'spc_home'], 'all')];
/** What each connection reaches, as its row says it. */
const reaches = () => [...doc.querySelectorAll('[data-agent-row]')].map((row) => row.querySelectorAll('p')[1].textContent);
const COUNTS = ['1 space · 1 bot', '2 spaces · All bots'];
const NAMES = ['Work · Vega', 'Work and Home · All bots'];

test('a connection\'s row counts its spaces while they load, then names them', async (t) => {
  const card = await openCard(t, null, undefined, CONNECTIONS);
  assert.deepEqual(reaches(), COUNTS);
  await card.arrive([WORK, HOME]);
  await until('the names', () => reaches()[0] === NAMES[0]);
  assert.deepEqual(reaches(), NAMES);
});

for (const [how, breaks] of [['the server answers with an error', 'fail'], ['the network drops', 'drop']]) {
  test(`a connection's row counts its spaces when they fail to load (${how}), and names them after Retry`, async (t) => {
    const card = await openCard(t, null, undefined, CONNECTIONS);
    await card[breaks]();
    const retry = await until('Retry', () => button('Retry'));
    assert.deepEqual(reaches(), COUNTS, 'failed');
    click(retry);
    await until('the loading line', () => says(LOADING));
    assert.deepEqual(reaches(), COUNTS, 'while Retry asks');
    await card.arrive([WORK, HOME]);
    await until('the names', () => reaches()[0] === NAMES[0]);
    assert.deepEqual(reaches(), NAMES);
  });
}

const ARCHIVED_AT = '2026-12-02T00:00:00Z';
const HOME_ARCHIVED = { ...HOME, archived_at: ARCHIVED_AT };
const LAB_ARCHIVED = { id: 'spc_lab', name: 'Lab', archived_at: ARCHIVED_AT };
/** Long enough for an answer to reach the rows, for a check that nothing changes. */
const settle = () => new Promise((r) => setTimeout(r, 50));

test('a space that is really gone: "a removed space" once both lists are here, and several are counted', async (t) => {
  const card = await openCard(t, null, undefined, [
    conn('agc_gone', ['spc_gone'], ['kw_9']),
    conn('agc_some', ['spc_gone', 'spc_default'], 'all'),
    conn('agc_many', ['spc_gone', 'spc_default', 'spc_old'], 'all'),
  ]);
  assert.deepEqual(reaches(), ['1 space · 1 bot', '2 spaces · All bots', '3 spaces · All bots'], 'not while they load');
  await card.arrive([WORK]);
  await card.arriveArchived([]);
  await until('the removed ones', () => reaches()[0].includes('removed'));
  assert.deepEqual(reaches(), ['a removed space · 1 bot', 'Work and a removed space · All bots', 'Work and 2 removed spaces · All bots']);
});

for (const [what, ids, line] of [
  ['one archived space', ['spc_home'], 'Home (archived)'],
  ['an active and an archived space', ['spc_home', 'spc_default'], 'Work and Home (archived)'],
  ['one active, one archived and one removed space', ['spc_gone', 'spc_home', 'spc_default'], 'Work, Home (archived) and a removed space'],
  ['two archived spaces', ['spc_home', 'spc_lab'], 'Home (archived) and Lab (archived)'],
]) {
  test(`${what}: "${line}"`, async (t) => {
    const card = await openCard(t, null, undefined, [conn('agc_1', ids, 'all')]);
    await card.arrive([WORK]);
    await card.arriveArchived([HOME_ARCHIVED, LAB_ARCHIVED]);
    await until('the archived name', () => reaches()[0].includes('(archived)'));
    assert.deepEqual(reaches(), [`${line} · All bots`]);
    assert.equal(card.askedArchived(), 1, 'asked once');
  });
}

const SOME_ARCHIVED = [
  conn('agc_one', ['spc_home'], 'all'),
  conn('agc_two', ['spc_home', 'spc_lab'], 'all'),
  conn('agc_mixed', ['spc_home', 'spc_default'], 'all'),
  conn('agc_more', ['spc_home', 'spc_default', 'spc_lab'], 'all'),
];
const ARCHIVED_COUNTS = ['1 space · All bots', '2 spaces · All bots', 'Work and 1 other space · All bots', 'Work and 2 other spaces · All bots'];

test('while the archived spaces load, a space without a name is counted, never called removed', async (t) => {
  const card = await openCard(t, null, undefined, SOME_ARCHIVED);
  await card.arrive([WORK]);
  await until('the active name', () => reaches()[2].includes('Work'));
  assert.deepEqual(reaches(), ARCHIVED_COUNTS);
  await card.arriveArchived([HOME_ARCHIVED, LAB_ARCHIVED]);
  await until('the archived names', () => reaches()[0].includes('Home'));
  assert.deepEqual(reaches(), [
    'Home (archived) · All bots',
    'Home (archived) and Lab (archived) · All bots',
    'Work and Home (archived) · All bots',
    'Work, Home (archived) and Lab (archived) · All bots',
  ]);
});

for (const [how, breaks] of [['the server answers with an error', 'failArchived'], ['the network drops', 'dropArchived']]) {
  test(`the archived spaces fail to load (${how}): still counted, never called removed`, async (t) => {
    const card = await openCard(t, null, undefined, SOME_ARCHIVED);
    await card.arrive([WORK]);
    await card[breaks]();
    await settle();
    assert.deepEqual(reaches(), ARCHIVED_COUNTS);
    assert.equal(card.askedArchived(), 1, 'asked once');
  });
}

test('every space is active: the archived ones are never asked for', async (t) => {
  const card = await openCard(t, null, undefined, CONNECTIONS);
  await card.arrive([WORK, HOME]);
  await until('the names', () => reaches()[0] === NAMES[0]);
  await settle();
  assert.deepEqual(reaches(), NAMES);
  assert.equal(card.askedArchived(), 0);
});
