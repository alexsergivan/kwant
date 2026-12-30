// Amber buttons stay readable under the mouse. `text-warn` on `hover:bg-warn/25` is amber on an amber tint, so the
// darker the tint, the less contrast is left, and the boxes these buttons stand on take away more. Which colour a class
// paints with comes from Tailwind itself, the colours from look.json, the boxes from the components (each one names the
// class it was read from, checked below).
// Faded amber words (`text-warn/80`) stay readable too: 80% is the faintest that does, so nothing in src goes below it.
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
const FAINTEST = 80;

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
/** What the quiet second lines at FAINTEST stand on. */
const WORDS_ON = [
  ...BACKGROUNDS.filter((b) => ['a system notice', 'the paused bar over the composer'].includes(b.name)),
  { name: 'a proposed change in the task panel', layers: ['zinc950', ['warn', 10]], from: [['components/MissionBoardView.tsx', 'border-warn/30 bg-warn/10 text-meta text-warn space-y-2'], ['components/MissionBoardView.tsx', 'h-full flex flex-col bg-zinc-950 sm:border-l']] },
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

for (const theme of ['light', 'dark']) {
  test(`Amber words at ${FAINTEST}% are readable in a notice, the paused bar and a proposed change (${theme})`, () => {
    assert.equal(WORDS_ON.length, 3);
    const low = WORDS_ON.map((b) => [b.name, flat(theme, b.layers)])
      .map(([name, bg]) => [name, ratio(over(rgb(look.color[theme][TEXT]), FAINTEST / 100, bg), bg)])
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

/** '60%', '.6' and '[.6]' are all 60. */
const percentOf = (v) => parseFloat(v.replace('[', '')) * (v.includes('%') ? 1 : 100);
const AMBERS = ['light', 'dark'].flatMap((t) => ['warn', TEXT].map((n) => look.color[t][n]));
const WITH_ALPHA = new RegExp(`(?:var\\(--kw-warn(?:-text)?-rgb\\)|${AMBERS.map((h) => rgb(h).join('[ ,]+')).join('|')})\\s*[/,]\\s*([\\d.]+%?)`);
const HEX_ALPHA = new RegExp(`(?:${AMBERS.join('|')})([0-9a-f]{2})\\b`, 'i');
/** Is this CSS colour an amber under FAINTEST? */
const tooFaint = (value) => {
  const alpha = WITH_ALPHA.exec(value)?.[1];
  if (alpha) return percentOf(alpha) < FAINTEST;
  const hex = HEX_ALPHA.exec(value)?.[1];
  if (hex) return (parseInt(hex, 16) / 255) * 100 < FAINTEST;
  if (!/color-mix\(.*--kw-warn(?!-soft)/.test(value)) return false;
  const own = /--kw-warn(?:-text)?(?:-rgb)?\)+\s*([\d.]+)%/.exec(value)?.[1];
  return (own ?? 100 - (/([\d.]+)%/.exec(value)?.[1] ?? 50)) < FAINTEST;
};

/** Every amber word colour under FAINTEST in these files, however it is written. The stylesheets are built with Tailwind
 * reading all the code, as in the real build, so a class counts when it paints. A name joined from pieces
 * ('text-' + 'warn/60') paints nothing unless it is also written out somewhere, and there it is found. */
const faintWords = async (files) => {
  const code = files.filter(([f]) => !f.endsWith('.css'));
  const sheet = files.filter(([f]) => f.endsWith('.css')).map(([, text]) => text).join('\n');
  // Only the lines that can hold an amber word: a class never spans two lines, and all of src takes Tailwind 15 seconds.
  const lines = [' ', ...code.flatMap(([, text]) => text.split('\n')).filter((l) => /warn|text-\[/i.test(l) || AMBERS.some((h) => l.toLowerCase().includes(h)))];
  const { root: css } = await postcss([tailwind({ ...config, content: [{ raw: lines.join('\n'), extension: 'tsx' }] })]).process(sheet, { from: undefined });
  const decls = [];
  css.walkDecls((d) => { decls.push(d); });
  const vars = decls.filter((d) => d.prop.startsWith('--') && tooFaint(d.value)).map((d) => `var(${d.prop}`);
  const found = decls.filter((d) => d.prop === 'color' && (tooFaint(d.value) || vars.some((v) => d.value.startsWith(v)))).map((d) => `${d.parent.selector.replaceAll('\\', '')} { color: ${d.value} }`);
  for (const [f, text] of code) {
    for (const [, , value] of text.matchAll(/(?<![\w-])color:\s*(['"`])(.*?)\1/g)) if (tooFaint(value)) found.push(`${f}: color: ${value}`);
    for (const names of text.split(/['"`]/).filter((t) => /(?<![\w-])text-warn(?![\w-])/.test(t))) {
      const fade = /(?:^|\s)(?:text-)?opacity-(\d+|\[[^\]]+\])(?=\s|$)/.exec(names);
      if (fade && percentOf(/^\d/.test(fade[1]) ? `${fade[1]}%` : fade[1]) < FAINTEST) found.push(`${f}: text-warn with${fade[0]}`);
    }
  }
  return { found, painted: decls.map((d) => d.parent.selector) };
};
const TAILWIND = ['a.css', '@tailwind utilities;'];

test(`No amber words are fainter than ${FAINTEST}%`, async () => {
  const files = readdirSync(root, { recursive: true }).map((f) => f.replaceAll('\\', '/')).filter((f) => /\.(tsx?|jsx?|css)$/.test(f)).map((f) => [f, read(f)]);
  const { found, painted } = await faintWords(files);
  assert.ok(painted.includes(`.text-warn\\/${FAINTEST}`), `text-warn/${FAINTEST} paints nothing: the check reads the wrong files, or change FAINTEST`);
  assert.deepEqual(found, []);
});

test('That check sees a faint amber in every way it can be written, and leaves the rest alone (guard)', async () => {
  const hits = async (...files) => (await faintWords(files)).found.length;
  // One file or rule each, all in one build
  const classes = (list) => faintWords([TAILWIND, ...list.map((c, i) => [`${i}.tsx`, `<i className="${c}" />`])]);
  const seen = ['text-warn/60', 'text-warn/75', 'hover:text-warn/70', '!text-warn/50', 'text-warn/[.6]', 'text-warn/[79%]', 'text-warn opacity-70', 'text-opacity-60 text-warn', 'text-warn/90 opacity-[.7]', 'text-[rgb(var(--kw-warn-text-rgb)/.6)]', `text-[${AMBERS[1]}99]`];
  const { found } = await classes(seen);
  assert.equal(found.length, seen.length, found.join('\n'));
  assert.deepEqual((await classes(['text-warn', 'text-warn/80', 'text-warn/90', 'text-warn/[.85]', 'bg-warn/15', 'border-warn/40', 'text-warn-soft/20', 'text-warn disabled:opacity-70', 'text-bad/70 opacity-50'])).found, []);
  const values = ['rgb(var(--kw-warn-rgb) / .6)', 'rgb(var(--kw-warn-text-rgb) / 70%)', 'color-mix(in srgb, var(--kw-warn) 60%, transparent)', 'color-mix(in srgb, transparent 40%, var(--kw-warn-text))', `rgb(${rgb(AMBERS[1]).join(' ')} / .5)`, "theme('textColor.warn.DEFAULT / 60%')"];
  const rules = (prop) => faintWords([['a.css', values.map((v, i) => `.v${i} { ${prop}: ${v}; }`).join('\n')]]);
  assert.deepEqual((await rules('color')).found.map((f) => f.split(' ')[0]), values.map((_, i) => `.v${i}`));
  for (const prop of ['background', 'border-color']) assert.deepEqual((await rules(prop)).found, [], `not a word: ${prop}`);
  assert.equal(await hits(['a.css', '.x { --quiet: rgb(var(--kw-warn-rgb) / .6); color: var(--quiet); }']), 1, 'through a variable');
  assert.equal(await hits(['a.css', '.x { color: var(--kw-warn); } .y { color: rgb(var(--kw-warn-rgb)); } .z { color: rgb(var(--kw-warn-rgb) / .8); }']), 0, 'full and 80%');
  assert.equal(await hits(['a.css', '@tailwind utilities; :root { --quiet: rgb(var(--kw-warn-rgb) / .6); }'], ['a.tsx', '<i className="text-[color:var(--quiet)]" />']), 1, 'a class through a variable');
  assert.equal(await hits(TAILWIND, ['a.tsx', "<i style={{ color: 'rgb(var(--kw-warn-rgb) / .6)' }} />"]), 1, 'an inline style');
  assert.equal(await hits(TAILWIND, ['a.tsx', "'text-' + tone + '/60'; const all = ['text-warn/60'];"]), 1, 'a joined name that is also written out');
});

test('The backgrounds above are still the ones in the components', () => {
  for (const b of [...BACKGROUNDS, ...WORDS_ON]) for (const [file, text] of b.from) assert.ok(read(file).includes(text), `${b.name}: ${file} no longer has "${text}"`);
  for (const { css } of Object.values(FLOOR)) assert.ok(read('styles/modern.css').includes(css), css);
});

test('The guest pages use the same light amber as the app', () => {
  for (const file of ['../guest/src/tg/tg.css', '../guest/src/wishlist/wish.css']) {
    const found = [...read(file).matchAll(/--kw-warn:\s*(#[0-9a-f]{6})/gi)].map((m) => m[1].toLowerCase());
    assert.ok(found.includes(look.color.light.warn), `${file}: ${found.join(', ')}, look.json has ${look.color.light.warn}`);
  }
});
