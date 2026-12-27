// bot-row-followups (Ada's follow-up to #2288, Dec 16). Brief: /home/maus/shared/ship-software-safely/autonomy/bot-row-followups/
// 1. A bot whose only item is Finished: its row opens the chat, and the chat offers "Finished: <title> · Open" (calm).
// 2. The chat header and the sidebar row say the same state, from one attention row (PublishPrep said "Standing by" in
//    its header and "Waiting for you" in its row).
// Also the chat line for a stuck bot, and none for a bot whose question is already in this chat's strip.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import { readFileSync } from 'node:fs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLImageElement', 'Element', 'Node', 'Event', 'FocusEvent', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.fetch = g.window.fetch = async () => ({ ok: false, status: 404, json: async () => ({}), text: async () => '' });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { Sidebar } from './src/components/Sidebar';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { needsYouRows, attentionRows, waitsText, chatWaits, unreadFinished, finishedLine } from './src/chatsTab';
  export { rowStatus, statusLineText, attentionStatus, headStatusLine } from './src/statusLine';
`);
const { React } = m;
const h = React.createElement;
const noop = () => {};

const NOW = Date.parse('2026-12-16T16:40:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const space = { id: 'spc_default', name: 'Default', icon: '', color: '', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const kwants = [bot('studio', 'StudioLead'), bot('pub', 'PublishPrep'), bot('yue', 'YuEResearcher')];
const team = { id: 'tsong', name: 'song-studio', icon: '', lead_kwant_id: 'studio', member_kwants: ['studio', 'pub', 'yue'] };
const review = (kwant_id, group, title) => ({ kind: 'review', id: `rev-${kwant_id}`, kwant_id, kwant_name: kwant_id, title, summary: '', group,
  status: 'review', timestamp: at(60), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id } });
const ask = (kwant_id) => ({ kind: 'question', id: `q-${kwant_id}`, kwant_id, kwant_name: kwant_id, title: 'Which cover?', summary: '',
  status: 'waiting', timestamp: at(5), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id } });

const WORKED = 'Worked ahead: While you were away I checked the integration branch';
const rows = (asks, reviews) => m.attentionRows({ kwants, needs: m.needsYouRows(asks, {}, new Set(kwants.map((k) => k.id))), reviews, failed: [], finished: [], busy: {}, status: {}, now: NOW });

function mount(attention) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const calls = { kwant: [], review: [], needs: [] };
  m.flushSync(() => root.render(h(m.Sidebar, {
    space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
    kwants, channels: [], teams: [team], selectedId: null, isChannel: false,
    onSelectKwant: (k) => calls.kwant.push(k.id), onSelectChannel: noop, onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop,
    onOpenInbox: noop, onOpenNeedsYou: (r) => calls.needs.push(r), onOpenReview: (i) => calls.review.push(i.id), busyKwants: {}, botStatus: {}, attention,
  })));
  const row = (id) => host.querySelector(`[data-bot-row="${id}"] > button`);
  return { host, calls, row, done: () => { m.flushSync(() => root.unmount()); host.remove(); } };
}
const click = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true, cancelable: true }));
const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
const finished = (kwant_id, title, min) => ({ kind: 'finished', id: `f-${kwant_id}-${min}`, kwant_id, kwant_name: kwant_id, title, summary: '',
  status: 'finished', timestamp: at(min), link: { thread_id: 'th1', channel_id: null, direct_kwant_id: kwant_id } });
const failed = (kwant_id, title) => ({ kind: 'failed', id: `x-${kwant_id}`, kwant_id, kwant_name: kwant_id, title, summary: '',
  status: 'failed', timestamp: at(20), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id } });
const attn = ({ asks = [], reviews = [], fails = [], done = [], openedAt = {}, busy = {} } = {}) =>
  m.attentionRows({ kwants, needs: m.needsYouRows(asks, {}, new Set(kwants.map((k) => k.id))), reviews, failed: fails, finished: done, busy, status: {}, openedAt, now: NOW });
const of = (rows, id) => rows.find((a) => a.kwant.id === id);

test('unreadFinished: the newest item finished after the chat was last seen and before it opened', () => {
  const items = [finished('pub', 'Old mix', 300), finished('pub', 'Mix v2', 30), finished('pub', 'Lands while open', 1), finished('yue', 'Other bot', 10)];
  const since = NOW - 120 * 60_000;
  const until = NOW - 5 * 60_000;
  assert.equal(m.unreadFinished(items, 'pub', since, until)?.title, 'Mix v2');
  assert.equal(m.unreadFinished(items, 'pub', NOW - 20 * 60_000, until), undefined, 'already seen');
  assert.equal(m.unreadFinished(items, 'studio', 0), undefined);
});

test('the Finished line: a bot whose only item is Finished gets "Finished: <title>" with Open in its chat, calm', () => {
  const done = [finished('pub', 'Mix v2', 30)];
  // Before the click the row is rank 4; with the chat open the item counts as read and the row drops out of 1–4.
  assert.equal(of(attn({ done }), 'pub').rank, 4);
  const open = of(attn({ done, openedAt: { pub: NOW } }), 'pub');
  assert.ok(open.rank > 4);
  const item = m.unreadFinished(done, 'pub', 0, NOW);
  const w = m.chatWaits(open, { inStrip: false, finished: item });
  assert.equal(w.kind, 'finished');
  assert.equal(w.calm, true);
  assert.equal(m.finishedLine(w.item), 'Finished: Mix v2');
  // Nothing finished and nothing waiting: no line.
  assert.equal(m.chatWaits(open, { inStrip: false }), null);
  // A real wait wins over a finished item.
  const asking = of(attn({ asks: [ask('pub')], done }), 'pub');
  assert.equal(m.chatWaits(asking, { inStrip: false, finished: item }).kind, 'attention');

  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const opened = [];
  try {
    m.flushSync(() => root.render(h(m.NeedsYouStrip, { asks: [], onAction: noop, onDismiss: async () => {}, now: NOW,
      elsewhere: { kwantId: 'pub', name: 'PublishPrep', avatar: 'mouse', text: m.finishedLine(item), openLabel: 'Open what PublishPrep finished', calm: true, onOpen: () => opened.push('pub') } })));
    const line = host.querySelector('[data-needs-elsewhere="pub"]');
    assert.ok(line.hasAttribute('data-elsewhere-calm'));
    assert.equal(line.querySelector('[data-elsewhere-line]').textContent, 'Finished: Mix v2');
    const btn = line.querySelector('[data-elsewhere-open]');
    assert.equal(btn.getAttribute('aria-label'), 'Open what PublishPrep finished');
    click(btn);
    assert.deepEqual(opened, ['pub']);
  } finally { m.flushSync(() => root.unmount()); host.remove(); }
});

test('the App wires the Finished line from the chat it opened, and Open lands where the work finished', () => {
  const app = read('src/App.tsx');
  assert.match(app, /setChatOpenedFrom\(\{ kwantId: readChat, since: openedAtRef\.current\[readChat\] \?\? 0, until: Date\.now\(\) \}\)/);
  assert.match(app, /chatWaits\(botWaits, \{ inStrip: rowInStrip\(botWaits, asks\), finished: openedFinished \}\)/);
  assert.match(app, /chatWait\.kind === 'finished'\s*\? finishedLine\(chatWait\.item\)/);
  assert.match(app, /openNeedsRow\(\{ kwant_id: botWaits\.kwant\.id, line: finishedLine\(chatWait\.item\), item: chatWait\.item \}\)/);
});

test('a stuck bot: its chat line says what got stuck, in the row’s words, plain (not calm), with Open to the failed run', () => {
  const r = of(attn({ fails: [failed('yue', 'Render the stems')] }), 'yue');
  assert.equal(r.rank, 2);
  const w = m.chatWaits(r, { inStrip: false });
  assert.equal(w.kind, 'attention');
  assert.equal(w.calm, false);
  assert.equal(w.row.item.id, 'x-yue');
  assert.equal(m.waitsText(w.row), r.line);
  assert.match(r.line, /: Render the stems$/);
});

test('a question already in this chat\'s strip gets no second line; elsewhere it does', () => {
  const r = of(attn({ asks: [ask('pub')] }), 'pub');
  assert.equal(r.rank, 1);
  assert.equal(m.chatWaits(r, { inStrip: true }), null);
  assert.equal(m.chatWaits(r, { inStrip: true, finished: finished('pub', 'Mix v2', 30) }), null, 'not even a finished line under a live ask');
  assert.equal(m.chatWaits(r, { inStrip: false }).kind, 'attention');
});

test('the chat header and the sidebar row say the same state, from the same attention row', () => {
  const cases = [
    ['pub', attn({ reviews: [review('pub', 'waiting_on_you', 'Ship the mix?')] }), /^Waiting for you/],
    ['pub', attn({ asks: [ask('pub')] }), /^Waiting for you · /],
    ['yue', attn({ fails: [failed('yue', 'Render the stems')] }), /^Stuck/],
    ['yue', attn({ reviews: [review('yue', 'to_review', WORKED)] }), /^To review · /],
    ['yue', attn({ done: [finished('yue', 'Mix v2', 30)] }), /^Done · Mix v2/],
  ];
  for (const [id, rows, want] of cases) {
    const s = mount(rows);
    try {
      const label = s.row(id).getAttribute('aria-label');
      const head = m.statusLineText(m.headStatusLine({ subtitle: 'Role', attention: m.attentionStatus(of(rows, id)) }));
      assert.match(head, want);
      assert.ok(label.endsWith(`, ${head}`), `${id}: header "${head}" vs row "${label}"`);
    } finally { s.done(); }
  }
  // PublishPrep's case from the rig: a review that waits on you is never "Standing by" in the header.
  const pub = of(attn({ reviews: [review('pub', 'waiting_on_you', 'Ship the mix?')] }), 'pub');
  assert.equal(m.headStatusLine({ subtitle: 'Role', attention: m.attentionStatus(pub) }).kind, 'waiting');
  // Nothing waiting: Standing by with the subtitle; a live question below still comes first; a working bot says Working for ranks 2–4.
  assert.equal(m.statusLineText(m.headStatusLine({ subtitle: 'Role', attention: m.attentionStatus(of(attn(), 'pub')) })), 'Standing by · Role');
  assert.equal(m.statusLineText(m.headStatusLine({ waits: 'question', attention: m.attentionStatus(pub) })), 'Waiting for you · answer the question below');
  const stuck = of(attn({ fails: [failed('yue', 'Render the stems')] }), 'yue');
  assert.equal(m.attentionStatus(stuck, { working: true }), undefined);
  assert.equal(m.attentionStatus(pub, { working: true }).kind, 'waiting', 'an ask still wins over Working');
});

test('ChatView\'s header reads App\'s attention status, and App builds it from the sidebar\'s own rule', () => {
  assert.match(read('src/components/ChatView.tsx'), /const headLine: StatusLineValue = headStatusLine\(\{[\s\S]{0,300}attention: headBotId \? headAttention : undefined/);
  const app = read('src/App.tsx');
  assert.match(app, /const headAttention = botWaits\s*\? attentionStatus\(botWaits,/);
  assert.match(app, /headAttention=\{headAttention\}/);
  assert.match(read('src/components/Sidebar.tsx'), /const fromAtt = attentionRowInput\(att\);/);
});
