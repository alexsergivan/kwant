// tool-time-one-helper (autonomy/tool-time-one-helper/brief.md, follow-up to tool-calls-borrowed #2295): a tool's
// time reads the same in Details, the tool list and the tools panel ("8.4 s", "1 m 15 s"), never "8.4s" or "75.0 s".
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { formatDuration } from './src/activity';
  export { formatToolDuration } from './src/toolCallsSummary';
  export { toolLog } from './src/panel';
  export { PanelTools } from './src/components/PanelTools';
  export { ToolCallsList } from './src/components/ToolCallsList';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const SAMPLES = [0, 840, 999, 1000, 8400, 9960, 41000, 59600, 75000, 125000, 3599000, 3600000, 7500000];

test('Details uses the one formatter: formatDuration gives formatToolDuration’s text for every size', () => {
  for (const ms of SAMPLES) assert.equal(m.formatDuration(ms), m.formatToolDuration(ms), `${ms} ms`);
  assert.equal(m.formatDuration(8400), '8.4 s');
  assert.equal(m.formatDuration(125000), '2 m 05 s');
  assert.equal(m.formatDuration(NaN), null, 'no time, no text');
  assert.equal(m.formatDuration(-5), null);
});

const call = (duration_ms, status = 'ok') => ({ name: 'mcp__shop__stock', arguments: { sku: 'A1' }, status, duration_ms });
const msg = (calls) => ({ id: 'm1', sender_role: 'kwant', sender_id: 'Fay', text: 'ok', created_at: '2026-12-17T12:00:00Z', tool_calls: JSON.stringify(calls) });
const panel = (calls) => m.renderToStaticMarkup(h(m.PanelTools, {
  kwantId: 'k', botName: 'Fay', model: 'auto', approvalsOff: false, save: async () => undefined,
  onManageServers: noop, onAddServer: noop, refreshKey: 0, log: m.toolLog([msg(calls)]), onJump: noop,
}));

test('the tools panel writes a long call like the tool list ("1 m 15 s", not "75.0 s")', () => {
  const html = panel([call(75000), call(8400), call(840)]);
  for (const t of ['1 m 15 s', '8.4 s', '840 ms']) assert.match(html, new RegExp(`>${t}<`), t);
  assert.doesNotMatch(html, /75\.0 s|0\.8 s/);
  const list = m.renderToStaticMarkup(h(m.ToolCallsList, { raw: [call(75000)] }));
  assert.match(list, /1 m 15 s/, 'the tool list says the same');
});

test('one formatter in the source: no other tool-time text is built in Details or the panel', () => {
  const activity = readFileSync(new URL('../src/activity.ts', import.meta.url), 'utf8');
  const panelSrc = readFileSync(new URL('../src/components/PanelTools.tsx', import.meta.url), 'utf8');
  assert.match(activity, /formatDuration = \(msTotal: number\): string \| null => formatToolDuration\(msTotal\)/);
  assert.match(panelSrc, /formatToolDuration\(ms\)/);
  assert.doesNotMatch(panelSrc, /toFixed\(1\)\} s/);
});
