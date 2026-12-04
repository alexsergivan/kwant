// new-look-statusbar (C2): the bottom bar's numbers and its drawer.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const sb = await loadBundled(`export * from './src/statusBar';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { Drawer, UpdateChip } from './src/components/StatusBar';
  export const drawer = (p) => renderToStaticMarkup(React.createElement(Drawer, p));
  export const chip = (view) => renderToStaticMarkup(React.createElement(UpdateChip, { view, onOpen: () => {} }));
`);
const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), 'utf8');

const usage = (over = {}) =>
  sb.parseLiveUsage({
    kwant_id: 'k1',
    turn_id: 't1',
    context_id: 'c1',
    model: 'claude-sonnet-5-5',
    model_name: 'Sonnet 5.5',
    input_tokens: 18200,
    fresh_input_tokens: 2000,
    cache_read_tokens: 16200,
    cache_write_tokens: 0,
    output_tokens: 1400,
    model_calls: 3,
    tool_calls: 4,
    context_tokens: 240000,
    context_window: 1000000,
    context_pct: 24,
    cost_usd: 0.08,
    cost_basis: 'provider',
    output_tps: 62.4,
    elapsed_ms: 42000,
    ...over,
  });

const keys = (cells) => cells.map((c) => c.key);

test('a running turn shows every cell, left to right, as the server sent the numbers', () => {
  const cells = sb.barCells({ bot: 'Lin', model: 'Sonnet 5.5', action: 'reading fort-collins.csv', running: true, usage: usage(), elapsedMs: 42000 });
  assert.deepEqual(keys(cells), ['bot', 'model', 'action', 'tools', 'speed', 'tokens', 'context', 'cost', 'elapsed']);
  const t = Object.fromEntries(cells.map((c) => [c.key, c.text]));
  assert.equal(t.action, 'Reading fort-collins.csv');
  assert.equal(t.tools, '4 tools');
  assert.equal(t.speed, '62.4 tok/s');
  assert.equal(t.tokens, 'in 18.2k · out 1.4k');
  assert.equal(t.context, 'context 24%');
  assert.equal(t.cost, '$0.08');
  assert.equal(t.elapsed, '0:42');
});

test('Codex and Grok CLI (no turn_usage): model, action and elapsed only, never 0 or a dash', () => {
  const cells = sb.barCells({ bot: 'Vega', model: 'GPT-5.5 Codex', action: 'working on it', running: true, usage: null, elapsedMs: 5000 });
  assert.deepEqual(keys(cells), ['bot', 'model', 'action', 'elapsed']);
  for (const c of cells) assert.doesNotMatch(c.text, /^(0|—|-)$/);
});

test('resting: live figures (speed, elapsed) go, the last reply stays', () => {
  const cells = sb.barCells({ bot: 'Lin', model: 'Sonnet 5.5', action: null, running: false, usage: usage(), elapsedMs: null });
  assert.deepEqual(keys(cells), ['bot', 'model', 'action', 'tools', 'tokens', 'context', 'cost']);
  assert.equal(cells[2].text, 'Standing by');
});

test('a catalog cost reads as an estimate; empty numbers leave their cell out', () => {
  const cells = sb.barCells({ bot: 'Lin', model: null, action: null, running: true, usage: usage({ cost_basis: 'catalog', tool_calls: 0, context_pct: null, context_window: null, output_tps: null }), elapsedMs: 1000 });
  assert.deepEqual(keys(cells), ['bot', 'action', 'tokens', 'cost', 'elapsed']);
  assert.equal(cells.find((c) => c.key === 'cost').text, '≈ $0.08');
  assert.match(cells.find((c) => c.key === 'cost').spoken, /about \$0\.08 at list price/);
  assert.match(sb.barLabel(cells, false), /Show details$/);
});

test('parse: needs a bot and a turn; bad numbers become absent, a cost-less basis is dropped', () => {
  assert.equal(sb.parseLiveUsage({ turn_id: 't' }), null);
  assert.equal(sb.parseLiveUsage(null), null);
  const u = sb.parseLiveUsage({ kwant_id: 'k', turn_id: 't', input_tokens: -5, cost_basis: 'catalog', output_tps: 0, context_window: 0 });
  assert.equal(u.input_tokens, 0);
  assert.equal(u.cost_usd, null);
  assert.equal(u.cost_basis, null);
  assert.equal(u.output_tps, null);
  assert.equal(u.context_window, null);
});

test('store: events by chat, a reload seeds turns[].live without going back in time', () => {
  sb.resetUsage();
  const v0 = sb.usageVersion();
  sb.noteTurnUsage({ kwant_id: 'k1', turn_id: 't1', context_id: 'c1', output_tokens: 10, elapsed_ms: 9000 });
  assert.ok(sb.usageVersion() > v0);
  assert.equal(sb.usageForContext('c1').output_tokens, 10);
  // An older snapshot of the same turn from GET /api/turns doesn't win over the event.
  sb.seedTurnUsage([{ context_id: 'c1', live: { kwant_id: 'k1', turn_id: 't1', output_tokens: 4, elapsed_ms: 3000 } }]);
  assert.equal(sb.usageForContext('c1').output_tokens, 10);
  // A turn that loads mid-way: its chat comes from the turn row.
  sb.seedTurnUsage([{ context_id: 'c2', live: { kwant_id: 'k2', turn_id: 't2', output_tokens: 7, elapsed_ms: 1000 } }, { context_id: 'c3' }]);
  assert.equal(sb.usageForContext('c2').output_tokens, 7);
  assert.equal(sb.usageForContext('c3'), null);
  // Failover: the counts restart for the new attempt and the bar follows the newest event.
  sb.noteTurnUsage({ kwant_id: 'k1', turn_id: 't1', context_id: 'c1', output_tokens: 2, elapsed_ms: 12000 });
  assert.equal(sb.usageForContext('c1').output_tokens, 2);
  sb.resetUsage();
  assert.equal(sb.usageForContext('c1'), null);
});

test('tools by name from the steps, most calls first', () => {
  const steps = [
    { kind: 'tool', tool: 'read_file', title: 'a' },
    { kind: 'thinking', title: 't' },
    { kind: 'tool', tool: 'shell', title: 'b' },
    { kind: 'tool', tool: 'shell', title: 'c' },
    { kind: 'tool', tool: ' ', title: 'd' },
  ];
  assert.deepEqual(sb.toolsByName(steps), [
    { name: 'shell', calls: 2 },
    { name: 'read_file', calls: 1 },
  ]);
  assert.deepEqual(sb.toolsByName(null), []);
});

test('cost words: today is a UTC day, null when nothing reported a cost; monthly budgets', () => {
  const now = new Date('2026-12-04T23:30:00Z');
  const rows = [
    { day: '2026-12-04', cost_usd: 0.5 },
    { day: '2026-12-04', cost_usd: null },
    { day: '2026-12-04', cost_usd: 0.25 },
    { day: '2026-12-03', cost_usd: 9 },
  ];
  assert.equal(sb.todayCost(rows, now), 0.75);
  assert.equal(sb.todayCost([{ day: '2026-12-04', cost_usd: null }], now), null);
  assert.equal(sb.monthLabel({ budget_usd: 20 }), 'This month · limit $20.00');
  assert.equal(sb.monthLabel({ budget_usd: 0 }), 'This month');
  assert.equal(sb.costNote({ cost_basis: 'catalog' }, 'claude'), 'At API prices; your plan may cover it');
  assert.equal(sb.costNote({ cost_basis: 'catalog' }, 'openai'), 'Estimate at list price');
  assert.equal(sb.costNote({ cost_basis: 'provider' }, 'claude'), null);
  assert.equal(sb.contextOf({ context_tokens: 240000, context_window: 1000000 }), '240k of 1M');
  assert.equal(sb.contextOf({ context_tokens: 5, context_window: null }), null);
});

test('open state is remembered per device, and private mode is fine', () => {
  const store = new Map();
  const s = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
  assert.equal(sb.readOpen(s), false);
  sb.saveOpen(true, s);
  assert.equal(sb.readOpen(s), true);
  const broken = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); } };
  assert.equal(sb.readOpen(broken), false);
  assert.doesNotThrow(() => sb.saveOpen(true, broken));
});

test('the update chip says where the update is', () => {
  assert.equal(sb.updateChipText({ kind: 'available', version: '0.11.1' }), 'kwant 0.11.1 is ready');
  assert.equal(sb.updateChipText({ kind: 'downloading', version: '0.11.1', progress: 0.42 }), 'Downloading kwant 0.11.1 42%');
  assert.equal(sb.updateChipText({ kind: 'downloading', version: '0.11.1', progress: null }), 'Downloading kwant 0.11.1');
  assert.equal(sb.updateChipText({ kind: 'error', version: '0.11.1' }), 'kwant 0.11.1 didn’t install');
  const html = ui.chip({ kind: 'available', version: '0.11.1', notes: '', url: '' });
  assert.match(html, /data-update-chip="available"/);
  assert.match(html, /aria-label="kwant 0.11.1 is ready. Open the update"/);
});

test('drawer: four sections, an engine without numbers says so, no 80% summary line', () => {
  const bot = { id: 'k1', name: 'Lin' };
  const full = ui.drawer({ bot, usage: usage(), running: true, elapsedMs: 42000, steps: [{ kind: 'tool', tool: 'shell', title: 'x' }], engine: 'openai', fallback: null });
  for (const h of ['This reply', 'Tools', 'Context', 'Cost']) assert.match(full, new RegExp(`>${h}<`));
  assert.match(full, /240k of 1M/);
  assert.match(full, /role="meter"/);
  assert.match(full, /aria-valuenow="24"/);
  assert.doesNotMatch(full, /80%/);
  const none = ui.drawer({ bot, usage: null, running: true, elapsedMs: 5000, steps: null, engine: 'codex', fallback: null });
  assert.match(none, /This engine reports its numbers when the reply is done/);
  assert.doesNotMatch(none, /tok\/s|\$/);
  const over = ui.drawer({ bot, usage: usage(), running: true, elapsedMs: 1000, steps: null, engine: 'openai', fallback: 'GPT-5.5' });
  assert.match(over, /Moved to GPT-5.5 for this reply/);
});

test('mounted once, desktop only; data never drawn as HTML', () => {
  const app = src('App.tsx');
  assert.equal(app.match(/<StatusBar /g)?.length, 1);
  assert.match(app, /\{!isPhone && <StatusBar /);
  assert.match(app, /case 'turn_usage':/);
  assert.match(app, /seedTurnUsage\(list\)/);
  const bar = src('components/StatusBar.tsx');
  assert.doesNotMatch(bar, /dangerouslySetInnerHTML|#[0-9a-fA-F]{3,8}\b/);
  assert.match(src('styles/statusBar.css'), /\[data-motion="reduce"\] \.kw-sb-drawer/);
});
