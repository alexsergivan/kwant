// run-details-once (#1810, autonomy/run-details-once/brief.md): a saved reply's Details list every tool call once.
// When the reply has steps, the recorded calls (msg.tool_calls) are not drawn again as a nested "Used N tools" list:
// each step opens to its call's Input and Result, matched by call id, else by tool name in order. One status word
// (the step's) and one duration (the step's). kwant's own server name ("kwnt_tools") never shows. A message with no
// steps keeps its "Used N tools" list.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { SavedActivityList } from './src/components/ActivityList';
  import { ToolCallsList } from './src/components/ToolCallsList';
  export { matchStepCalls } from './src/stepCalls';
  export { readableStepTitle } from './src/toolLabel';
  export const saved = (props) => renderToStaticMarkup(React.createElement(SavedActivityList, { defaultOpen: true, idBase: 'a', ...props }));
  export const list = (raw) => renderToStaticMarkup(React.createElement(ToolCallsList, { raw }));
`);

const at = (sec) => `2026-12-07T21:40:${String(sec).padStart(2, '0')}Z`;
// time-reads-one-way: the drawn text, without a time's screen-reader twin.
const text = (html) => html.replace(/<span class=\"sr-only\">[^<]*<\/span>/g, '').replace(/<[^>]+>/g, '').replace(/&quot;/g, '"').replace(/&amp;/g, '&');
const count = (hay, needle) => hay.split(needle).length - 1;

// The case from #1810: a call that failed, then the same tool again, and it worked. Ids as an API driver sends them.
const steps = [
  { id: 's1', kind: 'tool', tool: 'mcp__github__create_issue', call_id: 'call_A', status: 'failed', title: 'Using create_issue (github)', detail: 'Validation failed: title is required', started_at: at(0), duration_ms: 4300 },
  { id: 's2', kind: 'tool', tool: 'mcp__github__create_issue', call_id: 'call_B', status: 'ok', title: 'Using create_issue (github)', started_at: at(5), duration_ms: 2100 },
  { id: 's3', kind: 'tool', tool: 'mcp__kwnt_tools__memory_search', call_id: 'call_C', status: 'ok', title: 'Using memory_search (kwnt_tools)', started_at: at(8), duration_ms: 300 },
];
const calls = [
  { id: 'call_A', name: 'mcp__github__create_issue', server: 'github', tool: 'create_issue', arguments: { body: 'first try' }, status: 'error', result: 'Validation failed: title is required', duration_ms: 4312 },
  { id: 'call_B', name: 'mcp__github__create_issue', server: 'github', tool: 'create_issue', arguments: { title: 'Bug', body: 'second try' }, status: 'ok', result: 'Created issue #42', duration_ms: 2088 },
  { id: 'call_C', name: 'mcp__kwnt_tools__memory_search', server: 'kwnt_tools', tool: 'memory_search', arguments: { query: 'tradebot' }, status: 'ok', result: 'Found 2 notes', duration_ms: 291 },
];
const activity = { steps, dropped: 0 };

test('steps + tool_calls: every call is drawn once, inside its step; no nested "Used N tools"', () => {
  const html = m.saved({ activity, toolCalls: JSON.stringify(calls) });
  const t = text(html);
  assert.ok(!/Used \d+ tools?/.test(t), 'no second list');
  assert.equal(count(t, 'Created issue #42'), 1, 'the second call’s result once');
  assert.equal(count(t, 'Found 2 notes'), 1, 'the kwant call’s result once');
  assert.equal(count(t, 'second try'), 1, 'its input once');
  assert.equal(count(t, 'first try'), 1);
  // The failed call's error is the step's own detail; the identical result is not drawn a second time.
  assert.equal(count(t, 'Validation failed: title is required'), 1);
  assert.equal((html.match(/<li[^>]*data-step-status/g) ?? []).length, 3, 'three rows, one per call');
});

test('one status word and one duration per call: the step’s ("Retried", 4.3 s), never the call’s ("Failed", 4312 ms)', () => {
  const t = text(m.saved({ activity, toolCalls: calls }));
  assert.ok(t.includes('Retried'), 'the timeline’s word');
  assert.ok(!t.includes('Failed'), 'not the call list’s word');
  assert.ok(!/\bDone\b/.test(t), 'no call-list "Done" either');
  assert.ok(t.includes('4.3 s') && t.includes('2.1 s') && t.includes('300 ms'));
  for (const ms of ['4312 ms', '2088 ms', '291 ms']) assert.ok(!t.includes(ms), `no second clock (${ms})`);
});

test('a step opens to Input and Result, labelled, as text (never HTML)', () => {
  const evil = [{ ...calls[1], result: '<img src=x onerror=alert(1)>' }];
  const html = m.saved({ activity: { steps: [steps[1]], dropped: 0 }, toolCalls: evil });
  assert.ok(html.includes('&lt;img src=x onerror=alert(1)&gt;'));
  assert.ok(!html.includes('<img'));
  const t = text(html);
  assert.ok(t.includes('Input') && t.includes('Result'));
  assert.match(html, /<details[^>]*>\s*<summary/, 'a keyboard-reachable disclosure');
});

test('a retried step opens like its neighbour: labelled Input, then labelled Result; its error drawn once, not red', () => {
  // Mira's #1863 design check: the error used to sit unlabelled above Input on the retried row only.
  const html = m.saved({ activity: { steps: steps.slice(0, 2), dropped: 0 }, toolCalls: calls.slice(0, 2) });
  const row = html.slice(html.indexOf('id="a-steps-s1"'), html.indexOf('id="a-steps-s2"'));
  assert.ok(row.includes('Retried'), 'the retried row');
  const parts = [...row.matchAll(/data-call-part="([a-z]+)"/g)].map((x) => x[1]);
  assert.deepEqual(parts, ['input', 'result'], 'Input, then Result');
  assert.equal(count(text(html), 'Validation failed: title is required'), 1, 'the error once');
  assert.ok(row.slice(row.indexOf('data-call-part="result"')).includes('Validation failed: title is required'), 'the error is the labelled Result');
  assert.ok(!row.includes('text-bad'), 'the bot went on past it: no red box');
  // A failed step nobody went on past keeps its red box, now on the labelled Result; the label stays grey.
  const alone = m.saved({ activity: { steps: [steps[0]], dropped: 0 }, toolCalls: [calls[0]] });
  assert.deepEqual([...alone.matchAll(/data-call-part="([a-z]+)"/g)].map((x) => x[1]), ['input', 'result']);
  assert.match(alone, /data-call-part="result" data-tone="bad"/);
  assert.equal(count(text(alone), 'Validation failed: title is required'), 1);
});

test('no "kwnt_tools" anywhere: not in a step title (old saved ones too), not in the old call list', () => {
  const t = text(m.saved({ activity, toolCalls: calls }));
  assert.ok(!t.includes('kwnt_tools'), t);
  assert.equal(m.readableStepTitle('Using memory_search (kwnt_tools)', 'ok').includes('kwnt_tools'), false);
  assert.equal(m.readableStepTitle('Using team_post (kwnt_tools)', 'ok'), 'Using team post', 'a non-note own tool, saved before the server fix');
  assert.ok(m.readableStepTitle('Using create_issue (github)', 'ok').length > 0);
  const old = text(m.list([calls[2]]));
  assert.ok(!old.includes('kwnt_tools'), old);
  assert.ok(text(m.list([calls[1]])).includes('github'), 'another server still says its name');
});

test('old messages (tool_calls, no steps) keep their "Used N tools" list as before', () => {
  const t = text(m.list(JSON.stringify(calls.slice(0, 2))));
  // tool-calls-borrowed: the header adds the total time and the failed count; a row's time reads "4.3 s", not "4312 ms".
  assert.ok(t.includes('Used 2 tools · 6.4 s · 1 failed'), t);
  assert.ok(t.includes('Failed') && t.includes('Done') && t.includes('4.3 s') && !t.includes('4312 ms'));
});

test('matchStepCalls: by id first (also a gateway call’s step_id), else by tool name in order; leftovers kept', () => {
  const byId = m.matchStepCalls(steps, [calls[2], calls[1], calls[0]]);
  assert.equal(byId.byStep.get('s1').result, calls[0].result, 'completion order does not matter with ids');
  assert.equal(byId.byStep.get('s2').result, calls[1].result);
  assert.equal(byId.byStep.get('s3').result, calls[2].result);
  assert.deepEqual(byId.rest, []);

  // A gateway call: kwant's id differs, the engine's id rides along as step_id.
  const gw = m.matchStepCalls([steps[2]], [{ ...calls[2], id: 'kw-7', step_id: 'call_C' }]);
  assert.equal(gw.byStep.get('s3').id, 'kw-7');

  // No ids (replies saved before the step carried one): same tool, in order.
  const bare = steps.map(({ call_id, ...s }) => s);
  const byName = m.matchStepCalls(bare, calls.map(({ id, ...c }) => c));
  assert.equal(byName.byStep.get('s1').result, calls[0].result);
  assert.equal(byName.byStep.get('s2').result, calls[1].result);
  assert.equal(byName.byStep.get('s3').result, calls[2].result);

  // A call with no step (its step was not kept) is not lost.
  const extra = { id: 'call_Z', name: 'mcp__notion__search', server: 'notion', tool: 'search', status: 'ok', result: 'Nothing' };
  const left = m.matchStepCalls(steps, [...calls, extra]);
  assert.deepEqual(left.rest.map((c) => c.id), ['call_Z']);
  // Non-tool steps never take a call.
  const thought = { id: 't1', kind: 'thinking', status: 'done', title: 'Thought', tool: 'mcp__github__create_issue', started_at: at(1) };
  assert.equal(m.matchStepCalls([thought], [calls[1]]).byStep.size, 0);
});

test('a call with no step still shows once, under the steps, in the old list', () => {
  const extra = { id: 'call_Z', name: 'mcp__notion__search', server: 'notion', tool: 'search', status: 'ok', result: 'Nothing found', duration_ms: 12 };
  const t = text(m.saved({ activity: { steps, dropped: 1 }, toolCalls: [...calls, extra] }));
  assert.equal(count(t, 'Nothing found'), 1);
  assert.ok(t.includes('Used 1 tool'), 'only the leftover');
  assert.equal(count(t, 'Created issue #42'), 1);
});

test('ChatView passes tool_calls to the saved steps and no longer nests ToolCallsList inside them', () => {
  const src = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  const block = /<SavedActivityList[\s\S]*?(\/>|<\/SavedActivityList>)/.exec(src)?.[0] ?? '';
  assert.ok(block, 'SavedActivityList is used');
  assert.ok(!block.includes('<ToolCallsList'), block);
  assert.ok(/toolCalls=\{msg\.tool_calls\}/.test(block), block);
  assert.ok(src.includes('msg.tool_calls && !savedActivity && <ToolCallsList'), 'old messages keep their list');
});
