#!/usr/bin/env node
// new-look-calm-pass (A2): the calm-pass codemod. Safe to run any number of times: every rewrite maps an old
// name onto a name the pass never rewrites again, so a second run changes nothing (`--check` proves it).
//
//   node scripts/calmPass.mjs                 rewrite frontend/src
//   node scripts/calmPass.mjs --check         change nothing; exit 1 if a rewrite is still due
//   node scripts/calmPass.mjs path/a.tsx ...  only these files (an open PR whose conflict is only class names)
//   --legacy-body   also map the old 14 px `text-body` to `text-ui`. Automatic when tailwind.config.js still has
//                   the pre-A2 scale (`'2xs'`); pass it by hand on a branch cut before A2 that added new text-body.
//
// Passes (plan §4 A2, D5, Mira audit §2):
//   sizes      text-[Npx|rem], text-xs..9xl, text-2xs, CSS font-size, style fontSize -> the five sizes:
//              meta 12 · ui 14 · body 16 · title 20 · display 28 (look.json > type)
//   status     rose / amber / teal classes -> bad / warn / ok (solid fill under text becomes the soft pair)
//   contrast   text-zinc-600 (and placeholder) -> text-zinc-500 (zinc-600 is 3.6:1 dark, 3.9:1 light)
//   hex        #rgb / #rrggbb[aa] in arbitrary classes, arbitrary values, CSS and TSX style strings -> the nearest
//              Lantern token (semantic first, then the zinc / sky ramps) for the theme the rule is written for
//   labels     uppercase + tracking-* (classes) and text-transform: uppercase + letter-spacing (CSS) -> sentence case
//   pills      outline pills (rounded-full + bare border, no fill) -> quiet filled chips (bg-raised)
//   buttons    so-btn*, tk-btn*, kw-dv-status-btn*, tg-icbtn -> .kw-button + primary / quiet / danger (Button.tsx)
//   islands    dark-only literals (foundation impl.md D7): a backdrop (inset-0 + bg-black/N or a near-black rgb) -> bg-scrim;
//              a near-black or #2c2552 panel fill -> bg-overlay; a black drop shadow -> shadow-float / shadow-panel.
//              Other bg-black/N (code wells) -> bg-sunken; a white inset 1px line -> ring-hairline.
//              The image viewer (kw-viewer-in) stays black on purpose.
//   lightSafe  CSS rgb(255 255 255 / a) and near-black rgb(): field borders -> control edge, rings -> hairline,
//              fills -> ink/a, backdrops -> scrim, panels -> sunken / overlay (Mira design-check M2; rule below).
//
// Files listed in KEEP_HEX keep their hexes on purpose (art palettes, brand marks, stored data); impl.md says why.
import { readFileSync, writeFileSync, readdirSync, statSync, existsSync } from 'node:fs';
import { join, relative, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const SRC = join(ROOT, 'src');
const TESTS = join(ROOT, 'tests');
const args = process.argv.slice(2);
const CHECK = args.includes('--check');
const QUIET = args.includes('--quiet');
const files = args.filter((a) => !a.startsWith('--'));
const tw = readFileSync(join(ROOT, 'tailwind.config.js'), 'utf8');
const LEGACY_BODY = args.includes('--legacy-body') || /['"]2xs['"]\s*:/.test(tw);

// Art palettes, brand marks and stored user data: their hexes are content, not UI colour (impl.md "rawHex").
export const KEEP_HEX = new Set([
  'components/ModernAvatar.tsx', // pixel-art creature palette (Iris owns the avatar, #1587 redraws it)
  'buddies.ts', // the 12x12 buddy art palette (new look D, mockup-kit/v2/buddies.py)
  'avatarFaces.ts', // creature face palette (same)
  'components/AvatarMood.tsx', // creature mood palette (same)
  'components/ideas/JarArt.tsx', // the idea-jar illustration
  'spaces.ts', // the space colours a person picks; stored as hex in their data
  'dev/fixtures.ts', // dev-mode sample data
  'business/art.ts', // Business app tiles, one colour pair per tool
  'business/OttoMark.tsx', // Otto, the Business lead bot's drawing
  'business/styles.ts', // the website styles Otto's site bot builds from: content for the brief, not kwant's UI
  'styles/look.json',
  'appearance.ts',
]);
const SKIP_DIRS = new Set(['generated', 'node_modules']);

// ---------------------------------------------------------------- palette (from look.json, both themes)
const look = JSON.parse(readFileSync(join(SRC, 'styles/look.json'), 'utf8'));
const SEMANTIC = {
  // class name -> look.json colour key; css var is --kw-<kebab(key)>-rgb
  ink: 'ink', ink2: 'ink2', muted: 'muted', canvas: 'canvas', panel: 'panel', raised: 'raised', sunken: 'sunken',
  overlay: 'overlay', accent: 'accent', 'accent-hover': 'accentHover', 'accent-ink': 'accentInk', 'accent-tint': 'accentSoft',
  'control-edge': 'borderControl', ok: 'ok', 'ok-soft': 'okSoft', warn: 'warn', 'warn-soft': 'warnSoft', bad: 'bad',
  'bad-soft': 'badSoft', working: 'working', 'working-soft': 'workingSoft',
};
const kebab = (s) => s.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);
function rgbOf(hex) {
  let h = hex.replace('#', '');
  if (h.length === 3 || h.length === 4) h = [...h].map((c) => c + c).join('');
  const n = (i) => parseInt(h.slice(i, i + 2), 16);
  return { r: n(0), g: n(2), b: n(4), a: h.length === 8 ? n(6) / 255 : 1 };
}
function palette(theme) {
  const out = [];
  for (const [cls, key] of Object.entries(SEMANTIC)) {
    const v = look.color[theme][key];
    if (v && v.startsWith('#')) out.push({ cls, cssVar: `--kw-${kebab(key)}-rgb`, ...rgbOf(v) });
  }
  for (const fam of ['zinc', 'sky']) {
    for (const [shade, v] of Object.entries(look.ramps[theme][fam])) out.push({ cls: `${fam}-${shade}`, cssVar: `--kw-${fam}-${shade}`, ...rgbOf(v) });
  }
  out.push({ cls: 'black', cssVar: '--kw-black', ...rgbOf(look.ramps[theme].black) });
  return out;
}
const PAL = { dark: palette('dark'), light: palette('light') };
function nearest(hex, theme = 'dark') {
  const c = rgbOf(hex);
  let best = null;
  let bd = Infinity;
  for (const p of PAL[theme]) {
    const rm = (c.r + p.r) / 2;
    const d = (2 + rm / 256) * (c.r - p.r) ** 2 + 4 * (c.g - p.g) ** 2 + (2 + (255 - rm) / 256) * (c.b - p.b) ** 2;
    if (d < bd) { bd = d; best = p; }
  }
  return { ...best, alpha: c.a };
}
const alphaPct = (a) => Math.round(a * 100);
const fmtA = (a) => String(Math.round(a * 1000) / 1000);
/** A hex inside an arbitrary value / CSS / style string -> rgb(var(--kw-…)) (no spaces when `tight`). */
function hexToVar(hex, theme, tight) {
  const n = nearest(hex, theme);
  if (n.alpha >= 1) return `rgb(var(${n.cssVar}))`;
  return tight ? `rgb(var(${n.cssVar})/${fmtA(n.alpha)})` : `rgb(var(${n.cssVar}) / ${fmtA(n.alpha)})`;
}

// ---------------------------------------------------------------- sizes
function sizeFor(px) {
  if (px <= 12.5) return 'meta';
  if (px <= 14) return 'ui';
  if (px <= 17) return 'body';
  if (px <= 22) return 'title';
  return 'display';
}
const toPx = (n, unit) => (unit === 'px' ? n : n * 16);
const STEP = { '2xs': 'meta', xs: 'meta', sm: 'ui', base: 'body', lg: 'title', xl: 'title' };
const B = String.raw`(?<=^|[\s'"\x60{}(:!>])`; // a class starts after these (":" = after a variant)
const E = String.raw`(?=$|[\s'"\x60})\/;,\]<])`;

function passSizes(t, isCss, rel) {
  if (isCss) {
    t = t.replace(/font-size:\s*(\d*\.?\d+)(px|rem)\s*(!important)?/g, (m, n, u, imp) => `font-size: var(--kw-fs-${sizeFor(toPx(+n, u))})${imp ? ' !important' : ''}`);
    t = t.replace(/\bfont:\s*(\d{3}|normal|bold)\s+(\d*\.?\d+)(px|rem)(\s*\/)/g, (m, w, n, u, sl) => `font: ${w} var(--kw-fs-${sizeFor(toPx(+n, u))})${sl}`);
    t = t.replace(/\bfont:\s*(\d*\.?\d+)(px|rem)(\s*\/)/g, (m, n, u, sl) => `font: var(--kw-fs-${sizeFor(toPx(+n, u))})${sl}`);
    return t;
  }
  // The old scale's text-body was 14 px: rename it first, so a text-base / 16 px turned into text-body below stays body.
  if (LEGACY_BODY) t = t.replace(new RegExp(`${B}text-body${E}`, 'g'), 'text-ui');
  t = t.replace(new RegExp(`${B}text-\\[(\\d*\\.?\\d+)(px|rem|em)\\]`, 'g'), (m, n, u) => `text-${sizeFor(toPx(+n, u))}`);
  t = t.replace(new RegExp(`${B}text-(2xs|xs|sm|base|lg|xl|[2-9]xl)${E}`, 'g'), (m, s) => `text-${STEP[s] || 'display'}`);
  // React style objects: fontSize: 13 / '13px' (not canvas `ctx.font`)
  if (rel.endsWith('.tsx')) {
    t = t.replace(/\bfontSize:\s*(\d*\.?\d+)(?![\w.])/g, (m, n) => `fontSize: 'var(--kw-fs-${sizeFor(+n)})'`);
    t = t.replace(/\bfontSize:\s*(['"])(\d*\.?\d+)(px|rem)\1/g, (m, q, n, u) => `fontSize: 'var(--kw-fs-${sizeFor(toPx(+n, u))})'`);
  }
  return t;
}

// ---------------------------------------------------------------- status colours (rose/amber/teal) + contrast
const STATUS = { rose: 'bad', amber: 'warn', teal: 'ok', emerald: 'ok' };
const CU = '(text|bg|border(?:-[trblxy])?|divide|ring-offset|ring|outline|from|via|to|fill|stroke|shadow|decoration|caret|accent)';
const SA = String.raw`(\/(?:\d+|\[[\d.]+\]))?`;
const statusRe = () => new RegExp(`${B}${CU}-(rose|amber|teal|emerald)-(\\d{2,3})${SA}(?![\\w-])`, 'g');
const alphaOf = (a) => (a ? (a.startsWith('/[') ? Math.round(parseFloat(a.slice(2)) * 100) : +a.slice(1)) : 100);

/** In one string literal: a solid status fill under text becomes the soft pair (Lantern: bad text on badSoft). */
function softBadges(s) {
  const fill = new RegExp(`${B}bg-(rose|amber|teal|emerald)-([3-7]00)${SA}(?![\\w-])`).exec(s);
  if (!fill || alphaOf(fill[3]) < 50) return s;
  const textRe = new RegExp(`${B}text-(white|black|zinc-9[05]0|zinc-950|(?:rose|amber|teal|emerald)-(?:8|9)(?:00|50)|(?:rose|amber|teal|emerald)-950)${E}`);
  if (!textRe.test(s)) return s;
  const st = STATUS[fill[1]];
  const fillRe = new RegExp(`${B}bg-(rose|amber|teal|emerald)-([3-7]00)${SA}(?![\\w-])`, 'g');
  const textG = new RegExp(`${B}text-(white|black|zinc-9[05]0|zinc-950|(?:rose|amber|teal|emerald)-(?:8|9)(?:00|50)|(?:rose|amber|teal|emerald)-950)${E}`, 'g');
  // hover first: fillRe would otherwise turn hover:bg-amber-400 into hover:bg-warn-soft, the same as the rest state.
  return s.replace(new RegExp(`(?<=^|[\\s'"\x60{}(!>])hover:bg-(rose|amber|teal|emerald)-\\d{3}${SA}(?![\\w-])`, 'g'), `hover:bg-${st}/25`).replace(fillRe, `bg-${st}-soft`).replace(textG, `text-${st}`);
}
function passStatus(t, isCss) {
  if (!isCss) t = t.replace(/(['"`])(?:(?!\1)[^\\\n]|\\.)*\1/g, (lit) => softBadges(lit));
  t = t.replace(statusRe(), (m, u, fam, shade, a = '') => {
    const st = STATUS[fam];
    const n = +shade;
    if (u === 'bg') return n >= 800 || n <= 200 ? `bg-${st}-soft${a}` : `bg-${st}${a}`;
    if (u === 'text' || u === 'decoration' || u === 'caret' || u === 'fill' || u === 'stroke') return `${u}-${st}${a}`;
    if (n >= 800 && !a) return `${u}-${st}/30`;
    return `${u}-${st}${a}`;
  });
  // CSS theme('colors.rose.300') -> the status var
  t = t.replace(/theme\(['"]colors\.(rose|amber|teal)\.(\d{2,3})['"]\)/g, (m, fam, shade) => {
    const st = STATUS[fam];
    return +shade >= 800 ? `var(--kw-${st}-soft)` : `var(--kw-${st})`;
  });
  return t;
}
// Last, because the hex pass can land on zinc-600 too.
const passContrast = (t) => t.replace(new RegExp(`${B}text-zinc-600${E}`, 'g'), 'text-zinc-500');

// ---------------------------------------------------------------- hex
const HEXRE = /(?<![A-Za-z0-9&])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3})(?![\w-])/g;
const HEX_CLASS = new RegExp(`${B}${CU.replace(')', '|placeholder)')}-\\[(#[0-9a-fA-F]{3,8})\\]${SA}(?![\\w-])`, 'g');
function passHexTs(t, rel) {
  if (KEEP_HEX.has(rel)) return t;
  t = t.replace(HEX_CLASS, (m, u, hex, a) => {
    const n = nearest(hex);
    const al = a || (n.alpha < 1 ? `/${alphaPct(n.alpha)}` : '');
    return `${u}-${n.cls}${al}`;
  });
  // any other arbitrary value holding a hex: shadow-[0_0_0_1px_#2a2450], bg-[linear-gradient(...)] , [--x:#fff]
  t = t.replace(/\[[^\]\s'"`]*#[0-9a-fA-F]{3,8}[^\]\s'"`]*\]/g, (m) => m.replace(HEXRE, (h) => hexToVar(h, 'dark', true)));
  // style strings: color: '#fff', background: `linear-gradient(#a, #b)`, boxShadow: '0 0 0 1px #2a2450'
  t = t.replace(/\b(color|background|backgroundColor|backgroundImage|borderColor|borderTopColor|borderBottomColor|borderLeftColor|borderRightColor|border|outline|outlineColor|boxShadow|textShadow|caretColor|accentColor|textDecorationColor|--[\w-]+'?)\s*:\s*(['"`])((?:(?!\2).)*)\2/g, (m, k, q, body) =>
    HEXRE.test(body) ? `${k}: ${q}${body.replace(HEXRE, (h) => hexToVar(h, 'dark', false))}${q}` : m);
  return t;
}
function passHexCss(t, rel) {
  if (KEEP_HEX.has(rel)) return t;
  // Rule by rule, so a [data-theme="light"] block maps to the light values (the vars flip with the theme).
  return t.replace(/([^{}]*)\{([^{}]*)\}/g, (m, sel, body) => {
    const theme = /data-theme=['"]?light/.test(sel) ? 'light' : 'dark';
    return `${sel}{${body.replace(/(\/\*[\s\S]*?\*\/)|(?<![\w&])(#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3}))(?![\w-])/g, (mm, cm, h) => cm || hexToVar(h, theme, false))}}`;
  });
}

// ---------------------------------------------------------------- labels (sentence case)
function passLabels(t, isCss) {
  if (isCss) {
    return t.replace(/([^{}]*)\{([^{}]*)\}/g, (m, sel, body) => {
      if (!/text-transform:\s*uppercase/.test(body)) return m;
      const nb = body.replace(/\s*text-transform:\s*uppercase\s*;?/g, '').replace(/\s*letter-spacing:\s*[^;}]+;?/g, '');
      return `${sel}{${nb}}`;
    });
  }
  return t.split('\n').map((line) => {
    if (!new RegExp(`${B}uppercase${E}`).test(line) || !new RegExp(`${B}tracking-[\\w.\\[\\]-]+`).test(line)) return line;
    return line
      .replace(new RegExp(`\\s?${B}(?:[\\w-]+:)*uppercase${E}`, 'g'), '')
      .replace(new RegExp(`\\s?${B}(?:[\\w-]+:)*tracking-[\\w.\\[\\]-]+${E}`, 'g'), '');
  }).join('\n');
}

// ---------------------------------------------------------------- outline pills -> quiet filled chips
function passPills(t, isCss) {
  if (isCss) return t;
  return t.split('\n').map((code) => {
    if (!(/(?<![\w-])rounded-full(?![\w-])/.test(code) && /(?<![\w:-])border(?![\w-])/.test(code) && !/(?<![\w-])(?:[\w-]+:)*bg-(?!none|transparent)/.test(code) && /(?<![\w-])px-/.test(code))) return code;
    // drop the bare border (its colour classes then do nothing) and give the chip a quiet fill
    let out = code.replace(/(?<![\w:-])border(?![\w-])/, 'bg-raised');
    out = out.replace(/(?<![\w:-])border(?![\w-])/g, '');
    return out;
  }).join('\n');
}

// ---------------------------------------------------------------- the four home-made button systems
const BTN_TS = [
  [/(?<![\w-])so-btn-primary(?![\w-])/g, 'kw-button-primary'],
  [/(?<![\w-])so-btn-danger(?![\w-])/g, 'kw-button-danger'],
  [/(?<![\w-])so-btn-discard(?![\w-])/g, 'kw-button-danger'],
  [/(?<![\w-])so-btn-ghost(?![\w-])/g, 'kw-button-quiet'],
  [/(?<![\w-])kw-dv-status-btn-primary(?![\w-])/g, 'kw-button-primary'],
  [/(?<![\w-])tk-btn-sm(?![\w-])/g, 'kw-button kw-button-quiet kw-button-edge kw-button-sm'],
  [/(?<![\w-])tk-btn primary(?![\w-])/g, 'kw-button kw-button-primary'],
  [/(?<![\w-])tk-btn ghost(?![\w-])/g, 'kw-button kw-button-quiet kw-button-edge'],
  [/(?<![\w-])tg-icbtn(?![\w-])/g, 'kw-button kw-button-quiet kw-button-icon'],
];
function passButtons(t, isCss) {
  if (isCss) {
    return t
      .replace(/\.so-btn-primary(?![\w-])/g, '.kw-button-primary').replace(/\.so-btn-(danger|discard)(?![\w-])/g, '.kw-button-danger')
      .replace(/\.so-btn-ghost(?![\w-])/g, '.kw-button-quiet').replace(/\.so-btn(?![\w-])/g, '.kw-button')
      .replace(/\.kw-dv-status-btn-primary(?![\w-])/g, '.kw-button-primary').replace(/\.kw-dv-status-btn(?![\w-])/g, '.kw-button')
      .replace(/\.tk-btn-sm(?![\w-])/g, '.kw-button-sm').replace(/\.tk-btn\.primary/g, '.kw-button-primary').replace(/\.tk-btn\.ghost/g, '.kw-button-quiet')
      .replace(/\.tk-btn(?![\w-])/g, '.kw-button').replace(/\.tg-icbtn(?![\w-])/g, '.kw-button-icon');
  }
  for (const [re, to] of BTN_TS) t = t.replace(re, to);
  // the bare bases, once their variants are named: so-btn / kw-dv-status-btn / tk-btn
  t = t.replace(/(['"`])((?:(?!\1)[^\n])*?)\1/g, (lit, q, body) => {
    if (!/(?<![\w-])(so-btn|kw-dv-status-btn|tk-btn)(?![\w-])/.test(body)) return lit;
    const hasVariant = /kw-button-(primary|danger|quiet)/.test(body);
    const nb = body.replace(/(?<![\w-])(so-btn|kw-dv-status-btn|tk-btn)(?![\w-])/g, hasVariant ? 'kw-button' : 'kw-button kw-button-quiet kw-button-edge');
    return `${q}${nb}${q}`;
  });
  return t;
}

// ---------------------------------------------------------------- islands (dark-only literals)
const DARK = (r, g, b) => +r <= 20 && +g <= 20 && +b <= 40;
function passIslands(t, isCss) {
  if (isCss) return t;
  return t.replace(/(['"`])(?:(?!\1)[^\\\n]|\\.)*\1/g, (lit) => {
    if (/kw-viewer-in/.test(lit)) return lit;
    const backdrop = /(?<![\w-])inset-0(?![\w-])/.test(lit);
    let out = lit;
    out = out.replace(new RegExp(`${B}bg-black\\/\\d+${E}`, 'g'), backdrop ? 'bg-scrim' : 'bg-sunken');
    // a white hairline drawn as an inset shadow only shows on dark: use the theme's hairline ring.
    out = out.replace(new RegExp(`${B}shadow-\\[inset_0_0_0_1px_rgba?\\(255[_,]255[_,]255[_,/]+\\.\\d+\\)\\]${E}`, 'g'), 'ring-1 ring-inset ring-hairline');
    out = out.replace(new RegExp(`${B}bg-\\[rgba?\\((\\d+)[_ ,]+(\\d+)[_ ,]+(\\d+)\\s*[/_,]\\s*\\.?[\\d.]+\\)\\]`, 'g'), (m, r, g, b) => {
      if (DARK(r, g, b)) return backdrop ? 'bg-scrim' : 'bg-overlay/90';
      if (r === '44' && g === '37' && b === '82') return 'bg-overlay';
      return m;
    });
    out = out.replace(new RegExp(`${B}shadow-\\[([^\\]\\s'"\x60]*)\\]`, 'g'), (m, body) => {
      if (/^inset/.test(body) && !/,/.test(body)) return m;
      if (/var\(/.test(body)) return m;
      // a faint white top edge plus a dark drop counts as the drop.
      const cols = [...body.replace(/inset_0_1px_0_0_rgb\(255_255_255\/\.0\d\),?/g, '').matchAll(/rgba?\((\d+)[_ ,]+(\d+)[_ ,]+(\d+)/g)];
      if (!cols.length || !cols.every((c) => DARK(c[1], c[2], c[3]))) return m;
      const blur = Math.max(...[...body.matchAll(/(?:^|,)(?:inset_)?-?\d+(?:px)?_-?\d+(?:px)?_(\d+)px/g)].map((x) => +x[1]), 0);
      return blur > 32 ? 'shadow-panel' : 'shadow-float';
    });
    return out;
  });
}

// ---------------------------------------------------------------- lightSafe (CSS white / near-black literals)
// Mira design-check M2: rgb(255 255 255 / a) and near-black rgb() in plain CSS only work on dark.
//   a text-field border (selector names input)      -> rgb(var(--kw-border-control-rgb))  (WCAG 1.4.11, 3:1)
//   a border / outline / 1px inset ring / --*-edge|bd: a <= .10 -> var(--kw-hairline), <= .20 -> var(--kw-hairline-strong),
//                                                      else rgb(var(--kw-ink-rgb) / a)
//   any other white (fills, hovers, top highlights) -> rgb(var(--kw-ink-rgb) / a)
//   a near-black backdrop (selector has scrim/veil/wrap, or inset: 0) -> var(--kw-scrim)
//   a near-black fill -> rgb(var(--kw-sunken-rgb) / a); two near-blacks in one gradient -> rgb(var(--kw-overlay-rgb) / a)
// Kept: a white inside a var(--x, …) fallback, and .tk-holo (the earned sticker uses the holo tokens; KEEP_RULES).
const KEEP_RULES = /\.tk-holo(?![\w-])/;
const WHITE = /rgba?\(\s*255[\s,]+255[\s,]+255\s*[\/,]\s*(\.?[\d.]+)\s*\)/g;
const NEARBLACK = /rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)\s*[\/,]\s*(\.?[\d.]+)\s*\)/g;
function passLightSafe(t, isCss) {
  if (!isCss) return t;
  let sel = '';
  return t.split('\n').map((line) => {
    const open = line.lastIndexOf('{');
    if (open >= 0) sel = line.slice(0, open);
    if (KEEP_RULES.test(sel) || KEEP_RULES.test(line)) return line;
    const code = line.replace(/\/\*.*?\*\//g, '');
    if (!WHITE.test(code) && !NEARBLACK.test(code)) return line;
    WHITE.lastIndex = 0; NEARBLACK.lastIndex = 0;
    // protect var(--x, fallback)
    const guards = [];
    let out = line.replace(/var\(--[\w-]+,\s*rgba?\([^)]*\)\)/g, (m) => { guards.push(m); return `\u0000${guards.length - 1}\u0000`; });
    out = out.replace(/((?:--[\w-]+|[\w-]+)\s*:\s*)([^;]*)/g, (decl, head, val) => {
      const prop = head.replace(/\s*:\s*$/, '');
      const edgeProp = /^(border|outline)|^--[\w-]*(edge|bd|ring|line)$/.test(prop);
      const field = /input/.test(sel) && /^border/.test(prop);
      val = val.replace(WHITE, (m, a, off, whole) => {
        const alpha = parseFloat(a);
        const ring = edgeProp || (prop === 'box-shadow' && /inset\s+0\s+0\s+0\s+1px\s*$/.test(whole.slice(0, off)));
        if (field) return 'rgb(var(--kw-border-control-rgb))';
        if (ring && alpha <= 0.10) return 'var(--kw-hairline)';
        if (ring && alpha <= 0.20) return 'var(--kw-hairline-strong)';
        return `rgb(var(--kw-ink-rgb) / ${a})`;
      });
      const blacks = [...val.matchAll(NEARBLACK)].filter((m) => +m[1] <= 32 && +m[2] <= 30 && +m[3] <= 48);
      if (blacks.length && /^(background|--[\w-]*bg)/.test(prop)) {
        const backdrop = /scrim|veil|-wrap(?![\w-])/.test(sel) || /inset:\s*0/.test(code);
        if (/gradient/.test(val) && blacks.length >= 2) return `${head}rgb(var(--kw-overlay-rgb) / ${blacks[0][4]})`;
        val = val.replace(NEARBLACK, (m, r, g, b, a) => (+r <= 32 && +g <= 30 && +b <= 48 ? (backdrop ? 'var(--kw-scrim)' : `rgb(var(--kw-sunken-rgb) / ${a})`) : m));
      }
      return head + val;
    });
    return out.replace(/\u0000(\d+)\u0000/g, (_, i) => guards[+i]);
  }).join('\n');
}

// ---------------------------------------------------------------- run
function* walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) { if (!SKIP_DIRS.has(name)) yield* walk(p); } else if (/\.(ts|tsx|css)$/.test(name)) yield p;
  }
}
export function transform(text, rel) {
  const isCss = rel.endsWith('.css');
  let t = text;
  t = passSizes(t, isCss, rel);
  t = passStatus(t, isCss);
  t = isCss ? passHexCss(t, rel) : passHexTs(t, rel);
  t = passLabels(t, isCss);
  t = passPills(t, isCss);
  t = passButtons(t, isCss);
  t = passIslands(t, isCss);
  t = passLightSafe(t, isCss);
  t = passContrast(t);
  return t;
}

const isMain = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (isMain) {
  const targets = files.length ? files.map((f) => join(process.cwd(), f)) : [...walk(SRC)];
  let changed = 0;
  for (const p of targets) {
    if (!existsSync(p)) continue;
    const rel = relative(SRC, p).startsWith('..') ? relative(ROOT, p) : relative(SRC, p);
    const before = readFileSync(p, 'utf8');
    const after = transform(before, rel);
    if (after !== before) {
      changed++;
      if (!QUIET) console.log(`${CHECK ? 'due' : 'rewrote'}  ${relative(ROOT, p)}`);
      if (!CHECK) writeFileSync(p, after);
    }
  }
  console.log(`calmPass: ${changed} file(s) ${CHECK ? 'still need the pass' : 'rewritten'}${LEGACY_BODY ? ' (legacy text-body -> text-ui)' : ''}`);
  if (CHECK && changed) process.exit(1);
}
