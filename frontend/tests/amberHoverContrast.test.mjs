// Amber buttons stay readable under the mouse. `text-warn` on `hover:bg-warn/25` is amber on an amber tint, so the
// darker the tint, the less contrast is left, and the boxes these buttons stand on take away more. Which colour a class
// paints with comes from Tailwind itself, the colours from look.json, the boxes from the components (each one names the
// class it was read from, checked below).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import postcss from 'postcss';
import tailwind from 'tailwindcss';
import config from '../tailwind.config.js';

const root = new URL('../src/', import.meta.url);
const read = (p) => readFileSync(new URL(p, root), 'utf8');
const look = JSON.parse(read('styles/look.json'));
const STRONGEST = 25;

/** The look.json colour a Tailwind class paints with: 'text-warn' -> 'warnText'. */
const paintsWith = async (cls) => {
  const { css } = await postcss([tailwind({ ...config, content: [{ raw: `<i class="${cls}"></i>` }] })]).process('@tailwind utilities;', { from: undefined });
  const found = [...css.matchAll(/var\(--kw-([a-z0-9-]+)-rgb\)/g)].map((m) => m[1].replace(/-(\w)/g, (_, c) => c.toUpperCase()));
  assert.equal(new Set(found).size, 1, `${cls} paints with one colour: ${css}`);
  return found[0];
};
const TEXT = await paintsWith('text-warn');

const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
/** Whole numbers, rounded down: a browser may round a layer either way, and that alone moves the contrast by 0.04. */
const over = (top, alpha, under) => top.map((v, i) => Math.floor(v * alpha + under[i] * (1 - alpha)));
const lum = (c) => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

/** What a button stands on, bottom layer first: [fill, how opaque in %]. `from`: a file and the class that says so. */
const BACKGROUNDS = [
  { name: 'the chat', layers: ['panel'], from: [['styles/modern.css', 'background-color: var(--kw-surface-main);']] },
  { name: 'a question or step card', layers: ['panel', ['zinc900', 60]], from: [['components/QuestionCard.tsx', 'bg-zinc-900/60'], ['components/HumanStepCard.tsx', 'bg-zinc-900/60']] },
  { name: 'a system notice', layers: ['panel', ['warnSoft', 20]], from: [['components/SystemNotice.tsx', 'bg-warn-soft/20'], ['components/IsolationNotice.tsx', 'bg-warn-soft/20']] },
  { name: 'the paused bar over the composer', layers: ['panel', ['warnSoft', 30]], from: [['components/BotBudget.tsx', 'bg-warn-soft/30']] },
  { name: 'a Needs you card', layers: ['raised'], from: [['components/BotBudget.tsx', 'kw-card'], ['styles/modern.css', 'border-hairline bg-surface-raised shadow-card']] },
  { name: 'bot settings', layers: ['zinc900'], from: [['components/NewAgentModal.tsx', 'kw-dialog-panel outline-none bg-zinc-900 ']] },
  { name: 'a memory that asks to be kept', layers: ['zinc900', ['zinc950', 60], ['warn', 5]], from: [['components/MemoryPanel.tsx', 'border-warn/25 bg-warn/5']] },
  { name: 'the bar at the end of a mission report', layers: ['sunken'], from: [['components/MissionWatch.tsx', 'border-warn/30 bg-sunken']] },
  { name: 'Push anyway?', layers: ['raised', ['warn', 6]], from: [['components/dev/PrepushCard.tsx', 'border-warn/40 bg-warn/[.06] p-3']] },
  { name: 'a production card in the chat', layers: ['panel', 'floor'], from: [['components/dev/ProdFloorCard.tsx', 'dv-floor']] },
  { name: 'a production card in the Inbox', layers: ['raised', 'floor'], from: [['components/InboxNew.tsx', '<ModernApprovalCard']] },
  { name: 'Allow without a backup? in the chat', layers: ['panel', 'floor', ['warn', 7]], from: [['components/dev/ProdFloorCard.tsx', 'border-warn/35 bg-warn/[.07]']] },
  { name: 'Allow without a backup? in the Inbox', layers: ['raised', 'floor', ['warn', 7]], from: [['components/dev/ProdFloorCard.tsx', 'border-warn/35 bg-warn/[.07]']] },
];
/** The production card's own tint (--dv-floor-bg in modern.css). */
const FLOOR = {
  dark: { css: '--dv-floor-bg: rgb(69 26 3 / .20);', paint: [[69, 26, 3], 20] },
  light: { css: '--dv-floor-bg: rgb(var(--kw-amber-300) / .08);', paint: [rgb(look.ramps.light.amber['300']), 8] },
};

const paint = (theme, layer) => {
  const [name, percent] = Array.isArray(layer) ? layer : [layer, 100];
  if (name === 'floor') return FLOOR[theme].paint;
  const shade = /^zinc(\d+)$/.exec(name)?.[1];
  return [rgb(shade ? look.ramps[theme].zinc[shade] : look.color[theme][name]), percent];
};
const flat = (theme, layers) => layers.map((l) => paint(theme, l)).reduce((under, [c, p]) => over(c, p / 100, under), [0, 0, 0]);

for (const theme of ['light', 'dark']) {
  test(`Amber text is readable on its own hover colour, on every background its buttons stand on (${theme})`, () => {
    const text = rgb(look.color[theme][TEXT]);
    const tint = rgb(look.color[theme].warn);
    const low = BACKGROUNDS.map((b) => [b.name, ratio(text, over(tint, STRONGEST / 100, flat(theme, b.layers)))])
      .filter(([, v]) => v < 4.5)
      .map(([name, v]) => `${name}: ${v.toFixed(2)}, needs 4.5`);
    assert.deepEqual(low, []);
  });
}

test('Amber words share one colour; amber fills, tints, borders and rings keep the warn colour', async () => {
  for (const c of ['text-warn/80', 'hover:text-warn', 'group-hover:text-warn']) assert.equal(await paintsWith(c), TEXT, c);
  for (const c of ['bg-warn', 'hover:bg-warn/25', 'border-warn', 'ring-warn', 'fill-warn', 'decoration-warn', 'accent-warn', 'outline-warn']) assert.equal(await paintsWith(c), 'warn', c);
  for (const c of ['text-warn-soft', 'bg-warn-soft']) assert.equal(await paintsWith(c), 'warnSoft', c);
});

test(`No amber button gets a stronger hover than ${STRONGEST}%`, () => {
  const found = readdirSync(root, { recursive: true })
    .filter((f) => /\.tsx?$/.test(f))
    .flatMap((f) => [...read(f.replaceAll('\\', '/')).matchAll(/hover:bg-warn(?:\/(\d+|\[[^\]]+\]))?(?![\w/-])/g)].map((m) => [f, m[0], m[1]]));
  assert.ok(found.some(([, , p]) => p === String(STRONGEST)), `nothing uses hover:bg-warn/${STRONGEST} any more: lower STRONGEST`);
  const percent = (p) => (p === undefined ? 100 : p.startsWith('[') ? parseFloat(p.slice(1)) * (p.includes('%') ? 1 : 100) : Number(p));
  assert.deepEqual(found.filter(([, , p]) => !(percent(p) <= STRONGEST)), []);
});

test('The backgrounds above are still the ones in the components', () => {
  for (const b of BACKGROUNDS) for (const [file, text] of b.from) assert.ok(read(file).includes(text), `${b.name}: ${file} no longer has "${text}"`);
  for (const { css } of Object.values(FLOOR)) assert.ok(read('styles/modern.css').includes(css), css);
});

test('The guest pages use the same light amber as the app', () => {
  for (const file of ['../guest/src/tg/tg.css', '../guest/src/wishlist/wish.css']) {
    const found = [...read(file).matchAll(/--kw-warn:\s*(#[0-9a-f]{6})/gi)].map((m) => m[1].toLowerCase());
    assert.ok(found.includes(look.color.light.warn), `${file}: ${found.join(', ')}, look.json has ${look.color.light.warn}`);
  }
});
