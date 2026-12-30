// enter-waits-for-ime (autonomy/enter-waits-for-ime/brief.md): in Japanese, Chinese and Korean, Enter confirms the word
// being built, and Escape, Tab and the arrows steer its word list. Those keys never send, pick or close anything here.
// Chrome and Firefox mark them `isComposing: true`. Safari ends the word first, so its Enter says `isComposing: false`
// and only `keyCode: 229` tells. The real boxes in jsdom, against a fake box. Example words only; no network.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach, before } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'CustomEvent', 'FocusEvent', 'MouseEvent', 'KeyboardEvent', 'PopStateEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.matchMedia = g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
dom.window.Element.prototype.scrollIntoView ??= function () {};

const m = await loadBundled(`
  import React from 'react';
  export { React };
  export { createRoot } from 'react-dom/client';
  export { ChatView } from './src/components/ChatView';
  export { ThreadHeader } from './src/components/ThreadBar';
  export { ModernApprovalCard } from './src/components/ModernApprovalCard';
  export { NoteEditor } from './src/components/ToolNotesSection';
  export { TeamNeedBox } from './src/components/TeamNeedBox';
  export { ReadyTeamsProvider } from './src/components/ReadyTeams';
  export { setTeamsTransport } from './src/teams/teamTemplates';
  export * as teamFx from './src/teams/suggestFixtures';
  export { AllowCard, DeskCard, deskAnswers, deskConversationCache, deskKey } from './src/components/results/PocketDesk';
  export { BookingAllow, OddAllow } from './src/components/results/PocketDeskBooking';
  export { bookingClock } from './src/components/results/deskBooking';
  export { validPocket } from './src/components/results/Pocket';
  export { BOOKING_TODAY, DESK_CONVERSATIONS, DESK_FIXTURES } from './src/components/results/fixtures';
  import { DeskReplyComposer, useDeskThread } from './src/components/DeskReplyComposer';
  export const DeskReply = ({ guest }) => React.createElement(DeskReplyComposer, { guest, bot: 'Bell', desk: useDeskThread(guest, 1) });
`);
const h = m.React.createElement;
const noop = () => {};
const settle = async (n = 20) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};

/** What the host's answers sent to the box: one entry per answer. */
const posts = [];
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url);
  const json = (b) => new Response(JSON.stringify(b), { status: 200, headers: { 'content-type': 'application/json' } });
  if (init.method === 'POST' && u.endsWith('/action')) {
    posts.push(JSON.parse(init.body));
    return json({ pocket: { state: 'live' }, summary: null, removed: 0 });
  }
  const view = /view=guest%3A([^&]+)/.exec(u);
  if (view) return json({ pocket: { state: 'live', ended_at: null }, summary: null, removed: 0, conversation: m.DESK_CONVERSATIONS[view[1]] ?? { guest: { id: view[1], name: 'Tom' }, messages: [] } });
  return json([]);
};

const mounted = new Set();
before(() => m.bookingClock.set(m.BOOKING_TODAY));
afterEach(() => {
  m.deskAnswers.reset();
  for (const done of mounted) done();
  mounted.clear();
  m.deskAnswers.reset();
  m.deskConversationCache.clear();
  posts.length = 0;
});
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  root.render(el);
  await settle();
  mounted.add(() => (root.unmount(), host.remove()));
  return host;
};
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true, cancelable: true }));
  await settle();
};
const type = async (el, value) => {
  assert.ok(el, 'box to type in');
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
  el.setSelectionRange(value.length, value.length);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};
/** Presses a key; returns false when the page took it from the browser (preventDefault). */
const key = async (el, k, o = {}) => {
  const left = el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...o }));
  await settle();
  return left;
};
const WORD = { isComposing: true, keyCode: 229 }; // Chrome, Firefox
const COMPOSING = { isComposing: true };
const SAFARI = { isComposing: false, keyCode: 229 };

// ---- the composer

const wren = { id: 'k_wren', name: 'Wren', title: 'Buyer', avatar_sprite: 'wren', is_active: true };
const pike = { id: 'k_pike', name: 'Pike', title: 'Writer', avatar_sprite: 'pike', is_active: true };
let chat = 0;
const composer = async () => {
  const sent = [];
  const props = {
    title: 'Wren', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [wren, pike], teams: [], canRun: true, teamId: 'k-chat', spaceId: 'spc_a',
    contextKey: `chat-${++chat}`,
    onSendMessage: (text) => (sent.push(text), true),
  };
  const host = await mount(h(m.ChatView, new Proxy(props, { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) })));
  return { host, sent, box: () => host.querySelector('textarea[data-composer]'), list: () => host.querySelector('#kw-mention-list'), slash: () => host.querySelector('[data-slash-popover]') };
};

test('composer: Enter that confirms a word sends nothing and keeps the text', async () => {
  const c = await composer();
  await type(c.box(), 'テントを数えて');
  const left = await key(c.box(), 'Enter', COMPOSING);
  assert.deepEqual(c.sent, []);
  assert.equal(c.box().value, 'テントを数えて');
  assert.equal(left, true, 'the browser keeps the key');
});

test('composer: the same Enter in Safari (keyCode 229, not composing) sends nothing', async () => {
  const c = await composer();
  await type(c.box(), '数一数帐篷');
  const left = await key(c.box(), 'Enter', SAFARI);
  assert.deepEqual(c.sent, []);
  assert.equal(c.box().value, '数一数帐篷');
  assert.equal(left, true, 'the browser keeps the key');
});

test('composer, @ list open: Enter and Tab during a word pick nobody', async () => {
  const c = await composer();
  await type(c.box(), '@');
  assert.ok(c.list(), '@ opens the member list');
  for (const o of [WORD, SAFARI]) {
    for (const k of ['Enter', 'Tab']) await key(c.box(), k, o);
    assert.equal(c.box().value, '@');
    assert.ok(c.list(), 'the list is still open');
  }
  assert.deepEqual(c.sent, []);
});

test('composer, @ list open: the arrows and Escape steer the word, not the member list', async () => {
  const c = await composer();
  await type(c.box(), '@');
  const picked = () => [...c.list().querySelectorAll('[role="option"]')].findIndex((o) => o.getAttribute('aria-selected') === 'true');
  const was = picked();
  assert.ok(was >= 0, 'one member is picked out');
  await key(c.box(), 'ArrowDown', WORD);
  assert.equal(picked(), was);
  await key(c.box(), 'Escape', WORD);
  assert.ok(c.list(), 'the list is still open');
});

test('composer, /idea open: Enter and Tab during a word complete nothing', async () => {
  const c = await composer();
  await type(c.box(), '/');
  assert.ok(c.slash(), '/ offers /idea');
  for (const o of [WORD, SAFARI]) for (const k of ['Enter', 'Tab']) await key(c.box(), k, o);
  assert.equal(c.box().value, '/');
  assert.ok(c.slash(), 'the offer is still open');
  assert.deepEqual(c.sent, []);
});

test('composer: Escape that cancels a word is not heard by a panel outside', async () => {
  const c = await composer();
  await type(c.box(), 'テント');
  const heard = [];
  const panel = (e) => heard.push(e.key);
  window.addEventListener('keydown', panel);
  await key(c.box(), 'Escape', WORD);
  window.removeEventListener('keydown', panel);
  assert.deepEqual(heard, []);
});

test('guard, composer: a normal Enter sends once, Shift+Enter leaves the new line to the browser', async () => {
  const c = await composer();
  await type(c.box(), 'Count the tents');
  assert.equal(await key(c.box(), 'Enter', { shiftKey: true, keyCode: 13 }), true, 'the browser adds the line');
  assert.deepEqual(c.sent, []);
  assert.equal(await key(c.box(), 'Enter', { keyCode: 13 }), false);
  assert.deepEqual(c.sent, ['Count the tents']);
  assert.equal(c.box().value, '');
});

test('guard, composer: the Enter after the word is confirmed sends once', async () => {
  const c = await composer();
  c.box().dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  await type(c.box(), 'テント');
  c.box().dispatchEvent(new window.Event('compositionend', { bubbles: true }));
  await settle();
  assert.deepEqual(c.sent, [], 'ending the word is not a send');
  await key(c.box(), 'Enter', { keyCode: 13 });
  assert.deepEqual(c.sent, ['テント']);
});

test('guard, composer: a normal Enter still picks from the @ list and completes /idea, and Escape closes the list', async () => {
  const c = await composer();
  await type(c.box(), '@');
  await key(c.box(), 'Escape', { keyCode: 27 });
  assert.equal(c.list(), null);
  await type(c.box(), '');
  await type(c.box(), '@');
  await key(c.box(), 'Enter', { keyCode: 13 });
  assert.match(c.box().value, /^@\S+ /);
  await type(c.box(), '/');
  await key(c.box(), 'Enter', { keyCode: 13 });
  assert.equal(c.box().value, '/idea ');
  assert.deepEqual(c.sent, []);
});

// ---- the four Pocket boxes, where Enter answers a real guest

const area = (host) => host.querySelector('textarea');
const act = (host, a) => host.querySelector(`[data-action="${a}"]`);
const mode = (host, re) => [...host.querySelectorAll('button')].find((b) => re.test(b.textContent));
const slot = { id: 's1', start: '2026-12-02T10:00', minutes: 60, seats: 1, requested: [], confirmed: [] };
const BOXES = {
  'Allow card reply': async () => {
    const host = await mount(h(m.AllowCard, { code: 'seaview', guest: 'g-emma', name: 'Emma', reason: 'Emma asks for a late check-out', quote: null, bot: 'Bell', askedAt: null }));
    await click(act(host, 'write'));
    return host;
  },
  'Write to a guest': async () => {
    const block = m.validPocket(structuredClone(m.DESK_FIXTURES.conversation.results.blocks[0]));
    const host = await mount(h(m.DeskCard, { block, ask: noop, openGuest: 'g-tom' }));
    await click(act(host, 'write-to'));
    return host;
  },
  'Booking request reply': async () => {
    const host = await mount(h(m.BookingAllow, { code: 'studio', req: { slot, person: { guest: 'g-mia', name: 'Mia', at: null, note: null } }, host: 'Marta', bot: 'Bell' }));
    await click(act(host, 'write') ?? mode(host, /reply/i));
    return host;
  },
  'Odd request reply': async () => {
    const host = await mount(h(m.OddAllow, { code: 'studio', guest: 'g-ben', name: 'Ben', reason: 'Ben asks about parking', quote: null, bot: 'Bell', host: 'Marta', slots: [] }));
    await click(act(host, 'write') ?? mode(host, /reply/i));
    return host;
  },
};

for (const [name, open] of Object.entries(BOXES)) {
  test(`${name}: Enter that confirms a word answers nobody, in Chrome, Firefox and Safari`, async () => {
    const host = await open();
    await type(area(host), 'はい、大丈夫です');
    for (const o of [COMPOSING, SAFARI]) {
      const left = await key(area(host), 'Enter', o);
      assert.deepEqual(posts, []);
      assert.equal(area(host)?.value, 'はい、大丈夫です', 'still writing');
      assert.equal(left, true, 'the browser keeps the key');
    }
  });

  test(`${name}: Escape during a word keeps the box open`, async () => {
    const host = await open();
    await type(area(host), 'はい');
    await key(area(host), 'Escape', WORD);
    assert.equal(area(host)?.value, 'はい');
  });

  test(`guard, ${name}: Escape closes the box, and a normal Enter answers`, async () => {
    const host = await open();
    await key(area(host), 'Escape', { keyCode: 27 });
    assert.equal(area(host), null, 'Escape closes it');
    await click(act(host, 'write') ?? act(host, 'write-to') ?? mode(host, /reply/i));
    await type(area(host), 'Yes, that works.');
    assert.equal(await key(area(host), 'Enter', { shiftKey: true, keyCode: 13 }), true, 'the browser adds the line');
    assert.equal(area(host)?.value, 'Yes, that works.', 'Shift+Enter is a new line');
    await key(area(host), 'Enter', { keyCode: 13 });
    assert.equal(area(host), null, 'the box closes on the answer');
    // The Allow card holds a reply for 5 s with Undo; the others send at once.
    if (name === 'Allow card reply') assert.equal(m.deskAnswers.get(m.deskKey('seaview', 'g-emma')).text, 'Yes, that works.');
    else assert.deepEqual(posts.map((p) => [p.name, p.body.text]), [['reply', 'Yes, that works.']]);
  });
}

test('Booking request, a line with the Sorry: Enter that confirms a word declines nobody', async () => {
  const host = await mount(h(m.BookingAllow, { code: 'studio', req: { slot, person: { guest: 'g-mia', name: 'Mia', at: null, note: null } }, host: 'Marta', bot: 'Bell' }));
  await click(act(host, 'sorry') ?? act(host, 'decline') ?? mode(host, /sorry/i));
  await type(area(host), 'すみません');
  for (const o of [COMPOSING, SAFARI]) await key(area(host), 'Enter', o);
  assert.equal(area(host)?.value, 'すみません', 'still writing');
  assert.equal(host.querySelector('[data-answer="decline"]'), null);
});

// ---- the five boxes that knew only `isComposing`

test('Reply to a guest from the chat: Safari’s Enter sends nothing; a normal Enter sends once', async () => {
  const host = await mount(h(m.DeskReply, { guest: { code: 'seaview', guestId: 'pl_tom', guestName: 'Tom' } }));
  await type(area(host), 'はい');
  await key(area(host), 'Enter', SAFARI);
  assert.deepEqual(posts, []);
  assert.equal(area(host).value, 'はい');
  await key(area(host), 'Enter', { keyCode: 13 });
  assert.deepEqual(posts, [{ name: 'reply', body: { guest: 'pl_tom', text: 'はい' } }]);
});

test('Say why on an approval: Safari’s Enter denies nothing, and Escape during a word keeps the field', async () => {
  const card = { id: 'ap1', tool_name: 'mcp__github__create_pull_request', details: { source: 'mcp', server: 'github', tool: 'create_pull_request', kwant_name: 'TechLead', arguments: { title: 'Spring sale', repo: 'acme/site' } } };
  const host = await mount(h(m.ModernApprovalCard, { approval: card, onResolve: noop }));
  await click(host.querySelector('[data-approval-say-why]'));
  const form = host.querySelector('[data-approval-why]');
  let submits = 0;
  form.requestSubmit = () => submits++;
  await type(area(form), 'まだ早い');
  await key(area(form), 'Enter', SAFARI);
  assert.equal(submits, 0);
  await key(area(form), 'Escape', WORD);
  assert.equal(area(host)?.value, 'まだ早い');
  await key(area(form), 'Enter', { keyCode: 13 });
  assert.equal(submits, 1);
});

test('Conversation name: Safari’s Enter saves nothing, and Escape during a word keeps the edit', async () => {
  const names = [];
  const thread = { id: 't1', title: 'Plan the launch', kind: 'chat', archived: false, created_by: 'user', updated_at: '2026-12-22T06:00:00Z' };
  const host = await mount(h(m.ThreadHeader, { thread, badge: null, onBack: noop, onStop: async () => {}, onArchive: async () => {}, onRename: async (t) => void names.push(t) }));
  await click(host.querySelector('button[aria-label="Rename"]') ?? [...host.querySelectorAll('button')].find((b) => /Rename/.test(b.textContent + b.title)));
  const input = () => host.querySelector('input[aria-label="Conversation name"]');
  await type(input(), '発売計画');
  await key(input(), 'Enter', SAFARI);
  await key(input(), 'Escape', WORD);
  assert.equal(input()?.value, '発売計画');
  assert.deepEqual(names, []);
  await key(input(), 'Enter', { keyCode: 13 });
  assert.deepEqual(names, ['発売計画']);
});

test('A note about a tool: Safari’s Enter saves nothing, and Escape during a word keeps the editor', async () => {
  const saved = [];
  let cancelled = 0;
  const host = await mount(h(m.NoteEditor, { connections: ['github'], onSave: async (b) => (saved.push(b.text), null), onCancel: () => cancelled++ }));
  await type(area(host), '待ってから');
  await key(area(host), 'Enter', SAFARI);
  await key(area(host), 'Escape', WORD);
  assert.deepEqual(saved, []);
  assert.equal(cancelled, 0);
  await key(area(host), 'Enter', { keyCode: 13 });
  assert.deepEqual(saved, ['待ってから']);
});

test('Describe your team: Safari’s Enter asks for nothing; a normal Enter asks once', async () => {
  const calls = [];
  m.setTeamsTransport(m.teamFx.fixtureTransport({}, calls));
  const asks = () => calls.filter((c) => c.url.startsWith('/api/teams/suggest') && c.method !== 'DELETE').length;
  const host = await mount(h(m.ReadyTeamsProvider, { space: 'spc_demo', bots: [], teams: [], onChanged: noop, onOpenTeam: noop, onUndone: noop, readyAccounts: 1, onOpenAccounts: noop }, h(m.TeamNeedBox, { label: 'What should your bots do?' })));
  await type(area(host), 'パン屋のメールに返事を書くチーム');
  await key(area(host), 'Enter', SAFARI);
  assert.equal(asks(), 0);
  assert.equal(area(host).value, 'パン屋のメールに返事を書くチーム');
  await key(area(host), 'Enter', { keyCode: 13 });
  assert.equal(asks(), 1);
});
