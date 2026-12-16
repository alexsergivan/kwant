#!/usr/bin/env node
// new-look-foundation (PR A): writes src/styles/generated/look.css from src/styles/look.json (Lumi's Lantern
// tokens plus the Tailwind ramps). Names: autonomy/new-look-foundation/impl.md §Names, `--kw-` + the token name in
// kebab-case. Every colour gets a channel twin `--kw-<name>-rgb` for Tailwind's `/<alpha>` modifiers.
//   node scripts/build-look.mjs          write look.css
//   node scripts/build-look.mjs --check  exit 1 if look.css is out of date (tests/lookTokens.test.mjs runs this)
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const SRC = here('../src/styles/look.json');
const OUT = here('../src/styles/generated/look.css');

const kebab = (s) => s.replace(/([a-z0-9])([A-Z])/g, '$1-$2').toLowerCase();

/** "#5b44d4" or "rgba(30,24,64,0.09)" -> "91 68 212" (alpha dropped: the twin is for Tailwind's own alpha). */
export function channels(c) {
  const h = /^#([0-9a-f]{6})$/i.exec(c);
  if (h) return [0, 2, 4].map((i) => parseInt(h[1].slice(i, i + 2), 16)).join(' ');
  const r = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)/i.exec(c);
  if (r) return `${r[1]} ${r[2]} ${r[3]}`;
  throw new Error(`not a colour: ${c}`);
}

function themeBlock(t, theme) {
  const c = t.color[theme];
  const x = t.extra[theme];
  const out = [];
  for (const [k, v] of Object.entries(c)) {
    out.push(`--kw-${kebab(k)}:${v};`, `--kw-${kebab(k)}-rgb:${channels(v)};`);
  }
  out.push(`--kw-hairline-strong:${x.hairlineStrong};`);
  // "You have the wheel" in a bot's browser (Mira's stage spec): its own blue, never accent, never warn.
  out.push(`--kw-control:${x.control};`, `--kw-control-rgb:${channels(x.control)};`, `--kw-control-ink-rgb:${channels(x.controlInk)};`);
  out.push('--kw-info:var(--kw-accent-ink);', '--kw-info-rgb:var(--kw-accent-ink-rgb);');
  for (const s of ['Rail', 'Side', 'Main', 'Raised', 'Overlay']) out.push(`--kw-surface-${s.toLowerCase()}:var(--kw-${kebab(x[`surface${s}`])});`);
  const g = theme === 'light' ? 'Light' : 'Dark';
  out.push(`--kw-glass:${t.blur.glass[`fill${g}`]};`, `--kw-scrim:${t.blur.scrim[`fill${g}`]};`);
  for (const [k, v] of Object.entries(t.shadow[theme])) out.push(`--kw-sh-${kebab(k)}:${v};`);
  out.push(`--kw-sh-card:${x.shadowCard};`, `--kw-sh-raised:${x.shadowRaised};`);
  // new-look-layers 4: the raised selection's 1 px top highlight + inner edge (direction.md rule 5).
  out.push(`--kw-raised-highlight:${x.raisedHighlight};`);
  const holo = t.holo;
  out.push(
    `--kw-holo-plate:${holo.plate[theme]};`,
    `--kw-holo-foil-opacity:${holo.foil.opacity[theme]};`,
    `--kw-holo-sticker-shadow:${holo.sticker.shadow[theme]};`,
  );
  const r = t.ramps[theme];
  for (const fam of ['zinc', 'sky', 'rose', 'amber', 'teal']) for (const [n, v] of Object.entries(r[fam])) out.push(`--kw-${fam}-${n}:${channels(v)};`);
  out.push(`--kw-black:${channels(r.black)};`);
  out.push(`color-scheme:${theme};`);
  return out;
}

function shared(t) {
  const out = [];
  const px = (n) => `${n / 16}rem`;
  for (const [role, v] of Object.entries(t.type)) {
    if (role.startsWith('_')) continue;
    out.push(`--kw-fs-${role}:${px(v.size)};`, `--kw-lh-${role}:${px(v.line)};`, `--kw-fw-${role}:${v.weight};`, `--kw-tr-${role}:${v.tracking};`);
  }
  out.push(`--kw-font-sans:${t.font.sans};`, `--kw-font-mono:${t.font.mono};`);
  for (const [k, v] of Object.entries(t.space)) if (!k.startsWith('_')) out.push(`--kw-sp-${k}:${v}px;`);
  for (const [k, v] of Object.entries(t.radius)) out.push(`--kw-r-${k}:${typeof v === 'number' ? `${v}px` : v};`);
  for (const [k, v] of Object.entries(t.size)) {
    if (Array.isArray(v)) v.forEach((n) => out.push(`--kw-size-${kebab(k)}-${n}:${n}px;`));
    else out.push(`--kw-size-${kebab(k)}:${v}px;`);
  }
  // new-look-layers 1a: the canvas gap and the floating panels' radius (1280 and up; build() adds the narrower ones).
  out.push(`--kw-shell-gap:${t.shell.gap}px;`, `--kw-shell-radius:${t.shell.radius}px;`, `--kw-rail-radius:${t.shell.railRadius}px;`, `--kw-sheet-pad:${t.shell.sheetPad.map((n) => `${n}${n ? 'px' : ''}`).join(' ')};`);
  for (const [k, v] of Object.entries(t.color.bot)) if (!k.startsWith('_')) out.push(`--kw-bot-${kebab(k)}:${v};`);
  out.push(`--kw-glass-backdrop:${t.blur.glass.backdrop};`, `--kw-scrim-backdrop:${t.blur.scrim.backdrop};`);
  for (const [k, v] of Object.entries(t.motion.duration)) out.push(`--kw-dur-${k}:${v}ms;`);
  out.push(`--kw-dur-fade:${t.motion.duration.instant}ms;`);
  for (const [k, v] of Object.entries(t.motion.easing)) out.push(`--kw-ease-${kebab(k)}:${v};`);
  out.push('--kw-ease:var(--kw-ease-out);');
  const h = t.holo;
  const stops = h.foil.stops;
  const sweep = [];
  for (let i = 0; i <= stops.length * h.foil.cycles; i++) sweep.push(`${stops[i % stops.length]} ${(i * 100) / (stops.length * h.foil.cycles)}%`);
  out.push(
    `--kw-holo-foil:linear-gradient(${h.foil.angle}, ${sweep.join(', ')});`,
    `--kw-holo-ink:${h.plate.ink};`,
    `--kw-holo-ink-plate:${h.plate.inkPlate};`,
    `--kw-holo-edge:${h.plate.edge};`,
    `--kw-holo-edge-width:${h.plate.edgeWidth};`,
    `--kw-holo-radius:${h.plate.radius};`,
    `--kw-holo-radius-sm:${h.plate.radiusSm};`,
    `--kw-holo-tilt:${h.plate.tilt};`,
    `--kw-holo-glint:${h.glint.color};`,
    `--kw-holo-grain:${h.glint.grain};`,
  );
  for (const [k, v] of Object.entries(h.ring.width)) out.push(`--kw-holo-ring-${k}:${v};`);
  out.push(`--kw-holo-ring-gap:${h.ring.gap};`);
  return out;
}

export function build(t = JSON.parse(readFileSync(SRC, 'utf8'))) {
  const block = (sel, lines) => `${sel}{\n  ${lines.join('\n  ')}\n}\n`;
  const stops = t.holo.foil.stops;
  return [
    '/* Generated from src/styles/look.json by scripts/build-look.mjs. Do not edit: change look.json and run it. */\n',
    block(':root', shared(t)),
    block(':root,[data-theme="dark"]', themeBlock(t, 'dark')),
    block('[data-theme="light"]', themeBlock(t, 'light')),
    '/* new-look-layers 1a: 768 to 1279 floats tighter; under 768 the sheet is full bleed (no canvas, no radius). */\n',
    `@media (max-width:1279.98px){:root{--kw-shell-gap:${t.shell.mid.gap}px;--kw-shell-radius:${t.shell.mid.radius}px;--kw-rail-radius:${t.shell.mid.railRadius}px}}\n`,
    `@media (max-width:767.98px){:root{--kw-shell-gap:0px;--kw-shell-radius:0px;--kw-sheet-pad:${t.shell.phoneSheetPad.map((n) => `${n}${n ? 'px' : ''}`).join(' ')}}}\n`,
    '/* Text size: the root scale. rem sizes follow; px sizes follow once the calm pass (A2) moves them to the scale. */\n',
    'html[data-text-size="90"]{font-size:90%}\nhtml[data-text-size="115"]{font-size:115%}\n',
    '/* Reduce motion (setting, or the system asks): every duration 0 except fades, living avatars keep their face. */\n',
    block('[data-motion="reduce"]', ['--kw-dur-instant:0ms;', '--kw-dur-quick:0ms;', '--kw-dur-base:0ms;', '--kw-dur-panel:0ms;', '--kw-dur-ambient:0ms;']),
    block('[data-motion="reduce"] *,[data-motion="reduce"] *::before,[data-motion="reduce"] *::after', [
      'animation-duration:0.01ms !important;', 'animation-iteration-count:1 !important;', 'transition-duration:0.01ms !important;', 'scroll-behavior:auto !important;',
    ]),
    '/* Blur off (setting, or the system asks for reduced transparency): glass becomes the solid overlay. */\n',
    block('[data-blur="off"]', ['--kw-glass:var(--kw-overlay);', '--kw-glass-backdrop:none;', '--kw-scrim-backdrop:none;']),
    block('[data-blur="off"] *,[data-blur="off"] *::before,[data-blur="off"] *::after', ['-webkit-backdrop-filter:none !important;', 'backdrop-filter:none !important;']),
    '/* Shine off: the foil is a quiet static 3-stop gradient, no glint. */\n',
    block('[data-shine="off"]', [`--kw-holo-foil:linear-gradient(${t.holo.foil.angle}, ${stops[0]} 0%, ${stops[3]} 50%, ${stops[4]} 100%);`, '--kw-holo-foil-opacity:0.6;']),
  ].join('');
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const css = build();
  if (process.argv.includes('--check')) {
    const now = readFileSync(OUT, 'utf8');
    if (now !== css) {
      console.error('src/styles/generated/look.css is out of date: run node scripts/build-look.mjs');
      process.exit(1);
    }
  } else writeFileSync(OUT, css);
}
