// A card in Review says "Checking" only while a check that counts can still come back. Optional checks never verify a
// task, so a card with nothing else reads like one that wasn't checked: it waits for a look. The server says so with
// `checks_summary.required`, the number of required checks that count. Tests named "guard:" hold with and without it.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const m = await loadBundled(`export * from './src/missions';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { TaskCard } from './src/components/MissionBoardView';
  export const card = (p) => renderToStaticMarkup(React.createElement('ul', null, React.createElement(TaskCard, p)));
`);

const NOW = Date.parse('2026-12-20T12:00:00Z');
const sums = (over = {}) => ({ status: 'pending', passed: 0, failed: 0, needs_approval: 0, required_needs_approval: 0, waiting: 0, required: 0, total: 1, ...over });
const task = (summary, over = {}) => ({
  id: 't1', space_id: 's1', mission_id: null, mission_title: null, title: 'Write the pricing copy', acceptance: '', state: 'review', priority: 1,
  owner_kwant_id: 'k1', owner_name: 'Ann', suggested_kwant_id: null, budget_tokens: 0, spent_tokens: 1200, attempts: 0, max_attempts: 3,
  blocked_reason: null, source_kind: 'delegation', source_id: 'd1', channel_id: null, direct_kwant_id: null, thread_id: null, created_by: 'k2',
  created_at: '2026-12-20T09:00:00Z', updated_at: '2026-12-20T11:00:00Z', finished_at: null, depends_on: [], waiting_on: [], claim: null,
  needs_you: [], flags: [], reviewer: null, checks_summary: summary, ...over,
});
const QUILL = { reviewer: { kwant_id: 'k2', name: 'Quill' } };
/** The card's line, its chip, and everything it shows. */
const card = (summary, over) => {
  const t = task(summary, over);
  const shown = ui.card({ task: t, names: {}, now: NOW, onOpen: () => {} }).replace(/<[^>]+>/g, '|');
  const [line, chip] = [m.cardStatus(t, {}, NOW), m.checksText(summary, m.stoppedWaiting(t)).text];
  assert.ok(shown.includes(`|${line}|`) && shown.includes(`|${chip}|`), `the card shows both: ${shown}`);
  return { line, chip, shown };
};

// What the server sends for one optional check in each state: only a passed one shows in the numbers.
for (const [state, summary, chip] of [
  ['open', sums(), 'No required checks'],
  ['running', sums(), 'No required checks'],
  ['passed', sums({ passed: 1 }), '1 optional check passed'],
  ['failed', sums(), 'No required checks'],
]) {
  test(`only an optional check, ${state}: the card reads like one that wasn’t checked`, () => {
    const c = card(summary);
    assert.equal(c.line, 'Bot says done. Not checked yet');
    assert.equal(c.chip, chip);
    assert.doesNotMatch(c.shown, /checking/i);
    assert.equal(m.checksText(summary).tone, 'zinc', 'an optional pass is never the green of a check that counts');
  });
}

test('several optional checks passed: the chip says they are optional', () => {
  assert.equal(card(sums({ passed: 2, total: 3 })).chip, '2 optional checks passed');
});

test('only optional checks and a named reviewer: the card says who it waits for', () => {
  assert.equal(card(sums(), QUILL).line, 'Waiting for Quill to review');
  assert.equal(card(sums({ passed: 1 }), QUILL).line, 'Waiting for Quill to review');
});

test('only an optional check that waits for your OK: nothing is checking, and the grey note says it waits', () => {
  const c = card(sums({ needs_approval: 1 }));
  assert.deepEqual([c.line, c.chip], ['Bot says done. Not checked yet', 'No required checks']);
  assert.match(c.shown, /\|1 optional check waiting\|/);
  assert.doesNotMatch(c.shown, /checking|Needs you/i);
});

test('guard: a required check that runs still says Checking, with or without an optional one', () => {
  for (const over of [{}, QUILL]) {
    assert.deepEqual([card(sums({ required: 1 }), over).line, card(sums({ required: 1 }), over).chip], ['Bot says done. Checking', 'Checking']);
    assert.equal(card(sums({ required: 1, passed: 1, total: 2 }), over).chip, '1 check passed, still checking');
  }
});

test('guard: a server without the field reads as before', () => {
  const { required, ...old } = sums();
  assert.deepEqual([card(old).line, card(old).chip], ['Bot says done. Checking', 'Checking']);
  assert.equal(card({ ...old, passed: 1 }).chip, '1 check passed, still checking');
});

test('guard: what waits on you or on an outside service keeps its own words', () => {
  const allow = card(sums({ needs_approval: 1, required_needs_approval: 1 }));
  assert.deepEqual([allow.line, allow.chip], ['Waiting for you to allow 1 check', '1 check needs your OK']);
  const outside = card(sums({ waiting: 1 }));
  assert.deepEqual([outside.line, outside.chip], ['Bot says done', '1 check waiting']);
  const stopped = card(sums({ waiting: 1 }), { needs_you: [{ kind: 'check_timed_out', id: 'c1', text: 'The store review didn’t answer in 72 h.', actions: ['wait_more', 'verify'], wait_more_hours: 24 }] });
  assert.deepEqual([stopped.line, stopped.chip], ['Waiting for you: wait longer, or verify by hand', '1 check stopped waiting']);
});

test('guard: a card with no checks, and one whose checks passed or failed, read as before', () => {
  assert.deepEqual([card(sums({ status: 'not_checked', total: 0 })).line, card(sums({ status: 'not_checked', total: 0 })).chip], ['Bot says done. Not checked yet', 'Not checked']);
  assert.equal(card(sums({ status: 'passed', passed: 1, required: 1 })).chip, 'Check passed');
  assert.equal(card(sums({ status: 'failed', failed: 1, required: 1 })).chip, '1 check failed');
});
