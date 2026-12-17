// tool-calls-borrowed (autonomy/tool-calls-borrowed/brief.md, behaviour borrowed from affectUI's Tool Call Card, no
// code taken): the folded "Used N tools" line adds the known total time and "· N failed" / "· N denied"; each call's
// time reads "840 ms", "1.2 s", "1 m 15 s", "2 h 05 m"; Input and Result each get a quiet copy button.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * from './src/toolCallsSummary';
  export { ToolCallsList, COPIED_MS } from './src/components/ToolCallsList';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
const tick = () => new Promise((r) => setTimeout(r, 0));
const act = async (fn) => { m.flushSync(fn); await tick(); await tick(); };
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const summary = (host) => host.querySelector('details[data-tool-calls] > summary');

test('formatToolDuration: ms, tenths of a second, seconds, minutes and hours', () => {
  const f = m.formatToolDuration;
  assert.equal(f(0), '0 ms');
  assert.equal(f(840), '840 ms');
  assert.equal(f(999.4), '999 ms');
  assert.equal(f(1000), '1.0 s');
  assert.equal(f(1234), '1.2 s');
  assert.equal(f(9940), '9.9 s');
  assert.equal(f(9960), '10 s', 'never "10.0 s"');
  assert.equal(f(41000), '41 s');
  assert.equal(f(59600), '1 m 00 s', 'never "60 s"');
  assert.equal(f(75000), '1 m 15 s');
  assert.equal(f(125000), '2 m 05 s');
  assert.equal(f(3599000), '59 m 59 s');
  assert.equal(f(3600000), '1 h 00 m');
  assert.equal(f(7500000), '2 h 05 m');
  for (const bad of [-1, NaN, Infinity, undefined, '12']) assert.equal(f(bad), null, String(bad));
});

test('header text: 1 vs many tools, time only from known durations, failed and denied counts', () => {
  const t = (calls) => m.toolCallsSummaryText(m.toolCallsSummary(calls));
  assert.equal(t([{ name: 'a', status: 'ok' }]), 'Used 1 tool');
  assert.equal(t([{ name: 'a', status: 'ok' }, { name: 'b', status: 'ok' }, { name: 'c' }]), 'Used 3 tools', 'no duration known: no time');
  assert.equal(t([{ name: 'a', status: 'ok', duration_ms: 1200 }, { name: 'b', status: 'ok' }, { name: 'c', duration_ms: 1200 }]), 'Used 3 tools · 2.4 s', 'only known ones summed');
  assert.equal(t([{ name: 'a', status: 'ok', duration_ms: 840 }]), 'Used 1 tool · 840 ms');
  assert.equal(t([{ name: 'a', status: 'ok', duration_ms: 0 }]), 'Used 1 tool · 0 ms', 'a recorded 0 is still known');
  assert.equal(t([{ name: 'a', status: 'error', duration_ms: 300 }, { name: 'b', status: 'ok', duration_ms: 900 }]), 'Used 2 tools · 1.2 s · 1 failed');
  assert.equal(t([{ name: 'a', status: 'denied' }]), 'Used 1 tool · 1 denied');
  assert.equal(t([{ name: 'a', status: 'error' }, { name: 'b', status: 'error' }, { name: 'c', status: 'denied' }, { name: 'd', status: 'allowed' }]), 'Used 4 tools · 2 failed · 1 denied');
  const s = m.toolCallsSummary([{ name: 'a', duration_ms: NaN }, { name: 'b', duration_ms: -5 }]);
  assert.equal(s.time, null, 'bad numbers are not known durations');
});

test('folded header renders the time and the counts in the status colours; M1 folding is unchanged', async () => {
  const quiet = await mount(h(m.ToolCallsList, { raw: JSON.stringify([
    { id: 'a', name: 'x', tool: 'search', status: 'ok', duration_ms: 1500, arguments: { q: 1 } },
    { id: 'b', name: 'y', tool: 'read', status: 'ok', duration_ms: 900 },
  ]) }));
  // time-reads-one-way: drawn "2.4 s" (aria-hidden), said "2.4 seconds".
  assert.equal(summary(quiet.host).textContent, 'Used 2 tools · 2.4 s2.4 seconds');
  assert.equal(summary(quiet.host).querySelector('.sr-only').textContent, '2.4 seconds');
  assert.equal(summary(quiet.host).parentElement.open, false, 'all fine: folds to one line');
  quiet.done();

  const bad = await mount(h(m.ToolCallsList, { raw: JSON.stringify([
    { id: 'a', name: 'x', tool: 'search', status: 'error', result: 'boom' },
    { id: 'b', name: 'y', tool: 'send', status: 'denied' },
  ]) }));
  const s = summary(bad.host);
  assert.equal(s.textContent, 'Used 2 tools · 1 failed · 1 denied', 'no time when none known');
  const spans = [...s.querySelectorAll('[data-tool-calls-summary] > span')];
  assert.match(spans.find((x) => x.textContent.includes('failed')).className, /\btext-bad\b/);
  assert.match(spans.find((x) => x.textContent.includes('denied')).className, /\btext-zinc-400\b/);
  assert.equal(s.parentElement.open, true, 'a failed or denied call keeps the list open');
  bad.done();
});

test('rows show the human duration, not raw ms', async () => {
  const { host, done } = await mount(h(m.ToolCallsList, { raw: JSON.stringify([{ id: 'a', name: 'x', tool: 'search', status: 'ok', duration_ms: 75000, arguments: { q: 1 } }]) }));
  const row = host.querySelector('li summary');
  assert.match(row.textContent, /1 m 15 s/);
  assert.doesNotMatch(row.textContent, /75000 ms/);
  done();
});

test('copy: Input and Result each have a labelled 44 px button; a click copies that block and shows a check for COPIED_MS', async () => {
  const writes = [];
  let refuse = false;
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (t) => { if (refuse) throw new Error('no'); writes.push(t); } } });
  const { host, done } = await mount(h(m.ToolCallsList, { raw: JSON.stringify([{ id: 'a', name: 'x', tool: 'search', status: 'ok', arguments: { q: 'tent' }, result: 'Found 3' }]) }));
  const [inBtn, resBtn] = host.querySelectorAll('button[data-copy-block]');
  assert.equal(inBtn.getAttribute('aria-label'), 'Copy input');
  assert.equal(resBtn.getAttribute('aria-label'), 'Copy result');
  for (const b of [inBtn, resBtn]) {
    assert.equal(b.type, 'button');
    assert.match(b.className, /\bh-11 w-11\b/, '44 px on a phone');
    assert.match(b.className, /\bgroup\/copy\b/);
    assert.doesNotMatch(b.className, /\b(hover:bg-|focus-visible:ring-2|rounded-md)/, 'nothing drawn on the 44 px box (Mira round 1)');
    const face = b.querySelector('[data-copy-face]');
    assert.match(face.className, /\bh-5 w-5\b/);
    assert.match(face.className, /group-focus-visible\/copy:ring-inset/, 'the ring stays inside the 2 px gap above the block');
    assert.match(face.className, /group-focus-visible\/copy:ring-2/, 'the keyboard ring sits on the 20 px face');
    assert.match(face.className, /group-hover\/copy:bg-zinc-800/);
  }
  const live = (b) => b.nextElementSibling;
  assert.equal(live(resBtn).getAttribute('aria-live'), 'polite');
  assert.equal(live(resBtn).textContent, '', 'silent before a copy');

  await act(() => resBtn.dispatchEvent(new window.MouseEvent('click', { bubbles: true })));
  assert.deepEqual(writes, ['Found 3']);
  assert.equal(live(resBtn).textContent, 'Copied');
  assert.ok(resBtn.querySelector('svg.text-ok'), 'the check');
  assert.equal(live(inBtn).textContent, '', 'only the clicked block says Copied');

  await act(() => inBtn.dispatchEvent(new window.MouseEvent('click', { bubbles: true })));
  assert.match(writes[1], /tent/, 'Input copies the arguments as shown');

  assert.equal(m.COPIED_MS, 1500);
  await new Promise((r) => setTimeout(r, m.COPIED_MS + 50));
  await tick();
  assert.equal(live(resBtn).textContent, '', 'the check goes after ~1.5 s');
  assert.ok(!resBtn.querySelector('svg.text-ok'));

  refuse = true;
  await act(() => resBtn.dispatchEvent(new window.MouseEvent('click', { bubbles: true })));
  assert.equal(live(resBtn).textContent, 'Couldn’t copy', 'a refused clipboard is said, never a false Copied');
  done();
});
