// pasted-repo-says-connect-github (Pixel): a repo pasted before GitHub is connected says so and offers
// Connect GitHub, on the Dev mode card and in the desk's Link a repo. Connected from the card's own button,
// the same repo is sent once more. Demo data only: no real repos or tokens, and nothing leaves this process.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });

const REPO = 'demo-org/demo-app';
const OFF = { on: false, repo: null, branch: null, status: 'no_repo', sources: [], repos: [] };
const row = (repo, over = {}) => ({ key: `github.com/${repo}`, repo, host: 'github.com', team: null, team_id: null, from: 'hand', added_by: 'hand', branch: 'main', status: 'watching', ...over });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
let server;
// Answers as the real server does: `on: true` with a repo it can't read still turns Dev mode on, saves no
// repo, and says why in `check`. A team's link is always saved, and its row says what it needs.
g.fetch = g.window.fetch = async (url, init = {}) => {
  const path = String(url).split('?')[0];
  const method = init.method ?? 'GET';
  const body = init.body ? JSON.parse(init.body) : undefined;
  server.calls.push([method, path, body]);
  if (path === '/api/passwords/store') return json({ store: 'local', locked: false, local_count: 0, bitwarden: null, approvals_off: false, exposed: false, risk_accepted: false });
  if (path === '/api/zombie/sources' && method === 'POST') {
    server.connected = true;
    return json({ source: { id: 'src_demo', kind: 'github', label: 'GitHub', enabled: true }, test: null });
  }
  if (!/\/dev_mode$/.test(path)) return json({});
  if (method !== 'PUT') {
    const now = JSON.stringify(server.state);
    if (server.slowRead) await new Promise((r) => setTimeout(r, server.slowRead));
    return json(JSON.parse(now));
  }
  if (typeof body.on === 'boolean') server.state = { ...server.state, on: body.on };
  if (!body.repo) return json(server.state);
  if (body.team) {
    server.state = { ...server.state, status: 'not_connected', repos: [row(body.repo, { team: 'Web', team_id: body.team, from: 'repo', added_by: 'team', status: 'not_connected' })] };
    return json(server.state);
  }
  const name = body.repo.replace(/^https:\/\/github\.com\//, '').replace(/\.git$/, '');
  const state = !server.connected ? 'not_connected' : server.readable.includes(name) ? 'found' : 'not_found';
  if (state !== 'found') return json({ ...server.state, check: { state, repo: name, branch: null, deploy_hint: null } });
  server.state = { ...server.state, repo: name, branch: body.branch ?? 'main', status: 'watching', repos: [row(name, { branch: body.branch ?? 'main' })] };
  return json(server.state);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { parseDevMode, devStore } from './src/devMode';
  export { DevModeSettings } from './src/components/DevModeSettings';
  export { DevStatusLine } from './src/components/DevStatusLine';
  export { GitHubConnectHost, openGitHubConnect } from './src/components/GitHubConnect';
  export { TEAM_REPO_LINES } from './src/components/TeamRepoDevLine';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async (n = 20) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const frame = () => new Promise((r) => setTimeout(r, 60));
const $ = (sel) => document.querySelector(sel);
const click = async (el) => {
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const submit = async (form) => {
  form.dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
};
const type = async (el, value) => {
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(el, value);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(h(React.Fragment, null, el, h(m.GitHubConnectHost)));
  await settle();
  return root;
};
const reset = (over = {}) => {
  document.body.innerHTML = '';
  localStorage.clear();
  m.devStore._reset();
  server = { state: { ...OFF }, connected: false, readable: [REPO], calls: [], ...over };
  m.devStore.set('spc_demo', m.parseDevMode(server.state));
};
const puts = () => server.calls.filter(([meth]) => meth === 'PUT').map(([, , b]) => b);
/** Types a login into the open Connect GitHub form and saves it. */
const connect = async () => {
  await frame();
  const token = $('[data-github-token]');
  assert.ok(token, 'the Connect GitHub form is open');
  token.value = 'demo-not-a-token';
  await submit(token.form);
  await frame();
};
const card = () => mount(h(m.DevModeSettings, { spaceId: 'spc_demo', spaceName: 'Demo' }));
/** The card after pasting a repo and pressing Turn on. */
const pasted = async (over, text = REPO) => {
  reset(over);
  const root = await card();
  await type($('#dv-set-repo'), text);
  await click($('[data-dev-turn-on]'));
  return root;
};
/** Where focus is, in words: a failed compare of two page nodes prints the whole page. */
const focused = () => {
  const el = document.activeElement;
  return el?.matches('[data-dev-settings]') ? 'the card' : `${el?.tagName.toLowerCase()} ${el?.textContent.trim().slice(0, 40)}`.trim();
};
const box = () => $('[data-dev-refused]');

// ---------------------------------------------------------------- the card

test('card, not connected: says to connect GitHub with a button, not Saved; Dev mode is on and the name stays', async () => {
  const root = await pasted();
  assert.equal(m.devStore.isOn('spc_demo'), true);
  assert.equal($('#dv-set-repo').value, REPO);
  assert.equal(box()?.dataset.devRefused, 'not_connected');
  assert.equal(box().querySelector('[role="alert"]').textContent, `Connect GitHub so bots can read ${REPO}. Dev mode is on, with the floor and guards.`);
  assert.equal(box().querySelector('button').textContent, 'Connect GitHub');
  assert.doesNotMatch($('[data-dev-settings]').textContent, /Saved/);
  assert.ok($('#dv-set-repo').getAttribute('aria-describedby').split(' ').includes(box().querySelector('[role="alert"]').id), 'the field names the reason');
  root.unmount();
});

test('card, not found: says to check the name, with no Connect button', async () => {
  const root = await pasted({ connected: true }, 'demo-org/nope');
  assert.equal(box()?.dataset.devRefused, 'not_found');
  assert.match(box().textContent, /^Couldn’t read demo-org\/nope\. Check the name, or that your GitHub connection can see it\./);
  assert.ok(!box().querySelector('button'));
  assert.equal($('#dv-set-repo').value, 'demo-org/nope');
  assert.doesNotMatch($('[data-dev-settings]').textContent, /Saved/);
  root.unmount();
});

test('guard: card, found: Saved as before, with no reason', async () => {
  const root = await pasted({ connected: true });
  assert.ok(!box(), 'no reason shown');
  assert.match($('[data-dev-settings]').textContent, /Saved/);
  assert.equal($('#dv-set-repo').value, REPO);
  assert.deepEqual(puts(), [{ on: true, repo: REPO }]);
  root.unmount();
});

test('card: changing the repo takes the reason away', async () => {
  const root = await pasted();
  assert.ok(box());
  await type($('#dv-set-repo'), 'demo-org/other');
  assert.ok(!box(), 'no reason shown');
  root.unmount();
});

test('card: connected from its button, the same repo and branch are sent once more and it shows as watched', async () => {
  reset();
  const root = await card();
  await type($('#dv-set-repo'), REPO);
  await click($('[data-dev-details]'));
  await type($('#dv-set-branch'), 'develop');
  await click($('[data-dev-turn-on]'));
  assert.equal($('#dv-set-branch').value, 'develop');
  await click(box().querySelector('button'));
  await connect();
  assert.deepEqual(puts(), [{ on: true, repo: REPO, branch: 'develop' }, { on: true, repo: REPO, branch: 'develop' }]);
  assert.ok(!box(), 'no reason shown');
  assert.equal($('[data-dev-watching]')?.textContent, `Watching ${REPO}`);
  assert.equal($('#dv-set-repo').value, REPO);
  assert.equal(focused(), 'the card');
  root.unmount();
});

test('card: a slow read of the space after connecting doesn’t undo the watched repo', async () => {
  const root = await pasted({ slowRead: 80 });
  await click(box().querySelector('button'));
  await connect();
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(puts().length, 2);
  assert.equal(m.devStore.get('spc_demo').repo, REPO);
  assert.equal($('#dv-set-repo').value, REPO);
  assert.equal($('[data-dev-watching]')?.textContent, `Watching ${REPO}`);
  root.unmount();
});

test('card: connected, but the repo still can’t be read: says to check the name, and sends nothing more', async () => {
  const root = await pasted({ readable: [] });
  await click(box().querySelector('button'));
  await connect();
  assert.equal(puts().length, 2);
  assert.equal(box()?.dataset.devRefused, 'not_found');
  assert.ok(!box().querySelector('button'));
  assert.equal($('#dv-set-repo').value, REPO);
  m.openGitHubConnect({ space: 'spc_demo' });
  await connect();
  assert.equal(puts().length, 2, 'once only');
  root.unmount();
});

test('card: nothing is sent after the field was changed, even back to the same name', async () => {
  for (const names of [['demo-org/other'], ['demo-org/other', REPO]]) {
    const root = await pasted();
    await click(box().querySelector('button'));
    for (const name of names) await type($('#dv-set-repo'), name);
    await connect();
    assert.equal(puts().length, 1, names.join(' then '));
    assert.equal($('#dv-set-repo').value, names.at(-1), 'what the person typed stays');
    root.unmount();
  }
});

test('card: nothing is sent after the person left the space', async () => {
  reset();
  const other = m.parseDevMode({ ...OFF, on: true });
  m.devStore.set('spc_other', other);
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  const show = async (id) => {
    root.render(h(React.Fragment, null, h(m.DevModeSettings, { key: id, spaceId: id, spaceName: 'Demo' }), h(m.GitHubConnectHost)));
    await settle();
  };
  await show('spc_demo');
  await type($('#dv-set-repo'), REPO);
  await click($('[data-dev-turn-on]'));
  await click(box().querySelector('button'));
  await show('spc_other');
  await connect();
  assert.equal(puts().length, 1);
  root.unmount();
});

test('card: GitHub connected from another button sends nothing from here', async () => {
  const root = await pasted();
  await click(box().querySelector('button'));
  const elsewhere = document.body.appendChild(document.createElement('button'));
  m.openGitHubConnect({ space: 'spc_demo', anchor: elsewhere });
  await connect();
  assert.equal(puts().length, 1);
  root.unmount();
});

// ---------------------------------------------------------------- the desk's Link a repo

const Desk = ({ teams }) => {
  const state = React.useSyncExternalStore(m.devStore.subscribe, () => m.devStore.get('spc_demo'));
  return h(m.DevStatusLine, { spaceId: 'spc_demo', state, teams });
};
/** The desk after typing a repo into Link a repo and pressing Save. */
const linked = async (over, teams = [], text = REPO) => {
  reset({ state: { ...OFF, on: true }, ...over });
  const root = await mount(h(Desk, { teams }));
  await click($('[data-dv-status-action="link"]'));
  await type($('[data-dv-link-form] input'), text);
  await submit($('[data-dv-link-form]'));
  return root;
};

test('desk, no team, not connected: says to connect GitHub with a button that opens the form in place', async () => {
  const root = await linked();
  const form = $('[data-dv-link-form]');
  assert.match(form.textContent, /Connect GitHub so bots can read demo-org\/demo-app\. Dev mode is on/);
  assert.match(form.textContent, /Save adds it to this space’s repos\. Bots only read it\./, 'nothing was added yet');
  assert.equal(form.querySelector('input').value, REPO);
  await click(form.querySelector('[data-dv-link-connect]'));
  await connect();
  assert.equal(puts().length, 1, 'the person presses Save');
  assert.doesNotMatch($('[data-dv-link-form]').textContent, /Connect GitHub so bots/, 'connected now, so the reason is gone');
  assert.match($('[data-dv-link-form]').textContent, /Save adds it to this space’s repos\. Bots only read it\./, 'still the person’s press');
  assert.equal($('[data-dv-link-form] input').value, REPO);
  assert.equal(focused(), 'button Save');
  await submit($('[data-dv-link-form]'));
  assert.ok(!$('[data-dv-link-form]'), 'linked');
  assert.match($('[data-dv-status-text]').textContent, /demo-org\/demo-app/);
  root.unmount();
});

test('desk, no team, not found: says to check the name, with no Connect button', async () => {
  const root = await linked({ connected: true, readable: [] });
  assert.match($('[data-dv-link-form]').textContent, /Couldn’t read demo-org\/demo-app\. Check the name, or that your GitHub connection can see it\./);
  assert.ok(!$('[data-dv-link-connect]'));
  root.unmount();
});

test('desk, a link with a sign-in in it: neither the sentence nor the field shows it', async () => {
  const root = await linked({}, [], `https://demo:not-a-real-one@github.com/${REPO}.git`);
  assert.match($('[data-dv-link-form]').textContent, /Connect GitHub so bots can read demo-org\/demo-app\./);
  assert.equal($('[data-dv-link-form] input').value, `https://github.com/${REPO}.git`);
  assert.doesNotMatch(JSON.stringify(puts()), /not-a-real-one/);
  root.unmount();
});

test('guard: desk, with a team, not connected: the link is saved and the line offers Connect GitHub', async () => {
  const root = await linked({}, [{ id: 'team_web', name: 'Web' }]);
  assert.deepEqual(puts(), [{ on: true, repo: REPO, team: 'team_web' }]);
  assert.ok(!$('[data-dv-link-form]'));
  assert.equal($('[data-dv-status-action="connect"]')?.textContent, 'Connect GitHub');
  root.unmount();
});

// ---------------------------------------------------------------- the team line

test('team line, Dev mode off: points to the Dev mode card in Space settings', () => {
  assert.equal(m.TEAM_REPO_LINES.off, 'Dev mode can watch this repo: turn it on in Space settings › General, on the Dev mode card.');
});
