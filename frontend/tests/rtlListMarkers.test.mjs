// rtl-list-markers: in a right-to-left list the bullets and numbers sit on the right, next to the text (Mira's
// follow-up (b) in user-messages-read-well/design-check.md). jsdom lays nothing out, so this checks what the browser
// decides from: dir="auto" on the list and an indent on its start side. The marker's side itself is in the PR's shots.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/' });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'localStorage', 'sessionStorage']) {
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const { React, renderToStaticMarkup, MarkdownRenderer } = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
`);
const draw = (content) => new JSDOM(renderToStaticMarkup(React.createElement(MarkdownRenderer, { content }))).window.document;
const followsItsText = (list, what) => {
  assert.equal(list.getAttribute('dir'), 'auto', `${what}: the side follows its own text`);
  assert.ok(list.classList.contains('ps-5'), `${what}: the indent is on the start side`);
  assert.ok(!list.classList.contains('pl-5'), `${what}: not always on the left`);
};

test('a bulleted list takes its direction from its text, with its indent on that side', () => {
  const ul = draw('- مرحبا\n- كيف حالك؟\n').querySelector('ul');
  followsItsText(ul, 'bullets');
  assert.ok(ul.classList.contains('list-disc'));
});

test('a numbered list does too, and one that starts at 3 still starts at 3', () => {
  const ol = draw('3. שלום\n4. מה שלומך?\n').querySelector('ol');
  followsItsText(ol, 'numbers');
  assert.ok(ol.classList.contains('list-decimal'));
  assert.equal(ol.getAttribute('start'), '3');
});

test('a nested list takes its own direction, apart from the list around it', () => {
  const doc = draw('- مرحبا\n  1. First step\n  2. Second step\n- شكرا\n');
  followsItsText(doc.querySelector('ul'), 'outer');
  followsItsText(doc.querySelector('ul > li > ol'), 'nested');
});

test('a formula or a table inside the list still reads left to right', () => {
  const doc = draw('- الجدول:\n\n  | A | B |\n  |---|---|\n  | 1 | 2 |\n');
  const ul = doc.querySelector('ul');
  assert.ok(ul.querySelector('li .kw-wide table'), 'the table sits in the box the rule names');
  assert.ok(ul.classList.contains('[&_:is(.katex,.kw-wide)]:[direction:ltr]'));
});

test('a task list has no markers, so it stays as it was', () => {
  for (const [md, tag] of [['- [x] مرحبا\n- [ ] شكرا\n', 'ul'], ['1. [x] مرحبا\n2. [ ] شكرا\n', 'ol']]) {
    const list = draw(md).querySelector(tag);
    assert.equal(list.getAttribute('dir'), null, tag);
    assert.ok(list.classList.contains('list-none') && list.classList.contains('pl-1'), tag);
    assert.equal(list.querySelectorAll('input[type=checkbox]').length, 2, tag);
  }
});
