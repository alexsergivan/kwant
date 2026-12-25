// 0.7 Dev mode, the frontend slice (Pixel): the setup sheet's Repository field (400 ms debounce, stale
// replies, every chip), the sheet in a DOM against the real /api/spaces/:id/dev_mode client, Settings' Dev
// mode card (where it is turned on and off), the Production mark and the Dev desk shell.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;

// The server, as Lin's lin-dev-core routes answer (demo data only).
const off = { on: false, repo: null, branch: null, deploy_hint: null, backup_command: null, last_seen_sha: null, polled_at: null, poll_error: null, calls_today: null, calls_cap: null };
let server = { state: { ...off }, check: { state: 'found', repo: 'demo-org/demo-app', branch: 'main', deploy_hint: null }, fail: null, calls: [] };
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url);
  const method = init.method ?? 'GET';
  const body = init.body ? JSON.parse(init.body) : undefined;
  server.calls.push([method, u.split('?')[0], body]);
  const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
  if (server.fail && server.fail.method === method && u.includes(server.fail.path)) return json({ error: server.fail.error }, server.fail.status);
  if (u.endsWith('/dev_mode/check')) return json(server.check);
  if (u.includes('/dev_mode')) {
    if (method === 'PUT') server.state = { ...server.state, ...body, polled_at: body.on ? '2026-11-05T09:00:00Z' : server.state.polled_at };
    return json(server.state);
  }
  if (u.includes('/production')) return json({ id: decodeURIComponent(u.split('/')[3]), production: body.production });
  if (u.includes('/dev/landed')) return json({ cards: [], rollup: { count: 0, areas: [] }, last_tag: null, last_merge: null });
  if (u.includes('/dev/reviews')) return json({ cards: [] });
  return json({});
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export * from './src/devMode';
  export { DevOffNote, DevFlipNote, DevBadge, HardHat } from './src/components/DevModeSwitch';
  export { DevModeSetup } from './src/components/DevModeSetup';
  export { DevModeSettings } from './src/components/DevModeSettings';
  export { PluginsPage } from './src/components/PluginsPage';
  export { canMarkProduction } from './src/connections';
  export { DevDeskRow, DevDeskView, deskStore } from './src/components/DevDesk';
  export { parseView, viewSegment } from './src/nav';
`);
const { React, createRoot } = m;
const h = React.createElement;

const settle = async (n = 10) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const reset = (state = off) => {
  server = { state: { ...state }, check: { state: 'found', repo: 'demo-org/demo-app', branch: 'main', deploy_hint: null }, fail: null, calls: [] };
  m.devStore._reset();
  document.body.innerHTML = '';
};

const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  return { host, root };
};

// ---------------------------------------------------------------------------
// Repository field

test('normaliseRepo takes owner/name, URLs, SSH and repo sub-pages; refuses the rest', () => {
  for (const [input, want] of [
    ['demo-org/demo-app', 'demo-org/demo-app'],
    ['  https://github.com/demo-org/demo-app.git  ', 'demo-org/demo-app'],
    ['github.com/demo-org/demo-app/', 'demo-org/demo-app'],
    ['git@github.com:demo-org/demo-app.git', 'demo-org/demo-app'],
    ['https://www.github.com/demo-org/demo-app/pull/12', 'demo-org/demo-app'],
    ['https://github.com/demo-org/demo-app/tree/main?x=1', 'demo-org/demo-app'],
    ['demo-org', null],
    ['', null],
    ['demo org/app', null],
    ['https://github.com/demo-org/demo-app/settings', null],
    ['demo-org/..', null],
  ])
    assert.equal(m.normaliseRepo(input), want, input);
});

test('fieldView: each state has its chip, help and whether Turn on is allowed', () => {
  const v = (s) => m.fieldView(s, 'demo-org/demo-app', 'GitHub is slow');
  assert.equal(v('empty').chip, null);
  assert.equal(v('empty').help, m.EMPTY_HELP);
  assert.deepEqual(v('checking').chip, { tone: 'info', text: 'Checking', spinner: true });
  assert.deepEqual(v('found').chip, { tone: 'ok', text: 'Found' });
  assert.equal(v('found').canTurnOn, true);
  assert.equal(v('not_found').chip.text, 'Can’t see it');
  assert.equal(v('not_found').helpRepo, 'demo-org/demo-app');
  assert.match(v('not_found').help, /\{repo\}/);
  assert.equal(v('not_connected').connect, true);
  assert.equal(v('invalid').chip.text, 'Not a repo');
  assert.equal(v('error').help, 'GitHub is slow');
  for (const s of ['empty', 'checking', 'not_found', 'not_connected', 'invalid', 'error']) assert.equal(v(s).canTurnOn, false, s);
});

const fakeTimers = () => {
  let t = 0;
  let id = 0;
  const q = new Map();
  return {
    timers: { setTimeout: (f, ms) => (q.set(++id, { f, at: t + ms }), id), clearTimeout: (h) => q.delete(h) },
    advance(ms) {
      t += ms;
      for (const [k, v] of [...q]) if (v.at <= t) (q.delete(k), v.f());
    },
    pending: () => q.size,
  };
};

test('the checker waits 400 ms after the last keystroke, then asks once', async () => {
  const asked = [];
  const updates = [];
  const ft = fakeTimers();
  const c = m.createRepoChecker(async (r) => (asked.push(r), { state: 'found', repo: r, branch: 'main', deploy_hint: null }), (u) => updates.push(u.state), ft.timers);
  c.input('demo-org/d');
  ft.advance(200);
  c.input('demo-org/de');
  ft.advance(399);
  c.input('demo-org/demo-app');
  assert.deepEqual(asked, [], 'nothing asked while typing');
  assert.equal(ft.pending(), 1);
  ft.advance(m.CHECK_DEBOUNCE_MS - 1);
  assert.deepEqual(asked, []);
  ft.advance(1);
  assert.deepEqual(asked, ['demo-org/demo-app']);
  await settle();
  assert.deepEqual(updates, ['checking', 'checking', 'checking', 'found']);
});

test('the checker: empty and invalid answer at once without asking; a stale reply is dropped', async () => {
  const replies = [];
  const updates = [];
  const ft = fakeTimers();
  const c = m.createRepoChecker((r) => new Promise((res) => replies.push(() => res({ state: r.endsWith('old') ? 'not_found' : 'found', repo: r, branch: null, deploy_hint: null }))), (u) => updates.push(u.state), ft.timers);
  c.input('nope');
  c.input('');
  assert.deepEqual(updates, ['invalid', 'empty']);
  assert.equal(ft.pending(), 0);
  c.input('demo-org/old');
  ft.advance(400);
  c.input('demo-org/new');
  ft.advance(400);
  replies[1]();
  await settle();
  replies[0]();
  await settle();
  assert.equal(updates.at(-1), 'found', 'the old name’s late answer is ignored');
  assert.equal(updates.filter((u) => u === 'not_found').length, 0);
});

// ---------------------------------------------------------------------------
// In a DOM

const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};

test('flip notes: HEAD → dev with one caret, and HEAD → main (flow copy §7)', () => {
  const onNote = m.renderToStaticMarkup(h(m.DevFlipNote, { on: true, space: 'Trailhead', onDismiss: () => {} }));
  assert.match(onNote, /role="status"/);
  assert.match(onNote, /HEAD → dev/);
  assert.match(onNote, /class="dv-caret"/);
  assert.match(onNote, /Dev mode is on for Trailhead\./);
  const offNote = m.renderToStaticMarkup(h(m.DevFlipNote, { on: false, approvals: 'smart', onDismiss: () => {} }));
  assert.match(offNote, /HEAD → main/);
  assert.match(offNote, /Dev mode is off\.<\/strong> Reviews, the ship gate and the production floor stopped\. Approvals stay on Smart\. What\s+landed keeps its history\./);
  assert.doesNotMatch(offNote, /dv-caret/);
});

test('DOM: the setup sheet’s chips for not found and not connected, and Esc cancels', async () => {
  reset();
  let cancelled = 0;
  for (const [state, chip, text] of [
    ['not_found', 'not_found', /Bots can’t see demo-org\/demo-app with your GitHub connection/],
    ['not_connected', 'not_connected', /Connect GitHub to read this repo/],
  ]) {
    const { root } = await mount(
      h(m.DevModeSetup, {
        space: { id: 'spc_demo', name: 'Demo' },
        initial: { ...off, repo: 'demo-org/demo-app' },
        onCancel: () => cancelled++,
        onDone: () => {},
        onOpenConnections: () => {},
        check: async (r) => ({ state, repo: r, branch: null, deploy_hint: null }),
      }),
    );
    await wait(450);
    await settle();
    const d = document.querySelector('[role="dialog"]');
    assert.equal(d.querySelector('[data-dv-chip]').dataset.dvChip, chip);
    assert.match(d.querySelector('#dv-repo-help').textContent, text);
    assert.equal(d.querySelector('[data-dv-turn-on]').disabled, true);
    if (state === 'not_connected') assert.match(d.textContent, /Connect GitHub/);
    d.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    root.unmount();
    document.body.innerHTML = '';
  }
  assert.equal(cancelled, 2);
});

test('DOM: a failed Turn on keeps the sheet open with the server’s reason', async () => {
  reset();
  const { root } = await mount(
    h(m.DevModeSetup, {
      space: { id: 'spc_demo', name: 'Demo' },
      initial: { ...off, repo: 'demo-org/demo-app' },
      onCancel: () => {},
      onDone: () => assert.fail('not done'),
      check: async (r) => ({ state: 'found', repo: r, branch: 'main', deploy_hint: null }),
      save: async () => {
        throw new Error('GitHub didn’t answer. Try again in a minute.');
      },
    }),
  );
  await wait(450);
  await settle();
  await click(document.querySelector('[data-dv-turn-on]'));
  assert.match(document.querySelector('[role="alert"]').textContent, /GitHub didn’t answer/);
  assert.ok(document.querySelector('[role="dialog"]'));
  root.unmount();
});

// ---------------------------------------------------------------------------
// Settings, Connections, the desk, the looks

test('Settings › Dev mode: shown before the first switch-on with Turn on (0.9.8); saves repo, branch, backup command; Turn off', async () => {
  reset();
  let v = await mount(h(m.DevModeSettings, { spaceId: 'spc_demo', spaceName: 'Demo' }));
  const first = v.host.querySelector('[data-dev-settings]');
  assert.ok(first, 'the header switch is gone, so the card must be there to turn it on the first time');
  assert.doesNotMatch(first.textContent, /switch next to/);
  assert.equal(first.querySelector('[data-dev-turn-off]'), null);
  const setV = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  setV.call(first.querySelector('#dv-set-repo'), 'demo-org/demo-app');
  first.querySelector('#dv-set-repo').dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  await click(first.querySelector('[data-dev-turn-on]'));
  assert.deepEqual(server.calls.filter(([meth]) => meth === 'PUT').at(-1)[2], { on: true, repo: 'demo-org/demo-app' });
  assert.equal(m.devStore.isOn('spc_demo'), true);
  v.root.unmount();

  reset({ ...off, on: true, repo: 'demo-org/demo-app', branch: 'main', polled_at: 'x' });
  v = await mount(h(m.DevModeSettings, { spaceId: 'spc_demo', spaceName: 'Demo' }));
  const form = v.host.querySelector('[data-dev-settings]');
  assert.ok(form);
  assert.equal(form.querySelector('#dv-set-repo').value, 'demo-org/demo-app');
  const save = form.querySelector('button[type="submit"]');
  assert.equal(save.disabled, true, 'nothing changed yet');
  const set = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  const input = form.querySelector('#dv-set-backup');
  set.call(input, './scripts/backup.sh');
  input.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  assert.equal(save.disabled, false);
  form.dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.deepEqual(server.calls.filter(([meth]) => meth === 'PUT').map(([, , b]) => b), [{ on: true, repo: 'demo-org/demo-app', branch: 'main', backup_command: './scripts/backup.sh' }]);
  assert.match(form.textContent, /Saved/);
  await click(form.querySelector('[data-dev-turn-off]'));
  assert.deepEqual(server.calls.filter(([meth]) => meth === 'PUT').at(-1)[2], { on: false });
  assert.equal(m.devStore.isOn('spc_demo'), false);
  assert.match(form.textContent, /Found demo-org\/demo-app\. Turn it on and your bots review pull requests/, 'back to the Off card, the repo kept');
  assert.match(form.textContent, /You can turn it off any time\./);
  assert.doesNotMatch(form.textContent, /approvals stay on/);
  v.root.unmount();
});

// The header switch's checks, moved here when it was removed: Settings is where Dev mode is turned on and off.
test('Settings › Dev mode: a failed Turn on or Turn off says why and changes nothing; the next press works', async () => {
  for (const on of [false, true]) {
    const was = { ...off, on, repo: 'demo-org/demo-app', branch: 'main', polled_at: 'x' };
    reset(was);
    const { host, root } = await mount(h(m.DevModeSettings, { spaceId: 'spc_demo', spaceName: 'Demo' }));
    const button = () => host.querySelector(on ? '[data-dev-turn-off]' : '[data-dev-turn-on]');
    server.fail = { method: 'PUT', path: '/dev_mode', status: 403, error: 'Only the space owner can change Dev mode.' };
    await click(button());
    assert.match(host.querySelector('[role="alert"]').textContent, /Only the space owner can change Dev mode\./);
    assert.equal(m.devStore.isOn('spc_demo'), on, 'what the server has, not what was pressed');
    assert.ok(button(), 'the same card');
    assert.equal(button().disabled, false);
    server.fail = null;
    await click(button());
    assert.equal(m.devStore.isOn('spc_demo'), !on);
    assert.equal(!!host.querySelector('[role="alert"]'), false, 'the reason goes');
    root.unmount();
  }
});

test('Settings › Dev mode: a second press while the save is on its way sends nothing more', async () => {
  reset({ ...off, on: true, repo: 'demo-org/demo-app', branch: 'main', polled_at: 'x' });
  let release;
  const held = new Promise((r) => (release = r));
  const save = async (space, body) => {
    await held;
    return m.devApi.put(space, body);
  };
  const { host, root } = await mount(h(m.DevModeSettings, { spaceId: 'spc_demo', spaceName: 'Demo', save }));
  await click(host.querySelector('[data-dev-turn-off]'));
  assert.equal(host.querySelector('[data-dev-turn-off]').disabled, true);
  await click(host.querySelector('[data-dev-turn-off]'));
  release();
  await settle(20);
  assert.deepEqual(server.calls.filter(([meth]) => meth === 'PUT').map(([, , b]) => b), [{ on: false }]);
  assert.equal(m.devStore.isOn('spc_demo'), false);
  root.unmount();
});

test('Production mark: only MCP servers and Composio apps, and only when asked for', () => {
  assert.equal(m.canMarkProduction({ id: 'mcp:demo-db' }), true);
  assert.equal(m.canMarkProduction({ id: 'composio:github' }), true);
  assert.equal(m.canMarkProduction({ id: 'composio:Bad Slug' }), false);
  assert.equal(m.canMarkProduction({ id: 'engine:claude' }), false);
  const c = { id: 'mcp:demo-db', kind: 'mcp', name: 'Demo DB', detail: null, status: 'connected', status_detail: null, last_check: null, used_by: [], logins_stored: 'vault', manage: '', production: true };
  const page = (devOn) => m.renderToStaticMarkup(h(m.PluginsPage, { spaceId: 'spc', spaceName: 'Demo', kwants: [], now: 0, devOn, data: { connections: [c], counts: {}, vault: { status: 'ok' }, catalog: [] } }));
  const without = page(false);
  assert.doesNotMatch(without, /data-production-toggle/);
  assert.match(without, /data-production-badge/);
  const withMark = page(true);
  assert.match(withMark, /data-connection="mcp:demo-db"[\s\S]*data-production-toggle/);
  assert.match(withMark, /aria-label="Demo DB is production"/);
  assert.match(withMark, /checked=""/);
});

test('looks: the hard hat, the </> badge, and the turned-off note', () => {
  const hat = m.renderToStaticMarkup(h(m.HardHat));
  assert.match(hat, /title="Working under Dev mode rules"/);
  assert.match(hat, /<svg width="10" height="8"/);
  assert.match(m.renderToStaticMarkup(h(m.DevBadge, { behind: 'var(--kw-surface-side)' })), /&lt;\/&gt;.*kw-dev-caret/);
  const note = m.renderToStaticMarkup(h(m.DevOffNote, { approvals: 'smart', onDismiss: () => {} }));
  assert.match(note, /role="status"/);
  assert.match(note, /Dev mode is off\./);
});

test('nav: /dev is the Dev desk', () => {
  assert.deepEqual(m.parseView('dev')?.view, { kind: 'dev' });
  assert.equal(m.viewSegment({ kind: 'dev' }), 'dev');
});

test('Dev desk: empty What landed, then the Reviews tab by keyboard', async () => {
  reset({ ...off, on: true, repo: 'demo-org/demo-app', polled_at: 'x' });
  m.deskStore._reset();
  const { host, root } = await mount(h(m.DevDeskView, { spaceId: 'spc_demo', spaceName: 'Demo' }));
  await settle(20);
  const tabs = [...host.querySelectorAll('[role="tab"]')];
  assert.deepEqual(tabs.map((t) => t.textContent.replace(/\d+/g, '').trim()), ['What landed', 'Reviews']);
  assert.equal(tabs[0].getAttribute('aria-selected'), 'true');
  assert.doesNotMatch(host.textContent, /Loading/);
  tabs[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  await settle();
  const now = [...host.querySelectorAll('[role="tab"]')];
  assert.equal(now[1].getAttribute('aria-selected'), 'true');
  assert.equal(document.activeElement === now[1], true);
  root.unmount();
});

// Round 2 (Mira's review of #315): B1 toast, S2/S3 setup footer, S1 desk header, S4 tab targets.
test('round 2: the setup footer is sticky, says nothing is posted, and its buttons are 44 px on phone', async () => {
  reset();
  // 0.7.1: the switch no longer opens the sheet; the component is checked on its own.
  const { root } = await mount(h(m.DevModeSetup, { space: { id: 'spc_demo', name: 'Demo' }, initial: null, onCancel() {}, onDone() {} }));
  const footer = document.querySelector('[data-dv-setup-footer]');
  assert.ok(footer.classList.contains('sticky') && footer.classList.contains('bottom-0'));
  assert.ok(footer.classList.contains('pb-[max(16px,env(safe-area-inset-bottom))]'));
  assert.match(footer.textContent, /Only you can turn this on or off\. Nothing is posted to GitHub unless you press Post\./);
  assert.doesNotMatch(document.body.textContent, /without asking/);
  for (const btn of footer.querySelectorAll('button')) assert.ok(btn.classList.contains('min-h-[44px]'), btn.textContent);
  root.unmount();
});

test('round 2: the Dev desk header shows the repo chip and when it was checked; tabs are 44 px on phone', async () => {
  reset();
  m.devStore.set('spc_demo', { ...off, on: true, repo: 'demo-org/demo-app', branch: 'trunk' });
  m.deskStore._reset();
  const { host, root } = await mount(h(m.DevDeskView, { spaceId: 'spc_demo', spaceName: 'Demo' }));
  await settle(20);
  const chip = host.querySelector('[data-dev-repo-chip]');
  // new-look-devdesk: one quiet header line, "Watching <repo> · <branch> · Checked <when>", on every width.
  assert.equal(chip.textContent, 'Watching demo-org/demo-app · trunk');
  assert.ok(chip.closest('[data-dev-desk-line]'), 'in the header line');
  assert.match(host.querySelector('[data-dev-checked]').textContent, /^Checked \d{1,2}:\d\d\u00a0[AP]M$/);
  // new-look-devdesk: tabs are .kw-dv-tab in a segmented .kw-dv-tabs track (44 px under 640 px in devStatus.css).
  for (const t of host.querySelectorAll('[role="tab"]')) assert.ok(t.classList.contains('kw-dv-tab'));
  root.unmount();
  m.devStore.set('spc_demo', { ...off, on: true, repo: null });
  m.deskStore._reset();
  const again = await mount(h(m.DevDeskView, { spaceId: 'spc_demo', spaceName: 'Demo' }));
  await settle(20);
  assert.equal(!!again.host.querySelector('[data-dev-repo-chip]'), false, 'no repo known: no chip');
  again.root.unmount();
});
