// new-look-needs-you (E1): Inbox › New becomes the Needs you page. One list on Lantern cards: Needs you on top
// (waiting on you, failed or stuck, to review), Done while you were away below (finished). The old top strips
// render as ordinary rows of that list, inside the Needs you section, and keep their actions.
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
  export { INBOX_FIXTURE, INBOX_FIXTURE_EMPTY } from './src/api/inbox';
  export { sectionItems } from './src/doneAway';
  export { InboxNew } from './src/components/InboxNew';
  export { InboxPage } from './src/components/InboxPage';
  export { ProposedFactsNeedYou } from './src/components/ProposedFactsNeedYou';
  export { SpendStopNeedsYou } from './src/components/SpendStop';
  export { forgetToday } from './src/components/SpendStop';
  export { createRoot } from 'react-dom/client';
`);
const { React, store: s } = m;
const h = React.createElement;
const doc = (el) => new DOMParser().parseFromString(`<body>${m.renderToStaticMarkup(el)}</body>`, 'text/html');
const clone = (x) => JSON.parse(JSON.stringify(x));
const seed = (data) => {
  s.inboxStore.reset();
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  return data;
};
const fact = {
  id: 'f1', space_id: 's1', scope: 'space', scope_id: 's1', statement: 'Shop open Tue–Sat 7:00–15:00', subject: null, source_kind: 'bot', source_ref: null,
  author_kwant_id: 'k_shop', trust: 'bot', status: 'proposed', superseded_by: null, valid_from: '2026-11-29T10:00:00Z', valid_until: null, memory_id: null,
  pinned: false, decided_by: null, decided_at: null, created_at: '2026-11-29T10:00:00Z', updated_at: '2026-11-29T10:00:00Z',
};
const factRow = () => h(m.ProposedFactsNeedYou, { facts: [fact], names: { k_shop: 'ShopHelper' } });

test('grouping: waiting, failed and to-review rows sit in Needs you, finished rows in Done while you were away', () => {
  const data = seed(clone(m.INBOX_FIXTURE));
  const d = doc(h(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(data.now) }));
  assert.deepEqual([...d.querySelectorAll('[data-section]')].map((n) => n.getAttribute('data-section')), ['needs', 'done'], 'Needs you on top');
  const groups = (k) => [...d.querySelectorAll(`[data-section="${k}"] [data-group]`)].map((n) => n.getAttribute('data-group'));
  const needs = groups('needs');
  const done = groups('done');
  assert.ok(needs.length > 0 && done.length > 0, 'the fixture fills both sections');
  for (const g of needs) assert.ok(['waiting_on_you', 'failed_or_stuck', 'to_review'].includes(g), `${g} is a Needs you group`);
  for (const g of done) assert.equal(g, 'finished');
  assert.ok(needs.includes('to_review'), 'a review waits on you');
  // The rendered rows are the sections the list helper makes, in its order.
  const sec = m.sectionItems(data);
  const ids = (k) => [...d.querySelectorAll(`[data-section="${k}"] [data-row]`)].map((n) => n.getAttribute('data-row'));
  assert.deepEqual(ids('needs'), sec.needs.map((i) => i.id));
  assert.deepEqual(ids('done'), sec.done.map((i) => i.id));
  // The Low risk batch follows the reviews in Needs you.
  assert.ok(d.querySelector('[data-section="needs"] [data-batch-card]'), 'Approve all stays, in Needs you');
  assert.equal(d.querySelector('[data-section="done"] [data-batch-card]'), null);
  // Every row is a Lantern card and nothing on the page wears holo.
  for (const li of d.querySelectorAll('[data-section] [data-row]')) assert.match(li.className, /\bkw-card\b/);
  assert.equal(d.querySelector('[data-inbox-new] .kw-sticker-holo, [data-inbox-new] [data-sticker]'), null, 'no holo on Needs you');
});

test('a Needs row leads with its status line, a Done row with its sentence', () => {
  const data = seed(clone(m.INBOX_FIXTURE));
  const d = doc(h(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(data.now) }));
  const order = (li) => {
    const st = li.querySelector('[data-row-status]');
    const se = li.querySelector('[data-row-sentence]');
    assert.ok(st && se, 'each row has a status line and a sentence');
    return st.compareDocumentPosition(se) & 4 ? 'status-first' : 'sentence-first';
  };
  const needRow = d.querySelector('[data-section="needs"] [data-group="waiting_on_you"]');
  const doneRow = d.querySelector('[data-section="done"] [data-group="finished"]');
  assert.equal(order(needRow), 'status-first');
  assert.equal(order(doneRow), 'sentence-first');
});

test('a former strip renders as a row of the Needs you list: a card with its actions and no visible heading', () => {
  const data = seed(clone(m.INBOX_FIXTURE));
  const d = doc(h(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(data.now), top: factRow() }));
  const strip = d.querySelector('[data-section="needs"] [data-needs-strips] [data-needs-facts]');
  assert.ok(strip, 'the proposed fact sits inside the Needs you section, not above the page');
  assert.ok(strip.hasAttribute('data-needs-you'));
  const heading = strip.querySelector('#needs-facts-h');
  assert.match(heading.className, /\bsr-only\b/, 'its heading is for screen readers only');
  assert.match(heading.textContent, /Needs you/);
  const row = strip.querySelector('[data-needs-fact="f1"]');
  assert.match(row.className, /\bkw-card\b/);
  assert.ok(row.querySelector('[data-needs-fact-line]').textContent.includes('Shop open Tue–Sat 7:00–15:00'));
  const confirm = row.querySelector('[data-fact-confirm]');
  const reject = row.querySelector('[data-fact-reject]');
  assert.match(confirm.className, /kw-button kw-button-primary/, 'A2: Confirm is the primary');
  assert.match(reject.className, /kw-button kw-button-quiet kw-button-edge/);
  assert.equal(row.querySelector('[data-sticker], .kw-sticker-holo'), null, 'plain, no holo');
  // Only one strips block on the page: the old top slot is gone once the list has loaded.
  assert.equal(d.querySelectorAll('[data-needs-strips]').length, 1);
});

test('empty: the strip still shows in its slot, then the pixel all-clear (hidden by CSS while a strip needs you)', () => {
  seed(clone(m.INBOX_FIXTURE_EMPTY));
  const bare = doc(h(m.InboxNew, { noLoad: true, wide: false }));
  const clear = bare.querySelector('[data-all-clear]');
  assert.ok(clear);
  assert.ok(clear.querySelector('svg[data-space-glyph]'), 'a kit pixel glyph, not a line icon');
  assert.match(clear.textContent, /You’re all caught up/);
  const withStrip = doc(h(m.InboxNew, { noLoad: true, wide: false, top: factRow() }));
  const slot = withStrip.querySelector('[data-needs-strips]');
  assert.ok(slot.querySelector('[data-needs-you]'));
  // The all-clear is the strip's later sibling, so `[[data-needs-you]~&]:hidden` hides it.
  assert.ok(slot.querySelector('[data-needs-you] ~ [data-all-clear]'));
});

test('tabs: Needs you and Loose ends as a segmented control', () => {
  const d = doc(h(m.InboxPage, { tab: 'new', onTab() {}, newPage: null, loosePage: null }));
  const tabs = [...d.querySelectorAll('[role="tab"]')];
  assert.deepEqual(tabs.map((t) => t.textContent.trim()), ['Needs you', 'Loose ends']);
  assert.equal(tabs[0].getAttribute('aria-selected'), 'true');
  assert.match(tabs[0].className, /\bkw-raise-on\b/);
  assert.doesNotMatch(tabs[1].className, /\bkw-raise-on\b/);
  assert.match(tabs[0].className, /kw-focus/);
  assert.match(tabs[1].className, /max-sm:min-h-11/, '44 px on a phone');
});

// M1 (Mira's design check at 0c65c283): one page, one number. The strips report their waiting rows, and the
// section heading and the header line count them with the item rows.
test('the Needs you count adds the strips: a fact, a spending stop and one waiting item make 3', async () => {
  const base = clone(m.INBOX_FIXTURE);
  const one = base.items.find((i) => i.group === 'waiting_on_you');
  // No batch card: since decision A (0.12.6) it is a row of the count too, and this test is about the strips.
  const data = seed({ ...base, batch: null, batch_items: [], items: [{ ...one, unread: false }] });
  m.forgetToday();
  const send = async (url) =>
    String(url).includes('/api/waiting')
      ? new Response(JSON.stringify({ items: [{ id: 'spend_stopped:2026-12-04', kind: 'spend_stopped', text: 'Today’s spending limit is reached.', created_at: data.now }] }), { status: 200 })
      : new Response('{}', { status: 404 });
  const Page = () => {
    const [facts, setFacts] = React.useState(0);
    const [spend, setSpend] = React.useState(0);
    return h(m.InboxNew, {
      noLoad: true,
      wide: true,
      now: Date.parse(data.now),
      extraNeeds: facts + spend,
      top: h(React.Fragment, null,
        h(m.SpendStopNeedsYou, { send, onWaiting: setSpend }),
        h(m.ProposedFactsNeedYou, { facts: [fact], names: { k_shop: 'ShopHelper' }, onWaiting: setFacts })),
    });
  };
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(Page));
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
  assert.ok(host.querySelector('[data-needs-spend-stop]'), 'the spending stop row is there');
  assert.ok(host.querySelector('[data-needs-fact="f1"]'), 'the fact row is there');
  const heading = host.querySelector('#inbox-needs');
  assert.match(heading.textContent, /·\s*3\b/, 'Needs you · 3');
  // No chip inside a list already titled Needs you; the status line says it.
  assert.equal(host.querySelector('[data-needs-spend-stop] .kw-chip-warn'), null);
  assert.match(host.querySelector('[data-needs-spend-stop] [data-row-status]').textContent, /Limit reached/);
  root.unmount();
  host.remove();
});

test('the tab pill (new items) shows only while Loose ends is open', () => {
  const on = doc(h(m.InboxPage, { tab: 'new', count: 4, onTab() {}, newPage: null, loosePage: null }));
  assert.ok(!/\b4\b/.test(on.querySelector('[data-inbox-tab="new"]').textContent), 'no pill on the Needs you tab itself');
  const off = doc(h(m.InboxPage, { tab: 'loose', count: 4, onTab() {}, newPage: null, loosePage: null }));
  const pill = off.querySelector('[data-inbox-tab="new"]');
  // needs-you-one-count R2: the count is unread rows, said once in the tab's label (the pill itself is aria-hidden).
  assert.match(pill.textContent, /Needs you\s*4/);
  assert.equal(pill.getAttribute('aria-label'), 'Needs you, 4 unread');
});

// ---------------------------------------------------------------- new-look-needs-you-2 (E2)

const spendSend = (now) => async (url) =>
  String(url).includes('/api/waiting')
    ? new Response(JSON.stringify({ items: [{ id: 'spend_stopped:2026-12-04', kind: 'spend_stopped', text: 'Today’s spending limit is reached.', created_at: now, used_tokens: 17400, stop_tokens: 10000, over: 'tokens' }] }), { status: 200 })
    : new Response('{}', { status: 404 });

test('E2-a: the spending stop row has the 32 px Gauge tile, a name line and one warn line', async () => {
  m.forgetToday();
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.SpendStopNeedsYou, { send: spendSend('2026-12-04T10:00:00Z'), onOpenSettings() {} }));
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
  const row = host.querySelector('[data-needs-spend-stop] [data-row-card]');
  assert.ok(row, 'the row is there');
  const tile = row.querySelector('[data-spend-tile]');
  assert.match(tile.className, /h-8 w-8/);
  assert.match(tile.className, /rounded-xl bg-warn-soft text-warn/);
  assert.ok(tile.querySelector('svg'), 'the Gauge sits on the tile');
  assert.equal(tile.getAttribute('aria-hidden'), 'true');
  assert.match(row.textContent, /Spending stop/);
  assert.equal(row.querySelector('[data-row-status]').textContent, 'Limit reached');
  // Warn once: only the status line wears it; the sentence is plain ink like other rows.
  const sentence = row.querySelector('[data-row-sentence]');
  assert.equal(sentence.textContent, 'Today’s spending limit is reached.');
  assert.match(sentence.className, /text-ui text-zinc-100/);
  const warn = [...row.querySelectorAll('.text-warn')].filter((n) => !n.closest('button') && !n.closest('[data-spend-tile]'));
  assert.deepEqual(warn.map((n) => n.textContent), ['Limit reached'], 'one warn line');
  // Buttons in the text column at >=sm.
  const actions = row.querySelector('[data-spend-actions]');
  assert.match(actions.className, /px-4 pb-4 sm:pl-\[60px\]/);
  assert.ok(actions.querySelector('[data-spend-continue]') && actions.querySelector('[data-spend-settings]'));
  root.unmount();
  host.remove();
});

test('the facts row: author face, name line, "Fact to confirm", the fact, the sub as meta, buttons in the text column', () => {
  const d = doc(factRow());
  const row = d.querySelector('[data-needs-fact="f1"]');
  assert.equal(row.querySelector('[data-row-name]').textContent, 'ShopHelper');
  const status = row.querySelector('[data-row-status]');
  assert.equal(status.textContent, 'Fact to confirm');
  assert.match(status.className, /text-warn/);
  const line = row.querySelector('[data-needs-fact-line]');
  assert.match(line.className, /text-ui/);
  assert.match(line.textContent, /Shop open Tue–Sat 7:00–15:00$/);
  assert.match(line.querySelector('.sr-only').textContent, /ShopHelper wants everyone to know/, 'screen readers still hear who and for whom');
  const sub = row.querySelector('[data-needs-fact-sub]');
  assert.equal(sub.textContent, 'For everyone · Your other bots will use it after you confirm');
  assert.doesNotMatch(sub.className, /text-warn/, 'warn once');
  const actions = row.querySelector('[data-needs-fact-actions]');
  assert.match(actions.className, /justify-start/);
  assert.match(actions.className, /px-4 pb-4 sm:pl-\[60px\]/);
  assert.deepEqual([...actions.querySelectorAll('button')].map((b) => b.textContent), ['Confirm', 'Not true']);
});

test('N2: a last-round fail says the round once', () => {
  const data = seed(clone(m.INBOX_FIXTURE));
  const d = doc(h(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(data.now) }));
  const row = d.querySelector('[data-row="r-fail2"]');
  assert.ok(row, 'the round-limit fail is in the fixture');
  assert.equal(row.querySelector('[data-round-chip]'), null, 'no Round chip');
  const text = row.textContent;
  assert.equal((text.match(/round/gi) ?? []).length, 1, `one "round" in: ${text}`);
  assert.match(text, /Fail\s*· high\s*· round 2 of 2 · your call/);
});

test('N2: an earlier round that is not a last-round fail keeps its Round chip', () => {
  const base = clone(m.INBOX_FIXTURE);
  const r = base.items.find((i) => i.id === 'r-fail2');
  r.verdict.result = 'pass';
  const data = seed(base);
  const d = doc(h(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(data.now) }));
  const row = d.querySelector('[data-row="r-fail2"]');
  assert.equal(row.querySelector('[data-round-chip]').textContent, 'Round 2');
  assert.doesNotMatch(row.textContent, /your call/);
});
