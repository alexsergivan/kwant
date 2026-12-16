// call-rows-open-more-detail: moreDetail.ts promises that tool calls start open when Settings › Appearance › "Show more
// detail" is on. A saved reply's steps with a recorded call (#1810) keep that promise, not only the list around them.
// A row closed by hand stays closed, the rows open without moving focus or scrolling, and off changes nothing.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
let scrolls = 0;
dom.window.Element.prototype.scrollIntoView = () => void scrolls++;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { SavedActivityList } from './src/components/ActivityList';
  export { readAppearance, saveAppearance } from './src/appearance';
`);

const at = (sec) => `2026-12-15T10:00:0${sec}Z`;
const steps = [
  { id: 's1', kind: 'tool', tool: 'mcp__github__create_issue', call_id: 'call_A', status: 'ok', title: 'Using create_issue (github)', started_at: at(0), duration_ms: 900 },
  { id: 's2', kind: 'tool', tool: 'mcp__kwnt_tools__memory_search', call_id: 'call_B', status: 'ok', title: 'Using memory_search (kwnt_tools)', started_at: at(2), duration_ms: 300 },
  // No recorded call behind this one: its own output only.
  { id: 's3', kind: 'tool', tool: 'Grep', status: 'ok', title: 'Searching the code', detail: '3 matches', started_at: at(4), duration_ms: 200 },
];
const calls = [
  { id: 'call_A', name: 'mcp__github__create_issue', server: 'github', tool: 'create_issue', arguments: { title: 'Bug' }, status: 'ok', result: 'Created issue #42', duration_ms: 880 },
  { id: 'call_B', name: 'mcp__kwnt_tools__memory_search', server: 'kwnt_tools', tool: 'memory_search', arguments: { query: 'release' }, status: 'ok', result: 'Found 2 notes', duration_ms: 291 },
];

const setMoreDetail = (on) => m.flushSync(() => m.saveAppearance({ ...m.readAppearance(), moreDetail: on }));
const settle = () => new Promise((r) => setTimeout(r, 20));

async function withReply(on, run, first = {}) {
  localStorage.clear();
  setMoreDetail(on);
  scrolls = 0;
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = m.createRoot(el);
  // A fresh activity object each time, as a re-rendered message gives it.
  const draw = async (props = {}) => {
    m.flushSync(() => root.render(m.React.createElement(m.SavedActivityList, { activity: { steps: steps.map((s) => ({ ...s })), dropped: 0 }, idBase: 'a', defaultOpen: true, toolCalls: JSON.stringify(calls), ...props })));
    await settle();
  };
  const row = (id) => document.getElementById(`a-steps-${id}`).querySelector('details');
  const list = () => el.querySelector('button[aria-expanded]');
  try {
    await draw(first);
    await run({ row, draw, list });
  } finally {
    root.unmount();
    el.remove();
  }
}

test('Show more detail off: every step starts folded', () =>
  withReply(false, ({ row }) => {
    for (const id of ['s1', 's2', 's3']) assert.equal(row(id).open, false, id);
  }));

test('Show more detail on: every step with a recorded call starts open on its Input and Result, without moving focus or scrolling', () =>
  withReply(true, ({ row }) => {
    for (const [id, result] of [['s1', 'Created issue #42'], ['s2', 'Found 2 notes']]) {
      assert.equal(row(id).open, true, id);
      assert.ok(row(id).querySelector('[data-call-part="input"]'), `${id}: Input`);
      assert.ok(row(id).querySelector('[data-call-part="result"]').textContent.includes(result), `${id}: Result`);
    }
    assert.equal(document.activeElement, document.body, 'focus stays where it was');
    assert.equal(scrolls, 0, 'nothing scrolls');
  }));

test('Show more detail on: a step with no recorded call stays folded', () =>
  withReply(true, ({ row }) => {
    assert.equal(row('s1').open, true, 'its neighbour with a call is open');
    assert.equal(row('s3').open, false);
  }));

test('a row closed by hand stays closed when the reply is drawn again', () =>
  withReply(true, async ({ row, draw }) => {
    assert.equal(row('s1').open, true);
    row('s1').querySelector('summary').click();
    assert.equal(row('s1').open, false, 'the tap closes it');
    await draw({ who: 'Quant' });
    assert.equal(row('s1').open, false, 'still closed');
    assert.equal(row('s2').open, true, 'the other row is untouched');
  }));

test('switching the setting leaves the rows on screen as they are; the next time the steps open they follow it', () =>
  withReply(false, async ({ row, list }) => {
    row('s2').querySelector('summary').click();
    setMoreDetail(true);
    await settle();
    assert.equal(row('s1').open, false, 'not opened under the reader');
    assert.equal(row('s2').open, true, 'opened by hand, still open');
    list().click();
    await settle();
    list().click();
    await settle();
    assert.equal(row('s1').open, true, 'a fresh list follows the setting');
    setMoreDetail(false);
    await settle();
    assert.equal(row('s1').open, true, 'not closed under the reader');
  }));

test('the line under the reply still opens its step after that row was closed by hand', () =>
  withReply(true, async ({ row, draw }) => {
    assert.equal(row('s1').open, true);
    row('s1').querySelector('summary').click();
    assert.equal(row('s1').open, false);
    await draw({ openRequest: 1, focusStep: 's1' });
    assert.equal(row('s1').open, true, 'asked for, so open');
    assert.equal(document.activeElement?.id, 'a-steps-s1');
    row('s1').querySelector('summary').click();
    await draw({ openRequest: 1, focusStep: 's1' });
    assert.equal(row('s1').open, false, 'a re-render of the same ask does not reopen it');
  }));
