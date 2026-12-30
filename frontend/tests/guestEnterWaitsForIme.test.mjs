// guest-enter-waits-for-ime (autonomy/guest-enter-waits-for-ime/brief.md): in Japanese, Chinese and Korean, Enter
// confirms the word being built, and Escape steers its word list. On the pages people open from a shared link those keys
// never send, claim, book or close anything, nor do they leave a new bot's name. Chrome and Firefox mark them
// `isComposing: true`; Safari ends the word first, so its Enter says `isComposing: false` and only `keyCode: 229` tells.
// The real pages in jsdom, against the fake boxes in guest/fake. Example words only; no network.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import { DeskBox } from '../guest/fake/desk.mjs';
import { QueueBox } from '../guest/fake/queue.mjs';
import { SplitBox } from '../guest/fake/split.mjs';
import { WishBox } from '../guest/fake/wishlist.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/p/t', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SubmitEvent', 'SVGElement', 'CSS', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
if (!g.CSS) g.CSS = { escape: (s) => String(s).replace(/[^A-Za-z0-9_-]/g, (c) => `\\${c}`) };
g.matchMedia = g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.fetch = g.window.fetch = async (url) => new Response(String(url).includes('/mcp-servers') ? '{"server_ids":[]}' : '[]', { status: 200, headers: { 'Content-Type': 'application/json' } });

// `guestDom` as a whole module: on code without the guest helper only its own test fails, not the file.
const m = await loadBundled(`
  import * as guestDom from './guest/src/dom';
  export { guestDom };
  export { leaveToIme } from './src/ime';
  export { DeskApp } from './guest/src/desk/app';
  export { WishlistApp } from './guest/src/wishlist/app';
  export { QueueApp } from './guest/src/queue/app';
  export { SplitApp } from './guest/src/split/app';
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { NewAgentModal } from './src/components/NewAgentModal';
`);

const flush = async () => {
  for (let i = 0; i < 12; i++) await new Promise((r) => setTimeout(r, 0));
};
const cleanup = [];
afterEach(() => {
  while (cleanup.length) cleanup.pop()();
});

const COMPOSING = { isComposing: true, keyCode: 229 }; // Chrome, Firefox
const SAFARI = { isComposing: false, keyCode: 229 };
/** Presses a key; returns false when the page took it from the browser (preventDefault). */
const key = async (el, k, o = {}) => {
  assert.ok(el, 'a box to press in');
  const left = el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...o }));
  await flush();
  return left;
};
const type = async (el, value) => {
  assert.ok(el, 'a box to type in');
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await flush();
};
const click = async (el) => {
  assert.ok(el, 'a button to click');
  el.click();
  await flush();
};

/** A guest page on its own root, against a fake box; `calls` holds every request. Timers never fire. */
async function page(App, box, extra = {}) {
  const root = document.createElement('div');
  document.body.append(root);
  const calls = [];
  let id = 1;
  const store = new Map();
  // The queue hands out its seat with `join`, as the cookie does; the other fake boxes start seated.
  let seated = !(box instanceof QueueBox);
  const send = box.client ? box.client().fetch : null;
  const env = {
    fetch: async (url, init = {}) => {
      const path = String(url).split('/api/pocket/t/')[1] ?? String(url);
      const body = init.body ? JSON.parse(init.body) : undefined;
      calls.push({ path, body });
      if (send) return send(url, init);
      const r = box.handle(path, body ?? {}, { method: init.method ?? 'GET', seated });
      if (path === 'join' && r.status < 400) seated = true;
      return { ok: r.status < 400, status: r.status, json: async () => r.body };
    },
    WebSocket: undefined,
    setTimeout: () => id++,
    clearTimeout: () => {},
    setInterval: () => id++,
    clearInterval: () => {},
    now: () => Date.now(),
    location: { pathname: '/p/t', protocol: 'http:', host: 'localhost' },
    store: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) },
    ...extra,
  };
  const app = new App(root, env, box.code);
  await app.start(null);
  await flush();
  cleanup.push(() => (app.stop?.(), root.remove()));
  return { root, $: (s) => root.querySelector(s), acts: (name) => calls.filter((c) => c.path === 'action' && (!name || c.body?.name === name)) };
}

// ---- the four boxes: what a press of Enter does, and what must still be there after one that confirms a word

const boxes = {
  'front desk message': {
    text: 'タオルをもう一枚',
    does: 'sends the message',
    open: async () => {
      const p = await page(m.DeskApp, new DeskBox('desk-first', { code: 't' }));
      return { box: () => p.$('#d-say'), done: () => p.acts().length };
    },
  },
  'note on a gift': {
    text: '三人で贈ります',
    does: 'claims the gift',
    open: async () => {
      const wish = new WishBox();
      wish.code = 't';
      const p = await page(m.WishlistApp, wish, { random: (b) => g.crypto.getRandomValues(b) });
      await click(p.$('[data-k="claim-grinder"]'));
      return { box: () => p.$('#wl-note'), done: () => p.acts().length, sheet: () => p.$('.wl-sheet') };
    },
  },
  'name in the queue': {
    text: '하나',
    does: 'takes a place',
    open: async () => {
      const q = new QueueBox('queue-take-name--1');
      q.code = 't';
      const p = await page(m.QueueApp, q, { buzz: { navigator: {} } });
      return { box: () => p.$('#qname'), done: () => q.takes.length };
    },
  },
  "new bot's name": {
    text: '小助手',
    does: 'moves on to the job',
    open: async () => {
      const host = document.createElement('div');
      document.body.append(host);
      const root = m.createRoot(host);
      cleanup.push(() => (root.unmount(), host.remove()));
      root.render(m.React.createElement(m.NewAgentModal, { isOpen: true, onClose() {}, onSubmit() {} }));
      await flush();
      let moved = 0;
      host.querySelector('#agent-job').addEventListener('focus', () => moved++);
      return { box: () => host.querySelector('#agent-name'), done: () => moved };
    },
  },
};

for (const [name, b] of Object.entries(boxes)) {
  for (const [how, o] of [['Enter while a word is being built', COMPOSING], ['Safari’s Enter that confirms a word (keyCode 229)', SAFARI]]) {
    test(`${name}: ${how} does nothing, and the text stays`, async () => {
      const p = await b.open();
      await type(p.box(), b.text);
      const left = await key(p.box(), 'Enter', o);
      assert.equal(p.done(), 0, `it never ${b.does}`);
      assert.equal(p.box()?.value, b.text);
      assert.equal(left, true, 'the browser keeps the key');
    });
  }
  test(`guard, ${name}: a normal Enter ${b.does}, once`, async () => {
    const p = await b.open();
    await type(p.box(), b.text);
    await key(p.box(), 'Enter', { keyCode: 13 });
    assert.equal(p.done(), 1);
  });
}

test('guard, front desk message: Shift+Enter is left to the browser, for a new line', async () => {
  const p = await boxes['front desk message'].open();
  await type(p.box(), 'Hi');
  assert.equal(await key(p.box(), 'Enter', { keyCode: 13, shiftKey: true }), true);
  assert.equal(p.done(), 0);
  assert.equal(p.box().value, 'Hi');
});

// ---- Escape: the sheets and the form around a text box

const layers = {
  'note on a gift': async () => {
    const p = await boxes['note on a gift'].open();
    return { box: p.box, layer: p.sheet };
  },
  'note with a booking': async () => {
    const p = await page(m.DeskApp, new DeskBox('desk-book-declined', { code: 't' }));
    await click(p.$('[data-pick-again]'));
    return { box: () => p.$('#pk-note'), layer: () => p.$('[data-sheet]') };
  },
  'a new shared cost': async () => {
    const p = await page(m.SplitApp, new SplitBox('split-costs', { code: 't' }));
    await click(p.$('[data-add]'));
    return { box: () => p.$('#sp-what'), layer: () => p.$('form.addf') };
  },
};

for (const [name, open] of Object.entries(layers)) {
  test(`${name}: Escape during a word closes nothing, and the text stays`, async () => {
    for (const o of [COMPOSING, SAFARI]) {
      const p = await open();
      await type(p.box(), 'テント');
      await key(p.box(), 'Escape', o);
      assert.ok(p.layer(), 'still open');
      assert.equal(p.box().value, 'テント');
    }
  });
  test(`guard, ${name}: a normal Escape still closes it`, async () => {
    const p = await open();
    await type(p.box(), 'テント');
    await key(p.box(), 'Escape', { keyCode: 27 });
    assert.equal(p.layer(), null);
  });
}

// ---- one rule, two builds

test('the guest pages and the app give the same answer for every key, and stop the same ones', () => {
  assert.equal(typeof m.guestDom.leaveToIme, 'function', 'the guest pages have the helper');
  for (const k of ['Enter', 'Escape', 'Tab', 'ArrowDown', 'Process', 'a']) {
    for (const o of [{}, { keyCode: 13 }, { keyCode: 27 }, { shiftKey: true }, { isComposing: true }, COMPOSING, SAFARI]) {
      const asked = (ask) => {
        const e = new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...o });
        let stops = 0;
        e.stopPropagation = () => stops++;
        return { leave: ask(e), stops, prevented: e.defaultPrevented };
      };
      const guest = asked((e) => m.guestDom.leaveToIme(e));
      const app = asked((e) => m.leaveToIme({ nativeEvent: e, keyCode: e.keyCode, stopPropagation: () => e.stopPropagation() }));
      assert.deepEqual(guest, app, `${k} ${JSON.stringify(o)}`);
      assert.equal(guest.leave, !!o.isComposing || o.keyCode === 229, `${k} ${JSON.stringify(o)}`);
    }
  }
});
