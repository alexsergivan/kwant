// new-look-panel B2b (autonomy/new-look-panel/brief.md): the right Panel on desktop. Its width (per space, 320 px to
// 60% of the window, a keyboard separator), its tabs (Browser, Terminal, Files, Side tasks), Enlarge, Esc and focus
// back to the toggle; Logins as a sub-view of Browser (an old `vault` tab maps to it); the Side tasks tab with the
// thread bar's list plus Stop and Archive; the Files tab newest first; no thread bar on desktop; the B2a carry-overs.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
let phoneNow = false;
g.window.matchMedia = (q) => ({ matches: /max-width/.test(q) ? phoneNow : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.fetch = dom.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.WebSocket = g.window.WebSocket = class { static OPEN = 1; constructor() { this.readyState = 0; } send() {} close() {} };
Object.defineProperty(window, 'innerWidth', { value: 1440, configurable: true, writable: true });

const m = await loadBundled(`
  export * as panel from './src/panel';
  export { Panel } from './src/components/Panel';
  export { PanelFiles, PanelSideTasks } from './src/components/PanelTabs';
  export { VirtualMachinePane } from './src/components/VirtualMachinePane';
  export { ChatView } from './src/components/ChatView';
  export { WorkingMonitor } from './src/components/WorkingMonitor';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement, useState, createRef } from 'react';
`);
const h = m.createElement;
const P = m.panel;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
const act = async (fn) => { m.flushSync(fn); await new Promise((r) => setTimeout(r, 0)); };
// A state update made after an awaited handler (a failed Archive, a finished New side task) is rendered on React's
// scheduler task, which in Node can run before or after act's setTimeout(0). Wait for it, bounded, then assert as before.
const until = async (ready, what, ms = 2000) => {
  const end = Date.now() + ms;
  while (!ready()) {
    if (Date.now() > end) throw new Error(`timed out after ${ms} ms waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 5));
  }
};
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const key = (el, k) => el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
const click = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));

// ---- panel.ts ----

test('width: 320 px to 60% of the window, kept per space in localStorage, 384 to start', () => {
  assert.equal(P.panelMax(1440), 864);
  assert.equal(P.panelMax(400), 320, 'never under the minimum');
  assert.equal(P.clampPanelWidth(100, 1440), 320);
  assert.equal(P.clampPanelWidth(2000, 1440), 864);
  assert.equal(P.clampPanelWidth(NaN, 1440), 384);
  localStorage.clear();
  assert.equal(P.savedPanelWidth('spc_a'), 384);
  P.savePanelWidth('spc_a', 512.4);
  assert.equal(P.savedPanelWidth('spc_a'), 512);
  assert.equal(P.savedPanelWidth('spc_b'), 384, 'another space keeps its own');
  assert.equal(localStorage.getItem('kwant.panelWidth.spc_a'), '512');
});

test('view: an old saved `vault` tab opens as Browser › Logins; terminal stays; a kept view wins', () => {
  assert.deepEqual(P.chosenPanelView('k1', 'vault'), { tab: 'browser', logins: true });
  assert.deepEqual(P.chosenPanelView('k2', 'terminal'), { tab: 'terminal', logins: false });
  assert.deepEqual(P.chosenPanelView('k3'), { tab: 'browser', logins: false });
  P.rememberPanelView('k1', { tab: 'files', logins: false });
  assert.deepEqual(P.chosenPanelView('k1', 'vault'), { tab: 'files', logins: false });
  assert.equal(P.shownTab('sidetasks', ['browser', 'terminal', 'files']), 'browser', 'no Side tasks outside a bot chat');
  assert.equal(P.shownTab('files', ['browser', 'terminal', 'files']), 'files');
});

test('files: newest first, each file once, point picks left out, "you" for the person', () => {
  const meta = (...files) => JSON.stringify({ attachments: files });
  const U = { a: '00000000-0000-4000-8000-00000000000a', b: '00000000-0000-4000-8000-00000000000b', pick: '00000000-0000-4000-8000-0000000000cc' };
  const f = (id, over = {}) => ({ id: U[id], name: `${id}.txt`, mime: 'text/plain', size: 10, ...over });
  const msgs = [
    { id: 'm1', sender_role: 'user', meta: meta(f('a')), created_at: '2026-12-04T09:00:00Z' },
    { id: 'm2', sender_role: 'assistant', sender_id: 'wren', meta: meta(f('b'), f('pick', { point: { n: 1, of: 1, width: 10, height: 10 } })), created_at: '2026-12-04T09:05:00Z' },
    { id: 'm3', sender_role: 'assistant', sender_id: 'wren', meta: null },
    { id: 'm4', sender_role: 'assistant', sender_id: 'wren', meta: meta(f('a')), created_at: '2026-12-04T09:10:00Z' },
  ];
  const out = P.chatFiles(msgs, () => 'Wren');
  assert.deepEqual(out.map((x) => x.file.name), ['a.txt', 'b.txt'], 'a shared again shows at its newest; the pick is not a file');
  assert.equal(out[0].from, 'Wren');
  assert.equal(out[0].messageId, 'm4');
  assert.equal(P.chatFiles([msgs[0]], () => 'x')[0].from, 'you');
});

// ---- the Panel frame ----

const Host = ({ initial = 'browser', tabs = ['browser', 'terminal', 'files', 'sidetasks'], onClose = noop, toggleRef, focusRequest = 0 }) => {
  const [tab, setTab] = m.useState(initial);
  return h(m.Panel, { space: 'spc_t', tabs, tab, onTab: setTab, onClose, toggleRef, focusRequest }, h('p', { 'data-body': tab }, tab));
};

test('handle: a keyboard separator with its value; arrows resize by 16 px, Home/End to the ends, the width is kept', async () => {
  localStorage.clear();
  const { host, done } = await mount(h(Host, {}));
  const sep = host.querySelector('[role="separator"]');
  assert.equal(sep.getAttribute('aria-orientation'), 'vertical');
  assert.equal(sep.getAttribute('tabindex'), '0');
  assert.equal(sep.getAttribute('aria-valuenow'), '384');
  assert.equal(sep.getAttribute('aria-valuemin'), '320');
  assert.equal(sep.getAttribute('aria-valuemax'), '864');
  await act(() => key(sep, 'ArrowLeft'));
  assert.equal(sep.getAttribute('aria-valuenow'), '400', 'left makes it wider (the handle is on the left edge)');
  await act(() => key(sep, 'ArrowRight'));
  await act(() => key(sep, 'ArrowRight'));
  assert.equal(sep.getAttribute('aria-valuenow'), '368');
  assert.equal(host.querySelector('[data-panel]').style.width, '368px');
  await act(() => key(sep, 'Home'));
  assert.equal(sep.getAttribute('aria-valuenow'), '320');
  await act(() => key(sep, 'ArrowRight'));
  assert.equal(sep.getAttribute('aria-valuenow'), '320', 'never under 320');
  await act(() => key(sep, 'End'));
  assert.equal(sep.getAttribute('aria-valuenow'), '864', '60% of 1440');
  assert.equal(localStorage.getItem('kwant.panelWidth.spc_t'), '864', 'kept for this space');
  done();
  const again = await mount(h(Host, {}));
  assert.equal(again.host.querySelector('[role="separator"]').getAttribute('aria-valuenow'), '864', 'the next open starts there');
  again.done();
});

test('tabs: a tablist with roving focus; arrows, Home and End move and pick; only the open tab shows its label', async () => {
  const { host, done } = await mount(h(Host, {}));
  const tabs = () => [...host.querySelectorAll('[role="tab"]')];
  assert.deepEqual(tabs().map((t) => t.getAttribute('aria-label')), ['Browser', 'Terminal', 'Files', 'Side tasks']);
  assert.deepEqual(tabs().map((t) => t.getAttribute('tabindex')), ['0', '-1', '-1', '-1']);
  assert.equal(tabs()[0].textContent, 'Browser');
  assert.equal(tabs()[1].textContent, '', 'icon only when not open');
  const panel = host.querySelector('[role="tabpanel"]');
  assert.equal(panel.getAttribute('aria-labelledby'), tabs()[0].id);
  await act(() => key(tabs()[0], 'ArrowRight'));
  assert.equal(host.querySelector('[data-body]').getAttribute('data-body'), 'terminal');
  assert.equal(document.activeElement, tabs()[1], 'focus follows');
  await act(() => key(tabs()[1], 'End'));
  assert.equal(host.querySelector('[data-panel]').getAttribute('data-panel-tab'), 'sidetasks');
  await act(() => key(tabs()[3], 'ArrowRight'));
  assert.equal(host.querySelector('[data-panel]').getAttribute('data-panel-tab'), 'browser', 'wraps around');
  await act(() => click(tabs()[2]));
  assert.equal(tabs()[2].getAttribute('aria-selected'), 'true');
  assert.equal(tabs()[2].textContent, 'Files');
  done();
});

test('Enlarge takes the whole width (no handle); Esc leaves Enlarge first, then closes and focus goes back to the toggle', async () => {
  const toggle = document.createElement('button');
  document.body.append(toggle);
  const toggleRef = { current: toggle };
  let closed = 0;
  const { host, done } = await mount(h(Host, { toggleRef, onClose: () => closed++ }));
  const root = host.querySelector('[data-panel]');
  const big = host.querySelector('[data-panel-enlarge]');
  assert.equal(big.getAttribute('data-panel-hide-chat'), 'shown');
  await act(() => click(big));
  assert.equal(big.getAttribute('data-panel-hide-chat'), 'hidden');
  assert.match(root.className, /\babsolute inset-0\b/);
  assert.equal(host.querySelector('[role="separator"]'), null, 'nothing to drag when it is full width');
  await act(() => key(host.querySelector('[role="tab"]'), 'Escape'));
  assert.equal(big.getAttribute('data-panel-hide-chat'), 'shown', 'Esc leaves Enlarge first');
  assert.equal(closed, 0);
  await act(() => key(host.querySelector('[role="tab"]'), 'Escape'));
  assert.equal(closed, 1);
  assert.equal(document.activeElement, toggle, 'focus back on the toggle');
  done();
  const second = await mount(h(Host, { toggleRef, onClose: () => closed++ }));
  await act(() => click(second.host.querySelector('[data-panel-close]')));
  assert.equal(closed, 2);
  assert.equal(document.activeElement, toggle);
  second.done();
  toggle.remove();
});

test('Esc inside something of the pane that has its own Esc (an open menu, the enlarged page) leaves the Panel alone', async () => {
  let closed = 0;
  const Inner = () => h(m.Panel, { tabs: ['browser'], tab: 'browser', onTab: noop, onClose: () => closed++ }, h('button', { 'aria-haspopup': 'menu', 'aria-expanded': 'true', 'data-menu': '' }, 'menu'));
  const { host, done } = await mount(h(Inner));
  await act(() => key(host.querySelector('[data-menu]'), 'Escape'));
  assert.equal(closed, 0);
  done();
});

test('an open disclosure (Archived) is not a menu: Esc still closes the Panel', async () => {
  let closed = 0;
  const Inner = () => h(m.Panel, { tabs: ['sidetasks'], tab: 'sidetasks', onTab: noop, onClose: () => closed++ }, h('button', { 'aria-expanded': 'true', 'data-disclosure': '' }, 'Archived'));
  const { host, done } = await mount(h(Inner));
  await act(() => key(host.querySelector('[data-disclosure]'), 'Escape'));
  assert.equal(closed, 1);
  done();
});

test('opening from the toggle moves focus to the open tab', async () => {
  const { host, done } = await mount(h(Host, { initial: 'files', focusRequest: 1 }));
  assert.equal(document.activeElement, host.querySelector('[data-panel-tabbtn="files"]'));
  done();
});

// ---- the bot computer inside the Panel: Logins is a sub-view of Browser ----

test('embedded pane: no tabs or Close of its own; a Logins button on Browser and a back arrow in Logins', async () => {
  const views = [];
  const pane = (view) => h(m.VirtualMachinePane, { isOpen: true, onClose: noop, teamId: 'k-pane', teamName: 'Wren', embedded: { ...view, onView: (v) => views.push(v) } });
  const browser = await mount(pane({ tab: 'browser', logins: false }));
  const b = browser.host;
  assert.ok(b.querySelector('[data-vm-embedded]'));
  assert.doesNotMatch(b.querySelector('[data-vm-pane]').className, /\bw-96\b/, 'the Panel gives the width');
  assert.equal([...b.querySelectorAll('button')].filter((x) => ['Browser', 'Terminal'].includes(x.textContent.trim())).length, 0, 'no tab row of its own');
  assert.equal(b.querySelector('button[aria-label="Close"]'), null, 'the Panel has the one Close');
  const logins = b.querySelector('[data-pane-logins]');
  assert.ok(logins, 'Logins in the browser toolbar');
  await act(() => click(logins));
  assert.deepEqual(views.at(-1), { tab: 'browser', logins: true });
  browser.done();

  const vault = await mount(pane({ tab: 'browser', logins: true }));
  assert.equal(vault.host.querySelector('[data-pane-logins]'), null);
  const back = vault.host.querySelector('[aria-label="Back to Browser"]');
  assert.ok(back);
  await act(() => click(back));
  assert.deepEqual(views.at(-1), { tab: 'browser', logins: false });
  vault.done();

  const term = await mount(pane({ tab: 'terminal', logins: false }));
  assert.match(term.host.textContent, /No commands executed in container yet/);
  assert.equal(term.host.querySelector('[data-pane-logins]'), null, 'Logins belongs to Browser');
  term.done();
});

// ---- Side tasks ----

const thread = (id, over = {}) => ({ id, kwant_id: 'wren', title: `Task ${id}`, kind: 'chat', team_id: null, created_by: 'user', archived: false, created_at: '2026-12-04T09:00:00Z', updated_at: '2026-12-04T09:00:00Z', delegation: null, ...over });
const sideProps = (over = {}) => ({
  kwantName: 'Wren', threads: [thread('a', { delegation: { id: 'd', status: 'running' }, kind: 'delegation' }), thread('b'), thread('z', { archived: true })],
  error: null, openThreadId: 'b', turns: {}, awaiting: new Set(), directBadge: null, openWriting: false, showArchived: false,
  onToggleArchived: noop, onOpenDirect: noop, onOpenThread: noop, onNewThread: async () => {}, onRetry: noop, onStop: async () => {}, onArchive: async () => {},
  ...over,
});

test('Side tasks: Direct chat, each thread with its state, Stop only while it runs, Archive; the same handlers', async () => {
  const calls = [];
  const props = sideProps({
    onOpenThread: (t) => calls.push(['open', t.id]),
    onOpenDirect: () => calls.push(['direct']),
    onNewThread: async () => { calls.push(['new']); },
    onStop: async (t) => { calls.push(['stop', t.id]); },
    onArchive: async (t, a) => { calls.push(['archive', t.id, a]); },
    onToggleArchived: () => calls.push(['archived']),
  });
  const { host, done } = await mount(h(m.PanelSideTasks, props));
  assert.match(host.textContent, /Separate conversations with Wren that run next to this one\./);
  assert.deepEqual([...host.querySelectorAll('[data-side-task]')].map((r) => r.getAttribute('data-side-task')), ['a', 'b'], 'archived ones wait behind the disclosure');
  assert.equal(host.querySelector('[data-side-task="b"] [aria-current="page"]') !== null, true, 'the open one is marked');
  assert.ok(host.querySelector('[data-side-task="a"] [data-side-task-stop]'), 'a running task has Stop');
  assert.equal(host.querySelector('[data-side-task="b"] [data-side-task-stop]'), null, 'an idle one has none');
  assert.equal(host.querySelector('[data-side-task="a"] [data-side-task-stop]').getAttribute('aria-label'), 'Stop Task a');
  await act(() => click(host.querySelector('[data-side-task="a"] [data-side-task-stop]')));
  await act(() => click(host.querySelector('[data-side-task="b"] [data-side-task-archive]')));
  await act(() => click(host.querySelector('[data-side-task="b"] button')));
  await act(() => click(host.querySelector('[data-side-task-direct]')));
  await act(() => click(host.querySelector('[data-side-task-new]')));
  const arch = host.querySelector('[data-side-task-archived]');
  assert.equal(arch.getAttribute('aria-expanded'), 'false');
  assert.match(arch.textContent, /Archived\s*1/);
  await act(() => click(arch));
  assert.deepEqual(calls, [['stop', 'a'], ['archive', 'b', true], ['open', 'b'], ['direct'], ['new'], ['archived']]);
  done();
  const open = await mount(h(m.PanelSideTasks, sideProps({ showArchived: true })));
  const z = open.host.querySelector('[data-side-task="z"] [data-side-task-archive]');
  assert.equal(z.getAttribute('aria-label'), 'Unarchive Task z');
  open.done();
});

test('Side tasks: an action that fails says why on its row; loading, error with Retry, and the empty state', async () => {
  const { host, done } = await mount(h(m.PanelSideTasks, sideProps({ onArchive: async () => "Couldn't archive it." })));
  await act(() => click(host.querySelector('[data-side-task="b"] [data-side-task-archive]')));
  await until(() => host.querySelector('[data-side-task="b"] [role="alert"]'), 'the failed Archive alert');
  assert.equal(host.querySelector('[data-side-task="b"] [role="alert"]').textContent, "Couldn't archive it.");
  done();
  const html = (over) => m.renderToStaticMarkup(h(m.PanelSideTasks, sideProps(over)));
  assert.match(html({ threads: undefined }), /Loading side tasks…/);
  assert.match(html({ threads: undefined, error: 'x' }), /Couldn&#x27;t load side tasks\.[\s\S]*Retry/);
  const empty = html({ threads: [] });
  assert.match(empty, /No side tasks yet/);
  assert.match(empty, /data-glyph="list"/, 'the kit pixel glyph');
  assert.match(empty, /Direct chat/, 'Direct chat is always there');
});

// ---- Files ----

test('Files: Keep files at the top, newest first, open and download per file, an empty state', () => {
  const files = [
    { file: { id: 'f2', name: 'menu.pdf', mime: 'application/pdf', size: 43008 }, from: 'Wren', at: '2026-12-04T09:10:00Z', messageId: 'm2' },
    { file: { id: 'f1', name: 'shot.png', mime: 'image/png', size: 2048 }, from: 'you', at: '2026-12-04T09:00:00Z', messageId: 'm1' },
  ];
  const html = m.renderToStaticMarkup(h(m.PanelFiles, { files, bot: 'Wren', canKeep: true }));
  assert.ok(html.indexOf('Keep files for Wren') < html.indexOf('In this chat'), 'Keep files first');
  assert.ok(html.indexOf('menu.pdf') < html.indexOf('shot.png'), 'in the order given (newest first)');
  assert.match(html, /href="\/api\/attachments\/f2[^"]*"[^>]*target="_blank"/);
  assert.match(html, /aria-label="Download menu.pdf"/);
  assert.match(html, /from you/);
  assert.match(html, /Wren made it/);
  const none = m.renderToStaticMarkup(h(m.PanelFiles, { files: [], bot: null, canKeep: false }));
  assert.match(none, /No files here yet/);
  assert.match(none, /data-glyph="folder"/);
  assert.doesNotMatch(none, /Keep files/, 'no Keep outside the person’s own space');
});

// ---- ChatView: the toggle, the Panel host, the phone ----

const T0 = Date.parse('2026-12-04T09:00:00Z');
const chatProps = (over = {}) =>
  new Proxy(
    { title: 'Wren', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [], teams: [], canRun: true, teamId: 'k-chat', spaceId: 'spc_c', ...over },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );

test('ChatView desktop: one Panel toggle ("Panel", pressed when open); open, it is the Panel with Side tasks only in a bot chat', () => {
  phoneNow = false;
  const closed = m.renderToStaticMarkup(h(m.ChatView, chatProps({ isVmPaneOpen: false })));
  assert.match(closed, /aria-label="Panel"[^>]*aria-pressed="false"|aria-pressed="false"[^>]*aria-label="Panel"/);
  assert.doesNotMatch(closed, /aria-label="Bot browser"/);
  assert.doesNotMatch(closed, /data-panel=""/);
  const open = m.renderToStaticMarkup(h(m.ChatView, chatProps({ isVmPaneOpen: true, sideTasks: sideProps() })));
  assert.match(open, /data-panel=""/);
  assert.match(open, /data-panel-tabbtn="sidetasks"/);
  assert.match(open, /data-vm-embedded=""/, 'Browser shows the bot computer inside the Panel');
  const team = m.renderToStaticMarkup(h(m.ChatView, chatProps({ isVmPaneOpen: true })));
  assert.doesNotMatch(team, /data-panel-tabbtn="sidetasks"/, 'no Side tasks outside a bot chat');
  assert.match(team, /data-panel-tabbtn="files"/);
});

test('ChatView phone: the bottom sheet as before, its own Logins tab, and the old toggle name', () => {
  phoneNow = true;
  try {
    const html = m.renderToStaticMarkup(h(m.ChatView, chatProps({ isVmPaneOpen: true, sideTasks: sideProps() })));
    assert.doesNotMatch(html, /data-panel=""/);
    assert.match(html, /data-vm-pane=""/);
    assert.doesNotMatch(html, /data-vm-embedded/);
    assert.match(html, /aria-label="Bot browser"/);
    assert.match(html, /<span>Logins<\/span>/);
  } finally {
    phoneNow = false;
  }
});

// ---- App: the thread bar went into the Panel ----

test('App: no ThreadBar above the chat; Side tasks gets the thread bar props plus the thread header’s Stop and Archive', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.doesNotMatch(app, /<ThreadBar\b/, 'gone from desktop');
  assert.match(app, /<ThreadPicker \{\.\.\.threadBarProps\} \/>/, 'the phone keeps its picker until B3');
  assert.match(app, /onStop: \(t: Thread\) => handleStopThread\(t\)/);
  assert.match(app, /onArchive: \(t: Thread, archived: boolean\) => handleArchiveThread\(t, archived\)/);
  assert.match(app, /sideTasks=\{sideTasks\}/);
  assert.match(app, /vmOpenedByBot=\{paneOpenedBy\?\.by === 'bot'\}/);
  assert.match(app, /<ThreadHeader[\s\S]*onStop=\{\(\) => handleStopThread\(shownThread\)\}/, 'the open thread keeps its header Stop');
});

// ---- B2a carry-overs ----

test('carry-overs: Stop in Running now has a steady width; a busy bot with no turn yet says it has not started', () => {
  const rows = [{ kwant: { id: 'w', name: 'Wren', avatar_sprite: 'mouse' }, line: 'Working', since: T0 }];
  const html = m.renderToStaticMarkup(h(m.WorkingMonitor, { rows, onOpen: noop, onStop: noop, now: () => T0 }));
  assert.ok(html.length > 0);
  const src = readFileSync(new URL('../src/components/WorkingMonitor.tsx', import.meta.url), 'utf8');
  assert.match(src, /min-w-\[5\.5rem\] justify-center[^"]*border-bad\/30/, 'Mira: Stop does not jump between Stop and Stopping…');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.doesNotMatch(app, /its reply has already ended/);
  assert.match(app, /if \(!t\) return "Couldn't stop it yet: its reply hasn't started\. Try again in a moment\.";/);
});

// ---- Rework (Rigel S1, N1, N2): focus never falls to the page when a Panel control removes itself ----

// Pointer 1 is the mouse in jsdom: setPointerCapture refuses any other
const pointer = (el, type, clientX) => el.dispatchEvent(new window.PointerEvent(type, { bubbles: true, cancelable: true, clientX, pointerId: 1 }));

test('S1 Logins: Enter on Logins puts focus on "← Browser"; back puts it on Logins again; a remembered view does not grab focus', async () => {
  const PaneHost = ({ logins = false }) => {
    const [view, setView] = m.useState({ tab: 'browser', logins });
    return h(m.VirtualMachinePane, { isOpen: true, onClose: noop, teamId: 'k-focus', teamName: 'Wren', embedded: { ...view, onView: setView } });
  };
  const { host, done } = await mount(h(PaneHost, {}));
  const logins = host.querySelector('[data-pane-logins]');
  logins.focus();
  await act(() => click(logins));
  const back = host.querySelector('[aria-label="Back to Browser"]');
  assert.ok(back, 'the sub-view opened');
  assert.equal(document.activeElement, back, 'focus on the back button, not BODY');
  await act(() => click(back));
  const again = host.querySelector('[data-pane-logins]');
  assert.ok(again);
  assert.equal(document.activeElement, again, 'focus back on Logins');
  done();
  document.body.focus();
  const opened = await mount(h(PaneHost, { logins: true }));
  assert.notEqual(document.activeElement, opened.host.querySelector('[aria-label="Back to Browser"]'), 'opening on Logins leaves focus where it was');
  opened.done();
});

test('S1 New side task: stays focusable while "Starting…" (aria-disabled, not disabled) and a second press does nothing', async () => {
  let finish;
  let calls = 0;
  const { host, done } = await mount(h(m.PanelSideTasks, sideProps({ onNewThread: () => { calls++; return new Promise((r) => { finish = r; }); } })));
  const btn = host.querySelector('[data-side-task-new]');
  btn.focus();
  await act(() => click(btn));
  assert.match(btn.textContent, /Starting…/);
  assert.equal(btn.hasAttribute('disabled'), false, 'a disabled button would drop focus');
  assert.equal(btn.getAttribute('aria-disabled'), 'true');
  assert.equal(document.activeElement, btn);
  await act(() => click(btn));
  assert.equal(calls, 1, 'busy: no second thread');
  await act(() => finish());
  await until(() => /New side task/.test(btn.textContent), 'New side task to finish');
  assert.match(btn.textContent, /New side task/);
  assert.equal(btn.hasAttribute('aria-disabled'), false);
  assert.equal(document.activeElement, btn, 'still on the button when it is done');
  done();
});

const SideHost = ({ start, fail = false, showArchived = false }) => {
  const [threads, setThreads] = m.useState(start);
  return h(m.PanelSideTasks, sideProps({
    threads, showArchived, openThreadId: null,
    onArchive: async (t, archived) => {
      if (fail) return "Couldn't archive it.";
      setThreads((all) => all.map((x) => (x.id === t.id ? { ...x, archived } : x)));
    },
  }));
};
const openBtn = (host, id) => host.querySelector(`[data-side-task="${id}"] [data-side-task-open]`);
const archiveBtn = (host, id) => host.querySelector(`[data-side-task="${id}"] [data-side-task-archive]`);

test('S1 Archive: focus goes to the row that took its place, then the one before it, then the Archived disclosure', async () => {
  const t = (id, mins) => thread(id, { updated_at: `2026-12-04T09:${mins}:00Z` });
  const { host, done } = await mount(h(SideHost, { start: [t('a', 30), t('b', 20), t('c', 10)] }));
  assert.deepEqual([...host.querySelectorAll('[data-side-task]')].map((r) => r.dataset.sideTask), ['a', 'b', 'c']);
  archiveBtn(host, 'a').focus();
  await act(() => click(archiveBtn(host, 'a')));
  assert.equal(host.querySelector('[data-side-task="a"]'), null, 'the row left the list');
  assert.equal(document.activeElement, openBtn(host, 'b'), 'the next row');
  archiveBtn(host, 'c').focus();
  await act(() => click(archiveBtn(host, 'c')));
  assert.equal(document.activeElement, openBtn(host, 'b'), 'the last row goes: the one before it');
  archiveBtn(host, 'b').focus();
  await act(() => click(archiveBtn(host, 'b')));
  assert.equal(document.activeElement, host.querySelector('[data-side-task-archived]'), 'no rows left: the Archived disclosure');
  done();
});

test('S1 Unarchive the last archived row: focus goes to Direct chat; a failed Archive keeps focus on its button', async () => {
  const { host, done } = await mount(h(SideHost, { start: [thread('z', { archived: true })], showArchived: true }));
  archiveBtn(host, 'z').focus();
  await act(() => click(archiveBtn(host, 'z')));
  assert.equal(host.querySelector('[data-side-task-archived]'), null);
  assert.ok(openBtn(host, 'z'), 'back in the active list');
  assert.equal(document.activeElement, host.querySelector('[data-side-task-direct]'), 'Archived is empty and gone: Direct chat');
  done();
  const failing = await mount(h(SideHost, { start: [thread('a'), thread('b')], fail: true }));
  const btn = archiveBtn(failing.host, 'a');
  btn.focus();
  await act(() => click(btn));
  await until(() => failing.host.querySelector('[data-side-task="a"] [role="alert"]'), 'the failed Archive alert');
  assert.equal(btn.hasAttribute('disabled'), false);
  assert.equal(document.activeElement, btn, 'the row stayed, and so did focus');
  assert.match(failing.host.querySelector('[data-side-task="a"] [role="alert"]').textContent, /Couldn't archive it\./);
  failing.done();
});

test('S1 Stop: when the work stops and Stop goes away, focus moves to Archive on the same row', async () => {
  let setRunning;
  const StopHost = () => {
    const [running, set] = m.useState(true);
    setRunning = set;
    const a = running ? thread('a', { kind: 'delegation', delegation: { id: 'd', status: 'running' } }) : thread('a', { kind: 'delegation', delegation: { id: 'd', status: 'done' } });
    return h(m.PanelSideTasks, sideProps({ threads: [a], openThreadId: null }));
  };
  const { host, done } = await mount(h(StopHost));
  const stop = host.querySelector('[data-side-task="a"] [data-side-task-stop]');
  assert.ok(stop);
  stop.focus();
  await act(() => click(stop));
  assert.equal(stop.hasAttribute('disabled'), false);
  assert.equal(document.activeElement, stop, 'still focused while it stops');
  await act(() => setRunning(false));
  assert.equal(host.querySelector('[data-side-task-stop]'), null);
  assert.equal(document.activeElement, archiveBtn(host, 'a'));
  done();
});

test('N1: a plain click on the handle keeps the saved width; a real drag saves it', async () => {
  localStorage.clear();
  localStorage.setItem('kwant.panelWidth.spc_t', '864');
  window.innerWidth = 1300;
  try {
    const { host, done } = await mount(h(Host, {}));
    const sep = host.querySelector('[role="separator"]');
    assert.equal(sep.getAttribute('aria-valuenow'), '780', 'clamped to 60% of 1300 on screen');
    await act(() => pointer(sep, 'pointerdown', 500));
    await act(() => pointer(sep, 'pointerup', 500));
    assert.equal(localStorage.getItem('kwant.panelWidth.spc_t'), '864', 'a click does not overwrite it with the clamped value');
    await act(() => pointer(sep, 'pointerdown', 500));
    await act(() => pointer(sep, 'pointermove', 540));
    await act(() => pointer(sep, 'pointerup', 540));
    assert.equal(localStorage.getItem('kwant.panelWidth.spc_t'), '740', 'a drag 40 px right narrows and saves');
    done();
  } finally {
    window.innerWidth = 1440;
  }
});

test('1b: at 1024 to 1279 the handle max keeps main at 560 or more, and nothing kept starts at 320', () => {
  assert.equal(P.panelMax(1024), 384, '1024 - 56 - 4 x 6 - 560');
  assert.equal(P.panelMax(1279), 639);
  assert.equal(P.panelMax(1280), 768, '60% again once the sidebar docks');
  localStorage.clear();
  assert.equal(P.savedPanelWidth('spc_t', 1024), 320);
  assert.equal(P.savedPanelWidth('spc_t', 1440), 384);
});

test('1b: under 1024 the Panel is a floating sheet over main, with no resize handle', async () => {
  localStorage.clear();
  window.innerWidth = 900;
  try {
    const { host, done } = await mount(h(Host, {}));
    const panel = host.querySelector('[data-panel]');
    assert.ok(panel.hasAttribute('data-panel-sheet'));
    assert.match(panel.className, /pnl-sheet absolute/);
    assert.equal(panel.getAttribute('style'), null, 'no inline width: the sheet is 360 (layers.css)');
    assert.equal(host.querySelector('[role="separator"]'), null);
    done();
  } finally {
    window.innerWidth = 1440;
  }
});

test('N2: a Solve or page pick shows Browser once; a ChatView remount with the same counters keeps the tab the person left', async () => {
  phoneNow = false;
  const props = { isVmPaneOpen: true, sideTasks: sideProps(), teamId: 'k-n2', vmSolveRequest: 7, vmPagePick: { page: 'k-n2:p1', n: 3 } };
  const first = await mount(h(m.ChatView, chatProps(props)));
  assert.equal(first.host.querySelector('[data-panel]').getAttribute('data-panel-tab'), 'browser', 'a new request shows Browser');
  await act(() => click(first.host.querySelector('[data-panel-tabbtn="sidetasks"]')));
  assert.equal(first.host.querySelector('[data-panel]').getAttribute('data-panel-tab'), 'sidetasks');
  first.done();
  const again = await mount(h(m.ChatView, chatProps(props)));
  assert.equal(again.host.querySelector('[data-panel]').getAttribute('data-panel-tab'), 'sidetasks', 'the same requests are not new');
  again.done();
  const next = await mount(h(m.ChatView, chatProps({ ...props, vmSolveRequest: 8 })));
  assert.equal(next.host.querySelector('[data-panel]').getAttribute('data-panel-tab'), 'browser', 'a new Solve still does');
  next.done();
});
