// last-purple-labels (0.12.40): the guest pages are their own build with their own token block (guest/src/guest.css), so
// a colour name that only the app knows is simply nothing there: no fill, or text in whatever colour it inherits. That is
// how --sky-50, --sky-100 and --sky-900 went unnoticed. Every var(--name) without a fallback must be defined in frontend/guest.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../guest/', import.meta.url));
const files = readdirSync(root, { recursive: true, withFileTypes: true })
  .filter((e) => e.isFile() && /\.(css|ts|html)$/.test(e.name))
  .map((e) => join(e.parentPath, e.name))
  .filter((p) => !/[\\/](node_modules|dist)[\\/]/.test(p))
  .sort();

const uncomment = (src) => src.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));

/** Names given a value: `--x: …` in a stylesheet, a style attribute or a style string, and `setProperty('--x', …)`. */
export const definedIn = (src) => [
  ...[...src.matchAll(/(?<![\w-])(--[\w-]+)\s*:/g)].map((m) => m[1]),
  ...[...src.matchAll(/setProperty\(\s*['"`](--[\w-]+)/g)].map((m) => m[1]),
];
/** Names read with nothing to fall back on: `var(--x)`, not `var(--x, …)`. */
export const usedIn = (src) => [...src.matchAll(/var\(\s*(--[\w-]+)\s*\)/g)].map((m) => ({ name: m[1], at: m.index }));

test('last-purple-labels: every colour name the guest pages use is defined in the guest pages', () => {
  assert.ok(files.length > 50, `found only ${files.length} guest files`);
  const src = new Map(files.map((p) => [p, uncomment(readFileSync(p, 'utf8'))]));
  const defined = new Set([...src.values()].flatMap(definedIn));
  assert.ok(defined.has('--sky-600') && defined.has('--kw-surface-main'), 'the guest token block was not read');
  const missing = {};
  for (const [p, s] of src)
    for (const u of usedIn(s))
      if (!defined.has(u.name)) (missing[u.name] ??= []).push(`${relative(root, p)}:${s.slice(0, u.at).split('\n').length}`);
  assert.deepEqual(missing, {}, 'undefined names (add them to guest/src/guest.css and tg.css, or use one that is there)');
});

test('last-purple-labels: the check sees names set from script, and leaves a fallback alone', () => {
  assert.deepEqual(definedIn("el.style.setProperty('--mx', '1px'); const s = `--cut:${n}px`;"), ['--cut', '--mx']);
  assert.deepEqual(usedIn('a{color:var(--gone, white);fill:var( --sky-50 )}').map((u) => u.name), ['--sky-50']);
});
