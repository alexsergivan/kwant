// user-messages-read-well (#1811): what you typed reads well. Your bubble shows code fences, `code` and links
// (literal * and _ stay as typed, never a diagram or math), folds past ~400 px with Show all / Show less, and each
// line of a message takes its own direction (dir="auto"). Phone tables keep their columns and scroll; the composer
// hint never shows at phone width.
import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html data-theme="dark"><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'DOMParser', 'XMLSerializer', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { hintLineShows } from './src/composer';
  export { richLoaders } from './src/richReply';
`);
const { React, createRoot, flushSync, MarkdownRenderer } = m;
// A stand-in mermaid (as in diagramsAndMath): records what it was asked to draw.
const drawn = [];
m.richLoaders.mermaid = async () => ({ initialize() {}, render: async (id, text) => (drawn.push(text), { svg: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"></svg>` }) });
const h = React.createElement;

const draw = (el) => {
  const div = document.createElement('div');
  document.body.appendChild(div);
  const root = createRoot(div);
  flushSync(() => root.render(el));
  return { el: div, done: () => { root.unmount(); div.remove(); } };
};
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const plain = (content) => draw(h(MarkdownRenderer, { content, plain: true }));

// ------------------------------------------------------------------ 1: plain mode

test('plain: a ```fence is the chat code block (language, Copy), with the text around it as typed', () => {
  const { el, done } = plain('Why does this fail?\n```python\ndef f(x):\n    return x * 2\n```\nThanks');
  try {
    const code = el.querySelector('pre code');
    assert.ok(code, 'the fence is a code block');
    assert.equal(code.textContent, 'def f(x):\n    return x * 2', 'indentation kept, fence lines gone');
    assert.ok([...el.querySelectorAll('button')].some((b) => b.textContent.includes('Copy')), 'with its Copy button');
    assert.match(el.textContent, /python/, 'the header names the language');
    assert.match(el.textContent, /^Why does this fail\?/);
    assert.match(el.textContent, /Thanks$/);
    assert.ok(!el.textContent.includes('```'), 'no fence marks show');
  } finally {
    done();
  }
});

test('plain: a long paste in a fence folds like a reply code block ("Show all N lines")', () => {
  const lines = Array.from({ length: 300 }, (_, i) => `line ${i + 1}`).join('\n');
  const { el, done } = plain('```\n' + lines + '\n```');
  try {
    assert.ok([...el.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Show all 300 lines'));
  } finally {
    done();
  }
});

test('plain: a ```mermaid fence and $math$ stay as typed (no diagram, no KaTeX in your own message)', async () => {
  const { el, done } = plain('```mermaid\nflowchart TD\n  A --> B\n```\nCost is $x^2$ and $$y$$');
  try {
    await settle();
    assert.deepEqual(drawn, [], 'mermaid never runs on your own message');
    assert.equal(el.querySelector('img[data-diagram]'), null, 'no diagram');
    assert.equal(el.querySelector('pre code')?.textContent, 'flowchart TD\n  A --> B', 'the source is the code block');
    assert.equal(el.querySelector('.katex'), null, 'no math');
    assert.ok(el.textContent.includes('Cost is $x^2$ and $$y$$'));
  } finally {
    done();
  }
});

test('plain: a URL is a link that opens in a new tab, without the sentence’s full stop', () => {
  const { el, done } = plain('See https://kwant.si/docs/a_b?x=1. And (https://example.com/p) too');
  try {
    const links = [...el.querySelectorAll('a')];
    assert.deepEqual(links.map((a) => a.getAttribute('href')), ['https://kwant.si/docs/a_b?x=1', 'https://example.com/p']);
    for (const a of links) {
      assert.equal(a.getAttribute('target'), '_blank');
      assert.equal(a.getAttribute('rel'), 'noopener noreferrer');
    }
    assert.equal(el.textContent, 'See https://kwant.si/docs/a_b?x=1. And (https://example.com/p) too', 'the text reads exactly as typed');
  } finally {
    done();
  }
});

test('plain: literal * and _ (and #, lists, HTML, [a](b)) stay exactly as typed', () => {
  const typed = '# not a heading\n2 * 3 * 4 = 24, my_var_name and *really* __this__\n- one\n1. two\n<b>bold?</b> [x](javascript:alert(1))';
  const { el, done } = plain(typed);
  try {
    assert.equal(el.textContent, typed);
    for (const tag of ['strong', 'em', 'h1', 'ul', 'ol', 'li', 'b', 'a']) assert.equal(el.querySelector(tag), null, `no <${tag}>`);
    const body = el.querySelector('[dir="auto"]');
    assert.match(body.className, /whitespace-pre-wrap/, 'line breaks and spaces kept');
  } finally {
    done();
  }
});

test('plain: `inline code` is the inline code pill; @mentions keep their chip', () => {
  const { el, done } = plain('Run `npm test -- --x=*y*` please @Quant');
  try {
    const code = el.querySelector('code');
    assert.equal(code.textContent, 'npm test -- --x=*y*');
    assert.match(code.className, /font-mono/);
    assert.ok([...el.querySelectorAll('span')].some((s) => s.textContent === '@Quant' && /text-sky-400/.test(s.className)));
    assert.equal(el.textContent, 'Run npm test -- --x=*y* please @Quant');
  } finally {
    done();
  }
});

// ------------------------------------------------------------------ dir="auto"

test('dir: every line of your message takes its own direction; code stays left to right', () => {
  const { el, done } = plain('مرحبا، كيف حالك؟\nשלום\n```\nx = 1\n```');
  try {
    const body = el.querySelector('div[dir="auto"]');
    assert.ok(body, 'the text has dir="auto"');
    assert.match(body.className, /\[unicode-bidi:plaintext\]/, 'each line on its own (an English line after an Arabic one)');
    assert.equal(el.querySelector('pre').closest('[dir]').getAttribute('dir'), 'ltr', 'the code block stays LTR');
  } finally {
    done();
  }
});

test('dir: in a bot reply each paragraph, item, heading and cell takes its own direction; the reply as a whole stays put', () => {
  const { el, done } = draw(h(MarkdownRenderer, { content: 'بالتأكيد.\n\nAnd in English:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n' }));
  try {
    const root = el.querySelector('.markdown-content');
    assert.ok(root.className.includes('[&_:is(p,li,h1,h2,h3,h4,th,td,blockquote)]:[unicode-bidi:plaintext]'), 'per block (what dir="auto" does, per paragraph)');
    assert.equal(root.getAttribute('dir'), null, 'not dir="auto" on the reply: an Arabic first line must not flip the English text or the table');
    assert.equal(el.querySelector('p').getAttribute('class'), 'mb-3 last:mb-0 leading-relaxed', 'blocks themselves unchanged');
  } finally {
    done();
  }
});

// ------------------------------------------------------------------ 2: collapse

test('collapse: a bubble over ~400 px folds with Show all; Show less folds it again', async () => {
  // Its own bundle (with its own React), so the other tests still run where BubbleFold doesn't exist yet.
  const f = await loadBundled(`
    export { default as React } from 'react';
    export { createRoot } from 'react-dom/client';
    export { flushSync } from 'react-dom';
    export * from './src/components/BubbleFold';
  `);
  const { BubbleFold, FOLD_PX, bubbleFolds } = f;
  const fh = f.React.createElement;
  const fdraw = (el) => {
    const div = document.createElement('div');
    document.body.appendChild(div);
    const root = f.createRoot(div);
    f.flushSync(() => root.render(el));
    return { el: div, done: () => { root.unmount(); div.remove(); } };
  };
  assert.equal(FOLD_PX, 400);
  assert.equal(bubbleFolds(470), false, 'only a little taller: shown whole');
  assert.equal(bubbleFolds(11600), true);
  const desc = Object.getOwnPropertyDescriptor(dom.window.HTMLElement.prototype, 'scrollHeight');
  let height = 11600;
  Object.defineProperty(dom.window.HTMLElement.prototype, 'scrollHeight', { configurable: true, get: () => height });
  try {
    const { el, done } = fdraw(fh(BubbleFold, null, fh('div', null, 'line\n'.repeat(300))));
    try {
      const box = el.querySelector('[data-bubble-fold]');
      assert.equal(box.getAttribute('data-bubble-fold'), 'folded');
      assert.match(box.className, /max-h-\[25rem\]/, 'shows the first 400 px');
      assert.match(box.className, /overflow-hidden/);
      const btn = el.querySelector('button[data-bubble-fold-toggle]');
      assert.equal(btn.textContent.trim(), 'Show all');
      assert.equal(btn.getAttribute('aria-expanded'), 'false');
      assert.equal(btn.getAttribute('aria-controls'), box.id, 'the button names what it opens');
      f.flushSync(() => btn.click());
      assert.equal(box.getAttribute('data-bubble-fold'), 'open');
      assert.doesNotMatch(box.className ?? '', /max-h/);
      assert.equal(btn.textContent.trim(), 'Show less');
      assert.equal(btn.getAttribute('aria-expanded'), 'true');
      f.flushSync(() => btn.click());
      assert.equal(box.getAttribute('data-bubble-fold'), 'folded');
    } finally {
      done();
    }
    // A link past the fold is a tab stop: focusing it opens the bubble instead of hiding the focus (WCAG 2.4.11).
    const linked = fdraw(fh(BubbleFold, null, fh('div', null, 'line\n'.repeat(300), fh('a', { href: 'https://example.com' }, 'past the fold'))));
    try {
      const box = linked.el.querySelector('[data-bubble-fold]');
      assert.equal(box.getAttribute('data-bubble-fold'), 'folded');
      f.flushSync(() => linked.el.querySelector('a').focus());
      assert.equal(box.getAttribute('data-bubble-fold'), 'open', 'focus inside opens it');
      assert.equal(linked.el.querySelector('button[data-bubble-fold-toggle]').getAttribute('aria-expanded'), 'true');
    } finally {
      linked.done();
    }
    height = 120;
    const short = fdraw(fh(BubbleFold, null, fh('div', null, 'Hi')));
    try {
      assert.equal(short.el.querySelector('button'), null, 'a short message has no button');
      assert.equal(short.el.querySelector('[data-bubble-fold]'), null);
    } finally {
      short.done();
    }
  } finally {
    if (desc) Object.defineProperty(dom.window.HTMLElement.prototype, 'scrollHeight', desc);
    else delete dom.window.HTMLElement.prototype.scrollHeight;
  }
});

test('collapse: focus on a Copy already in view leaves the bubble folded; one past the fold opens it', async () => {
  // bubble-fold-copy-stays-folded: clicking a visible Copy focuses it, and that must not unfold the whole message.
  const f = await loadBundled(`
    export { default as React } from 'react';
    export { createRoot } from 'react-dom/client';
    export { flushSync } from 'react-dom';
    export * from './src/components/BubbleFold';
  `);
  const fh = f.React.createElement;
  const proto = dom.window.HTMLElement.prototype;
  const hDesc = Object.getOwnPropertyDescriptor(proto, 'scrollHeight');
  const rDesc = Object.getOwnPropertyDescriptor(dom.window.Element.prototype, 'getBoundingClientRect');
  Object.defineProperty(proto, 'scrollHeight', { configurable: true, get: () => 11600 });
  // jsdom has no layout: the fold box shows 0..400 px, and each button says where it sits.
  dom.window.Element.prototype.getBoundingClientRect = function () {
    const top = this.hasAttribute('data-bubble-fold') ? 0 : Number(this.getAttribute('data-top') ?? 0);
    const bottom = this.hasAttribute('data-bubble-fold') ? 400 : top + 28;
    return { top, bottom, left: 0, right: 300, width: 300, height: bottom - top, x: 0, y: top };
  };
  const draw = (top) => {
    const div = document.createElement('div');
    document.body.appendChild(div);
    const root = f.createRoot(div);
    f.flushSync(() => root.render(fh(f.BubbleFold, null, fh('div', null, 'line\n'.repeat(300), fh('button', { type: 'button', 'data-top': top }, 'Copy')))));
    return { el: div, done: () => { root.unmount(); div.remove(); } };
  };
  try {
    const seen = draw(40);
    try {
      const box = seen.el.querySelector('[data-bubble-fold]');
      assert.equal(box.getAttribute('data-bubble-fold'), 'folded');
      f.flushSync(() => seen.el.querySelector('button[data-top]').focus());
      assert.equal(box.getAttribute('data-bubble-fold'), 'folded', 'a Copy in the visible part keeps the bubble folded');
      assert.equal(seen.el.querySelector('button[data-bubble-fold-toggle]').getAttribute('aria-expanded'), 'false');
    } finally {
      seen.done();
    }
    const past = draw(900);
    try {
      const box = past.el.querySelector('[data-bubble-fold]');
      f.flushSync(() => past.el.querySelector('button[data-top]').focus());
      assert.equal(box.getAttribute('data-bubble-fold'), 'open', 'a Copy past the fold opens it (WCAG 2.4.11)');
    } finally {
      past.done();
    }
    const faded = draw(340);
    try {
      const box = faded.el.querySelector('[data-bubble-fold]');
      f.flushSync(() => faded.el.querySelector('button[data-top]').focus());
      assert.equal(box.getAttribute('data-bubble-fold'), 'open', 'one under the fade at the bottom reads as hidden: it opens');
    } finally {
      faded.done();
    }
  } finally {
    if (hDesc) Object.defineProperty(proto, 'scrollHeight', hDesc);
    else delete proto.scrollHeight;
    Object.defineProperty(dom.window.Element.prototype, 'getBoundingClientRect', rDesc);
  }
});

test('wiring: your bubble is the plain renderer inside BubbleFold, not raw text', () => {
  const src = fs.readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(src, /<BubbleFold>\s*<MarkdownRenderer content=\{msg\.text\} plain \/>\s*<\/BubbleFold>/);
  assert.doesNotMatch(src, /whitespace-pre-wrap break-words">\{renderFormattedText\(msg\.text\)\}/);
});

// ------------------------------------------------------------------ 3: phone tables

test('tables: below sm a cell keeps 120 px, so a wide table scrolls (and shows its fade) instead of squeezing', () => {
  const { el, done } = draw(h(MarkdownRenderer, { content: '| Name | Status | Owner | Due |\n|---|---|---|---|\n| a | b | c | d |\n' }));
  try {
    for (const cell of el.querySelectorAll('th, td')) {
      assert.match(cell.className, /(^| )min-w-\[120px\]( |$)/, cell.tagName);
      assert.match(cell.className, /(^| )sm:min-w-0( |$)/, `${cell.tagName}: desktop unchanged`);
    }
    assert.match(el.querySelector('table').className, /text-start/, 'header text starts on the reading side');
  } finally {
    done();
  }
});

// ------------------------------------------------------------------ 4: composer hint

test('hint: the composer hint never shows at phone width, mouse or touch', () => {
  assert.equal(m.hintLineShows({ phone: true, touch: false, learned: false }), false, 'a narrow mouse window (390 px)');
  assert.equal(m.hintLineShows({ phone: true, touch: true, learned: false }), false);
  assert.equal(m.hintLineShows({ phone: false, touch: false, learned: false }), true, 'desktop until the first send');
  assert.equal(m.hintLineShows({ phone: false, touch: true, learned: false }), true, 'a wide touch screen');
});
