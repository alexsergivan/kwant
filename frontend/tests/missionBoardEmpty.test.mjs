// #1813 (UX polish #1818, u10): a new person's Mission board is not a wall of zeros. With no work yet
// it shows no "This week" tiles, no 8-week chart and no Performance panel: only "No tasks yet" and one
// "Give your team a task" action. Once there is one task the tiles come back (a 0 is useful then, and
// tiles that come and go would shift the layout).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { MissionBoardView } from './src/components/MissionBoardView';
  export const view = (p) => renderToStaticMarkup(React.createElement(MissionBoardView, p));
`);

const NOW = Date.parse('2026-12-09T12:00:00Z');
const noop = () => {};
const task = (over = {}) => ({
  id: 't1', space_id: 's1', mission_id: null, mission_title: null, title: 'Write the pricing copy',
  acceptance: null, state: 'ready', priority: 1, owner_kwant_id: 'k_lin', owner_name: 'Lin', suggested_kwant_id: null,
  budget_tokens: null, spent_tokens: 0, attempts: 0, max_attempts: 3, blocked_reason: null, source_kind: 'handoff', source_id: null,
  channel_id: 'c1', direct_kwant_id: null, thread_id: null, created_by: 'k_ada',
  created_at: '2026-12-09T09:00:00Z', updated_at: '2026-12-09T11:00:00Z', finished_at: null,
  depends_on: [], waiting_on: [], claim: null, needs_you: [],
  checks_summary: { status: 'not_checked', passed: 0, failed: 0, total: 0 },
  ...over,
});
// What a fresh install's server sends: every count 0, cost unknown, an empty 8-week series.
const zeros = {
  verified_7d: 0, false_success_7d: 0, needs_you_now: 0, blocked_now: 0, interventions_7d: 0, tokens_7d: 0, tokens_per_verified_7d: null,
  blocked_minutes_7d: 0, active_weeks: 0, verified_per_active_week: null, cost_7d_usd: null, cost_per_verified_7d_usd: null,
  verified_weekly: Array.from({ length: 8 }, (_, i) => ({ start: `2026-10-${String(14 + i * 7).padStart(2, '0')}`, end: '', verified: 0, active: false })),
};
const props = (over = {}) => ({
  tasks: [], missions: [], insights: zeros, names: { k_lin: 'Lin' }, missionId: null, column: 'ready', loading: false, error: null,
  now: NOW, showPerformance: true, onMission: noop, onColumn: noop, onOpenTask: noop, onApproveMission: noop, onCancelMission: noop,
  onRefresh: noop, onGiveTask: noop, ...over,
});
const giveTask = /<button[^>]*data-give-task[^>]*>[^<]*Give your team a task/;

test('an empty board has no metric tiles, no chart and no Performance: one "No tasks yet" and one action', () => {
  const html = ui.view(props());
  assert.match(html, /data-empty/, 'the empty state shows');
  assert.match(html, /No tasks yet/);
  assert.doesNotMatch(html, /data-this-week/, 'no This week fold');
  assert.doesNotMatch(html, /data-insights/, 'no metric tiles');
  assert.doesNotMatch(html, /Said done, check failed/, 'no "Said done, check failed 0"');
  assert.doesNotMatch(html, /data-board-performance/, 'no Performance panel');
  assert.match(html, giveTask, 'one "Give your team a task" button');
  assert.equal(html.match(/data-give-task/g).length, 1);
});

test('one task brings the tiles and Performance back, and the action goes', () => {
  const html = ui.view(props({ tasks: [task()] }));
  assert.doesNotMatch(html, /data-empty(?!-)/, 'no empty state');
  assert.match(html, /data-this-week/);
  assert.match(html, /data-insights/, 'tiles are back, zeros and all');
  assert.match(html, /Verified this week/);
  assert.match(html, /Said done, check failed/);
  assert.doesNotMatch(html, /False successes/, 'Mira f1: the tile says it plainly');
  assert.match(html, /data-board-performance/, 'Performance is back');
  assert.doesNotMatch(html, /data-give-task/);
});

test('a draft mission is work too: the tiles stay', () => {
  const draft = {
    id: 'm1', space_id: 's1', title: 'Launch the pricing page', goal: 'A live pricing page', status: 'draft', lead_kwant_id: 'k_lin',
    lead_name: 'Lin', channel_id: 'c1', direct_kwant_id: null, thread_id: null, budget_tokens: null, spent_tokens: 0, reserved_tokens: 0,
    over_budget: false, created_by: 'k_lin', approved_at: null, approved_by: null, created_at: '2026-12-09T08:00:00Z',
    updated_at: '2026-12-09T08:00:00Z', finished_at: null,
    counts: { backlog: 0, ready: 0, working: 0, needs_you: 0, review: 0, verified: 0, blocked: 0, failed: 0, cancelled: 0 },
  };
  const html = ui.view(props({ missions: [draft] }));
  assert.match(html, /data-insights/);
});

test('without a way to give a task there is no dead button', () => {
  const html = ui.view(props({ onGiveTask: undefined }));
  assert.match(html, /No tasks yet/);
  assert.doesNotMatch(html, /data-give-task/);
});

test('the app wires the action through the board page to a team chat', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const board = readFileSync(new URL('../src/components/MissionBoardView.tsx', import.meta.url), 'utf8');
  assert.match(app, /<MissionBoardPage[\s\S]{0,4000}?onGiveTask=\{/, 'App passes onGiveTask');
  assert.match(board, /<MissionBoardView[\s\S]{0,6000}?onGiveTask=\{onGiveTask\}/, 'the page hands it to the view');
});

// mission-board-focus-ring (Mira's f4, mission-board-empty/design-check.md:55): every board button
// builds on actionBtn, and its 2px ring sits flush against filled buttons (about 1.2:1) unless it has
// an offset. The gap goes on actionBtn once, so all of them get a ring you can see.
test('every Mission Board button keeps a gap between its focus ring and its fill', () => {
  const board = readFileSync(new URL('../src/components/MissionBoardView.tsx', import.meta.url), 'utf8');
  assert.match(board, /const actionBtn =\s*\n?\s*'[^']*focus-visible:outline-offset-2[^']*'/, 'actionBtn has focus-visible:outline-offset-2');
  for (const name of ['quietBtn', 'subtleBtn', 'mainBtn', 'goodBtn', 'reviewBtn', 'dangerBtn']) {
    assert.match(board, new RegExp(`const ${name} = \`\\$\\{actionBtn\\}`), `${name} builds on actionBtn`);
  }
});

// mission-board-card-focus-ring: the card buttons (Review, Dismiss, Try again, Send back, Cancel)
// build on cardBtn, not actionBtn, so they need the same 2px gap. Not more than 2px: the ring then
// reaches 4px past the button and the rows around it are gap-1.5 (6px). focusRing stays flush.
test('the card buttons keep the same gap between their focus ring and their fill', () => {
  const board = readFileSync(new URL('../src/components/MissionBoardView.tsx', import.meta.url), 'utf8');
  assert.match(board, /const cardBtn =\s*\n?\s*'[^']*focus-visible:outline-offset-2[^']*'/, 'cardBtn has focus-visible:outline-offset-2');
  assert.doesNotMatch(board, /const cardBtn =\s*\n?\s*'[^']*outline-offset-(?!2\b)[^']*'/, 'cardBtn has no other offset');
  assert.doesNotMatch(board, /const focusRing = '[^']*outline-offset/, 'focusRing stays flush');
});
