// light-rail (Oleks, Dec 14 15:07 UTC): in the light theme the rail capsules and the Mac Places picker were too dark.
// Light gets a light rail and a light picker; the dark theme keeps exactly what it had. The picker follows the theme
// the app shows (Rust passes it with kwantPlaces.show), and falls back to prefers-color-scheme.
// Brief and design: /home/maus/shared/ship-software-safely/autonomy/light-rail/ (brief.md, design.md).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM, VirtualConsole } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const read = (p) => readFileSync(new URL(p, import.meta.url), 'utf8');
const look = JSON.parse(read('../src/styles/look.json'));
const layers = read('../src/styles/layers.css');
const generated = read('../src/styles/generated/look.css');
const placesHtml = read('../../apps/mac/loading/places.html');

const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255);
const lum = (h) => {
  const [r, g, b] = hex(h).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

// The dark rail as it shipped in 0.12.12 (new-look-layers 2). It must not move.
const DARK_RAIL = {
  railCapsule: '#272152',
  railIcon: '#d9d5f2',
  railTile: '#3d3578',
  railRing: '#b9adff',
  railFocus: '#ffffff',
  railDot: '#f6c860',
  railDotInk: '#0c0a1c',
};
// Lumi's READY light table (light-rail/design.md (a)).
const LIGHT_RAIL = {
  railCapsule: '#f8f7fc',
  railIcon: '#3a3460',
  railTile: '#eeeaff',
  railRing: '#5b44d4',
  railFocus: '#1c1838',
  railDot: '#f6c860',
  railDotInk: '#0c0a1c',
  railDotEdge: '#a86200',
};

test('light-rail: the light capsule is the sidebar sheet with ink focus, and the dark rail is unchanged', () => {
  const l = look.color.light;
  const d = look.color.dark;
  for (const [k, v] of Object.entries(LIGHT_RAIL)) assert.equal(l[k], v, `light ${k}`);
  assert.equal(l.railCapsule, l.shellSide, 'light capsule = shell side');
  assert.equal(l.railFocus, l.ink, 'light focus = ink');
  assert.ok(lum(l.railCapsule) > 0.8 && lum(l.railIcon) < 0.1, 'light surface, dark icons');
  for (const [k, v] of Object.entries(DARK_RAIL)) assert.equal(d[k], v, `dark ${k} unchanged`);
  assert.equal(d.railDotEdge, d.railDot, 'dark dot edge (unused in dark) is the dot itself');
});

test('light-rail: the count gets its edge, light space glyphs mix with ink, the comment no longer says dark in both', () => {
  // the edge is light-only: dark keeps its 0.12.12 shadow to the pixel
  assert.match(layers, /\.kw-rail-dot \{[^}]*box-shadow: 0 0 0 2px var\(--kw-rail-capsule\);\n\}/);
  assert.match(layers, /\[data-theme="light"\] \.kw-rail-dot \{ box-shadow: 0 0 0 2px var\(--kw-rail-capsule\), inset 0 0 0 1px var\(--kw-rail-dot-edge\); \}/);
  assert.match(layers, /\.kw-rail-cap \{[^}]*box-shadow: var\(--kw-sh-shell\);/);
  assert.match(layers, /\[data-theme="light"\] \[data-space-tile\] \{ --kw-space-glyph-keep: 60%; --kw-space-glyph-mix: var\(--kw-ink\); \}/);
  assert.doesNotMatch(layers, /Dark in both themes/);
  assert.doesNotMatch(layers, /white 2 px ring/);
  // look.css is regenerated: the light block has the light capsule; the dark block keeps the old one and gains only the edge
  const at = generated.indexOf('[data-theme="light"]{');
  const lightBlock = generated.slice(at);
  const darkBlock = generated.slice(0, at);
  assert.match(lightBlock, /--kw-rail-capsule:#f8f7fc;/);
  assert.match(lightBlock, /--kw-rail-dot-edge:#a86200;/);
  assert.match(darkBlock, /--kw-rail-capsule:#272152;/);
  assert.match(darkBlock, /--kw-rail-focus:#ffffff;/);
  assert.match(darkBlock, /--kw-rail-dot-edge:#f6c860;/);
});

test('light-rail: SpaceTile marks itself and its glyph reads the mix through style, with dark fallbacks', async () => {
  globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };
  const m = await loadBundled(`
    import React from 'react';
    import { renderToStaticMarkup } from 'react-dom/server.browser';
    import { SpaceTile, SpaceGlyph } from './src/components/Spaces';
    export const tile = (p) => renderToStaticMarkup(React.createElement(SpaceTile, p));
    export const glyph = (p) => renderToStaticMarkup(React.createElement(SpaceGlyph, p));
  `);
  const html = m.tile({ space: { id: 'spc_a', icon: '💼', color: '#f59e0b' }, size: 40 });
  assert.match(html, /data-space-tile="true"/);
  assert.match(html, /style="fill:color-mix\(in srgb, #f59e0b var\(--kw-space-glyph-keep, 65%\), var\(--kw-space-glyph-mix, white\)\)"/);
  assert.doesNotMatch(html, /fill="color-mix/, 'not as an SVG attribute (WebKit)');
  // other glyph callers have no data-space-tile, so the light mix never reaches them
  assert.doesNotMatch(m.glyph({ rows: ['#'], px: 9, colour: '#f59e0b' }), /data-space-tile/);
});

function picker({ system = 'dark' } = {}) {
  const vc = new VirtualConsole();
  const errors = [];
  vc.on('jsdomError', (e) => { if (!/navigation/i.test(String(e.message))) errors.push(e); });
  const dom = new JSDOM(placesHtml, {
    runScripts: 'dangerously',
    pretendToBeVisual: true,
    virtualConsole: vc,
    beforeParse(w) {
      w.matchMedia = (q) => ({
        matches: q === '(prefers-color-scheme: light)' ? system === 'light' : false,
        media: q,
        addEventListener() {},
        removeEventListener() {},
      });
    },
  });
  const root = dom.window.document.documentElement;
  const show = (extra) => dom.window.kwantPlaces.show({ mac: true, rows: [{ kind: 'mac', name: 'This Mac', sub: 'Running', n: 0, cur: true }], actions: [], ...extra });
  return { root, show, errors };
}

test('light-rail: the Places picker paints the theme Rust sends, even against the system', () => {
  const a = picker({ system: 'dark' });
  a.show({ theme: 'light' });
  assert.equal(a.root.getAttribute('data-theme'), 'light', 'kwant light on a dark Mac: light picker');
  a.show({ theme: 'dark' });
  assert.equal(a.root.getAttribute('data-theme'), 'dark');
  assert.deepEqual(a.errors, []);
  const b = picker({ system: 'light' });
  b.show({ theme: 'dark' });
  assert.equal(b.root.getAttribute('data-theme'), 'dark', 'kwant dark on a light Mac: dark picker');
});

test('light-rail: without a theme (or with an odd one) the picker follows prefers-color-scheme', () => {
  const light = picker({ system: 'light' });
  assert.equal(light.root.getAttribute('data-theme'), 'light', 'before the first show');
  light.show({});
  assert.equal(light.root.getAttribute('data-theme'), 'light');
  light.show({ theme: 'sepia' });
  assert.equal(light.root.getAttribute('data-theme'), 'light', 'an unknown word is ignored');
  const dark = picker({ system: 'dark' });
  dark.show({ theme: null });
  assert.equal(dark.root.getAttribute('data-theme'), 'dark');
});

test('light-rail: the picker has a light palette and keeps every dark value it had', () => {
  const css = placesHtml.match(/<style>([\s\S]*?)<\/style>/)[1];
  const block = (sel) => {
    const i = css.indexOf(`${sel} {`);
    assert.ok(i >= 0, sel);
    return css.slice(i, css.indexOf('}', i));
  };
  const dark = block(':root');
  for (const v of ['#1a1538', '#231d4b', '#2c2552', '#f7f6ff', '#9a94c4', '#bcb7de', '#b8adff', '#fda4af', '#d9d6f0', 'rgb(255 255 255 / .10)', 'rgb(184 173 255 / .45)'])
    assert.ok(dark.includes(v), `dark keeps ${v}`);
  assert.match(dark, /--pk-n-edge: transparent;/, 'the dark count draws no edge');
  const light = block(':root[data-theme="light"]');
  const varOf = (b, n) => b.match(new RegExp(`--pk-${n}: (#[0-9a-f]{6})`))[1];
  assert.ok(lum(varOf(light, 'card')) > 0.8, 'light card is light');
  assert.ok(lum(varOf(light, 'ink')) < 0.05, 'light ink is dark');
  // Lumi's READY table (design.md (b))
  for (const [n, v] of [['card', '#ffffff'], ['ink', '#1c1838'], ['head', '#3a3460'], ['sub', '#5f5886'], ['bad', '#c22f4b'], ['sel', '#eeeaff'], ['glyph', '#5b44d4'], ['cur', '#5b44d4'], ['n-edge', '#a86200'], ['hint', '#5f5886'], ['hint-key', '#3a3460']])
    assert.equal(varOf(light, n), v, `light ${n}`);
  assert.match(light, /--pk-sel-ring: rgb\(91 68 212 \/ \.70\);/);
  // outside the two palette blocks, the picker's rules use only its variables
  const rules = css.replace(/:root[^{]*\{[^}]*\}/g, '');
  assert.doesNotMatch(rules, /#[0-9a-f]{3,6}\b/i, 'colours live in the palettes');
  assert.doesNotMatch(rules, /rgb\(/, 'no colour outside the palettes');
});

test('light-rail: the chip sends its page theme with the picker ask', async () => {
  const m = await loadBundled(`export { placesUrl } from './src/placeChip';`);
  assert.equal(m.placesUrl(12.4, 44.6, 'light'), 'kwant-app://places?at=12,45&theme=light');
  assert.equal(m.placesUrl(1, 2, 'dark'), 'kwant-app://places?at=1,2&theme=dark');
  assert.equal(m.placesUrl(1, 2, 'sepia'), 'kwant-app://places?at=1,2');
  assert.equal(m.placesUrl(1, 2), 'kwant-app://places?at=1,2');
  assert.match(read('../src/components/PlaceChip.tsx'), /placesUrl\(r \? r\.left : 0, r \? r\.bottom : 0, pageTheme\(\)\)/);
});
