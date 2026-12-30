// The "Needs you" row shows one line per bot: something to check first comes before every other question or stop,
// however old; only an approval goes before it. The server marks such an item with `check_question`.
// /api/away lists `waiting` newest first, so the lists here do too.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { needsYouRows, attentionRows } from './src/chatsTab';
`);

const NOW = Date.parse('2026-12-20T12:00:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const DAY = 24 * 60;
const item = (kind, id, min, over = {}) => ({
  kind, id, kwant_id: 'ben', kwant_name: 'Ben', title: '', summary: '', status: 'open', timestamp: at(min),
  link: { thread_id: null, channel_id: null, direct_kwant_id: 'ben' }, ...over,
});
const CHECK = 'Check whether the mail went out';
const STOP = "Ben's reply was cut off";
const check = (min = 5, over = {}) => item('stopped', 'check', min, { title: CHECK, check_question: true, ...over });
const stop = (min = DAY) => item('stopped', 'stop', min, { title: STOP, link: { thread_id: 't1', channel_id: null, direct_kwant_id: null } });
const row = (waiting, steps = {}) => {
  const rows = m.needsYouRows(waiting, steps, new Set(['ben']));
  assert.equal(rows.length, 1, 'one row per bot');
  return rows[0];
};

test('an older stop in another chat and a newer check question: the check question is the line', () => {
  const r = row([check(), stop()]);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
});

test('an older question and a newer check question: the check question is the line', () => {
  const r = row([check(), item('question', 'q', DAY)]);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
});

test('two check questions and an older stop: the older check question is the line', () => {
  const r = row([check(5, { id: 'newer', title: 'Newer' }), check(30), stop()]);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
});

test('the row keeps the time of the bot’s oldest item, not the check question’s', () => {
  const r = row([check(), stop()]);
  assert.equal(r.item.id, 'check');
  assert.equal(r.at, Date.parse(at(DAY)));
});

test('the sidebar row carries the check question and its item', () => {
  const needs = m.needsYouRows([check(), stop()], {}, new Set(['ben']));
  const [r] = m.attentionRows({ kwants: [{ id: 'ben', name: 'Ben' }], needs, now: NOW });
  assert.equal(r.rank, 1);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
});

// Guards: these hold with and without the change.

test('guard: an approval wins over a check question and an older stop, whichever is older', () => {
  const approval = (min) => item('approval', 'a', min, { tool_name: 'send_email' });
  for (const list of [[approval(1), check(), stop()], [check(), approval(60), stop()], [check(), stop(), approval(2 * DAY)]]) {
    const r = row(list);
    assert.equal(r.line, 'Wants to send an email');
    assert.equal(r.item.id, 'a');
  }
});

test('guard: an older check question stays the line beside a newer stop', () => {
  assert.equal(row([stop(5), check(30)]).item.id, 'check');
});

test('guard: a check question alone, or beside a browser step, is the line', () => {
  assert.equal(row([check()]).line, CHECK);
  assert.equal(row([check()], { ben: 1 }).line, CHECK);
});

test('guard: without the field (an older server) the oldest item stays the line', () => {
  const r = row([check(5, { check_question: undefined }), stop()]);
  assert.equal(r.line, STOP);
  assert.equal(r.item.id, 'stop');
  assert.equal(r.at, Date.parse(at(DAY)));
});

test('guard: the order of the bots stays by each one’s oldest item', () => {
  const ann = item('question', 'ann-q', 60, { kwant_id: 'ann', kwant_name: 'Ann' });
  const cal = item('question', 'cal-q', 2 * DAY, { kwant_id: 'cal', kwant_name: 'Cal' });
  const rows = m.needsYouRows([check(), ann, stop(), cal], {}, new Set(['ann', 'ben', 'cal']));
  assert.deepEqual(rows.map((r) => r.kwant_id), ['cal', 'ben', 'ann']);
});
