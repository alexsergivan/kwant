// kg5 Pip's home (autonomy/pip-home/brief.md, design autonomy/kwant-guide A.1–A.3, A.5, A.10): the guide lookup, the 5
// states, the once-per-version peek, Hide (phone) and Stop peeking, the rail "?" (Pip on a computer, #2282) and Pip's
// menu, the panel, and Show me.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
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
  export { GuideLayer, GuideHelpButton, RailGuideHelp, PipRailHome, openGuidePanel, closeGuidePanel } from './src/components/PipHome';
  export * as PipHomeModule from './src/components/PipHome';
  export { ShowMeLayer } from './src/components/ShowMe';
`);
const h = m.React.createElement;
const settle = (ms = 0) => new Promise((r) => setTimeout(r, ms));
// Waits until fn() returns something, and returns that (or the last falsy value after ms). A fixed settle() is only for
// proving that something does not happen: on a slow CI machine 5 ms can pass before an answer is drawn.
const until = async (fn, ms = 5000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = fn();
    if (v || Date.now() > end) return v;
    await settle(10);
  }
};
/** Waits for something on the page; `what` names it when it never comes. */
const find = async (fn, what) => {
  const el = await until(fn);
  assert.ok(el, `${what} did not appear`);
  return el;
};
// Checked before React runs: an error thrown inside flushSync has this whole test bundle (5 MB) in its stack trace,
// and CI took 20 to 37 minutes to print that line.
const click = (el, what = 'the button to press') => {
  assert.ok(el, `${what} is not on the page`);
  m.flushSync(() => el.click());
};
const nameOf = (el) => (el ? `<${el.tagName.toLowerCase()}> "${(el.getAttribute('aria-label') ?? el.textContent).slice(0, 60)}"` : 'nothing');
// Never assert.equal on two elements: a failure prints both with their whole React tree.
const sameElement = (a, b, what) => assert.ok(!!b && a === b, `${what}: expected ${nameOf(b)}, got ${nameOf(a)}`);
const absent = (el, what = 'should not be on the page') => assert.ok(!el, `${what}: found ${nameOf(el)}`);
const focusOn = async (get, what) => {
  await until(() => get() && document.activeElement === get());
  sameElement(document.activeElement, get(), what);
};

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

const mounted = new Set();
const mount = () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const done = () => {
    if (mounted.delete(done)) root.unmount(), host.remove();
  };
  mounted.add(done);
  return { host, root, done };
};
// A test that fails halfway leaves nothing behind. An open panel or a second "?" from it failed three later tests too.
const plainFetch = async () => ({ ok: true, json: async () => [] });
const phoneMedia = g.window.matchMedia;
afterEach(async () => {
  m.flushSync(() => m.closeGuidePanel());
  m.flushSync(() => m.endShowMe());
  for (const done of [...mounted]) done();
  await settle(); // closing the panel hands focus back in a timer
  document.body.replaceChildren();
  m.setPipHidden(false);
  g.window.matchMedia = phoneMedia;
  g.fetch = g.window.fetch = plainFetch;
});
const guide = { id: 'pip1', name: 'Pip', removed: false };
const homeProps = { guide, latest: '0.10.3', latestLine: null, busy: false, emptyScreen: null, onWhatsNew() {}, onOpenChat() {} };

g.fetch = g.window.fetch = plainFetch;

/** Show me's card once it listens for Esc: focus gets there a moment earlier, and an Esc pressed in between is lost. */
const cardReady = (r) => find(() => r.host.querySelector('[role="dialog"][data-escape-layer]'), 'the Show me card');

// On a computer (every band query matches); the phone is the default here (none match).
const desktopBand = () => {
  const was = g.window.matchMedia;
  g.window.matchMedia = (q) => ({ matches: true, media: q, addEventListener() {}, removeEventListener() {} });
  return () => (g.window.matchMedia = was);
};
const desk = (extra = {}) => h('div', null, h(m.RailGuideHelp), h(m.PipRailHome, { ...homeProps, ...extra }), h(m.GuideLayer, { guide, phone: false, screen: { id: 'chat/bot', path: ['Ada'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null }));

test('rail "?" is Pip on a computer: named with its state, opens the right panel; the menu has no Hide', async () => {
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  try {
    m.flushSync(() => r.root.render(desk()));
    const q = await find(() => r.host.querySelector('[data-rail-help]'), 'the rail "?"');
    await settle();
    assert.ok(q.hasAttribute('data-guide-help'), 'still the [data-guide-help] for Show me and focus');
    assert.equal(q.getAttribute('aria-label'), 'Ask Pip about kwant.');
    assert.equal(q.getAttribute('title'), 'Ask Pip about kwant.');
    absent(r.host.querySelector('[data-rail-pip-mark]'), 'idle: no mark');
    // Pip's face, not a "?" glyph (Oleks: "more cute, not just "?""); hidden from the reader, the name says it.
    const face = q.querySelector('[data-rail-pip-face]');
    assert.ok(face, 'the tile draws Pip\'s face');
    assert.equal(face.getAttribute('aria-hidden'), 'true');
    assert.ok(face.firstElementChild, 'a ModernAvatar inside');
    absent(q.querySelector('svg.lucide-circle-help, svg.lucide-help-circle'), 'no "?" glyph');
    click(q);
    const panel = await find(() => r.host.querySelector('[data-guide-panel]'), 'the panel');
    assert.equal(panel.getAttribute('data-guide-panel'), 'right');
    assert.match(panel.textContent, /About: Ada/);
    assert.match(panel.textContent, /Pip sees which screen you're on, nothing else\./);
    assert.equal(q.getAttribute('aria-expanded'), 'true');
    assert.match(q.className, /kw-rail-on/);
    assert.equal(q.getAttribute('aria-label'), 'Ask Pip about kwant. Listening.');
    await find(() => r.host.querySelector('[data-guide-chips] button'), 'the suggested questions');
    assert.equal(r.host.querySelectorAll('[data-guide-chips] button').length, 3);
    // The panel's menu: 3 items on a computer, no Hide (Pip is the rail "?", which always shows).
    click(r.host.querySelector('[data-guide-panel] [aria-label="Pip menu"]'), 'the Pip menu button');
    const items = [...r.host.querySelectorAll('[data-pip-menu] [role^="menuitem"]')].map((b) => b.textContent);
    assert.equal(items.length, 3);
    assert.match(items[0], /Open the full chat with Pip/);
    assert.match(items[1], /Stop peeking after updates.*What’s new still shows in Settings/);
    assert.match(items[2], /Remove Pip…/);
    assert.doesNotMatch(items.join(' '), /Hide Pip|Show Pip|sidebar/);
    click(q);
    assert.equal(r.host.querySelectorAll('[data-guide-panel]').length, 0, 'a second press closes it');
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    r.done();
    undo();
  }
});

test('rail "?" carries Pip\'s state: a mark while it sets up or a plan is done, and the same words in its name', async () => {
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  try {
    m.flushSync(() => r.root.render(desk({ applying: true, progress: { done: 2, total: 5 } })));
    await until(() => r.host.querySelector('[data-rail-pip-mark="working"]'));
    const q = () => r.host.querySelector('[data-rail-help]');
    assert.equal(r.host.querySelector('[data-rail-pip-mark]')?.getAttribute('data-rail-pip-mark'), 'working');
    assert.match(r.host.querySelector('[data-rail-pip-mark]').className, /bg-sky-400/);
    assert.equal(q().getAttribute('aria-label'), 'Ask Pip about kwant. Setting up 2 of 5.');
    assert.equal(q().querySelector('[data-mood]')?.getAttribute('data-mood'), 'working', 'the face moves with Pip\'s mood');
    // Mira round 3: 24 px and bare, so the 10 px dot is the only state mark (no avatar ring on top of it).
    assert.equal(q().querySelector('[data-rail-pip-face] .kw-avatar')?.style.width, '24px', 'the face is 24 px in the 40 px tile');
    absent(q().querySelector('[data-rail-pip-face] [data-state]'), 'working: no avatar ring, only the dot');
    m.flushSync(() => r.root.render(desk({ planDone: true, progress: { done: 5, total: 5 } })));
    await until(() => r.host.querySelector('[data-rail-pip-mark="done"]'));
    assert.equal(r.host.querySelector('[data-rail-pip-mark]')?.getAttribute('data-rail-pip-mark'), 'done');
    assert.match(r.host.querySelector('[data-rail-pip-mark]').className, /bg-ok/);
    absent(q().querySelector('[data-rail-pip-face] [data-state]'), 'done: no holo ring, only the dot');
    assert.equal(q().getAttribute('aria-label'), 'Ask Pip about kwant. Done · 5 of 5 set up.');
    assert.equal(q().getAttribute('title'), q().getAttribute('aria-label'), 'the tooltip says it too, never the colour alone');
  } finally {
    r.done();
    undo();
  }
});

test('red proof (#2282 rail only): the sidebar has no Pip card, and the rail "?" shows with Pip hidden and with the sidebar docked', async () => {
  const fs = await import('node:fs');
  const src = (f) => fs.readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8');
  assert.equal('PipNook' in m.PipHomeModule, false, 'no nook component');
  assert.doesNotMatch(src('App.tsx'), /PipNook|nook=\{/, 'the app passes the sidebar no nook');
  assert.doesNotMatch(src('components/Sidebar.tsx'), /\{nook\}|nook\?: React/, 'the sidebar has no slot for one');
  assert.match(src('App.tsx'), /\{!isPhone && pipHome\('rail'\)\}/, 'on a computer the app feeds the rail "?"');
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  try {
    // Docked: the sidebar is drawn and Pip is not hidden. The rail "?" is the one way in.
    m.flushSync(() => r.root.render(desk()));
    await find(() => r.host.querySelector('[data-rail-help]'), 'the rail "?"');
    await settle();
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 1, 'docked: the rail "?"');
    assert.equal(r.host.querySelectorAll('[data-guide-help]').length, 1, 'exactly one "?"');
    absent(r.host.querySelector('[data-pip-nook]'));
    // A stored Hide Pip (from the old sidebar menu) never hides it.
    m.flushSync(() => m.setPipHidden(true));
    await settle();
    assert.equal(r.host.querySelectorAll('[data-rail-help]').length, 1, 'hidden=true: still the rail "?"');
    click(r.host.querySelector('[data-rail-help]'), 'the rail "?"');
    await until(() => r.host.querySelector('[data-guide-panel]'));
    assert.equal(r.host.querySelector('[data-guide-panel]')?.getAttribute('data-guide-panel'), 'right');
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    m.setPipHidden(false);
    r.done();
    undo();
  }
});

test('the peek sits by the rail "?" on a computer, Pip\'s face in it; Ask Pip opens the right panel and Close comes back to the "?"', async () => {
  localStorage.clear();
  localStorage.setItem(m.PEEK_VERSION_KEY, '0.10.2');
  m.setPipHidden(true); // an old Hide never stops it on a computer either
  const undo = desktopBand();
  const r = mount();
  try {
    m.flushSync(() => r.root.render(desk({ latestLine: 'Pip lives in the rail' })));
    const peek = await find(() => r.host.querySelector('[data-pip-peek]'), 'the peek');
    assert.equal(peek.getAttribute('data-pip-peek'), 'update');
    sameElement(peek.parentElement, r.host.querySelector('[data-rail-help]')?.parentElement, 'anchored beside the rail "?"');
    assert.match(peek.className, /bottom-0 left-\[calc\(100%\+14px\)\]/);
    assert.doesNotMatch(peek.className, /left-3 right-3/);
    assert.match(peek.textContent, /kwant 0\.10\.3 is here\. Pip lives in the rail\./);
    assert.ok(peek.querySelector('[class*="rotate-45"]'), 'it points at the "?"');
    const ask = [...peek.querySelectorAll('button')].find((b) => b.textContent === 'Ask Pip');
    assert.ok(ask, 'the peek has an Ask Pip button');
    ask.focus();
    click(ask);
    await until(() => r.host.querySelector('[data-guide-panel]') && !r.host.querySelector('[data-pip-peek]'));
    assert.equal(r.host.querySelector('[data-guide-panel]')?.getAttribute('data-guide-panel'), 'right');
    assert.equal(r.host.querySelectorAll('[data-pip-peek]').length, 0, 'the peek is done for this version');
    click(r.host.querySelector('[data-guide-panel] [aria-label="Close"]'), 'Close');
    await focusOn(() => r.host.querySelector('[data-rail-help]'), 'the opener went with the peek: focus lands on the rail "?" (Mira)');
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    m.setPipHidden(false);
    r.done();
    undo();
  }
});

test('no guide: no rail "?", no "?" and no panel', () => {
  const none = { id: null, name: null, removed: true };
  const undo = desktopBand();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.RailGuideHelp), h(m.PipRailHome, { ...homeProps, guide: none }), h(m.GuideHelpButton, { guide: none, phone: false }), h(m.GuideLayer, { guide: none, phone: false, screen: { id: 'x', path: [] }, version: null, onOpenChat() {}, onRemove: async () => null }))));
  m.flushSync(() => m.openGuidePanel('help'));
  assert.equal(r.host.innerHTML, '<div></div>');
  m.flushSync(() => m.closeGuidePanel());
  r.done();
  undo();
});

test('"?" opens the right-docked panel and is lit while it is open', async () => {
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: false }), h(m.GuideLayer, { guide, phone: false, screen: { id: 'settings/app/bots', path: ['Settings', 'All spaces', 'Bots'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null }))));
  const q = r.host.querySelector('[data-guide-help]');
  assert.equal(q.getAttribute('aria-label'), 'Ask Pip about this screen');
  click(q);
  const panel = await find(() => r.host.querySelector('[data-guide-panel]'), 'the panel');
  assert.equal(panel.getAttribute('data-guide-panel'), 'right');
  assert.equal(q.getAttribute('aria-expanded'), 'true');
  // The questions come once Pip's messages have loaded.
  await until(() => r.host.querySelector('[data-guide-chips]'));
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
  await until(() => r.host.querySelector('[data-show-me="missing"]'));
  assert.deepEqual(went, ['settings/app/bots']);
  assert.equal(r.host.querySelector('[data-show-me]')?.getAttribute('data-show-me'), 'missing');
  absent(r.host.querySelector('[data-show-me-ring]'));
  assert.match(r.host.textContent, /I couldn't find it on this screen\. It's in Settings › All spaces › Bots\./);
  assert.match(r.host.textContent, /Step 1 of 1/);
  click([...r.host.querySelectorAll('button')].find((b) => b.textContent === 'Skip'), 'Skip');
  assert.equal(m.currentShowMe(), null);
  r.done();
});

test('Take me there (screen only): opens the screen at once, no ring, no scrim, "You\'re in …", never not-found', async () => {
  const went = [];
  const r = mount();
  m.flushSync(() => r.root.render(h(m.ShowMeLayer, { phone: false, navigate: (id) => went.push(id) })));
  m.flushSync(() => m.showMe([{ screen_id: 'settings/routines', control_id: '', tip: 'ignored', path: ['Settings', 'All spaces', 'Routines'] }]));
  await until(() => r.host.querySelector('[data-show-me]'), 1400); // under the 1.5 s it looks for a control
  assert.deepEqual(went, ['settings/routines']);
  assert.equal(r.host.querySelector('[data-show-me]')?.getAttribute('data-show-me'), 'screen', 'shown without the 1.5 s wait');
  absent(r.host.querySelector('[data-show-me-ring]'));
  absent(r.host.querySelector('.bg-black\\/60'), 'no scrim');
  assert.match(r.host.textContent, /You're in Routines\./);
  assert.doesNotMatch(r.host.textContent, /couldn't find|Step 1 of 1|Skip/);
  const card = r.host.querySelector('[role="dialog"]');
  assert.equal(card?.style.bottom, '24px');
  await settle(1800);
  assert.doesNotMatch(r.host.textContent, /couldn't find/, 'still never says not-found');
  click([...r.host.querySelectorAll('button')].find((b) => b.textContent === 'Got it'), 'Got it');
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
  const card = await cardReady(r);
  assert.equal(card.style.left, '16px');
  assert.equal(card.style.right, '16px');
  assert.match(r.host.textContent, /You're in Inbox\./);
  m.flushSync(() => card.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
  await until(() => !m.currentShowMe());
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
  await until(() => r.host.querySelector('[data-show-me="missing"]'));
  assert.match(r.host.textContent, /I couldn't find it on this screen\.(?! It's in)/);
  assert.doesNotMatch(r.host.textContent, /It's in/);
  m.flushSync(() => m.endShowMe());
  m.flushSync(() => m.showMe([{ screen_id: 'settings/app/bots', control_id: 'nope', tip: '', path: 'Settings › Bots' }]));
  await until(() => r.host.querySelector('[data-show-me="missing"]'));
  assert.match(r.host.textContent, /It's in Settings › Bots\./);
  m.flushSync(() => m.endShowMe());
  r.done();
});

const layer = (phone = false) => h(m.GuideLayer, { guide, phone, screen: { id: 'chat/bot', path: ['Ada'] }, version: '0.10.3', onOpenChat() {}, onRemove: async () => null });

test('menu: arrows reach every item, Stop peeking included; focus is visible', async () => {
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  try {
    m.flushSync(() => r.root.render(desk()));
    click(await find(() => r.host.querySelector('[data-rail-help]'), 'the rail "?"'));
    click(await find(() => r.host.querySelector('[data-guide-panel] [aria-label="Pip menu"]'), 'the Pip menu button'));
    const menu = await find(() => r.host.querySelector('[data-pip-menu]'), 'the menu');
    const items = [...menu.querySelectorAll('[role^="menuitem"]')];
    await focusOn(() => items[0], 'focus starts on the first item');
    const down = () => m.flushSync(() => menu.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })));
    down();
    assert.equal(document.activeElement.getAttribute('role'), 'menuitemcheckbox', 'Stop peeking is not skipped');
    down();
    assert.match(document.activeElement.textContent, /Remove Pip/);
    down();
    sameElement(document.activeElement, items[0], 'wraps');
    for (const b of items) assert.match(b.className, /focus-visible:outline-sky-300/);
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    r.done();
    undo();
  }
});

test('phone: Hide Pip from here stays, and can be undone from the "?" panel\'s menu', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: true }), layer(true))));
  click(r.host.querySelector('[data-guide-help]'), 'the "?"');
  click(await find(() => r.host.querySelector('[data-guide-panel] [aria-label="Pip menu"]'), 'the Pip menu button'));
  const items = [...r.host.querySelectorAll('[data-pip-menu] [role^="menuitem"]')];
  assert.equal(items.length, 4);
  assert.match(items[2].textContent, /Hide Pip from here.*Still behind every “\?”/);
  click(items[2]);
  assert.equal(localStorage.getItem(m.HIDDEN_KEY), '1');
  if (!r.host.querySelector('[data-guide-panel]')) {
    click(r.host.querySelector('[data-guide-help]'), 'the "?"');
  }
  click(await find(() => r.host.querySelector('[data-guide-panel] [aria-label="Pip menu"]'), 'the Pip menu button'));
  const show = [...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')].find((b) => /Show Pip here/.test(b.textContent));
  assert.ok(show, 'Show Pip here is offered while hidden');
  assert.match(show.textContent, /Back on the tab bar/);
  click(show);
  assert.equal(localStorage.getItem(m.HIDDEN_KEY), null);
  m.flushSync(() => m.closeGuidePanel());
  r.done();
});

test('Remove: says chats are deleted, a real danger button, and Keep Pip returns focus to the rail "?"', async () => {
  localStorage.clear();
  const undo = desktopBand();
  const r = mount();
  try {
    m.flushSync(() => r.root.render(desk()));
    const q = await find(() => r.host.querySelector('[data-rail-help]'), 'the rail "?"');
    q.focus();
    click(q);
    click(await find(() => r.host.querySelector('[data-guide-panel] [aria-label="Pip menu"]'), 'the Pip menu button'));
    click([...r.host.querySelectorAll('[data-pip-menu] [role="menuitem"]')].find((b) => /Remove Pip/.test(b.textContent)), 'Remove Pip…');
    const dlg = await find(() => r.host.querySelector('[role="alertdialog"]'), 'the question before removing');
    assert.match(dlg.textContent, /It won't come back, and your chats with Pip are deleted too\./);
    assert.doesNotMatch(dlg.textContent, /kept/);
    assert.match(dlg.querySelector('[data-pip-remove]').className, /bg-bad/);
    await focusOn(() => dlg.querySelector('[data-cancel]'), 'focus starts on Keep Pip');
    click(dlg.querySelector('[data-cancel]'));
    await focusOn(() => r.host.querySelector('[data-rail-help]'), 'focus goes back to the rail "?"');
  } finally {
    m.flushSync(() => m.closeGuidePanel());
    r.done();
    undo();
  }
});

test('closing a panel opened from "?" puts focus back on "?"', async () => {
  localStorage.clear();
  const r = mount();
  m.flushSync(() => r.root.render(h('div', null, h(m.GuideHelpButton, { guide, phone: false }), layer())));
  const q = r.host.querySelector('[data-guide-help]');
  q.focus();
  click(q);
  await focusOn(() => r.host.querySelector('[data-guide-panel] input'), 'focus moved into the panel');
  click(r.host.querySelector('[data-guide-panel] [aria-label="Close"]'), 'Close');
  await focusOn(() => r.host.querySelector('[data-guide-help]'), 'focus goes back to the "?"');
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
  const card = await cardReady(r);
  assert.ok(card.contains(document.activeElement), 'focus starts in the card');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await until(() => !m.currentShowMe());
  assert.equal(m.currentShowMe(), null);
  await focusOn(() => r.host.querySelector('[data-guide-help]'), 'focus lands on the "?"');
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
  const card = await cardReady(r);
  assert.ok(card.contains(document.activeElement), 'focus starts in the card');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await until(() => !m.currentShowMe());
  assert.equal(m.currentShowMe(), null);
  await focusOn(() => r.host.querySelector('#main-pane'), 'focus lands on the main pane');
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
  click(r.host.querySelector('[data-guide-help]'), 'the "?"');
  const panel = await find(() => r.host.querySelector('[data-guide-panel]'), 'the panel');
  assert.match(panel.textContent, /About: #general/);
  click(await find(() => [...r.host.querySelectorAll('[data-guide-chips] button')].find((b) => b.textContent === 'Who answers here?'), 'the question "Who answers here?"'));
  await until(() => sent.length);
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
  // Send is off until the first question is through.
  await find(() => r.host.querySelector('[aria-label="Send"]:not(:disabled)'), 'a Send button that is on');
  m.flushSync(() => r.host.querySelector('[data-guide-panel] form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true })));
  await until(() => sent.length > 1);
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
