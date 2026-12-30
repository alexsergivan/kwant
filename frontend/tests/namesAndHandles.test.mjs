// names-and-handles (#1806): one 40-character name limit with a counter, ASCII @handles, "Saved as #slug" says why,
// and a new bot's title comes from its job instead of "AI Specialist". The modal tests render the real NewAgentModal.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFile } from 'node:fs/promises';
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

const { React, createRoot, NewAgentModal, hasCustomMoreOptions, MAX_NAME_CHARS, jobTitle, nameLength, MAX_CHANNEL_NAME, slugWhy, channelSlug, channelNameError } = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { NewAgentModal } from './src/components/NewAgentModal';
  export { hasCustomMoreOptions } from './src/newBotForm';
  export { MAX_NAME_CHARS, jobTitle, nameLength } from './src/names';
  export { MAX_CHANNEL_NAME, slugWhy, channelSlug, channelNameError } from './src/channels';
`);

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

const submit = (v) => act(async () => v.$('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true })));

test('one 40-character limit, here and on the server', async () => {
  assert.equal(MAX_NAME_CHARS, 40);
  assert.equal(MAX_CHANNEL_NAME, MAX_NAME_CHARS, 'channels.ts repeats the number to stay import-free');
  const models = await readFile(new URL('../../src/db/models.rs', import.meta.url), 'utf8');
  assert.match(models, /pub const MAX_NAME_CHARS: usize = 40;/);
  assert.equal(nameLength(' Café 🚀 '), 6, 'counts characters as a person does');
});

test('a channel name over 40 characters is refused, and "Saved as" says why the name changed', () => {
  assert.equal(channelNameError('a'.repeat(40), []), null);
  assert.equal(channelNameError('a'.repeat(41), []), 'Use 40 characters or fewer.');
  assert.equal(channelSlug('Launch 🚀 plan!'), 'launch-plan');
  assert.equal(slugWhy('Launch 🚀 plan!'), 'emoji and symbols are left out');
  assert.equal(slugWhy('launch plan'), 'spaces become dashes');
  assert.equal(slugWhy('Launch-plan'), 'channel names are lower case');
  assert.equal(slugWhy('launch-plan'), null);
  assert.equal(slugWhy('#launch-plan'), null, 'a leading # is how the name is shown anyway');
});

test('the channel and team modals cap the name and show the counter', async () => {
  const channel = await readFile(new URL('../src/components/NewChannelModal.tsx', import.meta.url), 'utf8');
  assert.match(channel, /maxLength=\{MAX_CHANNEL_NAME\}/);
  assert.match(channel, /<NameCounter id=\{`\$\{nameId\}-count`\} name=\{name\} \/>/);
  assert.match(channel, /\{slugWhy\(name\) && <> \(\{slugWhy\(name\)\}\)<\/>\}/);
  const team = await readFile(new URL('../src/components/NewTeamModal.tsx', import.meta.url), 'utf8');
  assert.match(team, /maxLength=\{MAX_NAME_CHARS\}/);
  assert.match(team, /<NameCounter id="team-name-count" name=\{name\} \/>/);
});

test('the bot name field stops at 40 and counts', async () => {
  const v = await open();
  const input = v.$('#agent-name');
  assert.equal(input.maxLength, 40);
  assert.equal(input.getAttribute('aria-describedby'), 'agent-name-count');
  assert.equal(v.$('[data-name-counter]').textContent, '0/40');
  await v.type(input, 'Remy');
  assert.equal(v.$('[data-name-counter]').textContent, '4/40');
  assert.ok(!v.$('[data-name-counter]').className.includes('text-bad'));
  v.done();
});

test('the counter is read on focus, not after every key; only the limit is announced', async () => {
  const v = await open();
  const input = v.$('#agent-name');
  const counter = () => v.$('[data-name-counter]');
  const live = () => v.$('[data-name-limit-live]');
  assert.equal(counter().getAttribute('aria-live'), null, 'a live counter on a typing field speaks after each key');
  assert.equal(counter().id, 'agent-name-count', 'aria-describedby still reads the count on focus');
  assert.equal(counter().parentElement.querySelectorAll('[aria-live]').length, 1, 'one live region for the name field');
  assert.equal(live().getAttribute('aria-live'), 'polite');
  assert.ok(live().className.includes('sr-only'));
  await v.type(input, 'R'.repeat(24));
  assert.equal(counter().textContent, '24/40');
  assert.equal(live().textContent, '', 'nothing to announce below the limit');
  await v.type(input, 'R'.repeat(40));
  assert.equal(live().textContent, '40 of 40 characters.', 'maxLength stops typing here, so say why once');
  await v.type(input, 'R'.repeat(39));
  assert.equal(live().textContent, '');
  v.done();
});

test('an old longer name shows its count calmly until it is changed', async () => {
  const long = 'L'.repeat(45);
  const v = await open({ initial: { name: long, title: 'Old', persona_prompt: 'x', avatar_sprite: 'default', preferred_model: 'auto', soul: '' } });
  const counter = () => v.$('[data-name-counter]');
  assert.equal(counter().textContent, '45/40');
  assert.ok(!counter().className.includes('text-bad'), 'kept as it was: nothing to do');
  assert.equal(v.$('[data-name-limit-live]').textContent, '', 'an old long name left as it was is not announced');
  await v.type(v.$('#agent-name'), 'L'.repeat(44));
  assert.ok(counter().className.includes('text-bad'), 'changed and still too long: the person must act');
  assert.equal(v.$('[data-name-limit-live]').textContent, 'Use 40 or fewer characters.');
  await v.type(v.$('#agent-name'), 'L'.repeat(43));
  assert.equal(v.$('[data-name-limit-live]').textContent, 'Use 40 or fewer characters.', 'same text while over, so it is read once');
  v.done();
});

test('the handle line shows the ASCII handle, or says how to make the bot mentionable', async () => {
  const v = await open();
  await v.type(v.$('#agent-name'), 'Customer Success & Ops 🚀');
  assert.equal(v.$('[data-name-handle]').textContent, 'Teammates @mention it as @CustomerSuccessOps.');
  await v.type(v.$('#agent-name'), 'Remy');
  assert.equal(v.$('[data-name-handle]'), null, 'a name that is its own handle needs no line');
  await v.type(v.$('#agent-name'), 'Помощник');
  assert.equal(v.$('[data-name-handle]').textContent, 'Add a letter or digit (A–Z, 0–9) so teammates can @mention it.');
  v.done();
});

test('a new bot is titled from its job, else untitled, never "AI Specialist"', async () => {
  assert.equal(jobTitle('Answer our support emails kindly, and pass anything about refunds to me.'), 'Answer our support emails kindly');
  assert.equal(jobTitle('\n- write the weekly newsletter\nand more'), 'Write the weekly newsletter');
  assert.equal(jobTitle('Research competitors. Then summarise.'), 'Research competitors');
  assert.equal(jobTitle('Keep an eye on every incoming invoice and supplier payment reminder'), 'Keep an eye on every incoming invoice');
  assert.ok(Array.from(jobTitle('x'.repeat(60))).length <= 40);
  assert.equal(jobTitle('   '), '');

  let v = await open();
  await v.type(v.$('#agent-name'), 'Remy');
  await v.type(v.$('#agent-job'), 'Answer our support emails kindly, and pass anything about refunds to me.');
  assert.equal(v.$('#agent-title').placeholder, 'Answer our support emails kindly', 'the title it will get shows as the placeholder');
  await submit(v);
  assert.equal(v.sent[0].title, 'Answer our support emails kindly');
  v.done();

  v = await open();
  await v.type(v.$('#agent-name'), 'Remy');
  await submit(v);
  assert.equal(v.sent[0].title, '');
  v.done();

  // A bot whose title is its job's first line, or the old default, opens with More options closed
  const base = { name: 'a', persona_prompt: 'Write the newsletter', avatar_sprite: 'x', preferred_model: 'auto', soul: '', covers: [], avoids: [], profile_failover: true, browser_allowed_sites: [], browser_blocked_sites: [], browser_block_private_network: false };
  assert.equal(hasCustomMoreOptions({ ...base, title: 'Write the newsletter' }), false);
  assert.equal(hasCustomMoreOptions({ ...base, title: 'AI Specialist' }), false);
  assert.equal(hasCustomMoreOptions({ ...base, title: 'Editor' }), true);
});

// name-save-browser-bubble: an old long name, edited once, got the browser's own "Please shorten this text" bubble on
// Save next to kwant's red counter. The form validates itself (noValidate), so the one message is kwant's.
test('an old long name changed but still too long is refused in kwant words, not the browser bubble', async () => {
  const long = 'L'.repeat(53);
  const initial = { name: long, title: 'Old', persona_prompt: 'x', avatar_sprite: 'default', preferred_model: 'auto', soul: '' };
  const v = await open({ initial });
  assert.equal(v.$('form').noValidate, true, 'the browser would add its own bubble for the same problem');
  assert.equal(v.$('#agent-name').maxLength, 40, 'typing still stops at 40');
  await v.type(v.$('#agent-name'), 'M' + 'L'.repeat(52));
  await submit(v);
  assert.equal(v.sent.length, 0, 'a changed name over 40 is not saved');
  const footer = v.$('[data-form-footer]');
  assert.match(footer.textContent, /Use 40 or fewer characters\./, 'the counter sentence shows by Save');
  assert.equal(footer.textContent.match(/Use 40 or fewer characters\./g).length, 1, 'said once');
  assert.equal(document.activeElement, v.$('#agent-name'), 'focus goes back to the name');
  v.done();
});

test('an old long name left as it was still saves; an empty name is still refused', async () => {
  const long = 'L'.repeat(53);
  const initial = { name: long, title: 'Old', persona_prompt: 'x', avatar_sprite: 'default', preferred_model: 'auto', soul: '' };
  let v = await open({ initial });
  await submit(v);
  assert.equal(v.sent.length, 1, 'an untouched older name saves');
  assert.equal(v.sent[0].name, long);
  v.done();

  v = await open({ initial });
  await v.type(v.$('#agent-name'), '   ');
  assert.equal(v.$('button[type="submit"]').disabled, true, 'Save cannot be pressed without a name');
  await submit(v);
  assert.equal(v.sent.length, 0, 'an empty name is not saved');
  v.done();
});
