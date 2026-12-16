// kg5 Pip's home (autonomy/pip-home/brief.md, design autonomy/kwant-guide A.1–A.3, A.5, A.10): the guide lookup, the 5
// states, the once-per-version peek, Hide and Stop peeking, the nook and its menu, the panel, and Show me.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export * from './src/guide';
  export { PipNook, GuideLayer, GuideHelpButton, RailGuideHelp, openGuidePanel, closeGuidePanel } from './src/components/PipHome';
  export { ShowMeLayer } from './src/components/ShowMe';
`);
const h = m.React.createElement;
const settle = (ms = 0) => new Promise((r) => setTimeout(r, ms));

const store = () => {
  const map = new Map();
  return { getItem: (k) => (map.has(k) ? map.get(k) : null), setItem: (k, v) => map.set(k, String(v)), removeItem: (k) => map.delete(k), map };
};

test('the guide: removed or missing means no guide, and a failed lookup is no guide', async () => {
  assert.deepEqual(m.parseGuide({ id: 'k1', name: 'Pip', removed: false }), { id: 'k1', name: 'Pip', removed: false });
  assert.equal(m.parseGuide({ id: 'k1', name: 'Pip', removed: true }).id, null);
  assert.equal(m.parseGuide(null).id, null);
  assert.equal(m.parseGuide({ id: 7 }).id, null);
  const urls = [];
  const ok = await m.fetchGuide('sp 1', async (u) => (urls.push(u), { ok: true, json: async () => ({ id: 'k1', name: 'Pip', removed: false }) }));
  assert.equal(ok.id, 'k1');
  assert.equal(urls[0], '/api/guide?space=sp%201');
  assert.equal((await m.fetchGuide('s', async () => ({ ok: false, json: async () => ({}) }))).id, null);
  assert.equal((await m.fetchGuide('s', async () => { throw new Error('offline'); })).id, null);
});

test('Pip leaves the BOTS list, matched by the guide id', () => {
  const bots = [{ id: 'a' }, { id: 'pip' }, { id: 'b' }];
  assert.deepEqual(m.withoutGuide(bots, 'pip').map((b) => b.id), ['a', 'b']);
  assert.equal(m.withoutGuide(bots, null).length, 3);
});

test('the 5 states: needs you first, then work, then thinking; done only for a finished plan, never for answers', () => {
  assert.equal(m.pipState({ mood: 'idle', open: false }), 'idle');
  assert.equal(m.pipState({ mood: 'idle', open: true }), 'listening');
  assert.equal(m.pipState({ mood: 'thinking', open: true }), 'thinking');
  assert.equal(m.pipState({ mood: 'working', open: false }), 'thinking');
  assert.equal(m.pipState({ mood: 'idle', open: false, applying: true }), 'working');
  assert.equal(m.pipState({ mood: 'finished', open: false }), 'idle');
  assert.equal(m.pipState({ mood: 'finished', open: false, planDone: true }), 'done');
  assert.equal(m.pipState({ mood: 'needs_you', open: true, applying: true }), 'needs_you');
  assert.equal(m.pipLabel('idle'), 'Ask me about kwant');
  assert.equal(m.pipLabel('working', { done: 4, total: 6 }), 'Setting up 4 of 6…');
  assert.equal(m.pipLabel('done', { done: 6, total: 6 }), 'Done · 6 of 6 set up');
  assert.equal(m.pipLabel('needs_you'), '1 thing needs you');
  assert.equal(m.pipName('Pip', 'idle'), 'Pip, your kwant guide. Open');
  assert.equal(m.pipName('Pip', 'needs_you'), 'Pip, your kwant guide. 1 thing needs you. Open');
});

test('the peek: never on a first run, once after an update, once per empty screen, never while busy or turned off', () => {
  const s = store();
  const base = { latest: '0.10.3', home: true, busy: false };
  assert.equal(m.peekNow(base, s), null, 'first version on this device is recorded quietly');
  assert.equal(s.map.get(m.PEEK_VERSION_KEY), '0.10.3');
  assert.equal(m.peekNow({ ...base, latest: '0.10.4', busy: true }, s), null, 'never over a running chat or a sheet');
  assert.equal(m.peekNow({ ...base, latest: '0.10.4', home: false }, s), null, 'hidden or no guide: no peek');
  assert.deepEqual(m.peekNow({ ...base, latest: '0.10.4' }, s), { kind: 'update', where: 'update' });
  m.peekDone('0.10.4', 'update', s);
  assert.equal(m.peekNow({ ...base, latest: '0.10.4' }, s), null, 'dismissed is gone for that version');
  assert.deepEqual(m.peekNow({ ...base, latest: '0.10.4', emptyScreen: 'space-empty' }, s), { kind: 'empty', where: 'space-empty' });
  m.peekDone('0.10.4', 'space-empty', s);
  assert.equal(m.peekNow({ ...base, latest: '0.10.4', emptyScreen: 'space-empty' }, s), null);
  m.setPeeksOff(true, s);
  assert.equal(m.peekNow({ ...base, latest: '0.10.5' }, s), null, 'Stop peeking turns both off');
});

test('screen targets for Show me, and the control selector', () => {
  assert.deepEqual(m.screenTarget('settings/app/bots'), { kind: 'app-settings', page: 'bots' });
  assert.deepEqual(m.screenTarget('settings/app'), { kind: 'app-settings', page: 'general' });
  assert.deepEqual(m.screenTarget('settings/routines'), { kind: 'space-settings', tab: 'routines' });
  assert.deepEqual(m.screenTarget('board'), { kind: 'page', page: 'board' });
  assert.equal(m.screenTarget('nowhere/at-all'), null);
  assert.equal(m.controlSelector('pocket-apps'), '[data-control-id="pocket-apps"]');
  assert.equal(m.notFoundTip(['Settings', 'All spaces', 'Bots on their own']), "I couldn't find it on this screen. It's in Settings › All spaces › Bots on their own.");
});

test('showMe: at most 3 steps; an app-offered tour plays once per screen; a tap always plays', () => {
  localStorage.clear();
  const steps = [1, 2, 3, 4].map((n) => ({ screen_id: `settings/app/bots`, control_id: `c${n}`, tip: `t${n}` }));
  assert.equal(m.showMe(steps), true);
  assert.equal(m.currentShowMe().steps.length, 3);
  m.endShowMe();
  assert.equal(m.currentShowMe(), null);
  assert.equal(m.tourSeen('settings/app/bots'), true);
  assert.equal(m.showMe('settings/app/bots', 'pocket-apps', 'Here.', { once: true }), false, 'seen tours never replay on their own');
  assert.equal(m.showMe('settings/app/bots', 'pocket-apps', 'Here.'), true, 'Show me tapped again plays');
  m.endShowMe();
  assert.equal(m.showMe([]), false);
});

const mount = () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  return { host, root, done: () => (root.unmount(), host.remove()) };
};
const guide = { id: 'pip1', name: 'Pip', removed: false };
const nookProps = { guide, latest: '0.10.3', latestLine: null, busy: false, emptyScreen: null, onWhatsNew() {}, onOpenChat() {} };

g.fetch = g.window.fetch = async () => ({ ok: true, json: async () => [] });

test('nook: named with its state, opens the panel docked, and its menu hides Pip on this device', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.PipNook, nookProps), h(m.GuideLayer, { guide, phone: false, screen: { id: 'chat/bot', path: ['Ada'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null }))));
  const open = r.host.querySelector('[data-pip-open]');
  assert.equal(open.getAttribute('aria-label'), 'Pip, your kwant guide. Open');
  assert.match(r.host.textContent, /Ask me about kwant/);
  m.flushSync(() => open.click());
  await settle(5);
  const panel = r.host.querySelector('[data-guide-panel]');
  assert.equal(panel?.getAttribute('data-guide-panel'), 'docked');
  assert.match(panel.textContent, /About: Ada/);
  assert.match(panel.textContent, /Pip sees which screen you're on, nothing else\./);
  assert.match(r.host.textContent, /Listening…/);
  assert.equal(r.host.querySelectorAll('[data-guide-chips] button').length, 3);
  m.flushSync(() => m.closeGuidePanel());
  assert.equal(r.host.querySelector('[data-guide-panel]'), null);
  // The menu: 4 items; Hide removes the nook on this device.
  m.flushSync(() => r.host.querySelector('[aria-label="Pip menu"]').click());
  const items = [...r.host.querySelectorAll('[data-pip-menu] [role^="menuitem"]')].map((b) => b.textContent);
  assert.equal(items.length, 4);
  assert.match(items[0], /Open the full chat with Pip/);
  assert.match(items[1], /Stop peeking after updates.*What’s new still shows in Settings/);
  assert.match(items[2], /Hide Pip from the sidebar/);
  assert.match(items[3], /Remove Pip…/);
  m.flushSync(() => [...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')][1].click());
  await settle();
  assert.equal(r.host.querySelector('[data-pip-nook]'), null, 'hidden: no nook');
  assert.equal(localStorage.getItem(m.HIDDEN_KEY), '1');
  m.setPipHidden(false);
  r.done();
});

test('no guide: no nook, no "?" and no panel', () => {
  const none = { id: null, name: null, removed: true };
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.PipNook, { ...nookProps, guide: none }), h(m.GuideHelpButton, { guide: none, phone: false }), h(m.GuideLayer, { guide: none, phone: false, screen: { id: 'x', path: [] }, version: null, onOpenChat() {}, onRemove: async () => null }))));
  m.flushSync(() => m.openGuidePanel('help'));
  assert.equal(r.host.innerHTML, '<div></div>');
  m.flushSync(() => m.closeGuidePanel());
  r.done();
});

test('"?" opens the right-docked panel and is lit while it is open', async () => {
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: false }), h(m.GuideLayer, { guide, phone: false, screen: { id: 'settings/app/bots', path: ['Settings', 'All spaces', 'Bots'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null }))));
  const q = r.host.querySelector('[data-guide-help]');
  assert.equal(q.getAttribute('aria-label'), 'Ask Pip about this screen');
  m.flushSync(() => q.click());
  await settle(5);
  assert.equal(r.host.querySelector('[data-guide-panel]').getAttribute('data-guide-panel'), 'right');
  assert.equal(q.getAttribute('aria-expanded'), 'true');
  assert.match(r.host.textContent, /What does Pocket apps do\?/);
  assert.match(r.host.textContent, /Answers come from the kwant 0.10.3 manual on this computer\./);
  m.flushSync(() => m.closeGuidePanel());
  r.done();
});

test('Show me: a missing control gets the not-found tip and no ring; it navigates first', async () => {
  const went = [];
  const r = mount();
  m.flushSync(() => r.root.render(h(m.ShowMeLayer, { phone: false, navigate: (id) => went.push(id) })));
  m.flushSync(() => m.showMe([{ screen_id: 'settings/app/bots', control_id: 'renamed-away', tip: 'Turn this on.', path: ['Settings', 'All spaces', 'Bots'] }]));
  await settle(1800);
  assert.deepEqual(went, ['settings/app/bots']);
  assert.equal(r.host.querySelector('[data-show-me]')?.getAttribute('data-show-me'), 'missing');
  assert.equal(r.host.querySelector('[data-show-me-ring]'), null);
  assert.match(r.host.textContent, /I couldn't find it on this screen\. It's in Settings › All spaces › Bots\./);
  assert.match(r.host.textContent, /Step 1 of 1/);
  m.flushSync(() => [...r.host.querySelectorAll('button')].find((b) => b.textContent === 'Skip').click());
  assert.equal(m.currentShowMe(), null);
  r.done();
});

test('Take me there (screen only): opens the screen at once, no ring, no scrim, "You\'re in …", never not-found', async () => {
  const went = [];
  const r = mount();
  m.flushSync(() => r.root.render(h(m.ShowMeLayer, { phone: false, navigate: (id) => went.push(id) })));
  m.flushSync(() => m.showMe([{ screen_id: 'settings/routines', control_id: '', tip: 'ignored', path: ['Settings', 'All spaces', 'Routines'] }]));
  await settle(30);
  assert.deepEqual(went, ['settings/routines']);
  assert.equal(r.host.querySelector('[data-show-me]')?.getAttribute('data-show-me'), 'screen', 'shown without the 1.5 s wait');
  assert.equal(r.host.querySelector('[data-show-me-ring]'), null);
  assert.equal(r.host.querySelector('.bg-black\\/60'), null, 'no scrim');
  assert.match(r.host.textContent, /You're in Routines\./);
  assert.doesNotMatch(r.host.textContent, /couldn't find|Step 1 of 1|Skip/);
  const card = r.host.querySelector('[role="dialog"]');
  assert.equal(card.style.bottom, '24px');
  await settle(1800);
  assert.doesNotMatch(r.host.textContent, /couldn't find/, 'still never says not-found');
  m.flushSync(() => [...r.host.querySelectorAll('button')].find((b) => b.textContent === 'Got it').click());
  assert.equal(m.currentShowMe(), null);
  r.done();
});

test('Take me there on a phone: 16 px side margins above the safe area; a joined path reads by its last label', async () => {
  assert.equal(m.screenOnlyTip(['Settings › All spaces › Bots']), "You're in Bots.");
  assert.equal(m.screenOnlyTip([]), "You're here.");
  assert.equal(m.isScreenOnly({ control_id: '  ' }), true);
  const r = mount();
  m.flushSync(() => r.root.render(h(m.ShowMeLayer, { phone: true, navigate() {} })));
  m.flushSync(() => m.showMe([{ screen_id: 'inbox', control_id: '', tip: '', path: ['Inbox'] }]));
  await settle(30);
  const card = r.host.querySelector('[role="dialog"]');
  assert.equal(card.style.left, '16px');
  assert.equal(card.style.right, '16px');
  assert.match(r.host.textContent, /You're in Inbox\./);
  m.flushSync(() => card.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
  await settle(10);
  assert.equal(m.currentShowMe(), null, 'Esc closes it');
  r.done();
});

test('Pip is not counted among your bots: the space sub-line drops 1 only when Pip is in this space', () => {
  const c = { bots: 4, ready_accounts: 1, unread: 0 };
  assert.equal(m.countsWithoutGuide(c, 'pip', ['a', 'b', 'c', 'pip']).bots, 3);
  assert.equal(m.countsWithoutGuide(c, 'pip', ['a', 'b', 'c', 'd']).bots, 4, 'Pip lives in another space');
  assert.equal(m.countsWithoutGuide(c, null, ['a']).bots, 4);
  assert.equal(m.countsWithoutGuide(undefined, 'pip', ['pip']), undefined);
  assert.equal(m.countsWithoutGuide({ ...c, bots: 0 }, 'pip', ['pip']).bots, 0);
});

test('the peek line always ends as a sentence', async () => {
  const pm = await loadBundled(`export { asSentence } from './src/components/PipHome';`);
  assert.equal(pm.asSentence('Keep a chat file for your bots'), 'Keep a chat file for your bots.');
  assert.equal(pm.asSentence('Pocket apps are here!'), 'Pocket apps are here!');
  assert.equal(pm.asSentence('Wait for it…'), 'Wait for it…');
});

test('Show me ready: false until a layer mounts, false again after it unmounts', () => {
  assert.equal(m.showMeReady(), false);
  let seen = 0;
  const off = m.subscribeShowMeReady(() => seen++);
  const r = mount();
  m.flushSync(() => r.root.render(h(m.ShowMeLayer, { phone: false, navigate() {} })));
  assert.equal(m.showMeReady(), true);
  r.done();
  assert.equal(m.showMeReady(), false);
  assert.ok(seen >= 2);
  off();
});

test('Show me: no path means just "I couldn\'t find it on this screen."; a joined string path still reads', async () => {
  const r = mount();
  m.flushSync(() => r.root.render(h(m.ShowMeLayer, { phone: false, navigate() {} })));
  m.flushSync(() => m.showMe('settings/app/bots', 'nope'));
  await settle(1800);
  assert.match(r.host.textContent, /I couldn't find it on this screen\.(?! It's in)/);
  assert.doesNotMatch(r.host.textContent, /It's in/);
  m.flushSync(() => m.endShowMe());
  m.flushSync(() => m.showMe([{ screen_id: 'settings/app/bots', control_id: 'nope', tip: '', path: 'Settings › Bots' }]));
  await settle(1800);
  assert.match(r.host.textContent, /It's in Settings › Bots\./);
  m.flushSync(() => m.endShowMe());
  r.done();
});

const layer = (phone = false) => h(m.GuideLayer, { guide, phone, screen: { id: 'chat/bot', path: ['Ada'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null });

test('menu: arrows reach every item, Stop peeking included; focus is visible', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.PipNook, nookProps), layer())));
  m.flushSync(() => r.host.querySelector('[aria-label="Pip menu"]').click());
  await settle();
  const menu = r.host.querySelector('[data-pip-menu]');
  const items = [...menu.querySelectorAll('[role^="menuitem"]')];
  assert.equal(document.activeElement, items[0]);
  const down = () => m.flushSync(() => menu.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })));
  down();
  assert.equal(document.activeElement.getAttribute('role'), 'menuitemcheckbox', 'Stop peeking is not skipped');
  down();
  assert.match(document.activeElement.textContent, /Hide Pip/);
  for (const b of items) assert.match(b.className, /focus-visible:outline-sky-300/);
  assert.doesNotMatch(items[2].innerHTML, /font-semibold/);
  assert.match(items[2].textContent, /Then it’s the “\?” in the rail/, 'desktop: Hide says where Pip goes');
  assert.doesNotMatch(items[2].textContent, /Still behind every/);
  m.flushSync(() => m.closeGuidePanel());
  r.done();
});

test('Hide can be undone from the "?" panel\'s menu', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.PipNook, nookProps), h(m.GuideHelpButton, { guide, phone: false }), layer())));
  m.flushSync(() => r.host.querySelector('[data-pip-nook] [aria-label="Pip menu"]').click());
  m.flushSync(() => [...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')].find((b) => /Hide Pip/.test(b.textContent)).click());
  assert.equal(r.host.querySelector('[data-pip-nook]'), null);
  m.flushSync(() => r.host.querySelector('[data-guide-help]').click());
  await settle(5);
  m.flushSync(() => r.host.querySelector('[data-guide-panel] [aria-label="Pip menu"]').click());
  const show = [...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')].find((b) => /Show Pip in the sidebar/.test(b.textContent));
  assert.ok(show, 'Show Pip in the sidebar is offered while hidden');
  assert.match(show.textContent, /Back at the bottom of the sidebar/);
  m.flushSync(() => show.click());
  assert.equal(localStorage.getItem(m.HIDDEN_KEY), null);
  assert.ok(r.host.querySelector('[data-pip-nook]'), 'the nook is back');
  m.flushSync(() => m.closeGuidePanel());
  r.done();
});

test('Remove: says chats are deleted, a real danger button, and Keep Pip returns focus to the menu button', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.PipNook, nookProps), layer())));
  const menuBtn = r.host.querySelector('[data-pip-nook] [aria-label="Pip menu"]');
  menuBtn.focus();
  m.flushSync(() => menuBtn.click());
  m.flushSync(() => [...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')].find((b) => /Remove Pip/.test(b.textContent)).click());
  await settle(5);
  const dlg = r.host.querySelector('[role="alertdialog"]');
  assert.match(dlg.textContent, /It won't come back, and your chats with Pip are deleted too\./);
  assert.doesNotMatch(dlg.textContent, /kept/);
  assert.match(dlg.querySelector('[data-pip-remove]').className, /bg-bad/);
  assert.equal(document.activeElement, dlg.querySelector('[data-cancel]'));
  m.flushSync(() => dlg.querySelector('[data-cancel]').click());
  await settle(5);
  assert.equal(document.activeElement, r.host.querySelector('[data-pip-nook] [aria-label="Pip menu"]'));
  r.done();
});

test('closing a panel opened from "?" puts focus back on "?"', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: false }), layer())));
  const q = r.host.querySelector('[data-guide-help]');
  q.focus();
  m.flushSync(() => q.click());
  await settle(5);
  assert.notEqual(document.activeElement, q, 'focus moved into the panel');
  m.flushSync(() => r.host.querySelector('[data-guide-panel] [aria-label="Close"]').click());
  await settle(5);
  assert.equal(document.activeElement, r.host.querySelector('[data-guide-help]'));
  r.done();
});

test('Take me there: when the opener went with the panel, Esc puts focus on "?" (Rigel F6), never <body>', async () => {
  localStorage.clear();
  const r = mount();
  const opener = document.createElement('button');
  opener.textContent = 'chip in the panel';
  document.body.append(opener);
  opener.focus();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: false }), h(m.ShowMeLayer, { phone: false, navigate: () => opener.remove() }))));
  m.flushSync(() => m.showMe([{ screen_id: 'inbox', control_id: '', tip: '' }]));
  await settle(30);
  assert.ok(r.host.querySelector('[role="dialog"]')?.contains(document.activeElement), 'focus starts in the card');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle(20);
  assert.equal(m.currentShowMe(), null);
  assert.equal(document.activeElement, r.host.querySelector('[data-guide-help]'));
  r.done();
});

test('Take me there on a phone page with no perch, "?" or composer (Inbox, Mission board): Esc lands on the main pane, never <body> (Rigel F6 round 4)', async () => {
  localStorage.clear();
  const r = mount();
  const opener = document.createElement('button');
  opener.textContent = 'chip in the sheet';
  document.body.append(opener);
  opener.focus();
  const pane = () => h('main', { id: 'main-pane', tabIndex: -1, 'data-main-pane': '' }, h('h2', null, 'Inbox'));
  m.flushSync(() => r.root.render(h('div', null, pane(), h(m.ShowMeLayer, { phone: true, navigate: () => opener.remove() }))));
  m.flushSync(() => m.showMe([{ screen_id: 'inbox', control_id: '', tip: '' }]));
  await settle(30);
  assert.ok(r.host.querySelector('[role="dialog"]')?.contains(document.activeElement), 'focus starts in the card');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle(20);
  assert.equal(m.currentShowMe(), null);
  assert.equal(document.activeElement, r.host.querySelector('#main-pane'));
  r.done();
});

test('pip-smarter P3: a chip and a typed question both tell Pip which screen the panel is about (guide_screen)', async () => {
  localStorage.clear();
  const sent = [];
  const before = g.fetch;
  g.fetch = g.window.fetch = async (url, init) => {
    if (url === '/api/chat/send') sent.push(JSON.parse(init.body));
    return { ok: true, json: async () => [] };
  };
  const screen = { id: 'chat/channel', path: ['#general'] };
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: false }), h(m.GuideLayer, { guide, phone: false, screen, version: '0.10.7', onOpenChat() {}, onRemove: async () => null }))));
  m.flushSync(() => r.host.querySelector('[data-guide-help]').click());
  await settle(5);
  assert.match(r.host.querySelector('[data-guide-panel]').textContent, /About: #general/);
  const chip = [...r.host.querySelectorAll('[data-guide-chips] button')].find((b) => b.textContent === 'Who answers here?');
  m.flushSync(() => chip.click());
  await settle(5);
  assert.equal(sent.length, 1);
  assert.equal(sent[0].kwant_id, 'pip1');
  assert.equal(sent[0].prompt, 'Who answers here?');
  assert.deepEqual(sent[0].guide_screen, { id: 'chat/channel', path: ['#general'] });
  // A typed question carries the same screen; the prompt stays only what the person wrote.
  const field = r.host.querySelector('[aria-label="Ask Pip"]');
  const setValue = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  m.flushSync(() => {
    setValue.call(field, 'How do I clear it?');
    field.dispatchEvent(new window.Event('input', { bubbles: true }));
  });
  m.flushSync(() => r.host.querySelector('[data-guide-panel] form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true })));
  await settle(5);
  assert.equal(sent.length, 2);
  assert.equal(sent[1].prompt, 'How do I clear it?');
  assert.deepEqual(sent[1].guide_screen, { id: 'chat/channel', path: ['#general'] });
  m.flushSync(() => m.closeGuidePanel());
  r.done();
  g.fetch = g.window.fetch = before;
});

test('pip-smarter P3: guide_screen fits the server contract, so a long channel name never drops the screen', () => {
  const long = '#' + 'a'.repeat(60);
  const out = m.guideScreenBody({ id: 'chat/channel', path: [long] });
  assert.equal(out.id, 'chat/channel');
  assert.equal([...out.path[0]].length, 40);
  assert.ok(out.path[0].endsWith('…'));
  assert.deepEqual(m.guideScreenBody({ id: 'settings/app/bots', path: ['Settings', 'All spaces', 'Bots'] }), { id: 'settings/app/bots', path: ['Settings', 'All spaces', 'Bots'] });
  assert.deepEqual(m.guideScreenBody({ id: 'x', path: [' ', 'a', 'b', 'c', 'd', 'e', 'f', 'g'] }).path, ['a', 'b', 'c', 'd', 'e', 'f']);
});

// Pip in one place at a time (Oleks, Dec 16): on desktop the rail's Help shows only once Pip is hidden from the sidebar.
const desktopBand = () => {
  const was = g.window.matchMedia;
  g.window.matchMedia = (q) => ({ matches: true, media: q, addEventListener() {}, removeEventListener() {} });
  return () => (g.window.matchMedia = was);
};

test('desktop rail Help: none while the nook shows; exactly one once Pip is hidden, and it opens the right panel', async () => {
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  try {
    m.flushSync(() => r.root.render(h('div', null, h(m.PipNook, nookProps), h(m.RailGuideHelp), h(m.GuideLayer, { guide, phone: false, screen: { id: 'chat/bot', path: ['Ada'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null }))));
    await settle();
    assert.ok(r.host.querySelector('[data-pip-nook]'), 'the nook shows');
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 0, 'nook shown: no rail Help');
    assert.equal(r.host.querySelectorAll('[data-guide-help]').length, 0, 'nook shown: no "?" at all');
    m.flushSync(() => r.host.querySelector('[data-pip-nook] [aria-label="Pip menu"]').click());
    m.flushSync(() => [...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')].find((b) => /Hide Pip from the sidebar/.test(b.textContent)).click());
    await settle();
    assert.equal(r.host.querySelector('[data-pip-nook]'), null, 'hidden: no nook');
    const help = r.host.querySelectorAll('[data-rail-help]');
    assert.equal(help.length, 1, 'hidden: exactly one rail Help');
    assert.equal(r.host.querySelectorAll('[data-guide-help]').length, 1);
    assert.equal(help[0].getAttribute('aria-label'), 'Help for this view');
    m.flushSync(() => help[0].click());
    await settle(5);
    assert.equal(r.host.querySelector('[data-guide-panel]')?.getAttribute('data-guide-panel'), 'right');
    assert.equal(help[0].getAttribute('aria-expanded'), 'true');
    m.flushSync(() => help[0].click());
    assert.equal(r.host.querySelector('[data-guide-panel]'), null, 'a second press closes it');
    m.flushSync(() => m.setPipHidden(false));
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 0, 'shown again: the rail Help goes');
    assert.ok(r.host.querySelector('[data-pip-nook]'));
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    m.setPipHidden(false);
    r.done();
    undo();
  }
});

test('desktop rail Help: Pip not hidden but no nook on screen (folded sidebar, narrow band) -> exactly one (Rigel F1, #2282)', async () => {
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  const view = (nook) => h('div', null, nook ? h(m.PipNook, nookProps) : null, h(m.RailGuideHelp), layer());
  try {
    // App.tsx draws the sidebar (and its nook) only while it is docked: folded means no PipNook at all.
    m.flushSync(() => r.root.render(view(false)));
    await settle();
    assert.equal(localStorage.getItem(m.HIDDEN_KEY), null, 'Pip is not hidden');
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 1, 'folded: the rail Help is the way in');
    m.flushSync(() => r.host.querySelector('[data-rail-help]').click());
    await settle(5);
    assert.equal(r.host.querySelector('[data-guide-panel]')?.getAttribute('data-guide-panel'), 'right');
    m.flushSync(() => m.closeGuidePanel());
    m.flushSync(() => r.root.render(view(true)));
    await settle();
    assert.equal(r.host.querySelectorAll('[data-pip-nook]').length, 1);
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 0, 'docked: never both');
    m.flushSync(() => r.root.render(view(false)));
    await settle();
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 1, 'folded again: back in the rail');
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    r.done();
    undo();
  }
});

test('phone: no rail Help even with Pip hidden, so the header "?" stays the only [data-guide-help] (Rigel F1)', async () => {
  localStorage.clear();
  m.setPipHidden(true);
  const r = mount();
  try {
    m.flushSync(() => r.root.render(h('div', null, h(m.RailGuideHelp), h(m.GuideHelpButton, { guide, phone: true }), layer(true))));
    await settle();
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 0);
    assert.equal(r.host.querySelectorAll('[data-guide-help]').length, 1);
  } finally {
    m.setPipHidden(false);
    r.done();
  }
});
