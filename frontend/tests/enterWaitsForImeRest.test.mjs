// enter-waits-for-ime-rest (autonomy/enter-waits-for-ime-rest/brief.md): the ten boxes left after #2612. In Japanese,
// Chinese and Korean, Enter confirms the word being built, and Escape and the arrows steer its word list: none of them
// adds, picks, saves or closes anything here. Safari's Enter says `isComposing: false`; only `keyCode: 229` tells.
// The real boxes in jsdom. Example words and accounts only; no network.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'CustomEvent', 'FocusEvent', 'MouseEvent', 'KeyboardEvent', 'PopStateEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.matchMedia = g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
dom.window.Element.prototype.scrollIntoView ??= function () {};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { ProposalCard } from './src/components/TierProposals';
  export { FlightSchoolPanel } from './src/components/FlightSchoolPanel';
  export { BitwardenLoginForm } from './src/components/PasswordStorePanel';
  export { FindTool } from './src/components/FindTool';
  export { SearchModal } from './src/components/SearchModal';
  export { TagListInput } from './src/components/TagListInput';
  export { RecipientPicker } from './src/components/dev/RecipientPicker';
  export { EditPanel } from './src/components/results/PocketEdit';
  export { quizDraftFixture, draftCardFixture } from './src/components/results/fixtures';
  export { Questions } from './src/components/PocketGallery';
  export { TeamPreviewSheet } from './src/components/TeamPreviewSheet';
  export { TEMPLATES_FIXTURE } from './src/teams/templateFixtures';
  export { ChatView } from './src/components/ChatView';
`);
const h = m.React.createElement;
const noop = () => {};
const settle = async (n = 20) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};

const requests = [];
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = new URL(String(url), 'http://localhost');
  requests.push(`${init.method ?? 'GET'} ${u.pathname}`);
  const json = (b) => new Response(JSON.stringify(b), { status: 200, headers: { 'content-type': 'application/json' } });
  if (u.pathname.startsWith('/api/quiz-drafts/')) {
    const d = m.quizDraftFixture();
    return json({ draft: d, card: m.draftCardFixture(d) });
  }
  return json(u.pathname.endsWith('/search') ? [] : {});
};

const mounted = new Set();
afterEach(() => {
  for (const done of mounted) done();
  mounted.clear();
  document.body.replaceChildren();
  requests.length = 0;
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
  el.focus();
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
  if (el.type !== 'email') el.setSelectionRange(value.length, value.length);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};
/** Presses a key; returns false when the page took it from the browser (preventDefault). */
const key = async (el, k, o = {}) => {
  assert.ok(el, 'box to press a key in');
  const left = el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...o }));
  await settle();
  return left;
};
const COMPOSING = { isComposing: true };
const WORD = { isComposing: true, keyCode: 229 }; // Chrome, Firefox
const SAFARI = { isComposing: false, keyCode: 229 };
const ENTER = { keyCode: 13 };
const ESC = { keyCode: 27 };

/** Holds a list the way its page does, and records every change to it. */
const Held = ({ start, did, children }) => {
  const [v, set] = m.React.useState(start);
  return children(v, (next) => (did.push(next), set(next)));
};

const proposal = {
  kind: 'tier_proposal', id: 'p1', space_id: 's1', kwant_id: 'k_sandy', task_class: 'code', from_tier: 'observe', to_tier: 'sandbox', reason: 'Five verified code tasks.',
  status: 'proposed', note: null, decided_at: null, created_at: '2026-12-22T06:00:00Z', scorecard: null,
};
const caps = { flight_school: true, kwant_id: 'k_sandy', default_tier: 'observe', policies: [], effective: [{ task_class: 'general', tier: 'observe', from: 'any_class' }], events: [], proposals: [] };
const bots = Array.from({ length: 10 }, (_, i) => ({ id: `k${i}`, name: `Bot ${i}` }));

/**
 * Each box, with a word typed: `box()` is the field, `did` what it has done so far, `word` what was typed,
 * `enter` what one normal Enter does. `open()` says whether the box is still there (only where Escape closes it).
 */
const BOXES = {
  'Why not, on a tier request': {
    word: 'まだ早い',
    enter: ['まだ早い'],
    async open() {
      const did = [];
      const host = await mount(h('ul', null, h(m.ProposalCard, { proposal, bot: 'Sandy', onGrant: noop, onDecline: (_, note) => did.push(note) })));
      await click(host.querySelector('[data-decline]'));
      return { did, box: () => host.querySelector('[data-decline-form] input') };
    },
  },
  'Another kind of work': {
    // A kind of work is a plain English word, so this is one typed with a Japanese keyboard on.
    word: 'release',
    enter: ['release'],
    async open() {
      const did = [];
      const api = { get: async () => caps, set: async (_, cls) => (did.push(cls), { unchanged: false, capabilities: caps }), scorecard: async () => ({}) };
      const host = await mount(h(m.FlightSchoolPanel, { kwantId: 'k_sandy', kwantName: 'Sandy', initial: caps, api }));
      return { did, box: () => host.querySelector('[data-add-class] input') };
    },
  },
  'Connect Bitwarden': {
    word: 'あいことば',
    enter: ['POST'],
    async open() {
      const heard = [];
      const host = await mount(h('form', { onKeyDown: (e) => heard.push(e.key) }, h(m.BitwardenLoginForm, { mode: 'connect', status: null, onDone: noop, onCancel: noop })));
      await type(host.querySelector('input[type="email"]'), 'demo@example.com');
      return { heard, get did() { return requests.filter((r) => r.startsWith('POST')).map(() => 'POST'); }, box: () => host.querySelector('input[type="password"]') };
    },
  },
  'Find a tool': {
    word: 'gmail',
    enter: ['gmail'],
    async open() {
      const api = {
        list: async () => ({ catalog: [{ id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: false, connection_id: null, enabled: false, logins_stored: 'composio', warning: '', add: '/api/connections/composio' }], connections: [] }),
        apps: async () => ({ apps: [{ slug: 'gmail', name: 'Gmail', tools_count: 61 }], source: 'popular' }),
        directory: async () => null,
      };
      const host = await mount(h(m.FindTool, { browseWhenEmpty: false, onAddPreset: noop, onChooseBots: noop, api }));
      return { get did() { return [...host.querySelectorAll('[data-composio-setup]')].map((x) => x.dataset.composioSetup); }, box: () => host.querySelector('[data-find-input]') };
    },
  },
  Search: {
    word: 'パン',
    enter: ['k1', 'closed'],
    async open() {
      const did = [];
      const kwants = ['パン屋', 'パン職人'].map((name, i) => ({ id: `k${i + 1}`, name, title: '', persona_prompt: '', avatar_sprite: 'chef', driver_type: 'llm', preferred_model: 'auto' }));
      const Page = () => {
        const [isOpen, set] = m.React.useState(true);
        return h(m.SearchModal, { isOpen, onClose: () => (did.push('closed'), set(false)), kwants, teams: [], channels: [], pages: [], onJump: noop, onOpenPlace: (p) => did.push(p.kwant.id) });
      };
      await mount(h(Page));
      return { did, box: () => document.querySelector('input[role="combobox"]') };
    },
  },
  'Good for, on a bot': {
    word: '請求書',
    enter: [['mail', '請求書']],
    async open() {
      const did = [];
      const host = await mount(h(Held, { start: ['mail'], did }, (value, onChange) => h(m.TagListInput, { label: 'Good for', hint: 'short', placeholder: '', value, onChange })));
      return { did, box: () => host.querySelector('input') };
    },
  },
  'Who fixes this PR?': {
    word: 'bot',
    enter: ['k0'],
    async open() {
      const did = [];
      const anchor = document.createElement('button');
      document.body.append(anchor);
      const Page = () => {
        const [open, set] = m.React.useState(true);
        return open ? h(m.RecipientPicker, { r: { default: null, nobody: null, bots }, pick: null, anchor, phone: false, repo: 'acme/site', onPick: (b) => did.push(b.id), onClose: () => (did.push('closed'), set(false)) }) : null;
      };
      await mount(h(Page));
      return { did, box: () => document.querySelector('[data-recipient-picker] input') };
    },
  },
  'Also accept, on a quiz question': {
    word: '富士山',
    enter: ['富士山'],
    async open() {
      const host = await mount(h(m.EditPanel, { draftId: 'qd_demo', name: 'Quiz', phone: false, readOnly: false, onCard: noop, onOff: noop, onClose: noop }));
      await click(host.querySelector('[data-q="1"] button'));
      const tags = () => [...host.querySelectorAll('[data-tags]')].at(-1);
      const chips = () => [...(tags()?.querySelectorAll('button[aria-label^="Remove "]') ?? [])].map((b) => b.getAttribute('aria-label').slice(7));
      const before = chips();
      return { get did() { return chips().filter((c) => !before.includes(c)); }, chips, box: () => tags()?.querySelector('input') };
    },
  },
  'Add a name, for a shared trip': {
    word: '花子',
    enter: [['Ana', '花子']],
    async open() {
      const did = [];
      const start = { kit: 'split', a: { title: '', people: ['Ana'], currency: 'EUR' } };
      const host = await mount(h(Held, { start, did: { push: (x) => did.push(x.a.people) } }, (x, set) => h(m.Questions, { x, set, now: new Date(2026, 11, 22) })));
      return { did, box: () => host.querySelector('input[aria-label="Add a name"]') };
    },
  },
  'Rename a bot in a new team': {
    word: '返信係',
    enter: ['返信係'],
    async open() {
      await mount(
        h(m.TeamPreviewSheet, { open: true, space: 'spc_demo', mode: { kind: 'template', templateId: 'inbox' }, templates: m.TEMPLATES_FIXTURE, takenNames: [], takenHandles: [], spaceBots: [], onClose: noop, onCreated: noop, onUseCoding: noop }),
      );
      const sheet = () => document.querySelector('[data-team-sheet="inbox"]');
      await click(sheet().querySelector('[aria-label="Rename Drafter"]'));
      return {
        // The new name once it is kept, or Drafter again once it is thrown away.
        get did() { return [...sheet().querySelectorAll('[data-bot="Drafter"] [aria-label^="Rename "]')].map((b) => b.getAttribute('aria-label').slice(7)); },
        box: () => sheet().querySelector('[aria-label^="Name for"]'),
      };
    },
  },
};
/** The six that had no check at all. */
const NO_CHECK = ['Search', 'Good for, on a bot', 'Who fixes this PR?', 'Also accept, on a quiz question', 'Add a name, for a shared trip', 'Rename a bot in a new team'];
/** The four where Escape closes something, and what a normal Escape then does. */
const ESCAPES = { 'Why not, on a tier request': [], Search: ['closed'], 'Who fixes this PR?': ['closed'], 'Rename a bot in a new team': ['Drafter'] };

const ready = async (name) => {
  const b = await BOXES[name].open();
  await type(b.box(), BOXES[name].word);
  assert.deepEqual(b.did, [], 'typing alone does nothing');
  return b;
};
const untouched = (name, b, left) => {
  assert.deepEqual(b.did, []);
  assert.equal(b.box()?.value, BOXES[name].word, 'the word is still in the box');
  assert.equal(left, true, 'the browser keeps the key');
};

for (const name of Object.keys(BOXES)) {
  test(`${name}: Safari’s Enter that confirms a word (keyCode 229) does nothing`, async () => {
    const b = await ready(name);
    untouched(name, b, await key(b.box(), 'Enter', SAFARI));
  });
}

for (const name of NO_CHECK) {
  test(`${name}: Enter while a word is being built does nothing`, async () => {
    const b = await ready(name);
    untouched(name, b, await key(b.box(), 'Enter', COMPOSING));
  });
}

for (const name of Object.keys(ESCAPES)) {
  test(`${name}: Escape during a word closes and discards nothing`, async () => {
    const b = await ready(name);
    untouched(name, b, await key(b.box(), 'Escape', WORD));
  });
}

test('Search and Who fixes this PR?: the arrows during a word leave the list alone', async () => {
  for (const name of ['Search', 'Who fixes this PR?']) {
    const b = await ready(name);
    const was = b.box().getAttribute('aria-activedescendant');
    assert.ok(was, 'one row is picked out');
    await key(b.box(), 'ArrowDown', WORD);
    assert.equal(b.box().getAttribute('aria-activedescendant'), was, name);
    await key(b.box(), 'ArrowDown', { keyCode: 40 });
    assert.notEqual(b.box().getAttribute('aria-activedescendant'), was, `${name}: a normal arrow moves on`);
  }
});

test('Connect Bitwarden: no Enter reaches the form outside, in a word or not', async () => {
  const b = await ready('Connect Bitwarden');
  for (const o of [COMPOSING, SAFARI, ENTER]) await key(b.box(), 'Enter', o);
  assert.deepEqual(b.heard, []);
});

for (const name of Object.keys(BOXES)) {
  test(`guard, ${name}: a normal Enter works once${name in ESCAPES ? ', and a normal Escape closes' : ''}`, async () => {
    const b = await ready(name);
    assert.equal(await key(b.box(), 'Enter', ENTER), false, 'the box takes the key');
    assert.deepEqual(b.did, BOXES[name].enter);
    if (!(name in ESCAPES)) return;
    for (const done of mounted) done();
    mounted.clear();
    document.body.replaceChildren();
    const again = await ready(name);
    assert.equal(await key(again.box(), 'Escape', ESC), false, 'the box takes the key');
    assert.equal(again.box() ?? null, null, 'closed');
    assert.deepEqual(again.did, ESCAPES[name]);
  });
}

test('guard, the two tag boxes: Backspace in an empty box still removes the last one', async () => {
  const a = await BOXES['Good for, on a bot'].open();
  await key(a.box(), 'Backspace', { keyCode: 8 });
  assert.deepEqual(a.did, [[]]);
  const b = await BOXES['Also accept, on a quiz question'].open();
  await type(b.box(), 'Fuji');
  await key(b.box(), 'Enter', ENTER);
  assert.deepEqual(b.did, ['Fuji']);
  await key(b.box(), 'Backspace', { keyCode: 8 });
  assert.deepEqual(b.did, []);
});

// Rigel's F2 on #2612: the helper hides a word's keys from the panel outside, and only those.
test('guard, composer: ordinary keys such as Ctrl+K still reach the panel outside', async () => {
  const props = { title: 'Wren', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [], teams: [], canRun: true, teamId: 'k-chat', spaceId: 'spc_a', contextKey: 'chat-f2', onSendMessage: () => true };
  const host = await mount(h(m.ChatView, new Proxy(props, { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) })));
  const box = host.querySelector('textarea[data-composer]');
  await type(box, 'Count the tents');
  const heard = [];
  const panel = (e) => heard.push(`${e.ctrlKey ? 'Ctrl+' : ''}${e.metaKey ? 'Cmd+' : ''}${e.key}`);
  window.addEventListener('keydown', panel);
  await key(box, 'k', { ctrlKey: true, keyCode: 75 });
  await key(box, 'k', { metaKey: true, keyCode: 75 });
  await key(box, 'Escape', ESC);
  await key(box, 'k', WORD);
  window.removeEventListener('keydown', panel);
  assert.deepEqual(heard, ['Ctrl+k', 'Cmd+k', 'Escape']);
});
