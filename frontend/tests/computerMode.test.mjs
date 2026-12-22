import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

// The sound effects module reads its mute flag on load.
globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  export * from './src/computerMode';
  export { ComputerModeControl, ComputerModeChip, LocalBrowserNote, OpenWindowButton, SignInLine } from './src/components/ComputerModeSwitch';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);

const settings = (mode, local = true, vm = true, reasons = {}, window = {}, isolates = ['browser', 'kwnt_shell']) => ({
  mode,
  available: { local, vm },
  reasons: { local: null, vm: null, ...reasons },
  window: { visible: false, available: false, reason: null, ...window },
  isolates,
  claudeVm: null,
});
const api = (state, extra = {}) => ({ state, select: () => {}, dismissError: () => {}, setWindow: () => {}, windowPending: false, ...extra });
const render = (C, state) => m.renderToStaticMarkup(m.createElement(C, { api: api(state) }));
const ready = (s) => ({ ...m.initialSwitchState, settings: s });

test('parseComputerSettings accepts the contract and rejects anything else', () => {
  const ok = m.parseComputerSettings({ mode: 'vm', available: { local: false, vm: true }, reasons: { local: 'No Chrome found', vm: null } });
  assert.deepEqual(ok, settings('vm', false, true, { local: 'No Chrome found' }));
  assert.equal(m.parseComputerSettings({ mode: 'VM', available: {} }), null);
  assert.equal(m.parseComputerSettings({ mode: 'local' }), null);
  assert.equal(m.parseComputerSettings(null), null);
  // Missing reasons and non-boolean availability are tolerated, read as false/null.
  assert.deepEqual(m.parseComputerSettings({ mode: 'local', available: { local: 1, vm: true } }), settings('local', false, true));
});

test('unavailableReason uses the server reason, with a fallback', () => {
  assert.equal(m.unavailableReason(settings('local', true, false, { vm: 'Docker is not installed' }), 'vm'), 'Docker is not installed');
  assert.match(m.unavailableReason(settings('local', true, false), 'vm'), /VM \(browser and built-in shell isolated\) isn't available/);
  assert.equal(m.unavailableReason(settings('local'), 'vm'), null);
});

test('a failed PUT reverts the control and keeps the error', () => {
  let s = m.switchReducer(m.initialSwitchState, { type: 'loaded', settings: settings('local') });
  s = m.switchReducer(s, { type: 'start', mode: 'vm' });
  assert.equal(m.shownMode(s), 'vm');
  s = m.switchReducer(s, { type: 'failed', error: 'Docker is not running' });
  assert.equal(m.shownMode(s), 'local');
  assert.equal(s.error, 'Docker is not running');
  s = m.switchReducer(s, { type: 'start', mode: 'vm' });
  assert.equal(s.error, null, 'a new attempt clears the old error');
  s = m.switchReducer(s, { type: 'saved', settings: settings('vm') });
  assert.equal(m.shownMode(s), 'vm');
  assert.equal(s.pending, null);
});

test('a refetch while saving does not override the pending choice', () => {
  let s = m.switchReducer(ready(settings('local')), { type: 'start', mode: 'vm' });
  s = m.switchReducer(s, { type: 'loaded', settings: settings('local') });
  assert.equal(m.shownMode(s), 'vm');
});

test('saveComputerMode surfaces the 400 error body and network failures', async () => {
  const realFetch = globalThis.fetch;
  try {
    globalThis.fetch = async () => new Response(JSON.stringify({ error: 'Docker is not installed' }), { status: 400 });
    assert.deepEqual(await m.saveComputerMode('vm'), { ok: false, error: 'Docker is not installed' });
    globalThis.fetch = async () => new Response('oops', { status: 500 });
    assert.deepEqual(await m.saveComputerMode('vm'), { ok: false, error: 'Switching failed (HTTP 500).' });
    globalThis.fetch = async () => { throw new TypeError('offline'); };
    assert.deepEqual(await m.saveComputerMode('vm'), { ok: false, error: 'Could not reach the server.' });
    let body;
    globalThis.fetch = async (_u, init) => { body = init.body; return new Response(JSON.stringify(settings('vm')), { status: 200 }); };
    assert.deepEqual(await m.saveComputerMode('vm'), { ok: true, settings: settings('vm') });
    assert.equal(body, '{"mode":"vm"}');
    globalThis.fetch = async () => new Response('', { status: 404 });
    assert.equal(await m.fetchComputerSettings(), null, 'older servers without the route hide the switch');
  } finally {
    globalThis.fetch = realFetch;
  }
});

test('control: both available', () => {
  const html = render(m.ComputerModeControl, ready(settings('local')));
  assert.match(html, /role="radiogroup"/);
  assert.match(html, /aria-checked="true"[^>]*>.*Local computer/);
  assert.match(html, /Uses your Chrome and your files\.</);
  assert.doesNotMatch(html, /Commands ask/);
  assert.match(html, /VM \(browser and built-in shell isolated\)/);
  assert.match(html, /The browser and built-in shell run in Docker containers, away from your files\./);
  assert.match(html, /Claude, Codex and Grok still run on this computer, with their own file and shell tools\./);
  assert.doesNotMatch(html, /VM \(isolated\)/);
  assert.doesNotMatch(html, /disabled=""/);
  assert.doesNotMatch(html, /Unavailable/);
});

test('isolates: parsed from the server, honest default for older servers', () => {
  const base = { mode: 'vm', available: { local: true, vm: true }, reasons: {} };
  assert.deepEqual(m.parseComputerSettings({ ...base, isolates: ['browser', 'kwnt_shell', 7] }).isolates, ['browser', 'kwnt_shell']);
  assert.deepEqual(m.parseComputerSettings(base).isolates, ['browser', 'kwnt_shell']);
  assert.deepEqual(m.parseComputerSettings({ ...base, isolates: 'all' }).isolates, ['browser', 'kwnt_shell']);
});

test('VM copy follows what the server says it isolates', () => {
  const now = m.vmCopy(['browser', 'kwnt_shell']);
  assert.equal(now.label, 'VM (browser and built-in shell isolated)');
  assert.match(now.note, /Claude, Codex and Grok still run on this computer/);
  // compose stack: only the browser is isolated, and the card says the built-in shell isn't there
  const browserOnly = m.vmCopy(['browser']);
  assert.equal(browserOnly.label, 'VM (browser isolated)');
  assert.equal(browserOnly.hint, 'The browser runs in a Docker container, away from your files.');
  assert.match(browserOnly.note, /built-in shell isn't available in this setup/);
  assert.doesNotMatch(`${browserOnly.label} ${browserOnly.hint}`, /built-in shell/);
  const bo = render(m.ComputerModeControl, ready(settings('vm', false, true, {}, {}, ['browser'])));
  assert.match(bo, /VM \(browser isolated\)/);
  assert.doesNotMatch(bo, /browser and built-in shell/);
  const full = m.vmCopy(['browser', 'kwnt_shell', 'cli_agents']);
  assert.equal(full.label, 'VM (isolated)');
  assert.equal(full.note, null);
  const html = render(m.ComputerModeControl, ready(settings('vm', true, true, {}, {}, ['browser', 'kwnt_shell', 'cli_agents'])));
  assert.match(html, /VM \(isolated\)/);
  assert.doesNotMatch(html, /still run on this computer/);
  assert.equal(m.modeLabel('vm'), 'VM (browser and built-in shell isolated)');
});

test('control: one unavailable is disabled and says why', () => {
  const html = render(m.ComputerModeControl, ready(settings('local', true, false, { vm: 'Docker is not installed' })));
  assert.match(html, /aria-disabled="true"[^>]*disabled=""[^>]*>.*VM \(browser and built-in shell isolated\)/);
  assert.match(html, /Unavailable: Docker is not installed/);
});

const LINUX_DOCKER_REASON =
  'Docker is not installed or not running. Docker is optional: only VM mode (a browser of its own for each bot) ' +
  'needs it, and Local mode works without it. To use VM mode, install Docker: curl -fsSL https://get.docker.com | ' +
  'sudo sh && sudo usermod -aG docker $USER   (then log in again), or set KWNT_BROWSER_CDP_URL to a private Chromium';

const MAC_DOCKER_REASON =
  'Docker is not installed or not running. Docker is optional: only VM mode (a browser of its own for each bot) ' +
  'needs it, and Local mode works without it. To use VM mode, install and open Docker Desktop: brew install --cask docker, ' +
  'or download it from https://www.docker.com/products/docker-desktop/';

test('needsDocker and dockerInstallCommand read the server reason, not any other unavailable reason', () => {
  assert.equal(m.needsDocker(LINUX_DOCKER_REASON), true);
  assert.equal(m.needsDocker(MAC_DOCKER_REASON), true);
  assert.equal(m.needsDocker('No browser service is set for this container.'), false);
  assert.equal(m.needsDocker(null), false);
  assert.equal(m.dockerInstallCommand(LINUX_DOCKER_REASON), 'curl -fsSL https://get.docker.com | sudo sh && sudo usermod -aG docker $USER');
  assert.equal(m.dockerInstallCommand(MAC_DOCKER_REASON), 'brew install --cask docker');
});

test('control: an unavailable default mode is never drawn as checked, and VM names Docker with a copyable command', () => {
  const html = render(m.ComputerModeControl, ready(settings('vm', true, false, { vm: LINUX_DOCKER_REASON })));
  assert.doesNotMatch(html, /aria-checked="true"/, 'no card claims to be in use when the default mode cannot run');
  assert.match(html, /aria-checked="false"[^>]*>.*VM/);
  assert.match(html, /VM needs Docker on this computer\. Install it, or use Local\./);
  assert.match(html, /<pre[^>]*aria-label="Docker install command"[^>]*>curl -fsSL https:\/\/get\.docker\.com \| sudo sh &amp;&amp; sudo usermod -aG docker \$USER<\/pre>/);
  assert.doesNotMatch(html, /Unavailable: Docker is not installed or not running/, 'the short line replaces the raw prose, not text-warn');
});

test('control: the Docker command sits outside the disabled button, where it can be selected and copied', () => {
  const html = render(m.ComputerModeControl, ready(settings('vm', true, false, { vm: LINUX_DOCKER_REASON })));
  const firstButtonEnd = html.indexOf('</button>');
  const secondButtonEnd = html.indexOf('</button>', firstButtonEnd + 1);
  const preStart = html.indexOf('<pre');
  assert.ok(secondButtonEnd > 0 && preStart > secondButtonEnd, 'the copyable command renders after the VM button closes, not nested inside the disabled button');
  assert.match(html, /Copy<\/button>/, 'a Copy button sits next to the command');
});

test('control: VM default without Docker still lets a keyboard user reach Local', () => {
  const html = render(m.ComputerModeControl, ready(settings('vm', true, false, { vm: LINUX_DOCKER_REASON })));
  assert.match(html, /tabindex="0"[^>]*>.*Local computer/, 'Local becomes reachable when the saved VM default cannot run');
  assert.match(html, /aria-disabled="true"[^>]*tabindex="-1"[^>]*disabled=""/, 'the unavailable VM card stays out of tab order');
});

test('control: the cards top-align so one growing taller does not stretch the other', () => {
  const html = render(m.ComputerModeControl, ready(settings('local')));
  assert.match(html, /role="radiogroup"[^>]*class="[^"]*items-start/);
});

test('control: PUT failed shows the error inline on the saved mode', () => {
  const html = render(m.ComputerModeControl, { settings: settings('local'), pending: null, error: 'Docker is not running' });
  assert.match(html, /role="alert"[^>]*>.*Docker is not running/);
  assert.match(html, /aria-checked="true"[^>]*>.*Local computer/);
});

test('control and chip render nothing before the setting loads', () => {
  assert.equal(render(m.ComputerModeControl, m.initialSwitchState), '');
  assert.equal(render(m.ComputerModeChip, m.initialSwitchState), '');
});

test('chip names the current mode and offers the other one', () => {
  const vm = render(m.ComputerModeChip, ready(settings('vm')));
  assert.match(vm, />VM</);
  assert.match(vm, /Click to switch to Local computer/);
  const blocked = render(m.ComputerModeChip, ready(settings('local', true, false, { vm: 'Docker is not installed' })));
  assert.match(blocked, /disabled=""/);
  assert.match(blocked, /VM \(browser and built-in shell isolated\) is unavailable: Docker is not installed/);
});

test('chipLook: honest tone and words for every state (#1799 in the chip)', () => {
  const vm = m.chipLook(settings('vm'), ready(settings('vm')), 'vm');
  assert.deepEqual(vm, { tone: 'vm', title: 'Using VM (browser and built-in shell isolated). Click to switch to Local computer.' });

  const local = m.chipLook(settings('local'), ready(settings('local')), 'local');
  assert.deepEqual(local, { tone: 'local', title: 'Using Local computer. Click to switch to VM (browser and built-in shell isolated).' });

  const pendingState = m.switchReducer(ready(settings('local')), { type: 'start', mode: 'vm' });
  const pending = m.chipLook(settings('local'), pendingState, 'vm');
  assert.deepEqual(pending, { tone: 'vm', title: 'Switching to VM (browser and built-in shell isolated)…' });

  const vmDown = settings('vm', true, false, { vm: LINUX_DOCKER_REASON });
  const unavailable = m.chipLook(vmDown, ready(vmDown), 'vm');
  assert.equal(unavailable.tone, 'unavailable');
  assert.equal(unavailable.title, m.VM_NEEDS_DOCKER_LINE);

  const otherDown = settings('vm', true, false, { vm: 'No browser service is set for this container.' });
  const otherReason = m.chipLook(otherDown, ready(otherDown), 'vm');
  assert.equal(otherReason.tone, 'unavailable');
  assert.equal(otherReason.title, "VM (browser and built-in shell isolated) can't run here: No browser service is set for this container. Click to use Local computer.");
});

test('chip: the saved default mode that cannot run is drawn neutral, not sky, with the Docker line', () => {
  const vmDown = settings('vm', true, false, { vm: LINUX_DOCKER_REASON });
  const html = render(m.ComputerModeChip, ready(vmDown));
  assert.match(html, /border-zinc-800 bg-zinc-950\/60 text-zinc-400/);
  assert.doesNotMatch(html, /border-sky-500/, 'the chip must not look "in use" when the mode cannot run');
  assert.doesNotMatch(html, /border-warn/);
  assert.match(html, new RegExp(m.VM_NEEDS_DOCKER_LINE.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
  assert.doesNotMatch(html, /disabled=""/, 'Local always runs, so the click to switch stays enabled');
});

test('local note text', () => {
  assert.match(m.renderToStaticMarkup(m.createElement(m.LocalBrowserNote)), /Your bots&#x27;? Chrome is open as a window on your computer\./);
});

test('the window flag parses, defaults to the in-app view and only counts in local mode', () => {
  const parsed = m.parseComputerSettings({
    mode: 'local', available: { local: true, vm: false }, reasons: {},
    window: { visible: true, available: false, reason: 'no display' },
  });
  assert.deepEqual(parsed.window, { visible: true, available: false, reason: 'no display' });
  assert.equal(m.showsLocalWindow(parsed), true);
  // older servers have no window field: local streams in the app
  const old = m.parseComputerSettings({ mode: 'local', available: { local: true, vm: true } });
  assert.deepEqual(old.window, { visible: false, available: false, reason: null });
  assert.equal(m.showsLocalWindow(old), false);
  assert.equal(m.showsLocalWindow({ ...parsed, mode: 'vm' }), false);
  assert.equal(m.showsLocalWindow(null), false);
});

test('open-as-window button: local in-app only, disabled with the reason when no display', () => {
  const btn = (s, extra) => m.renderToStaticMarkup(m.createElement(m.OpenWindowButton, { api: api(ready(s), extra), label: true }));
  assert.equal(btn(settings('vm', true, true, {}, { available: true })), '');
  assert.equal(btn(settings('local', true, true, {}, { visible: true, available: true })), '');
  const ok = btn(settings('local', true, true, {}, { available: true }));
  assert.match(ok, /Open as window/);
  assert.doesNotMatch(ok, /disabled=""/);
  const blocked = btn(settings('local', true, true, {}, { reason: 'no display' }));
  assert.match(blocked, /disabled=""/);
  assert.match(blocked, /Can&#x27;t open a window: no display/);
  assert.match(btn(settings('local', true, true, {}, { available: true }), { windowPending: true }), /aria-busy="true"/);
});

test('the note offers to bring the browser back, and saveLocalWindow sends the flag', async () => {
  let asked = null;
  const note = m.renderToStaticMarkup(m.createElement(m.LocalBrowserNote, { api: api(ready(settings('local')), { setWindow: (v) => (asked = v) }) }));
  assert.match(note, /Show it here instead/);
  const realFetch = globalThis.fetch;
  try {
    let call;
    globalThis.fetch = async (url, init) => { call = { url, init }; return new Response(JSON.stringify(settings('local', true, true, {}, { visible: true, available: true })), { status: 200 }); };
    const r = await m.saveLocalWindow(true);
    assert.equal(r.ok, true);
    assert.equal(r.settings.window.visible, true);
    assert.equal(call.url, '/api/settings/computer/window');
    assert.equal(call.init.method, 'PUT');
    assert.equal(call.init.body, '{"visible":true}');
    globalThis.fetch = async () => new Response(JSON.stringify({ error: 'no display' }), { status: 400 });
    assert.deepEqual(await m.saveLocalWindow(true), { ok: false, error: 'no display' });
    globalThis.fetch = async () => new Response('', { status: 502 });
    assert.deepEqual(await m.saveLocalWindow(false), { ok: false, error: 'Could not bring the browser back (HTTP 502).' });
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.equal(asked, null, 'rendering alone does not switch');
});

test('a sign-in Google refuses gets one line, and on the desktop one button that opens Chrome until signed in', async () => {
  const line = (signIn) => m.renderToStaticMarkup(m.createElement(m.SignInLine, { signIn, api: api(ready(settings('local'))) }));
  assert.equal(line(null), '');
  const desktop = line({ text: 'Google only allows sign-in in a normal Chrome window.', action: 'Sign in in Chrome' });
  assert.match(desktop, /Google only allows sign-in in a normal Chrome window\./);
  assert.match(desktop, /<button[^>]*>.*Sign in in Chrome<\/button>/);
  const server = line({ text: "Google doesn't allow sign-in from a browser on a server. Sign in on this site with email instead, or connect Google in Plugins &amp; MCPs.", action: null });
  assert.doesNotMatch(server, /<button/);
  const realFetch = globalThis.fetch;
  try {
    let body;
    globalThis.fetch = async (_url, init) => { body = init.body; return new Response(JSON.stringify(settings('local', true, true, {}, { visible: true, available: true })), { status: 200 }); };
    assert.equal((await m.saveLocalWindow(true, true)).ok, true);
    assert.equal(body, '{"visible":true,"until_signed_in":true}');
  } finally {
    globalThis.fetch = realFetch;
  }
});
