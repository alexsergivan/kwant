// A bot was cut off while sending something and nobody knows whether it went out. Its row starts with the question,
// "Check whether …": the server's sentence explains first and asks last, so the row looked like an ordinary stop.
// Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/' });
globalThis.window = dom.window;
globalThis.document = dom.window.document;
globalThis.localStorage = dom.window.localStorage;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { Sidebar } from './src/components/Sidebar';
  export { attentionRows, needsYouRows } from './src/chatsTab';
  export { askAction, bandLine } from './src/askHere';
  export { attentionStatus } from './src/statusLine';
`);
const h = m.React.createElement;
const noop = () => {};

// The two real sentences, word for word: `outward_line` (src/server/restart_resume.rs) and `ask_line` for
// `Exit::Outward` (src/server/busy_retry.rs). A test in restart_resume.rs ties both to their question.
const RESTART = (n) => `${n}'s reply was cut off when kwant restarted, in the middle of sending a message on Slack, which may already have gone out. kwant won't run it again by itself. Check whether it went out, then tell ${n} in the chat whether to do it again.`;
const BUSY = (n) => `${n}'s browser step failed because the browser was busy, and it may reach outside (a send, a post, a payment), so kwant won't run it again by itself. Check whether it went through, then tell ${n} in the chat whether to do it again.`;
const ASKS_OUT = (n) => `Check whether it went out, then tell ${n} in the chat whether to do it again.`;
const ASKS_THROUGH = (n) => `Check whether it went through, then tell ${n} in the chat whether to do it again.`;
const STOP = "Ann's reply was cut off when kwant restarted. Retry in the chat sends your message again.";

/** `stopped::title` (src/server/stopped.rs): the question, else the last sentence, whole; what comes before clipped. */
function title(line, max = 120) {
  if (line.length <= max) return line;
  const last = line.replace(/\.+$/, '').lastIndexOf('. ');
  for (const start of [line.search(/(?<=[.!?…] )Check whether /), last < 0 ? -1 : last + 2]) {
    const room = max - line.slice(start).length - 2;
    if (start > 0 && room >= 24) return `${line.slice(0, start).replace(/[.!?…]* $/, '').slice(0, room).trimEnd()}… ${line.slice(start)}`;
  }
  return `${line.slice(0, max - 1).trimEnd()}…`;
}
/** What `stopped::ask` keeps of a sentence: at most 320 characters, cut before the question. */
const kept = (line) => title(line, 320);

const at = (min) => new Date(Date.parse('2026-12-26T12:00:00Z') - min * 60_000).toISOString();
const bot = (name) => ({ id: 'ann', name, title: 'Writer', persona_prompt: '', avatar_sprite: 'fox', driver_type: 'claude', preferred_model: '' });
const item = (kind, over = {}) => ({ kind, id: kind, kwant_id: 'ann', kwant_name: 'Ann', title: '', summary: '', status: 'open', timestamp: at(5),
  message_id: 'm1', link: { thread_id: null, channel_id: null, direct_kwant_id: 'ann' }, ...over });
const stopped = (sentence, over = {}) => item('stopped', { title: title(sentence), summary: sentence, ...over });
const check = (sentence, over = {}) => stopped(sentence, { check_question: true, ...over });
const line = (...items) => m.needsYouRows(items, {}, new Set(['ann']))[0].line;

const space = { id: 'spc_default', name: 'Home', icon: '', color: '', sort: 0, is_default: true, archived_at: null, created_at: '',
  general_channel_id: null, counts: { bots: 1, ready_accounts: 0, unread: 0 }, approvals: 'on' };
/** Ann's row in the real sidebar. */
function row(it, { name = 'Ann', ...over } = {}) {
  const kwants = [bot(name)];
  const needs = m.needsYouRows([it], {}, new Set(['ann']));
  const host = document.createElement('div');
  host.innerHTML = m.renderToStaticMarkup(h(m.Sidebar, {
    space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
    kwants, channels: [], teams: [], selectedId: null, isChannel: false, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
    onSummonKwant: noop, onCreateTeam: noop, onEditKwant: noop, busyKwants: {}, botStatus: {}, needsYouRows: needs,
    attention: m.attentionRows({ kwants, needs, now: Date.parse(at(0)) }), ...over,
  }));
  return host.querySelector('[data-bot-row="ann"]');
}
const detail = (r) => r.querySelector('.kw-sl-detail').textContent.replace(/^ · /, '');

test('a reply a restart cut off while sending: the row starts with "Check whether"', () => {
  assert.equal(line(check(RESTART('Ann'))), ASKS_OUT('Ann'));
});

test('a browser step that may have sent something: the row starts with "Check whether"', () => {
  assert.equal(line(check(BUSY('Ann'))), ASKS_THROUGH('Ann'));
});

test('the question is found with a full stop, an apostrophe or many words in the name', () => {
  for (const n of ['Dr. Ann', "O'Neil", 'St. John’s Press Desk', 'Newsletter and Release Notes Writer for the Whole Team']) {
    assert.equal(line(check(RESTART(n))), ASKS_OUT(n));
    assert.equal(line(check(BUSY(n))), ASKS_THROUGH(n));
  }
});

// The longest name a bot can have (40 characters), one with a full stop in it, and a long tool name
const LONG_NAMES = ['Newsletter and Release Notes Desk Writer', 'Dr. Ann of the Newsletter and Notes Desk'];
const LONG = (n) => [
  [kept(RESTART(n).replace('sending a message on Slack', 'using send the monthly newsletter to every subscriber of the list (customer-newsletter-service)')), ASKS_OUT(n)],
];

test('the question is found after "…", where the server cut a long explanation', () => {
  for (const n of LONG_NAMES) {
    for (const [sentence, asks] of LONG(n)) {
      assert.ok(sentence.length <= 320 && sentence.endsWith(`… ${asks}`), sentence);
      assert.equal(line(check(sentence)), asks);
      assert.equal(detail(row(check(sentence), { name: n })), asks);
    }
  }
});

test('the busy sentence names no tool, so the server keeps it whole for the longest name', () => {
  for (const n of LONG_NAMES) assert.equal(kept(BUSY(n)), BUSY(n));
});

test('the strip and the tooltip have all that is left of a cut sentence', () => {
  for (const n of LONG_NAMES) {
    for (const [sentence] of LONG(n)) {
      const it = check(sentence);
      assert.equal(m.bandLine(it, m.askAction(it)), sentence);
      assert.ok(row(it, { name: n }).querySelector('[data-pin-tip]').textContent.endsWith(sentence));
    }
  }
});

test('the drawn row, its button and the chat’s header say the question', () => {
  for (const [sentence, asks] of [[RESTART, ASKS_OUT], [BUSY, ASKS_THROUGH]]) {
    const it = check(sentence('Ann'));
    for (const over of [{}, { phone: true, section: 'bots' }, { phone: true, section: 'chats' }]) {
      const r = row(it, over);
      assert.equal(detail(r), asks('Ann'));
      assert.equal(r.querySelector('button').getAttribute('aria-label'), `Ann, Waiting for you · ${asks('Ann')}`);
    }
    const [a] = m.attentionRows({ kwants: [bot('Ann')], needs: m.needsYouRows([it], {}, new Set(['ann'])), now: Date.parse(at(0)) });
    assert.equal(m.attentionStatus(a).detail, asks('Ann'));
  }
});

test('the row’s tooltip has the full sentence, and a screen reader gets it with the row', () => {
  for (const sentence of [RESTART('Ann'), BUSY('Ann')]) {
    for (const over of [{}, { phone: true, section: 'bots' }]) {
      const r = row(check(sentence), over);
      const tip = r.querySelector('[data-pin-tip]');
      assert.ok(tip.textContent.endsWith(sentence), tip.textContent);
      assert.ok(r.querySelector('button').getAttribute('aria-describedby').split(' ').includes(tip.id));
    }
    // The phone's Chats rows have no tooltip of their own: the button's title is its description
    assert.ok(row(check(sentence), { phone: true, section: 'chats' }).querySelector('button').getAttribute('title').includes(sentence));
  }
});

test('the strip in the chat has the full sentence', () => {
  for (const sentence of [RESTART('Ann'), BUSY('Ann'), RESTART('Dr. Ann')]) {
    const it = check(sentence);
    assert.equal(m.bandLine(it, m.askAction(it)), sentence);
  }
});

test('guard: an ordinary stop, a sign-in step, a held push, a question and an approval keep their line', () => {
  assert.equal(line(stopped(STOP)), title(STOP));
  const long = "Ann's reply was cut off when kwant restarted, in the middle of reading a long page about gardens. Retry in the chat sends your message again.";
  assert.equal(line(stopped(long)), title(long));
  assert.equal(line(stopped('Sign in to the shop', { human_step_id: 's1' })), 'Sign in to the shop');
  assert.equal(line(check(RESTART('Ann'), { prepush_hold: { card: 'c1', branch: 'main' } })), 'Push on hold');
  assert.equal(line(item('question', { title: 'Which list?' })), 'Asked you a question');
  assert.equal(line(item('approval', { tool_name: 'send_email' }), check(RESTART('Ann'))), 'Wants to send an email');
});

test('guard: an item that isn’t marked keeps its title, also with the question in its words (an older server)', () => {
  assert.equal(line(stopped(RESTART('Ann'))), title(RESTART('Ann')));
});

test('guard: a marked item without such a sentence keeps its title', () => {
  assert.equal(line(check('The browser was busy.')), 'The browser was busy.');
  assert.equal(line(check('', { title: 'Check the mail' })), 'Check the mail');
  assert.equal(line(check('', { title: 'Check the mail', summary: undefined })), 'Check the mail');
  // The words in the middle of a sentence are not the question
  const mid = 'Ann could not Check whether it went out.';
  assert.equal(line(check(mid)), mid);
});

test('guard: an ordinary stop’s row, tooltip and strip say what they said', () => {
  const it = stopped(STOP);
  assert.equal(detail(row(it)), STOP);
  assert.ok(row(it).querySelector('[data-pin-tip]').textContent.endsWith(STOP));
  assert.equal(m.bandLine(it, 'retry'), "Ann's reply was cut off when kwant restarted.");
});
