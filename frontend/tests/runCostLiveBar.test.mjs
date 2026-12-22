// run-cost-live-bar: the bottom bar's cost cell gains the nearest limit while a turn runs (#2212's `limit`).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const sb = await loadBundled(`export * from './src/statusBar';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { BarCell, Drawer, LimitCard } from './src/components/StatusBar';
  export const cell = (c) => renderToStaticMarkup(React.createElement(BarCell, { cell: c, bot: { id: 'k1', name: 'Lin' }, running: true, waiting: false, usage: null }));
  export const card = (l) => renderToStaticMarkup(React.createElement(LimitCard, { limit: l, at: { right: 8, bottom: 40 } }));
  export const drawer = (p) => renderToStaticMarkup(React.createElement(Drawer, p));
`);
const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');

const month = (over = {}) => ({ kind: 'bot_month', used_usd: 0.8, cap_usd: 1, used_tokens: 20000, cap_tokens: null, pct: 80, resets_at: '2027-01-01T00:00:00Z', ...over });
const day = (over = {}) => ({ kind: 'space_day', used_usd: 0.99, cap_usd: 1.1, used_tokens: 30000, cap_tokens: null, pct: 90, resets_at: '2026-12-17T00:00:00Z', ...over });
const goal = (over = {}) => ({ kind: 'goal', used_usd: null, cap_usd: null, used_tokens: 50000, cap_tokens: 100000, pct: 50, resets_at: null, ...over });

const raw = (limit, over = {}) => ({
  kwant_id: 'k1',
  turn_id: 't1',
  context_id: 'c1',
  input_tokens: 18200,
  output_tokens: 1400,
  cost_usd: 0.42,
  cost_basis: 'catalog',
  elapsed_ms: 42000,
  ...(limit === undefined ? {} : { limit }),
  ...over,
});
const cells = (limit, { running = true, over = {} } = {}) =>
  sb.barCells({ bot: 'Lin', model: 'Opus 5.5', action: 'working', running, usage: sb.parseLiveUsage(raw(limit, over)), elapsedMs: running ? 42000 : null });
const costOf = (cs) => cs.find((c) => c.key === 'cost');

test('no limit key: the cost cell is exactly as before', () => {
  const u = sb.parseLiveUsage(raw(undefined));
  assert.equal(u.limit, null);
  const c = costOf(cells(undefined));
  assert.equal(c.text, '≈ $0.42');
  assert.deepEqual(c.parts, [{ text: '≈ $0.42', value: true }]);
  assert.equal(c.limit, undefined);
  assert.equal(c.warn, undefined);
  assert.equal(c.spoken, 'about $0.42 at list price');
  // A malformed limit (unknown kind, no pct) counts as none.
  assert.equal(sb.parseLimit({ kind: 'space', pct: 80 }), null);
  assert.equal(sb.parseLimit({ kind: 'bot_month' }), null);
  const html = ui.cell(c);
  assert.doesNotMatch(html, /data-limit/);
});

test('each kind has its own words, never "space"', () => {
  assert.equal(costOf(cells(month())).text, '≈ $0.42 · 80% of this month');
  assert.equal(costOf(cells(day())).text, '≈ $0.42 · 90% of today’s limit');
  assert.equal(costOf(cells(goal())).text, '≈ $0.42 · 50% of the goal’s budget');
  for (const k of ['bot_month', 'space_day', 'goal']) {
    const w = sb.LIMIT_WORDS[k];
    for (const s of [w.of, w.over, w.title]) assert.doesNotMatch(s, /space/i);
  }
  // Screen readers get the same words.
  assert.equal(costOf(cells(month())).spoken, 'about $0.42 at list price, 80% of this month');
});

test('below 50%: not on the collapsed bar, only in the expanded bar', () => {
  const c = costOf(cells(month({ pct: 49, used_usd: 0.49 })));
  assert.equal(c.text, '≈ $0.42');
  assert.equal(c.limit, undefined);
  const html = ui.drawer({ bot: { id: 'k1', name: 'Lin' }, usage: sb.parseLiveUsage(raw(month({ pct: 49, used_usd: 0.49 }))), running: true, elapsedMs: 1000, steps: [], engine: 'claude', fallback: null });
  assert.match(html, /data-limit-block="on"/);
  assert.match(html, /49%<\/span> of this month/);
  assert.match(html, /\$0\.49 of \$1\.00/);
  assert.match(html, /aria-valuetext="49% of this month"/);
});

test('50 to 79%: on the bar in the usual ink; 80% and up: the warning colour', () => {
  const at50 = costOf(cells(month({ pct: 50 })));
  assert.equal(at50.text, '≈ $0.42 · 50% of this month');
  assert.equal(at50.warn, undefined);
  assert.match(ui.cell(at50), /data-limit="on"/);
  assert.doesNotMatch(ui.cell(at50), /text-warn/);
  const at80 = costOf(cells(month()));
  assert.equal(at80.warn, true);
  const html = ui.cell(at80);
  assert.match(html, /data-limit="warn"/);
  assert.match(html, /class="text-warn"/);
  // The hover / focus card has the full detail and is hidden from screen readers (its own layer, so it is not in the cell).
  assert.doesNotMatch(html, /data-limit-card/);
  const card = ui.card(sb.parseLimit(month()));
  assert.match(card, /aria-hidden="true" data-limit-card/);
  assert.match(card, /This month’s budget/);
  assert.match(card, /\$0\.80 of \$1\.00/);
  assert.match(card, /text-warn/);
  const bar = src('components/StatusBar.tsx');
  assert.match(bar, /onMouseEnter=\{\(\) => setPeek\(true\)\}/);
  assert.match(bar, /matches\(':focus-visible'\)/);
});

test('over 100% after a Continue says "over", not "140%"', () => {
  const c = costOf(cells(month({ pct: 140, used_usd: 1.4 })));
  assert.equal(c.text, '≈ $0.42 · over this month’s budget');
  assert.doesNotMatch(c.text, /140/);
  assert.equal(c.warn, true);
  assert.equal(costOf(cells(day({ pct: 101 }))).text, '≈ $0.42 · over today’s limit');
  assert.equal(costOf(cells(goal({ pct: 120 }))).text, '≈ $0.42 · over the goal’s budget');
  assert.equal(sb.limitText(month({ pct: 100 })), '100% of this month');
  const html = ui.drawer({ bot: { id: 'k1', name: 'Lin' }, usage: sb.parseLiveUsage(raw(month({ pct: 140, used_usd: 1.4 }))), running: true, elapsedMs: 1, steps: [], engine: 'claude', fallback: null });
  assert.match(html, /aria-valuenow="100"/);
  assert.match(html, /over<\/span> this month’s budget/);
});

test('null caps: only the cap that is set shows', () => {
  const tz = 'America/New_York';
  // Dollar cap only.
  assert.deepEqual(sb.limitRows(sb.parseLimit(month()), tz).map((r) => r.label), ['Spent', 'Starts over']);
  // Token cap only (a goal: no dollars, no reset).
  assert.deepEqual(sb.limitRows(sb.parseLimit(goal()), tz), [{ label: 'Tokens', value: '50k of 100k' }]);
  // Both caps.
  const both = sb.limitRows(sb.parseLimit(month({ cap_tokens: 50000 })), tz);
  assert.deepEqual(both.map((r) => r.label), ['Spent', 'Tokens', 'Starts over']);
  assert.equal(both[1].value, '20k of 50k');
  // Neither: just the percent.
  assert.equal(sb.limitSummary(sb.parseLimit(goal({ cap_tokens: null })), tz), 'The goal’s budget: 50%.');
  // A 0 cap is no cap.
  assert.equal(sb.parseLimit(month({ cap_usd: 0 })).cap_usd, null);
  // The reset reads in the person's time zone.
  assert.equal(sb.resetsText('2027-01-01T00:00:00Z', tz), 'Thu, Dec 31, 7:00 PM');
  assert.equal(sb.limitSummary(sb.parseLimit(month()), tz), 'This month’s budget: 80%. Spent $0.80 of $1.00. Starts over Thu, Dec 31, 7:00 PM.');
  // A turn with a limit but no cost (an API reply without a catalog price): the limit stands alone.
  const c = costOf(cells(month(), { over: { cost_usd: null } }));
  assert.equal(c.text, '80% of this month');
  assert.equal(c.cost, null);
  assert.match(ui.cell(c), /data-limit="warn"/);
});

test('reload mid-turn: GET /api/turns `live.limit` fills the bar, and a newer event wins', () => {
  sb.resetUsage();
  sb.seedTurnUsage([{ context_id: 'c1', live: raw(month({ pct: 60 }), { context_id: null, elapsed_ms: 5000 }) }]);
  const u = sb.usageForContext('c1');
  assert.equal(u.limit.kind, 'bot_month');
  assert.equal(u.limit.pct, 60);
  const c = costOf(sb.barCells({ bot: 'Lin', model: 'Opus 5.5', action: 'working', running: true, usage: u, elapsedMs: 5000 }));
  assert.equal(c.text, '≈ $0.42 · 60% of this month');
  sb.noteTurnUsage(raw(month({ pct: 85 }), { elapsed_ms: 9000 }));
  assert.equal(sb.usageForContext('c1').limit.pct, 85);
  // An older snapshot from the server doesn't take it back.
  sb.seedTurnUsage([{ context_id: 'c1', live: raw(month({ pct: 60 }), { elapsed_ms: 5000 }) }]);
  assert.equal(sb.usageForContext('c1').limit.pct, 85);
  sb.resetUsage();
});

test('at rest the last reply keeps its cost, without the limit', () => {
  const c = costOf(cells(month(), { running: false }));
  assert.equal(c.text, '≈ $0.42');
  assert.equal(c.limit, undefined);
  const html = ui.drawer({ bot: { id: 'k1', name: 'Lin' }, usage: sb.parseLiveUsage(raw(month())), running: false, elapsedMs: null, steps: [], engine: 'claude', fallback: null });
  assert.doesNotMatch(html, /data-limit-block/);
});

test('no screen-reader spam: no live region, the detail is a description read on focus', () => {
  const bar = src('components/StatusBar.tsx');
  assert.doesNotMatch(bar, /aria-live|role="status"|role="alert"/);
  assert.match(bar, /aria-describedby=\{barLimit \? limitId : undefined\}/);
  // The tokens, never a hex.
  assert.doesNotMatch(bar, /#[0-9a-fA-F]{3,6}\b/);
});

test('room on the bar: with a limit, tools and tokens give way earlier and model/status never shrink to one letter', () => {
  const css = readFileSync(new URL('../src/styles/statusBar.css', import.meta.url), 'utf8');
  assert.match(css, /\.kw-sb\[data-sb-limit\] \.kw-sb-w-tools, \.kw-sb\[data-sb-limit\] \.kw-sb-w-tokens \{ display: none; \}/);
  assert.match(css, /@container \(min-width: 920px\)\s+\{ \.kw-sb\[data-sb-limit\] \.kw-sb-w-tools/);
  assert.match(css, /@container \(min-width: 1060px\) \{ \.kw-sb\[data-sb-limit\] \.kw-sb-w-tokens/);
  const src = readFileSync(new URL('../src/components/StatusBar.tsx', import.meta.url), 'utf8');
  assert.match(src, /data-sb-limit=\{barLimit \? '' : undefined\}/);
  assert.match(src, /cell\.key === 'model' \? 'min-w-\[4\.5rem\] shrink'/);
  assert.match(src, /inline-flex min-w-\[4\.5rem\] shrink items-center gap-1\.5/);
});
