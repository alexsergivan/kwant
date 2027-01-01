// search-lands-on-the-answer-card: an answer given on a question card shows on that card and has no row of its own, so
// picking it in search (or a quote of it) found nothing to scroll to. It lands on the card and lights it up.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'FocusEvent', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'DOMException', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
globalThis.IntersectionObserver ??= class { observe() {} unobserve() {} disconnect() {} };
globalThis.CSS ??= { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };
// JSDOM has no layout: note which row each jump centres.
let centred = [];
dom.window.HTMLElement.prototype.scrollIntoView = function (o) {
  if (o?.block === 'center') centred.push(this.getAttribute('data-message-id') ?? this.getAttribute('data-approval-card'));
};
dom.window.HTMLElement.prototype.scrollTo ??= function () {};

const ui = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { ChatView } from './src/components/ChatView';
  import { QuestionCard } from './src/components/QuestionCard';
  export * as questions from './src/questions';
  // As App draws it (App's own line is checked by the wiring guard below).
  const renderQuestion = (msg, meta, flash) => React.createElement(QuestionCard, {
    meta, messageId: msg.id, kwantName: 'Quant', waiting: false, flash,
    onAnswer: async () => {}, onDismiss: async () => {},
  });
  export const mount = (p, cards) => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    const draw = (q) => flushSync(() => root.render(React.createElement(ChatView, { ...q, ...(cards ? { renderQuestion } : {}) })));
    draw(p);
    return { host, draw, unmount: () => { root.unmount(); host.remove(); } };
  };
`);

const AT = '2026-12-22T10:00:00Z';
const card = (q, answer) => ({
  id: `card-${q}`, sender_role: 'kwant', sender_id: 'k1', text: 'When should it go out?', created_at: AT,
  meta: JSON.stringify({ kind: 'ask_user', question_id: q, question: 'When should it go out?', choices: ['Today', 'Tomorrow'], status: 'answered', answer }),
});
const saved = (q, text) => ({
  id: `answer-${q}`, sender_role: 'user', sender_id: 'user', text, created_at: AT,
  meta: JSON.stringify({ kind: 'question_answer', question_id: q }),
});
const said = (id, text, extra = {}) => ({ id, sender_role: 'user', sender_id: 'user', text, created_at: AT, ...extra });
const TWO = [said('u1', 'Plan the launch.'), card('q1', 'Friday'), saved('q1', 'Friday'), card('q2', 'Monday'), saved('q2', 'Monday'), said('u2', 'Thanks.')];

const chat = (messages, extra = {}) => ({
  title: 'Quant', subtitle: '', messages, streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
  onSendMessage: () => {}, onResolveApproval: () => {}, onCancelDiscussion: () => {}, kwants: [], teams: [],
  home: { kind: 'bot', bot: { id: 'k1', name: 'Quant', title: 'Analyst', avatar_sprite: 'Quant' } },
  ...extra,
});
const tick = (ms = 10) => new Promise((r) => setTimeout(r, ms));
const until = async (f) => { for (let i = 0; i < 40 && !f(); i++) await tick(); return f(); };

/** Opens a chat, then picks `id` as App does after a search: sets the highlight, and clears it when the chat says done. */
async function pick(t, messages, id, { cards = true, ...extra } = {}) {
  const v = ui.mount(chat(messages, extra), cards);
  t.after(v.unmount);
  centred = [];
  let done = 0;
  const onHighlightDone = () => {
    done += 1;
    queueMicrotask(() => v.draw(chat(messages, { ...extra, onHighlightDone })));
  };
  v.draw(chat(messages, { ...extra, highlightMessageId: id, onHighlightDone }));
  const lit = () => [...v.host.querySelectorAll('.kw-flash, .kw-flash-quote')];
  await until(() => lit().length > 0);
  return { ...v, lit, done: () => done, row: (r) => v.host.querySelector(`[data-message-id="${r}"]`) };
}
function landedOn(c, id) {
  assert.deepEqual([...new Set(centred)], [id], 'scrolled to');
  assert.deepEqual(c.lit().map((el) => el.getAttribute('data-message-id')), [id], 'lit up');
  assert.equal(c.done(), 1, 'onHighlightDone runs once');
}

const T = 'search-lands-on-the-answer-card: ';

test(T + "an answer on a card gives the card's message id", () => {
  assert.equal(ui.questions.answerCardId?.(TWO, 'answer-q1'), 'card-q1');
  assert.equal(ui.questions.answerCardId?.(TWO, 'answer-q2'), 'card-q2');
});

test(T + 'picking an answer in search scrolls to its card and lights it up, once', async (t) => {
  const c = await pick(t, TWO, 'answer-q1');
  assert.equal(c.row('answer-q1'), null, 'the answer has no row of its own');
  landedOn(c, 'card-q1');
  assert.ok(await (async () => { await tick(2500); return c.lit().length === 0; })(), 'the light goes out after 2.4 s');
  assert.equal(c.done(), 1);
});

test(T + 'the same question asked twice: each answer lands on the card it was given on', async (t) => {
  const c = await pick(t, TWO, 'answer-q2');
  landedOn(c, 'card-q2');
});

test(T + 'a quote of an answer jumps to its card and lights it up', async (t) => {
  const reply = said('u3', 'Still right?', { reply_to: { id: 'answer-q1', sender_role: 'user', sender_id: 'user', excerpt: 'Friday' } });
  const v = ui.mount(chat([...TWO, reply]), true);
  t.after(v.unmount);
  centred = [];
  v.host.querySelector('[data-reply-quote="answer-q1"]').click();
  const lit = () => [...v.host.querySelectorAll('.kw-flash, .kw-flash-quote')].map((el) => el.getAttribute('data-message-id'));
  await until(() => lit().length > 0);
  assert.deepEqual([...new Set(centred)], ['card-q1']);
  assert.deepEqual(lit(), ['card-q1']);
});

const press = (el, key) => {
  assert.ok(el, 'the chat has a button');
  el.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key, bubbles: true }));
};

/** Picks a message far up; the smooth scroll ends with it above the view, as when rows on the way settle taller. */
const endedShort = async (t, between) => endsShort(await pick(t, TWO, 'u1'), between);
async function endsShort(c, between) {
  const box = c.host.querySelector('[role="log"]');
  box.getBoundingClientRect = () => ({ top: 0, bottom: 600, left: 0, right: 0, width: 0, height: 600 });
  c.row('u1').getBoundingClientRect = () => ({ top: -300, bottom: -100, left: 0, right: 0, width: 0, height: 200 });
  centred = [];
  await between?.(box);
  box.dispatchEvent(new dom.window.Event('scrollend'));
  await tick(250);
  return centred;
}

test(T + 'a jump whose scroll ended short of the message still lands on it', async (t) => {
  assert.deepEqual(await endedShort(t), ['u1']);
});

test(T + "guard: a reader who scrolls during the jump isn't pulled back", async (t) => {
  assert.deepEqual(await endedShort(t, (box) => box.dispatchEvent(new dom.window.WheelEvent('wheel', { deltaY: 120, bubbles: true }))), []);
});

test(T + "guard: a reader who presses Tab during the jump isn't pulled back", async (t) => {
  assert.deepEqual(await endedShort(t, (box) => press(box.querySelector('button'), 'Tab')), []);
});

test(T + "guard: a reader who presses a scroll key on a focused button during the jump isn't pulled back", async (t) => {
  for (const key of ['PageDown', 'PageUp', 'ArrowDown', 'ArrowUp', 'Home', 'End']) {
    assert.deepEqual(await endedShort(t, (box) => press(box.querySelector('button'), key)), [], key);
  }
  assert.deepEqual(await endedShort(t, (box) => press(box.querySelector('button'), 'a')), ['u1'], 'a key that moves nothing leaves the jump alone');
});

test(T + "guard: a reader who presses the middle mouse button during the jump isn't pulled back", async (t) => {
  const down = (button) => (box) => box.querySelector('[data-message-id]').dispatchEvent(new dom.window.MouseEvent('pointerdown', { button, bubbles: true }));
  assert.deepEqual(await endedShort(t, down(1)), []);
  assert.deepEqual(await endedShort(t, down(0)), ['u1'], 'a plain click leaves the jump alone');
});

// the-strips-count-stays-put: a jump took back whatever moved the chat next, for up to 3 seconds when nothing had to scroll.
const S = 'the-strips-count-stays-put: ';

test(S + 'a jump to a message already in place is over after a moment: a later scroll is not taken back', async (t) => {
  const c = await pick(t, TWO, 'u1');
  await tick(700);
  const box = c.host.querySelector('[role="log"]');
  box.getBoundingClientRect = () => ({ top: 0, bottom: 600, left: 0, right: 0, width: 0, height: 600 });
  c.row('u1').getBoundingClientRect = () => ({ top: -300, bottom: -100, left: 0, right: 0, width: 0, height: 200 });
  centred = [];
  // A screen reader or the browser's find scrolls: the page is told of no input.
  box.dispatchEvent(new dom.window.Event('scroll'));
  box.dispatchEvent(new dom.window.Event('scrollend'));
  await tick(250);
  assert.deepEqual(centred, []);
});

test(S + 'a message sent during the jump ends it: the chat stays with the new message', async (t) => {
  let sent = 0;
  const c = await pick(t, TWO, 'u1', { onSendMessage: async () => { sent += 1; } });
  const field = c.host.querySelector('textarea');
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(field, 'Make it blue.');
  field.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await tick();
  assert.deepEqual(await endsShort(c, () => press(field, 'Enter')), []);
  assert.equal(sent, 1);
});

test(S + 'the "Approval waiting" button during the jump ends it: the chat stays with the approval', async (t) => {
  const approval = { id: 'ap1', tool_name: 'execute_shell', details: { source: 'local_shell', tool: 'execute_shell', arguments: { command: 'ls', cwd: '/tmp' }, kwant_name: 'Quant' } };
  const c = await pick(t, TWO, 'u1', { pendingApprovals: [approval] });
  const pill = () => [...c.host.querySelectorAll('[role="status"] button')].find((b) => b.textContent.includes('Approval waiting'));
  c.host.querySelector('[data-approval-actions]').getBoundingClientRect = () => ({ top: 900, bottom: 940, left: 0, right: 0, width: 0, height: 40 });
  const box = c.host.querySelector('[role="log"]');
  // Scrolled up, so the chat doesn't follow its end.
  Object.defineProperties(box, { scrollHeight: { value: 3000 }, clientHeight: { value: 600 } });
  for (const top of [2400, 100]) { box.scrollTop = top; box.dispatchEvent(new dom.window.Event('scroll')); }
  assert.ok(await until(pill), 'the button is there');
  assert.deepEqual(await endsShort(c, () => pill().click()), []);
});

test(S + 'guard: a jump that scrolls for longer than that still lands', async (t) => {
  assert.deepEqual(await endedShort(t, async (box) => {
    for (let i = 0; i < 6; i++) { box.dispatchEvent(new dom.window.Event('scroll')); await tick(100); }
    assert.deepEqual(centred, [], 'not over while it scrolls');
  }), ['u1']);
});

test(S + 'guard: in a browser that never says the scroll is over, the jump still lands', async (t) => {
  const c = await pick(t, TWO, 'u1');
  centred = [];
  c.host.querySelector('[role="log"]').dispatchEvent(new dom.window.Event('scroll'));
  assert.deepEqual(centred, []);
  for (let i = 0; i < 70 && !centred.length; i++) await tick(50);
  assert.deepEqual(centred, ['u1']);
});

/** A jump on a page too busy to scroll: each landing moves the chat by the next of `moves`, then tells of its scroll. */
async function busyJump(t, moves) {
  const c = await pick(t, TWO, 'u1');
  const box = c.host.querySelector('[role="log"]');
  const seen = (top) => { c.row('u1').getBoundingClientRect = () => ({ top, bottom: top + 200, left: 0, right: 0, width: 0, height: 200 }); };
  box.getBoundingClientRect = () => ({ top: 0, bottom: 600, left: 0, right: 0, width: 0, height: 600 });
  seen(-5000);
  let top = 5000;
  Object.defineProperty(box, 'scrollTop', { configurable: true, get: () => top, set: (v) => { top = v; } });
  centred = [];
  c.row('u1').scrollIntoView = () => {
    const by = moves(centred.push('u1'));
    if (!by) return;
    top -= by;
    seen(200);
    // The next frame: the scroll is told while the rows still have their estimate, then they settle.
    setTimeout(() => {
      for (const type of ['scroll', 'scrollend']) box.dispatchEvent(new dom.window.Event(type));
      seen(4000);
    }, 30);
  };
  return c;
}

test(S + 'a jump on a slow page lands again when its landing moved the chat: the rows there settle after it', async (t) => {
  await busyJump(t, (n) => (n < 3 ? 900 : 0));
  assert.ok(await (async () => { for (let i = 0; i < 80 && centred.length < 3; i++) await tick(50); return centred.length === 3; })(), `landed ${centred.length} times`);
  await tick(1200);
  assert.equal(centred.length, 3, 'over once a landing moves nothing');
});

test(S + "guard: a reader who scrolls between two landings isn't pulled back", async (t) => {
  const c = await busyJump(t, () => 900);
  for (let i = 0; i < 80 && !centred.length; i++) await tick(50);
  c.host.querySelector('[role="log"]').dispatchEvent(new dom.window.WheelEvent('wheel', { deltaY: 120, bubbles: true }));
  await tick(1200);
  assert.equal(centred.length, 1);
});

test(S + 'guard: rows that never rest do not hold the chat for good', async (t) => {
  await busyJump(t, () => 900);
  for (let i = 0; i < 120 && centred.length < 8; i++) await tick(50);
  await tick(1500);
  assert.ok(centred.length >= 1 && centred.length <= 8, `landed ${centred.length} times`);
});

test(S + "a reply that streams in after a landing doesn't keep the jump waiting: no pull back once it stops", async (t) => {
  const c = await busyJump(t, (n) => (n === 1 ? 900 : 0));
  for (let i = 0; i < 80 && !centred.length; i++) await tick(50);
  const box = c.host.querySelector('[role="log"]');
  for (let i = 0; i < 24; i++) { box.dispatchEvent(new dom.window.Event('scroll')); await tick(50); }
  const n = centred.length;
  assert.ok(n >= 1, 'landed');
  await tick(900);
  assert.equal(centred.length, n, 'no landing after the last word');
});

test(S + 'while a jump runs, a reply streaming in does not take the chat back to its end', async (t) => {
  const c = await pick(t, TWO, 'u1');
  const box = c.host.querySelector('[role="log"]');
  Object.defineProperties(box, { scrollHeight: { value: 3000 }, clientHeight: { value: 600 } });
  box.scrollTop = 2300;
  const said = (streamingText) => c.draw(chat(TWO, { isStreaming: true, streamingText }));
  said('One');
  said('One two');
  await tick(50);
  assert.equal(box.scrollTop, 2300, 'the jump goes on');
  await tick(3300);
  said('One two three');
  await tick(50);
  assert.equal(box.scrollTop, 3000, 'the jump is over: the chat follows the reply again');
});

test(S + 'a jump on its way goes on when the page itself touches the end of the chat (rows above settle shorter)', async (t) => {
  const c = await pick(t, TWO, 'u1');
  const box = c.host.querySelector('[role="log"]');
  Object.defineProperties(box, { scrollHeight: { value: 3000 }, clientHeight: { value: 600 } });
  centred = [];
  for (const top of [2400, 2380, 2400]) { box.scrollTop = top; box.dispatchEvent(new dom.window.Event('scroll')); }
  await tick(1000);
  assert.ok(centred.length >= 1, 'it lands');
});

/** A jump to the last message, on screen already; 100 ms later the chat has one message more. Each landing moves the
 *  chat, and the row above, drawn anew, pushes the message back. */
async function newDuringJump(t, extra = {}) {
  const v = ui.mount(chat(TWO, extra), true);
  t.after(v.unmount);
  const box = v.host.querySelector('[role="log"]');
  const row = v.host.querySelector('[data-message-id="u2"]');
  let height = 3000;
  Object.defineProperties(box, { scrollHeight: { get: () => height }, clientHeight: { value: 600 } });
  box.getBoundingClientRect = () => ({ top: 0, bottom: 600, left: 0, right: 0, width: 0, height: 600 });
  row.getBoundingClientRect = () => ({ top: 450, bottom: 550, left: 0, right: 0, width: 0, height: 100 });
  let landings = 0;
  row.scrollIntoView = (o) => {
    if (o.behavior !== 'auto') return;
    landings += 1;
    box.scrollTop = 2000 + landings * 50;
    setTimeout(() => box.dispatchEvent(new dom.window.Event('scroll')), 20);
  };
  let lit = false;
  v.draw(chat(TWO, { ...extra, highlightMessageId: 'u2', onHighlightDone: () => { lit = true; } }));
  assert.ok(await until(() => lit), 'the jump began');
  await tick(100);
  height = 3400;
  v.draw(chat([...TWO, said('u9', 'One more thing.')], extra));
  await tick(1500);
  return { box, landings };
}

test(S + 'something new during a jump to a message already on screen: the chat shows it, and does not shake', async (t) => {
  const { box, landings } = await newDuringJump(t);
  assert.ok(landings <= 1, `landed ${landings} times`);
  assert.equal(box.scrollTop, 3400, 'at the newest message');
});

test(S + 'while a reply streams in, a jump to a message on screen goes on: the reader tapped to leave the reply', async (t) => {
  const { box, landings } = await newDuringJump(t, { isStreaming: true, streamingText: 'One two' });
  assert.ok(landings >= 1, 'it lands');
  assert.notEqual(box.scrollTop, 3400);
});

test(S + 'guard: another chat opened during a jump shows its newest message', async (t) => {
  const c = await pick(t, TWO, 'u1');
  const box = c.host.querySelector('[role="log"]');
  Object.defineProperties(box, { scrollHeight: { value: 3000 }, clientHeight: { value: 600 } });
  box.scrollTop = 100;
  c.draw(chat([said('x1', 'Hello.')], { contextKey: 'other' }));
  await tick(50);
  assert.equal(box.scrollTop, 3000);
});

test(S + 'a row above that grows after the jump leaves the message where it is', async (t) => {
  const watching = [];
  const { ResizeObserver } = globalThis;
  globalThis.ResizeObserver = class { constructor(f) { this.f = f; this.on = new Set(); watching.push(this); } observe(el) { this.on.add(el); } unobserve(el) { this.on.delete(el); } disconnect() { this.on.clear(); } };
  t.after(() => { globalThis.ResizeObserver = ResizeObserver; delete dom.window.document.elementFromPoint; });
  const c = await pick(t, TWO, 'u1');
  const box = c.host.querySelector('[role="log"]');
  const row = c.row('u1');
  const scrolled = () => box.dispatchEvent(new dom.window.Event('scroll'));
  let at = 4300; // where the message is in the chat; on screen it is at `at - scrollTop`
  Object.defineProperties(box, { scrollHeight: { value: 9000 }, clientHeight: { value: 600 } });
  box.getBoundingClientRect = () => ({ top: 0, bottom: 600, left: 0, right: 0, width: 0, height: 600 });
  row.getBoundingClientRect = () => ({ top: at - box.scrollTop, bottom: at - box.scrollTop + 200, left: 0, right: 0, width: 0, height: 200 });
  dom.window.document.elementFromPoint = () => row;
  centred = [];
  row.scrollIntoView = () => {
    centred.push('u1');
    if (box.scrollTop === at - 200) return;
    box.scrollTop = at - 200;
    setTimeout(scrolled, 30);
  };
  // The reader was at the end; the jump has gone some of the way.
  for (const top of [8400, 5000]) { box.scrollTop = top; scrolled(); }
  for (let i = 0; i < 80 && !centred.length; i++) await tick(50);
  await tick(900);
  assert.equal(at - box.scrollTop, 200, 'landed');
  at += 300;
  for (const w of watching) if (w.on.has(row)) w.f([{ target: row, contentRect: { height: 200 } }]);
  assert.equal(at - box.scrollTop, 200, 'still there');
});

/** Reduced motion jumps at once: which rows it centres, before and after rows had a moment to settle. */
async function reducedJump(t, between) {
  const { matchMedia } = dom.window;
  dom.window.matchMedia = (q) => ({ ...matchMedia(q), matches: /reduced-motion/.test(q) });
  t.after(() => { dom.window.matchMedia = matchMedia; });
  const c = await pick(t, TWO, 'answer-q1');
  const first = [...centred];
  between?.(c.host.querySelector('[role="log"]'));
  await tick(350);
  return { first, all: [...centred] };
}

test(T + 'with reduced motion the jump lands once more when the rows have settled', async (t) => {
  assert.deepEqual(await reducedJump(t), { first: ['card-q1'], all: ['card-q1', 'card-q1'] });
});

test(T + "guard: with reduced motion a reader who moved isn't pulled back", async (t) => {
  assert.deepEqual((await reducedJump(t, (box) => press(box.querySelector('button'), 'Tab'))).all, ['card-q1']);
});

test(T + 'guard: App hands the card its light', () => {
  const src = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(src, /<QuestionCard\s[^/]*?flash=\{flash\}\s*\/>/);
});

test(T + 'guard: an ordinary message lands on itself', async (t) => {
  landedOn(await pick(t, TWO, 'u1'), 'u1');
});

test(T + 'guard: the question itself, and a Needs you landing, land on the card', async (t) => {
  landedOn(await pick(t, TWO, 'card-q1', { highlightRing: true }), 'card-q1');
});

test(T + "guard: an answer whose card isn't loaded lands on its own bubble", async (t) => {
  landedOn(await pick(t, [said('u1', 'Hi.'), saved('q1', 'Friday'), card('q2', 'Monday')], 'answer-q1'), 'answer-q1');
});

test(T + "guard: in a chat that doesn't draw question cards the answer lands on its own bubble", async (t) => {
  landedOn(await pick(t, TWO, 'answer-q1', { cards: false }), 'answer-q1');
});

test(T + 'guard: an approval lands on its own card', async (t) => {
  const approval = { id: 'ap1', tool_name: 'execute_shell', details: { source: 'local_shell', tool: 'execute_shell', arguments: { command: 'ls', cwd: '/tmp' }, kwant_name: 'Quant' } };
  const c = await pick(t, TWO, 'ap1', { pendingApprovals: [approval] });
  assert.deepEqual([...new Set(centred)], ['ap1']);
  assert.equal(c.lit().length, 1);
  assert.ok(c.lit()[0].querySelector('[data-approval-card="ap1"]'));
  assert.equal(c.done(), 1);
});
