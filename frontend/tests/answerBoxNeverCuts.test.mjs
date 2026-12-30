// answer-box-never-cuts: a long answer typed or pasted into a bot's question stays whole in the box; over the
// limit the card counts it, says why and holds Send. Enter that belongs to a word being built sends nothing.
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
  export { answerTextError } from './src/questions';
`);

const LINE = 'Answers are at most 2000 characters.';
const settle = () => new Promise((r) => setTimeout(r, 20));

function card(t, { onAnswer = async () => {} } = {}) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  const calls = [];
  m.flushSync(() => root.render(m.React.createElement(m.QuestionCard, {
    meta: { kind: 'ask_user', question_id: 'q1', question: 'What does the log say?', choices: ['Nothing', 'An error'], status: 'open', answer: null },
    messageId: 'm1', kwantName: 'Quant', waiting: true,
    onAnswer: async (id, a) => { calls.push([id, a]); return onAnswer(id, a); },
    onDismiss: async () => {},
  })));
  t.after(() => { root.unmount(); host.remove(); });
  const box = () => host.querySelector('textarea');
  const setValue = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set;
  return {
    calls,
    box,
    send: () => host.querySelector('button[aria-label="Send answer"]'),
    counter: () => host.querySelector('[data-answer-counter]')?.textContent ?? null,
    alert: () => host.querySelector('[role="alert"]'),
    choice: (label) => [...host.querySelectorAll('[aria-label="Choices"] button')].find((b) => b.textContent === label),
    // As a browser does it: a maxlength on the box cuts what a person types or pastes.
    paste(text) {
      const max = box().maxLength;
      setValue.call(box(), max >= 0 ? text.slice(0, max) : text);
      m.flushSync(() => box().dispatchEvent(new dom.window.Event('input', { bubbles: true })));
    },
    /** Returns true when kwant left the key to the browser. */
    key(init = {}) {
      const e = new dom.window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true, ...init });
      let left;
      m.flushSync(() => { left = box().dispatchEvent(e); });
      return left;
    },
  };
}

const T = 'answer-box-never-cuts: ';

test(T + '2,001 pasted characters all stay in the box, with a counter, and nothing is sent', async (t) => {
  const c = card(t);
  const log = 'x'.repeat(2000) + '!';
  c.paste(log);
  assert.equal(c.box().value, log);
  assert.equal(c.counter(), '2,001 / 2,000');
  assert.equal(c.send().disabled, true);
  c.key();
  await settle();
  assert.equal(c.calls.length, 0);
  assert.equal(c.box().value, log, 'Enter keeps the text');
});

test(T + 'one character less and the counter goes, and the answer goes out whole', async (t) => {
  const c = card(t);
  const log = 'x'.repeat(2000) + '!';
  c.paste(log);
  assert.equal(c.counter(), '2,001 / 2,000');
  c.key();
  c.paste(log.slice(1));
  assert.equal(c.counter(), null);
  assert.equal(c.alert(), null, 'the line goes too');
  assert.equal(c.send().disabled, false);
  m.flushSync(() => c.send().click());
  await settle();
  assert.deepEqual(c.calls, [['q1', { text: log.slice(1) }]]);
});

test(T + 'the line says why once and is not said again on every key', (t) => {
  const c = card(t);
  c.paste('x'.repeat(2001));
  const line = c.alert();
  assert.equal(line?.textContent, LINE);
  assert.equal(c.box().getAttribute('aria-describedby'), line.id);
  const changes = new dom.window.MutationObserver(() => {});
  changes.observe(line.parentElement, { childList: true, characterData: true, subtree: true, attributes: true });
  c.paste('x'.repeat(2002));
  c.key();
  c.paste('x'.repeat(2003));
  assert.equal(c.counter(), '2,003 / 2,000');
  assert.equal(c.alert(), line, 'the same element');
  assert.equal(changes.takeRecords().length, 0, 'nothing in it changed');
  assert.equal(document.querySelector('[data-answer-counter]').getAttribute('aria-hidden'), 'true');
});

test(T + 'characters are counted as the server counts them: an emoji is one, spaces at the ends are none', async (t) => {
  const c = card(t);
  c.paste('🙂'.repeat(2001));
  assert.equal(c.counter(), '2,001 / 2,000');
  const fits = '🙂'.repeat(2000);
  c.paste(`  ${fits}\n`);
  assert.equal(c.counter(), null);
  assert.equal(m.answerTextError(fits), null);
  c.key();
  await settle();
  assert.deepEqual(c.calls, [['q1', { text: fits }]]);
});

test(T + 'a failed choice still says so while the box is over the limit', async (t) => {
  const c = card(t, { onAnswer: async () => "Couldn't send your answer: offline" });
  c.paste('x'.repeat(2001));
  m.flushSync(() => c.choice('Nothing').click());
  await settle();
  assert.equal(c.alert()?.textContent, "Couldn't send your answer: offline");
  assert.equal(c.counter(), '2,001 / 2,000', 'and the text is still there');
  c.paste('x'.repeat(2002));
  assert.equal(c.alert()?.textContent, LINE);
});

test(T + 'Enter while a word is being built (isComposing) sends nothing', async (t) => {
  const c = card(t);
  c.paste('にほん');
  assert.equal(c.key({ isComposing: true }), true, 'the key is left to the keyboard');
  await settle();
  assert.equal(c.calls.length, 0);
  assert.equal(c.box().value, 'にほん');
});

test(T + 'the same Enter in Safari (keyCode 229) sends nothing', async (t) => {
  const c = card(t);
  c.paste('にほん');
  assert.equal(c.key({ keyCode: 229 }), true, 'the key is left to the keyboard');
  await settle();
  assert.equal(c.calls.length, 0);
  assert.equal(c.box().value, 'にほん');
});

test(T + 'guard: a normal Enter sends once', async (t) => {
  const c = card(t);
  c.paste('EU please');
  assert.equal(c.key({ keyCode: 13 }), false);
  await settle();
  assert.deepEqual(c.calls, [['q1', { text: 'EU please' }]]);
});

test(T + 'guard: Shift+Enter is left to the browser, which adds a line', async (t) => {
  const c = card(t);
  c.paste('EU please');
  assert.equal(c.key({ shiftKey: true, keyCode: 13 }), true);
  await settle();
  assert.equal(c.calls.length, 0);
});

test(T + 'guard: exactly 2,000 characters go out whole, with no counter', async (t) => {
  const c = card(t);
  const log = 'x'.repeat(1999) + '!';
  c.paste(log);
  assert.equal(c.counter(), null);
  assert.equal(c.alert(), null);
  c.key();
  await settle();
  assert.deepEqual(c.calls, [['q1', { text: log }]]);
});

test(T + 'guard: a choice button answers with its choice', async (t) => {
  const c = card(t);
  m.flushSync(() => c.choice('An error').click());
  await settle();
  assert.deepEqual(c.calls, [['q1', { choice: 1 }]]);
});
