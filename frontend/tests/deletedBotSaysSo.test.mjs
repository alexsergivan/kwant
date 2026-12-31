// deleted-bot-says-so (#1814, Juno, Dec 7 2026): a bot deleted in another tab while its chat is open here.
// The server pushes bot_removed to the bot's space and answers a late send with 404 {code: "bot_removed"}, saving
// nothing. This tab drops the bot, shows one calm "Ava was deleted" line in the composer's place with the composer
// read-only (the typed text stays), and says "Ava replied." only when a reply really arrived.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  export { removedBotOf, sendFoundBotGone, removedWords, turnEndWords, lastReplyId, REPLY_GRACE_MS } from './src/botRemoved';
  export { changesBots } from './src/botActions';
  export { notSentTo } from './src/plainWords';
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
`);
const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');

const AVA = { id: 'k-ava', name: 'Ava', status: 'idle' };
const props = (extra = {}) => ({
  title: 'Ava', messages: [], streamingText: '', streamingThinking: '', isStreaming: false,
  pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: () => {},
  kwants: [], teams: [], onContinueFrom: () => {}, home: { kind: 'channel' }, ...extra,
});

// ---------- the event and the 404 ----------

test('bot_removed names the deleted bot; anything else (or no id) is not a removal', () => {
  assert.deepEqual(m.removedBotOf('bot_removed', { space_id: 'spc_1', kwant_id: 'k-ava', name: 'Ava' }), { id: 'k-ava', name: 'Ava' });
  assert.deepEqual(m.removedBotOf('BotRemoved', { kwant_id: 'k-ava', name: '' }), { id: 'k-ava', name: 'This bot' });
  assert.equal(m.removedBotOf('bot_removed', { name: 'Ava' }), null);
  assert.equal(m.removedBotOf('bot_updated', { kwant_id: 'k-ava', name: 'Ava' }), null);
  assert.equal(m.removedBotOf('bot_removed', null), null);
});

test('a removed or renamed bot reloads the bot list (other tabs in the same space)', () => {
  for (const t of ['bot_removed', 'BotRemoved', 'bot_updated', 'BotUpdated']) assert.equal(m.changesBots(t, { kwant_id: 'k' }), true, t);
  assert.equal(m.changesBots('turn_ended', { kwant_id: 'k' }), false);
});

test('only a 404 with code bot_removed reads as "the bot is gone"; a plain 404 or a 400 stays "Not sent"', () => {
  const gone = Object.assign(new Error('That bot no longer exists in this space.'), { status: 404, code: 'bot_removed' });
  assert.equal(m.sendFoundBotGone(gone), true);
  assert.equal(m.sendFoundBotGone(Object.assign(new Error('x'), { status: 404 })), false);
  assert.equal(m.sendFoundBotGone(Object.assign(new Error('x'), { status: 400, code: 'bot_removed' })), false);
  assert.equal(m.sendFoundBotGone(null), false);
  // And never the old words: the server's sentence, not "wasn't in the form kwant expected".
  const said = m.notSentTo(gone, 'Ava');
  assert.doesNotMatch(`${said.head} ${said.why ?? ''}`, /form kwant expected/);
});

test('App keeps the response code on a failed send and shows the chat as removed instead of "Not sent"', () => {
  const app = src('App.tsx');
  assert.match(app, /throw Object\.assign\(new Error\(message\), \{ status: res\.status, code \}\)/);
  assert.match(app, /const botGone = sendFoundBotGone\(err\) && !isTargetChannel && !threadId;/);
  assert.match(app, /if \(botGone\) \{\s*botWentAway\(targetId, speakerName\);\s*refreshRoster\(\);/);
  assert.match(app, /if \(!botGone\) setSendFails\(\(all\) => \[\.\.\.all, \{ ctx: targetId, error: failed, clientId: client_message_id \}\]\);/);
  // The failed send still returns false, so the composer gives the text back (PX-01).
  const tail = app.slice(app.indexOf('const botGone = sendFoundBotGone'));
  assert.match(tail.slice(0, 1600), /return false;/);
  // The event drops the bot from lists and teams in this tab.
  assert.match(app, /const goneBot = removedBotOf\(event\.type, event\.data\);\s*if \(goneBot\) botWentAway\(goneBot\.id, goneBot\.name\);/);
  assert.match(app, /setTeams\(\(prev\) => dropBotFromTeams\(prev, id\)\)/);
  // A tab that missed the event (asleep) finds out from the roster it reloads on focus.
  assert.match(app, /if \(openBot && !kRes\.some\(\(k: Kwant\) => k\.id === openBot\.id\)\)/);
  assert.match(app, /removed=\{removedHere\}/);
});

// ---------- the removed chat ----------

test('the removed chat: one calm info line, the composer read-only with "Ava was deleted", Send off', () => {
  const html = m.chat(props({ removed: { id: AVA.id, name: 'Ava' } }));
  const lines = html.match(/data-problem="bot-removed"/g) ?? [];
  assert.equal(lines.length, 1, 'said once');
  assert.match(html, /Ava was deleted/);
  assert.match(html, /It can’t get messages any more\./);
  assert.match(html, /kw-msg--info|data-tone="info"/);
  assert.doesNotMatch(html, /Not sent to/);
  assert.match(html, /<textarea[^>]*readOnly=""|<textarea[^>]*readonly=""/);
  assert.match(html, /placeholder="Ava was deleted"/);
  // composer-label-and-move-wrap: a screen reader hears the same thing, not "Message Ava" (the form keeps its own name).
  assert.match(html, /<textarea[^>]*aria-label="Ava was deleted"/);
  assert.doesNotMatch(html, /<textarea[^>]*aria-label="Message Ava"/);
  assert.match(html, /aria-label="Send"[^>]*disabled=""|disabled=""[^>]*aria-label="Send"/);
  // Nothing in the composer offers to do more: attach and @ are off, no mic, no "Answers:" pill, no "New" tag.
  assert.match(html, /<button[^>]*disabled=""[^>]*aria-label="Attach files"|<button[^>]*aria-label="Attach files"[^>]*disabled=""/);
  assert.match(html, /<button[^>]*aria-label="Mention a bot"[^>]*disabled=""|<button[^>]*disabled=""[^>]*aria-label="Mention a bot"/);
  assert.doesNotMatch(html, /data-answers-chip/);
  assert.doesNotMatch(html, /aria-label="Dictate/);
  // …and no "drop or paste files" hint under a box that can't send; dropped or pasted files are ignored.
  assert.doesNotMatch(html, /drop or paste files/);
  assert.match(src('components/ChatView.tsx'), /const addFiles = \(files: File\[\], extraNotes: string\[\] = \[\]\): string\[\] => \{\s*if \(removed\) return \[\];/);
});

test('the removed chat hides a "Not sent" line, and an ordinary chat shows neither', () => {
  const fail = m.notSentTo(new Error('database is locked'), 'Ava');
  const removed = m.chat(props({ removed: { id: AVA.id, name: 'Ava' }, sendFail: { ...fail, retry: false } }));
  assert.doesNotMatch(removed, /Not sent to Ava/);
  const ordinary = m.chat(props({ kwants: [AVA], home: { kind: 'bot', bot: AVA } }));
  assert.doesNotMatch(ordinary, /data-problem="bot-removed"/);
  assert.doesNotMatch(ordinary, /<textarea[^>]*read[oO]nly/);
  assert.match(ordinary, /drop or paste files/, 'the hint is still there for a live bot');
});

test('the words: the text kept is said only when there is text', () => {
  assert.deepEqual(m.removedWords('Ava', false), { head: 'Ava was deleted', why: 'It can’t get messages any more.' });
  assert.match(m.removedWords('Ava', true).why, /Your text is still in the box, so you can copy it\./);
});

test('ChatView sends nothing for a removed bot, the text stays in the box', () => {
  const chat = src('components/ChatView.tsx');
  assert.match(chat, /if \(removed \|\| dict\.busy\) return;/);
  assert.match(chat, /const canSend = !removed && /);
});

// ---------- "replied" only when a reply arrives ----------

test('"replied." only with a reply; "stopped." after Stop; nothing for a send that failed', () => {
  assert.equal(m.turnEndWords('Ava', { stopped: false, replied: true }), 'Ava replied.');
  assert.equal(m.turnEndWords('Ava', { stopped: true, replied: false }), 'Ava stopped.');
  assert.equal(m.turnEndWords('Ava', { stopped: false, replied: false }), null);
  assert.ok(m.REPLY_GRACE_MS >= 5000 && m.REPLY_GRACE_MS <= 30000);
});

test('the newest reply is a saved bot row; the person’s rows and temp rows do not count', () => {
  const rows = [
    { id: 'r1', sender_role: 'kwant' },
    { id: 'u1', sender_role: 'user' },
    { id: 'temp-2', sender_role: 'kwant' },
  ];
  assert.equal(m.lastReplyId(rows), 'r1');
  assert.equal(m.lastReplyId([...rows, { id: 'r2', sender_role: 'kwant' }]), 'r2');
  assert.equal(m.lastReplyId([{ id: 'u1', sender_role: 'user' }]), null);
});

test('ChatView judges "replied" by a new reply id, never by the live row going away', () => {
  const chat = src('components/ChatView.tsx');
  assert.doesNotMatch(chat, /\$\{was\.name\} \$\{stopped \? 'stopped' : 'replied'\}\./, 'the old unconditional line is gone');
  assert.match(chat, /replyBefore: replyIdRef\.current/);
  assert.match(chat, /const replied = !!replyIdRef\.current && replyIdRef\.current !== was\.replyBefore;/);
  assert.match(chat, /if \(replyIdNow && replyIdNow !== replyAwaited\.replyBefore\)/);
});
