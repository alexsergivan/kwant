// stickers-tell-the-truth (#1802): a fresh install shows no "New" stickers for what it shipped with; at most one
// sticker draws, the newest due one, and only on a navigation item; the starters sticker and the composer's
// floating "New" on "@" are gone; Pip's phone line says where Pip really is.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'localStorage', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: true, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

// 0.10.3 and 0.10.9 dated today, so pocket-apps (0.10.3), frameworks (0.10.3) and dev-map (0.10.9) are all in their 14 days.
const m = await loadBundled(`
  export * from './src/whatsNew';
  export { NewTag } from './src/components/NewTag';
  export { PIP_PHONE_LINE } from './src/components/PipHome';
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
`, { liveStickers: ['0.10.3', '0.10.9'] });
after(() => {
  m.setNewClock(null);
  m.setFirstVersion(undefined);
});

const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');
const store = () => {
  const mem = new Map();
  return { getItem: (k) => (mem.has(k) ? mem.get(k) : null), setItem: (k, v) => void mem.set(k, v) };
};
const NOW = Date.now();

test('fresh install: nothing it shipped with is New; an upgrade keeps the releases after its start', () => {
  const s = store();
  // A fresh install records its own version as first_version (src/db/mod.rs migrate_first_version).
  for (const id of m.NEW_IDS) assert.equal(m.afterInstall(id, '0.12.20'), false, `${id}: older than the install`);
  assert.equal(m.newOwner(s, NOW, '0.12.20'), null, 'a fresh install draws no sticker');
  // Same version as the install counts as "shipped with".
  assert.equal(m.afterInstall('dev-map', '0.10.9'), false);
  assert.equal(m.afterInstall('dev-map', '0.10.3'), true, 'installed at 0.10.3: 0.10.9 came later');
  assert.equal(m.afterInstall('pocket-apps', '0.10.3'), false);
  assert.equal(m.newOwner(s, NOW, '0.10.3'), 'dev-map');
  // An upgrade that never recorded its start reads 0.0.0: everything after it counts, the 14 days still apply.
  assert.equal(m.newOwner(s, NOW, '0.0.0'), 'dev-map');
  // Still loading the space: nothing draws, so a fresh install never flashes one.
  assert.equal(m.newOwner(s, NOW, null), null);
});

test('only navigation items draw: the Pocket apps row and the Map tab', () => {
  assert.deepEqual([...m.NEW_ON_NAV].sort(), ['dev-map', 'pocket-apps']);
  const s = store();
  m.markNewSeen('dev-map', s);
  m.markNewSeen('pocket-apps', s);
  // frameworks (a settings heading) and new-pocket-app (a menu row) are in their 14 days and unused, yet never draw.
  assert.equal(m.isNewThing('frameworks', s, NOW), true, 'frameworks is still due by its dates');
  assert.equal(m.showsNew('frameworks', s, NOW, '0.0.0'), false);
  assert.equal(m.showsNew('new-pocket-app', s, NOW, '0.0.0'), false);
  assert.equal(m.newOwner(s, NOW, '0.0.0'), null);
});

test('at most one: the newest due sticker; once it is used the next one takes its place', () => {
  const s = store();
  assert.equal(m.showsNew('dev-map', s, NOW, '0.0.0'), true, '0.10.9 beats 0.10.3');
  assert.equal(m.showsNew('pocket-apps', s, NOW, '0.0.0'), false, 'waits its turn');
  m.markNewSeen('dev-map', s);
  assert.equal(m.showsNew('pocket-apps', s, NOW, '0.0.0'), true, 'next in line');
  m.markNewSeen('pocket-apps', s);
  assert.equal(m.newOwner(s, NOW, '0.0.0'), null);
});

test('rendered: two nav stickers on screen draw one; a fresh install draws none', () => {
  const { React, createRoot, flushSync, NewTag } = m;
  const h = React.createElement;
  localStorage.clear();
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  const tags = () => [...host.querySelectorAll('[data-new-tag]:not([data-leaving])')].map((e) => e.dataset.newTag);
  m.setFirstVersion('0.0.0');
  flushSync(() => root.render(h('nav', null, h('button', null, 'Pocket apps', h(NewTag, { id: 'pocket-apps' })), h('button', null, 'Map', h(NewTag, { id: 'dev-map' })), h('h3', null, 'Frameworks', h(NewTag, { id: 'frameworks' })))));
  assert.deepEqual(tags(), ['dev-map'], 'one sticker, the newest, on its tab');
  flushSync(() => m.markNewSeen('dev-map'));
  assert.deepEqual(tags(), ['pocket-apps'], 'used: the next takes over');
  flushSync(() => m.setFirstVersion('0.12.20'));
  assert.deepEqual(tags(), [], 'fresh install at 0.12.20: none');
  flushSync(() => m.setFirstVersion(null));
  assert.deepEqual(tags(), [], 'still loading: none');
  root.unmount();
  host.remove();
});

test('the app waits for first_version: main sets "unknown" at boot, WhatsNewHost passes the space\'s value before paint', () => {
  assert.match(src('main.tsx'), /setFirstVersion\(null\);/);
  const host = src('components/WhatsNewSheet.tsx');
  assert.match(host, /useLayoutEffect\(\(\) => \{\s*setFirstVersion\(firstVersion\);\s*return \(\) => setFirstVersion\(null\);\s*\}, \[firstVersion\]\);/);
  assert.match(src('App.tsx'), /<WhatsNewHost firstVersion=\{space\.first_version \?\? null\}/);
  assert.match(src('components/NewTag.tsx'), /\(\) => showsNew\(id\)/, 'every sticker asks the one rule');
});

test('starters and the composer\'s "@" sticker are gone', () => {
  assert.ok(!m.NEW_IDS.includes('starters') && !m.NEW_IDS.includes('mention'));
  const home = src('components/BotHome.tsx');
  assert.doesNotMatch(home, /NewTag|markNewSeen/, 'For example / Try asking is empty-state copy, not a feature');
  assert.match(home, /onClick=\{\(\) => onPick\(prompt\)\}/);
  assert.doesNotMatch(src('components/ChatView.tsx'), /<NewTag\b|data-new-tag-room/);
});

test('Pip\'s phone line says where Pip is: the perch at the bottom right above the tabs; in a chat, the header "?"', () => {
  assert.equal(m.PIP_PHONE_LINE, 'Outside a chat I sit at the bottom right, above the tabs. In a chat, tap the ? at the top right.');
  const app = src('App.tsx');
  assert.doesNotMatch(app, /above Space/);
  assert.match(app, /guideLiveLine=\{isPhone \? \(pipPad \? PIP_PHONE_LINE : null\)/);
  // The perch only shows with the phone tab bar, just above it on the right; in a chat the header carries the "?".
  assert.match(app, /\{\(showPhoneList \|\| needsSetup\) && pipHome\('perch'\)\}\s*\{\(showPhoneList \|\| needsSetup\) && \(\s*<PhoneTabBar/);
  assert.match(src('components/PipHome.tsx'), /fixed right-\[14px\] z-30 bottom-\[calc\(58px\+env\(safe-area-inset-bottom\)\)\]/);
  assert.match(app, /helpButton=\{isPhone \? <GuideHelpButton guide=\{guide\} phone \/> : undefined\}/);
});
