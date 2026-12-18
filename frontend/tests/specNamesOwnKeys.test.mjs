// spec-names-own-keys (Rigel #2359 QA, F-next / N1 / N4): tables read by a key a bot or the server sends read their
// own keys only. A check spec key of `__proto__` (goal_propose stores the whole spec) used to make the draft detail
// throw React #31, so the person could not open the draft they were asked to approve. Same pattern for the goal
// card edge (CARD_EDGE) and the list order (sortGoals ORDER), keyed by the server's free-text status.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const b = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { GoalRow, GoalDetailBody } from './src/components/GoalsStrip';
  export { specLines, sortGoals, parseGoal, parseGoalDetail } from './src/goals';
  export const rowHtml = (p) => renderToStaticMarkup(React.createElement(GoalRow, { onOpen() {}, ...p }));
  export const detailHtml = (p) => renderToStaticMarkup(React.createElement(GoalDetailBody, { busy: false, error: null, onAction() {}, ...p }));
`);

const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();
const NOW = Date.parse('2026-12-18T12:00:00Z');
const ago = (m) => new Date(NOW - m * 60_000).toISOString();
const names = { k_cody: 'Cody' };
// JSON.parse, as the server reply is read: `__proto__` becomes an own key (an object literal would set the prototype).
const SPEC = '{"url":"https://kwant.si","__proto__":"y","constructor":"c-val","toString":"t-val","hasOwnProperty":"h-val"}';
const goal = (over = {}) =>
  b.parseGoal({
    id: 'g1', space_id: 's1', title: 'The site stays up', description: '', kwant_id: 'k_cody', status: 'met', mode: 'suggest',
    interval_minutes: 60, created_by: 'k_cody', last_checked_at: ago(10), next_check_at: ago(-50), created_at: ago(600), updated_at: ago(10),
    checks: [{ id: 'c1', label: 'Site answers', kind: 'http', spec: JSON.parse(SPEC), required: true, freshness_minutes: null, latest: null }],
    open_mission: null, ...over,
  });

test('every spec key that names a built-in gets a plain string name and keeps its value verbatim', () => {
  const lines = b.specLines(JSON.parse(SPEC));
  assert.equal(lines.length, 5);
  for (const l of lines) {
    assert.equal(typeof l.name, 'string', JSON.stringify(l));
    assert.ok(l.name.length > 0);
    assert.doesNotMatch(l.name, /native code|object Object|function/);
  }
  assert.deepEqual(lines.map((l) => l.value), ['https://kwant.si', 'y', 'c-val', 't-val', 'h-val']);
  assert.equal(lines[0].name, 'Address', 'a known key keeps its name');
});

test('a draft whose check spec has __proto__ / constructor / toString opens and shows every field', () => {
  const g = goal({ status: 'draft' });
  const detail = b.parseGoalDetail({ goal: g, checks: g.checks, events: [], fix_tasks: [], missions: [] });
  const html = b.detailHtml({ detail, names, now: NOW });
  assert.match(html, /data-verbatim-check="c1"/);
  const t = text(html);
  for (const v of ['https://kwant.si', 'y', 'c-val', 't-val', 'h-val']) assert.ok(t.includes(v), v);
  for (const n of ['Address', 'Proto', 'Constructor', 'ToString', 'HasOwnProperty']) assert.ok(t.includes(n), n);
  assert.doesNotMatch(t, /native code|function/);
});

test('a goal with status constructor does not break the order: Needs you stays first', () => {
  const list = [
    goal({ id: 'a', title: 'A', status: 'met' }),
    goal({ id: 'b', title: 'B', status: 'constructor' }),
    goal({ id: 'c', title: 'C', status: 'paused' }),
    goal({ id: 'd', title: 'D', status: 'needs_you' }),
    goal({ id: 'e', title: 'E', status: 'not_met' }),
  ];
  assert.deepEqual(b.sortGoals(list).map((g) => g.id), ['d', 'e', 'b', 'a', 'c']);
});

test('a goal card whose status names a built-in keeps the plain edge', () => {
  for (const s of ['constructor', '__proto__', 'toString']) {
    const html = b.rowHtml({ goal: goal({ status: s }), names, now: NOW });
    assert.match(html, /border-zinc-800/, s);
    assert.doesNotMatch(html, /native code|object Object|function/, s);
  }
});
