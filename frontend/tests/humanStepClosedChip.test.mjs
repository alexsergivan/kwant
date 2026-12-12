// team-needs-you-closed-chip (brief: autonomy/team-needs-you-closed-chip/brief.md; server contract #1901): a sign-in
// step kwnt closed for the person (another step's Done for the same site, or the page check) reads quietly in the
// past tense, "Closed: you signed in for EpisodeLead at 9:01 AM", on the card and as kwnt's chat line. Never the green
// "Done. <bot> is carrying on" and never a new ask. Without closed_reason nothing changes.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const h = await loadBundled(`export * from './src/humanSteps';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { HumanStepCard } from './src/components/HumanStepCard';
  export const render = (props) => renderToStaticMarkup(React.createElement(HumanStepCard, props));
`);

const NOW = Date.parse('2026-12-09T15:00:00Z');
const AT = '2026-12-09T09:01:00Z';
const meta = (over = {}) => ({
  kind: 'human_step', human_step_id: 'hs1', step_kind: 'sign_in', reason: 'Log in to RSS.com so I can publish the episode.',
  url: 'https://dashboard.rss.com/auth/sign-in/', sandbox_target: 'vm', source: 'bot', status: 'open', ...over,
});
const rec = (over = {}) => ({
  id: 'hs1', kwant_id: 'writer', channel_id: null, direct_kwant_id: 'writer', thread_id: null, turn_id: 't1', kind: 'sign_in',
  reason: 'r', url: 'https://dashboard.rss.com/auth/sign-in/', sandbox_target: 'vm', source: 'bot', status: 'open', message_id: 'm1',
  created_at: '2026-12-09T08:50:00Z', closed_at: null, ...over,
});
const props = (over = {}) => ({ meta: h.parseHumanStepMeta(meta()), messageId: 'm1', kwantName: 'Writer', waiting: false, onOpenBrowser: () => {}, onDone: async () => {}, onSkip: async () => {}, ...over });
const closedLive = rec({ status: 'done', closed_at: AT, closed_reason: 'You signed in for EpisodeLead' });

test('the line: the server reason read on after "Closed:", with the time in the person\'s zone', () => {
  assert.equal(h.closedReasonLine('Signed in for EpisodeLead', AT, NOW, 'en-US'), 'Closed: signed in for EpisodeLead at 9:01\u00a0AM.');
  assert.equal(h.closedReasonLine('Signed in for EpisodeLead', AT, NOW, 'en-GB'), 'Closed: signed in for EpisodeLead at 09:01.');
  // #1901's wording (src/server/human_steps.rs:982): the person did it, so "You" is lowered after "Closed:".
  assert.equal(h.closedReasonLine('You signed in for EpisodeLead', AT, NOW, 'en-US'), 'Closed: you signed in for EpisodeLead at 9:01\u00a0AM.');
  assert.equal(h.closedReasonLine("The sign-in page is gone in Writer's browser", AT, NOW, 'en-US'), "Closed: the sign-in page is gone in Writer's browser at 9:01\u00a0AM.");
  // another day says the day; no time at all just drops "at"
  assert.equal(h.closedReasonLine('Signed in for EpisodeLead', '2026-12-08T22:10:00Z', NOW, 'en-US'), 'Closed: signed in for EpisodeLead on Dec 8 at 10:10\u00a0PM.');
  assert.equal(h.closedReasonLine('Signed in for EpisodeLead.', null, NOW, 'en-US'), 'Closed: signed in for EpisodeLead.');
  // an acronym keeps its capitals; a reason-less step has no line
  assert.equal(h.closedReasonLine('AWS sign-in done for Ops', null, NOW, 'en-US'), 'Closed: AWS sign-in done for Ops.');
  for (const r of [undefined, null, '', '   ']) assert.equal(h.closedReasonLine(r, AT, NOW), null);
});

test('the live record and kwnt\'s chat line carry the reason onto the card; the person\'s own Done never does', () => {
  const v = h.humanStepView(h.parseHumanStepMeta(meta()), closedLive);
  assert.equal(v.status, 'done');
  assert.equal(v.closed_reason, 'You signed in for EpisodeLead');
  assert.equal(v.closed_at, AT);
  assert.equal(h.humanStepView(h.parseHumanStepMeta(meta()), rec({ status: 'done', closed_at: AT })).closed_reason, null);

  const note = h.parseHumanStepClosedNote(JSON.stringify({ kind: 'human_step_reply', human_step_id: 'hs1', status: 'done', closed_reason: 'You signed in for EpisodeLead', closed_at: AT, closed_by_step: 'hs0', closed_by_kwant: 'lead' }));
  assert.deepEqual(note, { human_step_id: 'hs1', closed_reason: 'You signed in for EpisodeLead', closed_at: AT });
  assert.equal(h.parseHumanStepClosedNote({ kind: 'human_step_reply', human_step_id: 'hs1', status: 'done' }), null, 'the person\'s Done has no reason');
  assert.equal(h.parseHumanStepClosedNote({ kind: 'human_step', human_step_id: 'hs1', closed_reason: 'x' }), null);
  const withNote = h.withClosedNote(h.parseHumanStepMeta(meta({ status: 'done' })), note);
  assert.equal(withNote.closed_reason, 'You signed in for EpisodeLead');
  assert.equal(h.withClosedNote(h.parseHumanStepMeta(meta({ human_step_id: 'other' })), note).closed_reason, null, 'another step\'s note is ignored');
});

test('card: done with closed_reason reads quietly in the past tense with the time, not the green Done', () => {
  const html = ui.render(props({ live: closedLive }));
  assert.match(html, /data-hs-closed-for/);
  assert.match(html, /Closed: you signed in for EpisodeLead (at|on) /);
  assert.match(html, /9:01/);
  assert.doesNotMatch(html, /Done\. Writer is carrying on/);
  assert.doesNotMatch(html, /text-ok/, 'no green');
  assert.doesNotMatch(html, /Sign in needed|needs you in the browser/, 'not an ask');
  assert.match(html, /asked for you in the browser/);
  assert.doesNotMatch(html, /<button/, 'no buttons');
  // from kwnt's line alone (after a reload, only open steps load live)
  const fromNote = ui.render(props({ meta: h.withClosedNote(h.parseHumanStepMeta(meta({ status: 'done' })), { human_step_id: 'hs1', closed_reason: "The sign-in page is gone in Writer's browser", closed_at: AT }) }));
  assert.match(fromNote, /Closed: the sign-in page is gone in Writer(&#x27;|')s browser/);
});

test('card: done without closed_reason is unchanged (green Done line)', () => {
  const html = ui.render(props({ live: rec({ status: 'done', closed_at: AT }) }));
  assert.match(html, /Done\. Writer is carrying on\./);
  assert.match(html, /text-ok/);
  assert.doesNotMatch(html, /data-hs-closed-for|Closed: signed in/);
  // an open card with a stray reason is still the ask
  const open = ui.render(props({ meta: h.parseHumanStepMeta(meta({ closed_reason: 'Signed in for X' })) }));
  assert.match(open, /Sign in needed/);
  assert.doesNotMatch(open, /data-hs-closed-for/);
});

// --- the chat: kwnt's system line renders once, as the quiet line, not as a card or a plain notice ---
const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
if (!('ResizeObserver' in dom.window)) dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.ResizeObserver = dom.window.ResizeObserver;
if (!g.CSS) g.CSS = { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };

const c = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ChatView } from './src/components/ChatView';
  export { HumanStepCard } from './src/components/HumanStepCard';
`);

const chat = (extra) => [
  { id: 'u1', sender_role: 'user', sender_id: 'me', text: 'Publish the episode', created_at: '2026-12-09T08:49:00Z', tokens_used: 0 },
  { id: 'm1', sender_role: 'kwant', sender_id: 'Writer', text: 'Sign in needed', created_at: '2026-12-09T08:50:00Z', tokens_used: 0, meta: JSON.stringify(meta({ status: 'done' })) },
  ...extra,
];
const kwntLine = { id: 's1', sender_role: 'system', sender_id: 'kwnt', text: 'You signed in for EpisodeLead', created_at: AT, tokens_used: 0,
  meta: JSON.stringify({ kind: 'human_step_reply', human_step_id: 'hs1', status: 'done', closed_reason: 'You signed in for EpisodeLead', closed_at: AT, closed_by_step: 'hs0', closed_by_kwant: 'lead' }) };

function mount(messages) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = c.createRoot(host);
  const renderHumanStep = (msg, m, flash) => c.React.createElement(c.HumanStepCard, { meta: m, messageId: msg.id, kwantName: 'Writer', waiting: false, onDone: async () => {}, onSkip: async () => {}, flash });
  c.flushSync(() => root.render(c.React.createElement(c.ChatView, {
    title: 'Writer', subtitle: '', messages, streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
    onSendMessage() {}, onResolveApproval() {}, kwants: [], teams: [], onHighlightDone() {}, renderHumanStep,
  })));
  return { host, done: () => { root.unmount(); host.remove(); } };
}

test('chat: right under its own card, kwnt\'s line adds nothing; the card says it once (Mira fix 1)', () => {
  const { host, done } = mount(chat([kwntLine]));
  assert.equal(host.querySelectorAll('[data-hs-closed-note]').length, 0, 'no second line under the card');
  assert.equal(host.querySelectorAll('[data-system-notice]').length, 0, 'and no plain notice either');
  const card = host.querySelector('section[data-message-id="m1"]');
  assert.match(card.querySelector('[data-hs-closed-for]').textContent, /Closed: you signed in for EpisodeLead (at|on) .*9:01/, 'the card reads the reason from kwnt\'s line');
  assert.equal(host.textContent.match(/Closed: you signed in for EpisodeLead/g).length, 1);
  done();
});

test('chat: kwnt\'s closed line further down renders once as the quiet line; the card above reads it too', () => {
  const between = { id: 'a9', sender_role: 'kwant', sender_id: 'Writer', text: 'Still waiting on RSS.com.', created_at: '2026-12-09T08:55:00Z', tokens_used: 0 };
  const { host, done } = mount(chat([between, kwntLine]));
  const notes = host.querySelectorAll('[data-hs-closed-note]');
  assert.equal(notes.length, 1, 'one quiet line for kwnt\'s message');
  assert.equal(notes[0].getAttribute('data-message-id'), 's1');
  assert.match(notes[0].textContent, /^\s*Closed: you signed in for EpisodeLead (at|on) .*9:01/);
  assert.equal(host.querySelectorAll('[data-system-notice]').length, 0, 'not the plain notice');
  assert.equal(host.querySelectorAll('section[aria-labelledby]').length, 1, 'only the original card is a card');
  const card = host.querySelector('section[data-message-id="m1"]');
  assert.ok(card.querySelector('[data-hs-closed-for]'), 'the card reads the reason from kwnt\'s line');
  assert.doesNotMatch(card.textContent, /Done\. Writer is carrying on/);
  done();
});

test('chat: without kwnt\'s line the card keeps its Done line, and other system notes stay plain notices', () => {
  const other = { id: 's2', sender_role: 'system', sender_id: 'kwnt', text: 'Writer was restarted.', created_at: AT, tokens_used: 0 };
  const { host, done } = mount(chat([other]));
  assert.equal(host.querySelectorAll('[data-hs-closed-note]').length, 0);
  assert.equal(host.querySelectorAll('[data-system-notice]').length, 1);
  assert.match(host.querySelector('section[data-message-id="m1"]').textContent, /Done\. Writer is carrying on\./);
  done();
});
