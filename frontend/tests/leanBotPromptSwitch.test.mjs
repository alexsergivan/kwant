// lean-bot-prompt-switch (#2055): a "Short prompt" switch under More options sets the bot's prompt_mode
// ("standard" or "lean"). These render the real NewAgentModal in a DOM; the bot routes are mocked to the contract.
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

const { React, createRoot, NewAgentModal, hasCustomMoreOptions, readPromptMode, runsOnLocalModel } = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { NewAgentModal } from './src/components/NewAgentModal';
  export { hasCustomMoreOptions, readPromptMode, runsOnLocalModel } from './src/newBotForm';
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


const sw = (v) => v.$('#agent-prompt-mode');
const tip = (v) => v.$('[data-prompt-mode-tip]');
const submit = (v) => act(async () => v.$('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true })));
// A bot as the bot routes return it (GET /api/kwants), with or without the new field.
const bot = (extra = {}) => ({ name: 'Pia', title: '', persona_prompt: 'Say hi', soul: '', avatar_sprite: 'architect', preferred_model: 'auto', ...extra });

test('Short prompt is under More options, off by default, labelled and described', async () => {
  const v = await open();
  const s = sw(v);
  assert.ok(s, 'the switch is there');
  assert.ok(v.more().contains(s), 'inside More options');
  assert.equal(v.more().hidden, true, 'More options stays closed on a new bot');
  assert.equal(s.getAttribute('role'), 'switch');
  assert.equal(s.getAttribute('aria-checked'), 'false');
  assert.equal(s.tagName, 'BUTTON');
  assert.equal(s.getAttribute('type'), 'button', 'never submits the form');
  assert.equal(document.getElementById(s.getAttribute('aria-labelledby')).textContent.trim(), 'Short prompt');
  const described = s.getAttribute('aria-describedby').split(' ').map((id) => document.getElementById(id).textContent.replace(/\s+/g, ' ').trim());
  assert.deepEqual(described, [
    "Sends only this bot’s instructions and kwant’s safety rules. Faster on small local models; the bot gets fewer tips on how to work.",
  ]);
  v.done();
});

test('creating with the switch untouched sends prompt_mode "standard"', async () => {
  const v = await open();
  await v.type(v.$('#agent-name'), 'Helper');
  await submit(v);
  assert.equal(v.sent.length, 1);
  assert.equal(v.sent[0].prompt_mode, 'standard');
  v.done();
});

test('turning it on sends "lean"; turning it off again sends "standard"', async () => {
  const v = await open();
  await act(async () => v.toggle().click());
  await act(async () => sw(v).click());
  assert.equal(sw(v).getAttribute('aria-checked'), 'true');
  await v.type(v.$('#agent-name'), 'Helper');
  await submit(v);
  assert.equal(v.sent.at(-1).prompt_mode, 'lean');
  await act(async () => sw(v).click());
  assert.equal(sw(v).getAttribute('aria-checked'), 'false');
  await submit(v);
  assert.equal(v.sent.at(-1).prompt_mode, 'standard');
  v.done();
});

test('editing reloads the saved mode: "lean" opens More options with the switch on; missing reads as standard', async () => {
  const lean = await open({ initial: bot({ prompt_mode: 'lean' }), kwantId: 'k1' });
  assert.equal(sw(lean).getAttribute('aria-checked'), 'true');
  assert.equal(lean.more().hidden, false, 'More options opens to show it');
  await submit(lean);
  assert.equal(lean.sent.at(-1).prompt_mode, 'lean', 'saving keeps it');
  lean.done();

  const older = await open({ initial: bot(), kwantId: 'k2' });
  assert.equal(sw(older).getAttribute('aria-checked'), 'false');
  assert.equal(older.more().hidden, true, 'nothing custom: stays closed');
  await act(async () => older.toggle().click());
  await act(async () => sw(older).click());
  await submit(older);
  assert.equal(older.sent.at(-1).prompt_mode, 'lean');
  older.done();
});

test('the switch waits while saving, and a failed save keeps it and says why', async () => {
  let release;
  const v = await open({ initial: bot(), kwantId: 'k3', onSubmit: () => new Promise((r) => (release = r)) });
  await act(async () => v.toggle().click());
  await act(async () => sw(v).click());
  v.$('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.equal(sw(v).disabled, true, 'saving: the switch waits');
  await act(async () => release('Could not reach the server.'));
  assert.equal(sw(v).disabled, false);
  assert.equal(sw(v).getAttribute('aria-checked'), 'true', 'a failed save keeps the choice');
  assert.match(v.host.querySelector('[data-form-footer]').textContent, /Nothing was saved/, "the form's own error line says why");
  v.done();
});

test('the local-model tip shows only for Ollama and Custom API engines, and only while the switch is off', async () => {
  for (const [model, shows] of [
    ['local_ollama', true],
    ['ollama/llama3.2:3b', true],
    ['custom:qwen2.5-7b-instruct', true],
    ['custom', true],
    ['claude', false],
    ['claude/claude-sonnet-5-5', false],
    ['codex', false],
    ['grok', false],
    ['mistral/mistral-small-latest', false],
    ['auto', false],
  ]) {
    assert.equal(runsOnLocalModel(model), shows, model);
    const v = await open({ initial: bot({ preferred_model: model }), kwantId: 'k-' + model });
    assert.equal(!!tip(v), shows, `tip for ${model}`);
    if (shows) {
      assert.equal(tip(v).textContent.trim(), 'Tip: small local models often answer better with a short prompt.');
      assert.ok(sw(v).getAttribute('aria-describedby').split(' ').includes(tip(v).id), 'read out with the switch');
      await act(async () => v.toggle().click());
      await act(async () => sw(v).click());
      assert.equal(tip(v), null, 'switch on: no tip');
    }
    v.done();
  }
});

test('readPromptMode and hasCustomMoreOptions follow the contract', () => {
  assert.equal(readPromptMode(undefined), 'standard');
  assert.equal(readPromptMode({}), 'standard');
  assert.equal(readPromptMode({ prompt_mode: 'standard' }), 'standard');
  assert.equal(readPromptMode({ prompt_mode: 'lean' }), 'lean');
  assert.equal(readPromptMode({ prompt_mode: 'LEAN' }), 'standard', 'only the exact value');
  assert.equal(hasCustomMoreOptions(bot({ preferred_model: 'auto' })), false);
  assert.equal(hasCustomMoreOptions(bot({ preferred_model: 'auto', prompt_mode: 'lean' })), true);
});

test('App sends prompt_mode on create, passes it through on edit, and keeps it when the model picker saves', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const create = app.slice(app.indexOf('const handleCreateAgent'), app.indexOf('const handleCreateChannel'));
  assert.match(create, /prompt_mode: agentData\.prompt_mode/);
  const update = app.slice(app.indexOf('const handleUpdateAgent'), app.indexOf('const setBotModel'));
  assert.match(update, /const \{ mcp_server_ids, \.\.\.kwantData \} = agentData;[\s\S]*JSON\.stringify\(kwantData\)/, 'the whole form goes to PUT');
  const pick = app.slice(app.indexOf('const setBotModel'), app.indexOf('const handleCreateAgent'));
  assert.match(pick, /prompt_mode: k\.prompt_mode/);
});
