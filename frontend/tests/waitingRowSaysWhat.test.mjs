// A bot's row in the sidebar that waits for the person says what for on a line of its own: at the default width,
// "Waiting for you · " left about four letters of it. Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/' });
globalThis.window = dom.window;
globalThis.document = dom.window.document;
globalThis.localStorage = dom.window.localStorage;

const SOURCE = `
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { Sidebar } from './src/components/Sidebar';
  export { StatusLine } from './src/components/StatusLine';
  export { attentionRows, needsYouRows } from './src/chatsTab';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
`;
const m = await loadBundled(SOURCE);
const h = m.React.createElement;
const noop = () => {};
const NOW = Date.parse('2026-12-20T12:00:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const kwants = [bot('mia', 'Mia'), bot('ann', 'Ann'), bot('cleo', 'Cleo'), bot('dov', 'Dov'), bot('fin', 'Fin'), bot('eli', 'Eli')];
const team = { id: 't1', name: 'newsletter', icon: '', lead_kwant_id: 'mia', member_kwants: ['mia', 'ann', 'cleo', 'dov', 'fin'] };
const item = (kind, kwant_id, min, over = {}) => ({ kind, id: `${kind}-${kwant_id}`, kwant_id, kwant_name: kwant_id, title: '', summary: '', status: 'open',
  timestamp: at(min), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id }, ...over });

const WORD = 'Waiting for you';
const ANN = 'Check whether the newsletter went out';
const ELI = 'Check whether the invoice was sent';
const asks = [item('stopped', 'ann', 30, { title: ANN }), item('stopped', 'eli', 9, { title: ELI })];
const needs = m.needsYouRows(asks, {}, new Set(kwants.map((k) => k.id)));
const busy = { cleo: 'Working on #launch' };
const botStatus = { cleo: 'working' };
const attention = m.attentionRows({ kwants, needs, failed: [item('delegation', 'dov', 20, { status: 'failed', title: 'Draft the plan' })],
  finished: [item('delegation', 'fin', 10, { status: 'completed', title: 'Cover text' })], busy, status: botStatus, now: NOW });

const sidebar = (over = {}, lib = m) => lib.React.createElement(lib.Sidebar, {
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants, channels: [], teams: [team], selectedId: null, isChannel: false, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onEditKwant: noop, onUpdateTeamMembers: noop, busyKwants: busy, botStatus, attention, ...over,
});
const render = (over = {}, lib = m) => {
  const host = document.createElement('div');
  host.innerHTML = lib.renderToStaticMarkup(sidebar(over, lib));
  return host;
};
const rowOf = (host, id) => host.querySelector(`[data-bot-row="${id}"]`);
const lineOf = (row) => row.querySelector('.kw-sl');
const has = (el, ...cs) => cs.every((c) => el.classList.contains(c));
const ROOM = /group-(hover|focus-within)\/fleet:pr-/;

/** The word and the detail are two blocks, each cut to one line, and the " · " between them is only read out. */
function twoLines(row, detail) {
  const p = lineOf(row);
  const word = p.querySelector('.kw-sl-word');
  const what = p.querySelector('.kw-sl-detail');
  assert.equal(p.getAttribute('data-kind'), 'waiting');
  assert.equal(word.textContent, WORD);
  assert.equal(what.textContent, detail, 'no " · " in front of the detail');
  assert.ok(has(word, 'block', 'truncate'), 'line 1 is the word');
  assert.ok(has(what, 'block', 'truncate'), 'line 2 is the detail, one line');
  assert.equal(word.parentElement, what.parentElement, 'line 2 starts under the word, not under the hand');
  const dot = word.nextElementSibling;
  assert.ok(has(dot, 'sr-only') && dot.textContent === ' · ', 'the separator is read, not drawn');
}
/** One line: the detail runs on after the word, with its " · ". */
function oneLine(p, text) {
  assert.equal(p.textContent, text);
  assert.equal(p.querySelector('.kw-sl-word.block, .kw-sl-detail.block, .sr-only'), null);
}

test('a team row that waits for you has the detail on its own line', () => twoLines(rowOf(render(), 'ann'), ANN));

test('a row without a team that waits for you has the detail on its own line', () => twoLines(rowOf(render(), 'eli'), ELI));

test("the phone's Bots rows that wait for you have the detail on their own line", () => {
  const host = render({ phone: true, section: 'bots' });
  twoLines(rowOf(host, 'ann'), ANN);
  twoLines(rowOf(host, 'eli'), ELI);
});

test('only the detail makes room for Edit and Remove, so "Waiting for you" stays put on hover', () => {
  const host = render();
  for (const [id, pad] of [['ann', 'pr-14'], ['eli', 'pr-9']]) {
    const p = lineOf(rowOf(host, id));
    assert.doesNotMatch(p.getAttribute('class'), ROOM, `${id}: not the whole line`);
    assert.doesNotMatch(p.querySelector('.kw-sl-word').getAttribute('class'), ROOM, `${id}: not the word`);
    assert.ok(has(p.querySelector('.kw-sl-detail'), `group-hover/fleet:${pad}`, `group-focus-within/fleet:${pad}`), `${id}: the detail`);
  }
});

test("Edit and Remove sit on the detail's line, below \"Waiting for you\"", () => {
  const host = render();
  for (const id of ['ann', 'eli']) assert.ok(has(rowOf(host, id).querySelector('[data-bot-row-actions]'), 'bottom-0.5'), id);
});

test('guard: every other row keeps its one line, its room and its buttons', () => {
  const host = render();
  for (const [id, kind, text] of [['cleo', 'working', 'Working · on #launch'], ['dov', 'stuck', 'Stuck · Draft the plan'],
    ['fin', 'done', 'Done · Cover text'], ['mia', 'standing', 'Standing by · Role']]) {
    const p = lineOf(rowOf(host, id));
    assert.equal(p.getAttribute('data-kind'), kind);
    oneLine(p, text);
    assert.match(p.getAttribute('class'), ROOM, id);
    assert.ok(has(rowOf(host, id).querySelector('[data-bot-row-actions]'), 'bottom-2'), id);
  }
});

test('guard: a row that waits without a detail keeps its one line', () => {
  const host = render({ attention: undefined, busyKwants: {}, botStatus: { ann: 'needs_you' } });
  const p = lineOf(rowOf(host, 'ann'));
  assert.equal(p.getAttribute('data-kind'), 'waiting');
  oneLine(p, WORD);
  assert.match(p.getAttribute('class'), ROOM);
});

test("guard: the phone's Chats rows keep their two-line wrap", () => {
  const host = render({ phone: true, section: 'chats', needsYouRows: needs });
  for (const [id, detail] of [['ann', ANN], ['eli', ELI]]) {
    const p = lineOf(rowOf(host, id));
    oneLine(p, `${WORD} · ${detail}`);
    assert.ok(p.querySelector('.line-clamp-2'), id);
  }
});

test('guard: the text, the button name and the tooltip still say the whole line', () => {
  const host = render();
  for (const [id, name, detail] of [['ann', 'Ann', ANN], ['eli', 'Eli', ELI]]) {
    const row = rowOf(host, id);
    assert.equal(lineOf(row).textContent, `${WORD} · ${detail}`);
    assert.equal(row.querySelector('button').getAttribute('aria-label'), `${name}, ${WORD} · ${detail}`);
    assert.ok(row.querySelector('[data-pin-tip]').textContent.endsWith(detail));
  }
});

test('guard: a status line anywhere else stays on one line, for every kind', () => {
  for (const kind of ['working', 'waiting', 'standing', 'done', 'stuck', 'resting']) {
    const host = document.createElement('div');
    host.innerHTML = m.renderToStaticMarkup(h(m.StatusLine, { kind, word: 'Word', detail: 'detail' }));
    oneLine(host.querySelector('.kw-sl'), 'Word · detail');
  }
});

// Reduce motion gives every property a 0.01 ms transition, so a text element kept with new classes starts from its old
// width: an empty text column for one frame. A new element has nothing to start from.
const quiet = { attention: [], busyKwants: {}, botStatus: {} };
const attentionFor = (list) => m.attentionRows({ kwants, needs: m.needsYouRows(list, {}, new Set(kwants.map((k) => k.id))), failed: [], finished: [], busy: {}, status: {}, now: NOW });
const waits = { ...quiet, attention: attentionFor(asks) };
const textOf = (row) => lineOf(row).lastElementChild;

/** Draws the same sidebar once per step and returns Ann's row, its line and its text element after each one. */
function redraw(...steps) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  try {
    return steps.map((over) => {
      m.flushSync(() => root.render(sidebar(over)));
      const row = rowOf(host, 'ann');
      return { row, line: lineOf(row), text: textOf(row), kind: lineOf(row).getAttribute('data-kind'), words: lineOf(row).textContent };
    });
  } finally {
    m.flushSync(() => root.unmount());
    host.remove();
  }
}

test('a row that starts to wait gets a new text element, not the old one with new classes', () => {
  const [before, after] = redraw(quiet, waits);
  assert.deepEqual([before.kind, before.words], ['standing', 'Standing by · Role']);
  assert.deepEqual([after.kind, after.words], ['waiting', `${WORD} · ${ANN}`]);
  assert.ok(after.row === before.row && after.line === before.line, 'the same row, drawn again');
  assert.ok(after.text !== before.text, 'a new text element');
});

test('a row that stops waiting gets a new text element too', () => {
  const [before, after] = redraw(waits, quiet);
  assert.deepEqual([before.kind, after.kind, after.words], ['waiting', 'standing', 'Standing by · Role']);
  assert.ok(after.row === before.row && after.line === before.line, 'the same row, drawn again');
  assert.ok(after.text !== before.text, 'a new text element');
});

test('guard: a waiting row that only gets a new detail keeps its text element', () => {
  const other = 'Check whether the invoice went out';
  const [before, after] = redraw(waits, { ...quiet, attention: attentionFor([item('stopped', 'ann', 30, { title: other })]) });
  assert.deepEqual([before.words, after.words], [`${WORD} · ${ANN}`, `${WORD} · ${other}`]);
  assert.ok(after.text === before.text, 'the same text element');
});

test('guard: a pinned row that waits, with a detail, does not stack', async () => {
  // Nothing in the app pins a row today, so this build pins the rows without a team (Eli's).
  const caller = '{g.bots.map((k) => botRow(k))}';
  const pinned = await loadBundled(SOURCE, { plugins: [{ name: 'pin-a-row', setup(b) {
    b.onLoad({ filter: /[\\/]components[\\/]Sidebar\.tsx$/ }, (a) => {
      const src = readFileSync(a.path, 'utf8');
      assert.equal(src.split(caller).length, 2, 'the rows without a team are drawn in one place');
      return { contents: src.replace(caller, '{g.bots.map((k) => botRow(k, undefined, undefined, { att: attOf.get(k.id)! }))}'), loader: 'tsx' };
    });
  } }] });
  const row = render({}, pinned).querySelector('[data-pin-row="eli"]');
  assert.equal(lineOf(row).getAttribute('data-kind'), 'waiting');
  oneLine(lineOf(row), `${WORD} · ${ELI}`);
  assert.ok(has(row.querySelector('[data-bot-row-actions]'), 'bottom-2'), 'its buttons stay where they were');
});
