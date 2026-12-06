// 33l (autonomy/desktop-shows-who-is-working/brief.md): who is working must show without scrolling at 1440.
// 33l did it with a copied "Working · n" block; new-look-shell B1 removed the copies (one place per bot), so the
// bots' own rows and their team's rollup line carry it now. The phone's Chats tab is unchanged.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { Sidebar } from './src/components/Sidebar';
`);
const { React } = m;
const noop = () => {};
const space = { id: 'spc_default', name: 'Trailhead', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const names = ['Ada', 'Lin', 'Pixel', 'Iris', 'Juno', 'Vega', 'Rigel', 'Mira', 'Scout'];
const kwants = names.map((n) => bot(n.toLowerCase(), n));
const k = (id) => kwants.find((b) => b.id === id);
const teams = [{ id: 't1', name: 'Ship', space_id: 'spc_default', lead_kwant_id: 'ada', member_kwants: ['ada', 'lin', 'pixel', 'iris', 'juno', 'rigel', 'vega'], channel_id: null }];
const asks = [
  { kwant: k('mira'), rank: 1, line: 'Wants your OK', needs: { kwant_id: 'mira', kind: 'approval' } },
  { kwant: k('rigel'), rank: 2, line: 'Failed: QA run' },
  { kwant: k('ada'), rank: 4, line: 'Finished: roadmap' },
];
const working = (...ids) => ids.map((id) => ({ kwant: k(id), rank: 5 }));
const props = (attention, over = {}) => ({
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants, channels: [{ id: 'c1', name: 'general', space_id: 'spc_default' }], teams, selectedId: null, isChannel: false,
  onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenNeedsYou: noop,
  busyKwants: Object.fromEntries(attention.filter((a) => a.rank === 5).map((a) => [a.kwant.id, 'working'])), botStatus: {}, attention, ...over,
});
const doc = (attention, over) => new DOMParser().parseFromString(`<body>${m.renderToStaticMarkup(React.createElement(m.Sidebar, props(attention, over)))}</body>`, 'text/html');

// new-look-shell B1 (audit.md §4): the copied "Working · n" block is gone. Who is working still shows without
// scrolling where it matters: each bot's own row says what it is doing, its team's one-line rollup says
// "n working", and the WorkingStrip above the chat is unchanged.
test('desktop: no Working block or copies; each working bot says so in its own row', () => {
  const d = doc([...asks, ...working('pixel', 'juno', 'scout')]);
  assert.equal(d.querySelector('[data-working-now]'), null);
  assert.equal(d.querySelector('[data-needs-attention]'), null);
  assert.equal(d.querySelectorAll('[data-pin-row]').length, 0);
  for (const id of ['pixel', 'juno', 'scout']) {
    assert.equal(d.querySelectorAll(`[data-bot-row="${id}"]`).length, 1, `${id} once`);
    assert.match(d.querySelector(`[data-bot-row="${id}"] [data-bot-busy]`).textContent, /working/i, id);
  }
  // Ship's rollup line counts its working members (Pixel, Juno) next to its asks
  assert.match(d.querySelector('[data-team-rollup="t1"]').textContent, /2 working/);
});

test('desktop, working with nothing else: the rollup says "n working"; channels come right after Pinned', () => {
  const d = doc(working('lin'));
  assert.equal(d.querySelector('[data-team-rollup="t1"]').textContent, '1 working');
  const html = d.body.innerHTML;
  assert.ok(html.indexOf('data-pinned-section') < html.indexOf('data-chats-section="channels"'));
});

test('desktop, nobody working: no rollup working words', () => {
  const d = doc(asks);
  assert.doesNotMatch(d.querySelector('[data-team-rollup="t1"]')?.textContent ?? '', /working/);
});

test('phone Chats tab: no Working block; its own Working section as before', () => {
  const d = doc([...asks, ...working('lin', 'pixel', 'iris', 'juno', 'scout')], { phone: true, section: 'chats' });
  assert.equal(d.querySelector('[data-working-now]'), null);
  assert.equal(d.querySelector('[data-needs-attention]'), null);
  const sec = d.querySelector('[data-chats-section="working"]');
  assert.ok(sec);
  assert.equal(sec.querySelectorAll('[data-bot-row]').length, 5, 'all five, moved not copied');
});
