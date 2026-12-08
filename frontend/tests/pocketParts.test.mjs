// Pocket's shared Bar (pocketParts.tsx, autonomy/pocket-bar-aria-clamp/brief.md): one clamped, finite share drives
// both the visible fill and aria-valuenow, so joined > expected, time past or x/0 is never "150%" or "NaN" to a
// screen reader, and the fill matches what is read out.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { Bar } from './src/components/results/pocketParts';
`);
const { React, renderToStaticMarkup, Bar } = m;

const bar = (value) => {
  const html = renderToStaticMarkup(React.createElement(Bar, { value, label: 'Joined' }));
  const now = html.match(/aria-valuenow="([^"]*)"/)?.[1];
  const scale = html.match(/scaleX\(([^)]*)\)/)?.[1];
  return { html, now, scale };
};

test('a share over 1 (joined > expected) reads 100 and fills full', () => {
  const b = bar(1.5);
  assert.equal(b.now, '100');
  assert.equal(b.scale, '1');
  assert.match(b.html, /aria-valuemin="0"/);
  assert.match(b.html, /aria-valuemax="100"/);
});

test('a negative share (call time past) reads 0 and is empty', () => {
  const b = bar(-0.2);
  assert.equal(b.now, '0');
  assert.equal(b.scale, '0');
});

test('0/0 (NaN) reads 0, is empty, and "NaN" is nowhere in the markup', () => {
  const b = bar(0 / 0);
  assert.equal(b.now, '0');
  assert.equal(b.scale, '0');
  assert.doesNotMatch(b.html, /NaN/);
});

test('x/0 (Infinity) reads 0 like NaN, never "Infinity"', () => {
  for (const v of [1 / 0, -1 / 0]) {
    const b = bar(v);
    assert.equal(b.now, '0');
    assert.equal(b.scale, '0');
    assert.doesNotMatch(b.html, /Infinity|NaN/);
  }
});

test('an ordinary share rounds to a whole percent and fills to the same share', () => {
  const b = bar(0.426);
  assert.equal(b.now, '43');
  assert.equal(b.scale, '0.426');
  assert.match(b.html, /aria-label="Joined"/);
  assert.match(b.html, /role="progressbar"/);
});
