#!/usr/bin/env node
// new-look-foundation (PR A) light stragglers, plan.md §3. One-off codemod over frontend/src/**/*.{ts,tsx}, kept so
// a rebase can re-run it instead of resolving class-name conflicts by hand. Idempotent.
//   - bg-white/<a>, border-white/<a>, divide-white/<a> (white at low alpha = "a little lighter than the surface" on
//     dark) -> bg-ink/<a> ...: ink is #f4f2ff in dark (looks the same) and #1c1838 in light (still a soft tint).
//   - text-white -> text-ink, unless the same line also sets a fill that white text sits on in both themes
//     (accent gradient or bg-accent, sky/rose/amber/teal 500-700 at 50%+ alpha, bg-black, bg-control, a raw
//     bg-[#…], a from-/via- gradient, kw-btn*). Solid bg-white (toggle knobs) is left alone.
//   - text-[#…] written for dark (light lavender / grey ink) -> the Lantern token it was standing in for (TEXT_HEX),
//     so it flips in light; amber/teal stock hex -> the class. Not on a line with a fixed fill (same rule as text-white):
//     a raw dark bg-[#…] keeps its light text. Dark text on light fills (#120e26, #5a5383) stays.
// bg-black needs no edit: Tailwind's black is a channel var (pure black in dark, ink in light).
//   node scripts/look-light-pass.mjs [--dry]
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const src = fileURLToPath(new URL('../src', import.meta.url));
const FILL =
  /(?<![\w-])(?:[\w-]+:)*(?:bg-accent-gradient|bg-accent(?![\w-])|bg-(?:sky|rose|amber|teal)-(?:500|600|700)(?:\/(?:[5-9]\d|100))?(?![\w/-])|bg-black|bg-control|bg-\[#|from-|via-|kw-btn)/;
const ALPHA_WHITE = /(?<![\w-])((?:[\w-]+:)*)(bg|border|divide)-white\/(?=[\d[])/g;
const TEXT_WHITE = /(?<![\w-])((?:[\w-]+:)*)text-white(?![\w-])/g;

const TEXT_HEX = {
  a39dcc: 'muted', '8d87b8': 'muted', '9a94c4': 'muted', bcb7de: 'muted',
  ecebfa: 'ink', f7f6ff: 'ink', e8e4ff: 'ink',
  b8adff: 'accent-ink', b4a9ff: 'accent-ink', '9d8fff': 'accent-ink', c9c0ff: 'accent-ink', d6d0ff: 'accent-ink', d3ccff: 'accent-ink', cfc7ff: 'accent-ink', b9adff: 'accent-ink', '8f88bb': 'muted',
  fcd34d: 'amber-300', fbbf24: 'amber-400', fde68a: 'amber-200', '5eead4': 'teal-300',
};
const TEXT_HEX_RE = /(?<![\w-])((?:[\w-]+:)*)text-\[#([0-9a-fA-F]{6})\]/g;

export function pass(text) {
  return text
    .split('\n')
    .map((line) => {
      let out = line.replace(ALPHA_WHITE, '$1$2-ink/');
      if (!FILL.test(out)) {
        out = out.replace(TEXT_HEX_RE, (m, pre, hex) => (TEXT_HEX[hex.toLowerCase()] ? `${pre}text-${TEXT_HEX[hex.toLowerCase()]}` : m));
        out = out.replace(TEXT_WHITE, '$1text-ink');
      }
      return out;
    })
    .join('\n');
}

function* walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) {
      if (name !== 'generated' && name !== 'node_modules') yield* walk(p);
    } else if (/\.(ts|tsx)$/.test(name)) yield p;
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const dry = process.argv.includes('--dry');
  let files = 0;
  let lines = 0;
  for (const p of walk(src)) {
    const before = readFileSync(p, 'utf8');
    const after = pass(before);
    if (after === before) continue;
    files++;
    const a = before.split('\n');
    const b = after.split('\n');
    a.forEach((l, i) => l !== b[i] && lines++);
    if (!dry) writeFileSync(p, after);
  }
  console.log(`${dry ? 'would change' : 'changed'} ${lines} lines in ${files} files`);
}
