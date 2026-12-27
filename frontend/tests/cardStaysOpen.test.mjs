// review-card-takes-a-question: "which ones?" on a review's card gets its answer in the chat, and the card waits on.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'getComputedStyle']) {
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { QuestionCard } from './src/components/QuestionCard';
`);
const settle = () => new Promise((r) => setTimeout(r, 20));

/** Types `text` on an open card whose answer comes back as `outcome`. */
async function typed(t, text, outcome) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  m.flushSync(() => root.render(m.React.createElement(m.QuestionCard, {
    meta: { kind: 'ask_user', question_id: 'q1', question: 'Code review still found 2 things to fix', choices: ['Fix it', 'Don’t fix it'], status: 'open', answer: null },
    messageId: 'm1', kwantName: 'Ann', waiting: false, onAnswer: async () => outcome, onDismiss: async () => {},
  })));
  t.after(() => { root.unmount(); host.remove(); });
  const box = host.querySelector('textarea');
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(box, text);
  m.flushSync(() => box.dispatchEvent(new dom.window.Event('input', { bubbles: true })));
  host.querySelector('button[aria-label="Send answer"]').click();
  await settle();
  return host;
}

test('a card the server kept open keeps its choices and an empty box', async (t) => {
  const host = await typed(t, 'which ones?', { stillOpen: true });
  assert.equal(host.querySelector('[data-question-card]').dataset.questionCard, 'open');
  assert.equal(host.querySelector('textarea').value, '');
  assert.deepEqual([...host.querySelectorAll('[aria-label="Choices"] button')].map((b) => [b.textContent, b.disabled]), [['Fix it', false], ['Don’t fix it', false]]);
  assert.equal(host.querySelector('[role="alert"]'), null);
});

test('an answer that counts still closes the card', async (t) => {
  const host = await typed(t, 'cover the retry', undefined);
  assert.equal(host.querySelector('[data-question-card]').dataset.questionCard, 'closed');
});
