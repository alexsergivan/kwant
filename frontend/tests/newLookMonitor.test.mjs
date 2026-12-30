// new-look-monitor B2a (autonomy/new-look-monitor/brief.md, audit.md §4 Monitor): the "N working · View" pill at the
// top right of Main and its "Running now" popover (face, busy line, elapsed, Open, Stop), fed by the sidebar's busy
// set; no WorkingStrip on desktop, the same strip on the phone; and Mira's R2-1 (the team rollup on its own line,
// each part in its own tone, with a title).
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

const m = await loadBundled(`
  export { WorkingMonitor, STOP_RETRY_MS } from './src/components/WorkingMonitor';
  export { monitorRows, monitorPillLabel } from './src/monitor';
  export { workingIds, directIds } from './src/chatsTab';
  export { h4LimitLine, h4QuietLine } from './src/h4Status';
  export { Sidebar } from './src/components/Sidebar';
  export { ChatView } from './src/components/ChatView';
  export { NewMenu } from './src/components/NewMenu';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
const act = async (fn) => { m.flushSync(fn); await new Promise((r) => setTimeout(r, 0)); };
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const key = (el, k, shift = false) => el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, shiftKey: shift, bubbles: true }));

const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const kwants = [bot('wren', 'Wren'), bot('pike', 'Pike'), bot('moss', 'Moss'), bot('fern', 'Fern')];
const T0 = Date.parse('2026-12-04T09:00:00Z');
const turn = (kwant_id, over = {}) => ({ turn_id: `t-${kwant_id}`, kwant_id, context_id: kwant_id, thread_id: null, state: 'running', since: new Date(T0 - 42_000).toISOString(), ...over });

// ---- the rows ----

test('rows: the sidebar busy set (workingIds), minus who needs you; the running turn and its start', () => {
  const busy = { wren: 'Working on #launch', pike: 'Waiting for your answer', moss: 'Reading the store file' };
  const needs = new Set(['pike']);
  const turns = [turn('wren', { context_id: 'c1' }), turn('pike'), turn('moss', { state: 'queued', turn_id: 'q' }), turn('moss', { thread_id: 'th1', since: new Date(T0 - 5000).toISOString() })];
  const rows = m.monitorRows(kwants, busy, { moss: 'Reading the store file fort-collins.csv' }, needs, turns);
  assert.deepEqual(rows.map((r) => r.kwant.id), m.workingIds(kwants, busy, needs).map((k) => k.id), 'same bots, same order as the sidebar');
  assert.deepEqual(rows.map((r) => r.kwant.name), ['Moss', 'Wren']);
  assert.equal(rows[0].turn.thread_id, 'th1', 'the running turn wins over a queued one');
  assert.equal(rows[0].since, T0 - 5000);
  assert.equal(rows[0].title, 'Reading the store file fort-collins.csv');
  assert.equal(rows[1].title, undefined, 'no tooltip when it says the same');
  assert.equal(rows[1].line, 'Working on #launch');
  assert.deepEqual(m.monitorRows(kwants, {}, {}, new Set(), []), []);
  assert.equal(m.monitorPillLabel(3), '3 working');
});

// working-pill-skips-parked-bots: a bot parked on a usage limit has no turn running (its row says "Standing by"), so
// the pill and the popover leave it out. The limit lines are the app's own (h4LimitLine).
const parkedOn = (kwant_id, back_at) => ({ kwant_id, status: 'queued', reason_code: 'usage_limit', back_at, held: [] });
const backLine = m.h4LimitLine(parkedOn('pike', '2026-12-04T14:42:00Z'), T0);
const noTimeLine = m.h4LimitLine(parkedOn('moss'), T0);

test('parked on a usage limit: only the running bot is listed, and the pill says "1 working"', () => {
  assert.match(backLine, /^Back .+ · usage limit$/);
  assert.equal(noTimeLine, 'Waits for the usage limit');
  const busy = { wren: 'Working on #launch', pike: backLine, moss: noTimeLine };
  const rows = m.monitorRows(kwants, busy, {}, new Set(), [turn('wren')]);
  assert.deepEqual(rows.map((r) => r.kwant.name), ['Wren']);
  const text = m.renderToStaticMarkup(h(m.WorkingMonitor, { rows, onOpen: noop, onStop: noop, now: () => T0 })).replace(/<[^>]+>/g, '');
  assert.match(text, /^1 working · View/);
});

test('only parked bots: no rows, so no pill; on the phone they are under Direct chats, not gone', () => {
  const busy = { pike: backLine, moss: noTimeLine };
  const rows = m.monitorRows(kwants, busy, {}, new Set(), []);
  assert.deepEqual(rows, []);
  assert.equal(m.renderToStaticMarkup(h(m.WorkingMonitor, { rows, onOpen: noop, onStop: noop, now: () => T0 })), '');
  const working = m.workingIds(kwants, busy, new Set());
  assert.deepEqual(m.directIds(kwants, new Set(working.map((k) => k.id))).map((k) => k.name), ['Fern', 'Moss', 'Pike', 'Wren']);
});

test('still counted: a silent bot, a queued one, and work whose chat is named like a limit', () => {
  const silent = m.h4QuietLine({ kwant_id: 'wren', status: 'quiet', reason_code: 'model_silent', since: '2026-12-04T08:55:00Z', waits_on: { kind: 'model', label: 'Claude' }, held: [] });
  assert.match(silent, /^No word from Claude/);
  const busy = { wren: silent, pike: 'Waiting to work on #launch', moss: 'Working on Back to school · usage limit' };
  const rows = m.monitorRows(kwants, busy, {}, new Set(), [turn('wren'), turn('pike', { state: 'queued' }), turn('moss')]);
  assert.deepEqual(rows.map((r) => r.kwant.name), ['Moss', 'Pike', 'Wren']);
  assert.equal(m.monitorPillLabel(rows.length), '3 working');
});

// ---- the pill ----

const rowsFor = (...ids) => m.monitorRows(kwants, Object.fromEntries(ids.map((id) => [id, `${id} is busy`])), {}, new Set(), ids.map((id) => turn(id)));
const pill = (rows, over = {}) => h(m.WorkingMonitor, { rows, onOpen: noop, onStop: noop, now: () => T0, ...over });

test('pill: nothing at 0; "N working · View" with up to 3 faces; a button that says who', () => {
  assert.equal(m.renderToStaticMarkup(pill([])), '');
  const one = m.renderToStaticMarkup(pill(rowsFor('wren')));
  assert.match(one, /data-monitor-pill="1"/);
  assert.match(one.replace(/<[^>]+>/g, ''), /1 working · View/);
  const three = new DOMParser().parseFromString(m.renderToStaticMarkup(pill(rowsFor('wren', 'pike', 'moss', 'fern'))), 'text/html');
  const b = three.querySelector('[data-monitor-pill]');
  assert.equal(b.tagName, 'BUTTON');
  assert.equal(b.getAttribute('data-monitor-pill'), '4');
  assert.equal(b.getAttribute('aria-expanded'), 'false');
  assert.equal(b.getAttribute('aria-haspopup'), 'dialog');
  assert.equal(b.getAttribute('aria-label'), "4 working: Fern, Moss, Pike, Wren. View what's running");
  const faces = b.querySelector('span[aria-hidden="true"]');
  assert.equal(faces.children.length, 3, 'three faces, then the count speaks');
  // Mira M1: side by side with a 2 px gap, no overlap and no halo, so each face reads
  assert.match(faces.getAttribute('class'), /\bgap-0\.5\b/);
  assert.doesNotMatch(faces.getAttribute('class'), /space-x/);
  assert.equal(b.querySelectorAll('span.ring-2').length, 0);
  assert.match(b.getAttribute('class'), /h-8/, 'at least 24 px tall (axe target-size)');
  assert.equal(three.querySelector('[data-monitor-popover]'), null, 'closed by default');
});

test('popover: one row per running bot with its line, elapsed, Open and Stop; Esc returns focus to the pill', async () => {
  const rows = rowsFor('wren', 'moss');
  const opened = [];
  const { host } = await mount(pill(rows, { onOpen: (r) => opened.push(r.kwant.id) }));
  const b = host.querySelector('[data-monitor-pill]');
  await act(() => b.click());
  assert.equal(b.getAttribute('aria-expanded'), 'true');
  const pop = host.querySelector('[data-monitor-popover]');
  assert.equal(pop.getAttribute('role'), 'dialog');
  assert.equal(document.getElementById(pop.getAttribute('aria-labelledby')).textContent, 'Running now');
  assert.equal(b.getAttribute('aria-controls'), pop.id);
  const items = [...pop.querySelectorAll('[data-monitor-row]')];
  assert.deepEqual(items.map((li) => li.getAttribute('data-monitor-row')), ['moss', 'wren']);
  assert.equal(items[0].querySelector('[data-monitor-line]').textContent, 'moss is busy');
  assert.equal(items[0].querySelector('[data-monitor-elapsed]').textContent.replace('running for ', ''), '0:42');
  assert.equal(items[0].querySelector('[data-monitor-open]').getAttribute('aria-label'), "Open Moss's chat");
  assert.equal(items[0].querySelector('[data-monitor-stop]').getAttribute('aria-label'), 'Stop Moss');
  assert.doesNotMatch(pop.innerHTML, /holo|foil/, 'no holo in a tool');
  assert.equal(document.activeElement, items[0].querySelector('[data-monitor-open]'), 'focus moves in');
  // Tab stays inside: from the last button, back to the first
  const buttons = [...pop.querySelectorAll('button')];
  buttons.at(-1).focus();
  key(buttons.at(-1), 'Tab');
  assert.equal(document.activeElement, buttons[0]);
  key(buttons[0], 'Tab', true);
  assert.equal(document.activeElement, buttons.at(-1));
  await act(() => key(document.activeElement, 'Escape'));
  assert.equal(host.querySelector('[data-monitor-popover]'), null);
  assert.equal(document.activeElement, b, 'Esc returns focus to the pill');
  // Open goes to that chat and closes
  await act(() => b.click());
  await act(() => host.querySelector('[data-monitor-open="wren"]').click());
  assert.deepEqual(opened, ['wren']);
  assert.equal(host.querySelector('[data-monitor-popover]'), null);
});

test('Stop calls the stop path once, says "Stopping", keeps focus, and shows an error it gets back', async () => {
  const calls = [];
  let answer;
  const rows = rowsFor('wren');
  const { host, root } = await mount(pill(rows, { onStop: (r) => { calls.push(r.turn.turn_id); return answer; } }));
  await act(() => host.querySelector('[data-monitor-pill]').click());
  const stop = host.querySelector('[data-monitor-stop="wren"]');
  stop.focus();
  answer = new Promise(() => {});
  await act(() => stop.click());
  await act(() => stop.click());
  assert.deepEqual(calls, ['t-wren'], 'once, however often it is pressed');
  assert.equal(stop.getAttribute('aria-disabled'), 'true');
  assert.equal(stop.hasAttribute('disabled'), false, 'aria-disabled keeps focus on it');
  assert.equal(document.activeElement, stop);
  assert.equal(stop.textContent, 'Stopping…');
  // Mira N1: said once, on the button; the line still says what it was doing
  assert.equal(host.querySelector('[data-monitor-line]').textContent, 'wren is busy');
  // Mira S1: Open and Stop sit on the busy line
  assert.equal(stop.parentElement, host.querySelector('[data-monitor-line]').parentElement);
  // The bot stopped: its row (and at 0, the pill) goes
  await act(() => root.render(pill([])));
  assert.equal(host.querySelector('[data-monitor]'), null);
  // A refusal comes back as a line, and Stop works again
  calls.length = 0;
  answer = Promise.resolve("Couldn't stop it: HTTP 500");
  await act(() => root.render(pill(rowsFor('wren'), { onStop: (r) => { calls.push(r.turn.turn_id); return answer; } })));
  await act(() => host.querySelector('[data-monitor-pill]').click());
  await act(() => host.querySelector('[data-monitor-stop="wren"]').click());
  await act(() => {});
  assert.equal(host.querySelector('[data-monitor-error]').textContent, "Couldn't stop it: HTTP 500");
  assert.equal(host.querySelector('[data-monitor-error]').getAttribute('role'), 'alert');
  assert.equal(host.querySelector('[data-monitor-stop="wren"]').getAttribute('aria-disabled'), null);
  assert.deepEqual(calls, ['t-wren']);
});

test('Stop (Rigel S1): a bot with a second turn gets a fresh Stop; a turn that never ends can be stopped again after a while', async () => {
  const calls = [];
  const onStop = async (r) => { calls.push(r.turn.turn_id); };
  const both = [turn('wren', { turn_id: 'direct' }), turn('wren', { turn_id: 'side', thread_id: 'th', state: 'queued' })];
  const rowsOf = (ts) => m.monitorRows(kwants, { wren: 'wren is busy' }, {}, new Set(), ts);
  const { host, root } = await mount(pill(rowsOf(both), { onStop }));
  await act(() => host.querySelector('[data-monitor-pill]').click());
  await act(() => host.querySelector('[data-monitor-stop="wren"]').click());
  assert.equal(host.querySelector('[data-monitor-stop="wren"]').getAttribute('aria-disabled'), 'true');
  // The direct turn ends; the side task is still running, under the same bot
  await act(() => root.render(pill(rowsOf([both[1]]), { onStop })));
  const again = host.querySelector('[data-monitor-stop="wren"]');
  assert.equal(again.getAttribute('aria-disabled'), null, 'the next turn is stoppable');
  assert.equal(again.textContent, 'Stop');
  await act(() => again.click());
  assert.deepEqual(calls, ['direct', 'side']);
  // The cancel went through but the turn end never arrived: after STOP_RETRY_MS it can be pressed again
  const real = window.setTimeout;
  const timers = [];
  window.setTimeout = (fn, ms) => (ms === m.STOP_RETRY_MS ? (timers.push(fn), timers.length) : real(fn, ms));
  try {
    calls.length = 0;
    await act(() => root.render(pill(rowsOf([turn('wren', { turn_id: 'stuck' })]), { onStop })));
    await act(() => host.querySelector('[data-monitor-stop="wren"]').click());
    await act(() => host.querySelector('[data-monitor-stop="wren"]').click());
    assert.deepEqual(calls, ['stuck'], 'still once while it waits');
    assert.equal(timers.length, 1);
    await act(() => timers[0]());
    assert.equal(host.querySelector('[data-monitor-stop="wren"]').getAttribute('aria-disabled'), null);
    await act(() => host.querySelector('[data-monitor-stop="wren"]').click());
    assert.deepEqual(calls, ['stuck', 'stuck']);
  } finally {
    window.setTimeout = real;
  }
});

test('App wires the pill to the sidebar busy set and the existing stop paths (no new API)', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /monitorRows\(kwants, busyKwants, busyTitles, monitorNeeds, Object\.values\(turns\)\)/);
  assert.match(app, /return handleStopThread\(th\)/, 'a side task stops through the thread Stop');
  assert.match(app, /fetch\('\/api\/chat\/cancel'/);
  assert.match(app, /monitor=\{monitorPill\}/);
  // Rigel S1/N1: after a direct or channel Stop, the same re-read and composer reset as the composer's own Stop
  const stopRunning = app.slice(app.indexOf('const stopRunning'), app.indexOf('const monitorPill'));
  assert.match(stopRunning, /refreshContext\(ctx\)\s*\.then\(\(\) => rereadTurns\(true\)\)/);
  assert.match(stopRunning, /ctx === streamingContextIdRef\.current/);
});

// ---- the chat: no strip on desktop, the same strip on the phone; the pill in the header ----

const chatProps = (over = {}) =>
  new Proxy(
    {
      title: 'Wren', subtitle: '', messages: [], pendingApprovals: [], isStreaming: true, kwants, teams: [], canRun: true,
      liveActivity: { steps: [{ id: 's1', kind: 'approval', status: 'waiting', title: 'Run a command', started_at: new Date(T0).toISOString() }] },
      ...over,
    },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );
const chatHtml = (over) => m.renderToStaticMarkup(h(m.ChatView, chatProps(over)));

test('WorkingStrip: gone from the desktop chat, the same strip on the phone; the pill sits in the desktop header', () => {
  phoneNow = true;
  const phone = chatHtml({ monitor: h('span', { 'data-test-pill': '' }) });
  assert.match(phone, /data-working-strip=""[^>]*data-waiting-on="approval"/, 'the phone keeps its strip');
  assert.match(phone, /kws-strip-phone/);
  assert.doesNotMatch(phone, /data-test-pill/, 'the phone top-bar pill is B3');
  phoneNow = false;
  const desk = chatHtml({ monitor: h('span', { 'data-test-pill': '' }) });
  assert.doesNotMatch(desk, /data-working-strip/, 'no strip on desktop');
  const header = desk.slice(desk.indexOf('data-chat-header'), desk.indexOf('data-thread-bar'));
  assert.match(header, /data-test-pill/, 'the pill is in the header');
  assert.ok(header.indexOf('data-test-pill') < header.indexOf('aria-label="Panel"'), 'first in the right group (B2b: the Panel toggle replaced Bot browser)');
  // The header stacks above the message list, or the list takes the popover's clicks (seen in the 1440 shots)
  assert.match(desk, /data-chat-header="true"[^>]*class="[^"]*\brelative z-20\b/, 'the header is above the message list');
});

// ---- Mira R2-1: the team rollup ----

test('team rollup: its own second line, a tone per part, the full text in its title, and it opens the team chat', async () => {
  const space = { id: 'spc', name: 'Trailhead', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
  const team = { id: 't1', name: 'Kitchen', space_id: 'spc', lead_kwant_id: 'wren', member_kwants: ['wren', 'pike', 'moss', 'fern'], channel_id: null };
  const picked = [];
  const attention = [
    { kwant: kwants[1], rank: 1, line: 'Wants your OK', needs: { kwant_id: 'pike', kind: 'approval' } },
    { kwant: kwants[2], rank: 2, line: 'Failed: Build crashed' },
    { kwant: kwants[3], rank: 4, line: 'Finished: menu' },
    { kwant: kwants[0], rank: 5 },
  ];
  const props = {
    space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
    kwants, channels: [], teams: [team], selectedId: null, isChannel: false, onSelectKwant: noop, onSelectChannel: noop,
    onSelectTeam: (t) => picked.push(t.id), onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenNeedsYou: noop,
    busyKwants: { wren: 'Working on #launch' }, botStatus: {}, attention,
  };
  const { host } = await mount(h(m.Sidebar, props));
  const r = host.querySelector('[data-team-rollup="t1"]');
  assert.equal(r.textContent, '1 needs you ·1 stuck ·1 finished ·1 working', 'B2b (Rigel N5): the dot ends the part before it; the gap stands in for the space after it');
  assert.ok([...r.children].every((c) => !c.textContent.startsWith('·')), 'a wrapped line never starts with "·"');
  assert.equal(r.getAttribute('title'), '1 needs you · 1 stuck · 1 finished · 1 working');
  // team-needs-you-lands: only "1 needs you" is a control (it opens Pike's ask); the other words stay hidden
  for (const s of r.querySelectorAll('span[data-rollup-part]')) assert.equal(s.getAttribute('aria-hidden'), 'true');
  assert.match(r.getAttribute('class'), /basis-full/, 'its own line under the name');
  // Mira M2: it wraps between parts instead of cutting off; a part never breaks inside
  assert.doesNotMatch(r.getAttribute('class'), /truncate/);
  assert.match(r.getAttribute('class'), /\bflex flex-wrap gap-x-1\b/);
  assert.deepEqual([...r.children].map((c) => c.getAttribute('class')), ['whitespace-nowrap', 'whitespace-nowrap', 'whitespace-nowrap', 'whitespace-nowrap']);
  const tone = (k) => r.querySelector(`[data-rollup-part="${k}"]`).getAttribute('class');
  assert.equal(tone('needs').split(' ')[0], 'text-warn');
  assert.equal(tone('stuck'), 'text-bad');
  assert.equal(tone('finished'), 'text-zinc-400');
  assert.equal(tone('working'), 'text-zinc-400');
  assert.equal(r.parentElement.getAttribute('data-team-row'), 't1');
  assert.match(r.parentElement.getAttribute('class'), /flex-wrap/);
  await act(() => r.click());
  assert.deepEqual(picked, ['t1'], 'a click on the line still opens the team chat');
});

// ---- Mira R2-2: + New in a narrow sidebar ----
test('+ New: in a narrow sidebar the menu narrows to the room left of the +, so its left edge is never cut off', async () => {
  const rect = (o) => ({ x: o.left, y: o.top, width: o.right - o.left, height: o.bottom - o.top, toJSON() {}, ...o });
  const open = async (sideLeft, plusRight) => {
    const scroller = document.createElement('div');
    scroller.style.overflowY = 'auto';
    scroller.getBoundingClientRect = () => rect({ left: sideLeft, right: sideLeft + 240, top: 0, bottom: 900 });
    document.body.append(scroller);
    const { host, done } = await mount(h(m.NewMenu, { section: 'Bots', onBot: noop, onTeam: noop }));
    scroller.append(host);
    const opener = host.querySelector('[data-new-menu-opener]');
    opener.getBoundingClientRect = () => rect({ left: plusRight - 24, right: plusRight, top: 440, bottom: 464 });
    await act(() => opener.click());
    const menu = host.querySelector('[data-new-menu]');
    const w = menu.style.width;
    done();
    scroller.remove();
    return w;
  };
  // A 240 px sidebar at x=68 with the + at its right (x=291): 291 - 68 - 8 = 215 px of room
  assert.equal(await open(68, 291), '215px');
  // A wide sidebar: the menu keeps its own 240 px (w-60), no inline width
  assert.equal(await open(68, 68 + 400), '');
  // Never narrower than 176 px; the labels truncate, the three faces stay
  assert.equal(await open(68, 68 + 150), '176px');
});

// ---- running-now-fits-phone: the open list stays on screen ----
// jsdom has no layout: the pill's right edge and the list's width (26rem, at most the screen minus 2rem) are stubbed, and
// the list's edges are worked out from its inline position.
const openMonitorAt = async (width, pillRight) => {
  const screen = { width, pillRight };
  const was = { inner: window.innerWidth, offset: Object.getOwnPropertyDescriptor(window.HTMLElement.prototype, 'offsetWidth') };
  const listWidth = () => Math.min(416, screen.width - 32);
  const rect = (left, right) => ({ x: left, y: 0, left, right, top: 0, bottom: 32, width: right - left, height: 32, toJSON() {} });
  Object.defineProperty(window.HTMLElement.prototype, 'offsetWidth', { configurable: true, get() { return this.hasAttribute('data-monitor-popover') ? listWidth() : 0; } });
  window.innerWidth = width;
  const rows = m.monitorRows(kwants, { wren: 'Working on #launch' }, {}, new Set(), [turn('wren')]);
  const { host, done } = await mount(h(m.WorkingMonitor, { rows, onOpen: noop, onStop: noop, now: () => T0 }));
  const pill = host.querySelector('[data-monitor-pill]');
  pill.getBoundingClientRect = () => rect(screen.pillRight - 110, screen.pillRight);
  await act(() => pill.click());
  const list = () => host.querySelector('[data-monitor-popover]');
  return {
    pill, list,
    edges: () => {
      const right = screen.pillRight - (parseFloat(list().style.right) || 0);
      return { left: right - listWidth(), right };
    },
    layout: (w, right) => Object.assign(screen, { width: w, pillRight: right }),
    resize: async (w, right) => {
      Object.assign(screen, { width: w, pillRight: right });
      window.innerWidth = w;
      await act(() => window.dispatchEvent(new window.Event('resize')));
    },
    done: () => {
      done();
      window.innerWidth = was.inner;
      if (was.offset) Object.defineProperty(window.HTMLElement.prototype, 'offsetWidth', was.offset);
      else delete window.HTMLElement.prototype.offsetWidth;
    },
  };
};
const onScreen = ({ left, right }, width) => assert.ok(left >= 8 && right <= width - 8, `the list runs from ${left} to ${right} on a ${width} px screen`);

test('Running now: on a 390 px phone the whole list is on screen, though + and search sit right of the pill', async () => {
  const o = await openMonitorAt(390, 290);
  try { onScreen(o.edges(), 390); } finally { o.done(); }
});

test('Running now: on a 320 px phone the whole list is on screen', async () => {
  const o = await openMonitorAt(320, 220);
  try { onScreen(o.edges(), 320); } finally { o.done(); }
});

test('Running now: with room to spare it stays lined up with the pill, with no inline position', async () => {
  const o = await openMonitorAt(1280, 1100);
  try {
    assert.equal(o.list().getAttribute('style'), null);
    assert.match(o.list().getAttribute('class'), /\babsolute right-0 top-full\b/);
  } finally { o.done(); }
});

test('Running now: it follows the window while open (a turned phone, a narrowed window), and lets go when closed', async () => {
  const live = new Set();
  const { addEventListener: add, removeEventListener: remove } = window;
  window.addEventListener = function (type, fn, ...rest) { if (type === 'resize') live.add(fn); return add.call(this, type, fn, ...rest); };
  window.removeEventListener = function (type, fn, ...rest) { if (type === 'resize') live.delete(fn); return remove.call(this, type, fn, ...rest); };
  const o = await openMonitorAt(1280, 1100);
  try {
    await o.resize(390, 290);
    onScreen(o.edges(), 390);
    await o.resize(1280, 1100);
    assert.equal(o.list().style.right, '', 'back in line with the pill when there is room again');
    assert.equal(live.size, 1);
    await act(() => o.pill.click());
    assert.equal(o.list(), null);
    assert.equal(live.size, 0, 'closing removes the listener');
  } finally {
    o.done();
    Object.assign(window, { addEventListener: add, removeEventListener: remove });
  }
});

test('Running now: a phone that lays the page out after the resize event still gets the whole list on screen', async () => {
  const watching = new Map();
  const had = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class { constructor(cb) { this.cb = cb; } observe(el) { watching.set(this, el); } unobserve() {} disconnect() { watching.delete(this); } };
  const o = await openMonitorAt(600, 500);
  try {
    // The event comes first, with the old layout still in place; the new layout only shows in the list's own size.
    await act(() => window.dispatchEvent(new window.Event('resize')));
    o.layout(390, 290);
    await act(() => { for (const [w, el] of watching) if (el === o.list()) w.cb([], w); });
    onScreen(o.edges(), 390);
    await act(() => o.pill.click());
    assert.equal(watching.size, 0, 'closing stops watching');
  } finally {
    o.done();
    if (had) globalThis.ResizeObserver = had;
    else delete globalThis.ResizeObserver;
  }
});

// ---- running-now-stays-in-the-panel: in a chat on desktop, the chat's sheet cuts off what crosses its edges ----
// As above, with a sheet around the pill. The list's width also follows its inline max width, as in a browser.
const openInSheet = async (sheet, pillRight) => {
  const at = { ...sheet, pillRight };
  const offset = Object.getOwnPropertyDescriptor(window.HTMLElement.prototype, 'offsetWidth');
  const rect = (left, right) => ({ x: left, y: 0, left, right, top: 0, bottom: 32, width: right - left, height: 32, toJSON() {} });
  const widthOf = (el) => Math.min(416, parseFloat(el.style.maxWidth) || Infinity);
  Object.defineProperty(window.HTMLElement.prototype, 'offsetWidth', { configurable: true, get() { return this.hasAttribute('data-monitor-popover') ? widthOf(this) : 0; } });
  const rows = m.monitorRows(kwants, { wren: 'Working on #launch' }, {}, new Set(), [turn('wren')]);
  const { host, done } = await mount(h('div', { 'data-main-sheet': '' }, h(m.WorkingMonitor, { rows, onOpen: noop, onStop: noop, now: () => T0 })));
  const box = host.querySelector('[data-main-sheet]');
  const pill = host.querySelector('[data-monitor-pill]');
  box.getBoundingClientRect = () => rect(at.left, at.right);
  pill.getBoundingClientRect = () => rect(at.pillRight - 180, at.pillRight);
  await act(() => pill.click());
  const list = () => host.querySelector('[data-monitor-popover]');
  return {
    box, pill, list,
    edges: () => {
      const right = at.pillRight - (parseFloat(list().style.right) || 0);
      return { left: right - widthOf(list()), right };
    },
    layout: (next) => Object.assign(at, next),
    done: () => {
      done();
      if (offset) Object.defineProperty(window.HTMLElement.prototype, 'offsetWidth', offset);
      else delete window.HTMLElement.prototype.offsetWidth;
    },
  };
};

test('Running now: next to the sidebar the whole list is inside the chat, though the pill sits near its left edge', async () => {
  const o = await openInSheet({ left: 340, right: 1432 }, 660);
  try {
    assert.deepEqual(o.edges(), { left: 356, right: 772 }, 'its own width, 16 px inside the chat');
    assert.equal(o.list().style.maxWidth, '');
  } finally { o.done(); }
});

test('Running now: in a chat narrower than the list, the list narrows and both its edges stay inside', async () => {
  const o = await openInSheet({ left: 340, right: 700 }, 640);
  try { assert.deepEqual(o.edges(), { left: 356, right: 684 }); } finally { o.done(); }
});

// Under reduced motion look.css gives everything a 0.01ms transition: without transition-none the list's own width is
// still the capped one when it is read, so in a narrow chat the list jumps between two widths. No transitions run here.
test('Running now: with reduced motion the narrowed list stands still (it has no transition)', async () => {
  const o = await openInSheet({ left: 340, right: 700 }, 640);
  try { assert.ok(o.list().classList.contains('transition-none')); } finally { o.done(); }
});

test('Running now: it follows the chat while open (the sidebar folds, the Panel opens), and gets its own width back', async () => {
  const watching = new Map();
  const had = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class { constructor(cb) { watching.set(this, { cb, els: new Set() }); } observe(el) { watching.get(this).els.add(el); } unobserve() {} disconnect() { watching.delete(this); } };
  const o = await openInSheet({ left: 340, right: 700 }, 640);
  const resized = (next) => act(() => { o.layout(next); for (const [w, { cb, els }] of watching) if (els.has(o.box)) cb([], w); });
  try {
    await resized({ left: 8, right: 700, pillRight: 320 });
    assert.deepEqual(o.edges(), { left: 24, right: 440 }, 'room again: its own width');
    await resized({ left: 8, right: 360, pillRight: 320 });
    assert.deepEqual(o.edges(), { left: 24, right: 344 }, 'less room: narrower');
    await act(() => o.pill.click());
    assert.equal(watching.size, 0, 'closing stops watching');
  } finally {
    o.done();
    if (had) globalThis.ResizeObserver = had;
    else delete globalThis.ResizeObserver;
  }
});

test('guard: Running now in a wide chat stays lined up with the pill, with no inline position or width', async () => {
  const o = await openInSheet({ left: 340, right: 1432 }, 1100);
  try {
    assert.equal(o.list().getAttribute('style') || '', '');
    assert.deepEqual(o.edges(), { left: 684, right: 1100 });
  } finally { o.done(); }
});

test('guard: Running now on a phone runs from 16 px to 16 px as before, with no inline width', async () => {
  for (const [width, pillRight] of [[390, 290], [320, 220]]) {
    const o = await openMonitorAt(width, pillRight);
    try {
      assert.deepEqual(o.edges(), { left: 16, right: width - 16 });
      assert.equal(o.list().style.maxWidth, '');
    } finally { o.done(); }
  }
});

test('guard: the pill in a chat sits inside the sheet that cuts it off, the one the list measures', () => {
  phoneNow = false;
  const host = document.createElement('div');
  host.innerHTML = chatHtml({ monitor: h('span', { 'data-test-pill': '' }) });
  const sheet = host.querySelector('[data-test-pill]').closest('[data-main-sheet]');
  assert.ok(sheet, 'the pill has a sheet around it');
  assert.match(sheet.getAttribute('class'), /\boverflow-hidden\b/);
});
