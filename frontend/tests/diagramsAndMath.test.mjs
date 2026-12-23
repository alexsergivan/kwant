// cb4 diagrams-and-math-in-chat: in a finished reply a ```mermaid block draws as a diagram (Show source, Copy) and
// $..$ / $$..$$ render with KaTeX. A diagram that can't be drawn stays the code block with one quiet line; "$5 and $10"
// stays text; while a reply streams, both stay as before. Mermaid is a stand-in here (it needs a real layout engine);
// KaTeX is the real one.
import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import { allFiles } from '../perf/ui_budget.mjs';

const dom = new JSDOM('<!doctype html><html data-theme="dark"><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'DOMParser', 'XMLSerializer', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
const copied = [];
Object.defineProperty(dom.window.navigator, 'clipboard', { value: { writeText: async (t) => void copied.push(t) }, configurable: true });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { StreamMarkdown } from './src/components/StreamMarkdown';
  export { richLoaders, hasMath, svgImage } from './src/richReply';
`);
const { React, createRoot, flushSync, MarkdownRenderer, StreamMarkdown, richLoaders, hasMath, svgImage } = m;
const h = React.createElement;

// The stand-in mermaid: records each initialize and render; "BAD" in the source fails to parse.
const calls = { init: [], render: [] };
richLoaders.mermaid = async () => ({
  initialize: (c) => calls.init.push(c),
  render: async (id, text) => {
    calls.render.push(text);
    if (text.includes('BAD')) throw new Error('Parse error on line 2');
    return { svg: `<svg xmlns="http://www.w3.org/2000/svg" id="${id}" viewBox="0 0 240.5 120" style="max-width: 240px;"><text>${calls.init.at(-1)?.themeVariables?.darkMode ? 'dark' : 'light'}</text></svg>` };
  },
});

const settle = async () => {
  for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0));
};
const draw = (el) => {
  const div = document.createElement('div');
  document.body.appendChild(div);
  const root = createRoot(div);
  flushSync(() => root.render(el));
  return { el: div, root, done: () => { root.unmount(); div.remove(); } };
};
const click = (b) => flushSync(() => b.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true })));
const button = (el, text) => [...el.querySelectorAll('button')].find((b) => b.textContent.trim() === text);

const FLOW = 'flowchart TD\n  A[Plan] --> B{Tests pass?}\n  B -->|yes| C[Ship]';
const reply = (src) => `Here is the plan.\n\n\`\`\`mermaid\n${src}\n\`\`\`\n\nThat's it.\n`;

test('a ```mermaid block in a finished reply draws as a diagram image in the code block frame', async () => {
  calls.init.length = 0;
  const { el, done } = draw(h(MarkdownRenderer, { content: reply(FLOW) }));
  try {
    assert.ok(el.querySelector('pre code'), 'until mermaid has drawn it, the plain code block shows (never a blank box)');
    await settle();
    const img = el.querySelector('img[data-diagram]');
    assert.ok(img, 'the diagram is an <img>');
    assert.match(img.getAttribute('src'), /^data:image\/svg\+xml;charset=utf-8,/, 'from the drawn SVG, nothing fetched');
    assert.equal(img.getAttribute('width'), '241', 'its own size from the viewBox');
    assert.equal(img.getAttribute('height'), '120');
    assert.equal(img.getAttribute('alt'), 'Flowchart. Its source is under Show source.');
    assert.match(img.className, /max-w-full/, 'shrinks to the bubble (390 px)');
    assert.equal(el.querySelector('pre'), null, 'the source is not shown under the diagram');
    assert.ok(el.textContent.includes('diagram'), 'the header says diagram');
    assert.ok(el.textContent.includes('Here is the plan.') && el.textContent.includes("That's it."), 'the text around it is unchanged');
    const region = el.querySelector('[role="region"][aria-label="Diagram"]');
    assert.ok(region, 'a labelled region');
    assert.equal(region.getAttribute('tabindex'), null, 'not a tab stop while it fits (it becomes one when it scrolls sideways)');
    assert.equal(img.style.minWidth, '181px', 'shrinks to fit down to 0.75, then scrolls sideways');
    assert.match(img.className, /motion-safe:animate-\[kw-opacity-in_150ms/, 'fades in, not under reduced motion');

    const init = calls.init.at(-1);
    assert.equal(init.securityLevel, 'strict');
    assert.equal(init.startOnLoad, false);
    assert.equal(init.theme, 'base');
    assert.equal(init.themeVariables.darkMode, true, 'dark page, dark diagram');
  } finally {
    done();
  }
});

test('Show source shows the mermaid source and Show diagram brings the diagram back; Copy copies the source', async () => {
  const { el, done } = draw(h(MarkdownRenderer, { content: reply(FLOW) }));
  try {
    await settle();
    const show = button(el, 'Show source');
    assert.equal(show.getAttribute('aria-pressed'), null, 'the label says the action, so no pressed state');
    click(show);
    assert.equal(el.querySelector('pre code').textContent, FLOW);
    assert.equal(el.querySelector('img[data-diagram]'), null);
    const back = button(el, 'Show diagram');
    click(back);
    assert.ok(el.querySelector('img[data-diagram]'));
    copied.length = 0;
    click([...el.querySelectorAll('button')].find((b) => b.getAttribute('title') === 'Copy diagram source'));
    await settle();
    assert.deepEqual(copied, [FLOW], 'Copy copies the source, not the picture');
  } finally {
    done();
  }
});

test('switching kwant to light draws the diagram again in the light theme', async () => {
  const { el, done } = draw(h(MarkdownRenderer, { content: reply(`${FLOW}\n  C --> D[Theme]`) }));
  try {
    await settle();
    const dark = el.querySelector('img[data-diagram]').getAttribute('src');
    assert.match(decodeURIComponent(dark), />dark</);
    document.documentElement.dataset.theme = 'light';
    await settle();
    const light = el.querySelector('img[data-diagram]').getAttribute('src');
    assert.match(decodeURIComponent(light), />light</, 'redrawn with darkMode false');
    assert.equal(calls.init.at(-1).themeVariables.darkMode, false);
  } finally {
    document.documentElement.dataset.theme = 'dark';
    done();
  }
});

test('a diagram that fails to parse shows its source in the normal code block with one quiet line', async () => {
  const bad = 'flowchart TD\n  A --> BAD -->';
  const { el, done } = draw(h(MarkdownRenderer, { content: reply(bad) }));
  try {
    await settle();
    assert.equal(el.querySelector('img'), null, 'no picture');
    assert.equal(el.querySelector('pre code').textContent, bad, 'the source, as it was written');
    const note = [...el.querySelectorAll('[data-code-note]')].find((p) => p.textContent === 'Couldn’t draw this diagram. Showing its source.');
    assert.ok(note, 'one quiet line');
    assert.doesNotMatch(note.className, /bad|rose|red|amber|warn/, 'not an error colour');
    assert.match(note.className, /text-muted/);
    assert.equal(button(el, 'Show source'), undefined, 'no toggle: the source is already shown');
    assert.ok(el.textContent.includes('diagram') && el.querySelector('button[title="Copy diagram source"]'), 'the diagram header, with Copy only');
    assert.equal(document.querySelectorAll('[id^="kw-diagram"], [id^="dkw-diagram"]').length, 0, "mermaid's scratch element is gone");
  } finally {
    done();
  }
});

test('while the reply streams, a ```mermaid block stays the plain code block and mermaid is not loaded', async () => {
  calls.render.length = 0;
  const src = 'sequenceDiagram\n  Iris->>Rigel: QA please';
  const { el, done } = draw(h(StreamMarkdown, { content: reply(src) }));
  try {
    await settle();
    assert.equal(el.querySelector('img'), null);
    assert.equal(el.querySelector('pre code').textContent, src);
    assert.deepEqual(calls.render, [], 'nothing drawn while streaming');
  } finally {
    done();
  }
});

test('a finished sequence diagram uses 13 px text, matching the flowchart (actor, message and note)', async () => {
  calls.init.length = 0;
  calls.render.length = 0;
  const src = 'sequenceDiagram\n  Iris->>Rigel: QA please';
  const { el, done } = draw(h(MarkdownRenderer, { content: reply(src) }));
  try {
    await settle();
    assert.deepEqual(calls.render, [src], 'the sequence diagram was drawn');
    const cfg = calls.init.at(-1);
    assert.equal(cfg.themeVariables.fontSize, '13px', "the flowchart's 13 px");
    // mermaid's sequence renderer copies the top-level fontSize (default 16) over the three keys below
    assert.equal(cfg.fontSize, 13, 'top-level size, or the sequence sizes are overwritten with 16');
    assert.equal(cfg.sequence.actorFontSize, 13, 'actor names');
    assert.equal(cfg.sequence.messageFontSize, 13, 'messages');
    assert.equal(cfg.sequence.noteFontSize, 13, 'notes');
    assert.ok(el.querySelector('img'), 'drawn as a diagram');
  } finally {
    done();
  }
});

test('inline $..$ and display $$..$$ math render with KaTeX in a finished reply', async () => {
  const md = 'The area is $\\pi r^2$ for a circle.\n\n$$\n\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}\n$$\n\nDone.';
  const { el, done } = draw(h(MarkdownRenderer, { content: md }));
  try {
    await settle();
    const all = el.querySelectorAll('.katex');
    assert.equal(all.length, 2, 'one inline, one display formula');
    const display = el.querySelector('.katex-display');
    assert.ok(display, 'display math on its own line');
    assert.ok(el.querySelector('p .katex'), 'inline math stays inside its sentence');
    assert.ok(el.querySelector('math annotation[encoding="application/x-tex"]'), 'MathML for screen readers, with the TeX');
    assert.ok(el.textContent.includes('The area is') && el.textContent.includes('for a circle.') && el.textContent.includes('Done.'));
    assert.equal(el.textContent.includes('$'), false, 'no dollar signs left over');
  } finally {
    done();
  }
});

test('display math is a named Tab stop like a code block: tabindex 0, role region, "Formula"; inline math is not', async () => {
  const md = 'Inline $y^2$ stays in the sentence.\n\n$$\nx^2\n$$\n\nDone.';
  const { el, done } = draw(h(MarkdownRenderer, { content: md }));
  try {
    await settle();
    const display = el.querySelector('.katex-display');
    assert.ok(display, 'display math rendered');
    assert.equal(display.getAttribute('tabindex'), '0', 'a wide formula scrolls, so it is a Tab stop');
    assert.equal(display.getAttribute('role'), 'region');
    assert.equal(display.getAttribute('aria-label'), 'Formula');
    const inline = el.querySelector('p .katex');
    assert.ok(inline, 'inline math rendered');
    assert.equal(inline.closest('[tabindex]'), null, 'inline math is not a Tab stop');
    assert.equal(el.querySelectorAll('[role="region"]').length, 1, 'only the display formula is a region');
  } finally {
    done();
  }
  // Its focus ring is the code block's (sky-400, from the theme tokens), shown for the keyboard only.
  const css = fs.readFileSync(new URL('../src/richMath.css', import.meta.url), 'utf8');
  assert.match(css, /\.markdown-content \.katex-display:focus-visible\s*\{[^}]*outline:\s*2px solid rgb\(var\(--kw-sky-400\)\)/);
  assert.match(css, /\.markdown-content \.katex-display:focus:not\(:focus-visible\)\s*\{[^}]*outline:\s*none/);
});

test('"$5 and $10" and "$5-$10" stay prices, not math', async () => {
  for (const md of ['It costs $5 and $10 with tax.', 'Plans run $5-$10 a month.', 'Pay $5, or $10 for two.']) {
    assert.equal(hasMath(md), false, md);
    const { el, done } = draw(h(MarkdownRenderer, { content: md }));
    try {
      await settle();
      assert.equal(el.querySelector('.katex'), null, md);
      assert.equal(el.textContent, md);
    } finally {
      done();
    }
  }
  // A price beside real math: the formula renders, the prices stay text.
  const mixed = 'For $x^2$ it costs $5 and $10.';
  assert.equal(hasMath(mixed), true);
  const { el, done } = draw(h(MarkdownRenderer, { content: mixed }));
  try {
    await settle();
    assert.equal(el.querySelectorAll('.katex').length, 1);
    assert.ok(el.textContent.includes('it costs $5 and $10.'));
  } finally {
    done();
  }
});

test('hasMath: the cheap check before any math code loads', () => {
  for (const s of ['$x$', 'see $a+b$ here', '$$\nE = mc^2\n$$', 'inline $$\\int f$$ too', '($\\alpha$)']) assert.equal(hasMath(s), true, s);
  for (const s of ['no math', '$5', '$5 and $10', '$5-$10', '\\$x\\$ escaped', '$ x $', 'US$ 4 or $ 5', '$$ $$']) assert.equal(hasMath(s), false, s);
});

test('hasMath stays fast on a long reply with one stray "$$" and no closing pair', () => {
  const line = 'The plan costs $$ and the team says so. ';
  const md = 'Intro. ' + line + 'x'.repeat(10) + ' word'.repeat(10_000);
  assert.ok(md.length >= 50_000);
  const t = performance.now();
  assert.equal(hasMath(md), false);
  const ms = performance.now() - t;
  assert.ok(ms < 50, `hasMath took ${ms.toFixed(1)} ms on ${md.length} chars`);
});

test('a reply with Smart results keeps its Smart block: math stays text there, as before cb4', async () => {
  const content = 'To solve it:\n\n1. Square it: $x^2$.\n2. Add $y^2$ to it.\n3. Done.\n\nThat is all.';
  const results = {
    version: 1,
    blocks: [{
      id: 'b1', type: 'steps', source: { kind: 'markdown_list', index: 0 },
      items: [{ id: 's0', text: 'Square it: $x^2$.' }, { id: 's1', text: 'Add $y^2$ to it.' }, { id: 's2', text: 'Done.' }],
      provenance: { kind: 'reply_text' },
    }],
  };
  const { el, done } = draw(h(MarkdownRenderer, { content, results, messageId: 'm1' }));
  try {
    await settle();
    assert.ok(el.querySelector('[data-smart-result="steps"]'), 'the Smart block is there');
    assert.equal(el.querySelectorAll('.katex').length, 0, 'no KaTeX in a Smart reply');
    assert.ok(el.textContent.includes('$x^2$'), 'the formula reads as its text');
  } finally {
    done();
  }
});

test('a formula KaTeX cannot read stays as its text, never an error box', async () => {
  const { el, done } = draw(h(MarkdownRenderer, { content: 'Broken: $\\frac{1}{$ end.' }));
  try {
    await settle();
    const err = el.querySelector('.katex-error');
    if (err) {
      assert.ok(err.textContent.includes('\\frac{1}{'), 'the source as text');
      assert.match(err.getAttribute('style') ?? '', /color:\s*inherit/, 'in the text colour');
    } else assert.ok(el.textContent.includes('\\frac{1}{'), 'left as text');
  } finally {
    done();
  }
});

test('while the reply streams, math stays text (no KaTeX on the streaming path)', async () => {
  const { el, done } = draw(h(StreamMarkdown, { content: 'The area is $\\pi r^2$.' }));
  try {
    await settle();
    assert.equal(el.querySelector('.katex'), null);
    assert.ok(el.textContent.includes('$\\pi r^2$'));
  } finally {
    done();
  }
});

test('svgImage refuses anything but one SVG with a usable viewBox', () => {
  assert.equal(svgImage('<div>hi</div>'), null);
  assert.equal(svgImage('<svg xmlns="http://www.w3.org/2000/svg"></svg>'), null);
  assert.equal(svgImage('not xml <'), null);
  const ok = svgImage('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"/>');
  assert.deepEqual([ok.width, ok.height], [10, 20]);
});

test('svgImage keeps the theme colours mermaid 13 puts on the root style and drops only its max-width', () => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 196 394" width="100%" style="max-width:196px;--_l:var(--mermaid-lineColor,rgb(160, 150, 200));--_mb:var(--mermaid-mainBkg,rgb(27, 22, 54))"><path stroke="var(--_l)"/></svg>';
  const out = decodeURIComponent(svgImage(svg).src.split(',').slice(1).join(','));
  assert.match(out, /--_l:var\(--mermaid-lineColor,rgb\(160, 150, 200\)\)/, 'line colour kept (without it lines and text draw black)');
  assert.match(out, /--_mb:var\(--mermaid-mainBkg,rgb\(27, 22, 54\)\)/, 'node fill kept');
  assert.doesNotMatch(out, /max-width/, 'its max-width goes: the size comes from width and height');
  const plain = decodeURIComponent(svgImage('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20" style="max-width: 10px;"/>').src.split(',').slice(1).join(','));
  assert.doesNotMatch(plain, /style=/, 'a style with only max-width is removed, as before');
});

test('ui-perf: appAllGz leaves out assets/rich/, which appRichGz counts on its own', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rich-'));
  fs.mkdirSync(path.join(dir, 'rich'));
  fs.writeFileSync(path.join(dir, 'index.js'), 'a');
  fs.writeFileSync(path.join(dir, 'rich', 'mermaid.core.js'), 'b');
  assert.deepEqual(allFiles(dir, ['.js'], { skip: 'rich' }).files, ['index.js']);
  assert.deepEqual(allFiles(path.join(dir, 'rich'), ['.js']).files, ['mermaid.core.js']);
  fs.rmSync(dir, { recursive: true });
});

test('vite.config.ts: mermaid and KaTeX build into assets/rich/ and the service worker leaves them out', () => {
  const cfg = fs.readFileSync(new URL('../vite.config.ts', import.meta.url), 'utf8');
  assert.match(cfg, /RICH_DIR = 'assets\/rich\/'/);
  assert.match(cfg, /if \(name\.startsWith\(RICH_DIR\)\) continue;/);
  assert.match(cfg, /chunkFileNames: \(c\) => \(isRichChunk/);
  const rr = fs.readFileSync(new URL('../src/richReply.ts', import.meta.url), 'utf8');
  assert.doesNotMatch(rr, /^import [^\n]*from '(mermaid|katex|remark-math|rehype-katex)'/m, 'no static import of the rich code in the main chunk');
});

// sticky-math-failure-retries: a failed load of the math or mermaid code (offline for a moment, or an old tab after a
// deploy) is tried again later instead of being remembered for the whole tab. A fresh copy of richReply, so the
// tests above (which loaded KaTeX for real) don't count.
const fresh = await loadBundled(`export { richLoaders, loadMath, drawDiagram, diagramDrawn } from './src/richReply';`);
const offline = () => Promise.reject(new TypeError('Failed to fetch dynamically imported module'));

test('a mermaid load that failed once is tried again: the next draw of the same diagram gives the diagram', async () => {
  const src = 'flowchart LR\n  Retry --> Works';
  let loads = 0;
  fresh.richLoaders.mermaid = () => (++loads === 1 ? offline() : Promise.resolve({ initialize() {}, render: async (id) => ({ svg: `<svg xmlns="http://www.w3.org/2000/svg" id="${id}" viewBox="0 0 100 50"/>` }) }));
  assert.equal(await fresh.drawDiagram(src, 'dark'), null, 'offline: no diagram this time');
  assert.equal(fresh.diagramDrawn(src, 'dark'), undefined, 'a load failure is not remembered');
  const d = await fresh.drawDiagram(src, 'dark');
  assert.ok(d && d.src.startsWith('data:image/svg+xml'), 'back online: the diagram draws');
  assert.equal(loads, 2);
});

test('a diagram whose source mermaid cannot read is still remembered: one render for two draws', async () => {
  const src = 'flowchart LR\n  BAD -->';
  let renders = 0;
  fresh.richLoaders.mermaid = async () => ({ initialize() {}, render: async () => { renders++; throw new Error('Parse error on line 2'); } });
  assert.equal(await fresh.drawDiagram(src, 'light'), null);
  assert.equal(await fresh.drawDiagram(src, 'light'), null);
  assert.equal(renders, 1, 'the broken source is not rendered again');
  assert.equal(fresh.diagramDrawn(src, 'light'), null, 'cached as "couldn\'t draw"');
});

test('a math load that failed once is tried again on a later call, but not within 30 s of the failure', async () => {
  const plugins = { remark: [], rehype: [] };
  let loads = 0;
  fresh.richLoaders.math = () => (++loads === 1 ? offline() : Promise.resolve(plugins));
  const realNow = Date.now;
  let now = 1_000_000;
  Date.now = () => now;
  try {
    assert.equal(await fresh.loadMath(), null, 'offline: formulas stay text');
    now += 5_000;
    assert.equal(await fresh.loadMath(), null, 'within 30 s: no new attempt');
    assert.equal(loads, 1, 'a dead network is not hit on every mount');
    now += 30_000;
    assert.equal(await fresh.loadMath(), plugins, 'past 30 s: the math code loads');
    assert.equal(loads, 2);
    assert.equal(await fresh.loadMath(), plugins, 'and stays loaded');
    assert.equal(loads, 2);
  } finally {
    Date.now = realNow;
  }
});
