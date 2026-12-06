// House (26e) must read as a house at 22 px, not a party hat on a smiley (Oleks, Nov 16: v1 and v3 did).
// v4 (Mira): the body IS the house. Guards the shape: the eave (y 9) is the widest row and overhangs the
// walls, a door sits at the bottom centre, the chimney is on the left (mood badges sit top-right), no
// 'roof' accessory is drawn on a round body, and House comes from its role only, never from a name.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const s = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModernAvatar } from './src/components/ModernAvatar';
  export const svg = (p) => renderToStaticMarkup(React.createElement(ModernAvatar, { size: 22, ...p }));
`);

const FRAME = new Set(['#4a3f8a', '#15112e']);
const rects = (html) => [...html.matchAll(/<rect x="(\d+)" y="(\d+)" width="(\d+)" height="(\d+)" fill="([^"]+)"/g)]
  .map(([, x, y, w, h, fill]) => ({ x: +x, y: +y, w: +w, h: +h, fill }))
  .filter((r) => !FRAME.has(r.fill));
const DOOR = '#8f5b4a';
// new look D: buddies draw on 12x12; the door is 2x3 at the bottom centre (x 5, y 8)
const isHouse = (html) => rects(html).some((r) => r.fill === DOOR && r.w === 2 && r.h === 3 && r.x === 5 && r.y === 8);

test('House is a house: a door, the eave at y 4 is the widest row, a chimney on the left', () => {
  const r = rects(s.svg({ role: 'home', name: 'House' }));
  assert.ok(isHouse(s.svg({ role: 'home', name: 'House' })), 'a 2x3 door at the bottom centre (x 5, y 8)');
  assert.ok(r.some((e) => e.fill === '#ffe066' && e.x === 6 && e.y === 9), 'the door has its knob');
  const width = (y) => {
    const xs = r.filter((e) => e.y <= y && y < e.y + e.h).flatMap((e) => [e.x, e.x + e.w]);
    return xs.length ? Math.max(...xs) - Math.min(...xs) : 0;
  };
  const eave = width(4);
  assert.equal(eave, 10, 'the eave spans x 1-10');
  for (let y = 0; y < 12; y++) if (y !== 4) assert.ok(width(y) < eave, `row ${y} (${width(y)}) is narrower than the eave`);
  const walls = r.find((e) => e.y === 5 && e.h === 6 && e.w === 8);
  assert.ok(walls && walls.x === 2, 'square 8-wide walls at x 2-9, 1 px inside each eave end');
  const chimney = r.find((e) => e.x === 2 && e.y === 0 && e.h === 3);
  assert.ok(chimney, 'chimney on the left slope (x 2)');
});

test('no v3 roof is drawn: nothing in front of the face, no round body under a hat', () => {
  const html = s.svg({ role: 'home', name: 'House' });
  // The round buddy body starts with a 6-wide row at (3, 3); a house has none.
  assert.ok(!rects(html).some((e) => e.x === 3 && e.y === 3 && e.w === 6 && e.h === 1), 'no round body');
});

test('every mood still draws the same house', () => {
  for (const mood of ['working', 'done', 'error', 'needs_you', 'thinking']) {
    assert.ok(isHouse(s.svg({ role: 'home', name: 'House', mood })), `${mood}: still a house`);
  }
});

test('House comes from its role only: a name or title with "home" or "house" is not a house', () => {
  for (const p of [
    { role: 'writer', name: 'Homework helper' },
    { role: 'Homework helper', name: 'Homework helper' },
    { role: 'Home office', name: 'Home office' },
    { role: 'Housekeeping', name: 'Housekeeping' },
    { name: 'Home office' },
  ]) {
    assert.ok(!isHouse(s.svg(p)), `${JSON.stringify(p)} must not be a house`);
  }
});
