// 34h reconnect-opens-the-row (brief: autonomy/reconnect-opens-the-row/brief.md; Mira's
// ux-pass-0942-connections/report.md section 2). A chat line's or the Inbox's "Sign in again" opens
// Plugins & MCPs (until plugins-page: Apps & accounts › Advanced) on that connection's row, lit for 1.2 s, and the
// row's main button is "Sign in again" (a URL tool server whose sign-in ran out) that runs the same sign-in as a
// bot's suggestion card (mcp.ts signInToServer).
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'MutationObserver', 'DOMParser', 'localStorage', 'sessionStorage', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
let reduced = false;
const scrolls = [];
dom.window.matchMedia = (q) => ({ matches: q.includes('reduce') ? reduced : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
// The row is centred in its own scroller (the host below); nothing else scrolls.
dom.window.HTMLElement.prototype.scrollIntoView = function (o) {
  scrolls.push({ intoView: this.getAttribute('data-connection'), ...o });
};
dom.window.HTMLElement.prototype.scrollTo = function (o) {
  scrolls.push({ scroller: this.getAttribute('data-scroller'), behavior: o.behavior });
};
if (!globalThis.CSS) globalThis.CSS = { escape: (s) => String(s) };
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };

const ui = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { PluginsPage, canSignInAgain, ROW_FLASH_MS } from './src/components/PluginsPage';
  import { ToolFailureLine } from './src/components/ToolFailureLine';
  import { parseToolFailureMeta } from './src/toolFailures';
  export * as mcp from './src/mcp';
  export { scrollInScroller, keepCentred } from './src/scrollInScroller';
  export { canSignInAgain, ROW_FLASH_MS, parseToolFailureMeta };
  export const page = (props) => renderToStaticMarkup(React.createElement(PluginsPage, props));
  export const mount = (C, p) => {
    const host = document.createElement('div');
    host.setAttribute('data-scroller', 'settings');
    host.style.overflowY = 'auto';
    Object.defineProperty(host, 'scrollHeight', { value: 2000 });
    Object.defineProperty(host, 'clientHeight', { value: 600 });
    document.body.appendChild(host);
    const root = createRoot(host);
    const render = (q) => flushSync(() => root.render(React.createElement(C === 'view' ? PluginsPage : ToolFailureLine, q)));
    render(p);
    let gone = false;
    const unmount = () => { if (gone) return; gone = true; flushSync(() => root.unmount()); host.remove(); };
    return { host, render, unmount };
  };
`);

const conn = (over = {}) => ({
  id: 'mcp:s1', kind: 'mcp', name: 'Tasklane', detail: 'https://tasklane.example/mcp', status: 'needs_sign_in', status_detail: 'Sign-in required',
  last_check: null, used_by: [{ id: 'k1', name: 'Ben' }], logins_stored: 'kwnt', manage: '/api/mcp/servers/s1', ...over,
});
const data = (connections) => ({ connections, counts: {}, vault: { status: 'ok', logins: 0 }, catalog: [] });
const noop = () => {};
const pageProps = (connections, over = {}) => ({ spaceId: 'spc', spaceName: 'Home', kwants: [], data: data(connections), onSignIn: noop, onManageTools: noop, ...over });
/** The one row of a page that lists just `c`. */
const rowOf = (c, over) => doc(ui.page(pageProps([c], over))).querySelector('[data-plugin-kind]');
// The page asks nothing but the list here; Telegram's card reads its own state.
let listed = async () => new Response('{}', { status: 200 });
globalThis.fetch = dom.window.fetch = async (url) => (String(url) === '/api/connections' ? listed() : new Response('{}', { status: 404 }));
// JSDOM has no layout: say a box overflows.
const tall = (el) => {
  Object.defineProperty(el, 'scrollHeight', { value: 2000, configurable: true });
  Object.defineProperty(el, 'clientHeight', { value: 600, configurable: true });
};
// Effects run after the commit: let them.
const tick = () => new Promise((r) => setTimeout(r, 0));
// A state set inside an effect (the row's light) commits on React's scheduler task, which on Node is a setImmediate
// that can land after a setTimeout(0): one tick isn't always enough on a slow runner. Wait for what the test needs.
const until = async (ok, what) => {
  for (let i = 0; i < 50 && !ok(); i++) await tick();
  assert.ok(ok(), `waited 50 ticks for ${what}`);
};
/** Mounts for one test and always unmounts after it, so a failing test can't leave its page (and focus) behind. */
const mountFor = (t, C, p) => {
  const v = ui.mount(C, p);
  t.after(v.unmount);
  return v;
};
const doc = (html) => new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html');

test('"Sign in again" is the row\'s one primary button, only for a URL tool server whose sign-in ran out', () => {
  const r = rowOf(conn());
  const btn = r.querySelector('[data-sign-in-again]');
  assert.equal(btn.getAttribute('data-sign-in-again'), 'mcp:s1');
  assert.equal(btn.textContent, 'Sign in again');
  assert.equal(btn.getAttribute('aria-label'), 'Sign in again to Tasklane', 'the name a screen reader hears starts with the words on the button');
  assert.equal(r.querySelectorAll('.bg-sky-600').length, 1, 'one primary button');
  assert.match(btn.className, /bg-sky-600/);
  assert.match(btn.className, /kw-focus/);
  for (const t of ['Choose bots', 'Manage tools', 'Check now', 'Needs sign-in']) assert.ok(r.textContent.includes(t), t);

  for (const c of [
    conn({ status: 'connected' }),
    conn({ status: 'error' }),
    conn({ logins_stored: 'composio', name: 'Composio' }),
    conn({ id: 'account:p1', kind: 'account', name: 'Claude' }),
    conn({ id: 'login:k1:c1', kind: 'browser_login' }),
  ]) {
    assert.equal(ui.canSignInAgain(c), false, `${c.kind} ${c.status} ${c.logins_stored}`);
    assert.equal(doc(ui.page(pageProps([c]))).querySelector('[data-sign-in-again]'), null);
  }
  assert.equal(rowOf(conn(), { onSignIn: undefined }).querySelector('[data-sign-in-again]'), null, 'no button without a sign-in to run');
});

test('while the sign-in window is open the button says so, and a failed one says why on the row', async (t) => {
  let finish;
  const v = mountFor(t, 'view', pageProps([conn()], { onSignIn: () => new Promise((r) => (finish = r)) }));
  const btn = () => v.host.querySelector('[data-sign-in-again]');
  btn().click();
  await until(() => btn().disabled, 'the button to wait');
  assert.equal(btn().textContent, 'Waiting for sign-in…');
  assert.equal(btn().disabled, true);
  finish('Tasklane closed the window.');
  await until(() => v.host.querySelector('[data-row-said]'), 'the row to say why');
  assert.equal(btn().textContent, 'Sign in again');
  assert.equal(v.host.querySelector('[data-row-said]').textContent, 'Tasklane closed the window.');
  assert.equal(v.host.querySelector('[data-plugins-said]').textContent, 'Tasklane closed the window.', 'a screen reader hears it');
  v.unmount();
});

test('opening on a row scrolls to it, lights it for 1.2 s and puts the keyboard on "Sign in again"', async (t) => {
  scrolls.length = 0;
  const other = conn({ id: 'mcp:s2', name: 'Notes', status: 'connected' });
  const props = pageProps([other, conn()]);
  const v = mountFor(t, 'view', { ...props, focusConnection: { id: 'mcp:s1', seq: 1 } });
  const lit = () => [...v.host.querySelectorAll('[data-flash]')].map((x) => x.getAttribute('data-connection'));
  await until(() => lit().length, 'the row to light');
  assert.deepEqual(lit(), ['mcp:s1']);
  const light = (id) => v.host.querySelector(`[data-connection="${id}"] > [data-row-light]`);
  assert.match(light('mcp:s1').className, /opacity-100/);
  assert.match(light('mcp:s1').className, /ring-1 ring-inset ring-sky-500/, 'a 1 px ring says "this one"');
  assert.match(light('mcp:s1').className, /transition-opacity duration-200/, 'only opacity fades, 200 ms');
  assert.equal(light('mcp:s1').getAttribute('aria-hidden'), 'true');
  assert.match(light('mcp:s2').className, /opacity-0/);
  assert.doesNotMatch(v.host.querySelector('[data-connection="mcp:s1"]').className, /transition-colors|bg-sky/);
  assert.deepEqual(scrolls, [{ scroller: 'settings', behavior: 'smooth' }], 'only the nearest scroller moves');
  assert.equal(document.activeElement?.getAttribute('data-sign-in-again'), 'mcp:s1');
  // A reload of the list doesn't light it again; a new open does.
  v.render({ ...props, data: data([other, conn()]), focusConnection: { id: 'mcp:s1', seq: 1 } });
  assert.equal(scrolls.length, 1);
  await new Promise((r) => setTimeout(r, ui.ROW_FLASH_MS + 50));
  assert.deepEqual(lit(), [], 'the light goes after 1.2 s');
  reduced = true;
  t.after(() => { reduced = false; });
  v.render({ ...props, focusConnection: { id: 'mcp:s1', seq: 2 } });
  await until(() => lit().length, 'the row to light again');
  assert.deepEqual(scrolls[1], { scroller: 'settings', behavior: 'auto' }, 'reduced motion jumps');
  assert.match(light('mcp:s1').className, /motion-reduce:transition-none/);
});

test('opening before the list has loaded waits for the row', async (t) => {
  scrolls.length = 0;
  let arrive;
  listed = () => new Promise((r) => (arrive = () => r(new Response(JSON.stringify(data([conn()])), { status: 200 }))));
  const v = mountFor(t, 'view', pageProps([], { data: undefined, focusConnection: { id: 'mcp:s1', seq: 7 } }));
  await tick();
  assert.ok(v.host.querySelector('[data-plugins-loading]'));
  assert.equal(scrolls.length, 0);
  arrive();
  await until(() => scrolls.length, 'the scroll');
  assert.deepEqual(scrolls.map((s) => s.scroller), ['settings']);
});

test('a remembered open doesn\'t replay: remounting the page with the same focus scrolls and lights nothing (Rigel D1)', async (t) => {
  scrolls.length = 0;
  const done = [];
  const props = pageProps([conn()], { focusConnection: { id: 'mcp:s1', seq: 31 }, onFocusConnectionDone: () => done.push(1) });
  const v = mountFor(t, 'view', props);
  await until(() => scrolls.length, 'the first scroll');
  assert.equal(scrolls.length, 1, 'the first open scrolls');
  assert.equal(done.length, 1, 'the owner is told the open was shown, so it can forget it');
  v.unmount();
  document.body.focus();
  // The page left and opened again, with the same focus still around.
  const v2 = mountFor(t, 'view', props);
  await tick();
  assert.equal(scrolls.length, 1, 'no second scroll');
  assert.equal(v2.host.querySelectorAll('[data-flash]').length, 0, 'no second light');
  assert.notEqual(document.activeElement?.getAttribute('data-sign-in-again'), 'mcp:s1', 'the keyboard is not moved');
  assert.equal(done.length, 1);
  v2.unmount();
  // Also on a row that has since connected.
  const v3 = mountFor(t, 'view', { ...props, data: data([conn({ status: 'connected' })]) });
  await tick();
  assert.equal(scrolls.length, 1);
  assert.equal(v3.host.querySelectorAll('[data-flash]').length, 0);
  v3.unmount();
  // A new open still works after a remount.
  const v4 = mountFor(t, 'view', { ...props, focusConnection: { id: 'mcp:s1', seq: 32 } });
  await until(() => v4.host.querySelectorAll('[data-flash]').length, 'the new open to light');
  assert.equal(scrolls.length, 2, 'a new open scrolls');
  assert.equal(v4.host.querySelectorAll('[data-flash]').length, 1);
  v4.unmount();
});

test('the chat line\'s button hands its connection id to Plugins & MCPs', (t) => {
  const got = [];
  const meta = ui.parseToolFailureMeta({
    kind: 'tool_failure', kwant_id: 'k1', connection: 'Tasklane', cause: 'sign_in', line: 'Tasklane stopped working for Ben: it needs you to sign in again.',
    needs_you: true, fix: { label: 'Reconnect', opens: 'connections', connection_id: 'mcp:s1' }, resolved_at: null,
  });
  const v = mountFor(t, 'line', { meta, onFix: (id) => got.push(id) });
  const btn = v.host.querySelector('button');
  assert.equal(btn.textContent, 'Sign in again');
  btn.click();
  assert.deepEqual(got, ['mcp:s1']);
  v.unmount();
});

test('signInToServer opens the sign-in window inside the click, then tests the server', async () => {
  const calls = [];
  const popup = { closed: false, location: { href: '' }, focus() {}, close() { this.closed = true; } };
  const realOpen = window.open;
  const realFetch = globalThis.fetch;
  window.open = (...a) => {
    calls.push(['open', a[1]]);
    return popup;
  };
  globalThis.fetch = async (url, init) => {
    calls.push([init?.method ?? 'GET', url]);
    if (url.endsWith('/oauth/start')) {
      setTimeout(() => (popup.closed = true), 10);
      return new Response(JSON.stringify({ authorize_url: 'https://auth.example/authorize?x=1' }), { status: 200 });
    }
    return new Response(JSON.stringify({ ok: true, tools: [], auth_required: false }), { status: 200 });
  };
  try {
    const p = ui.mcp.signInToServer('s1');
    assert.deepEqual(calls[0], ['open', 'kwnt-mcp-oauth'], 'the window opens before the first await');
    assert.equal(await p, undefined);
    assert.equal(popup.location.href, 'https://auth.example/authorize?x=1');
    assert.deepEqual(calls.slice(1), [['POST', '/api/mcp/servers/s1/oauth/start'], ['POST', '/api/mcp/servers/s1/test']]);

    // A dead end closes the window and hands back its code.
    popup.closed = false;
    globalThis.fetch = async () => new Response(JSON.stringify({ error: 'no', code: 'no_client_registration' }), { status: 400 });
    assert.deepEqual(await ui.mcp.signInToServer('s1'), { code: 'no_client_registration' });
    assert.equal(popup.closed, true);
  } finally {
    window.open = realOpen;
    globalThis.fetch = realFetch;
  }
});

test('a section or row scroll moves its own scroller, never the clipped Settings layer around it', () => {
  scrolls.length = 0;
  const layer = document.createElement('div');
  layer.style.overflowY = 'hidden';
  tall(layer);
  layer.setAttribute('data-scroller', 'layer');
  const list = document.createElement('div');
  list.style.overflowY = 'auto';
  list.setAttribute('data-scroller', 'list');
  tall(list);
  const strip = document.createElement('div');
  strip.style.overflowX = 'auto'; // computes overflow-y to auto, but doesn't overflow down
  strip.setAttribute('data-scroller', 'strip');
  const clip = document.createElement('div');
  clip.style.overflowY = 'hidden';
  clip.setAttribute('data-scroller', 'clip');
  const el = document.createElement('div');
  clip.appendChild(el);
  strip.appendChild(clip);
  list.appendChild(strip);
  layer.appendChild(list);
  document.body.appendChild(layer);
  ui.scrollInScroller(el, 'start');
  ui.scrollInScroller(el, 'center', 'smooth');
  assert.deepEqual(scrolls, [{ scroller: 'list', behavior: 'auto' }, { scroller: 'list', behavior: 'smooth' }]);
  layer.remove();
});

test('a section that loads above the lit row after the scroll does not push it off screen; the person\'s own scroll stays', async () => {
  scrolls.length = 0;
  const list = document.createElement('div');
  list.style.overflowY = 'auto';
  list.setAttribute('data-scroller', 'list');
  Object.defineProperty(list, 'scrollHeight', { value: 2000, configurable: true });
  Object.defineProperty(list, 'clientHeight', { value: 600 });
  let scrollTop = 0;
  Object.defineProperty(list, 'scrollTop', { get: () => scrollTop, set: (v) => { scrollTop = v; } });
  list.getBoundingClientRect = () => ({ top: 0, height: 600 });
  const row = document.createElement('div');
  let above = 900; // where the row sits in the list's content
  row.getBoundingClientRect = () => ({ top: above - scrollTop, height: 100 });
  list.appendChild(row);
  document.body.appendChild(list);
  const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
  const stop = ui.keepCentred(row, 400, 'smooth');
  assert.equal(scrolls.length, 1, 'centred at once');
  await frame(); await frame();
  assert.equal(scrolls.length, 1, 'nothing moved: no new scroll');
  scrollTop = 120; // the person scrolls
  await frame(); await frame();
  assert.equal(scrolls.length, 1, 'their scroll is left alone');
  above = 1340; // the notes section arrives above the list
  await frame(); await frame();
  assert.deepEqual(scrolls.at(-1), { scroller: 'list', behavior: 'smooth' });
  assert.equal(scrolls.length, 2, 're-centred once');
  stop();
  above = 1800;
  await frame(); await frame();
  assert.equal(scrolls.length, 2, 'stopped');
  list.remove();
});
