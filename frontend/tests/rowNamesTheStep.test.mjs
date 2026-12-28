// A bot was cut off while sending something, and the server has a word for it (`check_noun`): its row says what to look
// for, "Check if the Slack message went out". Without a word, the row says what it always said.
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
  export { askAction, askHint, bandLine } from './src/askHere';
  export { attentionStatus } from './src/statusLine';
`);
const h = m.React.createElement;
const noop = () => {};

// `outward_line` (src/server/restart_resume.rs), word for word, and every word `noun` (src/server/tool_words.rs) has.
const RESTART = (n) => `${n}'s reply was cut off when kwant restarted, in the middle of sending a message on Slack, which may already have gone out. kwant won't run it again by itself. Check whether it went out, then tell ${n} in the chat whether to do it again.`;
const ASKS = (n) => `Check whether it went out, then tell ${n} in the chat whether to do it again.`;
const NOUNS = ['Slack message', 'message', 'email', 'pull request', 'merge request', 'issue', 'comment', 'post'];
const NAMED = (noun) => `Check if the ${noun} went out`;

const at = (min) => new Date(Date.parse('2026-12-28T12:00:00Z') - min * 60_000).toISOString();
const bot = (id, name) => ({ id, name, title: 'Writer', persona_prompt: '', avatar_sprite: 'fox', driver_type: 'claude', preferred_model: '' });
const item = (kind, over = {}) => ({ kind, id: kind, kwant_id: 'ann', kwant_name: 'Ann', title: '', summary: '', status: 'open', timestamp: at(5),
  message_id: 'm1', link: { thread_id: null, channel_id: null, direct_kwant_id: 'ann' }, ...over });
const check = (over = {}) => item('stopped', { title: 'Ann was cut off', summary: RESTART('Ann'), check_question: true, ...over });
const line = (...items) => m.needsYouRows(items, {}, new Set(['ann']))[0].line;

const space = { id: 'spc_default', name: 'Home', icon: '', color: '', sort: 0, is_default: true, archived_at: null, created_at: '',
  general_channel_id: null, counts: { bots: 1, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const PLACES = [{}, { phone: true, section: 'bots' }, { phone: true, section: 'chats' }];
/** Ann's row in the real sidebar. */
function row(it, over = {}) {
  const kwants = [bot('ann', 'Ann')];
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

test('with a word from the server, the row says what to check', () => {
  for (const noun of NOUNS) assert.equal(line(check({ check_noun: noun })), NAMED(noun));
});

test('a word this app doesn’t know is shown as it comes', () => {
  for (const noun of ['calendar invite', 'SMS', 'Überweisung', 'post on X']) assert.equal(line(check({ check_noun: noun })), NAMED(noun));
});

test('the drawn row, its button and the chat’s header name what to check', () => {
  for (const noun of ['Slack message', 'merge request']) {
    const it = check({ check_noun: noun });
    for (const over of PLACES) {
      const r = row(it, over);
      assert.equal(detail(r), NAMED(noun));
      assert.equal(r.querySelector('button').getAttribute('aria-label'), `Ann, Waiting for you · ${NAMED(noun)}`);
    }
    const [a] = m.attentionRows({ kwants: [bot('ann', 'Ann')], needs: m.needsYouRows([it], {}, new Set(['ann'])), now: Date.parse(at(0)) });
    assert.equal(m.attentionStatus(a).detail, NAMED(noun));
  }
});

test('the word is enough when the sentence asks in other words', () => {
  assert.equal(line(check({ check_noun: 'email', summary: 'Ann was cut off. Please look in your outbox.' })), NAMED('email'));
});

test('guard: without a word, the row says the question from the sentence, as before', () => {
  for (const over of [{}, { check_noun: undefined }, { check_noun: null }, { check_noun: '' }, { check_noun: '  ' }]) {
    assert.equal(line(check(over)), ASKS('Ann'));
    for (const place of PLACES) assert.equal(detail(row(check(over), place)), ASKS('Ann'));
  }
});

test('guard: an item that isn’t a check never shows the word', () => {
  const word = { check_noun: 'Slack message' };
  for (const check_question of [undefined, false]) assert.equal(line(check({ ...word, check_question })), 'Ann was cut off');
  assert.equal(line(check({ ...word, prepush_hold: { card: 'c1', branch: 'main' } })), 'Push on hold');
  assert.equal(line(item('question', { title: 'Which list?', ...word })), 'Asked you a question');
  assert.equal(line(item('approval', { tool_name: 'send_email', ...word })), 'Wants to send an email');
});

test('guard: the tooltip, the strip and its hint say the same with and without a word', () => {
  const plain = check();
  const named = check({ check_noun: 'Slack message' });
  for (const it of [plain, named]) {
    assert.ok(row(it).querySelector('[data-pin-tip]').textContent.endsWith(RESTART('Ann')));
    // The phone's Chats rows have no tooltip of their own: the button's title is their description
    assert.ok(row(it, PLACES[2]).querySelector('button').getAttribute('title').includes(RESTART('Ann')));
    assert.equal(m.bandLine(it, m.askAction(it)), RESTART('Ann'));
  }
  assert.equal(m.askHint(named, 'retry', 'Ann'), m.askHint(plain, 'retry', 'Ann'));
});

test('guard: a word changes neither which item a row shows nor the order of the rows', () => {
  const word = { check_noun: 'email' };
  assert.equal(line(item('approval', { tool_name: 'send_email', timestamp: at(1) }), check(word)), 'Wants to send an email');
  const ids = new Set(['ann', 'ben']);
  const ben = check({ id: 'ben', kwant_id: 'ben', kwant_name: 'Ben', timestamp: at(9) });
  for (const over of [{}, word]) assert.deepEqual(m.needsYouRows([check(over), ben], {}, ids).map((r) => r.kwant_id), ['ben', 'ann']);
});
