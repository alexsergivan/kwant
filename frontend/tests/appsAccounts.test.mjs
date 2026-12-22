// Settings › Apps & accounts (0.9.5, autonomy/apps-accounts/brief.md): AI accounts named by engine with who uses
// them (an unused account never "needs you"), and the 3-step Connect sheet where picking bots turns the app on.
// plugins-page moved the app tiles and Advanced to Plugins & MCPs, so the sheet opens from there.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.CSS ??= { escape: (x) => String(x).replace(/[^\w-]/g, (c) => '\\' + c) };

const m = await loadBundled(`
  export * from './src/appsAccounts';
  export { parseView, viewSegment, SPACE_SETTINGS_TABS } from './src/nav';
  export { AppsAccounts, ConnectSheet } from './src/components/AppsAccounts';
  export { PluginsPage } from './src/components/PluginsPage';
  export { EnginesPanel } from './src/components/EnginesPanel';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const h = m.createElement;

const WARNING = "Composio keeps your app sign-ins on Composio's servers.";
const composio = (over = {}) => ({
  id: 'composio', kind: 'mcp', name: 'Composio', description: 'Hundreds of apps.', optional: true, added: false, connection_id: null,
  enabled: false, logins_stored: 'composio', warning: WARNING, add: '/api/connections/composio', ...over,
});
const acct = (id, over = {}) => ({
  id: `account:${id}`, kind: 'account', name: 'This machine', detail: 'claude · me@example.com', status: 'connected', status_detail: null,
  last_check: null, used_by: [], logins_stored: 'kwnt', manage: `/api/profiles/${id}`, ...over,
});
const profile = (id, engine, over = {}) => ({
  id, engine, name: id, kind: 'system', enabled: true, is_default: false, priority: 0, home_dir: null, has_key: false, signed_in: true,
  account_label: null, limited_until: null, last_error: null, ...over,
});
const bots = [
  { id: 'k1', name: 'Ann', approvals_effective: 'ask' },
  { id: 'k2', name: 'Ben', approvals_effective: 'ask' },
  { id: 'k3', name: 'Cody', approvals_effective: 'off' },
];

// ── DOM helpers ──────────────────────────────────────────────────────────────────────────────
const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  document.body.replaceChildren();
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = async (C, props) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(C, props));
  await settle();
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  // The sheet renders into <body>, so look there.
  return document.body;
};
const text = (el) => el.textContent.replace(/\s+/g, ' ').trim();
const button = (host, t) => [...host.querySelectorAll('button')].find((b) => text(b).startsWith(t));
const click = async (el) => {
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const type = async (el, v) => {
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(el, v);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};
const submit = async (host) => {
  host.querySelector('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
};

const fakeApi = (over = {}) => {
  const calls = [];
  return {
    calls,
    addComposio: async (b) => (calls.push(['add', b]), { connection_id: 'mcp:cmp1' }),
    connect: async (slug) => (calls.push(['connect', slug]), { redirect_url: 'https://composio.dev/auth/x' }),
    give: async (s, all, chosen) => void calls.push(['give', s, all, chosen]),
    botsWith: async () => ['k2'],
    ...over,
  };
};
const sheetProps = (over = {}) => ({
  app: m.APP_TILES[0], composio: composio(), kwants: bots, spaceName: 'Home', spaceMode: 'ask', onClose: () => {}, onDone: () => {}, phone: false, ...over,
});

// ── The sheet's three steps ──────────────────────────────────────────────────────────────────

test('the sheet says what bots can do and that it goes through Composio, then shows three steps with every bot ticked (36f)', () => {
  const html = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps()));
  for (const t of ['Connect Gmail', 'Your bots will be able to', 'Read and search your mail', 'Through Composio, a service with a free plan', 'Add your free Composio key', 'kwant bots use Composio to sign in to apps; the key is free.', 'Composio API key', 'Get a free key', 'Sign in to Gmail', 'Which bots get it?', 'All 3 bots in Home get it, turned on.', 'Choose bots', 'Free plan: 10,000 tool calls a month.']) {
    assert.ok(html.includes(t), `sheet shows "${t}"`);
  }
  assert.ok(!html.includes('Composio is a service with a free plan that signs'), 'step 1 says why once, in one line');
  assert.equal((html.match(/data-sheet-step="/g) ?? []).length, 3);
  assert.equal((html.match(/type="checkbox"[^>]*checked/g) ?? []).length, 3, 'every bot is preselected');
  assert.match(html, /role="dialog"/);
  assert.match(html, /aria-modal="true"/);
  for (const t of ['MCP', 'Composio link', 'user_id', 'toolkit', 'server URL', 'connector']) assert.ok(!html.includes(t), `no "${t}" on the main path`);
  assert.ok(html.includes('href="https://dashboard.composio.dev"'), 'the key link goes to the Composio dashboard');
  assert.ok(!html.includes('Turn on in Tools'));
});

test('no key stops at step 1 with words, and no bot stops at step 3', async () => {
  const api = fakeApi();
  const host = await mount(m.ConnectSheet, sheetProps({ api }));
  await submit(host);
  assert.match(text(host.querySelector('[data-sheet-error="1"]')), /^Paste your Composio API key first\./);
  await type(host.querySelector('[data-sheet-step="1"] input'), 'ck_abc');
  assert.equal(host.querySelector('[data-sheet-error="1"]'), null, 'typing clears the key error');
  await click(host.querySelector('[data-sheet-choose]'));
  for (const b of host.querySelectorAll('[data-sheet-bot] input')) await click(b);
  assert.match(text(host.querySelector('[data-sheet-who-line]')), /^None until you tick one\.$/);
  await click(host.querySelector('[data-sheet-choose]'));
  assert.ok(host.querySelector('[data-sheet-bots]').hidden, 'fold closed again with nobody ticked');
  await submit(host);
  assert.equal(host.querySelector('[data-sheet-bots]').hidden, false, 'the error opens the fold so the chips are there to tick');
  assert.match(text(host.querySelector('[data-sheet-error="3"]')), /Tick at least one bot/);
  await click(host.querySelector('[data-sheet-bot] input'));
  assert.equal(host.querySelector('[data-sheet-error="3"]'), null, 'ticking a bot clears the bot error');
  assert.deepEqual(api.calls, [], 'nothing is sent until the form is whole');
});

test('Add key saves the key on its own, then the sign-in step opens', async () => {
  const api = fakeApi();
  const host = await mount(m.ConnectSheet, sheetProps({ api }));
  assert.ok(host.querySelector('[data-sheet-signin]') === null, 'no sign-in before the key');
  await type(host.querySelector('[data-sheet-step="1"] input'), ' ck_abc ');
  await click(host.querySelector('[data-sheet-add-key]'));
  assert.deepEqual(api.calls[0], ['add', { api_key: 'ck_abc', enabled: false }], 'added off, for no bot yet');
  assert.ok(host.querySelector('[data-sheet-key-added]'));
  assert.ok(host.querySelector('[data-sheet-signin]'), 'Sign in to Gmail is there now');
});

test('Composio refusing the key shows its reason at step 1, next to the key', async () => {
  const { ConnectionsError } = await loadBundled(`export { ConnectionsError } from './src/connections';`);
  const api = fakeApi({ addComposio: async () => { throw new ConnectionsError('Composio didn’t accept this key. Copy your key again from your Composio dashboard.', 400); } });
  const host = await mount(m.ConnectSheet, sheetProps({ api, initial: { key: 'ck_bad', picked: ['k1'] } }));
  await submit(host);
  assert.match(text(host.querySelector('[data-sheet-error="1"]')), /Composio didn’t accept this key\. .*Open your API keys/);
  assert.equal(host.querySelector('[data-sheet-step="1"] input').getAttribute('aria-invalid'), 'true');
});

test('picking one bot adds Composio and gives it to just that bot, then says so', async () => {
  const api = fakeApi();
  let done = null;
  const host = await mount(m.ConnectSheet, sheetProps({ api, onDone: (r) => (done = r) }));
  await type(host.querySelector('[data-sheet-step="1"] input'), 'ck_abc');
  await click(host.querySelector('[data-sheet-choose]'));
  await click(host.querySelector('[data-sheet-bot="k2"] input'));
  await click(host.querySelector('[data-sheet-bot="k3"] input'));
  assert.match(text(host), /Ann gets it, turned on/);
  await submit(host);
  assert.deepEqual(api.calls[0], ['add', { api_key: 'ck_abc', enabled: false }], 'added off: only the picks turn it on');
  assert.deepEqual(api.calls[1], ['give', 'cmp1', ['k1', 'k2', 'k3'], ['k1']]);
  assert.deepEqual({ app: done.app.slug, who: done.who }, { app: 'gmail', who: ['Ann'] }, 'the page words the result once it knows the sign-in');
});

test('with Composio set up the sheet starts at the app’s own sign-in and the bots that have it now', async () => {
  const api = fakeApi();
  const host = await mount(m.ConnectSheet, sheetProps({ api, composio: composio({ added: true, enabled: true, connection_id: 'mcp:cmp1', can_connect: true }) }));
  assert.ok(!host.querySelector('[data-sheet-add-key]'), 'no key to add again');
  assert.equal(host.querySelectorAll('[data-sheet-step]').length, 2);
  assert.ok(host.querySelector('[data-sheet-bot="k2"] input').checked, 'Ben has it already');
  assert.ok(!host.querySelector('[data-sheet-bot="k1"] input').checked);
  g.window.open = () => null;
  await click(host.querySelector('[data-sheet-signin]'));
  assert.deepEqual(api.calls[0], ['connect', 'gmail']);
  await submit(host);
  assert.deepEqual(api.calls[1], ['give', 'cmp1', ['k1', 'k2', 'k3'], ['k2']]);
});

test('Composio down while starting the app sign-in says so at step 1', async () => {
  const api = fakeApi({ connect: async () => { throw new Error("Composio couldn't be reached; try again later."); } });
  const host = await mount(m.ConnectSheet, sheetProps({ api, composio: composio({ added: true, enabled: true, connection_id: 'mcp:cmp1', can_connect: true }) }));
  g.window.open = () => null;
  await click(host.querySelector('[data-sheet-signin]'));
  const t = text(host.querySelector('[data-sheet-error="1"]'));
  assert.match(t, /Composio couldn’t be reached, so the Gmail sign-in didn’t open\. Try again in a minute\./);
  assert.equal(t.match(/try again/gi).length, 1, 'the server\'s own "try again later" isn\'t repeated');
});

test('a refused Composio key says so and doesn’t blame an outage', async () => {
  const { ConnectionsError } = await loadBundled(`export { ConnectionsError } from './src/connections';`);
  const api = fakeApi({ connect: async () => { throw new ConnectionsError('Composio refused the API key saved with the Composio connector.', 409); } });
  const host = await mount(m.ConnectSheet, sheetProps({ api, composio: composio({ added: true, enabled: true, connection_id: 'mcp:cmp1', can_connect: true }) }));
  g.window.open = () => null;
  await click(host.querySelector('[data-sheet-signin]'));
  const t = text(host.querySelector('[data-sheet-error="1"]'));
  assert.match(t, /Composio didn’t accept your saved key, so the Gmail sign-in can’t start\. Replace the key in Plugins & MCPs, under Composio\./);
  assert.doesNotMatch(t, /may be down/);
});

test('focus moves into the sheet (a modal: Tab is trapped by useEscapeLayer) and Escape closes it', async () => {
  let closed = 0;
  const host = await mount(m.ConnectSheet, sheetProps({ onClose: () => closed++ }));
  const dialog = host.querySelector('[role="dialog"]');
  assert.ok(dialog.contains(document.activeElement), 'focus moves into the sheet');
  document.activeElement.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  assert.equal(closed, 1);
});

test('the approval line follows the bots’ real approvals and never promises "asks first" when off', () => {
  assert.equal(m.approvalLine('Send mail', [bots[0]], 'ask').tone, 'ok');
  assert.equal(m.approvalLine('Send mail', [bots[0]], 'ask').text, 'Send mail only after you say yes');
  assert.match(m.approvalLine('Send mail', [bots[2]], 'ask').text, /without asking/);
  const mixed = m.approvalLine('Send mail', [bots[0], bots[2]], 'ask');
  assert.match(mixed.text, /Cody won’t ask first/);
  assert.doesNotMatch(m.approvalLine('Send mail', [], 'off').text, /say yes/);
  // F3 (Ada): smart asks before anything outward, so it gets the same line as ask.
  assert.deepEqual(m.approvalLine('Send mail', [{ name: 'X', approvals_effective: 'smart' }], 'ask'), { text: 'Send mail only after you say yes', tone: 'ok' });
  assert.match(m.approvalLine('Send mail', [bots[2]], 'ask').text, /\(approvals are off\)$/);
  assert.equal(mixed.text, 'Send mail: Cody won’t ask first (approvals off); the others ask you');
  const html = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps({ initial: { picked: ['k3'] } })));
  assert.match(html, /data-sheet-approval="warn"/);
  assert.ok(!html.includes('only after you say yes'));
});

// ── A bot pick turns the tool on ─────────────────────────────────────────────────────────────

const fakeServer = ({ enabled = false, lists = { k1: ['s9'], k2: ['s9', 'cmp1'], k3: ['cmp1'] } } = {}) => {
  const calls = [];
  const server = { id: 'cmp1', name: 'Composio', transport: 'http', command: null, args: [], env: {}, url: 'https://backend.composio.dev/v3/mcp/x', headers: { 'x-api-key': '••••' }, enabled, oauth: null, disabled_for_kwants: [] };
  const f = async (url, init = {}) => {
    const method = init.method ?? 'GET';
    calls.push([method, url, init.body ? JSON.parse(init.body) : undefined]);
    const kw = url.match(/^\/api\/kwants\/(\w+)\/mcp-servers$/);
    const ok = (b) => ({ ok: true, status: 200, json: async () => b });
    if (kw && method === 'GET') return ok({ server_ids: lists[kw[1]] });
    if (kw && method === 'PUT') return (lists[kw[1]] = JSON.parse(init.body).server_ids, ok({ server_ids: lists[kw[1]] }));
    if (url === '/api/mcp/servers/cmp1' && method === 'GET') return ok(server);
    if (url === '/api/mcp/servers/cmp1' && method === 'PUT') return (server.enabled = JSON.parse(init.body).enabled, ok(server));
    return { ok: false, status: 404, json: async () => ({ error: 'nope' }) };
  };
  return { f, calls, lists, server };
};

test('a bot pick gives the server to exactly the picked bots and turns it on, keeping their other tools', async () => {
  const s = fakeServer();
  await m.giveServerTo('cmp1', ['k1', 'k2', 'k3'], ['k1'], s.f);
  assert.deepEqual(s.lists, { k1: ['s9', 'cmp1'], k2: ['s9'], k3: [] });
  assert.equal(s.server.enabled, true);
  const put = s.calls.find(([meth, url]) => meth === 'PUT' && url === '/api/mcp/servers/cmp1');
  assert.equal(put[2].enabled, true, 'the same call Tools’ on/off switch makes');
  assert.equal(put[2].url, 'https://backend.composio.dev/v3/mcp/x');
});

test('a server that is already on is not saved again, and no pick only takes it away', async () => {
  const on = fakeServer({ enabled: true });
  await m.giveServerTo('cmp1', ['k1', 'k2', 'k3'], ['k2', 'k3'], on.f);
  assert.ok(!on.calls.some(([meth, url]) => meth === 'PUT' && url.startsWith('/api/mcp/servers/')));
  assert.ok(!on.calls.some(([meth]) => meth === 'PUT'), 'nobody’s list changed');
  const none = fakeServer();
  await m.giveServerTo('cmp1', ['k1', 'k2', 'k3'], [], none.f);
  assert.equal(none.server.enabled, false);
  assert.deepEqual(none.lists, { k1: ['s9'], k2: ['s9'], k3: [] });
});

test('giving fails with the server’s own words', async () => {
  const f = async () => ({ ok: false, status: 500, json: async () => ({ error: 'Database is locked' }) });
  await assert.rejects(m.giveServerTo('cmp1', ['k1'], ['k1'], f), /Database is locked/);
  await assert.rejects(m.giveServerTo('cmp1', ['k1'], ['k1'], async () => { throw new TypeError('fetch failed'); }), /Couldn’t reach kwant/);
});

// ── AI accounts and the needs-you count ──────────────────────────────────────────────────────

test('an unused account that isn’t signed in is a quiet Sign in, never "needs you"', () => {
  const used = acct('p1', { status: 'needs_sign_in', used_by: [{ id: 'k1', name: 'Ann' }] });
  const unused = acct('p2', { name: 'Work', detail: 'codex', status: 'needs_sign_in' });
  assert.equal(m.accountNeedsYou(used), true);
  assert.equal(m.accountNeedsYou(unused), false);
});

// ── The page ─────────────────────────────────────────────────────────────────────────────────

const data = (over = {}) => ({
  connections: [acct('sys', { used_by: [{ id: 'k1', name: 'Ann' }, { id: 'k2', name: 'Ben' }] }), acct('p2', { name: 'Work', detail: 'codex', status: 'needs_sign_in' })],
  counts: {}, vault: { status: 'ok' }, catalog: [composio()], ...over,
});
const pageProps = (over = {}) => ({
  spaceName: 'Home', spaceMode: 'ask', kwants: bots, data: data(), profiles: [profile('sys', 'claude'), profile('p2', 'codex', { kind: 'cli_home', signed_in: false, priority: 1 })],
  engines: [{ id: 'claude', name: 'Claude', kind: 'cli', status: 'ready', enabled: true, ready: true, models: [] }, { id: 'codex', name: 'Codex', kind: 'cli', status: 'ready', enabled: true, ready: true, models: [] }],
  manageAccounts: () => h('p', null, 'MANAGE'), pluginsLine: h('p', { 'data-plugins-line': '' }, 'PLUGINS'), ...over,
});
/** Plugins & MCPs, where the tiles are. */
const pluginsProps = (over = {}) => ({ spaceId: 'spc_home', spaceName: 'Home', spaceMode: 'ask', kwants: bots, data: data(), phone: false, ...over });

test('the page is the line to Plugins & MCPs, then AI accounts; no tiles, search or Advanced', () => {
  const html = m.renderToStaticMarkup(h(m.AppsAccounts, pageProps()));
  const order = ['data-apps-accounts', 'data-plugins-line', 'data-ai-accounts', 'data-manage-accounts'].map((k) => html.indexOf(k));
  assert.ok(order.every((i, n) => i > 0 && (n === 0 || i > order[n - 1])), `order ${order}`);
  assert.doesNotMatch(html, /data-app-tile|data-find-input|data-apps-advanced|data-catalog=|Advanced/, 'nothing is in two places');
  assert.match(html, /The AI your bots think with, and dictation\./);
  assert.ok(html.includes('data-quiet-sign-in'), 'the unused Codex account offers a quiet Sign in');
  assert.ok(!html.includes('data-ai-needs'), 'and nothing "needs you"');
  // Decision 2: the order groups are the list, so each account shows once, with who uses it.
  const ai = html.slice(html.indexOf('data-ai-accounts'));
  assert.equal((ai.match(/data-account-title/g) ?? []).length, 2, 'each account once');
  assert.match(ai, /Used by Ann and Ben/);
  assert.match(ai, /Signed in on this computer/);
  assert.doesNotMatch(ai, /This machine|MANAGE/, 'sign-ins and keys stay collapsed');
  // F13: the summary is a phone-sized target.
  assert.match(html, /<summary class="[^"]*min-h-\[44px\][^"]*"[^>]*>[\s\S]*?Sign-ins and settings/);
});

test('a used account that can’t run counts as needing you', () => {
  const html = m.renderToStaticMarkup(
    h(m.AppsAccounts, pageProps({ data: data({ connections: [acct('sys', { status: 'needs_sign_in', used_by: [{ id: 'k1', name: 'Ann' }] })] }) })),
  );
  assert.match(html, /data-ai-needs[^>]*>1 needs you/);
});

test('a tile on Plugins & MCPs opens the Connect sheet and Escape closes it', async () => {
  const host = await mount(m.PluginsPage, pluginsProps({ connectApi: fakeApi() }));
  await click(host.querySelector('[data-app-tile="slack"]'));
  assert.equal(text(document.querySelector('[role="dialog"] h2')), 'Connect Slack');
  document.activeElement.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  assert.equal(document.querySelector('[data-connect-sheet]'), null);
});

// 31a (Mira's UX pass on 0.9.31, fix 3): the amber counts only accounts the panel shows bots relying on.
const auto = [{ id: 'k1', name: 'Ann' }, { id: 'k2', name: 'Ben' }];
test('accountsNeedingYou: a signed-out account under Not used never counts, unless a bot is pinned to it or nothing is used', () => {
  const claude = acct('sys', { used_by: auto });
  const codex = acct('p2', { name: 'Work', detail: 'codex', status: 'needs_sign_in', used_by: auto });
  // Mira's state: Claude ready and used, Codex signed out with every auto bot in used_by, nobody pinned.
  assert.equal(m.accountsNeedingYou([claude, codex], ['sys'], []), 0);
  // A bot pinned to Codex can't fail over: that's a real ask.
  assert.equal(m.accountsNeedingYou([claude, codex], ['sys'], ['p2']), 1);
  // The account bots run on is still ranked but out of usage.
  assert.equal(m.accountsNeedingYou([acct('sys', { status: 'limited', used_by: auto }), codex], ['sys'], []), 1);
  // Nothing is used at all: every bad account is worth the amber.
  assert.equal(m.accountsNeedingYou([acct('sys', { status: 'needs_sign_in', used_by: auto }), codex], [], []), 2);
  // Unused (nobody in used_by) stays quiet, whatever the order says.
  assert.equal(m.accountsNeedingYou([acct('p3', { status: 'error' })], [], ['p3']), 0);
});

test('Settings in Mira’s state shows no amber; with a bot pinned to the signed-out Codex it says 1 needs you', () => {
  const conns = [acct('sys', { used_by: auto }), acct('p2', { name: 'Work', detail: 'codex', status: 'needs_sign_in', used_by: auto })];
  const calm = m.renderToStaticMarkup(h(m.AppsAccounts, pageProps({ data: data({ connections: conns }) })));
  assert.ok(!calm.includes('data-ai-needs'), 'Codex is Not used: no "needs you"');
  const pinned = bots.map((b, i) => (i === 0 ? { ...b, preferred_model: 'codex' } : b));
  const ask = m.renderToStaticMarkup(h(m.AppsAccounts, pageProps({ kwants: pinned, data: data({ connections: conns }) })));
  assert.match(ask, /data-ai-needs[^>]*>1 needs you/);
});

// ── Old addresses ────────────────────────────────────────────────────────────────────────────

test('old Settings addresses land where their things are now, and are rewritten', () => {
  assert.ok(m.SPACE_SETTINGS_TABS.includes('apps'));
  for (const old of ['accounts', 'connections', 'tools']) assert.ok(!m.SPACE_SETTINGS_TABS.includes(old));
  for (const seg of ['settings/connections', 'settings/tools', 'connections']) {
    const r = m.parseView(seg);
    assert.deepEqual(r, { view: { kind: 'plugins' }, legacy: true }, seg);
    assert.equal(m.viewSegment(r.view), 'plugins');
  }
  const acc = m.parseView('settings/accounts');
  assert.deepEqual(acc, { view: { kind: 'settings', scope: 'space', tab: 'apps', section: 'accounts' }, legacy: true });
  assert.equal(m.viewSegment(acc.view), 'settings/apps');
  assert.deepEqual(m.parseView('settings/apps'), { view: { kind: 'settings', scope: 'space', tab: 'apps' }, legacy: false });
});

// ── Mira's design check (design-check.md F1–F9) ──────────────────────────────────────────────

const readyComposio = () => composio({ added: true, enabled: true, connection_id: 'mcp:cmp1', can_connect: true });

test('F1: the done line is green only when Composio confirms the app sign-in; otherwise it says what’s left', async () => {
  for (const [signedIn, tone, want] of [
    [true, 'ok', 'Gmail is on for Ann.'],
    [false, 'info', 'Composio is on for Ann. Ann can use Gmail once you’ve signed in to Gmail on Composio.'],
  ]) {
    const host = await mount(m.PluginsPage, pluginsProps({
      data: data({ catalog: [readyComposio()] }), connectApi: fakeApi(), appStatus: async () => ({ connected: signedIn }),
      connectApp: { slug: 'gmail', initial: { picked: ['k1'] }, seq: 1 },
    }));
    await submit(document.querySelector('[data-connect-sheet]'));
    const n = host.querySelector('[data-apps-notice]');
    assert.equal(n?.getAttribute('data-apps-notice'), tone);
    assert.equal(text(n), want);
    for (const u of [...mounted]) u();
  }
});

test('F1: a tile Composio can’t check says "Sign in or choose bots"; a fresh one says what the app is for', () => {
  const tiles = (p) => [...m.renderToStaticMarkup(h(m.PluginsPage, pluginsProps(p))).matchAll(/data-app-tile="(\w+)"[^>]*aria-label="([^"]+)"/g)].map((x) => [x[1], x[2]]);
  const unknown = tiles({ data: data({ catalog: [composio({ added: true, enabled: true, connection_id: 'mcp:cmp1', can_connect: false })] }) });
  assert.equal(unknown.length, 6);
  for (const [slug, label] of unknown) assert.match(label, /Sign in or choose bots$/, slug);
  const fresh = tiles({});
  assert.deepEqual(fresh.map(([s]) => s), ['gmail', 'googlecalendar', 'slack', 'notion', 'shopify', 'github']);
  for (const [slug, label] of fresh) assert.doesNotMatch(label, /Sign in or choose bots/, slug);
});

test('F2: with Composio set up the steps are 1 and 2, and Choose bots alone has no number', () => {
  const ready = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps({ composio: readyComposio() })));
  assert.deepEqual([...ready.matchAll(/data-step-label="(\d+)"/g)].map((x) => x[1]), ['1', '2']);
  const choose = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps({ app: null, composio: readyComposio() })));
  assert.match(choose, /Choose bots for Composio/);
  assert.match(choose, /Picked bots can use every app on your Composio/);
  assert.doesNotMatch(choose, /data-step-label=/);
  assert.doesNotMatch(choose, /Step \d/);
});

test('F4: bot chips show the bot’s face and step 3 says Composio is one connection', () => {
  const html = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps()));
  const chip = html.slice(html.indexOf('data-sheet-bot="k1"'), html.indexOf('data-sheet-bot="k2"'));
  assert.match(chip, /aria-hidden="true"/);
  assert.match(chip, /min-h-\[44px\]/);
  assert.match(html, /data-sheet-one-connection="true">Composio is one connection: the bots that get it can use every app on it, not only Gmail\./);
});

test('F5: the key error sits right under the field and is read with it; an added key ticks step 1', async () => {
  const host = await mount(m.ConnectSheet, sheetProps({ api: fakeApi() }));
  const input = host.querySelector('[data-sheet-step="1"] input');
  await submit(host);
  const err = host.querySelector('[data-sheet-error="1"]');
  assert.equal(err.getAttribute('role'), 'alert');
  assert.ok(input.getAttribute('aria-describedby').split(' ').includes(err.id));
  assert.equal(input.getAttribute('aria-invalid'), 'true');
  const after = [...input.closest('[data-sheet-step]').querySelectorAll('*')];
  assert.ok(after.indexOf(err) > after.indexOf(input), 'error after the input');
  await type(input, 'ck_abc');
  await click(host.querySelector('[data-sheet-add-key]'));
  assert.equal(host.querySelector('[data-sheet-step="1"]').getAttribute('data-done'), 'true');
});

test('Sign-ins and settings has no account list of its own: no "What runs your kwant bots" there', () => {
  const { EnginesPanel } = m;
  const engines = [{ id: 'claude', name: 'Claude Code CLI', kind: 'cli', status: 'ready', enabled: true, ready: true, models: [], checked_at: null, uses: { profile_id: 'sys', label: 'This machine' } }];
  const api = { engines, error: null, rechecking: false, recheck: async () => {}, setEnabled: async () => {}, reload: async () => {} };
  const accounts = { profiles: [profile('sys', 'claude')], error: null, reload: async () => {} };
  const full = m.renderToStaticMarkup(h(EnginesPanel, { api, accounts }));
  assert.match(full, /data-route-summary/, 'the panel still has it elsewhere');
  const here = m.renderToStaticMarkup(h(EnginesPanel, { api, accounts, hideRoutes: true }));
  assert.doesNotMatch(here, /data-route-summary|What runs your/);
  assert.match(here, /Claude Code CLI/, 'sign-ins stay');
});

test('round 5 (qa item 3): the page names bots on auto only on "Used first"; backups name bots pinned there', () => {
  // Rigel's space: Ann and Ben on Auto, Cody pinned to Codex, Gus pinned to Grok, and Grok put first.
  // The server lists auto bots on every engine's main account; the page keeps them to the first row.
  const kwants = [
    { id: 'k1', name: 'Ann', approvals_effective: 'ask', preferred_model: 'auto' },
    { id: 'k2', name: 'Ben', approvals_effective: 'ask', preferred_model: '' },
    { id: 'k3', name: 'Cody', approvals_effective: 'ask', preferred_model: 'codex' },
    { id: 'k4', name: 'Gus', approvals_effective: 'ask', preferred_model: 'grok/grok-4' },
  ];
  const [ann, ben, cody, gus] = kwants.map(({ id, name }) => ({ id, name }));
  const html = m.renderToStaticMarkup(
    h(
      m.AppsAccounts,
      pageProps({
        kwants,
        profiles: [profile('grok', 'grok', { is_default: true, priority: 10 }), profile('claude', 'claude', { is_default: true, priority: 20 }), profile('codex', 'codex', { is_default: true, priority: 30 })],
        engines: ['grok', 'claude', 'codex'].map((id) => ({ id, name: id[0].toUpperCase() + id.slice(1), kind: 'cli', status: 'ready', enabled: true, ready: true, models: [] })),
        data: data({
          connections: [
            acct('grok', { detail: 'grok', used_by: [ann, ben, gus] }),
            acct('claude', { detail: 'claude', used_by: [ann, ben] }),
            acct('codex', { detail: 'codex', used_by: [ann, ben, cody] }),
          ],
        }),
      }),
    ),
  );
  const part = (name) => html.split(`data-group="${name}"`)[1]?.split('data-group=')[0] ?? '';
  assert.match(part('first'), /Used by Ann, Ben and Gus/);
  const backup = part('backup');
  assert.match(backup, /Cody uses it first/);
  assert.doesNotMatch(backup, /Ann|Ben/, 'was "Ann, Ben and Cody use it first" and "Ann and Ben use it first"');
});

// ── 36f connect-preselects-bots: a first connect ticks the space's bots behind "Choose bots" ──────

const ticks = (host) => [...host.querySelectorAll('[data-sheet-bot] input')].filter((i) => i.checked).map((i) => i.closest('[data-sheet-bot]').getAttribute('data-sheet-bot'));

test('36f: a first connect from Plugins & MCPs starts with every bot ticked and the fold closed, and gives it to all of them', async () => {
  const api = fakeApi();
  const host = await mount(m.PluginsPage, pluginsProps({ connectApi: api }));
  await click(host.querySelector('[data-app-tile="gmail"]'));
  const sheet = document.querySelector('[data-connect-sheet="gmail"]');
  assert.deepEqual(ticks(sheet), ['k1', 'k2', 'k3']);
  assert.equal(text(sheet.querySelector('[data-sheet-who-line]')), 'All 3 bots in Home get it, turned on.');
  const choose = sheet.querySelector('[data-sheet-choose]');
  assert.equal(text(choose), 'Choose bots');
  assert.equal(choose.getAttribute('type'), 'button');
  assert.equal(choose.getAttribute('aria-expanded'), 'false');
  const region = sheet.querySelector('[data-sheet-bots]');
  assert.equal(choose.getAttribute('aria-controls'), region.id);
  assert.equal(region.hidden, true, 'the chips wait behind Choose bots');
  assert.match(choose.className, /min-h-\[44px\]/, '44 px on a phone');
  assert.equal(sheet.querySelectorAll('[data-sheet-who-faces] > *').length, 3, 'the bots’ faces next to the line');
  assert.equal(sheet.querySelector('[data-sheet-step="3"]').getAttribute('data-done'), 'true');
  await type(sheet.querySelector('[data-sheet-step="1"] input'), 'ck_abc');
  await submit(sheet);
  assert.deepEqual(api.calls.at(-1), ['give', 'cmp1', ['k1', 'k2', 'k3'], ['k1', 'k2', 'k3']]);
});

test('36f: opening the fold shows every chip ticked; unticking one updates the line, and the guard is unchanged', async () => {
  const api = fakeApi();
  const host = await mount(m.ConnectSheet, sheetProps({ api, initial: { key: 'ck_abc' } }));
  const choose = host.querySelector('[data-sheet-choose]');
  await click(choose);
  assert.equal(choose.getAttribute('aria-expanded'), 'true');
  assert.equal(host.querySelector('[data-sheet-bots]').hidden, false);
  assert.equal(host.querySelectorAll('[data-sheet-bot]').length, 3);
  for (const l of host.querySelectorAll('[data-sheet-bot]')) assert.match(l.className, /min-h-\[44px\]/);
  assert.deepEqual(ticks(host), ['k1', 'k2', 'k3']);
  await click(host.querySelector('[data-sheet-bot="k2"] input'));
  assert.deepEqual(ticks(host), ['k1', 'k3']);
  assert.equal(text(host.querySelector('[data-sheet-who-line]')), 'Ann and Cody get it, turned on.');
  assert.equal(host.querySelector('[data-sheet-who-line]').getAttribute('aria-live'), 'polite');
  assert.equal(host.querySelectorAll('[data-sheet-who-faces] > *').length, 2);
  await submit(host);
  assert.deepEqual(api.calls.at(-1), ['give', 'cmp1', ['k1', 'k2', 'k3'], ['k1', 'k3']]);
  // Unticking the last one shows the same words as before 36f and the submit guard stops it.
  const api2 = fakeApi();
  for (const u of [...mounted]) u();
  const host2 = await mount(m.ConnectSheet, sheetProps({ api: api2, initial: { key: 'ck_abc', choosing: true } }));
  for (const b of host2.querySelectorAll('[data-sheet-bot] input')) await click(b);
  await submit(host2);
  assert.match(text(host2.querySelector('[data-sheet-error="3"]')), /^Tick at least one bot\. Only the bots you tick can use it\./);
  assert.deepEqual(api2.calls, []);
});

test('36f: a chat-card entry keeps exactly its own bot, folded, with that bot named', async () => {
  const api = fakeApi();
  const host = await mount(m.ConnectSheet, sheetProps({ api, initial: { key: 'ck_abc', picked: ['k1'] } }));
  assert.deepEqual(ticks(host), ['k1']);
  assert.equal(text(host.querySelector('[data-sheet-who-line]')), 'Ann gets it, turned on.');
  assert.ok(host.querySelector('[data-sheet-choose]'));
  assert.equal(host.querySelector('[data-sheet-bots]').hidden, true);
  await submit(host);
  assert.deepEqual(api.calls.at(-1), ['give', 'cmp1', ['k1', 'k2', 'k3'], ['k1']]);
});

test('36f: a card with no bot of its own (picked: []) starts like Settings, with every bot', () => {
  const html = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps({ initial: { picked: [] } })));
  assert.equal((html.match(/type="checkbox"[^>]*checked/g) ?? []).length, 3);
  assert.ok(html.includes('All 3 bots in Home get it, turned on.'));
});

test('36f: with Composio already set up the sheet still starts from the bots that have it, chips shown, no fold', async () => {
  const api = fakeApi();
  const host = await mount(m.ConnectSheet, sheetProps({ api, composio: readyComposio() }));
  assert.deepEqual(ticks(host), ['k2'], 'from botsWith, never more');
  assert.equal(host.querySelector('[data-sheet-choose]'), null);
  assert.equal(host.querySelector('[data-sheet-bots]'), null);
  assert.match(text(host), /Ben gets it, turned on\./);
  const none = await mount(m.ConnectSheet, sheetProps({ api: fakeApi({ botsWith: async () => [] }), composio: readyComposio(), app: null }));
  assert.match(text(none.querySelectorAll('[data-connect-sheet]')[1]), /No bot has it\. Tick the ones that should\./);
});

test('36f: a 0-bot space is unchanged; a 1-bot space ticks that bot with no fold', () => {
  const zero = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps({ kwants: [] })));
  assert.ok(zero.includes('Home has no bots yet. Make one first, then come back.'));
  assert.ok(zero.includes('None until you tick one.'));
  assert.ok(!zero.includes('data-sheet-choose'));
  assert.ok(!zero.includes('type="checkbox"'));
  const one = m.renderToStaticMarkup(h(m.ConnectSheet, sheetProps({ kwants: [bots[0]] })));
  assert.ok(!one.includes('data-sheet-choose'));
  assert.equal((one.match(/type="checkbox"[^>]*checked/g) ?? []).length, 1);
  assert.ok(one.includes('Ann gets it, turned on.'));
});

test('36f: bots that arrive after the sheet opens are ticked too, until the person changes a tick', async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const props = sheetProps({ kwants: [] });
  root.render(h(m.ConnectSheet, props));
  await settle();
  root.render(h(m.ConnectSheet, { ...props, kwants: bots }));
  await settle();
  assert.deepEqual(ticks(document.body), ['k1', 'k2', 'k3']);
  await click(document.querySelector('[data-sheet-choose]'));
  await click(document.querySelector('[data-sheet-bot="k1"] input'));
  root.render(h(m.ConnectSheet, { ...props, kwants: [...bots, { id: 'k4', name: 'Dot', approvals_effective: 'ask' }] }));
  await settle();
  assert.deepEqual(ticks(document.body), ['k2', 'k3'], 'a changed pick is kept');
  root.unmount();
  host.remove();
});

test('36f (Mira FIX 1-3): with the fold, 4 or more of N picked says "n of N"; Choose bots sits on its own row', async () => {
  const many = Array.from({ length: 13 }, (_, i) => ({ id: `b${i}`, name: `Bot${i}`, approvals_effective: 'ask' }));
  const host = await mount(m.ConnectSheet, sheetProps({ kwants: many }));
  const line = () => text(host.querySelector('[data-sheet-who-line]'));
  assert.equal(line(), 'All 13 bots in Home get it, turned on.');
  await click(host.querySelector('[data-sheet-choose]'));
  await click(host.querySelector('[data-sheet-bot="b1"] input'));
  assert.equal(line(), '12 of 13 bots get it, turned on.');
  for (const id of ['b0', 'b2', 'b3', 'b4', 'b5', 'b6', 'b7', 'b8', 'b9']) await click(host.querySelector(`[data-sheet-bot="${id}"] input`));
  assert.equal(line(), 'Bot10, Bot11 and Bot12 get it, turned on.', '1 to 3 picked are named');
  const who = host.querySelector('[data-sheet-who]');
  assert.match(who.className, /flex-col/);
  assert.equal(host.querySelector('[data-sheet-choose]').parentElement, who, 'the button is its own row');
  assert.ok(!host.querySelector('[data-sheet-choose]').previousElementSibling.contains(host.querySelector('[data-sheet-choose]')));
  assert.match(text(host.querySelector('[data-sheet-one-connection]')), /the bots that get it can use every app on it, not only Gmail\./);
});
