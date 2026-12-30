// The quiet "Check whether the newsletter went out · Open" line in a bot's own chat goes with the item the bot's sidebar row is
// about. It is left out only when that same item is in this chat's strip, not when any other item of the bot is.
// These tests run App.tsx's own line, so they show what the chat does and not only what the helper returns.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export * as chats from './src/chatsTab';
  export { asksHere, isHandOff, markHolds, openTarget } from './src/askHere';
`);
const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
const line = app.match(/const chatWait = (chatWaits\(botWaits, .+\));\n/)?.[1];
assert.ok(line, 'App.tsx still works out chatWait on one line');
const appChatWait = new Function('botWaits', 'asks', 'openedFinished', ...Object.keys(m.chats), `return ${line};`);

const NOW = Date.parse('2026-12-20T12:00:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const HERE = { direct: 'ann' };
const IN_CHAT = { thread_id: null, channel_id: null, direct_kwant_id: 'ann' };
const IN_THREAD = { thread_id: 't1', channel_id: null, direct_kwant_id: null };
const item = (kind, id, min, link, over = {}) => ({ kind, id, kwant_id: 'ann', kwant_name: 'Ann', title: id, summary: '', status: 'open', timestamp: at(min), link, ...over });
const stop = (min, link, over) => item('stopped', 'stop', min, link, { title: 'Ann’s reply was cut off', message_id: 'm-stop', ...over });
const check = (min, link) => item('stopped', 'check', min, link, { title: 'Check whether the newsletter went out', message_id: 'm-check', check_question: true });
const failure = (id, min, link) => item('delegation', id, min, link, { status: 'failed' });

/** Ann's row, this chat's strip and the line, put together as App.tsx does. */
function chat({ waiting = [], failed = [], reviews = [], steps = {}, cards = [], finished, here = HERE }) {
  const needs = m.chats.needsYouRows(m.markHolds(waiting, cards), steps, new Set(['ann']));
  const [row] = m.chats.attentionRows({ kwants: [{ id: 'ann', name: 'Ann' }], needs, failed, reviews, now: NOW });
  const asks = m.markHolds(m.asksHere([...waiting, ...failed.filter(m.isHandOff)], here), cards);
  return { row, strip: asks.map((a) => a.id), wait: appChatWait(row, asks, finished, ...Object.values(m.chats)) };
}

test('the row’s question is in a thread and an older stop is in this chat’s strip: the line leads to the thread', () => {
  const { row, strip, wait } = chat({ waiting: [check(5, IN_THREAD), stop(600, IN_CHAT)] });
  assert.equal(row.line, 'Check whether the newsletter went out');
  assert.deepEqual(strip, ['stop']);
  assert.equal(wait?.kind, 'attention');
  assert.equal(m.chats.waitsText(wait.row), 'Check whether the newsletter went out');
  const to = m.openTarget(wait.row.needs.item);
  assert.deepEqual([to.thread_id, to.focus], ['t1', 'm-check']);
});

test('the other way round: in the thread with the older stop, the line leads to the question in the bot’s chat', () => {
  const { strip, wait } = chat({ waiting: [check(5, IN_CHAT), stop(600, IN_THREAD)], here: { thread: 't1', kwant: 'ann' } });
  assert.deepEqual(strip, ['stop']);
  assert.equal(wait?.kind, 'attention');
  assert.equal(m.chats.waitsText(wait.row), 'Check whether the newsletter went out');
  assert.equal(m.openTarget(wait.row.needs.item).thread_id, null);
});

test('a failed hand-off in the strip and an older failure elsewhere: the line leads to the older one', () => {
  const { row, strip, wait } = chat({ failed: [failure('new', 10, IN_CHAT), failure('old', 60, IN_THREAD)] });
  assert.equal(row.rank, 2);
  assert.deepEqual(strip, ['new']);
  assert.equal(wait?.kind, 'attention');
  assert.equal(wait.row.item.id, 'old');
  assert.equal(m.openTarget(wait.row.item).thread_id, 't1');
});

test('a review that waits for you and a failed hand-off in the strip: the line leads to the review', () => {
  const review = { ...item('review', 'rev', 30, IN_CHAT), group: 'waiting_on_you' };
  const { strip, wait } = chat({ failed: [failure('new', 10, IN_CHAT)], reviews: [review] });
  assert.deepEqual(strip, ['new']);
  assert.equal(wait?.kind, 'attention');
  assert.equal(wait.row.review.id, 'rev');
  assert.equal(m.chats.waitsText(wait.row), 'Needs you: rev');
});

test('guard: the row’s own item is in this strip: no line, also with a finished item', () => {
  const waiting = [check(5, IN_CHAT), stop(600, IN_CHAT)];
  assert.equal(chat({ waiting }).wait, null);
  assert.equal(chat({ waiting, finished: item('delegation', 'done', 20, IN_THREAD, { status: 'completed' }) }).wait, null);
  // The row's item is here and the other one is in the thread: still nothing to add.
  assert.equal(chat({ waiting: [check(5, IN_CHAT), stop(600, IN_THREAD)] }).wait, null);
});

test('guard: two approvals, or a held push, in this chat never get a line back to the same chat', () => {
  const approvals = [item('approval', 'a2', 5, IN_CHAT, { tool_name: 'send_email' }), item('approval', 'a1', 30, IN_CHAT, { tool_name: 'bash' })];
  const two = chat({ waiting: approvals });
  assert.deepEqual([two.strip, two.wait], [['a1', 'a2'], null]);

  const push = stop(5, IN_CHAT, { id: 'push', title: 'Blocked: the push of feat/letter is held by pre-push card pp_1' });
  const card = { id: 'pp_1', kwant_id: 'ann', branch: 'feat/letter', status: 'blocked', updated_at: 2, checks: [], blockers: [] };
  const held = chat({ waiting: [push], cards: [card] });
  assert.ok(held.row.needs.item.prepush_hold, 'the row’s item is marked as held');
  assert.deepEqual([held.strip, held.wait], [['push'], null]);
  const both = chat({ waiting: [approvals[1], push], cards: [card] });
  assert.deepEqual([both.strip, both.wait], [['a1', 'push'], null]);
  // The bot is fixing the push itself: it is in neither, so nothing waits.
  const fixing = chat({ waiting: [push], cards: [{ ...card, fixing: true }] });
  assert.deepEqual([fixing.strip, fixing.wait], [[], null]);
});

test('guard: a row’s item that lives in this chat is always in its strip, whatever its kind', () => {
  for (const kind of ['approval', 'question', 'stopped']) {
    const c = chat({ waiting: [item(kind, 'own', 5, IN_CHAT)], failed: [failure('new', 10, IN_CHAT)] });
    assert.deepEqual([c.row.item.id, c.strip.includes('own'), c.wait], ['own', true, null], kind);
  }
  for (const kind of ['delegation', 'routine_run']) {
    const c = chat({ failed: [item(kind, 'own', 60, IN_CHAT, { status: 'failed' }), failure('new', 10, IN_CHAT)] });
    assert.deepEqual([c.row.item.id, c.strip.includes('own'), c.wait], ['own', true, null], kind);
  }
});

test('guard: a browser step alone keeps its rule: a line, unless something of the bot’s is in the strip', () => {
  assert.equal(chat({ steps: { ann: 1 } }).wait?.kind, 'attention');
  assert.equal(chat({ steps: { ann: 1 }, failed: [failure('new', 10, IN_CHAT)] }).wait, null);
});

test('guard: nothing of the bot’s in the strip: the line shows, as before', () => {
  assert.equal(chat({ waiting: [check(5, IN_THREAD)] }).wait?.kind, 'attention');
  assert.equal(chat({}).wait, null);
});
