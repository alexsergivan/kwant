// routine-history-says-check-first: a run that stopped at a browser step to check before it runs again says so in
// Routines › History, in the notice's own words and with the reason after them, not as the server's stored error.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { RunRow } from './src/components/RoutinesPanel';
  export * from './src/spendStop';
  export const run = (props) => renderToStaticMarkup(React.createElement(RunRow, props));
`);

const SENTENCE = 'It stopped at a step that may have sent, posted or paid for something. Check whether it went through before you run it again.';
// As the server stores it: `routine_turn_error` in front of `unwatched_failure` (src/server/routes.rs, busy_retry.rs)
const STORED = "the bot's turn failed: the browser was busy at `browser_click`, a step that may reach outside (a send, a post, a payment), so it wasn't run again by itself. Check whether it went through before running it again";
const WHY = 'API Error: 500 Internal server error';
const note = (error, over = {}) => m.routineRunNote({ status: 'error', error, ...over });
const rose = (text) => ({ text, quiet: false });

// Whole paths, so scripts/test_ci_changes.py sees which files this test reads.
const BUSY_RETRY = readFileSync(new URL('../../src/server/busy_retry.rs', import.meta.url), 'utf8');
const SCHEDULER = readFileSync(new URL('../../src/server/scheduler.rs', import.meta.url), 'utf8');

test('check first in History: the pieces are the server’s own (src/server/busy_retry.rs)', () => {
  const rs = BUSY_RETRY;
  for (const name of ['BUSY_OUTWARD', 'OUTWARD_TAIL', 'OUTWARD_END']) {
    const said = rs.match(new RegExp(`^const ${name}: &str = "([^"]+)";$`, 'm'))?.[1];
    assert.ok(said, `${name} is in busy_retry.rs`);
    assert.equal(m[name], said, name);
  }
});

test('check first in History: the sentence is the notice’s own, word for word (src/server/scheduler.rs)', () => {
  const fn = SCHEDULER.match(/^fn check_first_body\([\s\S]*?^}/m)?.[0] ?? '';
  const body = fn.match(/let body = "([^"]+)";/)?.[1].replace(/\\\n\s*/g, '');
  const withWhy = fn.match(/format!\("([^"]+)"\)/)?.[1];
  assert.ok(body && withWhy, 'check_first_body is in scheduler.rs');
  assert.equal(m.CHECK_FIRST_BODY, body);
  assert.deepEqual(note(`${STORED}: ${WHY}`), rose(withWhy.replace('{body}', body).replace('{why}', WHY)));
});

test('check first in History: what to check, then the whole reason, for error and incomplete', () => {
  for (const status of ['error', 'incomplete']) {
    assert.deepEqual(note(`${STORED}: ${WHY}`, { status }), rose(`${SENTENCE} Why it stopped: ${WHY}.`), status);
    for (const bare of [STORED, `${STORED}.`, `${STORED}: `, `${STORED}: .`]) assert.deepEqual(note(bare, { status }), rose(SENTENCE), `${status}: ${bare.slice(-3)}`);
  }
  assert.deepEqual(note(`${STORED}: It got stuck, so the work was stopped.`), rose(`${SENTENCE} Why it stopped: It got stuck, so the work was stopped.`), 'one full stop');
  // The notice cuts a long reason; History has the room.
  const long = 'x'.repeat(500);
  assert.deepEqual(note(`${STORED}: ${long}`), rose(`${SENTENCE} Why it stopped: ${long}.`));
});

test('check first in History: the reason loses the chat’s own "⚠️ [Bot]", as in the notice', () => {
  assert.deepEqual(note(`${STORED}: ⚠️ [Juniper] The model sent nothing for 300 s, so this reply was stopped.`), rose(`${SENTENCE} Why it stopped: The model sent nothing for 300 s, so this reply was stopped.`));
  assert.deepEqual(note(`${STORED}: [E42] refused`), rose(`${SENTENCE} Why it stopped: [E42] refused.`), 'only after the sign');
});

test('check first in History: upper and lower case, as the server reads it', () => {
  assert.deepEqual(note(STORED.toUpperCase()), rose(SENTENCE));
  assert.deepEqual(note(STORED.toLowerCase()), rose(SENTENCE));
});

test('check first in History: why the run was late stays in front, in the failure’s tone', () => {
  const late = 'Ran late: this computer was asleep at 9:00.';
  assert.deepEqual(note(`${STORED}: ${WHY}`, { note: late }), rose(`${late} ${SENTENCE} Why it stopped: ${WHY}.`));
});

const routine = { id: 'rt1', kwant_id: 'k1', channel_id: null, thread_id: null, name: 'Daily post' };
const row = (error, over = {}) => {
  const run = { id: 'r1', routine_id: 'rt1', trigger: 'schedule', started_at: '2026-12-25T09:00:00Z', ended_at: '2026-12-25T09:01:00Z', status: 'error', error, message_id: null, ...over };
  const li = new JSDOM(`<ul>${m.run({ routine, run })}</ul>`).window.document.querySelector('[data-run-row]');
  return { badge: li.querySelector('[data-run-badge]').textContent, note: li.lastElementChild.textContent, tone: li.lastElementChild.className };
};

test('History row: a run to check first reads as the notice, under Failed or A step failed', () => {
  for (const [status, badge] of [['error', 'Failed'], ['incomplete', 'A step failed']]) {
    const r = row(`${STORED}: ${WHY}`, { status });
    assert.equal(r.badge, badge);
    assert.equal(r.note, `${SENTENCE} Why it stopped: ${WHY}.`);
    assert.match(r.tone, /\btext-bad\/90/);
    assert.equal(row(STORED, { status }).note, SENTENCE);
  }
});

test('check first in History, guard: every other error and status keeps its text', () => {
  const others = [
    `the bot's turn failed: ${WHY}`,
    'the browser was busy at `browser_click`',
    'This is a step that may reach outside. Check whether it went through before running it again: no',
    "the bot's turn failed: the browser stayed busy after 3 automatic retries",
  ];
  for (const e of others) for (const status of ['error', 'incomplete']) assert.deepEqual(note(e, { status }), rose(e));
  assert.equal(note(STORED, { status: 'needs_you' }), null);
  assert.deepEqual(note(STORED, { status: 'skipped' }), rose(STORED));
});

test('History row, guard: an ordinary failed run shows its error as before', () => {
  const r = row(`the bot's turn failed: ${WHY}`);
  assert.equal(r.badge, 'Failed');
  assert.equal(r.note, `the bot's turn failed: ${WHY}`);
  assert.match(r.tone, /\btext-bad\/90/);
});
