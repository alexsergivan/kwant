// new-look-composer C1 (autonomy/new-look-composer/brief.md): the floating frosted composer, Hide chat (kept per
// space), and the clean stream that honours Settings › Appearance › "Show more detail" (tool calls, reasoning and a
// reply's Details start collapsed by default and open with the setting; a toggle by hand still wins). The composer's
// keyboard paths are unchanged: Enter sends, Shift+Enter doesn't, @ opens the member list, /idea with Tab, Stop.
import assert from 'node:assert/strict';
import test, { after, beforeEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.fetch = dom.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.WebSocket = g.window.WebSocket = class { static OPEN = 1; constructor() { this.readyState = 0; } send() {} close() {} };
Object.defineProperty(window, 'innerWidth', { value: 1440, configurable: true, writable: true });

const m = await loadBundled(`
  export * as panel from './src/panel';
  export * as appearance from './src/appearance';
  export { moreDetailNow } from './src/moreDetail';
  export { Panel } from './src/components/Panel';
  export { ChatView } from './src/components/ChatView';
  export { ReplyMeta } from './src/components/ReplyMeta';
  export { ToolCallsList } from './src/components/ToolCallsList';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
beforeEach(() => localStorage.clear());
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
const key = (el, k, o = {}) => el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...o }));
const click = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
const type = (el, value) => {
  Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set.call(el, value);
  el.setSelectionRange?.(value.length, value.length);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
};
const setMoreDetail = (on) => m.appearance.saveAppearance({ ...m.appearance.readAppearance(), moreDetail: on });

const T = '2026-12-04T09:00:00Z';
const calls = JSON.stringify([{ id: 'c1', name: 'github__search', tool: 'search_code', server: 'github', arguments: { q: 'tent' }, result: 'Found 3', status: 'ok', duration_ms: 420 }]);
const reply = { id: 'm2', sender_role: 'kwant', sender_id: 'k_wren', text: 'Denver is the one to watch.', created_at: T, reasoning_content: 'Compared the three stock files\nthen sales.', tool_calls: calls, tokens_used: 1200 };
const wren = { id: 'k_wren', name: 'Wren', title: 'Buyer', avatar_sprite: 'wren', is_active: true };
const pike = { id: 'k_pike', name: 'Pike', title: 'Writer', avatar_sprite: 'pike', is_active: true };
const chatProps = (over = {}) =>
  new Proxy(
    { title: 'Wren', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [wren, pike], teams: [], canRun: true, teamId: 'k-chat', spaceId: 'spc_a', ...over },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );

// ---- Show more detail ----

test('moreDetailNow reads the one appearance store (default off), and follows a change', () => {
  assert.equal(m.moreDetailNow(), false);
  setMoreDetail(true);
  assert.equal(m.moreDetailNow(), true);
  setMoreDetail(false);
  assert.equal(m.moreDetailNow(), false);
});

test('default (Show more detail off): tool calls, reasoning and Details start collapsed in the stream', async () => {
  const { host, done } = await mount(h(m.ChatView, chatProps({ messages: [reply] })));
  const details = [...host.querySelectorAll('button[aria-expanded]')].find((b) => /Details/.test(b.textContent));
  assert.ok(details, 'the Details toggle is there');
  assert.equal(details.getAttribute('aria-expanded'), 'false');
  assert.equal(host.querySelector('[data-reasoning-toggle]'), null, 'reasoning and steps fold inside Details');
  assert.doesNotMatch(host.textContent, /then sales\./);
  await act(() => click(details));
  const reasoning = host.querySelector('[data-reasoning-toggle]');
  assert.ok(reasoning, 'opening Details shows the reasoning line');
  assert.equal(reasoning.getAttribute('aria-expanded'), 'false', 'still folded itself');
  assert.doesNotMatch(host.textContent, /then sales\./);
  const row = host.querySelector('details');
  if (row) assert.equal(row.open, false, 'tool-call rows folded');
  done();
});

test('Show more detail on: reasoning and Details start open, and tool-call rows start open', async () => {
  setMoreDetail(true);
  const { host, done } = await mount(h(m.ChatView, chatProps({ messages: [reply] })));
  const reasoning = host.querySelector('[data-reasoning-toggle]');
  assert.equal(reasoning.getAttribute('aria-expanded'), 'true');
  assert.match(host.textContent, /then sales\./);
  const details = [...host.querySelectorAll('button[aria-expanded]')].find((b) => /Details/.test(b.textContent));
  assert.equal(details.getAttribute('aria-expanded'), 'true');
  // a toggle by hand still works both ways
  await act(() => click(reasoning));
  assert.equal(host.querySelector('[data-reasoning-toggle]').getAttribute('aria-expanded'), 'false');
  await act(() => click(host.querySelector('[data-reasoning-toggle]')));
  assert.equal(host.querySelector('[data-reasoning-toggle]').getAttribute('aria-expanded'), 'true');
  done();
});

const twoCalls = JSON.stringify([
  { id: 'c1', name: 'github__search', tool: 'search_code', server: 'github', arguments: { q: 'tent' }, result: 'Found 3', status: 'ok' },
  { id: 'c2', name: 'files__read', tool: 'read_file', server: 'files', arguments: { path: 'stock.csv' }, result: '12 rows', status: 'ok' },
]);
const list = (host) => host.querySelector('details[data-tool-calls]');
const rows = (host) => [...host.querySelectorAll('details[data-tool-calls] li details')];

test('ToolCallsList (Mira M1): the list folds to its "Used N tools" line by default; rows inside folded too', async () => {
  const off = await mount(h(m.ToolCallsList, { raw: twoCalls }));
  assert.equal(list(off.host).open, false, 'the list starts folded');
  const summary = list(off.host).querySelector(':scope > summary');
  assert.match(summary.textContent, /^Used 2 tools$/);
  assert.match(summary.className, /\bmin-h-11 sm:min-h-0\b/);
  assert.ok(summary.querySelector('svg.group-open\\/list\\:rotate-90'), 'a chevron that turns when open');
  assert.match(list(off.host).className, /\brounded-xl border\b/, 'folded, it keeps its bordered box');
  assert.ok(rows(off.host).every((r) => !r.open), 'rows folded');
  // a hand toggle works both ways
  list(off.host).open = true;
  await act(() => off.root.render(h(m.ToolCallsList, { raw: twoCalls })));
  assert.equal(list(off.host).open, true);
  list(off.host).open = false;
  await act(() => off.root.render(h(m.ToolCallsList, { raw: twoCalls })));
  assert.equal(list(off.host).open, false, 'a re-render keeps the person\'s choice');
  off.done();
});

test('ToolCallsList: Show more detail opens the list and its rows; a failed or denied call opens the list at the default', async () => {
  const failed = JSON.stringify([{ id: 'c1', name: 'github__search', tool: 'search_code', server: 'github', arguments: { q: 'x' }, result: 'boom', status: 'error' }, { id: 'c2', name: 'files__read', tool: 'read_file', status: 'ok', arguments: { p: 1 } }]);
  const bad = await mount(h(m.ToolCallsList, { raw: failed }));
  assert.equal(list(bad.host).open, true, 'a failed tool is never behind the fold');
  assert.ok(rows(bad.host).every((r) => !r.open), 'its rows stay as they are (folded)');
  bad.done();
  const denied = await mount(h(m.ToolCallsList, { raw: JSON.stringify([{ id: 'd', name: 'mail__send', tool: 'send_mail', status: 'denied' }]) }));
  assert.equal(list(denied.host).open, true);
  denied.done();

  setMoreDetail(true);
  const on = await mount(h(m.ToolCallsList, { raw: twoCalls }));
  assert.equal(list(on.host).open, true);
  assert.ok(rows(on.host).length === 2 && rows(on.host).every((r) => r.open), 'rows open');
  rows(on.host)[0].open = false;
  await act(() => on.root.render(h(m.ToolCallsList, { raw: twoCalls })));
  assert.equal(rows(on.host)[0].open, false, 'a closed row stays closed');
  on.done();
});

test('Rigel F1: an approval row in the composer band is not on screen, so the pointer shows for it', async () => {
  const { streamView, fullyVisible } = await loadBundled(`export { streamView, fullyVisible } from './src/approvalVisibility';`);
  const view = streamView({ top: 60, bottom: 900 }, 155);
  assert.deepEqual(view, { top: 60, bottom: 745 });
  assert.equal(fullyVisible({ top: 854, bottom: 890 }, view), false, 'buttons at view.bottom - 10 are under the composer');
  assert.equal(fullyVisible({ top: 748, bottom: 784 }, view), false, 'Rigel\'s 60 px case');
  assert.equal(fullyVisible({ top: 688, bottom: 724 }, view), true, 'pinned to the bottom they are above it');
  const src = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(src, /streamView\(el\.getBoundingClientRect\(\), composerRoomRef\.current\)/, 'the approval check measures against the band');
  assert.match(src, /scrollPaddingBottom: composerRoom \+ STREAM_CLEAR/, 'scrollIntoView (Go to the approval, the question card) clears the composer');
});

test('ReplyMeta: Details starts open with the setting, closed without; the summary line is unchanged', async () => {
  const props = { name: 'Wren', at: T, ranOn: 'Opus 5.5', children: h('p', null, 'steps here') };
  const off = await mount(h(m.ReplyMeta, props));
  const offBtn = off.host.querySelector('button[aria-expanded]');
  assert.equal(offBtn.getAttribute('aria-expanded'), 'false');
  const label = offBtn.textContent;
  off.done();
  setMoreDetail(true);
  const on = await mount(h(m.ReplyMeta, props));
  const onBtn = on.host.querySelector('button[aria-expanded]');
  assert.equal(onBtn.getAttribute('aria-expanded'), 'true');
  assert.match(on.host.textContent, /steps here/);
  await act(() => click(onBtn));
  assert.equal(on.host.querySelector('button[aria-expanded]').getAttribute('aria-expanded'), 'false');
  assert.equal(on.host.querySelector('button[aria-expanded]').textContent, label, 'same folded summary either way');
  on.done();
});

// ---- Hide chat ----

test('panel.ts: Hide chat is kept per space in localStorage, off to start', () => {
  const P = m.panel;
  assert.equal(P.savedChatHidden('spc_a'), false);
  P.saveChatHidden('spc_a', true);
  assert.equal(P.savedChatHidden('spc_a'), true);
  assert.equal(P.savedChatHidden('spc_b'), false, 'another space is its own');
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), '1');
  P.saveChatHidden('spc_a', false);
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), null);
});

test('ChatView: Hide chat gives the Panel the whole width, keeps the composer floating over it, and is remembered per space', async () => {
  const props = { isVmPaneOpen: true, messages: [{ id: 'm1', sender_role: 'user', sender_id: 'u', text: 'Count the tents', created_at: T }, { ...reply, reasoning_content: null, tool_calls: null }] };
  const a = await mount(h(m.ChatView, chatProps(props)));
  const btn = () => a.host.querySelector('[data-panel-enlarge]');
  assert.equal(btn().getAttribute('aria-label'), 'Hide chat');
  assert.equal(btn().getAttribute('data-panel-hide-chat'), 'shown');
  assert.equal(a.host.querySelector('[data-composer-float]').getAttribute('data-composer-float'), 'stream');
  assert.equal(a.host.querySelector('[data-reply-peek]'), null);
  await act(() => click(btn()));
  assert.equal(btn().getAttribute('aria-label'), 'Show chat');
  assert.equal(btn().textContent, 'Show chat');
  assert.match(a.host.querySelector('[data-panel]').className, /\babsolute inset-0\b/);
  assert.match(a.host.querySelector('[data-chat-header]').className, /^hidden /, 'the chat header steps aside');
  assert.equal(a.host.querySelector('[role="log"]').getAttribute('inert'), '', 'the stream behind is inert');
  assert.equal(a.host.querySelector('[data-composer-float]').getAttribute('data-composer-float'), 'over-panel');
  assert.ok(a.host.querySelector('textarea[data-composer]'), 'the composer is still there');
  const peek = a.host.querySelector('[data-reply-peek]');
  assert.ok(peek, 'the newest reply peeks above the composer');
  assert.match(peek.textContent, /Wren.*Show chat.*Denver is the one to watch\./);
  assert.equal(peek.hasAttribute('aria-label'), false, 'its name is its visible text');
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), '1');
  a.done();

  // the same space opens hidden again; another space doesn't
  const again = await mount(h(m.ChatView, chatProps(props)));
  assert.equal(again.host.querySelector('[data-panel-enlarge]').getAttribute('data-panel-hide-chat'), 'hidden');
  // the peek brings the chat back
  await act(() => click(again.host.querySelector('[data-reply-peek]')));
  assert.equal(again.host.querySelector('[data-panel-enlarge]').getAttribute('data-panel-hide-chat'), 'shown');
  assert.doesNotMatch(again.host.querySelector('[data-chat-header]').className, /^hidden /);
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), null);
  again.done();

  localStorage.setItem('kwant.chatHidden.spc_a', '1');
  const other = await mount(h(m.ChatView, chatProps({ ...props, spaceId: 'spc_b' })));
  assert.equal(other.host.querySelector('[data-panel-enlarge]').getAttribute('data-panel-hide-chat'), 'shown');
  other.done();
});

test('Hide chat: only while the Panel is open; Esc shows the chat first (focus stays on the button), Close shows it too', async () => {
  localStorage.setItem('kwant.chatHidden.spc_a', '1');
  const closed = await mount(h(m.ChatView, chatProps({ isVmPaneOpen: false })));
  assert.equal(closed.host.querySelector('[data-panel-enlarge]'), null, 'no Hide chat without the Panel');
  assert.doesNotMatch(closed.host.querySelector('[data-chat-header]').className, /^hidden /, 'a remembered hide never hides a chat with no Panel');
  closed.done();

  let open = true;
  let view;
  const props = () => chatProps({ isVmPaneOpen: open, onToggleVmPane: () => { open = !open; view.root.render(h(m.ChatView, props())); } });
  view = await mount(h(m.ChatView, props()));
  const btn = view.host.querySelector('[data-panel-enlarge]');
  assert.equal(btn.getAttribute('data-panel-hide-chat'), 'hidden');
  btn.focus();
  await act(() => key(btn, 'Escape'));
  assert.equal(view.host.querySelector('[data-panel-enlarge]').getAttribute('data-panel-hide-chat'), 'shown', 'Esc shows the chat');
  assert.equal(document.activeElement, view.host.querySelector('[data-panel-enlarge]'));
  // hide again, then Close: the chat is back, nothing stays hidden for the next open, focus on the header's toggle
  await act(() => click(view.host.querySelector('[data-panel-enlarge]')));
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), '1');
  await act(() => click(view.host.querySelector('[data-panel-close]')));
  assert.equal(view.host.querySelector('[data-panel]'), null);
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), null);
  assert.doesNotMatch(view.host.querySelector('[data-chat-header]').className, /^hidden /);
  assert.equal(document.activeElement?.getAttribute('aria-label'), 'Panel', 'focus back on the Panel toggle');
  view.done();
});

test('Rigel N1: the Panel closed from outside (a bot\'s browser closing) clears Hide chat; starting closed keeps it', async () => {
  localStorage.setItem('kwant.chatHidden.spc_a', '1');
  const view = await mount(h(m.ChatView, chatProps({ isVmPaneOpen: false })));
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), '1', 'a reload starts closed: the choice is kept');
  await act(() => view.root.render(h(m.ChatView, chatProps({ isVmPaneOpen: true }))));
  assert.equal(view.host.querySelector('[data-panel-enlarge]').getAttribute('data-panel-hide-chat'), 'hidden');
  await act(() => view.root.render(h(m.ChatView, chatProps({ isVmPaneOpen: false }))));
  assert.equal(localStorage.getItem('kwant.chatHidden.spc_a'), null, 'closed from outside: cleared');
  await act(() => view.root.render(h(m.ChatView, chatProps({ isVmPaneOpen: true }))));
  assert.equal(view.host.querySelector('[data-panel-enlarge]').getAttribute('data-panel-hide-chat'), 'shown', 'the next open is beside the chat');
  view.done();
});

// ---- The composer: floating card, same keyboard paths ----

test('the composer is one floating frosted card over the stream; the stream is padded by its measured height', async () => {
  const { host, done } = await mount(h(m.ChatView, chatProps({ messages: [reply] })));
  const wrap = host.querySelector('[data-composer-float]');
  assert.match(wrap.className, /\babsolute inset-x-0 bottom-0\b/);
  assert.match(wrap.className, /\bpointer-events-none\b/);
  const form = host.querySelector('[data-composer-form]');
  assert.match(form.className, /\bkw-composer\b/);
  assert.match(form.className, /\bbg-glass\b/);
  assert.match(form.className, /\brounded-2xl\b/);
  assert.match(host.querySelector('textarea[data-composer]').className, /\btext-body\b/, 'body text 16 (D5)');
  const log = host.querySelector('[role="log"]');
  assert.equal(log.style.paddingBottom, `${Number(log.getAttribute('data-composer-room')) + 16}px`);
  done();
  const css = readFileSync(new URL('../src/styles/stream.css', import.meta.url), 'utf8');
  assert.match(css, /\.kw-composer \{[^}]*backdrop-filter: var\(--kw-glass-backdrop\)/, 'blur from the glass token (off with data-blur="off")');
  assert.match(css, /\.kw-composer \{[^}]*var\(--kw-ease-pop\)/, 'the pop easing');
  assert.match(css, /\[data-motion="reduce"\] \.kw-composer[^{]*\{ transition: none; transform: none; \}/, 'none with reduce motion');
});

test('Enter sends, Shift+Enter does not; @ opens the member list; / then Tab makes /idea; Stop stops', async () => {
  const sent = [];
  let stopped = 0;
  const props = (over = {}) => chatProps({ onSendMessage: (text) => { sent.push(text); return true; }, onCancelDiscussion: () => stopped++, ...over });
  const v = await mount(h(m.ChatView, props()));
  const ta = () => v.host.querySelector('textarea[data-composer]');
  await act(() => type(ta(), 'Count the tents'));
  await act(() => key(ta(), 'Enter', { shiftKey: true }));
  assert.deepEqual(sent, [], 'Shift+Enter is a new line');
  await act(() => key(ta(), 'Enter'));
  assert.deepEqual(sent, ['Count the tents']);

  await act(() => type(ta(), '@'));
  assert.ok(v.host.querySelector('#kw-mention-list'), '@ opens the member list');
  // a11y-pass (#1892): the field is a named textbox, not a combobox, so it points at the open list with aria-controls.
  assert.equal(ta().getAttribute('aria-controls'), 'kw-mention-list');
  assert.equal(ta().getAttribute('aria-expanded'), null);
  await act(() => key(ta(), 'Escape'));
  assert.equal(v.host.querySelector('#kw-mention-list'), null);

  await act(() => type(ta(), '/'));
  assert.ok(v.host.querySelector('[data-slash-popover]'), '/ offers /idea');
  await act(() => key(ta(), 'Tab'));
  assert.equal(ta().value, '/idea ');
  assert.ok(v.host.querySelector('[data-idea-hint]'), 'the idea line shows');

  await act(() => v.root.render(h(m.ChatView, props({ isStreaming: true }))));
  const stop = v.host.querySelector('button[aria-label="Stop"]');
  assert.ok(stop, 'Stop is in the composer while a reply streams');
  await act(() => click(stop));
  assert.equal(stopped, 1);
  v.done();
});

test('wiring: the stream reads the setting from the appearance store, with no second store', () => {
  const src = readFileSync(new URL('../src/moreDetail.ts', import.meta.url), 'utf8');
  assert.match(src, /from '\.\/appearance'/);
  assert.doesNotMatch(src, /localStorage\.setItem/);
  const chat = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(chat, /openThoughts\[msg\.id\] \?\? moreDetail/);
  // live-steps-keep-open: the steps row also lands open when the person had the turn's live steps open
  assert.match(chat, /defaultOpen=\{moreDetail \|\| \(landedSteps\?\.id === msg\.id && landedSteps\.open\)\}/);
});
