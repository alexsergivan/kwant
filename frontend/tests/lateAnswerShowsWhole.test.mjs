// late-answer-shows-whole: a question keeps only the first 2,000 characters of an answer, but the bot and the saved
// message get all of a long one from Telegram or email. The chat folds that message into the question's card, so the
// card has to show the whole text, once.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'FocusEvent', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'CSS', 'DOMException', 'localStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
globalThis.IntersectionObserver ??= class { observe() {} unobserve() {} disconnect() {} };
dom.window.HTMLElement.prototype.scrollIntoView ??= function () {};
dom.window.HTMLElement.prototype.scrollTo ??= function () {};

const ui = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { ChatView } from './src/components/ChatView';
  import { QuestionCard } from './src/components/QuestionCard';
  // As App draws it: the card gets the meta ChatView hands over (App's own line is checked by the wiring guard below).
  const renderQuestion = (msg, meta, flash) => React.createElement(QuestionCard, {
    meta, messageId: msg.id, kwantName: 'Quant', waiting: false, flash,
    onAnswer: async () => {}, onDismiss: async () => {},
  });
  export const mount = (p) => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    const draw = (q) => flushSync(() => root.render(React.createElement(ChatView, { ...q, renderQuestion })));
    draw(p);
    return { host, draw, unmount: () => { root.unmount(); host.remove(); } };
  };
  export const act = (fn) => flushSync(fn);
`);

const AT = '2026-12-22T10:00:00Z';
const CUT = '[This email was longer. kwant kept the first part.]';
const long = (n, word = 'Point') => {
  let s = '';
  for (let i = 1; s.length < n; i++) s += `${word} ${i}: the launch post needs one more detail.\n`;
  return `${s.slice(0, n - 1)}.`;
};
const kept = (text) => Array.from(text.trim()).slice(0, 2000).join('');
const card = (q, answer, extra = {}) => ({
  id: `card-${q}`, sender_role: 'kwant', sender_id: 'k1', text: 'What should the post say?', created_at: AT,
  meta: JSON.stringify({ kind: 'ask_user', question_id: q, question: 'What should the post say?', choices: ['Short', 'Long'], status: 'answered', answer, ...extra }),
});
const saved = (q, text, source) => ({
  id: `answer-${q}`, sender_role: 'user', sender_id: 'user', text, created_at: AT,
  meta: JSON.stringify({ kind: 'question_answer', question_id: q, ...(source ? { source } : {}) }),
});
const chat = (messages) => ({
  title: 'Quant', subtitle: '', messages, streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
  onSendMessage: () => {}, onResolveApproval: () => {}, onCancelDiscussion: () => {}, kwants: [], teams: [],
  home: { kind: 'bot', bot: { id: 'k1', name: 'Quant', title: 'Analyst', avatar_sprite: 'Quant' } },
});
function open(t, messages) {
  const v = ui.mount(chat(messages));
  t.after(v.unmount);
  const row = (id) => v.host.querySelector(`[data-message-id="${id}"]`);
  return { ...v, row, text: (q) => row(`card-${q}`).querySelector('[data-answer-text]')?.textContent ?? null, line: (q) => row(`card-${q}`).querySelector('[data-answered-line]') };
}
const times = (host, piece) => host.textContent.split(piece).length - 1;

const T = 'late-answer-shows-whole: ';

test(T + 'a 5,000 character answer from Telegram is on the card whole, and once', (t) => {
  const text = long(5000);
  const c = open(t, [card('q1', kept(text), { answered_via: 'telegram' }), saved('q1', text, 'telegram')]);
  assert.equal(c.text('q1'), text);
  assert.equal(times(c.host, 'Point 1:'), 1);
  assert.equal(c.row('answer-q1'), null, 'no bubble of its own');
  assert.match(c.line('q1').textContent, /^You answered:.*via Telegram$/);
});

test(T + 'the line that says an email was cut is on the card', (t) => {
  const text = `${long(16000)}\n${CUT}`;
  const c = open(t, [card('q1', kept(text), { answered_via: 'email' }), saved('q1', text, 'email')]);
  assert.ok(c.text('q1').endsWith(`\n${CUT}`));
  assert.equal(times(c.host, CUT), 1);
});

test(T + 'the card closes first and the saved answer comes a moment later: the card then shows it whole', (t) => {
  const text = long(5000);
  const asked = card('q1', kept(text));
  const c = open(t, [asked]);
  assert.equal(c.text('q1'), kept(text));
  c.draw(chat([asked, saved('q1', text)]));
  assert.equal(c.text('q1'), text);
});

test(T + 'two long answers in one chat: each card shows its own', (t) => {
  const [a, b] = [long(5000, 'Alpha'), long(3000, 'Beta')];
  const c = open(t, [card('q1', kept(a)), card('q2', kept(b)), saved('q2', b), saved('q1', a)]);
  assert.equal(c.text('q1'), a);
  assert.equal(c.text('q2'), b);
});

test(T + 'a tall answer folds as a long message of yours does, outside the line a screen reader reads out', (t) => {
  const proto = dom.window.HTMLElement.prototype;
  const was = Object.getOwnPropertyDescriptor(proto, 'scrollHeight');
  Object.defineProperty(proto, 'scrollHeight', { configurable: true, get: () => 2400 });
  t.after(() => { if (was) Object.defineProperty(proto, 'scrollHeight', was); else delete proto.scrollHeight; });
  const text = long(5000);
  const c = open(t, [card('q1', kept(text)), saved('q1', text)]);
  const row = c.row('card-q1');
  const button = row.querySelector('[data-bubble-fold-toggle]');
  assert.equal(button?.textContent, 'Show all');
  assert.equal(button.getAttribute('aria-expanded'), 'false');
  assert.equal(row.querySelector('[role="status"]').contains(button), false);
  assert.equal(row.querySelector('[role="status"]').textContent, 'You answered:');
  ui.act(() => button.click());
  assert.equal(button.textContent, 'Show less');
  assert.equal(row.querySelector('[data-bubble-fold]').getAttribute('data-bubble-fold'), 'open');
});

test(T + 'guard: App hands the card the meta it gets from the chat', () => {
  const src = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.ok(/<QuestionCard\s+meta=\{meta\}/.test(src));
});

test(T + 'guard: a short answer looks as before', (t) => {
  const c = open(t, [card('q1', 'Friday, not before 9:00', { answered_via: 'telegram' }), saved('q1', 'Friday, not before 9:00', 'telegram')]);
  assert.equal(c.line('q1').textContent, 'You answered:Friday, not before 9:00·via Telegram');
  assert.equal(c.row('card-q1').querySelector('[data-bubble-fold-toggle]'), null);
  assert.equal(c.row('answer-q1'), null);
});

test(T + 'guard: a picked choice still reads "You picked"', (t) => {
  const c = open(t, [card('q1', 'Short'), saved('q1', 'Short')]);
  assert.equal(c.line('q1').textContent, 'You picked Short');
  assert.equal(c.text('q1'), null);
});

test(T + 'guard: without a saved answer the card shows what the question kept', (t) => {
  const text = kept(long(5000));
  const c = open(t, [card('q1', text)]);
  assert.equal(c.text('q1'), text);
  assert.equal(c.line('q1').textContent, `You answered:${text}`);
});

test(T + 'guard: the card is on an older page, so the answer stays a bubble of its own', (t) => {
  const text = long(5000);
  const c = open(t, [saved('q1', text)]);
  assert.match(c.row('answer-q1').textContent, /Point 1:/);
  assert.equal(c.host.querySelector('[data-question-card]'), null);
});

test(T + 'guard: a saved answer that does not begin with what the question kept is not shown', (t) => {
  const text = kept(long(5000));
  const c = open(t, [card('q1', text), saved('q1', long(5000, 'Other'))]);
  assert.equal(c.text('q1'), text);
  assert.equal(times(c.host, 'Other 1:'), 0);
});
