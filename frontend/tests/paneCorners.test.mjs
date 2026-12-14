// pane-corners (Oleks, Dec 14: "rounded only in bottom"): every pane shows only the canvas outside its curve.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');
const css = read('styles/layers.css').replace(/\/\*[\s\S]*?\*\//g, '');
const modern = read('styles/modern.css').replace(/\/\*[\s\S]*?\*\//g, '');
const rule = (src, sel) => {
  const i = src.indexOf(sel + ' {');
  return i < 0 ? '' : src.slice(i, src.indexOf('}', i));
};

test('pane-corners: the sidebar and the Panel mask their corner wedges with the canvas, without clipping', () => {
  const r = rule(css, '.kw-pane-side::after,\n.kw-pane::after');
  assert.ok(r, 'a corner mask on .kw-pane-side and .kw-pane');
  assert.match(r, /inset: 0;/);
  assert.match(r, /border-radius: inherit;/);
  assert.match(r, /box-shadow: 0 0 0 calc\(var\(--kw-shell-radius\) \+ 2px\) var\(--kw-shell-canvas\);/);
  assert.match(r, /clip-path: inset\(0\);/, 'the mask never reaches the gap, so the resize handles still show');
  assert.match(r, /pointer-events: none;/);
  assert.match(css, /\[data-theme="dark"\] \.kw-pane-side::after,\n\[data-theme="dark"\] \.kw-pane::after \{\n  box-shadow: 0 0 0 1px rgb\(var\(--kw-hairline-rgb\) \/ 0\.06\), 0 0 0 calc\(var\(--kw-shell-radius\) \+ 2px\) var\(--kw-shell-canvas\);/, 'dark keeps the 1 px shell ring under the mask');
  // the handles sit out in the gap and menus open inside the panes, so the panes themselves must not clip
  assert.doesNotMatch(rule(css, '.kw-pane-side'), /overflow/);
  assert.doesNotMatch(css, /\.kw-pane(-side)?\s*\{[^}]*overflow\s*:/);
});

test('pane-corners: in Dev mode the chat row is not filled; the blueprint grid draws inside the rounded chat sheet', () => {
  assert.match(css, /\.kw-blueprint:has\(> \.kw-chat-panes\) \{ background-color: transparent; \}/);
  assert.match(css, /\.kw-blueprint:has\(> \.kw-chat-panes\)::before \{ content: none; \}/);
  assert.match(css, /\.kw-blueprint > \.kw-chat-panes > \.kw-main-sheet \{ isolation: isolate; \}/);
  assert.match(modern, /\.kw-blueprint::before,\n\.kw-blueprint > \.kw-chat-panes > \.kw-main-sheet::before \{\n  content: ''; position: absolute; inset: 0; z-index: -1;/);
  assert.match(read('components/ChatView.tsx'), /className="kw-chat-panes [^"]*"[\s\S]{0,900}className="kw-main-sheet relative [^"]*overflow-hidden"/);
});

test('pane-corners: tokens only, and the block sits with the shell rules, before the drawer and Panel sheet', () => {
  const raw = read('styles/layers.css');
  assert.ok(raw.indexOf('pane-corners') > raw.indexOf('.kw-gap-grip[data-drag]'));
  assert.ok(raw.indexOf('pane-corners') < raw.indexOf('.drawer-float {'));
  assert.doesNotMatch(css, /#[0-9a-f]{3,6}\b/i);
});

test('pane-corners: the docked sidebar is one surface, so This Mac and the accounts line drop their own fill (design check A, B)', () => {
  assert.match(css, /\.kw-pane-side \.kw-place-row,\n\.kw-pane-side \.border-t\.bg-surface-rail\\\/60 \{ background-color: transparent; \}/);
  assert.match(read('components/Sidebar.tsx'), /className="p-3 border-t border-hairline bg-surface-rail\/60 /);
  // the hairlines stay
  assert.match(read('styles/placeChip.css'), /\.kw-place-row \{[^}]*border-bottom: 1px solid var\(--pc-line\);/);
});
