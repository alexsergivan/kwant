// approval-card-click-line: the card says what the push says since #1522,
// "Writer wants to click “Hold Dec 12” on vila-zlatica.example/booking", page in bold.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  export { ModernApprovalCard, approvalAction, browserClick } from './src/components/ModernApprovalCard';
  export { awayTitle, approvalLine } from './src/approvals';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);

// Shaped like a kwnt browser_act approval from src/server/mcp_runtime.rs (#1522).
const card = (args, extra = {}) => ({
  id: 'b1',
  tool_name: 'mcp__kwnt_tools__browser_act',
  details: { source: 'mcp', server: 'kwnt_tools', tool: 'browser_act', kwant_name: 'Writer', arguments: args, ...extra },
});
const render = (approval) => m.renderToStaticMarkup(m.createElement(m.ModernApprovalCard, { approval, onResolve: () => {} }));
const summary = (html) => /data-approval-summary="">(.*?)<\/p>/s.exec(html)[1].replace(/<strong[^>]*>Writer<\/strong>/, 'Writer');

test('a click by label with a page names the button and the page, page in bold', () => {
  const a = card({ action: 'click_text', text: 'Hold Dec 12' }, { click_label: 'Hold Dec 12 for 14 (free)', page: 'vila-zlatica.example/booking' });
  assert.equal(m.approvalAction(a), 'click “Hold Dec 12 for 14 (free)” on vila-zlatica.example/booking');
  assert.equal(summary(render(a)), 'Writer wants to click “Hold Dec 12 for 14 (free)” on <strong class="font-semibold text-zinc-50">vila-zlatica.example/booking</strong>');
});

test('a click by ref with only click_label names the button', () => {
  const a = card({ action: 'click', ref: 7 }, { click_label: 'Hold Dec 12' });
  assert.equal(m.approvalAction(a), 'click “Hold Dec 12”');
  assert.equal(summary(render(a)), 'Writer wants to click “Hold Dec 12”');
});

test('a checkout page already named by the payment reason is said once, in the payment box', () => {
  const a = card(
    { action: 'click', ref: 3 },
    { click_label: 'Pay now', page: 'Shop.Example/Checkout', payment_reason: 'the page shop.example/checkout looks like a checkout' },
  );
  assert.equal(m.approvalAction(a), 'click “Pay now”');
  const html = render(a);
  assert.equal(summary(html), 'Writer wants to click “Pay now”');
  assert.equal(html.split('shop.example/checkout').length - 1, 1, 'the page appears once, in the payment reason');
  assert.match(html, /This looks like a payment/);
});

test('a clipped page keeps its "…" and gets no "." after it', () => {
  const page = `${'x'.repeat(20)}.example/${'p'.repeat(29)}…`;
  const a = card({ action: 'click', ref: 1 }, { click_label: 'Next', page });
  assert.equal(m.approvalAction(a), `click “Next” on ${page}`);
  assert.doesNotMatch(render(a), /…\./);
  // A clipped page whose start is in the payment reason is left out too.
  const b = card({ action: 'click', ref: 1 }, { click_label: 'Pay', page: 'shop.example/checkout/very-lo…', payment_reason: 'checkout page shop.example/checkout/very-long-path' });
  assert.equal(m.approvalAction(b), 'click “Pay”');
});

test('an old card without the keys, and a non-click action, still say "use the browser"', () => {
  assert.equal(m.approvalAction(card({ action: 'click_text', text: 'Hold Dec 12' })), 'use the browser');
  assert.equal(m.approvalAction(card({ action: 'click', ref: 2 }, { click_label: '   ' })), 'use the browser');
  for (const action of ['type', 'key']) {
    const a = card({ action, text: 'hello' }, { click_label: 'Search', page: 'example.com/' });
    assert.equal(m.approvalAction(a), 'use the browser');
    assert.equal(summary(render(a)), 'Writer wants to use the browser');
  }
  // Another server's browser_act is not kwant's own browser.
  const other = { id: 'o', tool_name: 'mcp__x__browser_act', details: { source: 'mcp', server: 'x', tool: 'browser_act', arguments: { action: 'click' }, click_label: 'Go' } };
  assert.doesNotMatch(m.approvalAction(other), /click “Go”/);
});

test('a label containing " on " keeps it plain; only the page is bold', () => {
  const a = card({ action: 'click', ref: 4 }, { click_label: 'Turn on alerts', page: 'news.example/settings' });
  const s = summary(render(a));
  assert.equal(s, 'Writer wants to click “Turn on alerts” on <strong class="font-semibold text-zinc-50">news.example/settings</strong>');
  assert.equal(s.match(/<strong/g).length, 1);
  // Without a page nothing is bold.
  const b = card({ action: 'click', ref: 4 }, { click_label: 'Turn on alerts' });
  assert.doesNotMatch(summary(render(b)), /<strong/);
});

test('the Inbox title and the Needs-you line use the same words', () => {
  const item = {
    kind: 'approval', id: 'i1', title: 'Use browser_act (kwnt_tools)', summary: '', question: '', kwant_id: 'w', kwant_name: 'Writer',
    tool_name: 'mcp__kwnt_tools__browser_act',
    details: { source: 'mcp', server: 'kwnt_tools', tool: 'browser_act', arguments: { action: 'click', ref: 7 }, click_label: 'Hold Dec 12', page: 'vila-zlatica.example/booking' },
  };
  assert.equal(m.awayTitle(item), 'Click “Hold Dec 12” on vila-zlatica.example/booking');
  assert.equal(m.approvalLine(item), 'Writer wants to click “Hold Dec 12” on vila-zlatica.example/booking');
});
