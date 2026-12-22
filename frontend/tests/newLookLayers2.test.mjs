// new-look-layers 2 (build-list.md row 2): the rail capsule, Help for the current view in the rail, the header's
// desktop Help gone in the same PR, --kw-size-rail 56.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const src = join(dirname(fileURLToPath(import.meta.url)), '..', 'src');
const read = (p) => readFileSync(join(src, p), 'utf8');

test('2: the rail is 56 wide and its capsule tokens come from look.json in both themes', () => {
  const look = JSON.parse(read('styles/look.json'));
  assert.equal(look.size.rail, 56);
  for (const t of ['light', 'dark'])
    for (const k of ['railCapsule', 'railIcon', 'railTile', 'railRing', 'railFocus', 'railDot', 'railDotInk']) assert.ok(look.color[t][k], `${t} ${k}`);
  const css = read('styles/layers.css');
  assert.match(css, /\.kw-rail \{ width: var\(--kw-size-rail\);/);
  assert.match(css, /\.kw-rail-cur, \.kw-rail-cur:hover \{[^}]*0 0 0 2px var\(--kw-rail-capsule\), 0 0 0 4px var\(--kw-rail-ring\)/);
  assert.match(css, /\.kw-rail-tile:focus-visible \{ outline: 2px solid var\(--kw-rail-focus\)/);
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ''), /#[0-9a-f]{3,6}\b/i, 'tokens only');
});

test('2: Help sits in the rail for the current view; the desktop chat header no longer has it', () => {
  assert.match(read('Shell.tsx'), /help=\{<RailGuideHelp \/>\}/);
  assert.match(read('components/PipHome.tsx'), /function RailPip\([\s\S]{0,1500}data-guide-help[\s\S]{0,200}openGuidePanel\('help'\)/);
  assert.match(read('components/PipHome.tsx'), /setRailGuide\(props\.guide\)/);
  assert.match(read('App.tsx'), /helpButton=\{isPhone \? <GuideHelpButton guide=\{guide\} phone \/> : undefined\}/);
});

test('PR 2 rework: lit Help has no ring, Dev badge stays inside the list, phone renders no rail Help, space tiles answer hover', () => {
  const css = read('styles/layers.css');
  const pip = read('components/PipHome.tsx');
  assert.match(pip, /kw-rail-btn\$\{lit \? ' kw-rail-on' : ''\}/);
  assert.doesNotMatch(pip, /lit \? ' kw-rail-cur'/);
  assert.match(css, /\.kw-rail-on, \.kw-rail-on:hover \{ background: var\(--kw-rail-tile\); color: var\(--kw-rail-focus\); \}/);
  assert.match(css, /\.kw-rail \.kw-dev-badge \{ right: -3px; bottom: -3px;/);
  assert.match(css, /\.kw-rail-tile\[data-rail-space\]:not\(\.kw-rail-cur\):hover \{[^}]*var\(--kw-rail-icon-rgb\) \/ 0\.28/);
  // #2282 rail only: on a computer the rail "?" is Pip in every sidebar state; nothing but a guide and the band decide it.
  assert.match(pip, /useShellBand\(\) === 'phone'[\s\S]{0,300}if \(!guide\?\.id \|\| phone\) return null/);
});
