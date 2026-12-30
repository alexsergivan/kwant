// A call whose arguments are as a whole one deeply nested text (mcp.ts formatArgs): printing it again ran the page out of
// stack and took it down, so nobody could press Deny. It is shown as it came; so is one that would be mostly blanks.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
after(() => dom.window.close());

const m = await loadBundled(`
  export { ModernApprovalCard } from './src/components/ModernApprovalCard';
  export { SavedActivityList } from './src/components/ActivityList';
  export { ToolCallsList } from './src/components/ToolCallsList';
  export { formatArgs } from './src/mcp';
  export { toolArgLine } from './src/panel';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
/** Draws it, hands the page to `look`, and takes it down again. */
const draw = (type, props, look) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(m.createElement(type, props)));
  look(host);
  m.flushSync(() => root.unmount());
  host.remove();
};
const button = (host, name) => [...host.querySelectorAll('button')].find((b) => b.textContent === name);

const nested = (n) => '['.repeat(n) + ']'.repeat(n);
const objects = (n) => '{"a":'.repeat(n) + '1' + '}'.repeat(n);
const DEEP = [nested(128), objects(128), nested(2000), objects(2000), nested(200_000)];
const mcp = (server, tool, args, more = {}) => ({ id: 'ap1', tool_name: `mcp__${server}__${tool}`, details: { source: 'mcp', server, tool, kwant_name: 'Orders', arguments: args, ...more } });
/** What the page shows for it: printed again up to 128 levels, as it came beyond. */
const shown = (args) => (args.startsWith('['.repeat(129)) || args.startsWith('{"a":'.repeat(129)) ? args : JSON.stringify(JSON.parse(args), null, 2));

test('a call that is one deeply nested text still gets both cards, and Deny works', () => {
  for (const args of DEEP) {
    for (const a of [mcp('files', 'read_file', args), mcp('composio', 'COMPOSIO_PROXY_EXECUTE', args, { asks_every_time: 'unclear' }), { id: 'ap1', tool_name: 'WebFetch', details: { source: 'claude_builtin', tool: 'WebFetch', arguments: JSON.parse(args) } }]) {
      for (const [approval, deny] of [[a, 'Deny'], [{ ...a, waiting: true, expires_at: '2026-12-31T08:00:00Z' }, 'Skip']]) {
        const got = [];
        draw(m.ModernApprovalCard, { approval, phone: false, onResolve: (id, d) => got.push(d) }, (host) => {
          if (deny === 'Deny' && a.details.source === 'mcp') assert.ok(host.textContent.includes(shown(args)), 'the call is there');
          button(host, deny).click();
        });
        assert.deepEqual(got, ['deny']);
      }
    }
  }
});

test('a deeply nested call is listed in the activity list, the tool list and the bot’s tool log', () => {
  for (const args of DEEP) {
    const call = { id: 'c1', name: 'mcp__files__read_file', server: 'files', tool: 'read_file', arguments: args, status: 'ok', result: 'done' };
    draw(m.ToolCallsList, { raw: [call] }, (host) => assert.ok(host.textContent.includes(shown(args))));
    const step = { id: 's1', kind: 'tool', tool: call.name, call_id: 'c1', status: 'ok', title: 'Using read_file (files)', started_at: '2026-12-30T01:00:00Z', duration_ms: 300 };
    draw(m.SavedActivityList, { activity: { steps: [step], dropped: 0 }, toolCalls: [call], defaultOpen: true, idBase: 'a' }, (host) => assert.ok(host.textContent.includes(shown(args))));
    assert.equal(m.toolArgLine(args).length, 60);
    assert.ok(m.toolArgLine(JSON.parse(args)).length <= 60);
  }
});

test('nested too deeply or mostly blanks: printed as it came; anything else as before', () => {
  for (const n of [1, 5, 128]) {
    const deep = `${'['.repeat(n)}1${']'.repeat(n)}`;
    assert.equal(m.formatArgs(deep), JSON.stringify(JSON.parse(deep), null, 2), `${n} levels`);
  }
  for (const n of [129, 2000, 200_000]) assert.equal(m.formatArgs(nested(n)), nested(n), `${n} levels`);
  // 100 levels around 20,000 numbers: a short text that would print as 4 million blanks
  const wide = `${'['.repeat(100)}${Array(20_000).fill(1)}${']'.repeat(100)}`;
  assert.equal(m.formatArgs(wide), wide);
  assert.equal(m.formatArgs(JSON.parse(wide)), wide, 'a list, not a text: on one line');
  // Whether an engine still prints a list nested this deeply is its own affair (Node 26 does, 24 throws): never an error
  const tooDeep = 'Nested too deeply to show.';
  assert.ok([nested(200_000), tooDeep].includes(m.formatArgs(JSON.parse(nested(200_000)))));
  // A list that holds itself: every engine throws
  const endless = [];
  endless.push(endless);
  assert.equal(m.formatArgs(endless), tooDeep);
  const rows = Array.from({ length: 5000 }, (_, i) => ({ id: i, name: `n${i}`, tags: ['a', 'b'] }));
  assert.equal(m.formatArgs({ rows }), JSON.stringify({ rows }, null, 2), 'a long, normal list');
});
