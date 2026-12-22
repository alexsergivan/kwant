// copy-works-over-http: at a plain http address the browser gives the page no clipboard, so copyText selects the
// text in an unseen field and runs the browser's own Copy. The stub below stands in for that Copy: it records
// exactly what was selected when it ran.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://192.168.1.20:8787/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.IS_REACT_ACT_ENVIRONMENT = false;
g.fetch = g.window.fetch = async () => new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { copyText } from './src/copyText';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { RecipeActions } from './src/components/results/RecipeActions';
  export { validRecipe } from './src/components/results/Recipe';
  export { recipeFixture } from './src/components/results/recipeFixtures';
  export { OtherSetups } from './src/components/AuthGate';
`);
const { React, createRoot, copyText } = m;
const h = React.createElement;

/** What the browser's own Copy took, one entry per run. */
let taken = [];
const selectedNow = () => {
  const el = document.querySelector('textarea');
  return el && el.value.slice(el.selectionStart, el.selectionEnd);
};
const setClipboard = (value) => Object.defineProperty(dom.window.navigator, 'clipboard', { value, configurable: true });
/** The browser's own Copy: 'works', 'refuses' (false), 'throws' or 'missing'. */
const setCopy = (kind) => {
  if (kind === 'missing') return void delete document.execCommand;
  document.execCommand = (cmd) => {
    assert.equal(cmd, 'copy');
    taken.push(selectedNow());
    if (kind === 'throws') throw new Error('not here');
    return kind === 'works';
  };
};

const mounted = new Set();
afterEach(() => {
  for (const done of mounted) done();
  mounted.clear();
  document.body.replaceChildren();
  localStorage.clear();
  taken = [];
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  mounted.add(() => root.unmount());
  root.render(el);
  await settle();
  return host;
}
/** A click as a browser does it: the button takes the focus first. */
const click = async (el) => {
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const live = (host) => [...host.querySelectorAll('[aria-live="polite"]')].map((e) => e.textContent).join('');
const noFieldLeft = () => assert.equal(document.querySelectorAll('textarea').length, 0, 'no unseen field is left on the page');

const CODE = 'npm ci\n\n  npm test\n';
const code = () => h(m.MarkdownRenderer, { content: 'Run this:\n\n```bash\n' + CODE + '```\n' });
const TABLE = 'Here are the three plans.\n\n| Plan | Price | Seats |\n|---|---|---|\n| A | 12 | 1 |\n| B | 100 | 5 |\n| C | 20 | 10 |\n\nI recommend B.';
const AS_MARKDOWN = '| Plan | Price | Seats |\n| --- | --- | --- |\n| A | 12 | 1 |\n| B | 100 | 5 |\n| C | 20 | 10 |';
const card = () =>
  h(m.MarkdownRenderer, {
    content: TABLE,
    messageId: 'm1',
    results: {
      version: 1,
      blocks: [
        {
          id: 'b0',
          type: 'comparison',
          source: { kind: 'markdown_table', index: 0 },
          columns: [
            { key: 'c0', label: 'Plan', numeric: false, unit: null },
            { key: 'c1', label: 'Price', numeric: true, unit: null },
            { key: 'c2', label: 'Seats', numeric: true, unit: null },
          ],
          rows: [
            { id: 'r0', cells: ['A', '12', '1'] },
            { id: 'r1', cells: ['B', '100', '5'] },
            { id: 'r2', cells: ['C', '20', '10'] },
          ],
          highlight_row: 'r1',
          highlight_reason: 'named as the pick in this reply',
          provenance: { kind: 'reply_text' },
        },
      ],
    },
  });
const recipe = () => h(m.RecipeActions, { block: m.validRecipe(m.recipeFixture().results.blocks[0]), messageId: 'm1' });
const copyAsMarkdown = async (host) => {
  const button = host.querySelector('button[aria-haspopup="menu"]');
  await click(button);
  await click([...host.querySelectorAll('[role="menuitem"]')].find((b) => b.textContent === 'Markdown'));
  return button;
};

// ---------------------------------------------------------------------------------------------------
// No clipboard, and the browser's own Copy works: a plain http address

test('no clipboard: copyText copies exactly the text, line breaks included', async () => {
  setClipboard(undefined);
  setCopy('works');
  assert.equal(await copyText('c'), true);
  const long = 'one\n\n\ttwo  \n| a | b |\n\n';
  assert.equal(await copyText(long), true);
  assert.deepEqual(taken, ['c', long]);
  noFieldLeft();
});

test('no clipboard: the copy runs inside the click, before anything is awaited', async () => {
  setClipboard(undefined);
  setCopy('works');
  const said = copyText('now');
  assert.deepEqual(taken, ['now']);
  assert.equal(await said, true);
});

test('no clipboard: Copy on a code block says "Copied" and keeps the focus on the button', async () => {
  setClipboard(undefined);
  setCopy('works');
  const host = await mount(code());
  const button = host.querySelector('button[title="Copy code"]');
  await click(button);
  assert.equal(button.textContent.trim(), 'Copied');
  assert.equal(live(host), 'Copied');
  assert.deepEqual(taken, [CODE.trimEnd()]);
  assert.equal(document.activeElement, button);
  noFieldLeft();
});

test('no clipboard: "Copy data" on a result card says "Copied as Markdown" and keeps the focus on the button', async () => {
  setClipboard(undefined);
  setCopy('works');
  const host = await mount(card());
  const button = await copyAsMarkdown(host);
  assert.equal(live(host), 'Copied as Markdown');
  assert.deepEqual(taken, [AS_MARKDOWN]);
  assert.equal(document.activeElement, button);
  noFieldLeft();
});

test('no clipboard: Copy recipe and Copy shopping list say they copied', async () => {
  setClipboard(undefined);
  setCopy('works');
  const host = await mount(recipe());
  const [whole, list] = ['recipe', 'shopping'].map((k) => host.querySelector(`[data-recipe-copy="${k}"]`));
  await click(whole);
  assert.equal(whole.textContent, 'Copied');
  assert.match(live(host), /^Copied the recipe/);
  assert.match(taken[0], /^## .+\n[^]+\n### Method\n1\. /);
  await click(list);
  assert.match(list.textContent, /^Copied \d+ items$/);
  assert.match(taken[1], /^Shopping list: .+\n- /);
  assert.equal(document.activeElement, list);
  noFieldLeft();
});

test('no clipboard: a sign-in command still copies, and the focus stays on its button', async () => {
  setClipboard(undefined);
  setCopy('works');
  const host = await mount(h(m.OtherSetups, { loc: { protocol: 'http:', hostname: '192.168.1.20', port: '8787' }, docker: false, open: true }));
  const button = host.querySelector('button[aria-label^="Copy: "]');
  const command = button.getAttribute('aria-label').slice('Copy: '.length);
  await click(button);
  assert.equal(button.getAttribute('aria-label'), 'Copied');
  assert.deepEqual(taken, [command]);
  assert.equal(document.activeElement, button);
  noFieldLeft();
});

test('no clipboard: the text the person had selected stays selected', async () => {
  setClipboard(undefined);
  setCopy('works');
  const p = document.body.appendChild(document.createElement('p'));
  p.textContent = 'keep these words';
  const range = document.createRange();
  range.setStart(p.firstChild, 5);
  range.setEnd(p.firstChild, 10);
  const sel = document.getSelection();
  sel.removeAllRanges();
  sel.addRange(range);
  assert.equal(await copyText('c'), true);
  assert.equal(document.getSelection().toString(), 'these');
});

// ---------------------------------------------------------------------------------------------------
// Still honest when it can't, and nothing changes where there is a clipboard

for (const kind of ['refuses', 'throws', 'missing']) {
  test(`no clipboard and the browser's own Copy ${kind}: every Copy says it couldn't, focus stays, nothing is left behind`, async () => {
    setClipboard(undefined);
    setCopy(kind);
    assert.equal(await copyText('c'), false);

    const block = await mount(code());
    const button = block.querySelector('button[title="Copy code"]');
    await click(button);
    assert.equal(button.textContent.trim(), 'Couldn’t copy');
    assert.equal(document.activeElement, button);

    const result = await mount(card());
    const data = await copyAsMarkdown(result);
    assert.equal(live(result), 'Could not copy');
    assert.match(data.textContent, /^Copy failed/);
    assert.equal(document.activeElement, data);

    const food = await mount(recipe());
    const whole = food.querySelector('[data-recipe-copy="recipe"]');
    await click(whole);
    assert.equal(whole.textContent, 'Copy failed');
    assert.equal(live(food), 'Could not copy');
    noFieldLeft();
  });
}

test('with a clipboard the older way is never used, not even when the clipboard refuses', async () => {
  setCopy('works');
  const wrote = [];
  setClipboard({ writeText: async (t) => void wrote.push(t) });
  assert.equal(await copyText('a'), true);
  const host = await mount(card());
  await copyAsMarkdown(host);
  assert.equal(live(host), 'Copied as Markdown');
  assert.deepEqual(wrote, ['a', AS_MARKDOWN]);

  setClipboard({ writeText: async () => { throw new DOMException('Write permission denied.', 'NotAllowedError'); } });
  assert.equal(await copyText('b'), false);
  assert.deepEqual(taken, []);
});
