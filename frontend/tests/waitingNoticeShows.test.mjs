// waiting-routine-says-waiting: the strip above the message box has a failed run with Run again, so another failed
// routine's notice in that chat isn't shown as well (errors-once IR-18). A routine that waits for a sign-in didn't
// fail, and nothing on the strip says it, so its notice shows. The real SpaceApp in jsdom with a made-up server.
import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'Image', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
const streams = new Set();
class FakeEvents {
  constructor() {
    streams.add(this);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {
    streams.delete(this);
  }
}
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };
const consoleError = console.error;
console.error = (...a) => {
  if (!/Failed to load initial data|act\(|not wrapped in act|The above error occurred/.test(a.map(String).join(' '))) consoleError(...a);
};

const at = '2026-12-27T08:00:00Z';
const failedRun = { kind: 'routine_run', id: 'run-9', kwant_id: 'k1', kwant_name: 'Nell', title: 'Prices failed', summary: 'the provider timed out', status: 'error', timestamp: at,
  link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' }, routine_id: 'rt-9', dismissable: true };
const answers = {
  '/api/kwants': [{ id: 'k1', name: 'Nell', title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }],
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/settings': {},
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
  '/api/away': { since: at, last_seen: at, now: at, stuck_after_minutes: 30, waiting: [failedRun], finished: [], failed: [], unseen: { waiting: 1, finished: 0, failed: 0, total: 1 } },
};
g.fetch = g.window.fetch = async (url) => {
  const p = new URL(String(url), 'http://localhost').pathname;
  return new Response(JSON.stringify(answers[p] ?? []), { status: 200, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
  export { currentToasts, clearToasts } from './src/toastStore';
`);
const noop = () => {};
const waitFor = async (ok, ms = 9000) => {
  for (const end = Date.now() + ms; Date.now() < end && !ok(); ) await new Promise((r) => setTimeout(r, 25));
  return ok();
};
const space = { id: 'spc_default', name: 'Default', icon: '', color: '', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 1, unread: 0 } };

let close = noop;
after(() => {
  close();
  m.clearToasts();
});
/** Nell's chat, with the failed run and its Run again on the strip. */
before(async () => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  close = () => root.unmount();
  root.render(m.React.createElement(m.SpaceApp, { space, spaces: [space], initialView: null, initialTarget: { botId: 'k1' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop }));
  const strip = () => host.querySelector('[data-needs-you-strip]')?.textContent ?? '';
  assert.equal(await waitFor(() => /Run again/.test(strip())), true, 'the strip has the failed run’s Run again');
});
let sent = 0;
/** The notices on screen after the server sends this one. */
const noticesAfter = async (over) => {
  m.clearToasts();
  const data = { kind: 'routine_failed', kwant_id: 'k1', channel_id: null, thread_id: null, title: 'Routine "Report" failed', body: 'the provider timed out', ...over };
  for (const s of [...streams]) s.onmessage?.({ data: JSON.stringify({ type: 'notify', data }), lastEventId: String(++sent) });
  await new Promise((r) => setTimeout(r, 50));
  return m.currentToasts().map((t) => ({ title: t.title, tone: t.tone, action: t.action?.label }));
};
const waiting = { title: 'Routine "Report" is waiting', body: 'Claude is signed out, so this routine is waiting. It will run when you sign in again.' };
const shown = [{ title: waiting.title, tone: 'warn', action: 'Open routine' }];

test('a waiting routine’s notice shows while another failure is on the strip', async () => {
  assert.deepEqual(await noticesAfter({ ...waiting, routine_id: 'rt-1', waiting_for: 'sign_in' }), shown);
  assert.deepEqual(await noticesAfter({ ...waiting, routine_id: 'rt-1', waiting_for: 'key' }), shown);
});

test('an older server’s waiting notice shows too, by its title', async () => {
  assert.deepEqual(await noticesAfter(waiting), shown);
});

test('guard: a failed routine’s notice stays hidden there, and shows for another chat', async () => {
  assert.deepEqual(await noticesAfter({ routine_id: 'rt-1' }), []);
  assert.deepEqual(await noticesAfter({}), []);
  assert.deepEqual(await noticesAfter({ routine_id: 'rt-1', kwant_id: 'k2' }), [{ title: 'Routine "Report" failed', tone: 'bad', action: 'Open routine' }]);
});
