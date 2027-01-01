// kwant look guard (app look sweep, Nov 16): the app stays in kwant's palette.
// tailwind.config.js retints zinc (indigo) and sky (lavender), so Tailwind's own zinc/sky hex is the wrong grey
// and the wrong blue here, and the status colours each mean one thing (teal ok, amber warn, rose bad,
// lavender info). This walks frontend/src (*.ts, *.tsx, *.css, skipping generated/) and fails on:
//   (a) a stock Tailwind zinc/sky hex or rgb() (the list is the mockup kit's lint.py STOCK), and
//   (b) a colour class or theme() from a Tailwind family kwant doesn't use, and
//   (c) white text on a light lavender (26g follow-up): text-white in the same class list as bg-sky-500 or lighter,
//       hover:bg-sky-500 or lighter, or hover:brightness-1xx. White is 3.76:1 on sky-500 and 3.66:1 on the
//       brightened accent gradient; use bg-sky-600 (5.1:1) with hover:bg-sky-700 (7.0:1), kw-btn-primary, or
//       kw-hover-deepen on a bg-accent-gradient.
//   (d) the same in CSS (26g follow-up 2): filter: brightness() above 1 in a :hover rule whose selector, or its
//       base rule, sets white text (color #fff / white, @apply text-white). Use the deepen gradient instead.
//   (e) the accent gradient's retired light stop #7a62f0 (4.35:1 under white), in frontend/src and
//       tailwind.config.js. It is #745bef now. The rgb(122 98 240 / a) tints are a different thing and stay.
// emerald and violet (Mira's ruling, audit section C, roadmap 26g): emerald is teal / ok and violet is kwant's
// sky (lavender), so their classes and stock hex fail too. scripts/retint-emerald-violet.mjs does the mapping.
//   (i) a zinc-50 or zinc-100 label on a full sky-600 or sky-700 fill, in class strings and in CSS rules. Zinc turns
//       over with the theme and this purple doesn't, so the label is near black in light (2.4 to 2.9:1). Use text-white
//       or theme('colors.white'): 5.1:1 or more in both themes. Tints (bg-sky-600/35) are fine.
//   (j) a violet button (bg-sky-500 to 700, bg-accent, bg-accent-gradient) that names a focus ring of its own with no
//       distance: the ring touches a fill of its own colour, so nobody sees it. Use kw-focus: 2 px, 2 px away.
// 26g-2 (Rigel's finding 5 on #767): rose and amber are Tailwind's stock families in kwant, so
//   (f) text-white on an opaque bg-rose-50..500 or bg-amber-50..600 fails too (rose-500 3.67:1, amber-600 3.19:1),
//       hover: included; /alpha tints are fine. Use bg-rose-600 hover:bg-rose-700, or dark ink on amber.
//   (g) class lists split across lines (className="…", className={`…`}, const X = `…`) and CSS @apply statements
//       get the (c)/(f) checks on the whole string, reported at the line where it starts, and
//   (h) stock Tailwind red and orange hex / rgb() fail like their class names (use rose / amber).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const src = join(root, 'src');

// zinc and sky: same list as /home/maus/shared/ship-software-safely/mockup-kit/lint.py STOCK. emerald and violet:
// Tailwind 3's own hex, which map to kwant teal and sky (KWANT). All 50..950.
const SHADES = ['50', '100', '200', '300', '400', '500', '600', '700', '800', '900', '950'];
const STOCK = {
  zinc: '#fafafa #f4f4f5 #e4e4e7 #d4d4d8 #a1a1aa #71717a #52525b #3f3f46 #27272a #18181b #09090b',
  sky: '#f0f9ff #e0f2fe #bae6fd #7dd3fc #38bdf8 #0ea5e9 #0284c7 #0369a1 #075985 #0c4a6e #082f49',
  emerald: '#ecfdf5 #d1fae5 #a7f3d0 #6ee7b7 #34d399 #10b981 #059669 #047857 #065f46 #064e3b #022c22',
  violet: '#f5f3ff #ede9fe #ddd6fe #c4b5fd #a78bfa #8b5cf6 #7c3aed #6d28d9 #5b21b6 #4c1d95 #2e1065',
  // (h) from tailwindcss/colors 3.4. Not rose or amber: those are kwant's own (stock) families, e.g. #be123c is rose-700.
  red: '#fef2f2 #fee2e2 #fecaca #fca5a5 #f87171 #ef4444 #dc2626 #b91c1c #991b1b #7f1d1d #450a0a',
  orange: '#fff7ed #ffedd5 #fed7aa #fdba74 #fb923c #f97316 #ea580c #c2410c #9a3412 #7c2d12 #431407',
};
// The kwant family each stock family's hex should become.
const KWANT = { zinc: 'zinc', sky: 'sky', emerald: 'teal', violet: 'sky', red: 'rose', orange: 'amber' };
const HEX = new Map();
for (const [fam, list] of Object.entries(STOCK)) list.split(' ').forEach((h, i) => HEX.set(h, `${fam}-${SHADES[i]}`));
const rgbOf = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const RGB = new Map([...HEX.keys()].map((h) => [rgbOf(h).join(','), h]));

const hexRe = /#[0-9a-f]{6}(?:[0-9a-f]{2})?(?![0-9a-z_-])/gi;
const rgbRe = /rgba?\(\s*(\d{1,3})[\s,]+(\d{1,3})[\s,]+(\d{1,3})\b/gi;

// Families kwant doesn't use, and the kwant token that carries the meaning instead.
const OFF = {
  gray: 'zinc (kwant greys)', slate: 'zinc (kwant greys)', neutral: 'zinc (kwant greys)', stone: 'zinc (kwant greys)',
  red: 'rose, or text-bad / var(--kw-bad)', pink: 'rose, or text-bad / var(--kw-bad)',
  orange: 'amber, or text-warn / var(--kw-warn)', yellow: 'amber, or text-warn / var(--kw-warn)',
  lime: 'teal, or text-ok / var(--kw-ok)', green: 'teal, or text-ok / var(--kw-ok)',
  cyan: 'sky (lavender), or text-info / var(--kw-info)', blue: 'sky (lavender), or text-info; control only for "you have the wheel"',
  indigo: 'sky (lavender), or text-info / var(--kw-info)', purple: 'sky (lavender), or text-info / var(--kw-info)',
  fuchsia: 'sky (lavender), or text-info / var(--kw-info)',
  emerald: 'teal: text-ok, kw-chip-ok, kw-status-ok; solid buttons bg-teal-300 text-zinc-950 (scripts/retint-emerald-violet.mjs)',
  violet: 'sky (lavender) of the same shade, text-info, kw-focus or kw-btn-primary (scripts/retint-emerald-violet.mjs)',
};
const fams = Object.keys(OFF).join('|');
// bg-red-500, hover:text-slate-300/80, ring-blue-400, from-indigo-600 ..., and theme('colors.red.500')
const classRe = new RegExp(`(?<![\\w])(?:[\\w-]+-)?(${fams})-(50|[1-9]00|950)(?![\\w-])|colors\\.(${fams})\\.(50|[1-9]00|950)`, 'g');

// Exemptions: file (relative to frontend/) and the exact values allowed there. Each one says why.
const EXEMPT = [
  // A categorical picker: each space needs a different hue, not a status meaning or a kwant grey.
  // #0ea5e9 is SPACE_COLORS' "sky" swatch and its NAMED_COLORS alias for older rows; changing it would recolour saved spaces.
  // #10b981 and #8b5cf6 are its emerald and violet swatches, user-picked the same way (Mira's ruling, exemption 1).
  { file: 'src/spaces.ts', values: ['#0ea5e9', '#10b981', '#8b5cf6'], why: 'SPACE_COLORS categorical picker' },
  // The holo sticker's conic rainbow (.tk-holo, earned results only). #c4b5fd is one stop of the rainbow, not an accent (exemption 2).
  { file: 'src/styles/tickets.css', values: ['#c4b5fd'], why: 'holo conic gradient' },
  // Exemption 3, Chart SERIES_COLORS, needs no entry: the sweep's section A moved the series to kwant classes, so no #34d399 is left.
];
const exempt = (file, value) => EXEMPT.some((e) => e.file === file && e.values.includes(value.toLowerCase()));

function* walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) {
      if (name !== 'generated' && name !== 'node_modules') yield* walk(p);
    } else if (/\.(ts|tsx|css)$/.test(name)) yield p;
  }
}

// (c) One class list is one line here: the app writes each className, or each branch of a ternary, on one line.
const whiteRe = /(?<![\w-])text-white(?![\w-])/;
const lightSkyRe = /(?<![\w-])((?:[\w-]+:)*)bg-sky-(50|100|200|300|400|500)(?![\w/-])/g;
const brightRe = /(?<![\w-])((?:[\w-]+:)*hover:)brightness-(\d+)(?![\w-])/g;
// (f) stock rose and amber: white text needs rose-600 (4.70:1) or darker, amber-700 (5.02:1) or darker.
const warmRe = /(?<![\w-])((?:[\w-]+:)*)bg-(rose|amber)-(50|[1-9]00)(?![\w/-])/g;
const WHITE_ON = {
  rose: { 50: '1.10', 100: '1.20', 200: '1.41', 300: '1.89', 400: '2.69', 500: '3.67' },
  amber: { 50: '1.04', 100: '1.11', 200: '1.25', 300: '1.44', 400: '1.67', 500: '2.15', 600: '3.19' },
};
const WHITE_EXEMPT = [
  // None. List a real exemption here as { at: 'src/x.tsx:12', why: '...' }.
];
export function whiteOnLight(line) {
  if (!whiteRe.test(line)) return [];
  const out = [];
  for (const m of line.matchAll(lightSkyRe)) {
    const hover = /hover:/.test(m[1]);
    out.push(`${m[0]} under text-white is ${m[2] === '500' ? '3.76' : 'under 3.8'}:1: use ${hover ? `${m[1]}bg-sky-700` : `${m[1]}bg-sky-600`} (bg-sky-600 rests at 5.1:1, hover:bg-sky-700 is 7.0:1)`);
  }
  for (const m of line.matchAll(brightRe)) {
    if (+m[2] > 100) out.push(`${m[0]} next to text-white lightens the fill under white text (3.66:1 on the accent gradient): use kw-hover-deepen (or hover:bg-sky-700 on a flat bg-sky-600)`);
  }
  for (const m of line.matchAll(warmRe)) {
    const ratio = WHITE_ON[m[2]][m[3]];
    if (!ratio) continue;
    const hover = /hover:/.test(m[1]);
    out.push(m[2] === 'rose'
      ? `${m[0]} under text-white is ${ratio}:1: ${hover ? `use ${m[1]}bg-rose-700 (6.29:1), so hover deepens` : 'use bg-rose-600 (4.70:1) with hover:bg-rose-700 (6.29:1), or dark ink: text-zinc-950 (5.12:1 on rose-500)'}`
      : `${m[0]} under text-white is ${ratio}:1: use dark ink on amber, bg-amber-500 text-zinc-950 hover:bg-amber-400 (8.76:1, 11.27:1), or bg-amber-700 hover:bg-amber-800 with white (5.02:1, 7.09:1)`);
  }
  return out;
}

// (g) Whole class strings that span lines, and CSS @apply statements (which can span lines too). Each gets
// whiteOnLight on its whitespace-collapsed text and is reported at the line where it starts. One-line strings
// are already covered by the per-line scan, so only multi-line ones are returned here (no double reports).
const CLASS_STRING_RES = [
  /className=(["'])([\s\S]*?)\1/g, // className="…"
  /className=\{\s*`([^`]*)`/g, // className={`…`}
  /\bconst\s+[\w$]+\s*=\s*`([^`]*)`/g, // const X = `…`
];
export function multiLineClassStrings(text) {
  const out = [];
  for (const re of CLASS_STRING_RES)
    for (const m of text.matchAll(re)) {
      const body = m[m.length - 1];
      if (!body.includes('\n')) continue;
      const line = text.slice(0, m.index).split('\n').length;
      const list = body.replace(/\s+/g, ' ');
      for (const msg of [...whiteOnLight(list), ...zincOnPurple(list)]) out.push({ line, msg });
    }
  return out;
}
export function cssApplyWhite(text) {
  const out = [];
  for (const m of text.matchAll(/@apply\b([^;{}]*);/g)) {
    const line = text.slice(0, m.index).split('\n').length;
    for (const msg of whiteOnLight(m[1].replace(/\s+/g, ' '))) out.push({ line, msg: `@apply ${msg}` });
  }
  return out;
}

// (d) Flat CSS rules (innermost blocks, so rules inside @media and @layer count too).
const WHITE_CSS = /(?:^|[;{\s])color\s*:\s*(?:#fff(?:fff)?|white)\b|@apply[^;]*(?<![\w-])text-white(?![\w-])/i;
const BRIGHT_CSS = /filter\s*:[^;]*brightness\(\s*([\d.]+)(%?)\s*\)/i;
export function cssBrightHovers(text) {
  const rules = [];
  for (const m of text.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const sel = m[1].replace(/\/\*[\s\S]*?\*\//g, '').trim();
    const line = text.slice(0, m.index + m[1].length).split('\n').length;
    rules.push({ sels: sel.split(',').map((x) => x.trim()), body: m[2], line });
  }
  const whiteSel = new Set(rules.filter((r) => WHITE_CSS.test(r.body)).flatMap((r) => r.sels));
  const out = [];
  for (const r of rules) {
    const b = r.body.match(BRIGHT_CSS);
    if (!b || (b[2] ? +b[1] / 100 : +b[1]) <= 1) continue;
    const hover = r.sels.filter((x) => x.includes(':hover'));
    const base = (x) => x.replace(/:hover/g, '').replace(/:not\([^)]*\)/g, '').trim();
    if (hover.length && (WHITE_CSS.test(r.body) || hover.some((x) => whiteSel.has(x) || whiteSel.has(base(x)))))
      out.push({ line: r.line, msg: `${hover[0]} brightens white text on hover (${b[0]}): deepen the gradient instead, background-image: linear-gradient(135deg, theme('colors.sky.600') 0%, theme('colors.sky.700') 100%) (kw-hover-deepen)` });
  }
  return out;
}
// (e)
const RETIRED_STOP = /#7a62f0(?![0-9a-f])/gi;
const retired = (at, line) => [...line.matchAll(RETIRED_STOP)].map((m) => `${at} ${m[0]} is the retired accent light stop (4.35:1 under white): use bg-accent-gradient / var(--accent-gradient), or #745bef`);

// (i) A label that turns over with the theme on a purple that doesn't. Each quoted string is its own class list, so the
// two branches of a ternary aren't mixed up; what stands around them (a template's fixed part) counts with each branch.
const purpleRe = /(?<![\w-])((?:[\w-]+:)*)bg-sky-(600|700)(?![\w/-])/g;
const zincLabelRe = /(?<![\w-])((?:[\w-]+:)*)text-zinc-(50|100)(?![\w/-])/g;
const ON_PURPLE = "the label is near black in the light theme (under 3:1)";
export function zincOnPurple(line) {
  const quoted = [];
  const around = line.replace(/'([^'`]*)'|"([^"`]*)"/g, (_, a, b) => (quoted.push(a ?? b), ' '));
  const out = new Set();
  for (const list of [around, ...quoted, ...quoted.map((q) => `${around} ${q}`)]) {
    const words = new Set(list.split(/[\s`]+/));
    for (const [fill, on] of list.matchAll(purpleRe))
      for (const [label, at] of list.matchAll(zincLabelRe)) {
        if (on && at && on !== at) continue; // two different states, never seen together
        const state = on || at;
        if (words.has(`${state}text-white`)) continue; // that state has its own white label
        if (at && !on && [...words].some((w) => w.startsWith(`${at}bg-`))) continue; // or its own fill
        out.add(`${label} on ${fill}: ${ON_PURPLE}. Use text-white`);
      }
  }
  return [...out];
}
export const cssVars = (text) => [...text.matchAll(/(--[\w-]+)\s*:\s*([^;{}]+)/g)].map((m) => [m[1], m[2]]);
const PURPLE_CSS = /rgb\(\s*var\(--kw-sky-(?:600|700)\)\s*\)|theme\(\s*['"]?colors\.sky\.(?:600|700)['"]?\s*\)/;
const ZINC_CSS = /rgb\(\s*var\(--kw-zinc-(?:50|100)\)\s*\)|theme\(\s*['"]?colors\.zinc\.(?:50|100)['"]?\s*\)/;
export function cssZincOnPurple(text, vars = cssVars(text)) {
  // A value with its custom properties written out, every definition of each (a theme can have its own).
  const full = (v, deep = 0) => (deep > 4 ? v : v.replace(/var\((--[\w-]+)\)/g, (m, name) => {
    const defs = vars.filter(([n]) => n === name);
    return defs.length ? defs.map(([, d]) => full(d, deep + 1)).join(' ') : m;
  }));
  const plain = text.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));
  const out = [];
  for (const m of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const line = plain.slice(0, m.index + m[1].length).split('\n').length;
    const value = (prop) => [...m[2].matchAll(new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+)`, 'g'))].map((d) => full(d[1]));
    const purple = value('background(?:-color|-image)?').some((v) => PURPLE_CSS.test(v) && !v.includes('color-mix'));
    if (purple && value('color').some((v) => ZINC_CSS.test(v)))
      out.push({ line, msg: `${m[1].trim().split('\n').pop().trim()} has a zinc label on a sky-600 or sky-700 fill: ${ON_PURPLE}. Use theme('colors.white')` });
    for (const a of m[2].matchAll(/@apply\b([^;]*)/g)) for (const msg of zincOnPurple(a[1])) out.push({ line, msg: `@apply ${msg}` });
  }
  return out;
}

// (j) A button's class list is often put together: `${btn} bg-sky-600`, with the ring in btn. So this reads every string of
// a file with the constants it names filled in (its own, and ones it imports), one reading per branch of a ternary.
// Switches, checkboxes and tabs count as buttons here. Some colour a track beside or inside the control that has the
// focus, so a fill can hang on peer-checked: and the like, and a ring on peer-focus-visible: or group-focus-visible:.
const VIOLET = /(?<![\w:-])(?:(?:(?:peer-|group-)?(?:checked|aria-(?:checked|selected|pressed)|data-\[[^\]\s]+\])|has-\[[^\]\s]+\]):)?bg-(?:sky-[567]00|accent|accent-gradient)(?![\w/-])|(?<![\w:-])kw-(?:btn|button)-primary(?![\w-])/;
const FOCUSED = String.raw`(?:(?:peer-|group-)?focus(?:-visible)?|has-\[[^\]\s]*:focus-visible\]):`;
const OWN_RING = new RegExp(String.raw`(?<![\w:-])${FOCUSED}(?:outline|ring)(?!-none|-offset)(?![\w])`);
const AWAY = new RegExp(String.raw`(?<![\w-])(?:kw-focus|(?:${FOCUSED})?(?:outline|ring)-offset-(?:[1248]|\[[1-9]px\]))(?![\w-])`);
const TOUCHES = new RegExp(String.raw`(?<![\w-])(?:${FOCUSED})?(?:-outline-offset-|(?:outline|ring)-offset-(?:0(?![\w-])|\[-))`);
const KW_FOCUS = /(?<![\w-])kw-focus(?![\w-])/;
const NO_OUTLINE = /(?<![\w:-])focus(?:-visible)?:outline-none(?![\w-])/;
/** Where a bar cuts off what sticks out: inside the button, and then white, the only one you see on violet. */
const INSIDE = /(?=.*(?<![\w-])focus-visible:-outline-offset-[24](?![\w-]))(?=.*(?<![\w-])focus-visible:outline-white(?![\w-]))/;
/** Why this class list hides its focus ring, or null. */
export function ringOnViolet(list) {
  if (KW_FOCUS.test(list) && NO_OUTLINE.test(list)) return `kw-focus next to ${list.match(NO_OUTLINE)[0]}, which takes its ring away. Drop ${list.match(NO_OUTLINE)[0]}`;
  const own = VIOLET.test(list) && (OWN_RING.test(list) || KW_FOCUS.test(list));
  if (!own || INSIDE.test(list) || (AWAY.test(list) && !TOUCHES.test(list))) return null;
  const from = list.match(/(?<![\w:-])(?:(?:peer|group)-focus(?:-visible)?|has-\[[^\]\s]*:focus-visible\]):/)?.[0];
  return `${list.match(VIOLET)[0]} with a focus ring that touches it: violet on violet, so nobody sees it. ${from ? `Add ${from}outline-offset-2` : 'Use kw-focus (2 px, 2 px away) instead of a ring of its own'}`;
}
const isQuote = (c) => c === '"' || c === "'" || c === '`';
/** The string that starts at `i`: where it ends and its pieces, text or the code in ${…}. Null if it isn't a string. */
function stringAt(t, i) {
  const q = t[i], parts = [];
  let text = '', j = i + 1;
  for (; j < t.length && t[j] !== q; j++) {
    if (t[j] === '\\') text += t[++j];
    else if (t[j] === '\n' && q !== '`') return null;
    else if (q === '`' && t.startsWith('${', j)) {
      const from = j + 2;
      let depth = 1;
      for (j = from; j < t.length; j++) {
        if (isQuote(t[j])) j = (stringAt(t, j)?.end ?? j + 1) - 1;
        else if (t[j] === '{') depth++;
        else if (t[j] === '}' && --depth === 0) break;
      }
      parts.push({ text }, { code: t.slice(from, j) });
      text = '';
    } else text += t[j];
  }
  return j < t.length ? { end: j + 1, parts: [...parts, { text }] } : null;
}
/** Every string in a file, also inside ${…}. An apostrophe in a word (don't) and comments aren't strings. */
function* strings(t, base = 0) {
  for (let i = 0; i < t.length; i++) {
    if (t.startsWith('/*', i)) i = Math.max(i, t.indexOf('*/', i + 2) + 1);
    else if (t.startsWith('//', i) && t[i - 1] !== ':') i = t.indexOf('\n', i) < 0 ? t.length : t.indexOf('\n', i);
    else if (isQuote(t[i]) && !(t[i] === "'" && /\w/.test(t[i - 1] ?? ''))) {
      const s = stringAt(t, i);
      if (!s) continue;
      yield { at: base + i, parts: s.parts };
      let from = i + 1;
      for (const p of s.parts) if (p.code !== undefined) { from = t.indexOf(p.code, from); yield* strings(p.code, base + from); from += p.code.length; }
      i = s.end - 1;
    }
  }
}
const named = (t) => new Map([...t.matchAll(/\bconst\s+([\w$]+)[^=\n]*=\s*(?=['"`])/g)].map((m) => [m[1], stringAt(t, m.index + m[0].length)]).filter(([, s]) => s));
/** What the pieces of a string can read, constants filled in. `consts` looks a name up; an unknown one reads as nothing. */
function readings(parts, consts, depth = 0) {
  if (depth > 6) return [''];
  return parts.reduce((so, p) => {
    if (p.text !== undefined) return so.map((x) => x + p.text);
    const name = p.code.trim().match(/^[\w$]+/)?.[0], whole = name && consts(name);
    let to;
    if (whole && !/[?&|]/.test(p.code)) to = readings(whole.parts, consts, depth + 1);
    else {
      to = [...strings(p.code)].filter((s) => !/[=!]==\s*$/.test(p.code.slice(0, s.at))).flatMap((s) => readings(s.parts, consts, depth + 1));
      for (const m of p.code.matchAll(/[?:]\s*([\w$]+)\s*(?=:|$)/g)) if (consts(m[1])) to.push(...readings(consts(m[1]).parts, consts, depth + 1));
      if (!to.length) to = [''];
    }
    return [...new Set(so.flatMap((x) => to.map((y) => x + y)))].slice(0, 256);
  }, ['']);
}
/** Every place in these files ([{ file, text }]) where a violet button, switch, box or tab hides its ring. */
export function hiddenRings(files) {
  const own = new Map(files.map(({ file, text }) => [file, named(text)])), out = [];
  const shared = new Map(files.flatMap(({ file, text }) => [...text.matchAll(/\bexport const ([\w$]+)/g)].map((m) => [m[1], own.get(file).get(m[1])])).filter(([, s]) => s));
  for (const { file, text } of files) {
    const imports = [...text.matchAll(/\bimport\s[^;]*?from/g)].map((m) => m[0]).join(' ');
    const names = new Set(imports.match(/[\w$]+/g)), consts = (name) => own.get(file).get(name) ?? (names.has(name) ? shared.get(name) : undefined);
    if (!VIOLET.test(text) && !KW_FOCUS.test(text) && ![...shared.keys()].some((name) => names.has(name))) continue;
    for (const { at, parts } of strings(text)) {
      const why = readings(parts, consts).map(ringOnViolet).find(Boolean);
      if (!why) continue;
      out.push(`${file}:${text.slice(0, at).split('\n').length} ${why}`);
    }
  }
  return out;
}

export function scan() {
  const out = [];
  const vars = [...walk(src)].filter((p) => p.endsWith('.css')).flatMap((p) => cssVars(readFileSync(p, 'utf8')));
  for (const p of walk(src)) {
    const file = relative(root, p).split('\\').join('/');
    const text = readFileSync(p, 'utf8');
    if (file.endsWith('.css')) {
      for (const h of cssBrightHovers(text)) out.push(`${file}:${h.line} ${h.msg}`);
      for (const h of cssApplyWhite(text)) if (!WHITE_EXEMPT.some((e) => e.at === `${file}:${h.line}`)) out.push(`${file}:${h.line} ${h.msg}`);
      for (const h of cssZincOnPurple(text, vars)) out.push(`${file}:${h.line} ${h.msg}`);
    } else {
      for (const h of multiLineClassStrings(text)) if (!WHITE_EXEMPT.some((e) => e.at === `${file}:${h.line}`)) out.push(`${file}:${h.line} ${h.msg}`);
    }
    text.split('\n').forEach((line, i) => {
      const at = `${file}:${i + 1}`;
      out.push(...retired(at, line));
      for (const m of line.matchAll(hexRe)) {
        const h = m[0].slice(0, 7).toLowerCase();
        if (HEX.has(h) && !exempt(file, h)) {
          const [stock, n] = HEX.get(h).split('-');
          const fam = KWANT[stock];
          if (stock === 'red' || stock === 'orange') out.push(`${at} stock Tailwind ${HEX.get(h)} ${m[0]} is outside kwant's palette: use ${OFF[stock]} (${fam}-${n}, theme('colors.${fam}.${n}'))`);
          else out.push(`${at} stock Tailwind ${HEX.get(h)} ${m[0]}: use kwant's ${fam}-${n} (class ${fam}-${n}, theme('colors.${fam}.${n}')) or a --kw-* token`);
        }
      }
      for (const m of line.matchAll(rgbRe)) {
        const h = RGB.get(`${+m[1]},${+m[2]},${+m[3]}`);
        if (h && !exempt(file, h)) out.push(`${at} stock Tailwind ${HEX.get(h)} as ${m[0]}): use kwant's ${HEX.get(h)} or a --kw-* token`);
      }
      for (const m of line.matchAll(classRe)) {
        const fam = m[1] ?? m[3];
        if (!exempt(file, m[0])) out.push(`${at} ${m[0]} is outside kwant's palette: use ${OFF[fam]}`);
      }
      if (!file.endsWith('.css')) for (const msg of zincOnPurple(line)) out.push(`${at} ${msg}`);
      if (!file.endsWith('.css') && !WHITE_EXEMPT.some((e) => e.at === at)) for (const msg of whiteOnLight(line)) out.push(`${at} ${msg}`);
    });
  }
  readFileSync(join(root, 'tailwind.config.js'), 'utf8').split('\n').forEach((line, i) => out.push(...retired(`tailwind.config.js:${i + 1}`, line)));
  return out;
}

test('frontend/src stays in the kwant palette (no stock zinc/sky hex, no off-theme colour families, no white on light lavender, no zinc label on purple)', () => {
  const hits = scan();
  assert.deepEqual(hits, [], `${hits.length} place(s) bypass kwant's look:\n  ${hits.join('\n  ')}\n`);
});

test('a violet button, switch, box or tab never hides its focus ring: kw-focus, or a distance of its own', () => {
  const files = [...walk(src)].filter((p) => !p.endsWith('.css')).map((p) => ({ file: relative(root, p), text: readFileSync(p, 'utf8') }));
  const hits = hiddenRings(files);
  assert.deepEqual(hits, [], `${hits.length} violet control(s) with a ring nobody sees:\n  ${hits.join('\n  ')}\n`);
});

test('the ring check itself: put-together class lists, branches, imports, switches and tabs; not tints or quiet buttons', () => {
  const lines = (text, more = []) => hiddenRings([{ file: 'x.tsx', text }, ...more]).filter((h) => h.startsWith('x.tsx')).map((h) => +h.match(/x\.tsx:(\d+)/)[1]);
  const ring = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500';
  assert.deepEqual(lines(`const btn =\n  'px-3 ${ring}';\nconst main = \`\${btn} bg-sky-600 text-white\`;\nconst quiet = \`\${btn} bg-zinc-800\`;`), [3], 'the ring in one constant, the fill in another');
  assert.deepEqual(lines(`const ring = '${ring}';\nconst btn = \`px-3 \${ring}\`;\n<button className={\`\${btn} bg-sky-500\`} />\n<button className={\`\${btn} \${on ? 'bg-accent' : 'border'}\`} />`), [3, 4], 'two steps away, and a branch');
  assert.deepEqual(lines(`<button className="bg-sky-600 focus:outline-none focus-visible:ring-2 focus-visible:ring-sky-300" />`), [1], 'a ring as a shadow');
  assert.equal(lines(`import { MAIN } from './y';\n<button className={\`h-8 \${MAIN}\`} />`, [{ file: 'y.tsx', text: `const r = '${ring}';\nexport const MAIN = 'bg-sky-600 ${ring}';` }]).length, 1, 'imported');
  assert.deepEqual(lines(`<p>Don't, it's</p>\n<button className="bg-sky-600 ${ring}" />\n// a \` in a comment\n<button className="bg-accent-gradient ${ring}" />`), [2, 4], 'apostrophes and comments');
  assert.deepEqual(lines(`<button className="kw-focus bg-sky-600 focus-visible:outline-offset-0" />\n<button className="bg-sky-600 ${ring} focus-visible:-outline-offset-2" />`), [1, 2], 'no distance, or inside the violet');
  const fine = ['kw-focus bg-sky-600', 'kw-focus bg-sky-600 focus-visible:-outline-offset-4 focus-visible:outline-white', `bg-sky-600 ${ring} focus-visible:outline-offset-2`, `bg-sky-600 ${ring} focus-visible:outline-offset-1`, 'bg-sky-600 focus-visible:ring-2 focus-visible:ring-offset-2', `bg-sky-500/10 ${ring}`, `hover:bg-sky-600 ${ring}`, `bg-zinc-800 ${ring}`, 'bg-sky-600 focus:outline-none', 'bg-sky-600 text-white'];
  assert.deepEqual(lines(fine.map((c) => `<button className="${c}" />`).join('\n')), []);
  assert.deepEqual(lines(`<button\n  role="switch"\n  onClick={() => {\n    flip();\n  }}\n  className={\`${ring} \${on ? 'bg-sky-600' : 'bg-zinc-700'}\`}\n/>\n<button role="tab" className={\`${ring} \${on ? 'bg-accent' : 'text-ink2'}\`} />`), [6, 8], 'a switch and a tab');
  const peer = ring.replaceAll('focus-visible', 'peer-focus-visible'), group = ring.replaceAll('focus-visible', 'group-focus-visible');
  assert.deepEqual(lines(`<span className="peer-checked:bg-sky-600 ${peer}" />\n<span className={\`${group} \${on ? 'bg-sky-600' : 'bg-zinc-800'}\`} />\n<label className="has-[:checked]:bg-accent has-[:focus-visible]:ring-2" />`), [1, 2, 3], 'the track beside or inside the control');
  assert.deepEqual(lines(`<span className="peer-checked:bg-sky-600 ${peer} peer-focus-visible:outline-offset-2" />\n<span className="bg-sky-600 ${group} group-focus-visible:outline-offset-2" />`), [], 'the same, with a distance');
  assert.deepEqual(lines(`const ring = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300';\n<button className={\`kw-btn-primary mt-3 \${ring}\`} />\n<button className="kw-btn-primary" />\n<button className={\`kw-btn-ghost \${ring}\`} />`), [2], 'kw-btn-primary is violet and has a ring already');
  assert.deepEqual(lines(`<button className="kw-focus focus:outline-none bg-sky-600" />\n<a className={\`kw-focus \${quiet} focus-visible:outline-none\`} />\n<p className="kw-focus outline-none" />`), [1, 2], 'kw-focus with its outline taken away');
  assert.deepEqual(lines(`<button className={\`${ring} \${on ? 'border' : 'text-zinc-200'}\`}><i className="bg-sky-600" /></button>`), [], 'the fill of something inside');
});

test('the guard itself catches what it should and lets kwant tokens through', () => {
  const t = (s) => [...s.matchAll(classRe)].map((m) => m[0]);
  assert.deepEqual(t('bg-red-500/20 hover:text-slate-300 ring-blue-400 theme(\'colors.orange.400\')'), ['bg-red-500', 'text-slate-300', 'ring-blue-400', 'colors.orange.400']);
  assert.deepEqual(t('bg-rose-500 text-zinc-400 border-sky-400 bg-teal-300 text-bad text-ok'), []);
  assert.deepEqual(t('text-emerald-300 hover:bg-violet-500/80 accent-emerald-500 theme(colors.violet.400)'), ['text-emerald-300', 'bg-violet-500', 'accent-emerald-500', 'colors.violet.400']);
  assert.equal(HEX.get('#059669'), 'emerald-600');
  assert.equal(HEX.get('#a78bfa'), 'violet-400');
  assert.equal(HEX.get('#38bdf8'), 'sky-400');
  assert.equal(RGB.get('39,39,42'), '#27272a');
  assert.ok(!'#1d1840 #6c58e0 #9d8fff'.match(hexRe).some((h) => HEX.has(h)), 'kwant retinted values are fine');
  assert.ok(exempt('src/spaces.ts', '#0EA5E9') && !exempt('src/components/Sidebar.tsx', '#0ea5e9'));
  assert.ok(exempt('src/spaces.ts', '#10b981') && exempt('src/styles/tickets.css', '#c4b5fd') && !exempt('src/styles/tickets.css', '#a78bfa'));
  // (c) white text on a light lavender
  assert.equal(whiteOnLight("'bg-sky-500 text-white border-sky-400'").length, 1);
  assert.equal(whiteOnLight('bg-sky-500 hover:bg-sky-400 text-white').length, 2);
  assert.equal(whiteOnLight('bg-accent-gradient text-white hover:brightness-110').length, 1);
  assert.equal(whiteOnLight('bg-sky-600 text-white hover:bg-sky-700').length, 0);
  assert.equal(whiteOnLight('bg-sky-500/10 text-white disabled:hover:brightness-100').length, 0, 'tints and a no-op brightness are fine');
  assert.equal(whiteOnLight('bg-sky-500 text-zinc-950 hover:brightness-110').length, 0, 'only white text');
  assert.equal(whiteOnLight('kw-hover-deepen bg-accent-gradient text-white').length, 0);
  // (d) CSS hovers that brighten white text
  const css = `.a { color: #fff; background: x; }\n.a:hover { filter: brightness(1.08); }\n.b { color: #fff; }\n.b:hover:not(:disabled) { filter: brightness(108%); }\n.c:hover { filter: brightness(1.1); }\n.d { color: #fff; }\n.d:hover { filter: brightness(1); }\n.e { @apply text-white; }\n.e:hover { filter: saturate(1.2) brightness(1.2); }`;
  assert.deepEqual(cssBrightHovers(css).map((h) => h.line), [2, 4, 9], 'white base + brightness > 1 only');
  // (f) white text on light stock rose and amber; tints, dark ink and rose-600+/amber-700+ are fine
  assert.equal(whiteOnLight('bg-rose-600 text-white hover:bg-rose-500').length, 1, 'rose hover that lightens');
  assert.equal(whiteOnLight('bg-rose-600 text-white hover:bg-rose-700').length, 0);
  assert.equal(whiteOnLight('bg-amber-600 text-white shadow-sm hover:bg-amber-500').length, 2, 'amber rest and hover');
  assert.equal(whiteOnLight('bg-amber-500 text-zinc-950 hover:bg-amber-400').length, 0, 'dark ink on amber');
  assert.equal(whiteOnLight('bg-amber-700 text-white hover:bg-amber-800').length, 0);
  assert.equal(whiteOnLight('bg-rose-500 text-zinc-950 hover:bg-rose-400').length, 0, 'dark ink on rose');
  assert.equal(whiteOnLight('text-white hover:bg-rose-500/10 bg-amber-400/20').length, 0, 'alpha tints are fine');
  assert.equal(whiteOnLight('dark:hover:bg-rose-300 text-white').length, 1, 'any variant prefix');
  assert.equal(whiteOnLight('bg-[#be123c] hover:bg-rose-800 text-white').length, 0);
  // (g) a class list split across lines, and @apply in CSS
  const tsx = "const ok = 1;\nconst B = `px-3 text-white\n  bg-rose-600 hover:bg-rose-500`;\n<div className=\"a\n  bg-amber-600 text-white\" />\n<b className={`text-white\n bg-sky-500`} />\n<i className=\"text-white bg-rose-500\" />";
  assert.deepEqual(multiLineClassStrings(tsx).map((h) => h.line), [4, 6, 2], 'multi-line strings, at their first line; one-liners are left to the line scan');
  assert.deepEqual(multiLineClassStrings('const B = `bg-rose-600 text-white\n hover:bg-rose-700`;'), []);
  const applyCss = '.a { @apply bg-sky-500\n  text-white; }\n.b { @apply bg-rose-600 text-white hover:bg-rose-700; }\n.c { @apply text-white; background: red; }\n.d { @apply bg-amber-500 text-zinc-950; }';
  assert.deepEqual(cssApplyWhite(applyCss).map((h) => h.line), [1]);
  // (h) stock red and orange hex point to rose and amber; rose and amber hex are kwant's own
  assert.equal(HEX.get('#ef4444'), 'red-500');
  assert.equal(HEX.get('#ea580c'), 'orange-600');
  assert.equal(RGB.get('220,38,38'), '#dc2626');
  assert.ok(!HEX.has('#be123c') && !HEX.has('#f59e0b'), 'rose and amber hex stay allowed');
  // (i) a zinc label on a full purple fill
  assert.equal(zincOnPurple('<b className="bg-sky-700 text-zinc-50 disabled:opacity-40">').length, 1);
  assert.equal(zincOnPurple("`${btn} bg-sky-600 ${on ? 'text-zinc-100' : 'text-white'}`").length, 1, 'fill around, label in a branch');
  assert.equal(zincOnPurple("'hover:bg-sky-600 text-zinc-100'").length, 1, 'purple on hover only');
  assert.equal(zincOnPurple("'bg-sky-600 text-white hover:text-zinc-50'").length, 1, 'zinc on hover only');
  assert.deepEqual(zincOnPurple("on ? 'bg-sky-600 text-white' : 'text-zinc-300 hover:text-zinc-100'"), [], 'two branches');
  assert.deepEqual(zincOnPurple("'text-zinc-100 hover:bg-sky-600 hover:text-white'"), [], 'white where it is purple');
  assert.deepEqual(zincOnPurple("'bg-sky-600/35 text-zinc-100' 'bg-sky-500/15 text-zinc-50' 'bg-sky-500 text-zinc-950'"), [], 'tints, and dark ink on sky-500');
  assert.deepEqual(multiLineClassStrings('const B = `px-3 text-zinc-50\n bg-sky-700`;').map((h) => h.line), [1]);
  const purpleCss = ".a { background: linear-gradient(135deg, rgb(var(--kw-sky-600)), rgb(var(--kw-sky-700))); color: rgb(var(--kw-zinc-50)); }\n.b { --on: theme('colors.sky.600'); --t: theme('colors.zinc.100'); }\n.c { background: var(--on); color: var(--t); }\n.d { @apply bg-sky-700 text-zinc-50; }\n.e { background: rgb(var(--kw-sky-600)); color: theme('colors.white'); }\n.f { background: rgb(var(--kw-sky-600) / 0.3); color: rgb(var(--kw-zinc-50)); }\n.g { border-color: rgb(var(--kw-sky-600)); color: rgb(var(--kw-zinc-50)); }";
  assert.deepEqual(cssZincOnPurple(purpleCss).map((h) => h.line), [1, 3, 4], 'gradient, custom properties and @apply; not white, a tint or an edge');
  // (e) the retired stop, any case; the rgb tint is fine
  assert.equal(retired('x', 'from-[#7A62F0] #7a62f0 #745bef rgb(122 98 240 / 0.2)').length, 2);
});

// ---------------------------------------------------------------------------------------------------- both themes
// new-look-foundation (PR A, plan.md D7): the Lantern tokens in src/styles/look.json, checked in both themes. Text
// pairs need 4.5:1 (WCAG AA), control edges, the accent fill and the focus ring 3:1 against what they sit on.
const look = JSON.parse(readFileSync(join(src, 'styles/look.json'), 'utf8'));
const lum = (hex) => {
  const [r, g, b] = rgbOf(hex).map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

for (const theme of ['dark', 'light']) {
  test(`Lantern ${theme}: text, status, accent and focus clear WCAG AA on every surface`, () => {
    const c = look.color[theme];
    const r = look.ramps[theme];
    const bad = [];
    const need = (fg, bg, min, label) => {
      const v = ratio(fg, bg);
      if (v < min) bad.push(`${label}: ${v.toFixed(2)} < ${min}`);
    };
    // new-look-layers 1a: shellSide is the floating sidebar's fill, so it carries every text pair. shellCanvas
    // never carries text (direction.md rule 1), so it isn't in this list.
    for (const s of ['canvas', 'panel', 'raised', 'sunken', 'overlay', 'shellSide']) {
      for (const t of ['ink', 'ink2', 'muted', 'accentInk', 'ok', 'working', 'warn', 'warnText', 'bad']) need(c[t], c[s], 4.5, `${t} on ${s}`);
      for (const t of ['borderControl', 'focus']) need(c[t], c[s], 3, `${t} on ${s}`);
    }
    need(c.onAccent, c.accent, 4.5, 'onAccent on accent');
    // new-look-layers 2 + light-rail (light-rail/design.md): icons and the dot's number are text; the ring, the focus
    // ring and the count's outer edge are 3:1 edges against the capsule. railFocus is also the lit Help/Settings
    // icon on railTile, so it is text there.
    need(c.railIcon, c.railCapsule, 4.5, 'railIcon on railCapsule');
    need(c.railIcon, c.railTile, 4.5, 'railIcon on railTile');
    need(c.railFocus, c.railTile, 4.5, 'railFocus on railTile');
    need(c.railDotInk, c.railDot, 4.5, 'railDotInk on railDot');
    for (const t of ['railRing', 'railFocus']) need(c[t], c.railCapsule, 3, `${t} on railCapsule`);
    if (theme === 'light') {
      // Light: the capsule is the sidebar's own sheet (= shellSide), edged by --kw-sh-shell like the sidebar, so it
      // has no 3:1 rule against the canvas. The yellow count is 1.48:1 on it, so its 1 px railDotEdge carries the edge.
      assert.equal(c.railCapsule, c.shellSide, 'light capsule = shell side');
      need(c.railDotEdge, c.railCapsule, 3, 'railDotEdge on railCapsule');
      need(c.railDotEdge, c.railDot, 3, 'railDotEdge on railDot');
    } else {
      // Dark: the capsule is the lightest surface and the yellow count clears 3:1 on it; no edge is drawn.
      need(c.railDot, c.railCapsule, 3, 'railDot on railCapsule');
      assert.equal(c.railDotEdge, c.railDot, 'dark dot edge = the dot (light-only rule in layers.css)');
    }
    need(c.onAccent, c.accentHover, 4.5, 'onAccent on accentHover');
    for (const [t, s] of [['ok', 'okSoft'], ['working', 'workingSoft'], ['warn', 'warnSoft'], ['warnText', 'warnSoft'], ['bad', 'badSoft'], ['accentInk', 'accentSoft']]) need(c[t], c[s], 4.5, `${t} on ${s}`);
    // The ramp shades most text sits in today (A2 moves the rest onto ink/ink2/muted).
    for (const sh of ['50', '100', '200', '300', '400']) need(r.zinc[sh], c.panel, 4.5, `zinc-${sh} on panel`);
    for (const fam of ['sky', 'rose', 'amber', 'teal']) need(r[fam]['300'], c.panel, 4.5, `${fam}-300 on panel`);
    need('#ffffff', r.sky['600'], 4.5, 'white on sky-600');
    need('#ffffff', r.sky['700'], 4.5, 'white on sky-700');
    assert.deepEqual(bad, []);
  });
}

test('both themes name the same tokens and every ramp has all 11 shades', () => {
  assert.deepEqual(Object.keys(look.color.light).sort(), Object.keys(look.color.dark).sort());
  for (const theme of ['dark', 'light'])
    for (const fam of ['zinc', 'sky', 'rose', 'amber', 'teal']) assert.deepEqual(Object.keys(look.ramps[theme][fam]), SHADES, `${theme} ${fam}`);
});
