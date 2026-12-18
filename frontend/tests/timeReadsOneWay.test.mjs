// time-reads-one-way (autonomy/time-reads-one-way/brief.md, Mira's #2334 notes N1 + N3): a finished turn's
// "Worked …" reads like the tool times ("Worked 1 m 25 s · 3 steps", not "Worked 1:25"), and every finished time
// has one spoken form ("1 minute 25 seconds") drawn the same way: visible text aria-hidden + an sr-only twin.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { activitySummary, activitySummaryParts } from './src/activity';
  export { formatToolDuration, spokenToolDuration } from './src/toolCallsSummary';
  export { toolLog } from './src/panel';
  export { PanelTools } from './src/components/PanelTools';
  export { ToolCallsList } from './src/components/ToolCallsList';
  export { SavedActivityList } from './src/components/ActivityList';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};

test('spokenToolDuration says each size in words, singular for 1, with the drawn rounding', () => {
  const cases = [
    [0, '0 milliseconds'], [1, '1 millisecond'], [840, '840 milliseconds'], [999.4, '999 milliseconds'],
    [1000, '1 second'], [1040, '1 second'], [8400, '8.4 seconds'], [9960, '10 seconds'], [41000, '41 seconds'],
    [59600, '1 minute'], [61000, '1 minute 1 second'], [75000, '1 minute 15 seconds'], [125000, '2 minutes 5 seconds'],
    [3600000, '1 hour'], [3660000, '1 hour 1 minute'], [7500000, '2 hours 5 minutes'],
  ];
  for (const [ms, said] of cases) assert.equal(m.spokenToolDuration(ms), said, `${ms} ms (drawn ${m.formatToolDuration(ms)})`);
  for (const bad of [NaN, -1, Infinity, null, undefined, '5']) assert.equal(m.spokenToolDuration(bad), null, String(bad));
});

const at = (s) => new Date(Date.UTC(2026, 11, 17, 12, 0, s)).toISOString();
const step = (id, s0, s1) => ({ id, kind: 'tool', status: 'ok', title: `Step ${id}`, tool: 'mcp__x__y', started_at: at(s0), ended_at: at(s1), duration_ms: (s1 - s0) * 1000 });
const activity = { steps: [step('s1', 0, 8.4), step('s2', 9, 9.84), step('s3', 10, 85)], dropped: 0 };

test('the Worked pill reads like the tool times; the step count and other parts are unchanged', () => {
  assert.equal(m.activitySummary(activity), 'Worked 1 m 25 s · 3 steps');
  assert.deepEqual(m.activitySummaryParts(activity), [{ text: 'Worked 1 m 25 s', said: 'Worked 1 minute 25 seconds' }, { text: '3 steps' }]);
  assert.equal(m.activitySummary({ steps: [step('a', 0, 41)], dropped: 0 }), 'Worked 41 s · 1 step');
  assert.equal(m.activitySummary({ steps: [step('a', 0, 0.5)], dropped: 0 }), '1 step', 'under a second: no time, as before');
});

const sr = (said) => `<span class="sr-only">${said}</span>`;
const shown = (t) => `<span aria-hidden="true">${t}</span>`;

test('rendered: the pill, a step row, the tool list header and a row, and the panel each carry the spoken twin', () => {
  const calls = [
    { id: 'a', name: 'mcp__github__search_code', arguments: { q: 'x' }, result: 'ok', status: 'ok', duration_ms: 8400 },
    { id: 'c', name: 'mcp__sheets__update_range', arguments: { r: 'A2' }, result: 'ok', status: 'ok', duration_ms: 75000 },
  ];
  const details = m.renderToStaticMarkup(h(m.SavedActivityList, { activity, idBase: 'r', defaultOpen: true, who: 'Fay' }));
  assert.ok(details.includes(shown('Worked 1 m 25 s') + sr('Worked 1 minute 25 seconds')), 'pill');
  assert.ok(details.includes(shown('8.4 s') + sr('8.4 seconds')), 'step row');
  assert.ok(details.includes(shown('840 ms') + sr('840 milliseconds')), 'step row under a second');
  assert.doesNotMatch(details, /Worked \d+:\d\d/, 'no clock on a finished turn');

  const list = m.renderToStaticMarkup(h(m.ToolCallsList, { raw: calls }));
  assert.ok(list.includes(shown('1 m 23 s') + sr('1 minute 23 seconds')), 'list header (sum)');
  assert.ok(list.includes(shown('1 m 15 s') + sr('1 minute 15 seconds')), 'list row');

  const msg = { id: 'm1', sender_role: 'kwant', sender_id: 'Fay', text: 'ok', created_at: '2026-12-17T12:00:00Z', tool_calls: JSON.stringify(calls) };
  const panel = m.renderToStaticMarkup(h(m.PanelTools, {
    kwantId: 'k', botName: 'Fay', model: 'auto', approvalsOff: false, save: async () => undefined,
    onManageServers: noop, onAddServer: noop, refreshKey: 0, log: m.toolLog([msg]), onJump: noop,
  }));
  assert.ok(panel.includes(shown('1 m 15 s') + sr('1 minute 15 seconds')), 'panel row');
  // No bare "1 m 15 s" a screen reader could reach: every drawn time sits inside aria-hidden.
  for (const html of [details, list, panel]) assert.doesNotMatch(html.replace(/<span aria-hidden="true">[^<]*<\/span>/g, ''), /\b\d+(\.\d)? (ms|s|m)\b/);
});

// Rigel's F1 / P8 (#2344 tool-call-wall-span): calls that ran side by side (0-3 s and 1-4 s) cover 4 s of wall
// time. The header must draw and say that span, not the 6 s sum; a rebase that kept `total` passed every other test.
test('rendered: overlapping calls draw and say the wall span (4.0 s / 4 seconds), not the 6.0 s sum', () => {
  const t0 = Date.UTC(2026, 11, 17, 12, 0, 0);
  const calls = [
    { id: 'a', name: 'mcp__g__s', arguments: {}, result: 'ok', status: 'ok', duration_ms: 3000, started_at: t0 },
    { id: 'b', name: 'mcp__g__t', arguments: {}, result: 'ok', status: 'ok', duration_ms: 3000, started_at: t0 + 1000 },
  ];
  // The folded header: from its marker to the end of its summary line.
  const header = (html) => { const i = html.indexOf('data-tool-calls-summary'); return i < 0 ? null : html.slice(i, html.indexOf('</summary>', i)); };
  const head = header(m.renderToStaticMarkup(h(m.ToolCallsList, { raw: calls })));
  assert.ok(head, 'the header renders');
  assert.ok(head.includes('<span aria-hidden="true">4.0 s</span><span class="sr-only">4 seconds</span>'), head);
  assert.ok(!head.includes('6.0 s') && !head.includes('6 seconds'), head);
  // Without starts (older records) the header stays the sum, drawn and said the same way.
  const old = calls.map(({ started_at, ...c }) => c);
  const oldHead = header(m.renderToStaticMarkup(h(m.ToolCallsList, { raw: old })));
  assert.ok(oldHead.includes('<span aria-hidden="true">6.0 s</span><span class="sr-only">6 seconds</span>'), oldHead);
});
