// new-look-statusbar (C2): the bottom bar's numbers and its drawer.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= {
  getItem: () => null,
  setItem: () => {},
  removeItem: () => {},
};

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
  const cells = sb.barCells({
    bot: 'Lin',
    model: 'Sonnet 5.5',
    action: 'reading fort-collins.csv',
    running: true,
    usage: usage(),
    elapsedMs: 42000,
  });
  assert.deepEqual(keys(cells), ['bot', 'model', 'action', 'tools', 'speed', 'tokens', 'context', 'cost', 'elapsed']);
  const t = Object.fromEntries(cells.map((c) => [c.key, c.text]));
  assert.equal(t.action, 'Reading fort-collins.csv');
  assert.equal(t.tools, '4 calls');
  assert.equal(t.speed, '62.4 tok/s');
  assert.equal(t.tokens, 'in 18.2k · out 1.4k');
  assert.equal(t.context, 'context 24%');
  assert.equal(t.cost, '$0.08');
  assert.equal(t.elapsed, '0:42');
  // Mira M1: values are their own parts (drawn ink), the words around them are not.
  const vals = (k) =>
    cells
      .find((c) => c.key === k)
      .parts.filter((p) => p.value)
      .map((p) => p.text);
  assert.deepEqual(vals('tokens'), ['18.2k', '1.4k']);
  assert.deepEqual(vals('tools'), ['4']);
  assert.deepEqual(vals('context'), ['24%']);
  assert.deepEqual(vals('model'), []);
  // Rigel F3: the button's name starts with the visible text, in the same order.
  const label = sb.barLabel(cells, false);
  assert.ok(label.startsWith(cells.map((c) => c.text).join(', ')), label);
  // Mira M2: tabular figures on number cells only.
  assert.ok(!sb.NUMBER_CELLS.has('model') && !sb.NUMBER_CELLS.has('bot') && sb.NUMBER_CELLS.has('tokens'));
});

test('failover: numbers from the attempt we left never show under the new one (Rigel F1, F2)', () => {
  const claude = sb.attemptKey({
    engine: 'claude',
    model: 'claude-sonnet-5-5',
    picked_by: 'pinned',
  });
  const codex = sb.attemptKey({
    engine: 'codex',
    model: 'gpt-5.5-codex',
    picked_by: 'fallback',
  });
  const u1 = usage();
  let r = sb.tagAttempt(sb.NO_TAG, u1, claude);
  assert.equal(r.usage, u1);
  // turn_runs_on moves the turn; the same numbers are now stale.
  r = sb.tagAttempt(r.tag, u1, codex);
  assert.equal(r.usage, null);
  // and stay hidden at rest, when the bot's last run is still Codex
  assert.equal(sb.tagAttempt(r.tag, u1, codex).usage, null);
  // New numbers from the new attempt show.
  const u2 = usage({ input_tokens: 300 });
  r = sb.tagAttempt(r.tag, u2, codex);
  assert.equal(r.usage, u2);
  // A reload mid-turn: numbers seeded before the run is known adopt the first run that shows up.
  r = sb.tagAttempt(sb.NO_TAG, u1, '');
  assert.equal(r.usage, u1);
  r = sb.tagAttempt(r.tag, u1, claude);
  assert.equal(r.usage, u1);
  assert.equal(r.tag.key, claude);
});

test('Codex and Grok CLI (no turn_usage): model, action and elapsed only, never 0 or a dash', () => {
  const cells = sb.barCells({
    bot: 'Vega',
    model: 'GPT-5.5 Codex',
    action: 'working on it',
    running: true,
    usage: null,
    elapsedMs: 5000,
  });
  assert.deepEqual(keys(cells), ['bot', 'model', 'action', 'elapsed']);
  for (const c of cells) assert.doesNotMatch(c.text, /^(0|—|-)$/);
});

test('resting: live figures (speed, elapsed) go, the last reply stays', () => {
  const cells = sb.barCells({
    bot: 'Lin',
    model: 'Sonnet 5.5',
    action: null,
    running: false,
    usage: usage(),
    elapsedMs: null,
  });
  assert.deepEqual(keys(cells), ['bot', 'model', 'action', 'tools', 'tokens', 'context', 'cost']);
  assert.equal(cells[2].text, 'Standing by');
  assert.match(sb.barLabel(cells, false, true), /, last reply\. Show details$/);
});

test('a catalog cost reads as an estimate; empty numbers leave their cell out', () => {
  const cells = sb.barCells({
    bot: 'Lin',
    model: null,
    action: null,
    running: true,
    usage: usage({
      cost_basis: 'catalog',
      tool_calls: 0,
      context_pct: null,
      context_window: null,
      output_tps: null,
    }),
    elapsedMs: 1000,
  });
  assert.deepEqual(keys(cells), ['bot', 'action', 'tokens', 'cost', 'elapsed']);
  assert.equal(cells.find((c) => c.key === 'cost').text, '≈ $0.08');
  assert.match(cells.find((c) => c.key === 'cost').spoken, /about \$0\.08 at list price/);
  assert.match(sb.barLabel(cells, false), /Show details$/);
});

test('parse: needs a bot and a turn; bad numbers become absent, a cost-less basis is dropped', () => {
  assert.equal(sb.parseLiveUsage({ turn_id: 't' }), null);
  assert.equal(sb.parseLiveUsage(null), null);
  const u = sb.parseLiveUsage({
    kwant_id: 'k',
    turn_id: 't',
    input_tokens: -5,
    cost_basis: 'catalog',
    output_tps: 0,
    context_window: 0,
  });
  assert.equal(u.input_tokens, 0);
  assert.equal(u.cost_usd, null);
  assert.equal(u.cost_basis, null);
  assert.equal(u.output_tps, null);
  assert.equal(u.context_window, null);
});

test('store: events by chat, a reload seeds turns[].live without going back in time', () => {
  sb.resetUsage();
  const v0 = sb.usageVersion();
  sb.noteTurnUsage({
    kwant_id: 'k1',
    turn_id: 't1',
    context_id: 'c1',
    output_tokens: 10,
    elapsed_ms: 9000,
  });
  assert.ok(sb.usageVersion() > v0);
  assert.equal(sb.usageForContext('c1').output_tokens, 10);
  // An older snapshot of the same turn from GET /api/turns doesn't win over the event.
  sb.seedTurnUsage([
    {
      context_id: 'c1',
      live: {
        kwant_id: 'k1',
        turn_id: 't1',
        output_tokens: 4,
        elapsed_ms: 3000,
      },
    },
  ]);
  assert.equal(sb.usageForContext('c1').output_tokens, 10);
  // A turn that loads mid-way: its chat comes from the turn row.
  sb.seedTurnUsage([
    {
      context_id: 'c2',
      live: {
        kwant_id: 'k2',
        turn_id: 't2',
        output_tokens: 7,
        elapsed_ms: 1000,
      },
    },
    { context_id: 'c3' },
  ]);
  assert.equal(sb.usageForContext('c2').output_tokens, 7);
  assert.equal(sb.usageForContext('c3'), null);
  // Failover: the counts restart for the new attempt and the bar follows the newest event.
  sb.noteTurnUsage({
    kwant_id: 'k1',
    turn_id: 't1',
    context_id: 'c1',
    output_tokens: 2,
    elapsed_ms: 12000,
  });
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
  const s = {
    getItem: (k) => store.get(k) ?? null,
    setItem: (k, v) => store.set(k, v),
  };
  assert.equal(sb.readOpen(s), false);
  sb.saveOpen(true, s);
  assert.equal(sb.readOpen(s), true);
  const broken = {
    getItem: () => {
      throw new Error('denied');
    },
    setItem: () => {
      throw new Error('denied');
    },
  };
  assert.equal(sb.readOpen(broken), false);
  assert.doesNotThrow(() => sb.saveOpen(true, broken));
});

test('the update chip says where the update is', () => {
  assert.equal(sb.updateChipText({ kind: 'available', version: '0.11.1' }), 'kwant 0.11.1 is ready');
  assert.equal(
    sb.updateChipText({
      kind: 'downloading',
      version: '0.11.1',
      progress: 0.42,
    }),
    'Downloading kwant 0.11.1 42%',
  );
  assert.equal(
    sb.updateChipText({
      kind: 'downloading',
      version: '0.11.1',
      progress: null,
    }),
    'Downloading kwant 0.11.1',
  );
  assert.equal(sb.updateChipText({ kind: 'error', version: '0.11.1' }), 'kwant 0.11.1 didn’t install');
  const html = ui.chip({
    kind: 'available',
    version: '0.11.1',
    notes: '',
    url: '',
  });
  assert.match(html, /data-update-chip="available"/);
  assert.match(html, /aria-label="kwant 0.11.1 is ready. Open the update"/);
});

test('drawer: four sections, an engine without numbers says so, no 80% summary line', () => {
  const bot = { id: 'k1', name: 'Lin' };
  const full = ui.drawer({
    bot,
    usage: usage(),
    running: true,
    elapsedMs: 42000,
    steps: [{ kind: 'tool', tool: 'shell', title: 'x' }],
    engine: 'openai',
    fallback: null,
  });
  for (const h of ['This reply', 'Tools', 'Context', 'Cost']) assert.match(full, new RegExp(`>${h}<`));
  assert.match(full, /240k of 1M/);
  assert.match(full, /role="meter"/);
  assert.match(full, /aria-valuenow="24"/);
  assert.doesNotMatch(full, /80%/);
  const none = ui.drawer({
    bot,
    usage: null,
    running: true,
    elapsedMs: 5000,
    steps: null,
    engine: 'codex',
    fallback: null,
  });
  // Mira S2: Codex never sends numbers, so the drawer doesn't promise them.
  assert.match(none, /Codex shares its numbers only when the reply is done\. You’ll find them under the reply\./);
  assert.match(none, /Codex doesn’t report its context\./);
  assert.match(none, /Codex doesn’t list its tools here\./);
  assert.doesNotMatch(none, /No tools used yet|tok\/s|\$/);
  const api = ui.drawer({
    bot,
    usage: null,
    running: true,
    elapsedMs: 5000,
    steps: null,
    engine: 'openai',
    fallback: null,
  });
  assert.match(api, /Numbers show as soon as the engine sends them/);
  const over = ui.drawer({
    bot,
    usage: usage(),
    running: true,
    elapsedMs: 1000,
    steps: null,
    engine: 'openai',
    fallback: 'GPT-5.5',
  });
  assert.match(over, /Moved to GPT-5.5 for this reply\. Tokens and cost count from the move\./);
  // Mira M3: the fill scales (transform), it doesn't animate width.
  assert.match(full, /--p:0\.24/);
  assert.doesNotMatch(src('styles/statusBar.css'), /transition: width/);
  assert.match(src('styles/statusBar.css'), /transition: transform 200ms/);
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

test('F4: a later turn that sent no numbers keeps the earlier turn’s numbers away, also at rest', () => {
  const claude = sb.attemptKey({ engine: 'claude', model: 'claude-sonnet-5-5', picked_by: 'pinned' });
  const codex = sb.attemptKey({ engine: 'codex', model: 'gpt-5.5-codex', picked_by: 'pinned' });
  const u1 = usage({ turn_id: 't1' });
  // Claude turn t1 runs and sends numbers, then rests.
  let r = sb.tagAttempt(sb.NO_TAG, u1, claude, 't1', 'c1');
  assert.equal(r.usage, u1);
  r = sb.tagAttempt(r.tag, u1, claude, null, 'c1');
  assert.equal(r.usage, u1);
  // Codex turn t2 runs (sends none): nothing shows.
  r = sb.tagAttempt(r.tag, u1, codex, 't2', 'c1');
  assert.equal(r.usage, null);
  // At rest after it: still nothing (this was the bug).
  r = sb.tagAttempt(r.tag, u1, codex, null, 'c1');
  assert.equal(r.usage, null);
  // Opening another chat starts over: its resting numbers show.
  const u3 = usage({ turn_id: 't9', context_id: 'c2' });
  assert.equal(sb.tagAttempt(r.tag, u3, claude, null, 'c2').usage, u3);
});

// Rigel F5: the chat's tag starts over when you leave and come back, so the store itself must drop numbers
// from a turn or attempt that has been replaced, for every chat, open or not.
const raw = (over = {}) => ({ kwant_id: 'k1', turn_id: 't1', context_id: 'c1', model_name: 'Sonnet 5.5', input_tokens: 182000, output_tokens: 1400, cost_usd: 0.084, elapsed_ms: 1000, ...over });
const onTurn = (turn, ctx = 'c1') => ({ kwant_id: 'k1', turn_id: turn, context_id: ctx });
const runsOn = (turn, engine, model, picked_by = 'pinned') => ({ ...onTurn(turn), engine, model, picked_by });

test('F5: numbers, then a no-numbers turn, then switching away and back shows none', () => {
  sb.resetUsage();
  sb.noteTurnStartedUsage(onTurn('t1'));
  sb.noteRunsOnUsage(runsOn('t1', 'claude', 'claude-sonnet-5-5'));
  sb.noteTurnUsage(raw());
  assert.equal(sb.usageForContext('c1')?.turn_id, 't1');
  sb.noteTurnStartedUsage(onTurn('t2'));
  sb.noteRunsOnUsage(runsOn('t2', 'codex', 'gpt-5.5-codex'));
  // Back in the chat with a fresh tag: the store has nothing for it.
  assert.equal(sb.usageForContext('c1'), null);
  assert.equal(sb.tagAttempt(sb.NO_TAG, sb.usageForContext('c1'), 'codex|gpt-5.5-codex|pinned', null, 'c1').usage, null);
  // A late event from t1 doesn't bring it back.
  sb.noteTurnUsage(raw());
  assert.equal(sb.usageForContext('c1'), null);
  // t2 sending its own numbers does show.
  sb.noteTurnUsage(raw({ turn_id: 't2', input_tokens: 90000 }));
  assert.equal(sb.usageForContext('c1')?.input_tokens, 90000);
});

test('F5: numbers, failover to Codex, switching away and back mid-turn shows none', () => {
  sb.resetUsage();
  sb.noteTurnStartedUsage(onTurn('t1'));
  sb.noteRunsOnUsage(runsOn('t1', 'claude', 'claude-sonnet-5-5'));
  sb.noteTurnUsage(raw());
  sb.noteRunsOnUsage(runsOn('t1', 'codex', 'gpt-5.5-codex', 'fallback'));
  assert.equal(sb.usageForContext('c1'), null);
  // A repeat of the same run (no move) keeps numbers that arrived under it.
  sb.noteTurnUsage(raw({ input_tokens: 5000 }));
  sb.noteRunsOnUsage(runsOn('t1', 'codex', 'gpt-5.5-codex', 'fallback'));
  assert.equal(sb.usageForContext('c1')?.input_tokens, 5000);
  // Other chats are untouched.
  sb.noteTurnUsage(raw({ context_id: 'c2', turn_id: 'x1' }));
  sb.noteTurnStartedUsage(onTurn('t3'));
  assert.equal(sb.usageForContext('c2')?.turn_id, 'x1');
  sb.resetUsage();
});

test('F6: a turn found by the re-read (its start missed) keeps taking its live numbers', () => {
  sb.resetUsage();
  sb.noteTurnStartedUsage(onTurn('t1'));
  sb.noteTurnUsage(raw());
  sb.seedTurnUsage([{ live: raw({ turn_id: 't2', output_tokens: 500, cost_usd: 0.05, elapsed_ms: 2000 }), context_id: 'c1' }]);
  assert.equal(sb.usageForContext('c1')?.output_tokens, 500);
  sb.noteTurnUsage(raw({ turn_id: 't2', output_tokens: 2000, cost_usd: 0.09, elapsed_ms: 3000 }));
  assert.equal(sb.usageForContext('c1')?.output_tokens, 2000);
  // t1 is replaced now: a late t1 event stays out.
  sb.noteTurnUsage(raw({ turn_id: 't1', output_tokens: 1 }));
  assert.equal(sb.usageForContext('c1')?.output_tokens, 2000);
  sb.resetUsage();
});

test('F6: a live turn_usage whose turn_started was missed (no re-read) still shows, and replaces the older turn', () => {
  sb.resetUsage();
  sb.noteTurnStartedUsage(onTurn('t1'));
  sb.noteTurnUsage(raw());
  sb.noteTurnUsage(raw({ turn_id: 't2', output_tokens: 700 }));
  assert.equal(sb.usageForContext('c1')?.output_tokens, 700);
  sb.noteTurnUsage(raw({ turn_id: 't1', output_tokens: 1 }));
  assert.equal(sb.usageForContext('c1')?.turn_id, 't2');
  sb.resetUsage();
});

// ---- statusbar-picked-model: at rest the bar names the AI the bot is set to, not the one it used last time (Oleks, Dec 15) ----

// The whole bar asks whether it is in the Mac app; here it is a plain browser.
globalThis.window ??= { addEventListener: () => {}, removeEventListener: () => {} };
const bar = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { StatusBar } from './src/components/StatusBar';
  export { turnRunsOn, turnStarted, turnEnded, forgetLastRuns } from './src/kwantActivity';
  export { noteRunsOnUsage, noteTurnStartedUsage, noteTurnUsage, resetUsage } from './src/statusBar';
  export { setCatalogRows, engineRows } from './src/modelPick';
  export const html = (p) => renderToStaticMarkup(React.createElement(StatusBar, { contextId: 'c1', turn: null, action: null, steps: null, profiles: [], ...p }));
`);
/** The closed line's words, cell by cell ("Backtester, Claude Opus (latest), Standing by"). */
const line = (p) => bar.html(p).match(/<button[^>]*kw-sb-line[\s\S]*?<\/button>/)[0].replace(/<[^>]+>/g, '');
const ENGINES = [
  { id: 'claude', name: 'Claude Code CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }, { id: 'haiku', label: 'Claude Haiku (latest)', default: false }] },
  { id: 'grok', name: 'Grok CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'grok-4.7-build-fast', label: 'grok-4.7-build-fast', default: true }] },
  { id: 'codex', name: 'Codex CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'gpt-5.5', label: 'GPT-5.5', default: true }] },
];
const ranGrok = { engine: 'grok', family: 'grok', model: 'grok-4.7-build-fast', model_label: 'grok-4.7-build-fast', picked_by: 'pinned' };
const ranHaiku = { engine: 'claude', family: 'claude', model: 'haiku', model_label: 'Claude Haiku (latest)', picked_by: 'laya' };
const switched = { id: 'sw1', name: 'Backtester', preferred_model: 'claude/opus', last_ran_on: ranGrok };

test('picked model: a bot switched from Grok to Claude says Claude at rest, in the chip’s words', () => {
  const t = line({ bot: switched, engines: ENGINES });
  assert.match(t, /Backtester, Claude Opus \(latest\), Standing by/);
  assert.doesNotMatch(t, /grok/i);
});

test('picked model: a turn that just started, before turn_runs_on, names the choice and never the old run', () => {
  const turn = { turn_id: 'sw-t1' };
  const t = line({ bot: switched, engines: ENGINES, turn, action: 'thinking' });
  assert.match(t, /Claude Opus \(latest\), Thinking/);
  assert.doesNotMatch(t, /grok/i);
  const auto = line({ bot: { ...switched, id: 'sw2', preferred_model: 'auto' }, engines: ENGINES, turn, action: 'thinking' });
  assert.match(auto, /Backtester, Auto, Thinking/);
});

test('picked model: Auto at rest says Auto, and names the last reply’s model as the last reply’s', () => {
  const bot = { id: 'sw3', name: 'Fay', preferred_model: 'auto', last_ran_on: ranHaiku };
  assert.match(line({ bot, engines: ENGINES }), /Fay, Auto · last reply: Claude Haiku, Standing by/);
  assert.match(line({ bot: { ...bot, last_ran_on: null }, engines: ENGINES }), /Fay, Auto, Standing by/);
});

test('picked model: a running turn still names what it really runs on, a move to another AI included', () => {
  const turn = { turn_id: 'sw-t4' };
  const bot = { ...switched, id: 'sw4' };
  bar.turnStarted('sw4', 'sw-t4');
  bar.turnRunsOn('sw4', { engine: 'claude', family: 'claude', model: 'opus', model_label: 'Claude Opus (latest)', picked_by: 'pinned' });
  assert.match(line({ bot, engines: ENGINES, turn, action: 'thinking' }), /Claude · Opus, Thinking/);
  bar.turnRunsOn('sw4', { engine: 'codex', family: 'codex', model: 'gpt-5.5', model_label: 'GPT-5.5', picked_by: 'fallback' });
  assert.match(line({ bot, engines: ENGINES, turn, action: 'thinking' }), /Codex · GPT-5\.5, Thinking/);
  // Done: the choice again, not where that one reply moved to.
  bar.turnEnded('sw4', 'sw-t4');
  const rest = line({ bot, engines: ENGINES });
  assert.match(rest, /Claude Opus \(latest\), Standing by/);
  assert.doesNotMatch(rest, /Codex/);
});

/** A chat whose last reply ran on `run` and left numbers. */
const replied = (bot, run, over = {}) => {
  bar.resetUsage();
  const on = { kwant_id: bot.id, turn_id: 'pm-t', context_id: 'c1' };
  bar.noteTurnStartedUsage(on);
  bar.noteRunsOnUsage({ ...on, ...run });
  bar.noteTurnUsage({ ...on, model: run.model, model_name: run.model_label, input_tokens: 18200, fresh_input_tokens: 2000, cache_read_tokens: 16200, cache_write_tokens: 0, output_tokens: 1400, model_calls: 3, tool_calls: 4, context_tokens: 240000, context_window: 1000000, context_pct: 24, cost_usd: 0.08, cost_basis: 'provider', output_tps: 62.4, elapsed_ms: 42000, ...over });
  return { ...bot, last_ran_on: run };
};
/** The open bar's drawer, as words. */
const openDrawer = (p) => {
  const was = globalThis.localStorage;
  globalThis.localStorage = { getItem: () => '1', setItem: () => {}, removeItem: () => {} };
  try {
    const html = bar.html(p);
    assert.match(html, /Last reply/, 'the drawer is open');
    return html.slice(html.indexOf('Last reply')).replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ');
  } finally {
    globalThis.localStorage = was;
  }
};

test('picked model: after a switch the old AI’s numbers leave the line and stay under Last reply', () => {
  const bot = replied({ id: 'sw5', name: 'Backtester', preferred_model: 'grok/grok-4.7-build-fast' }, ranGrok);
  assert.match(line({ bot, engines: ENGINES }), /in 18\.2k · out 1\.4k/, 'same AI: its numbers stay');
  const now = { ...bot, preferred_model: 'claude/opus' };
  const t = line({ bot: now, engines: ENGINES });
  assert.match(t, /Backtester, Claude Opus \(latest\), Standing by/);
  assert.doesNotMatch(t, /18\.2k|24%|\$0\.08|grok/i);
  const d = openDrawer({ bot: now, engines: ENGINES });
  assert.match(d, /Ran on Grok · grok-4\.7-build-fast/);
  assert.match(d, /18\.2k/);
  assert.match(d, /context 24% \(240k of 1M\)/);
  assert.match(d, /Tools show here while a reply runs\./);
  assert.match(d, /Shows once the engine reports its numbers\./);
  bar.resetUsage();
});

test('picked model: after a switch from a silent AI, Tools and Context do not speak for it', () => {
  bar.resetUsage();
  const d = openDrawer({ bot: { ...switched, id: 'sw6' }, engines: ENGINES });
  assert.match(d, /Ran on Grok · grok-4\.7-build-fast/);
  assert.doesNotMatch(d, /Grok doesn’t/);
  const still = openDrawer({ bot: { ...switched, id: 'sw7', preferred_model: 'grok/grok-4.7-build-fast' }, engines: ENGINES });
  assert.match(still, /Grok doesn’t list its tools here/, 'not switched: it still explains the gap');
  assert.doesNotMatch(still, /Ran on/);
});

test('picked model: an alias and its full id are one model, so the numbers stay', () => {
  const run = { engine: 'anthropic', family: 'claude', model: 'claude-opus-5-5', model_label: 'Claude Opus 5.5', picked_by: 'pinned' };
  const bot = replied({ id: 'sw8', name: 'Fay', preferred_model: 'claude/opus' }, run);
  assert.match(line({ bot, engines: ENGINES }), /18\.2k/);
  assert.doesNotMatch(line({ bot: { ...bot, preferred_model: 'claude/haiku' }, engines: ENGINES }), /18\.2k/);
  bar.resetUsage();
});

test('picked model: once the picker has read the catalog, the bar takes the chip’s new words', () => {
  bar.setCatalogRows('s-cat', [{ ...bar.engineRows(ENGINES, [])[0], name: 'Claude Opus 5.5' }]);
  const bot = { ...switched, id: 'sw9' };
  assert.match(line({ bot, engines: ENGINES, spaceId: 's-cat' }), /Backtester, Claude Opus 5\.5, Standing by/);
  assert.match(line({ bot, engines: ENGINES, spaceId: 's-other' }), /Claude Opus \(latest\)/, 'another space keeps its own list');
  assert.match(src('components/ChatView.tsx'), /chipLabelOf\(chipBot, catalogRows, fallbackRows\)/, 'one helper writes both');
});
