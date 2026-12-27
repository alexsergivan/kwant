// mac-link S3 (autonomy/mac-link/s3-brief.md, design.md): what a person's own Mac shares has a section of its own in
// Plugins & MCPs, Choose bots there also says how bots may use it, and the chat line and the approval card follow the
// Mac. Rendered here; the address the Mac app opens and the live updates are in macServersApp.test.mjs. Made-up names.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'CustomEvent', 'MutationObserver', 'DOMParser', 'localStorage', 'sessionStorage', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = globalThis.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.HTMLElement.prototype.scrollTo = function () {};
globalThis.CSS ??= { escape: (s) => String(s) };
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };

/** Every request, in order, as "PUT /address {body}"; `answers` maps "METHOD /address" (or the address) to its answer. */
let asked = [];
let answers = {};
const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
globalThis.fetch = dom.window.fetch = async (url, init = {}) => {
  const method = init.method ?? 'GET';
  asked.push(`${method} ${url}${init.body ? ` ${init.body}` : ''}`);
  const a = answers[`${method} ${url}`] ?? answers[String(url)];
  const body = typeof a === 'function' ? await a() : a;
  if (body instanceof Response) return body;
  return body === undefined ? json({}, 404) : json(body);
};

const m = await loadBundled(`
  export { createElement } from 'react';
  export { flushSync } from 'react-dom';
  export { createRoot } from 'react-dom/client';
  export { PluginsPage } from './src/components/PluginsPage';
  export { ServerBotsSheet } from './src/components/ServerBotsSheet';
  export { McpServersModal } from './src/components/McpServersModal';
  export { ToolFailureLine } from './src/components/ToolFailureLine';
  export { ModernApprovalCard, approvalAction } from './src/components/ModernApprovalCard';
  export { parseToolFailureMeta } from './src/toolFailures';
  export { formToPayload, serverToForm, validateMcpForm } from './src/mcp';
`);

const mounted = new Set();
const mount = (C, props) => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  const render = (p) => m.flushSync(() => root.render(m.createElement(C, p)));
  const unmount = () => {
    if (!mounted.delete(unmount)) return;
    m.flushSync(() => root.unmount());
    host.remove();
  };
  mounted.add(unmount);
  render(props);
  return { host, render, unmount };
};
afterEach(() => {
  for (const u of [...mounted]) u();
  document.body.replaceChildren();
  asked = [];
  answers = {};
});
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (what, get) => {
  const end = Date.now() + 3000;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) assert.fail(`waited 3 s, still missing: ${what}`);
    await wait(5);
  }
};
const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const click = (el) => m.flushSync(() => el.click());
const buttons = (el) => [...el.querySelectorAll('button')].map((b) => b.getAttribute('aria-label') ?? text(b));

// ── Plugins & MCPs ───────────────────────────────────────────────────────────────────────────

const NOW = new Date(2026, 11, 27, 22, 30).getTime();
const noop = () => {};
const ANN = { id: 'k1', name: 'Ann', avatar_sprite: 'mouse' };
const BEN = { id: 'k2', name: 'Ben', avatar_sprite: 'mouse' };
const CY = { id: 'k3', name: 'Cy', avatar_sprite: 'mouse' };
const by = (...ks) => ks.map(({ id, name }) => ({ id, name }));
const conn = (over = {}) => ({ id: 'mcp:gh', kind: 'mcp', name: 'github', detail: 'api.githubcopilot.com', status: 'connected', status_detail: null, last_check: null, used_by: by(ANN), logins_stored: 'kwnt', manage: '', ...over });
const onMac = (id, over = {}) => conn({ id: `mcp:${id}`, name: 'Roblox_Studio', detail: '', used_by: by(ANN, BEN), logins_stored: 'none', ...over });
const listOf = (...connections) => ({ connections, counts: {}, vault: { status: 'ok' }, catalog: [] });
const share = (id, over = {}) => ({ server_id: id, name: 'Roblox_Studio', state: 'ready', problem: null, shared: true, approval: 'ask', tool_count: 12, ...over });
const mac = (over = {}) => ({ id: 'd1', label: 'Oleks’s Mac', online: true, last_seen: null, shares: [share('r1')], ...over });
const props = (over = {}) => ({ spaceId: 'spc', spaceName: 'Studio', kwants: [ANN, BEN, CY], teams: [], now: NOW, data: listOf(conn(), onMac('r1')), macs: [mac()], phone: false, onManageTools: noop, onAddServer: noop, onSignIn: noop, onOpenLooseEnds: noop, ...over });
const page = (over) => mount(m.PluginsPage, props(over));
const group = (host, id = 'd1') => host.querySelector(`[data-device-group="${id}"]`);
const heads = (host) => [...host.querySelectorAll('h2')].map(text);
/** One share alone on the Mac: its row, second line, bots line and buttons. */
const rowWith = (s, c = {}, macOver = {}) => {
  const v = page({ data: listOf(onMac('r1', c)), macs: [mac({ shares: [share('r1', s)], ...macOver })] });
  const row = v.host.querySelector('[data-mac-row]');
  const out = { state: row?.dataset.macRow, about: text(row?.querySelector('[data-about]')), bots: text(row?.querySelector('[data-used-by]')), buttons: row ? buttons(row) : [], warns: /text-warn/.test(row?.querySelector('[data-about]')?.className ?? '') };
  v.unmount();
  return out;
};

test('S3 section: a Mac has its own section between Connected and Add an app, with its name and Online; its server is not in Connected', () => {
  const { host } = page();
  const order = heads(host);
  const at = order.indexOf('On Oleks’s Mac');
  assert.ok(at > 0, order.join(' | '));
  assert.match(order[at - 1], /^Connected/);
  assert.match(order[at + 1], /^Add an app/);
  assert.equal(text(group(host).querySelector('[data-device-status]')), 'Online');
  assert.match(text(group(host)), /These run on your Mac\. Bots can use them while kwant is open there\./);
  assert.equal(host.querySelectorAll('[data-connection="mcp:r1"]').length, 1);
  assert.equal(host.querySelector('[data-connection="mcp:r1"]').hasAttribute('data-plugin-state'), false, 'not a row of Connected');
  assert.equal(host.querySelectorAll('[data-connection="mcp:gh"][data-plugin-state]').length, 1, 'the other server stays there');
});

test('S3 section: a working row says its tools and how bots ask, who uses it, and offers Choose bots and Manage tools', () => {
  assert.deepEqual(rowWith({}), { state: 'ready', about: '12 tools. Bots ask you first, unless you chose Always allow.', bots: 'Ann and Ben', buttons: ['Choose bots for Roblox Studio', 'Manage tools for Roblox Studio'], warns: false });
  assert.equal(rowWith({ tool_count: 1 }).about, '1 tool. Bots ask you first, unless you chose Always allow.');
  assert.equal(rowWith({ tool_count: null }).about, 'Bots ask you first, unless you chose Always allow.');
});

test('S3 section: a row that follows each bot says so', () => {
  assert.equal(rowWith({ approval: 'bot' }).about, '12 tools. Each bot’s own approval setting decides.');
});

test('S3 section: starting and didn’t start say what to do on the Mac; only Choose bots is offered', () => {
  const starting = rowWith({ state: 'starting', tool_count: null });
  assert.equal(starting.about, 'Starting on your Mac…');
  assert.deepEqual(starting.buttons, ['Choose bots for Roblox Studio']);
  const failed = rowWith({ state: 'failed', tool_count: null, problem: 'spawn ENOENT /Users/x/bin' }, { status: 'error' });
  assert.equal(failed.about, 'Didn’t start on your Mac. Open Share in kwant’s menu there to see why.');
  assert.equal(failed.warns, true);
  assert.deepEqual(failed.buttons, ['Choose bots for Roblox Studio']);
});

test('S3 section: turned off on the Mac offers only Remove, which asks first', async () => {
  const off = rowWith({ state: 'stopped', shared: false }, { status: 'stopped' });
  assert.equal(off.about, 'Turned off on your Mac. Turn it on there to use it again.');
  assert.equal(off.bots, '');
  assert.deepEqual(off.buttons, ['Remove Roblox Studio']);

  const { host } = page({ data: listOf(onMac('r1', { status: 'stopped' })), macs: [mac({ shares: [share('r1', { state: 'stopped', shared: false })] })] });
  answers['DELETE /api/mcp/servers/r1'] = {};
  answers['/api/connections'] = listOf();
  click(host.querySelector('[data-remove]'));
  assert.equal(text(host.querySelector('[data-remove-question]')), 'Remove Roblox Studio? Bots using it lose these tools.');
  await until('the focus on Keep it', () => document.activeElement?.hasAttribute('data-keep'));
  assert.deepEqual(asked.filter((a) => !a.startsWith('GET ')), [], 'nothing is removed by the first press');
  click(host.querySelector('[data-keep]'));
  await until('the focus back on Remove', () => document.activeElement?.hasAttribute('data-remove'));
  click(host.querySelector('[data-remove]'));
  click(host.querySelector('[data-remove-yes]'));
  await until('the request', () => asked.some((a) => a.startsWith('DELETE /api/mcp/servers/r1')));
});

test('S3 section: an offline Mac says when it was last there, and its rows keep their buttons', () => {
  const said = (last_seen) => {
    const v = page({ macs: [mac({ online: false, last_seen, shares: [share('r1', { state: 'offline' })] })] });
    const out = [text(group(v.host)?.querySelector('[data-device-status]')), group(v.host)?.dataset.deviceOnline, buttons(v.host.querySelector('[data-mac-row]') ?? v.host).length, /Bots can’t use these right now\. Open kwant on your Mac to bring them back\./.test(text(v.host))];
    v.unmount();
    return out;
  };
  const at = (...d) => new Date(...d).toISOString();
  const time = (h, min) => new Date(2026, 0, 1, h, min).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  assert.deepEqual(said(at(2026, 11, 27, 21, 40)), [`Offline, last seen today at ${time(21, 40)}`, 'false', 2, true]);
  assert.deepEqual(said(at(2026, 11, 26, 9, 5)), [`Offline, last seen yesterday at ${time(9, 5)}`, 'false', 2, true]);
  assert.match(said(at(2026, 11, 3, 9, 5))[0], /^Offline, last seen on Dec 3 at /);
  assert.equal(said(null)[0], 'Offline');
});

test('S3 section: switched off in Manage tools here while the Mac still shares it', () => {
  const row = rowWith({}, { status: 'off', used_by: [] });
  assert.equal(row.about, 'No bot can use it until you turn it on in Manage tools.');
  assert.deepEqual(row.buttons, ['Choose bots for Roblox Studio', 'Manage tools for Roblox Studio']);
});

test('S3 section: two Macs are two sections, each with its own rows and state', () => {
  const { host } = page({
    data: listOf(onMac('r1'), onMac('b1', { name: 'Blender' })),
    macs: [mac(), mac({ id: 'd2', label: 'Studio Mac', online: false, shares: [share('b1', { name: 'Blender', state: 'offline' })] })],
  });
  assert.deepEqual([...host.querySelectorAll('[data-device-group]')].map((s) => [text(s.querySelector('h2')), s.dataset.deviceOnline, [...s.querySelectorAll('[data-mac-row] h3')].map(text)]), [
    ['On Oleks’s Mac', 'true', ['Roblox Studio']],
    ['On Studio Mac', 'false', ['Blender']],
  ]);
});

test('S3 section: a Mac without a name is "your Mac"', () => {
  assert.ok(heads(page({ macs: [mac({ label: '' })] }).host).includes('On your Mac'));
});

test('S3 section: a Mac whose servers are in another space gets no section here', () => {
  const { host } = page({ data: listOf(conn()) });
  assert.equal(host.querySelectorAll('[data-device-group]').length, 0);
  const card = host.querySelector('[data-no-mac]');
  assert.match(text(card), /^Apps on your own Mac/);
  assert.equal(card.querySelector('a'), null, 'the app is already on a Mac');
});

test('S3 no Mac yet: the card with Get the Mac app; on a phone without the button', () => {
  const card = (over) => page({ data: listOf(conn()), macs: [], ...over }).host.querySelector('[data-no-mac]');
  const wide = card();
  assert.match(text(wide), /^Apps on your own Mac ?Open this server in the kwant Mac app, then choose Share in its menu bar menu\./);
  const get = wide.querySelector('a');
  assert.match(text(get), /^Get the Mac app/);
  assert.match(get.getAttribute('href'), /^https:\/\//);
  assert.equal(get.getAttribute('rel'), 'noopener noreferrer');
  const phone = card({ phone: true });
  assert.match(text(phone), /^Apps on your own Mac/);
  assert.equal(phone.querySelector('a'), null);
});

test('S3 not the owner: somebody else who sees the space gets no section, no card and no error', async () => {
  for (const status of [401, 403]) {
    answers = { '/api/connections': listOf(conn()), '/api/device-link/devices': () => json({ error: 'Only the person can see this.' }, status) };
    const { data: _d, macs: _m, now: _n, ...live } = props();
    const v = mount(m.PluginsPage, live);
    await until('the list', () => v.host.querySelector('[data-connection="mcp:gh"]'));
    await wait(20);
    assert.equal(v.host.querySelectorAll('[data-device-group], [data-no-mac]').length, 0, String(status));
    assert.deepEqual([...v.host.querySelectorAll('[role="alert"]')].map(text).filter((t) => !t.startsWith('Telegram')), [], String(status));
    assert.doesNotMatch(text(v.host), /Only the person can see this/);
    v.unmount();
  }
});

const LONG = 'Studio tools for the very long evening build of the obby map with friends 12345678'.slice(0, 80);
const EVIL = '<b>Studio</b>\n<img src=x onerror=alert(1)>\u202eMac';
const ARABIC = 'ماك أوليكس';

test('S3 names: 80 characters, markup and Arabic are shown as text on one line, with their own reading direction', () => {
  for (const [label, name, shownLabel, shownName] of [
    [LONG, LONG, LONG, LONG],
    [EVIL, EVIL, '<b>Studio</b> <img src=x onerror=alert(1)>Mac', '<b>Studio</b> <img src=x onerror=alert(1)>Mac'],
    [ARABIC, ARABIC, ARABIC, ARABIC],
  ]) {
    const { host, unmount } = page({ macs: [mac({ label, shares: [share('r1', { name })] })] });
    const h2 = group(host)?.querySelector('h2');
    assert.equal(h2?.textContent, `On ${shownLabel}`);
    assert.equal(h2.querySelector('bdi')?.textContent, shownLabel);
    const h3 = host.querySelector('[data-mac-row] h3');
    assert.equal(h3.querySelector('bdi')?.textContent, shownName);
    assert.equal(group(host).querySelectorAll('b, img').length, 0);
    for (const h of [h2, h3]) assert.match(h.className, /\[overflow-wrap:anywhere\]/, 'a long name wraps, it never widens the page');
    unmount();
  }
});

test('S3 section: what the Mac says went wrong is never on the page as it came', () => {
  const { host } = page({ macs: [mac({ shares: [share('r1', { state: 'failed', problem: 'spawn ENOENT /Users/x/bin' })] })] });
  assert.equal(text(host.querySelector('[data-mac-row] [data-about]')), 'Didn’t start on your Mac. Open Share in kwant’s menu there to see why.');
  assert.doesNotMatch(text(host), /ENOENT/);
});

test('S3 section: a Mac that goes offline and comes back changes on the page as it is', () => {
  const v = page();
  const status = () => text(group(v.host)?.querySelector('[data-device-status]'));
  assert.equal(status(), 'Online');
  v.render(props({ macs: [mac({ online: false, last_seen: null, shares: [share('r1', { state: 'offline' })] })] }));
  assert.equal(status(), 'Offline');
  v.render(props());
  assert.equal(status(), 'Online');
});

// ── Choose bots ──────────────────────────────────────────────────────────────────────────────

const botsApi = (have, failGive = null) => {
  const calls = [];
  return {
    calls,
    botsWith: async () => have,
    give: async (_s, _ids, chosen) => {
      calls.push(['bots', [...chosen].sort()]);
      if (failGive) throw failGive;
    },
  };
};
const TEAMS = [
  { id: 't1', name: 'Builders', bots: ['k1', 'k2'] },
  { id: 't2', name: 'Test team', bots: ['k3'] },
  { id: 't3', name: 'Art', bots: ['k2'] },
  { id: 't4', name: 'Sound', bots: ['k3'] },
  { id: 't5', name: 'Levels', bots: ['k1', 'k3'] },
];
const sheet = async ({ have = ['k1'], failGive = null, failApproval = null, approval = 'ask', teams = TEAMS, ...over } = {}) => {
  const api = botsApi(have, failGive);
  const done = [];
  const p = (a = approval) => ({
    serverId: 'r1', name: 'Roblox Studio', kwants: [ANN, BEN, CY], phone: false, onClose: () => done.push('closed'), onDone: (who) => done.push(who), api,
    mac: { approval: a, teams, save: async (next) => { api.calls.push(['approval', next]); if (failApproval) throw failApproval; } }, ...over,
  });
  const v = mount(m.ServerBotsSheet, p());
  const root = await until('the bots', () => [...document.querySelectorAll('[data-server-bots-sheet]')].find((s) => s.querySelector('[data-sheet-bot]')));
  return { root, api, done, follow: (a) => v.render(p(a)) };
};
const ticked = (root) => [...root.querySelectorAll('[data-sheet-bot]')].filter((l) => l.querySelector('input').checked).map((l) => l.dataset.sheetBot);
const radio = (root, v) => root.querySelector(`input[type="radio"][value="${v}"]`);
const quick = (root) => [...(root.querySelector('[data-quick-picks]')?.querySelectorAll('button') ?? [])].map(text);

test('S3 Choose bots: Every bot and one button per team, three first, then More teams; a press ticks exactly those bots', async () => {
  const { root } = await sheet();
  assert.deepEqual(quick(root), ['Every bot', 'Builders team', 'Test team', 'Art team', 'More teams']);
  assert.deepEqual(ticked(root), ['k1']);
  click(root.querySelector('[data-quick-every]'));
  assert.deepEqual(ticked(root), ['k1', 'k2', 'k3']);
  click(root.querySelector('[data-quick-team="t2"]'));
  assert.deepEqual(ticked(root), ['k3']);
  click(root.querySelector('[data-quick-more]'));
  assert.deepEqual(quick(root), ['Every bot', 'Builders team', 'Test team', 'Art team', 'Sound team', 'Levels team']);
  await until('the focus on the first new team', () => document.activeElement?.dataset.quickTeam === 't4');
  assert.deepEqual(ticked(root), ['k3'], 'More teams ticks nothing');
});

test('S3 Choose bots: from a Mac’s row, with the space’s own teams; one without bots is left out', async () => {
  const teams = [{ id: 't1', name: 'Builders', lead_kwant_id: 'k1', member_kwants: '["k1","k2"]' }, { id: 't9', name: 'Nobody', lead_kwant_id: '', member_kwants: '[]' }];
  const { host } = page({ teams, connectApi: { ...botsApi(['k3']), connect: async () => ({}), addComposio: async () => ({}) } });
  click(host.querySelector('[data-connection="mcp:r1"] [data-choose-bots]') ?? host.querySelector('button'));
  const root = await until('the sheet', () => document.querySelector('[data-server-bots-sheet] [data-sheet-approval]')?.closest('[data-server-bots-sheet]'));
  assert.match(text(root.querySelector('h2')), /Choose bots for Roblox Studio/);
  assert.deepEqual(quick(root), ['Every bot', 'Builders team']);
  assert.doesNotMatch(text(root), /They ask you before using a tool/, 'the choice below says that here');
});

test('S3 Choose bots: Ask me first or Follow each bot’s own approval setting, each explained and tied to its words', async () => {
  const { root } = await sheet();
  const groupEl = root.querySelector('[role="radiogroup"]');
  assert.equal(text(document.getElementById(groupEl.getAttribute('aria-labelledby'))), 'When a bot wants to use it');
  assert.deepEqual([...groupEl.querySelectorAll('input')].map((i) => [i.getAttribute('aria-label'), i.checked, text(document.getElementById(i.getAttribute('aria-describedby')))]), [
    ['Ask me first', true, 'Always allow on a card still counts, one tool at a time.'],
    ['Follow each bot’s own approval setting', false, 'A bot with approvals off uses your Mac without asking.'],
  ]);
  const ids = [...root.querySelectorAll('[id]')].map((e) => e.id);
  assert.equal(new Set(ids).size, ids.length, 'no id twice, so each one is read with its own words');
  const names = new Set([...groupEl.querySelectorAll('input')].map((i) => i.name));
  assert.equal(names.size, 1, 'one group, so the arrow keys move between them');
});

test('S3 Choose bots: Save sends how bots ask, then the bots, and closes', async () => {
  const { root, api, done } = await sheet();
  click(radio(root, 'bot'));
  click(root.querySelector('[data-quick-team="t1"]'));
  click(root.querySelector('[data-sheet-submit]'));
  await until('done', () => done.length);
  assert.deepEqual(api.calls, [['approval', 'bot'], ['bots', ['k1', 'k2']]]);
  assert.deepEqual(done, [['Ann', 'Ben']]);
});

test('S3 Choose bots: saved from the page, the approval goes to the share’s own address', async () => {
  const { host } = page({ connectApi: { ...botsApi(['k1']), connect: async () => ({}), addComposio: async () => ({}) } });
  answers['PUT /api/device-link/shares/r1'] = {};
  answers['/api/connections'] = listOf(conn(), onMac('r1'));
  click(host.querySelector('[data-connection="mcp:r1"] [data-choose-bots]') ?? host.querySelector('button'));
  const root = await until('the sheet', () => document.querySelector('[data-sheet-approval]')?.closest('[data-server-bots-sheet]'));
  click(radio(root, 'bot'));
  click(root.querySelector('[data-sheet-submit]'));
  await until('the request', () => asked.includes('PUT /api/device-link/shares/r1 {"approval":"bot"}'));
  await until('the sheet to close', () => !document.querySelector('[data-server-bots-sheet]'));
});

test('S3 Choose bots: how bots ask fails, so no bot gets it; the sheet stays open and says so', async () => {
  const { root, api, done } = await sheet({ failApproval: new Error('The server is busy.') });
  click(radio(root, 'bot'));
  click(root.querySelector('[data-sheet-submit]'));
  const error = await until('the words', () => root.querySelector('[data-sheet-error]'));
  assert.equal(text(error), 'Saving how bots ask didn’t work: The server is busy. Nothing else was changed. Try again.');
  assert.deepEqual(api.calls, [['approval', 'bot']]);
  assert.deepEqual(done, []);
  assert.equal(radio(root, 'bot').checked, true, 'the choice is still there');
  assert.equal(root.querySelector('[data-sheet-submit]').disabled, false);
});

test('S3 Choose bots: the bots fail, and the sheet says which half was saved', async () => {
  const { root, api, done } = await sheet({ failGive: new Error('No connection.') });
  click(root.querySelector('[data-sheet-submit]'));
  const error = await until('the words', () => root.querySelector('[data-sheet-error]'));
  assert.equal(text(error), 'Giving Roblox Studio to your bots didn’t work: No connection. How bots ask is saved. Try again.');
  assert.deepEqual(api.calls.map(([k]) => k), ['approval', 'bots']);
  assert.deepEqual(done, []);
});

test('S3 Choose bots: a change made elsewhere reaches the open sheet, until the person picks one here', async () => {
  const { root, follow } = await sheet();
  follow('bot');
  assert.equal(radio(root, 'bot').checked, true);
  click(radio(root, 'ask'));
  follow('bot');
  assert.equal(radio(root, 'ask').checked, true);
});

test('S3 Choose bots: any other server’s sheet is as it was', async () => {
  const { root } = await sheet({ mac: undefined });
  assert.equal(root.querySelectorAll('[data-quick-picks], [data-sheet-approval]').length, 0);
  assert.match(text(root), /Only the bots you tick can use it\. They ask you before using a tool\./);
});

// ── The chat line ────────────────────────────────────────────────────────────────────────────

const lineMeta = (over = {}) => ({ kind: 'tool_failure', kwant_id: 'k1', connection: 'Roblox_Studio', key: 'device:d1', cause: 'device_offline', needs_you: false, fix: null,
  line: 'Ann couldn’t use Roblox Studio: Oleks’s Mac is offline. Open kwant on it.', device: { id: 'd1', server_id: 'r1', why: 'offline' }, ...over });
const line = (over) => mount(m.ToolFailureLine, { meta: m.parseToolFailureMeta(lineMeta(over)), onFix: noop }).host.querySelector('[data-tool-failure-line]');

test('S3 chat line: an offline Mac stands out in amber, without a button and without "Needs you:"', () => {
  const el = line();
  assert.match(el.className, /text-zinc-300/);
  assert.match(el.querySelector('svg').getAttribute('class'), /text-warn/);
  assert.equal(text(el), 'Ann couldn’t use Roblox Studio: Oleks’s Mac is offline. Open kwant on it.');
  assert.equal(el.querySelectorAll('button').length, 0);
});

test('S3 chat line: back again it is quiet, with "It works again." in green', () => {
  const el = line({ line: 'Ann couldn’t use Roblox Studio: Oleks’s Mac was offline.', resolved_at: '2026-12-27T20:30:00Z' });
  assert.match(el.className, /text-zinc-400/);
  assert.doesNotMatch(el.querySelector('svg').getAttribute('class'), /text-warn/);
  assert.match(text(el), /Oleks’s Mac was offline\. It works again\.$/);
  assert.match([...el.querySelectorAll('span')].find((s) => text(s) === 'It works again.').className, /text-ok/);
});

test('S3 chat line: turned off by the person themselves, it is grey from the start', () => {
  const el = line({ line: 'Ann couldn’t use Roblox Studio: it’s turned off on Oleks’s Mac.', device: { id: 'd1', server_id: 'r1', why: 'off' } });
  assert.match(el.className, /text-zinc-400/);
  assert.doesNotMatch(el.querySelector('svg').getAttribute('class'), /text-warn/);
});

// ── The approval card ────────────────────────────────────────────────────────────────────────

const ticket = (device = { id: 'd1', label: 'Oleks’s Mac', online: true }, over = {}) => ({
  id: 'a1', tool_name: 'mcp__Roblox_Studio__start_playtest', details: { server: 'Roblox_Studio', tool: 'start_playtest', arguments: { place: 'Obby' }, kwant_name: 'Ann', ...(device ? { device } : {}) }, ...over,
});
const card = (approval = ticket(), macs = [mac()], over = {}) => {
  const said = [];
  const p = (list) => ({ approval, macs: list, onResolve: (...a) => said.push(a.slice(0, 2)), ...over });
  const v = mount(m.ModernApprovalCard, p(macs));
  const btn = (re) => [...v.host.querySelectorAll('button')].find((b) => re.test(b.getAttribute('aria-label') ?? '') || re.test(text(b)));
  return { host: v.host, said, btn, become: (list) => v.render(p(list)), away: () => v.host.querySelector('[data-approval-mac-offline]') };
};
const AWAY = [mac({ online: false, shares: [share('r1', { state: 'offline' })] })];

test('S3 card: says what runs where: "use start playtest in Roblox Studio on Oleks’s Mac"', () => {
  assert.equal(m.approvalAction(ticket()), 'use start playtest in Roblox Studio on Oleks’s Mac');
  assert.equal(m.approvalAction(ticket({ id: 'd1', label: '' })), 'use start playtest in Roblox Studio on your Mac');
  const { host } = card();
  assert.equal(host.querySelector('[data-approval-place]')?.textContent, 'Roblox Studio on Oleks’s Mac');
  assert.match(text(host), /Ann wants to use start playtest in Roblox Studio on Oleks’s Mac/);
});

test('S3 card: a tool that doesn’t run on a Mac is unchanged', () => {
  assert.equal(m.approvalAction(ticket(null)), 'use start playtest (Roblox_Studio)');
  const { host, away } = card(ticket(null), AWAY);
  assert.equal(!!away(), false);
  assert.equal(host.querySelectorAll('[aria-disabled]').length, 0);
});

test('S3 card: while the Mac is offline a line says so above the buttons, and Allow once and Always allow don’t answer', () => {
  const { host, said, btn, away } = card(ticket(), AWAY);
  assert.equal(text(away()), 'Oleks’s Mac is offline. Open kwant on it, then allow this.');
  assert.equal(away().getAttribute('role'), 'status');
  assert.ok(away().compareDocumentPosition(host.querySelector('[data-approval-actions]')) & Node.DOCUMENT_POSITION_FOLLOWING, 'above the buttons');
  for (const b of [btn(/^Allow once/), btn(/^Always allow/)]) {
    assert.equal(b.getAttribute('aria-disabled'), 'true');
    assert.equal(b.getAttribute('aria-describedby'), away().id);
    assert.equal(b.disabled, false, 'it can still be reached with the keyboard');
    click(b);
  }
  assert.deepEqual(said, []);
});

test('S3 card: Deny and Say why still work while the Mac is offline', () => {
  const { said, btn } = card(ticket(), AWAY, { onSayWhy: noop });
  const deny = btn(/^Deny/);
  assert.equal(deny.hasAttribute('aria-disabled'), false);
  assert.equal(btn(/^Say why/)?.hasAttribute('aria-disabled') ?? false, false);
  click(deny);
  assert.deepEqual(said, [['a1', 'deny']]);
  const allow = btn(/^Allow once/);
  assert.equal(allow.getAttribute('aria-disabled'), 'true');
});

test('S3 card: the Mac goes and comes back while the card is open; the buttons follow and the focus stays', () => {
  const { said, btn, away, become } = card();
  assert.equal(!!away(), false);
  btn(/^Allow once/).focus();
  become(AWAY);
  assert.equal(!!away(), true);
  assert.equal(btn(/^Allow once/).getAttribute('aria-disabled'), 'true');
  assert.equal(document.activeElement === btn(/^Allow once/), true, 'the focus is where it was');
  become([mac()]);
  assert.equal(!!away(), false);
  assert.equal(btn(/^Allow once/).hasAttribute('aria-disabled'), false);
  click(btn(/^Allow once/));
  assert.deepEqual(said, [['a1', 'allow_once']]);
});

test('S3 card: a card from while the Mac was off goes by the Mac now, and by its id, not its name', () => {
  const made = ticket({ id: 'd1', label: 'Oleks’s Mac', online: false });
  assert.equal(!!card(made).away(), false);
  const twin = mac({ id: 'd2', online: false, shares: [] });
  assert.equal(!!card(ticket(), [mac(), twin]).away(), false, 'another Mac of the same name is offline');
  assert.equal(!!card(ticket(), [mac({ online: false }), { ...twin, online: true }]).away(), true);
});

test('S3 card: the waiting card (Skip, Allow) follows the Mac too', () => {
  const waiting = ticket(undefined, { status: 'waiting', expires_at: new Date(Date.now() + 3600e3).toISOString() });
  const { said, btn, away } = card(waiting, AWAY, { waiting: true });
  assert.equal(!!away(), true);
  assert.equal(btn(/^Allow/).getAttribute('aria-disabled'), 'true');
  click(btn(/^Allow/));
  assert.deepEqual(said, []);
});

test('S3 card: a long, marked-up or Arabic name is text and keeps to its own direction', () => {
  for (const [label, shown] of [[LONG, LONG], [EVIL, '<b>Studio</b> <img src=x onerror=alert(1)>Mac'], [ARABIC, ARABIC]]) {
    const { host, away } = card(ticket({ id: 'd1', label }), AWAY);
    const place = host.querySelector('[data-approval-place]');
    assert.equal(place?.textContent, `Roblox Studio on ${shown}`);
    assert.deepEqual([...place.querySelectorAll('bdi')].map((b) => b.textContent), ['Roblox Studio', shown]);
    assert.match(place.className, /\[overflow-wrap:anywhere\]/);
    assert.equal(text(away()), `${shown} is offline. Open kwant on it, then allow this.`);
    assert.equal(host.querySelectorAll('img, b').length, 0);
  }
});

// ── Manage tools ─────────────────────────────────────────────────────────────────────────────

const deviceServer = (over = {}) => ({ id: 'r1', name: 'Roblox_Studio', transport: 'device', command: null, args: [], url: null, env: {}, headers: {}, enabled: true, scope: 'all', timeout_secs: 60, created_at: '',
  device: { id: 'd1', label: 'Oleks’s Mac', online: true, last_seen: null, approval: 'ask', shared: true }, ...over });

test('S3 Manage tools: a Mac’s server says "Runs on Oleks’s Mac", with no address and no command to fill in', async () => {
  answers['/api/mcp/servers'] = [deviceServer()];
  const { host } = mount(m.McpServersModal, { isOpen: true, onClose: noop, kwants: [ANN, BEN] });
  const within = () => document.body;
  await until('the server', () => /Roblox_Studio/.test(text(within())));
  assert.match(text(within()), /Runs on Oleks’s Mac/);
  assert.doesNotMatch(text(within()), /Connects to a URL/);
  const edit = [...within().querySelectorAll('button')].find((b) => /^Edit/.test(b.getAttribute('aria-label') ?? '') || text(b) === 'Edit');
  assert.ok(edit, 'Edit');
  click(edit);
  await until('the form', () => document.getElementById('mcp-name'));
  assert.equal(document.querySelectorAll('#mcp-command, #mcp-url').length, 0);
  assert.doesNotMatch(text(within()), /How does it connect\?/);
  assert.ok(host);
});

test('S3 Manage tools: saving a Mac’s server sends no command and no address', () => {
  const form = m.serverToForm(deviceServer());
  assert.equal(m.validateMcpForm(form), null);
  const { transport, command, args, url, env, headers } = m.formToPayload(form);
  assert.deepEqual({ transport, command, args, url, env, headers }, { transport: 'device', command: null, args: [], url: null, env: {}, headers: {} });
});

// ── Phones ───────────────────────────────────────────────────────────────────────────────────

test('S3 phones: every new button is 44 px high there, and nothing has a fixed width', async () => {
  const css = readFileSync(new URL('../src/styles/plugins.css', import.meta.url), 'utf8');
  assert.match(css, /@container plg \(max-width: 480px\)[\s\S]*?\.plg-btn \{ min-height: 44px;/);
  const { host } = page();
  const acts = [...host.querySelectorAll('[data-mac-row] .plg-acts button')];
  assert.equal(acts.length, 2);
  for (const b of acts) assert.match(b.className, /\bplg-btn\b/);
  const { root } = await sheet();
  const picks = [...root.querySelectorAll('[data-quick-picks] button')];
  assert.equal(picks.length, 5);
  for (const b of picks) assert.match(b.className, /min-h-\[44px\]/);
  for (const l of root.querySelectorAll('[data-sheet-approval] label')) assert.match(l.className, /min-h-\[44px\]/);
});
