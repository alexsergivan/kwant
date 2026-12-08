// one-ask-one-reply (#1818; #1808, #1809; Mira's D1): F1 several bots working in one chat get one row each (keyed by
// turn id) with their own Stop; F2 a continuation reply (meta.continues = the first reply's id) folds under the first
// reply instead of showing as a second answer; F3 a "[check]" mark is drawn as a small "Guess · check this" chip.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  import { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { workingRows, showsGroup, foldContinuations, continuationOf, splitGuess, GUESS_TITLE, stopTurnRequest, cancelTurn, stopAllTargets } from './src/workingGroup';
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
  export const md = (content) => renderToStaticMarkup(React.createElement(MarkdownRenderer, { content }));
`);

const BOTS = [
  { id: 'k-scout', name: 'Scout', status: 'busy' },
  { id: 'k-quill', name: 'Quill', status: 'busy' },
  { id: 'k-atlas', name: 'Atlas', status: 'busy' },
  { id: 'k-relay', name: 'Relay', status: 'idle' },
];
const nameOf = (id) => BOTS.find((b) => b.id === id)?.name;
const CTX = 'ch-launch';
const AT = new Date(Date.now() - 60_000).toISOString();
const j = (o) => JSON.stringify(o);
const turn = (turn_id, kwant_id, extra = {}) => ({ turn_id, kwant_id, context_id: CTX, state: 'running', since: AT, seq: 0, ...extra });
const turnsOf = (...ts) => Object.fromEntries(ts.map((t, i) => [t.turn_id, { ...t, seq: i + 1 }]));
const msg = (id, sender_role, sender_id, text, meta = null) => ({ id, sender_role, sender_id, text, meta, created_at: AT });
const props = (extra = {}) => ({
  title: 'Launch', messages: [], streamingText: '', streamingThinking: '', isStreaming: false,
  pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: () => {},
  kwants: BOTS, teams: [], onContinueFrom: () => {}, ...extra,
});
const count = (html, re) => (html.match(re) ?? []).length;

// ---------------------------------------------------------------------------
// F1

const three = turnsOf(turn('t1', 'k-scout'), turn('t2', 'k-quill'), turn('t3', 'k-atlas'));

test('F1: three running turns in one chat give three rows, keyed by turn id, oldest first', () => {
  const rows = ui.workingRows(three, {}, CTX, { nameOf });
  assert.deepEqual(rows.map((r) => [r.turnId, r.name]), [['t1', 'Scout'], ['t2', 'Quill'], ['t3', 'Atlas']]);
  assert.ok(ui.showsGroup(rows));
  // Two turns of the same bot are two rows: live state is per turn, not one speaker per chat.
  const same = ui.workingRows(turnsOf(turn('a', 'k-scout'), turn('b', 'k-scout')), {}, CTX, { nameOf });
  assert.equal(same.length, 2);
});

test('F1: the chat draws one group card with one row and one Stop per bot, and the composer says Stop all 3', () => {
  const working = ui.workingRows(three, {}, CTX, { nameOf });
  const html = ui.chat(props({ isStreaming: true, working }));
  assert.equal(count(html, /data-working-group/g), 1);
  assert.match(html, /role="group"[^>]*aria-label="3 bots working"|aria-label="3 bots working"[^>]*role="group"/);
  assert.equal(count(html, /data-working-row="/g), 3);
  for (const name of ['Scout', 'Quill', 'Atlas']) assert.match(html, new RegExp(`aria-label="Stop ${name}"`));
  assert.doesNotMatch(html, /data-live-row/, 'the single scene gives way to the group');
  assert.match(html, /data-stop-all=""/);
  assert.match(html, /aria-label="Stop all 3"/);
});

test('F1: a turn waiting for the person and a decide-first consult get no row; one bot left is no group', () => {
  const turns = turnsOf(turn('t1', 'k-scout'), turn('t2', 'k-quill'), turn('t3', 'k-atlas', { purpose: 'decide' }));
  const rows = ui.workingRows(turns, {}, CTX, { nameOf, awaiting: new Set(['t2']) });
  assert.deepEqual(rows.map((r) => r.turnId), ['t1']);
  assert.equal(ui.showsGroup(rows), false);
  const html = ui.chat(props({ isStreaming: true, working: rows }));
  assert.doesNotMatch(html, /data-working-group/);
  assert.doesNotMatch(html, /data-stop-all/);
});

test('F1: a queued turn says In line; a stopping row says Stopping…; other chats are left out', () => {
  const turns = turnsOf(turn('t1', 'k-scout'), turn('t2', 'k-quill', { state: 'queued' }), turn('x', 'k-atlas', { context_id: 'elsewhere' }));
  const rows = ui.workingRows(turns, {}, CTX, { nameOf });
  assert.deepEqual(rows.map((r) => [r.turnId, r.queued]), [['t1', false], ['t2', true]]);
  const html = ui.chat(props({ isStreaming: true, working: rows, workingStopping: new Set(['t1']) }));
  assert.match(html, /In line/);
  assert.match(html, /aria-label="Stopping Scout"/);
  assert.match(html, /Stopping…/);
});

test('F1: more than four rows show four and "Show 1 more"', () => {
  const five = turnsOf(...['a', 'b', 'c', 'd', 'e'].map((id, i) => turn(id, BOTS[i % 4].id)));
  const html = ui.chat(props({ isStreaming: true, working: ui.workingRows(five, {}, CTX, { nameOf }) }));
  assert.equal(count(html, /data-working-row="/g), 4);
  assert.match(html, /Show 1 more/);
});

test('F1 Stop: a row\'s Stop posts exactly {turn_id} to /api/chat/cancel, and a failed stop throws', async () => {
  const req = ui.stopTurnRequest('t2');
  assert.equal(req.url, '/api/chat/cancel');
  assert.equal(req.init.method, 'POST');
  assert.deepEqual(JSON.parse(req.init.body), { turn_id: 't2' });
  const sent = [];
  await ui.cancelTurn('t2', async (url, init) => { sent.push([url, init.body]); return { ok: true, status: 200 }; });
  assert.deepEqual(sent, [['/api/chat/cancel', '{"turn_id":"t2"}']]);
  await assert.rejects(ui.cancelTurn('t3', async () => ({ ok: false, status: 500 })), /HTTP 500/);
});

test('F1 Stop all: stops every listed row once, skipping rows already stopping', () => {
  const rows = ui.workingRows(three, {}, CTX, { nameOf });
  assert.deepEqual(ui.stopAllTargets(rows).map((r) => r.turnId), ['t1', 't2', 't3']);
  assert.deepEqual(ui.stopAllTargets(rows, new Set(['t2'])).map((r) => r.turnId), ['t1', 't3']);
});

test('F1 Stop: App wires a row\'s Stop and Stop all through cancelTurn and stopAllTargets, and says a failure once', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const body = app.slice(app.indexOf('const stopTurn = async'), app.indexOf('const stopRunning'));
  assert.match(body, /await cancelTurn\(row\.turnId,/);
  assert.match(body, /stopAllTargets\(workingHere, stoppingTurns\)/);
  assert.equal(count(body, /pushToast\(/g), 1);
  assert.match(body, /pushToast\(`Couldn't stop \$\{row\.name\}`/);
  assert.match(app, /onStopTurn=\{stopTurn\}/);
  assert.match(app, /onStopAll=\{stopAllHere\}/);
});

test("F1: the row quotes the person's ask that named the bot, and nothing when no message did", () => {
  const messages = [msg('u1', 'user', 'PlayerHero', '@Scout find three launch-week posts')];
  const rows = ui.workingRows(three, {}, CTX, { nameOf, messages });
  assert.equal(rows[0].ask, 'find three launch-week posts');
  assert.equal(rows[1].ask, null);
});

// ---------------------------------------------------------------------------
// F2

// Payloads as the server sends them (#1875 @ 755f84c7): the first reply carries a bool `delivery.continues`, the
// continuation a string `continues` (the first reply's id) and a `continue_reason` sentence.
const REASONS = [
  'The last step failed and the reply ended on a plan that didn\'t run',
  'A Home Assistant step the reply needed didn\'t run or didn\'t work',
  'The reply was missing what the person expected',
];
const first = msg('r1', 'kwant', 'Scout', 'Here are the three posts.', j({ delivery: { continues: true } }));
const cont = msg('r2', 'kwant', 'Scout', 'One link was dead, so here is a fourth.', j({ continues: 'r1', continue_reason: REASONS[2], delivery: { continues: false } }));

test('F2: a continuation folds under the reply it continues, not as a second answer', () => {
  const html = ui.chat(props({ messages: [msg('u1', 'user', 'PlayerHero', 'find posts'), first, cont] }));
  assert.match(html, /data-message-id="r1"/);
  assert.doesNotMatch(html, /data-message-id="r2"/, 'no second reply row');
  assert.match(html, /data-continued-part="r2"/);
  assert.ok(html.indexOf('data-continued-part="r2"') > html.indexOf('data-message-id="r1"'));
  assert.match(html, /Continued after kwant’s check/);
  assert.match(html, /One link was dead/);
});

test('F2: fold rules: only string ids, chains fold to the first reply, a missing target stays a reply of its own', () => {
  assert.equal(ui.continuationOf(j({ continues: 42 })), null);
  assert.equal(ui.continuationOf(j({ continues: 'r1' })).of, 'r1');
  const third = msg('r3', 'kwant', 'Scout', 'And a fifth.', j({ continues: 'r2' }));
  const { list, under } = ui.foldContinuations([first, cont, third]);
  assert.deepEqual(list.map((m) => m.id), ['r1']);
  assert.deepEqual(under.get('r1').map((m) => m.id), ['r2', 'r3']);
  const lone = msg('r9', 'kwant', 'Scout', 'Still here.', j({ continues: 'gone' }));
  const html = ui.chat(props({ messages: [lone] }));
  assert.match(html, /data-message-id="r9"/);
  assert.match(html, /Continued after kwant’s check/);
});

test('F2: Why shows the server\'s reason as sent, and only when there is one', () => {
  for (const r of REASONS) assert.deepEqual(ui.continuationOf(j({ continues: 'r1', continue_reason: r })), { of: 'r1', reason: r });
  assert.equal(ui.continuationOf(j({ delivery: { continues: true } })), null, 'the first reply\'s bool is not a continuation');
  assert.equal(ui.continuationOf(j({ continues: 'r1', continue_reason: 7 })).reason, null);
  const html = ui.chat(props({ messages: [first, cont] }));
  assert.match(html, />Why<\/button>/);
  assert.match(html, /aria-expanded="false"/);
  const bare = msg('r2', 'kwant', 'Scout', 'A fourth.', j({ continues: 'r1' }));
  assert.doesNotMatch(ui.chat(props({ messages: [first, bare] })), />Why<\/button>/);
});

// ---------------------------------------------------------------------------
// F3

test('F3: "[check]" is drawn as a Guess · check this chip, never as the raw mark', () => {
  assert.deepEqual(ui.splitGuess('About 40% of readers. [check] The rest is sure.'), ['About 40% of readers.', null, ' The rest is sure.']);
  const html = ui.md('About 40% of readers finish it [check]. The rest is sure.');
  assert.doesNotMatch(html, /\[check\]/);
  assert.equal(count(html, /data-guess-chip/g), 1);
  assert.match(html, /Guess/);
  assert.match(html, /check this/);
  assert.match(html, new RegExp(`aria-label="${ui.GUESS_TITLE}"`));
  assert.doesNotMatch(html, /holo/i, 'a guess earns no holo');
  // The stop right after the chip keeps to its line (never ", and" at the start of the next one on a phone).
  assert.match(html, /<span class="whitespace-nowrap"><button[^>]*data-guess-chip[^]*?<\/button>\.<\/span>/);
});

test('F3: the chip shows inside a bot reply in the chat', () => {
  const html = ui.chat(props({ messages: [msg('r1', 'kwant', 'Scout', 'Launch is on Tuesday [check].')] }));
  assert.equal(count(html, /data-guess-chip/g), 1);
  assert.doesNotMatch(html, /\[check\]/);
});
