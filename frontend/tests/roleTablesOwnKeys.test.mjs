// role-tables-own-keys (Rigel #2346 N5): a table read by a key the server or a bot sends reads its own keys only, so
// a goal status or a Needs you reason of `constructor` / `__proto__` falls back instead of reaching a built-in.
// The other spots in N5 (Comparison ROLE_TINT, Pocket LINK_TEXT, GoalsStrip VERDICT_ICON) only see keys the client
// checked or set itself; see autonomy/role-tables-own-keys/impl.md.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const b = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { GoalStatusPill } from './src/components/GoalsStrip';
  export { goalStatusLook, needsYouText, GOAL_STATUS } from './src/goals';
  export { validComparison } from './src/smartResults';
  export const pillHtml = (status) => renderToStaticMarkup(React.createElement(GoalStatusPill, { status }));
`);

const BUILT_INS = ['constructor', '__proto__', 'toString', 'hasOwnProperty'];

test('a goal status that names a built-in reads as Can’t check, never a built-in', () => {
  for (const s of BUILT_INS) assert.deepEqual(b.goalStatusLook(s), b.GOAL_STATUS.unknown, s);
  assert.equal(b.goalStatusLook('met'), b.GOAL_STATUS.met);
});

test('the status pill draws Can’t check for a built-in name instead of throwing', () => {
  const unknown = b.pillHtml('unknown');
  for (const s of BUILT_INS) {
    const html = b.pillHtml(s);
    assert.match(html, /data-pill-look="unknown"/, s);
    assert.match(html, /Can’t check/, s);
    assert.equal(html.replace(/data-goal-status="[^"]*"/, ''), unknown.replace(/data-goal-status="[^"]*"/, ''), s);
  }
});

test('a Needs you reason that names a built-in is shown as its own words', () => {
  assert.equal(b.needsYouText('constructor'), 'Needs you: constructor');
  assert.equal(b.needsYouText('__proto__'), 'Needs you: proto');
  assert.equal(b.needsYouText('toString'), 'Needs you: toString');
  for (const s of BUILT_INS) assert.doesNotMatch(b.needsYouText(s), /native code|object Object|function/, s);
  assert.match(b.needsYouText('fix_ready'), /^Needs you: a fix is ready/);
});

test('a comparison column role that names a built-in is refused, so the reply keeps its own table', () => {
  const block = (role) => ({
    id: 'c1', type: 'comparison', title: 'T', source: { kind: 'markdown_table', index: 0 }, provenance: { kind: 'reply_text' },
    columns: [{ key: 'a', label: 'Plan', numeric: false }, { key: 'b', label: 'Price', numeric: false, role }],
    rows: [1, 2, 3].map((i) => ({ id: `r${i}`, cells: [`P${i}`, `${i}`] })),
  });
  assert.ok(b.validComparison(block('pros')), 'a known role still renders');
  for (const s of BUILT_INS) assert.equal(b.validComparison(block(s)), null, s);
});
