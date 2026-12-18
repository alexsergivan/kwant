// statusbar-reads-row (Mira's review of #2299): the status bar's resting action cell says the chat header's status
// (attentionStatus via headAttention), so row, header and bar follow one rule. A running turn's live action wins.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const sb = await loadBundled(`export * from './src/statusBar'; export * from './src/statusLine';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { BarCell } from './src/components/StatusBar';
  export const cell = (p) => renderToStaticMarkup(React.createElement(BarCell, p));
`);
const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), 'utf8');

const base = { bot: 'PublishPrep', model: 'Sonnet 5.5', usage: null, elapsedMs: null };
const action = (cells) => cells.find((c) => c.key === 'action');
const bot = { id: 'k1', name: 'PublishPrep', avatar_sprite: 'fox' };

test('a resting bot that waits on the person: the bar says Waiting for you, like its row and header', () => {
  const status = sb.attentionStatus({ rank: 1, needs: { line: 'Asked you a question' } });
  assert.equal(status.kind, 'waiting');
  const a = action(sb.barCells({ ...base, action: null, running: false, status }));
  assert.equal(a.text, 'Waiting for you');
  assert.equal(a.kind, 'waiting');
});

test('a resting bot with nothing waiting: Standing by, muted', () => {
  const a = action(sb.barCells({ ...base, action: null, running: false }));
  assert.equal(a.text, 'Standing by');
  assert.equal(a.kind, 'standing');
});

test('Done and Stuck from the attention row take their own words', () => {
  const done = action(sb.barCells({ ...base, action: null, running: false, status: { kind: 'done', detail: 'Launch plan' } }));
  assert.equal(done.text, 'Done');
  assert.equal(done.kind, 'done');
  const stuck = action(sb.barCells({ ...base, action: null, running: false, status: { kind: 'stuck' } }));
  assert.equal(stuck.text, 'Stuck');
  const review = action(sb.barCells({ ...base, action: null, running: false, status: { kind: 'standing', word: 'To review' } }));
  assert.equal(review.text, 'To review');
  assert.equal(review.kind, 'standing');
});

test('a running turn keeps its live action text, even with an attention row', () => {
  const a = action(sb.barCells({ ...base, action: 'reading fort-collins.csv', running: true, status: { kind: 'waiting' } }));
  assert.equal(a.text, 'Reading fort-collins.csv');
  assert.equal(a.kind, 'working');
  const w = action(sb.barCells({ ...base, action: 'waiting for your answer', running: true }));
  assert.equal(w.kind, 'waiting');
});

test('F1: not running here, the bot works in another chat: the bar says Working, like the header', () => {
  const status = sb.headStatusLine({ working: true, attention: undefined });
  const a = action(sb.barCells({ ...base, action: null, running: false, status }));
  assert.equal(a.text, 'Working');
  assert.equal(a.kind, 'working');
  const html = ui.cell({ cell: a, bot, running: false, waiting: false, usage: null });
  assert.match(html, /data-kind="working"/);
  assert.match(html, /text-working/);
  // An ask still wins over Working (attention first), and nothing at all stays Standing by.
  const asked = sb.headStatusLine({ working: true, attention: { kind: 'waiting' } });
  assert.equal(action(sb.barCells({ ...base, action: null, running: false, status: asked })).text, 'Waiting for you');
  const idle = sb.headStatusLine({ working: false });
  assert.equal(action(sb.barCells({ ...base, action: null, running: false, status: idle })).text, 'Standing by');
});

test('the resting cell draws the kind\'s tone and icon: warn + hand for Waiting for you, muted dot at rest', () => {
  const waiting = action(sb.barCells({ ...base, action: null, running: false, status: { kind: 'waiting' } }));
  const html = ui.cell({ cell: waiting, bot, running: false, waiting: false, usage: null });
  assert.match(html, /text-warn/);
  assert.match(html, /lucide-hand/);
  assert.match(html, /data-kind="waiting"/);
  const idle = action(sb.barCells({ ...base, action: null, running: false }));
  const h2 = ui.cell({ cell: idle, bot, running: false, waiting: false, usage: null });
  assert.match(h2, /text-muted/);
  assert.match(h2, /lucide-circle-dot/);
  assert.doesNotMatch(h2, /text-warn/);
  const stuck = action(sb.barCells({ ...base, action: null, running: false, status: { kind: 'stuck' } }));
  assert.match(ui.cell({ cell: stuck, bot, running: false, waiting: false, usage: null }), /text-bad/);
});

test('App passes the header\'s own value to the bar; StatusBar does not re-derive attention', () => {
  const app = src('App.tsx');
  const bar = app.slice(app.indexOf('<StatusBar '), app.indexOf('/>', app.indexOf('<StatusBar ')));
  assert.match(bar, /status=\{inChat \? headStatusLine\(\{ working: headBotWorking, attention: headAttention \}\) : undefined\}/);
  assert.match(app, /const headBotWorking = useKwantWorking\(/);
  const comp = src('components/StatusBar.tsx');
  assert.doesNotMatch(comp, /attentionStatus|attentionRowInput/);
  assert.doesNotMatch(src('statusBar.ts'), /: 'Standing by'/);
});
