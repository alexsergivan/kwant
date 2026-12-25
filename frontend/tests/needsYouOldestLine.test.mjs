// The "Needs you" row shows one line per bot: when two of its open items rank the same, the older one's.
// /api/away lists `waiting` newest first, so the lists here do too.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { needsYouRows, attentionRows } from './src/chatsTab';
`);

const NOW = Date.parse('2026-12-20T12:00:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const item = (kind, id, timestamp, over = {}) => ({
  kind, id, kwant_id: 'ben', kwant_name: 'Ben', title: '', summary: '', status: 'open', timestamp,
  link: { thread_id: null, channel_id: null, direct_kwant_id: 'ben' }, ...over,
});
const CHECK = 'Check whether the mail went out';
const FAILED = "Ben's reply was cut off";
const check = (min = 30) => item('stopped', 'check', at(min), { title: CHECK });
const failed = (min = 5) => item('stopped', 'failed', at(min), { title: FAILED });
const row = (waiting, steps = {}) => {
  const rows = m.needsYouRows(waiting, steps, new Set(['ben']));
  assert.equal(rows.length, 1, 'one row per bot');
  return rows[0];
};

test('two stops of one bot: the row is the older one, line, item and time', () => {
  const r = row([failed(), check()]);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
  assert.equal(r.at, Date.parse(r.item.timestamp), 'the time belongs to the item shown');
});

test('a question and a later stop: the question stays the line', () => {
  const r = row([failed(), item('question', 'q', at(30))]);
  assert.equal(r.line, 'Asked you a question');
  assert.equal(r.item.id, 'q');
});

test('a stop and a later question: the stop stays the line', () => {
  const r = row([item('question', 'q', at(5)), check()]);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
});

test('two approvals: the older one is the line', () => {
  const r = row([item('approval', 'new', at(5), { tool_name: 'bash' }), item('approval', 'old', at(30), { tool_name: 'send_email' })]);
  assert.equal(r.line, 'Wants to send an email');
  assert.equal(r.item.id, 'old');
});

test('three stops of one bot: the oldest one is the line', () => {
  const r = row([item('stopped', 'newest', at(1), { title: 'Newest' }), failed(), check()]);
  assert.equal(r.item.id, 'check');
});

test('an item without a time gives way to one with a time', () => {
  const r = row([item('stopped', 'undated', '', { title: 'No time' }), check()]);
  assert.equal(r.line, CHECK);
  assert.equal(r.at, Date.parse(at(30)));
});

test('the sidebar row carries the older line and opens its item', () => {
  const kwants = [{ id: 'ben', name: 'Ben' }];
  const needs = m.needsYouRows([failed(), check()], {}, new Set(['ben']));
  const [r] = m.attentionRows({ kwants, needs, now: NOW });
  assert.equal(r.rank, 1);
  assert.equal(r.line, CHECK);
  assert.equal(r.item.id, 'check');
});

// Guards: these hold with and without the change.

test('guard: an approval beside an older stop is still the line, and the time is the stop’s', () => {
  const r = row([item('approval', 'a', at(5), { tool_name: 'send_email' }), check()]);
  assert.equal(r.line, 'Wants to send an email');
  assert.equal(r.item.id, 'a');
  assert.equal(r.at, Date.parse(at(30)));
});

test('guard: an older approval that comes later in the list still wins over a stop', () => {
  const r = row([failed(), item('approval', 'a', at(30), { tool_name: 'send_email' })]);
  assert.equal(r.item.id, 'a');
});

test('guard: an item without a time never replaces one with a time', () => {
  const r = row([check(), item('stopped', 'undated', 'not a time', { title: 'No time' })]);
  assert.equal(r.line, CHECK);
  assert.equal(r.at, Date.parse(at(30)));
});

test('guard: two items without a time, or with the same time, keep the first in the list', () => {
  assert.equal(row([item('stopped', 'one', ''), item('stopped', 'two', '')]).item.id, 'one');
  assert.equal(row([item('stopped', 'one', at(5)), item('stopped', 'two', at(5))]).item.id, 'one');
});

test('guard: a browser step beside a stop leaves the stop’s line', () => {
  assert.equal(row([check()], { ben: 1 }).line, CHECK);
});
