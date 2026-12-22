// screen-control-s4b: the approval card for a step on this Mac's screen, and the same sentence in the Inbox.
// Shaped like src/server/screen_tools.rs (#2236): `details.screen`. Made-up apps, names and text only.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame', 'MutationObserver']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
g.ResizeObserver = dom.window.ResizeObserver;
g.CSS ??= { escape: (s) => String(s) };
g.fetch = dom.window.fetch = async () => new Response('[]', { headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ModernApprovalCard, approvalAction } from './src/components/ModernApprovalCard';
  export { ChatView } from './src/components/ChatView';
  export { rowTitle } from './src/components/InboxNew';
  export { approvalLine } from './src/approvals';
`);
// Apart, so without the module each test fails by its own name.
const w = await loadBundled(`export * from './src/screenAct';`).catch(() => null);

const ACT = { kind: 'act', app: 'TextEdit', bundle_id: 'com.example.textedit', action: 'click', target_label: 'Save', target_role: 'AXButton', window_title: 'Trip notes.txt', crop_url: null, always_ask: null, always_ask_reason: null, can_always_allow: true };
const card = (screen, tool = 'click', extra = {}) => ({
  id: 'a1',
  tool_name: `mcp__kwant_screen__${tool}`,
  details: { source: 'mcp', server: 'kwant_screen', tool, kwant_id: 'k1', kwant_name: 'Mia', arguments: { pid: 4242, element_token: 'tok-9' }, screen: screen && { ...ACT, ...screen }, ...extra },
});
const LOOK = { kind: 'look', app: null, action: 'look', target_label: null, target_role: null, window_title: null, can_always_allow: undefined };

let unmount = [];
const show = (approval, props = {}) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  const sent = [];
  m.flushSync(() => root.render(m.React.createElement(m.ModernApprovalCard, { approval, onResolve: (...a) => void sent.push(a), ...props })));
  unmount.push(() => (root.unmount(), host.remove()));
  return { host, sent };
};
afterEach(() => {
  for (const u of unmount) u();
  unmount = [];
});
const buttons = (host) => [...host.querySelectorAll('button')].map((b) => b.textContent.trim());
const always = (host) => [...host.querySelectorAll('button')].find((b) => /^Always allow/.test(b.textContent.trim()));
const facts = (host) => [...host.querySelectorAll('[data-approval-facts] > div')].map((d) => [d.querySelector('dt').textContent, d.querySelector('dd').textContent.trim()]);

const SENTENCES = [
  ['click', 'click Save in TextEdit', {}],
  ['click with no name', 'click in TextEdit', { target_label: null }],
  ['type', 'type in TextEdit', { action: 'type', text: 'Buy milk' }],
  ['type, cleared', 'clear a field in TextEdit', { action: 'type', text: '' }],
  ['type, hidden', 'type in Safari', { app: 'Safari', action: 'type', secret_len: 12 }],
  ['type, answered', 'type 8 characters in TextEdit', { action: 'type', text_len: 8 }],
  ['keys', 'press ⌘S in TextEdit', { action: 'keys', text: 'cmd+s' }],
  ['keys, answered', 'press keys in TextEdit', { action: 'keys', text_len: 5 }],
  ['menu', 'choose File › Export as PDF in TextEdit', { action: 'menu', text: 'File › Export as PDF' }],
  ['open', 'open TextEdit', { action: 'open' }],
  ['open with a link', 'open a link or file in Safari', { app: 'Safari', action: 'open', urls: ['https://example.com/a'] }],
  ['drag', 'drag in TextEdit', { action: 'drag' }],
  ['scroll', 'scroll in TextEdit', { action: 'scroll' }],
  ['window', 'move or resize a window in TextEdit', { action: 'window' }],
  ['an action from a newer server', 'use TextEdit', { action: 'pinch' }],
  ['look', 'look at your screen', LOOK],
  ['look at one app', 'look at Safari on your screen', { ...LOOK, app: 'Safari' }],
];
for (const [what, words, screen] of SENTENCES) {
  test(`the sentence: ${what}`, () => {
    const c = card(screen);
    assert.equal(m.approvalAction(c), words);
    const { host } = show(c);
    assert.ok(host.textContent.includes(`Mia wants to ${words}`), host.textContent);
  });
}

test('the facts: App, Action, Window, and nothing raw from the call', () => {
  const { host } = show(card({}));
  assert.deepEqual(facts(host), [['App', 'TextEdit'], ['Action', 'Click “Save”'], ['Window', 'Trip notes.txt']]);
  assert.doesNotMatch(host.innerHTML, /tok-9|4242|com\.example|AXButton|kwant_screen/);
  assert.ok(!host.querySelector('img'), 'no picture box while the server sends no picture');
});

test('a look says what it brings back and where that goes', () => {
  const { host } = show(card(LOOK, 'get_desktop_state'));
  assert.deepEqual(facts(host), [['Look', 'A screenshot of your whole screen'], ['Goes to', 'Mia’s model, to decide the next step']]);
  assert.ok(always(host), 'a look follows the bot’s own approvals');
});

test('typed text is in the box, whole, as plain text', () => {
  const text = 'Hello <b>Ana</b>,\nsee you at 9.';
  const { host } = show(card({ action: 'type', text, target_label: 'Body' }, 'type_text'));
  const pre = host.querySelector('[data-screen-box] pre');
  assert.equal(pre.textContent, text);
  assert.ok(!pre.querySelector('b'));
  assert.ok(!host.querySelector('[data-screen-show-all]'), 'two lines need no Show all');
  assert.deepEqual(facts(host)[1], ['Action', 'Type 2 lines of text in “Body”']);
});

test('long typed text opens in place, and all of it is there to read first', () => {
  const text = Array.from({ length: 20 }, (_, i) => `Line ${i + 1}`).join('\n');
  const { host } = show(card({ action: 'type', text }, 'type_text'));
  const more = host.querySelector('[data-screen-show-all]');
  assert.equal(more.textContent, 'Show all');
  assert.equal(more.getAttribute('aria-expanded'), 'false');
  assert.ok(host.querySelector(`[id="${more.getAttribute('aria-controls')}"]`).textContent.includes('Line 20'));
  m.flushSync(() => more.click());
  assert.equal(more.getAttribute('aria-expanded'), 'true');
  assert.equal(more.textContent, 'Show less');
});

test('a secret shows its length and never itself, wherever the text came from', () => {
  const c = card({ app: 'Safari', action: 'type', secret_len: 12, text: 'hunter2hunt3', target_label: 'Password', always_ask: 'password_field', can_always_allow: false }, 'type_text');
  c.details.arguments.text = 'hunter2hunt3';
  const { host } = show(c);
  assert.equal(host.querySelector('[data-screen-secret]').textContent.trim(), 'Hidden: 12 characters');
  assert.doesNotMatch(document.documentElement.outerHTML, /hunter2/);
  assert.doesNotMatch(m.approvalAction(c), /hunter2/);
});

const REASONS = {
  password_field: 'Password fields always ask. Always allow isn’t offered for them.',
  system_settings: 'System Settings always asks, because it can change how this Mac is kept safe.',
  keychain: 'Keychain Access always asks, because it holds your saved passwords.',
  terminal: 'Terminal always asks, because a typed command can change anything on this Mac.',
  password_manager: 'Password managers always ask, because they hold your passwords.',
  unknown_app: 'kwant couldn’t tell which app this goes to, so it asks every time.',
  unknown_field: 'kwant couldn’t tell if this is a password field, so it asks every time.',
};
const asks = (host) => host.querySelector('[data-screen-asks]')?.textContent.trim() ?? null;
for (const [word, line] of Object.entries(REASONS)) {
  test(`always asks: ${word} says why, with no Always allow`, () => {
    const { host } = show(card({ always_ask: word, always_ask_reason: 'the server’s own words', can_always_allow: false }));
    assert.equal(asks(host), line);
    assert.ok(!always(host));
    assert.ok(buttons(host).includes('Allow once') && buttons(host).includes('Deny'));
  });
}
test('always asks: a reason from a newer server shows that server’s sentence, or one plain line', () => {
  const said = show(card({ always_ask: 'banking_app', always_ask_reason: 'Banking apps always ask.', can_always_allow: false }));
  assert.equal(asks(said.host), 'Banking apps always ask.');
  const mute = show(card({ always_ask: 'constructor', always_ask_reason: null, can_always_allow: false }));
  assert.equal(asks(mute.host), 'This always asks. Always allow isn’t offered for it.');
  assert.ok(!always(mute.host));
});

test('Always allow names the app, says until when, and sends always_allow', async () => {
  const { host, sent } = show(card({}));
  const b = always(host);
  assert.equal(b.textContent.trim(), 'Always allow in TextEdit');
  assert.ok(b.getAttribute('aria-label').startsWith('Always allow in TextEdit'));
  assert.equal(host.querySelector('[data-approval-always-line]').textContent, 'Always allow: Mia won’t ask again before clicking or typing in TextEdit, until you press Stop or quit kwant.');
  m.flushSync(() => b.click());
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(sent.map((a) => a.slice(0, 2)), [['a1', 'always_allow']]);
});

test('no Always allow when can_always_allow is false, missing or not a boolean', () => {
  for (const v of [false, undefined, null, 'true', 1]) {
    const { host } = show(card({ can_always_allow: v }));
    assert.ok(!always(host), String(v));
    assert.ok(!host.querySelector('[data-approval-always-line]'), String(v));
    assert.ok(buttons(host).includes('Allow once'));
  }
});

test('opening a link lists it and says why there is no Always allow', () => {
  const { host } = show(card({ app: 'Safari', action: 'open', urls: ['https://example.com/a'], target_label: null, can_always_allow: false }, 'launch_app'));
  assert.equal(host.querySelector('[data-screen-box] pre').textContent, 'https://example.com/a');
  assert.ok(!host.querySelector('a[href*="example.com"]'), 'a bot’s address is not a link to press');
  assert.equal(asks(host), 'Opening links or files always asks. Always allow isn’t offered for it.');
});

test('with approvals off, a click says why it still asks; a look says nothing', () => {
  const line = (h) => h.querySelector('[data-screen-approvals-off]')?.textContent ?? null;
  assert.equal(line(show(card({}), { approvalsOff: true }).host), 'Clicks and typing on your screen ask you even with approvals off.');
  assert.equal(line(show(card({})).host), null);
  assert.equal(line(show(card(LOOK), { approvalsOff: true }).host), null);
});

test('shortcuts read as the Mac’s menus write them', () => {
  assert.equal(w.keyText('cmd+shift+s'), '⇧⌘S');
  assert.equal(w.keyText('ctrl+alt+delete'), '⌃⌥Delete');
  assert.equal(w.keyText('cmd++'), '⌘+');
  assert.equal(w.keyText('return'), 'Return');
  assert.equal(w.keyText('f5'), 'F5');
});

test('once answered, the line in the chat keeps the length of what was typed, not the text', () => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  unmount.push(() => (root.unmount(), host.remove()));
  const typed = card({ action: 'type', text: 'Buy milk' }, 'type_text');
  const render = (props) =>
    m.flushSync(() => root.render(m.React.createElement(m.ChatView, {
      title: 'Mia', subtitle: '', streamingText: '', streamingThinking: '', isStreaming: false, kwants: [], teams: [], pendingApprovals: [],
      messages: [{ id: 'u1', sender_role: 'user', sender_id: 'me', text: 'Add it to my list', created_at: '2026-12-22T09:00:00Z', tokens_used: 0 }],
      onSendMessage() {}, onResolveApproval() {}, ...props,
    })));
  render({ pendingApprovals: [typed] });
  assert.ok(host.textContent.includes('Buy milk'));
  // As App keeps it after Allow once (approvals.ts keepAllowedOnce)
  render({ settledApprovals: [{ ...typed, asked_at: '2026-12-22T09:00:05Z', via: 'app' }] });
  assert.ok(host.textContent.includes('Mia wanted to type 8 characters in TextEdit'), host.textContent);
  assert.doesNotMatch(host.innerHTML, /Buy milk/);
});

const away = (screen, over = {}) => {
  const c = card(screen);
  return { id: 'a1', kind: 'approval', group: 'needs_you', approval_id: 'a1', kwant_id: 'k1', kwant_name: 'Mia', tool_name: c.tool_name, details: c.details, title: 'Use click (kwant_screen)', question: 'Let Mia use click?', ...over };
};
test('the Inbox row and the Needs-you line say the card’s sentence', () => {
  assert.equal(m.rowTitle(away({})), 'Click Save in TextEdit');
  assert.equal(m.approvalLine(away({})), 'Mia wants to click Save in TextEdit');
});

// ---- what must stay as it was; these pass on the old code too

test('guard: a card without details.screen, or with one that can’t be read, is the card it was', () => {
  // React's own generated ids differ from card to card
  const html = (h) => h.innerHTML.replace(/(id|aria-controls|aria-labelledby|aria-describedby)="[^"]*r\w*[^"]*"/g, '$1');
  const plain = show(card(null));
  for (const bad of [undefined, 'yes', [], { kind: 'other' }]) {
    const c = card(null);
    c.details.screen = bad;
    assert.equal(html(show(c).host), html(plain.host));
  }
  assert.ok(!plain.host.querySelector('[data-screen-asks],[data-screen-box],[data-screen-secret]'));
  assert.equal(m.rowTitle(away(null)), 'Let Mia use click?');
  assert.equal(m.approvalLine(away(null)), null);
});
