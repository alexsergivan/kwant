// prompt-blocks-scoped (#2055 point 3): a "Browser" switch under More options sets the bot's browser_mode
// ("on" or "off"). These render the real NewAgentModal in a DOM; the bot routes are mocked to the server's contract.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'SubmitEvent', 'HTMLFormElement', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.window.HTMLMediaElement && (g.window.HTMLMediaElement.prototype.play = () => Promise.resolve());

const json = (body) => new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
g.fetch = async (url) => {
  const u = String(url);
  if (u.startsWith('/api/mcp/servers')) return json([]);
  if (u.includes('/mcp-servers')) return json({ server_ids: [] });
  if (u.startsWith('/api/capabilities')) return json({ flight_school: false });
  return json([]);
};
g.window.fetch = g.fetch;

const { React, createRoot, NewAgentModal, hasCustomMoreOptions, readBrowserMode } = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { NewAgentModal } from './src/components/NewAgentModal';
  import * as form from './src/newBotForm';
  export const hasCustomMoreOptions = form.hasCustomMoreOptions;
  export const readBrowserMode = form['readBrowserMode'];
`);
import { readFileSync } from 'node:fs';

const settle = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};
const act = async (fn) => {
  await fn();
  await settle();
};

async function open(props = {}) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  const sent = [];
  await act(async () => {
    root.render(
      React.createElement(NewAgentModal, {
        isOpen: true,
        onClose: () => {},
        onSubmit: (d) => {
          sent.push(d);
        },
        ...props,
      }),
    );
  });
  const $ = (sel) => host.querySelector(sel);
  const more = () => $('#agent-more-options');
  const toggle = () => $('[data-more-options]');
  // Controls a person can reach without opening More options.
  const visibleControls = () =>
    [...host.querySelectorAll('form input, form textarea, form select, form button')].filter((el) => !el.closest('[hidden]'));
  const type = async (el, v) => {
    await act(async () => {
      const proto = el.tagName === 'TEXTAREA' ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, v);
      el.dispatchEvent(new window.Event('input', { bubbles: true }));
    });
  };
  const avatarPressed = () => $('[data-avatar-grid] [aria-pressed="true"]')?.getAttribute('title');
  const done = () => {
    root.unmount();
    host.remove();
  };
  return { host, $, more, toggle, visibleControls, type, avatarPressed, sent, done };
}


const sw = (v) => v.$('#agent-browser-mode');
const notes = (v) => v.$('#agent-memory-mode');
const checked = (s) => s?.getAttribute('aria-checked');
const submit = (v) => act(async () => v.$('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true })));
// A bot as the bot routes return it (GET /api/kwants), with or without the new field.
const bot = (extra = {}) => ({ name: 'Pia', title: '', persona_prompt: 'Say hi', soul: '', avatar_sprite: 'architect', preferred_model: 'auto', ...extra });

test('Browser sits right after Notes, on by default, labelled, and says what off does', async () => {
  const v = await open();
  const s = sw(v);
  assert.ok(s, 'the switch is there');
  assert.ok(v.more().contains(s), 'inside More options');
  assert.equal(v.more().hidden, true, 'More options stays closed on a new bot');
  assert.ok(v.$('[data-memory-mode]').nextElementSibling.contains(s), 'directly after Notes');
  assert.equal(s.getAttribute('role'), 'switch');
  assert.equal(checked(s), 'true');
  assert.equal(s.getAttribute('type'), 'button', 'never submits the form');
  assert.equal(document.getElementById(s.getAttribute('aria-labelledby')).textContent.trim(), 'Browser');
  assert.equal(
    document.getElementById(s.getAttribute('aria-describedby')).textContent.replace(/\s+/g, ' ').trim(),
    'Lets this bot use its own browser to open sites, click and sign in. When it’s off, its prompt is shorter, and it can still search the web if its model can.',
  );
  v.done();
});

test('creating with Browser untouched sends no browser_mode, so an older server gets nothing new', async () => {
  const v = await open();
  await v.type(v.$('#agent-name'), 'Helper');
  await submit(v);
  assert.equal(v.sent.length, 1);
  assert.equal('browser_mode' in v.sent[0], false);
  v.done();
});

test('creating with Browser off sends browser_mode "off"', async () => {
  const v = await open();
  await act(async () => v.toggle().click());
  await act(async () => sw(v).click());
  assert.equal(checked(sw(v)), 'false');
  await v.type(v.$('#agent-name'), 'Helper');
  await submit(v);
  assert.equal(v.sent.at(-1).browser_mode, 'off');
  v.done();
});

test('a bot without the field shows Browser on and sends it only once the person turns it off', async () => {
  const v = await open({ initial: bot(), kwantId: 'k1' });
  assert.equal(checked(sw(v)), 'true');
  assert.equal(v.more().hidden, true, 'nothing custom: stays closed');
  await submit(v);
  assert.equal('browser_mode' in v.sent.at(-1), false, 'untouched: not sent to an older server');
  await act(async () => v.toggle().click());
  await act(async () => sw(v).click());
  await submit(v);
  assert.equal(v.sent.at(-1).browser_mode, 'off');
  v.done();
});

test('an off bot reopens with the switch off and More options open; on again sends "on"', async () => {
  const v = await open({ initial: bot({ browser_mode: 'off' }), kwantId: 'k2' });
  assert.equal(checked(sw(v)), 'false');
  assert.equal(v.more().hidden, false, 'More options opens to show it');
  await submit(v);
  assert.equal(v.sent.at(-1).browser_mode, 'off', 'saving something else keeps it off');
  await act(async () => sw(v).click());
  assert.equal(checked(sw(v)), 'true');
  await submit(v);
  assert.equal(v.sent.at(-1).browser_mode, 'on');
  v.done();
});

test('Notes and Browser are independent: all four combinations', async () => {
  for (const memory_mode of ['on', 'off']) {
    for (const browser_mode of ['on', 'off']) {
      const name = `${memory_mode} + ${browser_mode}`;
      const v = await open({ initial: bot({ memory_mode, browser_mode }), kwantId: `k-${memory_mode}-${browser_mode}` });
      if (v.more().hidden) await act(async () => v.toggle().click());
      await act(async () => notes(v).click());
      assert.equal(checked(sw(v)), String(browser_mode === 'on'), `${name}: Notes leaves Browser alone`);
      await submit(v);
      assert.equal(v.sent.at(-1).browser_mode, browser_mode, name);
      const flipped = v.sent.at(-1).memory_mode;
      assert.notEqual(flipped, memory_mode, name);
      await act(async () => sw(v).click());
      await submit(v);
      assert.equal(v.sent.at(-1).memory_mode, flipped, `${name}: Browser leaves Notes alone`);
      v.done();
    }
  }
});

test('the switch waits while saving, and a failed save keeps the choice', async () => {
  let release;
  const v = await open({ initial: bot({ browser_mode: 'on' }), kwantId: 'k3', onSubmit: () => new Promise((r) => (release = r)) });
  await act(async () => v.toggle().click());
  await act(async () => sw(v).click());
  await submit(v);
  assert.equal(sw(v).disabled, true, 'saving: the switch waits');
  await act(async () => release('Could not reach the server.'));
  assert.equal(sw(v).disabled, false);
  assert.equal(checked(sw(v)), 'false', 'a failed save keeps the choice');
  assert.match(v.$('[data-form-footer]').textContent, /Nothing was saved/, "the form's own error line says why");
  v.done();
});

test('readBrowserMode and hasCustomMoreOptions follow the contract', () => {
  assert.equal(readBrowserMode(undefined), 'on');
  assert.equal(readBrowserMode({}), 'on');
  assert.equal(readBrowserMode({ browser_mode: null }), 'on');
  assert.equal(readBrowserMode({ browser_mode: 'on' }), 'on');
  assert.equal(readBrowserMode({ browser_mode: 'off' }), 'off');
  assert.equal(readBrowserMode({ browser_mode: 'OFF' }), 'on', 'only the exact value');
  assert.equal(hasCustomMoreOptions(bot({ browser_mode: 'on' })), false);
  assert.equal(hasCustomMoreOptions(bot({ browser_mode: 'off' })), true);
});

test('App sends browser_mode on create and passes it through on edit', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const create = app.slice(app.indexOf('const handleCreateAgent'), app.indexOf('const handleCreateChannel'));
  assert.match(create, /agentData\.browser_mode \? \{ browser_mode: agentData\.browser_mode \}/);
  const update = app.slice(app.indexOf('const handleUpdateAgent'), app.indexOf('const setBotModel'));
  assert.match(update, /const \{ mcp_server_ids, \.\.\.kwantData \} = agentData;[\s\S]*JSON\.stringify\(kwantData\)/, 'the whole form goes to PUT');
});

test('Browser sites stay editable but say they are not used while Browser is off', async () => {
  const sites = { browser_allowed_sites: ['wikipedia.org'], browser_blocked_sites: [], browser_block_private_network: false };
  const v = await open({ initial: bot({ ...sites }), kwantId: 'k4' });
  const summary = () => v.$('[data-sites-summary]').textContent.replace(/\s+/g, ' ').trim();
  const offLine = () => v.$('[data-browser-sites] [data-sites-browser-off]');
  assert.doesNotMatch(summary(), /Not used/, 'on: the usual summary');
  assert.equal(offLine(), null);
  await act(async () => v.toggle().click());
  await act(async () => sw(v).click());
  assert.equal(summary(), '· Not used while Browser is off');
  assert.equal(offLine().textContent.replace(/\s+/g, ' ').trim(), 'Browser is off for this bot, so these sites are kept but not used.');
  assert.match(offLine().className, /text-zinc-400/, 'not dimmed');
  const fields = [...v.$('[data-browser-sites]').querySelectorAll('input, button')];
  assert.ok(fields.length > 0 && fields.every((el) => !el.disabled), 'still editable');
  await act(async () => sw(v).click());
  assert.doesNotMatch(summary(), /Not used/);
  assert.equal(offLine(), null);
  v.done();
});
