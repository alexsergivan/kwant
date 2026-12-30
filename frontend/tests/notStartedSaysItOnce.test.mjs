// not-started-says-it-once (autonomy/not-started-says-it-once/brief.md): a hand-off that ended before its bot ever
// began said "Writer couldn't finish: not started: {reason}" on both its cards, and the reason once more in the result.
// Now it says "Writer didn't start: {reason}", once in the chat: on the result card's status line, with no text under it.
// The real ChatView and DelegationCard; made-up names, no network. Tests that start with "guard:" pass on main too.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  import { DelegationCard } from './src/components/DelegationCard';
  import { SystemNotice } from './src/components/SystemNotice';
  export { delegationStatusLine } from './src/threads';
  // As App.tsx renderDelegation hands them on
  export const chat = (messages, live) => renderToStaticMarkup(React.createElement(ChatView, {
    title: 'Team', subtitle: '', messages, streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
    onSendMessage: () => {}, onResolveApproval: () => {}, kwants: [], teams: [], onContinueFrom: () => {},
    home: { kind: 'bot', bot: { id: 'k-lead', name: 'Lead', title: 'Lead', avatar_sprite: 'dev' } },
    renderDelegation: (msg, meta, flash, reasonBelow) => React.createElement(DelegationCard, {
      meta, text: msg.text, messageId: msg.id, live: live?.[meta.delegation_id], flash, reasonBelow, onOpenThread: () => {}, onCancel: async () => {} }),
  }));
  export const notice = (text) => renderToStaticMarkup(React.createElement(SystemNotice, { messageId: 'n1', text }));
`);

const GONE = 'the task it waited for no longer exists. If you still need it, ask for it again';
const TITLE = 'Write the spring email';
const RESULT = `Writer didn't start “${TITLE}”: ${GONE}.`;
const msg = (id, kind, text, status, delegation_id = 'd1') => ({
  id, sender_role: 'system', sender_id: 'kwnt', text, created_at: '2026-12-27T10:00:00Z',
  meta: JSON.stringify({ kind, delegation_id, thread_id: 't1', specialist_id: 'k-w', specialist_name: 'Writer', lead_id: 'k-lead', status, title: TITLE }),
});
const started = msg('m1', 'delegation_started', `Writer will start on “${TITLE}” once Researcher has finished.`, 'queued');
const result = (text = RESULT, status = 'failed') => msg('m2', 'delegation_result', text, status);
const record = (error = `not started: ${GONE}`, status = 'failed') => ({ d1: { id: 'd1', thread_id: 't1', lead_kwant_id: 'k-lead', status, error } });

const words = (html) => html.replace(/<[^>]+>/g, ' ').replace(/&#x27;/g, "'").replace(/\s+/g, ' ');
const count = (html, s) => words(html).split(s).length - 1;
/** The status line of the card of message `id`. */
const line = (html, id) => {
  const at = html.indexOf(`<section data-message-id="${id}"`);
  assert.ok(at >= 0, `${id} is a card`);
  return words(/<p[^>]*role="status"[^>]*>([\s\S]*?)<\/p>/.exec(html.slice(at))[1]).trim();
};

test('a hand-off that never began says "didn\'t start" with the reason, for every "not started" reason', () => {
  for (const why of [GONE, 'a bot it needed no longer exists', "it waited for Researcher's result, and Researcher's task was failed"])
    assert.equal(ui.delegationStatusLine('failed', 'Writer', { error: `not started: ${why}` }), `Writer didn't start: ${why}`);
});

test('the result card gives the reason once, and its text is not repeated under the line', () => {
  const html = ui.chat([result()], record());
  assert.equal(line(html, 'm2'), `Writer didn't start: ${GONE}`);
  assert.equal(count(html, 'no longer exists'), 1);
  assert.equal(count(html, 'ask for it again'), 1);
  assert.equal(count(html, TITLE), 1, 'the task is named once, as the title');
  assert.match(words(html), /Open Writer's thread/, 'the way to its thread stays');
});

test('with both of its cards in the chat the reason is on screen once, on the result', () => {
  const html = ui.chat([started, result()], record());
  assert.equal(line(html, 'm1'), "Writer didn't start");
  assert.equal(line(html, 'm2'), `Writer didn't start: ${GONE}`);
  assert.equal(count(html, 'no longer exists'), 1);
});

test('right after a reload, before its record is here or when that can\'t be read, the result says the same', () => {
  const html = ui.chat([result()], {});
  assert.equal(line(html, 'm2'), `Writer didn't start: ${GONE}`);
  assert.equal(count(html, 'no longer exists'), 1);
});

test('without its result on screen, the first card gives the reason itself', () => {
  assert.equal(line(ui.chat([started], record()), 'm1'), `Writer didn't start: ${GONE}`);
});

test('a long notice is no pill, so its icon stays clear of the corner', () => {
  const p = /<p class="([^"]*)"/.exec(ui.notice('A line'))[1].split(' ');
  assert.ok(p.includes('rounded-2xl') && !p.includes('rounded-full'), p.join(' '));
});

test('App tells the card when the reason is below', async () => {
  const app = await readFile(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const fn = app.slice(app.indexOf('const renderDelegation'), app.indexOf('// Search result picked'));
  assert.match(fn, /flash: boolean, reasonBelow: boolean\)/);
  assert.match(fn, /reasonBelow=\{reasonBelow\}/);
});

test('guard: any other failure keeps its line and its text, on both cards', () => {
  assert.equal(ui.delegationStatusLine('failed', 'Writer', { error: 'quota' }), "Writer couldn't finish: quota");
  assert.equal(ui.delegationStatusLine('failed', 'Writer', { error: 'it was not started: no key' }), "Writer couldn't finish: it was not started: no key");
  const html = ui.chat([started, result('Half of the email is written.')], record('quota'));
  assert.equal(line(html, 'm1'), "Writer couldn't finish: quota");
  assert.equal(line(html, 'm2'), "Writer couldn't finish: quota");
  assert.match(words(html), /Half of the email is written\./);
});

test('guard: a failed task with no error is unchanged', () => {
  assert.equal(ui.delegationStatusLine('failed', 'Writer'), "Writer couldn't finish");
  assert.equal(ui.delegationStatusLine('failed', 'Writer', { error: null }), "Writer couldn't finish");
  const html = ui.chat([result('It ended without an answer.')], record(null));
  assert.equal(line(html, 'm2'), "Writer couldn't finish");
  assert.match(words(html), /It ended without an answer\./);
});

test('guard: tried again since: the old result keeps its text, and the line says how it is now', () => {
  const running = ui.chat([result()], record(null, 'running'));
  assert.equal(line(running, 'm2'), 'Writer is working on it');
  assert.equal(count(running, 'no longer exists'), 1);
  const failed = ui.chat([result()], record('quota'));
  assert.equal(line(failed, 'm2'), "Writer couldn't finish: quota");
  assert.equal(count(failed, 'no longer exists'), 1);
});

test('guard: one that was stopped before it began still says Stopped, with the reason under it', () => {
  const html = ui.chat([result(`Writer didn't start “${TITLE}”: Researcher's task was stopped.`, 'cancelled')], record("not started: Researcher's task was stopped", 'cancelled'));
  assert.equal(line(html, 'm2'), 'Stopped');
  assert.equal(count(html, "Researcher's task was stopped"), 1);
});
