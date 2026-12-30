// new-look-layers 4: raised selected row (direction.md rules 5 + 14). The raised fill, top highlight and
// --kw-sh-row live on ::before; only its opacity fades (140 ms); no tinted fill, no background/shadow transition.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
const look = JSON.parse(read('src/styles/look.json'));
const css = read('src/styles/layers.css');
const gen = read('src/styles/generated/look.css');

test('tokens: row-raised, row shadow, raised highlight and a 140 ms select duration, both themes', () => {
  assert.equal(look.motion.duration.select, 140);
  for (const t of ['light', 'dark']) {
    assert.ok(look.color[t].rowRaised, `${t} rowRaised`);
    assert.ok(look.shadow[t].row, `${t} row shadow`);
    assert.match(look.extra[t].raisedHighlight, /^inset 0 1px 0 /, `${t} 1 px top highlight`);
  }
  for (const v of ['--kw-row-raised:', '--kw-row-raised-rgb:', '--kw-sh-row:', '--kw-raised-highlight:', '--kw-dur-select:'])
    assert.ok(gen.includes(v), v);
});

test('recipe: ::before carries fill + highlight + shadow; only opacity transitions', () => {
  const before = css.match(/\.kw-raise::before\s*\{([^}]*)\}/)[1];
  assert.match(before, /background:\s*var\(--kw-row-raised\)/);
  assert.match(before, /box-shadow:\s*var\(--kw-raised-highlight\),\s*var\(--kw-sh-row\)/);
  assert.match(before, /opacity:\s*0/);
  assert.match(before, /transition:\s*opacity var\(--kw-dur-select\) var\(--kw-ease-out\)/);
  assert.match(css, /\.kw-raise\.kw-raise-on::before\s*\{\s*opacity:\s*1/);
  assert.match(css, /\.kw-raise\.kw-raise-on\s*\{[^}]*font-weight:\s*600/);
  assert.match(css, /\.kw-raise\.kw-raise-on \.lucide(?::not\(:where\(\.kw-sl-icon(?:, \.kw-shield)?\)\))?\s*\{[^}]*--kw-accent-ink-rgb/);
  assert.match(css, /prefers-reduced-motion: reduce\)[\s\S]*?\.kw-raise::before\s*\{\s*transition:\s*none/);
  assert.match(css, /:root\[data-motion='reduce'\] \.kw-raise::before\s*\{\s*transition:\s*none/);
  assert.doesNotMatch(css.slice(css.indexOf('new-look-layers 4')), /transition:[^;]*(background|box-shadow)/);
});

test('every selected row / tab / segment uses the raised recipe and no tinted fill', () => {
  const files = ['Sidebar.tsx', 'Panel.tsx', 'MissionBoardView.tsx', 'InboxPage.tsx', 'PhoneTabBar.tsx', 'PerformancePanel.tsx'];
  for (const f of files) {
    const src = read(`src/components/${f}`);
    assert.match(src, /kw-raise-on/, `${f} raises its selection`);
    assert.doesNotMatch(src, /bg-zinc-800 text-zinc-100 shadow-sm|bg-sky-400\/15|data-tab-active-bar/, `${f} old selected style gone`);
  }
  const side = read('src/components/Sidebar.tsx');
  assert.doesNotMatch(side, /active \? '[^']*bg-accent-soft/, 'no tinted fill on a selected sidebar row');
});

test('segmented wells: sunken, radius 12, padding 3', () => {
  assert.match(css, /\.kw-seg\s*\{[^}]*padding:\s*3px[^}]*border-radius:\s*12px[^}]*--kw-sunken-rgb/);
  assert.match(read('src/components/InboxPage.tsx'), /kw-seg/);
  assert.match(read('src/components/Panel.tsx'), /role="tablist" aria-label="Panel" className="kw-seg /, 'Panel tabs sit in the well (mockup .seg.ptabs)');
  assert.equal((read('src/components/MissionBoardView.tsx').match(/"kw-seg /g) || []).length, 3);
});

test('round 2: focus beats the forced-colors outline; Pip clears the 65 px bar; jar icon is accent-ink; 44 px phone segments', () => {
  assert.match(css, /forced-colors: active\)[\s\S]*?\.kw-raise\.kw-raise-on:not\(:focus-visible\)/);
  assert.match(read('src/components/PipHome.tsx'), /bottom-\[calc\(58px\+env\(safe-area-inset-bottom\)\)\]/);
  assert.match(read('src/components/IdeaJarRow.tsx'), /active \? 'text-accent-ink'/);
  const board = read('src/components/MissionBoardView.tsx');
  assert.equal((board.match(/kw-raise min-h-\[44px\] sm:min-h-\[30px\]/g) || []).length, 2, 'Group by + Show as');
  assert.match(read('src/components/PerformancePanel.tsx'), /kw-raise min-h-\[44px\] sm:min-h-\[30px\]/);
  assert.doesNotMatch(read('src/styles/ideaShell.css'), /57px/);
});
