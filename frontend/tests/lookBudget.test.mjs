// new-look-foundation (PR A): the look budget, a ratchet. Counts the things that make kwant look busy across
// frontend/src (*.ts, *.tsx, *.css; skips generated/ and the token files) and compares them with
// tests/lookBudget.json. A count may go down, never up. When yours goes down, lower the budget in the same PR:
//   LOOK_BUDGET_UPDATE=1 node --test tests/lookBudget.test.mjs
// (that only ever lowers a number). The calm pass (A2) is meant to take most of these to their target.
//   rawHex          a #rrggbb / #rgb colour written in a component or stylesheet (use Tailwind tokens / --kw-* vars)
//   arbitraryText   text-[11px], text-[0.8rem] ... (use the five-size type scale)
//   uppercaseTrack  uppercase + tracking-* in one class list (Lantern: sentence case, no shouty labels)
//   outlinePills    rounded-full + a bare `border` + no bg fill: outline chips (Lantern chips are filled, quiet)
//   fontSizes       distinct font sizes in use (Tailwind steps + arbitrary values); target 6 at most
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const src = join(root, 'src');
const BUDGET = fileURLToPath(new URL('./lookBudget.json', import.meta.url));
const SKIP_FILES = new Set(['styles/look.json', 'appearance.ts']);

function* walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) {
      if (name !== 'generated' && name !== 'node_modules') yield* walk(p);
    } else if (/\.(ts|tsx|css)$/.test(name) && !SKIP_FILES.has(relative(src, p))) yield p;
  }
}

const HEX = /(?<![\w&])#(?:[0-9a-f]{6}|[0-9a-f]{3})(?:[0-9a-f]{2})?(?![\w-])/gi;
const ARB_TEXT = /(?<![\w-])(?:[\w-]+:)*text-\[(\d*\.?\d+(?:px|rem|em))\]/g;
const STEP_TEXT = /(?<![\w-])(?:[\w-]+:)*text-(xs|sm|base|lg|xl|[2-9]xl)(?![\w-])/g;

/** Counts for one file's text. Exported shape is what lookBudget.json holds. */
export function count(text, isCss) {
  const out = { rawHex: 0, arbitraryText: 0, uppercaseTrack: 0, outlinePills: 0, sizes: new Set() };
  for (const line of text.split('\n')) {
    // Comments are fine: they are where the reasons live.
    const code = isCss ? line.replace(/\/\*.*?\*\//g, '') : line.replace(/^\s*(\/\/|\*|\/\*).*$/, '').replace(/\s\/\/\s.*$/, '');
    out.rawHex += (code.match(HEX) || []).length;
    for (const m of code.matchAll(ARB_TEXT)) {
      out.arbitraryText++;
      out.sizes.add(m[1]);
    }
    for (const m of code.matchAll(STEP_TEXT)) out.sizes.add(m[1]);
    if (/(?<![\w-])uppercase(?![\w-])/.test(code) && /(?<![\w-])(?:[\w-]+:)*tracking-/.test(code)) out.uppercaseTrack++;
    if (/(?<![\w-])rounded-full(?![\w-])/.test(code) && /(?<![\w:-])border(?![\w-])/.test(code) && !/(?<![\w-])(?:[\w-]+:)*bg-(?!none|transparent)/.test(code) && /(?<![\w-])px-/.test(code))
      out.outlinePills++;
  }
  return out;
}

function measure() {
  const t = { rawHex: 0, arbitraryText: 0, uppercaseTrack: 0, outlinePills: 0, fontSizes: 0 };
  const sizes = new Set();
  for (const p of walk(src)) {
    const c = count(readFileSync(p, 'utf8'), p.endsWith('.css'));
    for (const k of ['rawHex', 'arbitraryText', 'uppercaseTrack', 'outlinePills']) t[k] += c[k];
    c.sizes.forEach((s) => sizes.add(s));
  }
  t.fontSizes = sizes.size;
  return t;
}

test('the look budget only goes down (rawHex, arbitraryText, uppercaseTrack, outlinePills, fontSizes)', () => {
  const now = measure();
  const budget = JSON.parse(readFileSync(BUDGET, 'utf8'));
  if (process.env.LOOK_BUDGET_UPDATE) {
    for (const k of Object.keys(now)) budget.counts[k] = Math.min(budget.counts[k] ?? Infinity, now[k]);
    writeFileSync(BUDGET, `${JSON.stringify(budget, null, 2)}\n`);
  }
  const over = Object.keys(now).filter((k) => now[k] > budget.counts[k]).map((k) => `${k}: ${now[k]} > budget ${budget.counts[k]}`);
  assert.deepEqual(over, [], 'the look got busier: use the tokens / type scale instead (see the header of this test)');
  const under = Object.keys(now).filter((k) => now[k] < budget.counts[k]);
  if (under.length) console.log(`look budget can go down: ${under.map((k) => `${k} ${budget.counts[k]} -> ${now[k]}`).join(', ')} (LOOK_BUDGET_UPDATE=1)`);
});

test('the counter sees what it should', () => {
  const c = count(`<span className="text-[11px] uppercase tracking-wide text-xs">x</span>\nconst c = '#ff00aa'; // #123456 in a comment\n<b className="rounded-full border px-2 text-zinc-300" />\n<b className="rounded-full border px-2 bg-raised" />`, false);
  assert.equal(c.rawHex, 1);
  assert.equal(c.arbitraryText, 1);
  assert.equal(c.uppercaseTrack, 1);
  assert.equal(c.outlinePills, 1);
  assert.deepEqual([...c.sizes].sort(), ['11px', 'xs']);
  assert.equal(count('a { color: #fff; } /* #000 */', true).rawHex, 1);
});
