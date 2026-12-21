// inbox-needs-zero-stays-calm (autonomy/inbox-needs-zero-stays-calm/brief.md, Mira's "Not blocking" item 1 in
// needs-you-polish/design-check.md): on a calm Inbox the "NEEDS YOU · 0" heading was still amber, the one amber on the
// page saying something waits when nothing does. At 0 the heading's icon and label are zinc-500; amber stays for 1 or
// more, and for a strip above the list that needs you (its block carries data-needs-you). Done keeps its green.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export * as store from './src/inboxStore';
  export { INBOX_FIXTURE } from './src/api/inbox';
  export { InboxNew } from './src/components/InboxNew';
`);
const { React, store: s } = m;
const clone = (x) => JSON.parse(JSON.stringify(x));
const groupOf = (g) => clone(m.INBOX_FIXTURE.items.filter((i) => i.group === g));

const render = (items, wide) => {
  const data = { ...clone(m.INBOX_FIXTURE), items, batch: null, batch_items: [] };
  data.counts = { waiting_on_you: 0, failed_or_stuck: 0, to_review: 0, finished: 0, badge: 0 };
  for (const i of items) data.counts[i.group] = (data.counts[i.group] ?? 0) + 1;
  s.inboxStore.reset();
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  s.select(null);
  const h = m.renderToStaticMarkup(React.createElement(m.InboxNew, { noLoad: true, wide, now: Date.parse(data.now) }));
  return new DOMParser().parseFromString(`<body>${h}</body>`, 'text/html');
};
/** The heading's coloured part (icon + label) and its "· N" for one section. */
const head = (d, key) => {
  const h3 = d.querySelector(`[data-section="${key}"] h3`);
  assert.ok(h3, `the ${key} section has its heading`);
  const [label, count] = h3.querySelectorAll(':scope > span');
  return { cls: label.className.split(/\s+/), text: label.textContent, count: count.textContent };
};

for (const wide of [true, false]) {
  const where = wide ? 'wide' : 'phone';

  test(`${where}: a calm Inbox (Done has a row, nothing needs you) draws "Needs you · 0" in zinc-500, with no amber`, () => {
    const d = render(groupOf('finished'), wide);
    const needs = head(d, 'needs');
    assert.equal(needs.text, 'Needs you');
    assert.equal(needs.count, '· 0');
    assert.ok(!needs.cls.includes('text-warn'), `no amber at 0, got "${needs.cls.join(' ')}"`);
    assert.ok(needs.cls.includes('text-zinc-500'), 'the heading is the quiet zinc-500');
    // The page's own line still says the rest, in the same words.
    assert.match(d.querySelector('[data-section="needs"]').textContent, /Nothing needs you right now\./);
    // Done is unchanged: green, with its count.
    const done = head(d, 'done');
    assert.ok(done.cls.includes('text-ok'));
    assert.equal(done.count, '· 1');
  });

  test(`${where}: one row to answer keeps "Needs you · 1" amber`, () => {
    const d = render([...groupOf('waiting_on_you').slice(0, 1), ...groupOf('finished')], wide);
    const needs = head(d, 'needs');
    assert.equal(needs.count, '· 1');
    assert.ok(needs.cls.includes('text-warn'), 'amber for 1 or more');
    assert.ok(!needs.cls.includes('text-zinc-500'));
  });
}

test('at 0, a strip above the list that needs you turns the heading amber again (same data-needs-you rule as the empty line)', () => {
  // jsdom computes no :has(), so this pins the class that does it in the browser; the shots check the rendered colour.
  const d = render(groupOf('finished'), true);
  const needs = head(d, 'needs');
  assert.ok(needs.cls.includes('[[data-section=needs]:has([data-needs-strips]_[data-needs-you])_&]:text-warn'), needs.cls.join(' '));
});
