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
  export { pushApproval } from './src/dev/prepush';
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

test('Always allow on a look says it is for this chat, and where to take it back', () => {
  const line = (h) => h.querySelector('[data-approval-always-line]').textContent;
  const { host } = show(card(LOOK, 'get_desktop_state'));
  assert.equal(always(host).textContent.trim(), 'Always allow in this chat');
  assert.equal(always(host).getAttribute('aria-label'), 'Always allow in this chat, this kind of look');
  assert.equal(line(host), 'Always allow: in this chat, Mia won’t ask again before this kind of look, in any app. Take it back in Mia’s settings.');
  const nameless = show(card(LOOK, 'zoom', { kwant_name: undefined }));
  assert.equal(line(nameless.host), 'Always allow: in this chat, this bot won’t ask again before this kind of look, in any app. Take it back in the bot’s settings.');
});

test('a long app, control or window name is there to read in full, not in a tooltip', () => {
  const long = (what) => `${what} ${'with a very long name '.repeat(8)}end`;
  const { host } = show(card({ app: long('App'), target_label: long('Button'), window_title: long('Window') }));
  assert.deepEqual(facts(host), [['App', long('App')], ['Action', `Click “${long('Button')}”`], ['Window', long('Window')]]);
  assert.ok(!host.querySelector('[data-approval-facts] [title], [data-approval-facts] [class*="line-clamp"], [data-approval-facts] .truncate'));
  const line = host.querySelector('[data-approval-always-line]');
  assert.ok(line.textContent.endsWith('until you press Stop or quit kwant.'));
  assert.doesNotMatch(line.className, /line-clamp|truncate|leading-\[/);
});

test('typed text is in the box, whole, as plain text', () => {
  const text = 'Hello <b>Ana</b>,\nsee you at 9.';
  const { host } = show(card({ action: 'type', text, target_label: 'Body' }, 'type_text'));
  const pre = host.querySelector('[data-screen-box] pre');
  assert.equal(pre.textContent, text);
  assert.ok(!pre.querySelector('b'));
  assert.ok(!host.querySelector('[data-screen-show-all]'), 'two lines need no Show all');
  assert.deepEqual(facts(host)[1], ['Action', 'Type 2 lines of text in “Body” and press Return']);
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

// ---- a step kwant took for a production change: details.prod_floor beside details.screen (#2697)

const WIPES = 'A name in this step looks like a database command that can wipe data, so kwant asks every time.';
const CHANGES = 'This step looks like it could change production, so kwant asks every time.';
const floor = (kind = 'destructive', over = {}) => ({
  prod_floor: { kind, why: 'click runs DROP TABLE', blast: [['Tables', 'users']], needs_backup: false, space_id: 's1', space_name: 'Shop', backup: { state: 'none' }, ...over },
});
const DROP = { window_title: 'DROP TABLE users', can_always_allow: false };
const screenCardOnly = (host, line) => {
  assert.equal(asks(host), line);
  assert.equal(host.querySelectorAll('[data-screen-asks]').length, 1);
  assert.ok(host.querySelector('[data-approval-facts]'), 'the screen card');
  assert.deepEqual(buttons(host), ['Allow once', 'Deny', 'Say why']);
  assert.doesNotMatch(host.textContent, /empty command|blast|backup|runs DROP|even with approvals off|always allow/i);
};
for (const [what, screen, tool] of [
  ['a click', DROP, 'click'],
  ['typing', { ...DROP, action: 'type', text: 'eggs' }, 'type_text'],
  ['a look', { ...LOOK, app: 'Notes' }, 'get_window_state'],
]) {
  test(`production: ${what} with a database command in a name keeps the screen card, and a plain Allow answers it`, async () => {
    // An older server still asks for a backup, or offers the production step's own Always allow
    for (const extra of [floor(), floor('destructive', { needs_backup: true }), { ...floor(), grant: { kind: 'prod_floor', target: 's1:destructive', label: 'Deleting data in Shop' } }]) {
      const { host, sent } = show(card(screen, tool, extra), { approvalsOff: true });
      screenCardOnly(host, WIPES);
      m.flushSync(() => host.querySelector('[data-approval-allow]').click());
      await new Promise((r) => setTimeout(r, 0));
      assert.deepEqual(sent.map((a) => a.filter((x) => x !== undefined)), [['a1', 'allow_once']]);
    }
  });
}
test('production: any other reason, also one from a newer server, has its own line', () => {
  for (const kind of ['push_main', 'deploy', 'deploy_migration', 'prod_key', 'something_new']) {
    screenCardOnly(show(card(DROP, 'click', floor(kind))).host, CHANGES);
  }
});
test('production: its line wins over Terminal, password and link lines, and over a stray Always allow', () => {
  for (const screen of [
    { always_ask: 'terminal', always_ask_reason: 'x', can_always_allow: false },
    { always_ask: 'password_field', action: 'type', secret_len: 12, can_always_allow: false },
    { action: 'open', urls: ['https://example.com/drop'], can_always_allow: false },
    { can_always_allow: true },
  ]) {
    screenCardOnly(show(card(screen, 'click', floor())).host, WIPES);
  }
});
test('production: a click on the screen is never taken for the bot’s push', () => {
  const push = { status: 'retried', grant: { at: 1000 }, kwant_id: 'k1', override: null };
  const at = { asked_at: new Date(1_000_000).toISOString(), kwant_id: 'k1' };
  const real = { id: 'p1', tool_name: 'Bash', details: { prod_floor: { kind: 'push_main', why: 'it goes to main' } }, ...at };
  assert.equal(m.pushApproval(push, [real])?.id, 'p1');
  assert.equal(m.pushApproval(push, [{ ...card(DROP, 'click', floor()), ...at }]), null);
});

// ---- the bot carried on without the step, and the card can still be answered

const FINDS = 'If you allow it, Mia finds the window again and does this step if it’s still the same.';
for (const [what, line, steps] of [
  ['typing and keys ask once more', 'If you allow it, Mia finds the window again, then asks you once more.', [{ action: 'type', text_len: 8 }, { action: 'type', text: 'eggs' }, { action: 'keys', text_len: 5 }]],
  ['opening and looking carry on', 'If you allow it, Mia does this step and carries on.', [{ action: 'open' }, { action: 'open', urls: ['https://example.com/a'] }, LOOK, { ...LOOK, app: 'Safari' }]],
  ['the rest finds the window first', FINDS, [{}, { action: 'menu', text: 'File' }, { action: 'drag' }, { action: 'scroll' }, { action: 'window' }, { action: 'pinch' }]],
]) {
  test(`a late answer: ${what}`, () => {
    for (const screen of steps) {
      const { host } = show({ ...card(screen), waiting: true, expires_at: '2099-01-01T10:00:00Z' });
      const row = host.querySelector('[data-approval-waiting-row]');
      assert.ok(row.textContent.includes(line), row.textContent);
      assert.doesNotMatch(row.textContent, /Allow runs it now/);
    }
  });
}
test('a late answer: with no bot name, and with a database command in a name', () => {
  const late = { waiting: true, expires_at: '2099-01-01T10:00:00Z' };
  const nameless = show({ ...card({}, 'click', { kwant_name: undefined }), ...late });
  assert.ok(nameless.host.textContent.includes('If you allow it, this bot finds the window again and does this step if it’s still the same.'));
  const { host } = show({ ...card(DROP, 'click', floor()), ...late });
  assert.ok(host.querySelector('[data-approval-waiting-row]').textContent.includes(FINDS));
  assert.doesNotMatch(host.textContent, /backup|empty command|runs DROP/i);
});

test('at 200% text no line of the step sits on the next one, and Skip and Allow can wrap', () => {
  const fixed = /leading-(\[|\d)/; // a line height in pixels does not grow with the text
  const ok = (el, what) => assert.ok(el && !fixed.test(el.className), `${what}: ${el?.className}`);
  const { host } = show(card(DROP, 'click', floor()));
  ok(host.querySelector('[data-screen-asks]'), 'why it always asks');
  ok(show(card({}), { approvalsOff: true }).host.querySelector('[data-screen-approvals-off]'), 'approvals off');
  ok(show(card({ action: 'type', text: 'eggs' }, 'type_text')).host.querySelector('[data-screen-box] pre'), 'the text');
  ok(show(card({ action: 'type', secret_len: 8 }, 'type_text')).host.querySelector('[data-screen-secret]'), 'a password');
  const row = show({ ...card({}), waiting: true, expires_at: '2099-01-01T10:00:00Z' }).host.querySelector('[data-approval-waiting-row]');
  ok([...row.querySelectorAll('p')].find((p) => /carried on without/.test(p.textContent)), 'the late answer');
  assert.match(row.querySelector('[data-approval-allow]').parentElement.className, /flex-wrap/);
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

// ---- which click it is, and what can't be seen in typed text (qa.md F1 to F3)

const args = (a) => ({ arguments: { app: 'Finder', ...a } });
const CLICKS = [
  ['a plain click', 'click', {}, 'click', 'Click'],
  ['a plain click, spelled out', 'click', { button: 'left', count: 1, action: 'press' }, 'click', 'Click'],
  ['double_click', 'double_click', {}, 'double-click', 'Double-click'],
  ['right_click', 'right_click', {}, 'right-click', 'Right-click'],
  ['click with count 2', 'click', { count: 2 }, 'double-click', 'Double-click'],
  ['click with the right button', 'click', { button: 'right' }, 'right-click', 'Right-click'],
  ['click with count 3', 'click', { count: 3 }, 'triple-click', 'Triple-click'],
  ['click with the middle button', 'click', { button: 'middle' }, 'middle-click', 'Middle-click'],
  ['the control’s own open', 'click', { action: 'open' }, 'open', 'Open'],
  ['the control’s own menu', 'click', { action: 'show_menu' }, 'open the menu of', 'Open the menu of'],
  ['any other action of the control', 'click', { action: 'confirm' }, 'use', 'Use'],
  ['an action beside a count', 'click', { action: 'pick', count: 2 }, 'use', 'Use'],
  ['a button this app doesn’t know', 'click', { button: 'side' }, 'use', 'Use'],
  ['a count that can’t be read', 'click', { count: 'two' }, 'use', 'Use'],
];
for (const [what, tool, a, verb, Verb] of CLICKS) {
  const named = { app: 'Finder', target_label: 'report.command' };
  test(`which click: ${what}`, () => {
    const c = card(named, tool, args(a));
    const { host } = show(c);
    assert.ok(host.textContent.includes(`Mia wants to ${verb} report.command in Finder`), host.textContent);
    assert.deepEqual(facts(host)[1], ['Action', `${Verb} “report.command”`]);
    const row = away(named, { tool_name: c.tool_name, details: c.details });
    assert.equal(m.rowTitle(row), `${Verb} report.command in Finder`);
    assert.equal(m.approvalLine(row), `Mia wants to ${verb} report.command in Finder`);
  });
}
test('which click: a spot with no name', () => {
  const at = (tool, a) => {
    const c = card({ app: 'Finder', target_label: null }, tool, args(a));
    return [m.approvalAction(c), facts(show(c).host)[1][1]];
  };
  assert.deepEqual(at('double_click', {}), ['double-click in Finder', 'Double-click a spot that has no name']);
  assert.deepEqual(at('click', { button: 'right' }), ['right-click in Finder', 'Right-click a spot that has no name']);
  assert.deepEqual(at('click', { action: 'confirm' }), ['use something in Finder', 'Use a spot that has no name']);
});
test('which click: more of them than there is a word for', () => {
  const c = card({ target_label: 'Next' }, 'click', args({ button: 'right', count: 2 }));
  assert.equal(m.approvalAction(c), 'right-click Next 2 times in TextEdit');
  assert.equal(facts(show(c).host)[1][1], 'Right-click “Next” 2 times');
});

const typed = (text, over = {}) => card({ app: 'Terminal', action: 'type', target_label: null, text, ...over }, 'type_text');
test('typed text that ends in a line break says it presses Return', () => {
  const said = (c) => [m.approvalAction(c), facts(show(c).host)[1][1]];
  assert.deepEqual(said(typed('rm -rf x')), ['type in Terminal', 'Type 1 line of text']);
  for (const end of ['\n', '\r\n', '\r']) {
    assert.deepEqual(said(typed(`rm -rf x${end}`)), ['type in Terminal and press Return', 'Type 1 line of text, then press Return'], JSON.stringify(end));
  }
  assert.deepEqual(said(typed('a\nb\n', { target_label: 'Body' })), ['type in Terminal and press Return', 'Type 2 lines of text in “Body”, then press Return']);
  const c = typed('rm -rf x\n');
  assert.equal(m.approvalLine(away({}, { tool_name: c.tool_name, details: c.details })), 'Mia wants to type in Terminal and press Return');
});
for (const [what, text, n] of [
  ['and one space', 'ls\n ', 2],
  ['and one tab', 'ls\n\t', 2],
  ['and another command', 'ls\npwd', 2],
  ['and another command, with the line breaks of Windows', 'ls\r\npwd', 2],
  ['and a line that ends in one too', 'ls\npwd\n ', 3],
]) {
  test(`a line break before the end of typed text presses Return too: a line break ${what}`, () => {
    const c = typed(text);
    const { host } = show(c);
    assert.equal(m.approvalAction(c), 'type in Terminal and press Return');
    assert.ok(host.textContent.includes('Mia wants to type in Terminal and press Return'), host.textContent);
    // "then press Return" would be wrong: something is typed after it
    assert.equal(facts(host)[1][1], `Type ${n} lines of text and press Return`);
    assert.equal(m.approvalLine(away({}, { tool_name: c.tool_name, details: c.details })), 'Mia wants to type in Terminal and press Return');
    assert.equal(facts(show(typed(text, { target_label: 'Body' })).host)[1][1], `Type ${n} lines of text in “Body” and press Return`);
  });
}
test('text that is only a line break is a press of Return, with no empty box', () => {
  const { host } = show(typed('\n'));
  assert.ok(host.textContent.includes('Mia wants to press Return in Terminal'), host.textContent);
  assert.equal(facts(host)[1][1], 'Press Return');
  assert.ok(!host.querySelector('[data-screen-box]'));
  assert.equal(facts(show(typed('\r\n\r\n')).host)[1][1], 'Press Return 2 times');
});

const box = (host) => host.querySelector('[data-screen-box] pre');
const marks = (host) => [...box(host).querySelectorAll('[data-screen-mark]')].map((e) => e.getAttribute('aria-label') ?? e.textContent);
test('characters nobody would see are marked in typed text', () => {
  const { host } = show(typed('safe\u202Etxt\u200B\u200B.\tend\u001B'));
  assert.deepEqual(marks(host), ['hidden character', '2 hidden characters', 'tab', 'hidden character']);
  assert.doesNotMatch(host.innerHTML, /[\u202E\u200B\u001B\t]/);
  assert.ok(box(host).textContent.startsWith('safe') && box(host).textContent.includes('txt'));
});
test('characters nobody would see are marked in links, a line break too', () => {
  const urls = ['https://example.com/\u202Egpj.exe', 'https://example.com/a\nhttps://example.org/b', ' \uFEFF'];
  const { host } = show(card({ app: 'Safari', action: 'open', target_label: null, urls, can_always_allow: false }, 'launch_app'));
  assert.deepEqual(marks(host), ['hidden character', 'hidden character', 'hidden character']);
  assert.equal(box(host).textContent.split('\n').length, 3, 'one line for each link');
  assert.doesNotMatch(host.innerHTML, /[\u202E\uFEFF]/);
});
test('a menu’s name and a key can’t hide characters either', () => {
  assert.equal(m.approvalAction(card({ action: 'menu', text: 'File › \u202EevaS' }, 'invoke_menu')), 'choose File › [hidden character]evaS in TextEdit');
  assert.equal(m.approvalAction(card({ action: 'keys', text: 'cmd+\u200B' }, 'press_key')), 'press ⌘[hidden character] in TextEdit');
});
test('ordinary text, accents, other scripts and emoji carry no marks', () => {
  const text = 'Žiga, déjà vu\nمرحبا שלום 日本\n👩‍👩‍👧 ❤️ 1️⃣ 👍🏽 a b';
  const { host } = show(typed(text));
  assert.deepEqual(marks(host), []);
  assert.equal(box(host).textContent, text);
});

// ---- what must stay as it was; these pass on the old code too

test('guard: a command that deletes data keeps its production card and its backup, also when `screen` can’t be read', () => {
  for (const screen of [undefined, 'yes', { kind: 'other' }]) {
    const c = { id: 'a1', tool_name: 'kwnt_shell', details: { source: 'local_shell', kwant_name: 'Mia', arguments: { command: 'psql -c "DROP TABLE users"' }, screen, prod_floor: { kind: 'destructive', why: 'psql runs DROP TABLE', blast: [['Tables', 'users']], needs_backup: false, space_id: 's1', space_name: 'Shop', backup: { state: 'none' } } } };
    const { host } = show(c);
    assert.match(host.textContent, /DROP TABLE users/);
    assert.match(host.textContent, /backup/i);
    assert.ok(!host.querySelector('[data-screen-asks]'));
  }
});
test('guard: the late answer to a command still says it runs now', () => {
  const { host } = show({ id: 'a1', tool_name: 'kwnt_shell', details: { source: 'local_shell', kwant_name: 'Mia', arguments: { command: 'ls' } }, waiting: true, expires_at: '2099-01-01T10:00:00Z' });
  assert.match(host.querySelector('[data-approval-waiting-row]').textContent, /Allow runs it now\./);
});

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
