// A bot whose saved look is named like a built-in key (constructor, toString, __proto__, hasOwnProperty) keeps its
// picture: the look is not a style, so the avatar falls back to the name rules like any unknown look.
// (Rigel, #2343 QA N2: it threw "Cannot read properties of undefined (reading 'toLowerCase')".)
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import { loadBundled } from './bundle.mjs';

const s = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModernAvatar, pickCreature, paletteCreature } from './src/components/ModernAvatar';
  export { pickCreature, paletteCreature };
  export const look = (p) => {
    const html = renderToStaticMarkup(React.createElement(ModernAvatar, { size: 36, ...p }));
    return html.slice(html.indexOf('<svg'), html.indexOf('</svg>'));
  };
`);

const ODD = ['constructor', 'toString', '__proto__', 'hasOwnProperty', 'valueOf'];

test('the app avatar: an odd look name draws, as the same creature as an unknown look', () => {
  for (const role of ODD) {
    const name = `Bot ${role}`;
    const c = s.pickCreature(role, name);
    assert.equal(typeof c.body, 'string', `${role}: has a body colour`);
    assert.equal(typeof c.accessory, 'string', `${role}: has an accessory`);
    assert.doesNotThrow(() => s.look({ role, name }), `${role}: renders`);
    assert.match(s.look({ role, name }), /<svg/, `${role}: draws`);
  }
});

test('the app avatar: an odd look name picks what the name rules pick', () => {
  // "constructor" holds none of the rule words, so the name decides; a designer stays a designer.
  assert.deepEqual(s.pickCreature('constructor', 'Design helper'), s.pickCreature('no-such-look', 'Design helper'));
  assert.deepEqual(s.pickCreature('toString', 'QA bot'), s.pickCreature('no-such-look', 'QA bot'));
});

test('a palette named like a built-in falls back to cyan', () => {
  for (const name of ODD) assert.deepEqual(s.paletteCreature(name), s.paletteCreature('cyan'), name);
});

test('the Mac loading creatures: an odd look name draws too', () => {
  const src = readFileSync(new URL('../../apps/mac/loading/creatures.js', import.meta.url), 'utf8');
  const ctx = { window: {} };
  vm.runInNewContext(src, ctx);
  const { pickCreature, creatureSvg } = ctx.window.kwCreature;
  for (const role of ODD) {
    const c = pickCreature(role, `Bot ${role}`);
    assert.equal(typeof c.body, 'string', `${role}: has a body colour`);
    assert.equal(typeof c.accessory, 'string', `${role}: has an accessory`);
    assert.match(creatureSvg(role, `Bot ${role}`, 36), /<svg/, `${role}: draws`);
  }
});
