// Settings → Coding agents: the list is read once, when the card opens, and a connection's activity each time it is
// opened. So the activity can be newer than the row above it: the row then takes the later time, and keeps it.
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
  import { CodingAgents } from './src/components/CodingAgents';
  export { React, CodingAgents };
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
`);

const doc = dom.window.document;
const TOKEN = 'kag_' + 'A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8S9t0U1v'.slice(0, 43);
/** Ten seconds past the minute, so a slow run still reads the same "2 min ago". */
const minutesAgo = (n) => new Date(Date.now() - n * 60_000 - 10_000).toISOString();
const conn = (id, last_used_at = null) => ({ id, name: id, space_ids: ['spc_default'], bots: 'all', created_at: '2026-12-01T10:00:00Z', last_used_at });
const call = (at, outcome = 'ok') => ({ connection_id: 'x', connection_name: 'x', tool: 'ask', bot: 'Ann', outcome, at });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** Waits for the thing the next step needs, 5 s at most, and says what was missing. */
async function until(what, get) {
  const end = Date.now() + 5000;
  for (;;) {
    const got = get();
    if (got) return got;
    if (Date.now() > end) assert.fail(`waited 5 s, still missing: ${what}`);
    await wait(5);
  }
}

const card = () => doc.querySelector('[data-coding-agents]');
const row = (id) => card().querySelector(`[data-agent-row="${id}"]`);
const rows = () => [...card().querySelectorAll('[data-agent-row]')].map((r) => r.dataset.agentRow);
const button = (el, name) => [...el.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const click = (el) => m.flushSync(() => el.click());
/** "2 min ago" of the row's "Added Dec 1, 2026 · Last used 2 min ago". */
const used = (id) => row(id).querySelectorAll('p')[2].textContent.split('Last used ')[1];

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** The whole card with these connections. `activity` answers each request for a connection's activity; `asked` has every request. */
async function open(t, connections, activity) {
  const asked = [];
  const send = async (url, init = {}) => {
    asked.push(`${init.method ?? 'GET'} ${url}`);
    if (init.method === 'POST') return json({ connection: conn('Cursor'), token: TOKEN }, 201);
    if (init.method === 'DELETE') return new Response(null, { status: 204 });
    if (url.endsWith('/activity')) return activity(url);
    if (url === '/api/agent-connections') return json({ connections, max: 10 });
    if (url === '/api/spaces') return json([{ id: 'spc_default', name: 'Work', archived_at: null }]);
    return json(url.startsWith('/api/kwants') ? [{ id: 'kw_1', name: 'Ann' }] : []);
  };
  const host = doc.body.appendChild(doc.createElement('div'));
  const root = m.createRoot(host);
  t.after(() => {
    root.unmount();
    host.remove();
  });
  m.flushSync(() => root.render(m.React.createElement(m.CodingAgents, { send, currentSpace: 'spc_default', origin: 'https://kwant.example' })));
  await until('the rows', () => rows().length === connections.length);
  return asked;
}

const toggle = (id) => click(button(row(id), 'Recent activity'));
/** Opens a row's activity and waits until it says `line`. */
async function openActivity(id, line) {
  toggle(id);
  await until(`"${line}" in the activity of ${id}`, () => row(id).textContent.includes(line));
}

/** These calls as the answer to every activity request, but only once the test lets it go. */
function held(calls) {
  let answer;
  const go = new Promise((r) => (answer = r));
  return { activity: () => go.then(() => json({ calls })), answer };
}

// ---------------------------------------------------------------- the row takes the newer time

test('never used when the card opened, then a call: the row says when, also after the activity is closed', async (t) => {
  const asked = await open(t, [conn('Codex')], () => json({ calls: [call(minutesAgo(2)), call(minutesAgo(30))] }));
  assert.equal(used('Codex'), 'Never');
  await openActivity('Codex', 'Asked Ann');
  assert.equal(used('Codex'), '2 min ago');
  toggle('Codex');
  assert.ok(!row('Codex').textContent.includes('Asked Ann'), 'the activity is closed');
  assert.equal(used('Codex'), '2 min ago');
  assert.equal(asked.filter((a) => a === 'GET /api/agent-connections').length, 1, 'the list is not asked for again');
  assert.equal(asked.filter((a) => a.endsWith('/activity')).length, 1);
});

test('a refused call counts too', async (t) => {
  await open(t, [conn('Codex')], () => json({ calls: [call(minutesAgo(2), 'refused')] }));
  await openActivity('Codex', 'Asked Ann, refused');
  assert.equal(used('Codex'), '2 min ago');
  toggle('Codex');
  assert.equal(used('Codex'), '2 min ago');
});

test('an older time in the row makes way for the newer call', async (t) => {
  await open(t, [conn('Codex', minutesAgo(180))], () => json({ calls: [call(minutesAgo(2))] }));
  assert.equal(used('Codex'), '3 h ago');
  await openActivity('Codex', 'Asked Ann');
  assert.equal(used('Codex'), '2 min ago');
});

test('Retry in the activity does the same as opening it', async (t) => {
  let tries = 0;
  await open(t, [conn('Codex')], () => (++tries === 1 ? json({}, 500) : json({ calls: [call(minutesAgo(2))] })));
  await openActivity('Codex', 'Couldn’t load recent activity.');
  assert.equal(used('Codex'), 'Never');
  click(button(row('Codex'), 'Retry'));
  await until('the call', () => row('Codex').textContent.includes('Asked Ann'));
  assert.equal(used('Codex'), '2 min ago');
});

test('activity closed before its answer: the row still takes the time', async (t) => {
  const late = held([call(minutesAgo(2))]);
  await open(t, [conn('Codex')], late.activity);
  await openActivity('Codex', 'Loading…');
  toggle('Codex');
  late.answer();
  await until('the new time in the row', () => used('Codex') === '2 min ago');
  assert.ok(!row('Codex').textContent.includes('Asked Ann'), 'the activity stays closed');
});

// ---------------------------------------------------------------- and nothing else changes

test('guard: a row newer than the newest call keeps its time', async (t) => {
  await open(t, [conn('Codex', minutesAgo(2))], () => json({ calls: [call(minutesAgo(30))] }));
  await openActivity('Codex', 'Asked Ann');
  assert.equal(used('Codex'), '2 min ago');
});

test('guard: no calls yet keeps "Never"', async (t) => {
  await open(t, [conn('Codex')], () => json({ calls: [] }));
  await openActivity('Codex', 'Nothing yet.');
  assert.equal(used('Codex'), 'Never');
});

test('guard: a call without a readable time keeps the row’s time', async (t) => {
  await open(t, [conn('Codex', minutesAgo(5)), conn('Claude Code')], () => json({ calls: [call('soon'), call('')] }));
  await openActivity('Codex', 'Asked Ann');
  await openActivity('Claude Code', 'Asked Ann');
  assert.equal(used('Codex'), '5 min ago');
  assert.equal(used('Claude Code'), 'Never');
});

test('guard: activity that didn’t load changes nothing', async (t) => {
  await open(t, [conn('Codex', minutesAgo(5))], () => json({}, 500));
  await openActivity('Codex', 'Couldn’t load recent activity.');
  assert.equal(used('Codex'), '5 min ago');
});

test('guard: another connection’s row keeps its own time', async (t) => {
  await open(t, [conn('Codex'), conn('Claude Code'), conn('Laptop', minutesAgo(30))], () => json({ calls: [call(minutesAgo(2))] }));
  await openActivity('Codex', 'Asked Ann');
  assert.equal(used('Claude Code'), 'Never');
  assert.equal(used('Laptop'), '30 min ago');
});

test('guard: a connection made while the activity loads stays in the list', async (t) => {
  const late = held([call(minutesAgo(2))]);
  await open(t, [conn('Codex')], late.activity);
  await openActivity('Codex', 'Loading…');
  click(await until('the button that adds one', () => card().querySelector('[data-agent-add]:not(:disabled)')));
  const name = await until('the form', () => card().querySelector('[data-agent-new] input:not([type])'));
  Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(name, 'Cursor');
  m.flushSync(() => name.dispatchEvent(new dom.window.Event('input', { bubbles: true })));
  click(await until('Create', () => card().querySelector('[data-agent-new] button[type="submit"]:not(:disabled)')));
  await until('the new row', () => row('Cursor'));
  late.answer();
  await until('the call', () => row('Codex').textContent.includes('Asked Ann'));
  assert.deepEqual(rows(), ['Cursor', 'Codex']);
  assert.equal(used('Cursor'), 'Never');
});

test('guard: connections revoked while the activity loads stay gone', async (t) => {
  const late = held([call(minutesAgo(2))]);
  await open(t, [conn('Codex'), conn('Claude Code'), conn('Laptop')], late.activity);
  await openActivity('Codex', 'Loading…');
  await openActivity('Laptop', 'Loading…');
  for (const id of ['Claude Code', 'Laptop']) {
    click(button(row(id), 'Revoke'));
    click(row(id).querySelector('[data-agent-revoke]'));
    await until(`${id} gone`, () => !row(id));
  }
  late.answer();
  await until('the call', () => row('Codex').textContent.includes('Asked Ann'));
  assert.deepEqual(rows(), ['Codex']);
});
