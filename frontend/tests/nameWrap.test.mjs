// A bot's name in the sidebar wraps only between words (or after a hyphen), never inside a word:
// "Researche / r" next to the "Needs you" pill (Oleks, 0.6.11). The pill on the name line is the
// compact hand (plus a count past one); the words go on the status line. No row grows on hover, and
// a bot with no title keeps a status line so Edit and Remove never sit on a two-line name (#290 N1).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { Sidebar } from './src/components/Sidebar';
`);
const { React } = m;
const noop = () => {};
const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const bot = (id, name, title = 'Role', over = {}) => ({ id, name, title, persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '', ...over });
const NAMES = ['Researcher', 'Booktun.ing Marketer', 'Low content book trending and low competetive idea finder', 'Abcdefghijklmnopqrstuvwxyzabcd'];
const kwants = [...NAMES.map((n, i) => bot(`k${i}`, n)), bot('k9', 'Untitled Researcher Bot', '')];
const team = { id: 't1', name: 'Ship', icon: '🚢', lead_kwant_id: 'k0', member_kwants: ['k0', 'k1', 'k9'] };
const render = (over = {}) => m.renderToStaticMarkup(React.createElement(m.Sidebar, {
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants, channels: [], teams: [team], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true,
  onEditKwant: noop, onUpdateTeamMembers: noop, needsYou: { k0: 1, k1: 2, k2: 1, k3: 3 }, ...over,
}));
const doc = (html) => new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html');
// Every class that lets a browser break inside a word
const MID_WORD = /overflow-wrap:anywhere|overflow-wrap:break-word|word-break:break-all|word-break:break-word|\bbreak-all\b|\bbreak-words\b|\bhyphens-auto\b/;


for (const phone of [false, true]) {
  test(`a name never breaks inside a word, on up to two lines, ending in … if a word is too long (phone=${phone})`, () => {
    const d = doc(render({ phone }));
    const names = [...d.querySelectorAll('[data-bot-name]')];
    assert.ok(names.length >= kwants.length, 'every bot row has a name');
    for (const el of names) {
      const cls = el.getAttribute('class');
      assert.doesNotMatch(cls, MID_WORD, `${el.textContent}: no mid-word break class`);
      assert.match(cls, /\[overflow-wrap:normal\]/, el.textContent);
      assert.match(cls, /\[word-break:normal\]/, el.textContent);
      assert.match(cls, /\bline-clamp-2\b/, el.textContent);
      assert.match(cls, /\btext-ellipsis\b/, el.textContent);
      assert.doesNotMatch(cls, /\btruncate\b|whitespace-nowrap/, `${el.textContent}: still wraps between words`);
      assert.match(el.getAttribute('title'), new RegExp(`^${el.textContent.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')} · `), 'the whole name is in the tooltip');
    }
    // Nothing on the name line lets the name's parents break words either
    for (const line of d.querySelectorAll('[data-bot-name-line]')) assert.doesNotMatch(line.getAttribute('class'), MID_WORD);
  });

  test(`no ✋ count chip on the name line; the status line says Waiting for you in words (A2 N1, D, phone=${phone})`, () => {
    const d = doc(render({ phone }));
    assert.equal(d.querySelectorAll('[data-bot-needs-you]').length, 0, 'the count lives on the one Needs you row');
    // new look D: <StatusLine> says it as "Waiting for you · in the browser", in the warn colour (data-kind)
    const rows = [...d.querySelectorAll('[data-bot-row]')].filter((r) => r.querySelector('[data-bot-busy]')?.textContent === 'Waiting for you · in the browser');
    assert.ok(rows.length >= 4, 'every bot with an open step says it on its status line');
    for (const row of rows) {
      assert.equal(row.querySelector('[data-bot-busy]').getAttribute('data-kind'), 'waiting');
      assert.match(row.getAttribute('aria-label') || row.querySelector('[aria-label]')?.getAttribute('aria-label') || '', /Waiting for you/);
    }
  });
}

test('a bot that needs you because its chat waits on the browser keeps where (no doubled words)', () => {
  const d = doc(render({ busyKwants: { k0: 'Needs you in the browser in Engineering Room', k1: 'Working here' } }));
  const line = (id) => d.querySelector(`[data-bot-row="${id}"] [data-bot-busy]`).textContent;
  assert.equal(line('k0'), 'Waiting for you · in the browser in Engineering Room');
  assert.equal(line('k1'), 'Waiting for you · in the browser', 'an open step outranks "Working" while it is open');
  const free = doc(render({ needsYou: {}, busyKwants: { k1: 'Working here' } }));
  assert.equal(free.querySelector('[data-bot-row="k1"] [data-bot-busy]').textContent, 'Working · here', 'back to the normal status once done');
  assert.equal(free.querySelectorAll('[data-bot-needs-you]').length, 0);
});

test('hover and focus never change the name line, and a bot with no title still reserves its status line (#290 N1)', () => {
  const d = doc(render({}));
  for (const line of d.querySelectorAll('[data-bot-name-line]')) assert.doesNotMatch(line.getAttribute('class'), /group-(hover|focus-within)\//, 'the name line has no hover/focus classes');
  for (const el of d.querySelectorAll('[data-bot-name], [data-bot-needs-you]')) assert.doesNotMatch(el.getAttribute('class'), /group-(hover|focus-within)\//);
  const row = d.querySelector('[data-bot-row="k9"]');
  const status = row.querySelector('[data-bot-name-line] + p');
  assert.equal(status.textContent, 'Standing by', 'new look D: an idle bot with no title says Standing by');
  assert.match(status.getAttribute('class'), /min-h-\[1\.125rem\]/, 'one text-meta line high even with no title');
  const src = readFileSync(new URL('../tailwind.config.js', import.meta.url), 'utf8');
  assert.match(src, /meta: \['var\(--kw-fs-meta\)', \{ lineHeight: 'var\(--kw-lh-meta\)' \}\]/, 'the reserved height is text-meta\'s line height');
});

test('the Add member picker wraps a name the same way: between words or after a hyphen, never inside a word', async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const settle = async () => { for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0)); };
  root.render(React.createElement(m.Sidebar, {
    space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
    kwants, channels: [], teams: [team], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
    onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true,
    onEditKwant: noop, onUpdateTeamMembers: noop,
  }));
  try {
    await settle();
    const add = [...host.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add member');
    assert.ok(add, 'the team has an Add member button');
    add.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await settle();
    const names = [...host.querySelectorAll('[data-pick-name]')];
    assert.deepEqual(names.map((el) => el.textContent).sort(), [NAMES[2], NAMES[3]].sort(), 'the bots not yet in the team are offered');
    const rowCls = host.querySelector('[data-bot-name]').getAttribute('class');
    for (const el of names) {
      const cls = el.getAttribute('class');
      assert.doesNotMatch(cls, MID_WORD, `${el.textContent}: no mid-word break class`);
      for (const c of ['line-clamp-2', '[overflow-wrap:normal]', '[word-break:normal]', 'text-ellipsis']) {
        assert.ok(cls.split(' ').includes(c), `${el.textContent}: ${c}`);
        assert.ok(rowCls.split(' ').includes(c), `the sidebar row name shares ${c}`);
      }
      assert.equal(el.getAttribute('title'), el.textContent, 'the whole name is in the tooltip');
      assert.doesNotMatch(el.closest('button').getAttribute('class'), MID_WORD);
    }
  } finally {
    root.unmount();
    host.remove();
  }
});
