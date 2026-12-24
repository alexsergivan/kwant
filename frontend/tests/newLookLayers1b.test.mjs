// new-look-layers 1b: the sidebar folds at 768 to 1279 and opens as a drawer; the Panel floats under 1024.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');
const app = read('App.tsx');
const css = read('styles/layers.css');
const side = read('components/Sidebar.tsx');
const band = read('shellBand.ts');

test('1b: the sidebar folds from 768 to 1023, and from 1024 to 1279 only while a chat has the Panel open', () => {
  assert.match(app, /const bandFolded = shellBand === 'narrow' \|\| \(shellBand === 'mid' && isVmPaneOpen && page === 'chat'\)/);
  // new-look-layers 3 adds the person's own Hide sidebar on top of the band rule
  assert.match(app, /const sideFolded = !isPhone && \(bandFolded \|\| sideHidden\)/);
  assert.match(app, /\{!sideFolded && !\(bizSpace && page === 'business'\) && sidebar\('all'\)\}/);
  assert.match(app, /\{sideFolded && sideDrawer && sidebar\('all', undefined, true\)\}/);
  assert.match(band, /width >= 1280\) return 'wide'/);
  assert.match(band, /width >= 1024\) return 'mid'/);
});

test('1b: Show sidebar is a 32 px ghost with aria-expanded, first in the chat header and in a page strip', () => {
  assert.match(app, /aria-label="Show sidebar"[\s\S]{0,80}aria-expanded=\{sideDrawer\}/);
  assert.match(app, /className="shrink-0 w-8 h-8 /);
  assert.match(app, /headerLead=\{sideToggle\}/);
  assert.match(read('components/ChatView.tsx'), /\{!onBack && headerLead\}\s*\{onBack && \(/);
});

test('1b: the drawer closes on a row pick, Esc and a click outside; focus goes to search, Esc returns it', () => {
  assert.match(app, /setSideDrawer\(false\);\s*\}, \[selectedId, page\]\)/);
  assert.match(app, /querySelector<HTMLElement>\('\[data-search-row\]'\)/);
  assert.match(app, /e\.key !== 'Escape'[\s\S]{0,400}sideToggleRef\.current\?\.focus\(\)/);
  assert.match(app, /addEventListener\('pointerdown', onDown, true\)/);
  assert.match(app, /if \(!sideFolded\) setSideDrawer\(false\)/);
});

test('1b: drawer 248, gap inset, solid panel, float shadow, no scrim; Panel sheet glass that blur off makes solid', () => {
  assert.match(side, /drawer \? 'drawer-float absolute z-50 w-\[248px\]'/);
  assert.match(css, /\.drawer-float \{[^}]*top: var\(--kw-shell-gap\);[^}]*left: var\(--kw-shell-gap\);[^}]*bottom: var\(--kw-shell-gap\);[^}]*background: var\(--kw-panel\);[^}]*box-shadow: var\(--kw-sh-float\)/);
  assert.match(css, /\.pnl-sheet \{[^}]*width: min\(360px[^}]*background: var\(--kw-glass\)/);
  assert.match(css, /\[data-blur="off"\] \.pnl-sheet \{ background: var\(--kw-panel\); \}/);
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ''), /#[0-9a-f]{3,6}\b/i, 'tokens only');
});

test('1b: the Panel sheet sits above the composer (z-40) and under the drawer, and ends above the status bar', () => {
  assert.match(read('components/Panel.tsx'), /sheet \? 'pnl-sheet absolute z-\[45\] overflow-hidden'/);
  assert.match(css, /\.pnl-sheet \{[^}]*bottom: calc\(var\(--kw-tail-h, 0px\) \+ var\(--kw-shell-gap\)\);/);
  assert.match(css, /\.pnl-sheet \{ top: 8px; right: 8px; bottom: calc\(var\(--kw-tail-h, 0px\) \+ 8px\);/);
});
