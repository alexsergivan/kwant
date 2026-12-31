// A page and a made-up server for the working-files rows (workFilesNeedsYou, workFilesCount).
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import { afterEach, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><head><title>kwant</title></head><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'MutationObserver']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.Image = dom.window.Image;
g.CSS ??= { escape: (v) => String(v) };
g.window.matchMedia = (q) => {
  const [max, min] = [/max-width:\s*(\d+)px/.exec(q), /min-width:\s*(\d+)px/.exec(q)];
  return { matches: max ? 1440 <= Number(max[1]) : min ? 1440 >= Number(min[1]) : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} };
};
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
/** The app's event stream: the newest one. */
export let stream = null;
g.EventSource = g.window.EventSource = class {
  readyState = 1;
  constructor() {
    stream = this;
  }
  addEventListener() {}
  removeEventListener() {}
  close() {}
};

// Without the change the modules don't exist: every test then fails under its own name, not the file as a whole.
let m;
export const load = async (exports) =>
  (m = await loadBundled(`
  export * from './src/workFiles';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
  ${exports}
`).catch((e) => new Proxy({}, { get: (_, k) => (k === 'then' ? undefined : () => { throw e; }) })));

// ── A made-up server ──

export const GB = 1e9;
export const SPACE = 'spc_default';
export const LIST = `/api/spaces/${SPACE}/work-files`;
export const NAMES = { nova: 'Nova', iris: 'Iris' };
export const thread = (over = {}) => ({ chat: 't1', kind: 'thread', kwant_id: 'nova', name: 'Weekly report', case: 'big', size: 12.8 * GB, free: 40 * GB, state: 'open', failed: null, ...over });
export const main = (over = {}) => thread({ chat: 'nova', kind: 'main', name: null, ...over });
export const channel = (over = {}) => thread({ chat: 'ch1', kind: 'channel', kwant_id: null, name: 'general', ...over });
export const DISK = { case: 'disk', size: 4.1 * GB, free: 3.2 * GB };

export const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
/** `rows` is what the list says; `answer` what a press gets, as a Response, or a function of it. */
export let srv;
const OTHER = {
  '/api/kwants': [{ id: 'nova', name: 'Nova', title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['nova'], created_at: '' }],
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/settings': {},
  '/api/inbox': { now: '2026-12-29T12:00:00Z', since: '2026-12-22T12:00:00Z', last_seen: '2026-12-29T11:00:00Z', batch: null, counts: { waiting_on_you: 0, failed_or_stuck: 0, to_review: 0, finished: 0, badge: 0, needs_you: 0, to_review_older: 0 }, items: [] },
  '/api/away': { since: '2026-12-22T12:00:00Z', last_seen: '2026-12-29T11:00:00Z', now: '2026-12-29T12:00:00Z', stuck_after_minutes: 30, waiting: [], finished: [], failed: [], unseen: { total: 0, waiting: 0, failed: 0, finished: 0 } },
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
};
g.fetch = g.window.fetch = async (url, init = {}) => {
  const path = new URL(String(url), 'http://localhost').pathname;
  if (path === LIST) {
    srv.reads += 1;
    return srv.list ? srv.list() : json({ rows: srv.rows });
  }
  if (path.startsWith(`${LIST}/`)) {
    srv.presses.push(`${init.method} ${path}${init.body ? ` ${init.body}` : ''}`);
    return srv.answer();
  }
  return json(path in OTHER ? OTHER[path] : init.method === 'POST' || init.method === 'PUT' ? {} : []);
};

export const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const unmounts = [];
beforeEach(() => {
  srv = { rows: [], reads: 0, presses: [], list: null, answer: () => assert.fail('no press expected') };
});
afterEach(async () => {
  for (const u of unmounts.splice(0)) u();
  await settle();
  m.workFilesStore.reset();
  m.inboxStore?.reset?.();
  document.body.replaceChildren();
});
export async function mount(el) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  root.render(el);
  let up = true;
  const unmount = () => {
    if (up) root.unmount();
    up = false;
    host.remove();
  };
  unmounts.push(unmount);
  await settle();
  return { host, unmount, render: async (e) => (root.render(e), settle()) };
}

export const cards = (host) => [...host.querySelectorAll('[data-work-files]')];
export const card = (host, chat = 't1') => host.querySelector(`[data-work-files="${chat}"]`);
export const part = (el, name) => el.querySelector(`[data-${name}]`)?.textContent ?? null;
export const button = (el) => el.querySelector('button');
export const section = (host) => host.querySelector('[data-needs-work-files]');
export const press = async (el) => {
  button(el).focus();
  button(el).click();
  await settle();
};
