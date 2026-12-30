// team-needs-you-lands (Oleks, Dec 9: "In team it shows '1 needs you', but when i click on it, I don't see
// anything… when I logged in in browser it still shows that i have to log in"). Brief:
// /home/maus/shared/ship-software-safely/autonomy/team-needs-you-lands/brief.md
// 1. The team rollup's "N needs you" opens the waiting member's ask (oldest first), like that member's Needs you row.
// 2. The team chat's Needs-you strip says, in one quiet line, when a member waits somewhere else.
// 3. A thread run in a team's browser opens that team's browser, so its open step (page url null or not) has Done.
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

// The team browser's pages. PublishPrep's page is listed with url null: the reply finished and a restart lost the address.
const TEAM = 'tsss';
const PUB_PAGE = `${TEAM}#pub#th1`;
const pagesList = {
  team_id: TEAM, live: TEAM, max_job_pages: 4,
  pages: [
    { page: TEAM, team_id: TEAM, kwant_id: null, chat_id: null, job: false, url: 'about:blank', title: '', held: false, idle_seconds: 30 },
    { page: PUB_PAGE, team_id: TEAM, kwant_id: 'pub', chat_id: 'th1', job: true, url: null, title: '', held: true, idle_seconds: 600 },
  ],
};
g.fetch = g.window.fetch = async (url) => (String(url).includes('/pages')
  ? { ok: true, status: 200, json: async () => pagesList, text: async () => '' }
  : { ok: false, status: 404, json: async () => ({}), text: async () => '' });
const sockets = [];
class FakeWebSocket {
  static OPEN = 1;
  constructor(url) { this.url = url; this.readyState = 1; this.sent = []; this.bufferedAmount = 0; sockets.push(this); }
  send(text) { this.sent.push(JSON.parse(text)); }
  close() { this.readyState = 3; }
  receive(message) { this.onmessage?.({ data: JSON.stringify(message) }); }
}
g.WebSocket = g.window.WebSocket = FakeWebSocket;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { Sidebar } from './src/components/Sidebar';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { VirtualMachinePane } from './src/components/VirtualMachinePane';
  export { needsYouRows, attentionRows, waitingMembers, needsElsewhere, elsewhereWords } from './src/chatsTab';
  export { sandboxTeamOfThread } from './src/threads';
  export { openStepFor } from './src/humanSteps';
`);
const { React } = m;
const h = React.createElement;
const noop = () => {};
const settle = async () => { for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0)); };

const NOW = Date.parse('2026-12-09T19:10:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const space = { id: 'spc_default', name: 'Trailhead', icon: '', color: '', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const kwants = [bot('ada', 'Ada'), bot('pub', 'PublishPrep'), bot('lin', 'Lin'), bot('out', 'Outsider')];
const team = { id: TEAM, name: 'ship', icon: '', lead_kwant_id: 'ada', member_kwants: ['ada', 'pub', 'lin'] };
const item = (kind, kwant_id, over = {}) => ({ kind, id: `${kind}-${kwant_id}`, kwant_id, kwant_name: kwant_id, title: 'Sign in to the store', summary: '',
  status: 'waiting', timestamp: at(5), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id }, ...over });

// PublishPrep asked in its thread 9 min ago; Lin asked in its chat 2 min ago; Outsider (not in the team) 30 min ago.
const pubAsk = item('question', 'pub', { timestamp: at(9), link: { thread_id: 'th1', channel_id: null, direct_kwant_id: null } });
const linAsk = item('question', 'lin', { timestamp: at(2) });
const outAsk = item('question', 'out', { timestamp: at(30) });
const attention = (asks) => m.attentionRows({ kwants, needs: m.needsYouRows(asks, {}, new Set(kwants.map((k) => k.id))), failed: [], finished: [], busy: {}, status: {}, now: NOW });

function mountSidebar(asks) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const calls = { needs: [], team: [], kwant: [] };
  m.flushSync(() => root.render(h(m.Sidebar, {
    space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
    kwants, channels: [], teams: [team], selectedId: 'ada', isChannel: false,
    onSelectKwant: (k) => calls.kwant.push(k.id), onSelectChannel: noop, onSelectTeam: (t) => calls.team.push(t.id), onSummonKwant: noop, onCreateTeam: noop,
    onOpenInbox: noop, onOpenNeedsYou: (row) => calls.needs.push(row), busyKwants: {}, botStatus: {}, attention: attention(asks),
  })));
  const rollup = () => host.querySelector(`[data-team-rollup="${TEAM}"]`);
  const needs = () => rollup()?.querySelector('[data-rollup-part="needs"]');
  return { host, calls, rollup, needs, done: () => { m.flushSync(() => root.unmount()); host.remove(); } };
}
const click = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true, cancelable: true }));

test('waitingMembers: only the team\'s members at rank 1, oldest ask first', () => {
  const w = m.waitingMembers(attention([pubAsk, linAsk, outAsk]), team.member_kwants);
  assert.deepEqual(w.map((a) => a.kwant.id), ['pub', 'lin'], 'Outsider is not in the team; PublishPrep waited longest');
  assert.deepEqual(m.waitingMembers(undefined, team.member_kwants), []);
});

test('rollup, 1 waiting member: "1 needs you" opens that member\'s ask, not the team chat', () => {
  const s = mountSidebar([pubAsk]);
  try {
    const b = s.needs();
    assert.equal(b.tagName, 'BUTTON', 'its own control');
    assert.equal(b.getAttribute('type'), 'button');
    assert.equal(b.getAttribute('aria-label'), 'PublishPrep needs you: open');
    assert.equal(b.textContent, '1 needs you', 'the words on screen are unchanged');
    click(b);
    assert.equal(s.calls.needs.length, 1);
    assert.equal(s.calls.needs[0].kwant_id, 'pub');
    assert.equal(s.calls.needs[0].item.id, pubAsk.id, 'the card itself, so it lands in its thread (22i)');
    assert.deepEqual(s.calls.team, [], 'the team chat does not open as well');
  } finally { s.done(); }
});

test('rollup, 2 waiting members: opens the one waiting longest; its name says how many and who', () => {
  const s = mountSidebar([linAsk, pubAsk]);
  try {
    const b = s.needs();
    assert.equal(b.textContent, '2 need you');
    assert.equal(b.getAttribute('aria-label'), '2 need you. Open PublishPrep, waiting longest');
    assert.equal(b.getAttribute('data-rollup-open'), 'pub');
    click(b);
    assert.deepEqual(s.calls.needs.map((r) => r.kwant_id), ['pub']);
    assert.deepEqual(s.calls.team, []);
  } finally { s.done(); }
});

test('rollup: the rest of the line still opens the team chat; only the needs part is a control', () => {
  const s = mountSidebar([pubAsk]);
  try {
    const r = s.rollup();
    assert.equal(r.getAttribute('aria-hidden'), null, 'the needs button must be reachable by a screen reader');
    for (const span of r.querySelectorAll('span[data-rollup-part]')) assert.equal(span.getAttribute('aria-hidden'), 'true');
    assert.equal(r.querySelectorAll('button').length, 1);
    click(r);
    assert.deepEqual(s.calls.team, [TEAM]);
    assert.deepEqual(s.calls.needs, []);
  } finally { s.done(); }
});

test('rollup: keyboard reachable (a real button, in the tab order) and focus shows a ring', () => {
  const s = mountSidebar([pubAsk]);
  try {
    const b = s.needs();
    assert.notEqual(b.getAttribute('tabindex'), '-1');
    assert.equal(b.disabled, false);
    b.focus();
    assert.equal(document.activeElement, b);
    assert.match(b.className, /focus-visible:outline/);
    // Enter or Space on a native button is a click; the handler is the same one
    click(b);
    assert.equal(s.calls.needs.length, 1);
  } finally { s.done(); }
});

test('rollup: a browser step with no card opens that bot\'s step (row without item)', () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const got = [];
  const needs = m.needsYouRows([], { pub: 1 }, new Set(kwants.map((k) => k.id)));
  const rows = m.attentionRows({ kwants, needs, failed: [], finished: [], busy: {}, status: {}, now: NOW });
  m.flushSync(() => root.render(h(m.Sidebar, {
    space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
    kwants, channels: [], teams: [team], selectedId: 'ada', isChannel: false, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
    onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenNeedsYou: (r) => got.push(r), busyKwants: {}, botStatus: {}, attention: rows,
  })));
  try {
    const b = host.querySelector('[data-rollup-part="needs"]');
    assert.equal(b?.tagName, 'BUTTON');
    assert.equal(b.getAttribute('aria-label'), 'PublishPrep needs you: open');
    click(b);
    assert.equal(got[0]?.kwant_id, 'pub');
    assert.equal(got[0]?.item, undefined, 'App opens the open step\'s thread or chat for a row without a card');
  } finally { m.flushSync(() => root.unmount()); host.remove(); }
});

// ── 2. The team chat's strip ──
const elsewhereFor = (asks, here = []) => {
  const e = m.needsElsewhere(m.waitingMembers(attention(asks), team.member_kwants), here);
  return e && { kwantId: e.row.kwant.id, name: e.row.kwant.name, avatar: 'mouse', ...m.elsewhereWords(e), onOpen: () => opened.push(e.row.kwant.id) };
};
let opened = [];

test('needsElsewhere: who waits and on what; a member whose row’s item is here is left out', () => {
  const e = m.needsElsewhere(m.waitingMembers(attention([pubAsk, linAsk]), team.member_kwants), []);
  assert.deepEqual(m.elsewhereWords(e), { who: 'PublishPrep', text: 'Asked you a question', more: 1, openLabel: 'Open: PublishPrep · Asked you a question' });
  const one = m.needsElsewhere(m.waitingMembers(attention([linAsk]), team.member_kwants), []);
  assert.deepEqual(m.elsewhereWords(one), { who: 'Lin', text: 'Asked you a question', more: 0, openLabel: 'Open: Lin · Asked you a question' });
  assert.deepEqual(m.elsewhereWords({ ...one, row: { ...one.row, needs: undefined, line: undefined } }), { text: 'Lin needs you in its chat', more: 0 }, 'no text of its own');
  assert.equal(m.needsElsewhere(m.waitingMembers(attention([linAsk]), team.member_kwants), [linAsk]), null, 'Lin asks in this chat: no line');
  const step = m.needsElsewhere(m.waitingMembers(attention([]).map((a) => a), team.member_kwants), []);
  assert.equal(step, null);
});

function mountStrip() {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const render = (asks, elsewhere) => m.flushSync(() => root.render(h(m.NeedsYouStrip, { asks, elsewhere, onAction() {}, onDismiss: async () => {}, now: NOW })));
  const line = () => host.querySelector('[data-needs-elsewhere]');
  return { host, render, line, done: () => { m.flushSync(() => root.unmount()); host.remove(); } };
}

test('strip: the quiet line shows while PublishPrep waits in its thread, and goes when that ask closes', () => {
  opened = [];
  const s = mountStrip();
  try {
    s.render([], elsewhereFor([pubAsk]));
    const l = s.line();
    assert.ok(l, 'the line shows with no ask in the team chat itself');
    assert.equal(l.querySelector('[data-elsewhere-line]').textContent, 'PublishPrep · Asked you a question');
    assert.ok(l.querySelector('[data-modern-avatar], svg, img, canvas'), 'the bot\'s avatar, since a bot is the subject');
    assert.equal(l.firstElementChild.getAttribute('aria-hidden'), 'true', 'the face is decoration; the line says the name');
    const open = l.querySelector('[data-elsewhere-open]');
    assert.equal(open.tagName, 'BUTTON');
    assert.equal(open.getAttribute('aria-label'), 'Open: PublishPrep · Asked you a question');
    click(open);
    assert.deepEqual(opened, ['pub']);
    assert.doesNotMatch(l.className, /warn|bad|amber/, 'quiet, not a second alarm');
    s.render([], elsewhereFor([]));
    assert.equal(s.line(), null, 'the ask closed: the line is gone');
  } finally { s.done(); }
});

test('strip: with asks of its own, the line sits under them', () => {
  const s = mountStrip();
  const here = { kind: 'approval', id: 'ap1', kwant_id: 'ada', kwant_name: 'Ada', title: 'Run a command', summary: 'git push', status: 'pending',
    timestamp: at(1), link: { thread_id: null, channel_id: 'c1', direct_kwant_id: null }, action: 'decide', dismissable: false };
  try {
    s.render([here], elsewhereFor([pubAsk], [here]));
    assert.ok(s.host.querySelector('[data-needs-you-strip]'));
    assert.ok(s.line());
  } finally { s.done(); }
});

// ── 3. The browser step's Done ──
const openStep = { id: 'hs1', kwant_id: 'pub', channel_id: null, direct_kwant_id: null, thread_id: 'th1', turn_id: 't1', kind: 'sign_in', reason: 'Sign in to the store',
  url: null, sandbox_target: TEAM, page_key: PUB_PAGE, source: 'bot', status: 'open', message_id: null, created_at: at(9), closed_at: null };

test('a thread run in a team\'s browser looks up its step in that team\'s browser, not the bot\'s', () => {
  const steps = { hs1: openStep };
  const t = m.sandboxTeamOfThread([team], { team_id: TEAM });
  assert.equal(t?.id, TEAM);
  assert.equal(m.openStepFor(steps, t.id)?.id, 'hs1', 'the team browser holds it');
  assert.equal(m.openStepFor(steps, 'pub'), null, 'before: the pane looked in PublishPrep\'s own browser and found nothing');
  assert.equal(m.sandboxTeamOfThread([team], { team_id: null }), null);
  assert.equal(m.sandboxTeamOfThread([team], { team_id: 'gone' }), null);
});

test('the panel shows Done for an open step whose page has no url (finished reply, restarted server)', async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const done = [];
  m.flushSync(() => root.render(h(m.VirtualMachinePane, {
    isOpen: true, onClose: noop, teamId: TEAM, teamName: 'ship', isRunning: false, botNames: { pub: 'PublishPrep' },
    humanStep: openStep, onStepDone: (id) => { done.push(id); },
  })));
  try {
    await settle();
    const ws = sockets.at(-1);
    assert.ok(ws, 'the pane streams the step\'s page');
    ws.onopen?.();
    ws.receive({ type: 'frame', id: 1, image: 'AAAA', width: 1280, height: 800 });
    await settle();
    const watch = host.querySelector('[data-browser-watch]');
    assert.equal(watch.getAttribute('data-watch-state'), 'needs-you', 'the step is this view\'s: "@PublishPrep needs you to sign in"');
    assert.equal(host.querySelector('[data-pane-pill="finished"]'), null, 'not "Finished" over an open step (the screenshot)');
    assert.match(watch.textContent, /@PublishPrep needs you/);
    host.querySelector('[data-takeover-button]').dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await settle();
    ws.receive({ type: 'control', active: true });
    await settle();
    const button = [...document.body.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Done, I’m signed in');
    assert.ok(button, 'Done is offered on the live page');
    click(button);
    await settle();
    assert.deepEqual(done, ['hs1']);
  } finally { m.flushSync(() => root.unmount()); host.remove(); }
});
