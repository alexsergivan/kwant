// bot-row-opens-chat (Oleks, Dec 16: "why when i click on StudioLead it opens "Needs you"?" and "but also there is
// nothing "waiting for you" from StudioLead"). Brief: /home/maus/shared/ship-software-safely/autonomy/bot-row-opens-chat/
// 1. A row with a bot's name and face always opens that bot's chat, whatever its status (review, ask, stuck).
// 2. Only rank 1 (a real ask) says Waiting for you; a rank 3 result to review says a calm "To review".
// 3. The bot's chat names what it waits on in one line with Open (NeedsYouStrip's quiet line).
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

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
  export { needsYouRows, attentionRows, waitsText } from './src/chatsTab';
  export { rowStatus, statusLineText, rowLabelText } from './src/statusLine';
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

test('a row whose bot has a pending review calls onSelectKwant, not onOpenReview', () => {
  const s = mount(rows([], [review('studio', 'to_review', WORKED)]));
  try {
    click(s.row('studio'));
    assert.deepEqual(s.calls.kwant, ['studio'], 'StudioLead\'s chat opens');
    assert.deepEqual(s.calls.review, [], 'the Needs you page does not open');
    assert.deepEqual(s.calls.needs, []);
  } finally { s.done(); }
});

test('a review that waits on you (rank 1) and a question both open the bot\'s chat too', () => {
  const s = mount(rows([ask('pub')], [review('studio', 'waiting_on_you', 'Ship the mix?')]));
  try {
    click(s.row('studio'));
    click(s.row('pub'));
    assert.deepEqual(s.calls.kwant, ['studio', 'pub']);
    assert.deepEqual(s.calls.review, []);
    assert.deepEqual(s.calls.needs, []);
  } finally { s.done(); }
});

test('rank 3 (a result to review) says a calm "To review", never Waiting for you; its name and tooltip agree', () => {
  const s = mount(rows([], [review('studio', 'to_review', WORKED)]));
  try {
    const b = s.row('studio');
    assert.equal(b.getAttribute('aria-label'), `StudioLead, Leads @song-studio, To review · ${WORKED}`);
    assert.doesNotMatch(b.getAttribute('aria-label'), /Waiting for you/);
    const rowEl = s.host.querySelector('[data-bot-row="studio"]');
    assert.doesNotMatch(rowEl.textContent, /Waiting for you/);
    assert.match(rowEl.textContent, /To review/);
  } finally { s.done(); }
  const sl = m.rowStatus({ busyLine: `To review: ${WORKED}`, warn: false, asked: false, attRank: 3, attLine: true, status: 'available' });
  assert.notEqual(sl.kind, 'waiting');
  assert.equal(m.statusLineText(sl), `To review · ${WORKED}`);
});

test('rank 1 still says Waiting for you', () => {
  const sl = m.rowStatus({ busyLine: 'Needs you: Ship the mix?', warn: false, asked: false, attRank: 1, attLine: true, status: 'available' });
  assert.equal(sl.kind, 'waiting');
  const s = mount(rows([ask('pub')], []));
  try {
    assert.match(s.row('pub').getAttribute('aria-label'), /^PublishPrep, Waiting for you · /);
  } finally { s.done(); }
});

test('waitsText: the chat\'s one line, calm for a result, plain for a real wait', () => {
  const r = rows([ask('pub')], [review('studio', 'to_review', WORKED), review('yue', 'waiting_on_you', 'Ship it?')]);
  const of = (id) => r.find((a) => a.kwant.id === id);
  assert.equal(m.waitsText(of('studio')), 'A result is ready to review');
  assert.equal(m.waitsText(of('yue')), 'YuEResearcher’s work waits for your review');
  assert.equal(m.waitsText(of('pub')), 'PublishPrep needs you in its chat');
});

test('the chat strip: one quiet line with Open; a result to review shows no waiting ring', () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const opened = [];
  const strip = (calm) => m.flushSync(() => root.render(h(m.NeedsYouStrip, { asks: [], onAction: noop, onDismiss: async () => {}, now: NOW,
    elsewhere: { kwantId: 'studio', name: 'StudioLead', avatar: 'mouse', text: 'A result is ready to review', openLabel: 'Open StudioLead’s result', calm, onOpen: () => opened.push('studio') } })));
  try {
    strip(true);
    const line = host.querySelector('[data-needs-elsewhere="studio"]');
    assert.ok(line);
    assert.equal(line.hasAttribute('data-elsewhere-calm'), true);
    assert.equal(line.querySelector('[data-elsewhere-line]').textContent, 'A result is ready to review');
    const open = line.querySelector('[data-elsewhere-open]');
    assert.equal(open.getAttribute('aria-label'), 'Open StudioLead’s result');
    click(open);
    assert.deepEqual(opened, ['studio']);
    strip(false);
    assert.equal(host.querySelector('[data-needs-elsewhere="studio"]').hasAttribute('data-elsewhere-calm'), false);
  } finally { m.flushSync(() => root.unmount()); host.remove(); }
});
