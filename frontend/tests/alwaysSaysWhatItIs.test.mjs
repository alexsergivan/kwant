// always-this-session-says-what-it-is: "Always this session" sounded like the smallest answer and was the widest. The
// button says what it covers, and the line above the buttons says where, for what and until when (Mira's words).
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  export { ModernApprovalCard } from './src/components/ModernApprovalCard';
  export { parseAlwaysAllowed, grantName, grantWhere } from './src/alwaysAllowed';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);

const ask = (tool, args, extra = {}) => ({ id: 'a1', tool_name: tool, details: { source: 'claude_builtin', tool, kwant_name: 'Mia', arguments: args, ...extra } });
const card = (approval, props = {}) =>
  new JSDOM(m.renderToStaticMarkup(m.createElement(m.ModernApprovalCard, { approval, onResolve: () => {}, ...props }))).window.document;
const button = (doc) => [...doc.querySelectorAll('[data-approval-deny-row] button')].find((b) => b.textContent !== 'Deny');
const line = (doc) => doc.querySelector('[data-approval-always-line]');

const COMMAND = 'Always allow: in this chat, Mia won’t ask again before running any command, until you take it back. Payments still ask.';
const FILE = 'Always allow: in this chat, Mia won’t ask again before writing or editing any file, until you take it back.';
const TOOL = 'Always allow: in this chat, Mia won’t ask again before using this tool, until you take it back.';
const path = { file_path: '/tmp/notes.md' };
const anyFile = { always_covers: 'any_file' };

const CARDS = [
  ['a command', ask('Bash', { command: 'python3 -c "print(1)"' }), 'Always allow any command', COMMAND],
  ['a command after a reload', { id: 'a1', tool_name: 'Bash', details: { source: 'summary', tool: 'Bash', summary: 'command: ls', kwant_name: 'Mia' } }, 'Always allow any command', COMMAND],
  ...['Write', 'Edit', 'MultiEdit', 'NotebookEdit'].map((t) => [`a file (${t})`, ask(t, path, anyFile), 'Always allow any file', FILE]),
  ['a read outside the folder', ask('Read', path), 'Always allow in this chat', TOOL],
  ['a tool this app doesn’t know', ask('Monitor', { every: 5 }), 'Always allow in this chat', TOOL],
  // An older server keeps only the tool on the card, so the card doesn't promise more
  ['a file, older server', ask('Edit', path), 'Always allow in this chat', TOOL],
  ['a file, an answer this app doesn’t know', ask('Edit', path, { always_covers: 'later' }), 'Always allow in this chat', TOOL],
];
for (const [what, approval, label, says] of CARDS) {
  test(`${what}: the button says what it covers, the line and the tooltip where and until when`, () => {
    const doc = card(approval);
    assert.equal(button(doc).textContent, label);
    assert.equal(line(doc).textContent, says);
    assert.equal(button(doc).getAttribute('title'), says);
    // How long it lasts and what still asks come last, so nothing may cut the line off
    assert.doesNotMatch(line(doc).className, /line-clamp|truncate/);
    assert.ok(line(doc).compareDocumentPosition(doc.querySelector('[data-approval-actions]')) & 4, 'above the buttons');
    assert.doesNotMatch(doc.body.textContent, /this session/i);
    // For a low, wide window (openLineStaysWithoutTheStrip.test.mjs): the same place and end, and never read out as well
    const short = doc.querySelector('[data-approval-always-short]');
    assert.deepEqual([short.textContent, short.getAttribute('aria-hidden')], ['Always allow: in this chat, until you take it back.', 'true']);
  });
}

test('a card without a bot name says "this bot"', () => {
  assert.equal(line(card(ask('Bash', { command: 'ls' }, { kwant_name: undefined }))).textContent, COMMAND.replace('Mia', 'this bot'));
});

test('no button, no line: a payment, a tool settings file, a turn kwant started, a card answered late', () => {
  const extras = [{ payment_reason: 'it pays' }, { settings_reason: 'Files like this one always ask.' }, { always_ask: true, started_by: 'Watch' }];
  for (const [approval, why] of [...extras.map((x) => [ask('Edit', path, { ...anyFile, ...x }), JSON.stringify(x)]), [{ ...ask('Edit', path, anyFile), waiting: true }, 'late']]) {
    const doc = card(approval);
    assert.equal(button(doc), undefined, why);
    assert.equal(line(doc), null, why);
    assert.equal(doc.querySelector('[data-approval-always-short]'), null, why);
  }
});

test('a named grant and kwant’s own tools keep their words', () => {
  const push = card(ask('Bash', { command: 'git push' }, { grant: { kind: 'program', target: 'git push', label: 'running `git push`' } }));
  assert.equal(button(push).textContent, 'Always allow for Mia');
  assert.equal(line(push).textContent, 'Always allow: Mia won’t ask again before running git push.');
  const own = card({ id: 'a1', tool_name: 'mcp__github__create_pull_request', details: { source: 'mcp', server: 'github', tool: 'create_pull_request', kwant_name: 'Mia', arguments: {} } });
  assert.equal(button(own).textContent, 'Always allow');
  assert.equal(line(own), null);
});

test('a named grant’s short row says what and until when; in the Inbox’s narrow column its own line stays instead', () => {
  const push = ask('Bash', { command: 'git push' }, { grant: { kind: 'program', target: 'git push', label: 'running `git push`' } });
  const chat = card(push), inbox = card(push, { stackWhy: true });
  assert.equal(chat.querySelector('[data-approval-always-short]').textContent, 'Always allow: running git push, until you take it back.');
  assert.match(line(chat).className, /max-height:459\.98px\)\]:sr-only/);
  assert.equal(inbox.querySelector('[data-approval-always-short]'), null);
  assert.doesNotMatch(line(inbox).className, /sr-only/);
});

test('the list says the same: any command, any file in one row, an older answer only its own', () => {
  const row = (tool_name, label) => ({ scope: 'conversation', tool_name, conversation: 'k1', conversation_kind: 'direct', conversation_label: 'your chat', created_at: '2026-12-31T04:00:00Z', ...(label ? { label } : {}) });
  const rows = m.parseAlwaysAllowed([row('any file', 'writing or editing any file'), row('Bash', 'running any command'), row('Write', 'writing any file'), row('Bash')]);
  assert.deepEqual(rows.map((r) => `${m.grantName(r)} ${m.grantWhere(r)}`), [
    'Writing or editing any file in your chat',
    'Running any command in your chat',
    'Writing any file in your chat',
    'Run a command in your chat', // an older server
  ]);
});
