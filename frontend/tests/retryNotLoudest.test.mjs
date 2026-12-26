// A bot was cut off while sending something and nobody knows whether it went out. The strip says to check first, so
// Retry, which would send it again, isn't the filled button, and the hint says which button is for which answer.
// Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'getComputedStyle']) {
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.window.matchMedia = (q) => ({ matches: q.includes('prefers-reduced-motion'), media: q, addEventListener() {}, removeEventListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { CHECK_FIRST } from './src/askHere';
`);
const h = m.React.createElement;

// The two real sentences, word for word: `outward_line` (src/server/restart_resume.rs) and `ask_line` for
// `Exit::Outward` (src/server/busy_retry.rs).
const RESTART = (n) => `${n}'s reply was cut off when kwant restarted, in the middle of sending a message on Slack, which may already have gone out. kwant won't run it again by itself. Check whether it went out, then tell ${n} in the chat whether to do it again.`;
const BUSY = (n) => `${n}'s browser step \`browser_act\` failed because the browser was busy, and it may reach outside (a send, a post, a payment), so kwant won't run it again by itself. Check whether it went through, then tell ${n} in the chat whether to do it again.`;
const LONG = "Professor Maximilian O'Neil-Featherstone";

const item = (over = {}) => ({ kind: 'stopped', id: 'w1', kwant_id: 'ann', kwant_name: 'Ann', title: 'Ann stopped.', summary: 'Ann stopped.', status: 'open',
  timestamp: '2026-12-26T12:00:00Z', message_id: 'm1', retry: null, link: { thread_id: null, channel_id: null, direct_kwant_id: 'ann' }, ...over });
const marked = (sentence = RESTART, name = 'Ann', over = {}) => item({ kwant_name: name, title: sentence(name), summary: sentence(name), check_question: true, ...over });

/** The strip on screen for one item; `t` unmounts it at the end. */
function strip(t, it, props = {}) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  t.after(() => { root.unmount(); host.remove(); });
  m.flushSync(() => root.render(h(m.NeedsYouStrip, { asks: [it], onAction: () => {}, onDismiss: async () => {}, ...props })));
  return {
    action: () => host.querySelector('[data-strip-action]'),
    dismiss: () => host.querySelector('[data-strip-dismiss]'),
    buttons: () => [...host.querySelectorAll('[data-strip-buttons] button')],
    hint: () => host.querySelector('[data-strip-hint]').textContent,
  };
}
const filled = (b) => b.classList.contains('kw-btn-primary');
const outlined = (b) => b.classList.contains('kw-btn-ghost');
const settle = () => new Promise((r) => setTimeout(r, 5));

test('something to check first: Retry is outlined like Mark handled, on desktop and on a phone', (t) => {
  for (const sentence of [RESTART, BUSY]) {
    for (const phone of [false, true]) {
      const s = strip(t, marked(sentence), { phone });
      assert.ok(outlined(s.dismiss()));
      assert.ok(outlined(s.action()) && !filled(s.action()), `phone: ${phone}`);
    }
  }
});

test('something to check first: the hint says when to mark it handled and when to press Retry', (t) => {
  for (const sentence of [RESTART, BUSY]) {
    for (const name of ['Ann', 'Dr. Ann', LONG]) {
      assert.equal(strip(t, marked(sentence, name)).hint(), `If it went through, mark it handled. If not, Retry sends your last message to ${name} again.`);
    }
  }
});

test('something to check first that can’t be cleared: the hint names no Mark handled, and Retry is still outlined', (t) => {
  const s = strip(t, marked(RESTART, 'Ann', { dismissable: false }));
  assert.equal(s.dismiss(), null);
  assert.equal(s.hint(), 'If it didn’t go through, Retry sends your last message to Ann again.');
  assert.ok(outlined(s.action()) && !filled(s.action()));
});

test('Retry stays outlined while it is sending and once it is sent', async (t) => {
  const s = strip(t, marked(), { sentWaitMs: 20 });
  s.action().click();
  await settle();
  assert.equal(s.action().textContent, 'Retrying…');
  assert.ok(outlined(s.action()) && !filled(s.action()));
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(s.action().textContent, 'Retry');
  assert.equal(s.hint(), 'Sent. This clears once Ann answers.');
  assert.ok(outlined(s.action()) && !filled(s.action()));
});

test('guard: the marked item keeps its buttons’ order, words, names and size', (t) => {
  for (const phone of [false, true]) {
    const s = strip(t, marked(), { phone });
    assert.deepEqual(s.buttons().map((b) => b.textContent), ['Mark handled', 'Retry']);
    assert.deepEqual(s.buttons().map((b) => b.getAttribute('aria-label')), ['Mark handled. Hides this, doesn’t answer Ann.', 'Retry Ann’s reply']);
    for (const b of s.buttons()) assert.ok(b.classList.contains(phone ? 'h-11' : 'h-8'));
    assert.equal(s.action().classList.contains('flex-[1.4]'), phone);
    assert.equal(s.action().getAttribute('aria-describedby'), 'needs-you-line-w1 needs-you-hint-w1');
  }
});

test('guard: an ordinary stop, and one from an older server, keep the filled Retry and its hint', (t) => {
  for (const over of [{}, { check_question: false }, { title: RESTART('Ann'), summary: RESTART('Ann') }]) {
    const s = strip(t, item(over));
    assert.ok(filled(s.action()) && !outlined(s.action()));
    assert.equal(s.action().textContent, 'Retry');
    assert.equal(s.hint(), 'Retry sends your last message to Ann again.');
  }
});

test('guard: every other button keeps its filled look and its hint', (t) => {
  const rows = [
    [item({ kind: 'delegation', status: 'failed', task_id: 't1', action: 'retry' }), 'Retry', 'Retry runs it again from the start.'],
    [item({ retry: { type: 'continue' } }), 'Continue', 'Continue picks up where Ann stopped. Nothing is sent again.'],
    [item({ retry: { type: 'approval', approval_id: 'a1' } }), 'Ask again', 'Ask again starts a new turn. Nothing runs until you say yes.'],
    [item({ kind: 'approval' }), 'Go to the approval', 'Allow or Deny it on the card in the chat.'],
    [item({ kind: 'routine_run', status: 'error', routine_id: 'r1', summary: 'It stopped.' }), 'Run again', 'Run it again here, or mark it handled once it’s done.'],
    [item({ kind: 'routine_run', status: 'error', routine_id: 'r1', summary: m.CHECK_FIRST }), 'Run again', 'It may have sent, posted or paid for something. If it went through, mark it handled. If not, run it again here.'],
    // Marked, but its button isn't Retry
    [item({ check_question: true, retry: { type: 'continue' } }), 'Continue', 'Continue picks up where Ann stopped. Nothing is sent again.'],
  ];
  for (const [it, label, hint] of rows) {
    const s = strip(t, it);
    assert.equal(s.action().textContent, label);
    assert.ok(filled(s.action()) && !outlined(s.action()), label);
    assert.equal(s.hint(), hint);
  }
});

test('guard: a marked item whose button switched keeps the filled button, also as Open in Inbox', async (t) => {
  const s = strip(t, marked(), { onDismiss: async () => ({ use: 'answer' }), onShow: () => false });
  s.dismiss().click();
  await settle();
  assert.equal(s.action().textContent, 'Go to the question');
  assert.ok(filled(s.action()));
  assert.equal(s.hint(), 'This one clears when you answer it on its card.');
  s.action().click();
  await settle();
  assert.equal(s.action().textContent, 'Open in Inbox');
  assert.ok(filled(s.action()));
  assert.equal(s.hint(), 'Its card isn’t in this chat anymore.');
});
