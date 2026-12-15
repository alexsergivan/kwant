// code-line-scroll-cue (Radar's sweep 48, Mira's note in chat-column-760/design-check.md:40-41).
// A code block whose long line scrolls sideways shows the same right-edge fade a wide table does
// (tableScrollCue.test.mjs): while there is more to the right, gone at the end, none when it fits.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};

// jsdom has no layout. A scroller is as wide as the host the test sets; its content is 8 px per character
// of its longest line plus 28 px of padding, so a 240-character line overflows a phone and a short one fits.
// code-cue-above-scrollbar: a classic (always shown) scrollbar makes the scroller taller than its client area by
// host.bar px; an overlay scrollbar (the default here) takes none.
const host = { width: 356, bar: 0 };
const CH = 8;
const left = new WeakMap();
const proto = g.window.HTMLElement.prototype;
const scroller = (el) => el.classList.contains('overflow-x-auto');
const longest = (el) => Math.max(0, ...(el.textContent || '').split('\n').map((l) => l.length));
Object.defineProperty(proto, 'clientWidth', { configurable: true, get() { return scroller(this) ? host.width : 0; } });
Object.defineProperty(proto, 'scrollWidth', { configurable: true, get() { return scroller(this) ? Math.max(host.width, longest(this) * CH + 28) : 0; } });
Object.defineProperty(proto, 'clientHeight', { configurable: true, get() { return scroller(this) ? 120 : 0; } });
Object.defineProperty(proto, 'offsetHeight', { configurable: true, get() { return scroller(this) ? 120 + host.bar : 0; } });
Object.defineProperty(proto, 'scrollLeft', { configurable: true, get() { return left.get(this) ?? 0; }, set(v) { left.set(this, v); } });
const observers = new Set();
g.ResizeObserver = g.window.ResizeObserver = class {
  constructor(cb) { this.cb = cb; this.els = []; }
  observe(el) { this.els.push(el); observers.add(this); }
  disconnect() { observers.delete(this); }
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { CodeBlock } from './src/components/CodeBlock';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
`);
const { React, createRoot } = m;
const h = React.createElement;
g.IS_REACT_ACT_ENVIRONMENT = false;

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  host.width = 356;
  host.bar = 0;
});
async function mount(el) {
  const div = document.createElement('div');
  document.body.appendChild(div);
  const root = createRoot(div);
  root.render(el);
  await settle();
  const v = { host: div, render: async (next) => { root.render(next); await settle(); }, done: () => { root.unmount(); div.remove(); } };
  mounted.add(v);
  return v;
}

// One 240-character shell line: far wider than a 390 px phone and wider than the 760 px column.
const LONG = `curl -sS -X POST https://api.example.com/v1/projects/demo/builds -H 'Content-Type: application/json' -d '{"branch":"main","env":"staging","notify":true}' | jq '.build.id, .build.status, .build.url'`.padEnd(240, ' --verbose').slice(0, 240);
const SHORT = 'npm run build';

const cue = (el) => el.querySelectorAll('[data-scroll-cue]');
const preOf = (el) => el.querySelector('pre');
const scrollTo = async (el, x) => {
  el.scrollLeft = x;
  el.dispatchEvent(new Event('scroll'));
  await settle();
};
const resize = async () => {
  for (const o of observers) o.cb([], o);
  await settle();
};

test('a 240-character line in a narrow block shows one right-edge fade, the table’s own, as a cue only', async () => {
  assert.equal(LONG.length, 240);
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: LONG }));
  const pre = preOf(v.host);
  assert.equal(cue(v.host).length, 1, 'one fade while the line goes on to the right');
  const fade = cue(v.host)[0];
  assert.equal(fade.getAttribute('aria-hidden'), 'true', 'not read out');
  assert.match(fade.className, /\bpointer-events-none\b/, 'never in the way of a tap, a scroll or a text selection');
  assert.match(fade.className, /\babsolute\b/);
  assert.match(fade.className, /\btop-0\b/);
  assert.match(fade.className, /\bright-0\b/);
  assert.match(fade.className, /\bw-8\b/, 'the table fade’s width');
  assert.match(fade.className, /\bbg-gradient-to-l\b.*\bfrom-zinc-950\b/, 'the block’s own background token, no hex');
  assert.doesNotMatch(fade.className, /#[0-9a-f]{3,6}/i);
  assert.doesNotMatch(fade.className, /\brounded/, 'the outer box already clips the corners');
  assert.equal(fade.parentElement, pre.parentElement, 'a sibling of the pre, so it stays at the right edge while the line scrolls');
  assert.match(pre.parentElement.className, /\brelative\b/);
  // The pre itself is unchanged: still the focusable, labelled region that scrolls.
  assert.equal(pre.getAttribute('tabindex'), '0');
  assert.equal(pre.getAttribute('role'), 'region');
  assert.equal(pre.getAttribute('aria-label'), 'Code, 1 line');
  assert.match(pre.className, /\boverflow-x-auto\b/);
});

test('the fade goes once the line is scrolled to its end, and comes back when scrolled left', async () => {
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: LONG }));
  const pre = preOf(v.host);
  const end = pre.scrollWidth - pre.clientWidth;
  await scrollTo(pre, Math.round(end / 2));
  assert.equal(cue(v.host).length, 1, 'still more to the right');
  await scrollTo(pre, end);
  assert.equal(cue(v.host).length, 0, 'at the end: no fade');
  await scrollTo(pre, end - 0.5);
  assert.equal(cue(v.host).length, 0, 'within a pixel of the end counts as the end');
  await scrollTo(pre, 0);
  assert.equal(cue(v.host).length, 1, 'back at the start: the fade again');
});

test('a short line that fits has no fade, and the block looks as before', async () => {
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: SHORT }));
  assert.equal(cue(v.host).length, 0);
  const pre = preOf(v.host);
  assert.equal(pre.parentElement.className, 'relative');
  assert.equal(pre.parentElement.children.length, 1, 'nothing beside the pre');
});

test('the fade follows a resize and streamed text: wider window loses it, a line that grows gets it', async () => {
  host.width = 2400;
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: LONG }));
  assert.equal(cue(v.host).length, 0, 'a window wide enough for the whole line: none');
  host.width = 356;
  await resize();
  assert.equal(cue(v.host).length, 1, 'narrowed to a phone: the fade');
  host.width = 2400;
  await resize();
  assert.equal(cue(v.host).length, 0, 'wide again: none');
  // A streamed reply: the line grows inside the same pre without the pre resizing.
  host.width = 356;
  await v.render(h(m.CodeBlock, { language: 'bash', value: SHORT }));
  await resize();
  assert.equal(cue(v.host).length, 0);
  await v.render(h(m.CodeBlock, { language: 'bash', value: LONG }));
  const code = preOf(v.host).querySelector('code');
  assert.ok([...observers].some((o) => o.els.includes(code)), 'the code inside the pre is watched too');
  await resize();
  assert.equal(cue(v.host).length, 1, 'the line grew past the edge: the fade');
});

test('a folded long block can show both the bottom fade and the right fade', async () => {
  const value = [LONG, ...Array.from({ length: 30 }, (_, i) => `line ${i + 2}`)].join('\n');
  const v = await mount(h(m.CodeBlock, { language: 'text', value }));
  assert.equal(cue(v.host).length, 1);
  assert.equal(v.host.querySelectorAll('.bg-gradient-to-t.from-zinc-950').length, 1, 'the fold fade is unchanged');
});

test('a drawn diagram (children) keeps no cue', async () => {
  const v = await mount(h(m.CodeBlock, { language: 'mermaid', value: LONG }, h('div', { className: 'overflow-x-auto' }, LONG)));
  assert.equal(cue(v.host).length, 0);
});

test('a bot reply’s fenced code with a long line gets the fade through the markdown renderer', async () => {
  const v = await mount(h(m.MarkdownRenderer, { content: `Run this:\n\n\`\`\`bash\n${LONG}\n\`\`\`\n\nThen check the build.` }));
  assert.ok(preOf(v.host), 'drawn as a code block');
  assert.equal(cue(v.host).length, 1);
  const short = await mount(h(m.MarkdownRenderer, { content: `Run this:\n\n\`\`\`bash\n${SHORT}\n\`\`\`` }));
  assert.equal(cue(short.host).length, 0);
});

// code-cue-above-scrollbar (Rigel's F1, autonomy/code-line-scroll-cue/qa.md:39): with an always-shown scrollbar
// the fade stops above its track instead of drawing over it. An overlay scrollbar keeps today's full-height fade.
test('with an always-shown scrollbar the fade stops above the track', async () => {
  host.bar = 16;
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: LONG }));
  const [fade] = cue(v.host);
  assert.ok(fade, 'the long line still shows its cue');
  assert.equal(fade.style.bottom, '16px', 'ends exactly at the top of the 16 px track');
  assert.match(fade.className, /\btop-0\b/);
  assert.doesNotMatch(fade.className, /\binset-y-0\b/, 'no class pins it to the bottom edge');
});

test('with an overlay scrollbar the fade is full height, as before', async () => {
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: LONG }));
  const [fade] = cue(v.host);
  assert.ok(fade);
  assert.equal(fade.style.bottom, '0px');
  assert.match(fade.className, /\btop-0\b/);
});

test('the fade follows the scrollbar when it appears or goes on a resize', async () => {
  const v = await mount(h(m.CodeBlock, { language: 'bash', value: LONG }));
  assert.equal(cue(v.host)[0].style.bottom, '0px');
  host.bar = 15;
  await resize();
  assert.equal(cue(v.host)[0].style.bottom, '15px');
  host.bar = 0;
  await resize();
  assert.equal(cue(v.host)[0].style.bottom, '0px');
});
