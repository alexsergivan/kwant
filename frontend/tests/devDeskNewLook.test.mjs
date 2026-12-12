// new-look-devdesk (E, Dev desk on Lantern cards, Iris): the tab row is the kit's segmented control with plain
// counts, the Building card that waits on you is outlined in warn with exactly one primary button, and nothing in
// the Building tab is holo (the Dev desk's one holo is "Tested" on a merged What landed card: devCards.test.mjs).
// The look budget ratchet is lookBudget.test.mjs; this slice only lowers or keeps its counts.
process.env.TZ = 'UTC';

import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/sp1/dev', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'CustomEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * as fx from './src/dev/buildingFixtures';
  export * as b from './src/dev/building';
  export { BuildingPanel, pullUrl } from './src/components/dev/BuildingTab';
  export { DevDeskView, DevDeskRow, deskStore } from './src/components/DevDesk';
  export { worktreeStore } from './src/dev/worktrees';
  export { devStore, parseDevMode } from './src/devMode';
`);
const { React, createRoot, fx, b } = m;
const h = React.createElement;

// ---------------------------------------------------------------------------
// The server

let changesStatus = 200;
let changesBody = fx.ALL;
const asked = [];
g.fetch = g.window.fetch = async (url) => {
  const u = String(url);
  const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
  const team = u.match(/\/api\/teams\/([^/]+)\/changes$/);
  if (team) {
    asked.push(decodeURIComponent(team[1]));
    return changesStatus === 200 ? json(changesBody) : json({ error: 'x' }, changesStatus);
  }
  if (u.endsWith('/api/frameworks')) return json(fx.FRAMEWORKS);
  if (u.includes('/dev/worktrees')) return json({}, 404);
  if (u.includes('/dev/landed')) return json({ cards: [] });
  if (u.includes('/dev/reviews')) return json({ cards: [] });
  if (u.includes('/dev_mode')) return json({ on: true, repo: 'acme/web', branch: 'main' });
  return json({});
};

const settle = async (n = 30) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = [];
afterEach(() => {
  while (mounted.length) mounted.pop()();
  document.body.replaceChildren();
});
const render = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  mounted.push(() => root.unmount());
  return host;
};
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const text = (el) => el?.textContent.replace(/\s+/g, ' ').trim();
const parsed = (raw) => b.parseChanges(raw);
const data = (changes, extra = {}) => ({ changes, loading: false, error: null, missing: false, ...extra });
const panel = (changes, props = {}) =>
  render(h(m.BuildingPanel, { data: data(changes), teams: [fx.TEAM], frameworks: fx.FRAMEWORKS, phone: false, now: fx.NOW, onRetry() {}, onOpenApproval() {}, ...props }));

const desk = async (teams, extra = {}) => {
  m.deskStore._reset();
  m.worktreeStore._reset();
  b.buildingStore._reset();
  localStorage.setItem('kwnt.dev.intro.sp1', '1');
  m.devStore.set('sp1', m.parseDevMode({ on: true, repo: 'acme/web', branch: 'main', ...extra }));
  return render(h(m.DevDeskView, { spaceId: 'sp1', spaceName: 'Web', now: fx.NOW, teams }));
};

for (const phone of [false, true]) {
  test(`Building (${phone ? 'phone' : 'desktop'}): the waiting card is outlined in warn and has exactly one primary button`, async () => {
    const host = await panel(parsed(fx.ALL), { phone });
    const cards = [...host.querySelectorAll('[data-building-card]')];
    assert.ok(cards.length >= 3);
    const waiting = cards.filter((c) => c.dataset.state === 'waiting');
    assert.equal(waiting.length, 1, 'the fixture has one waiting change');
    for (const c of cards) {
      const primaries = c.querySelectorAll('.kw-button-primary');
      if (c.dataset.state === 'waiting') {
        assert.equal(primaries.length, 1, 'one primary on the waiting card');
        assert.ok(primaries[0].hasAttribute('data-building-open-approval'), 'and it is Open the approval');
        assert.ok(c.classList.contains('!border-warn'), 'outlined in the warn token');
        const footer = c.querySelector('[data-building-footer="waiting"]');
        assert.ok(footer.classList.contains('bg-warn-soft'), 'the waiting band uses the warn-soft token');
        assert.match(text(footer), /^Waiting for you · /);
      } else {
        assert.equal(primaries.length, 0, `${c.dataset.state}: no primary`);
        assert.ok(!c.classList.contains('!border-warn'), `${c.dataset.state}: not outlined`);
      }
      // Status tokens only (the pixel avatars' own art colours are content, not UI colour).
      const classes = [c, ...c.querySelectorAll('[class]')].map((e) => e.getAttribute('class')).join(' ');
      assert.doesNotMatch(classes, /amber|yellow-|orange-|\[#[0-9a-f]+\]/i, 'status tokens only');
    }
  });
}

test('Building: nothing is holo; a passed review step is a plain ok "Tested" chip', async () => {
  const host = await panel(parsed(fx.ALL));
  assert.equal(host.querySelectorAll('[data-sticker="holo"], .kw-sticker-holo, [data-holo]').length, 0);
  const tested = host.querySelector('[data-building-tested]');
  if (tested) {
    assert.ok(tested.classList.contains('kw-chip') && tested.classList.contains('kw-chip-ok'));
    assert.equal(text(tested), 'Tested');
  }
});

test('the tab row is a segmented control in sentence case with plain counts', async () => {
  changesBody = fx.ALL;
  const host = await desk([fx.TEAM]);
  const list = host.querySelector('[role="tablist"]');
  assert.ok(list.classList.contains('kw-dv-tabs'));
  assert.equal(list.getAttribute('aria-label'), 'Dev desk');
  const tabs = [...list.querySelectorAll('[role="tab"]')];
  // Map is main's tab (#1632), shown while dev mode is on and the server has the map route.
  assert.deepEqual(tabs.map((t) => t.dataset.devTab), ['landed', 'reviews', 'building', 'map']);
  for (const t of tabs) {
    const label = t.childNodes[0].textContent;
    assert.match(label, /^[A-Z][a-z ]+$/, `${label}: sentence case`);
    assert.doesNotMatch(t.className, /uppercase|tracking-/);
  }
  assert.equal(tabs.filter((t) => t.getAttribute('aria-selected') === 'true').length, 1, 'one selected');
  // Counts are plain numbers after the label: no count when zero, the Building count in the warn tone while one waits.
  assert.equal(tabs[0].querySelector('.kw-dv-tab-count'), null, 'nothing unseen: no count');
  assert.equal(tabs[1].querySelector('.kw-dv-tab-count'), null, 'no open reviews: no count');
  const count = tabs[2].querySelector('.kw-dv-tab-count');
  assert.equal(count.childNodes[0].textContent, '2', 'two open changes');
  assert.equal(count.dataset.tone, 'needs');
  assert.equal(text(count.querySelector('.sr-only')), 'building, 1 needs you');
  // Arrow keys still move between tabs.
  tabs[0].focus();
  tabs[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
  await settle();
  assert.equal(tabs[tabs.length - 1].getAttribute('aria-selected'), 'true');
});

test('Mira S1: at 390 the selected tab scrolls fully into the row after End, sideways only', async () => {
  changesBody = fx.ALL;
  const host = await desk([fx.TEAM]);
  const list = host.querySelector('[role="tablist"]');
  const tabs = [...list.querySelectorAll('[role="tab"]')];
  // jsdom has no layout: lay the row out as measured in the rig at 390 (a 358 px track starting at x 16,
  // tabs 96, 71, 70, 88 px wide), wider than the track so the last tab is partly off-screen.
  const widths = [96, 71, 70, 88];
  let scrollLeft = 0;
  Object.defineProperty(list, 'scrollLeft', { configurable: true, get: () => scrollLeft, set: (v) => (scrollLeft = v) });
  list.getBoundingClientRect = () => ({ left: 16, right: 16 + 358, top: 0, bottom: 44, width: 358, height: 44 });
  let x = 16;
  tabs.forEach((t, i) => {
    const left = x + 40 * i; // gaps plus a wider Map so the row overflows by more than one tab's worth
    x += widths[i];
    t.getBoundingClientRect = () => ({ left: left - scrollLeft, right: left + widths[i] - scrollLeft, top: 0, bottom: 44, width: widths[i], height: 44 });
  });
  const last = tabs[tabs.length - 1];
  assert.ok(last.getBoundingClientRect().right > 374, 'the last tab starts partly off-screen');
  const pageY = window.scrollY;
  tabs[0].focus();
  tabs[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
  await settle();
  assert.equal(last.getAttribute('aria-selected'), 'true');
  assert.ok(scrollLeft > 0, 'the row scrolled');
  assert.ok(last.getBoundingClientRect().right <= list.getBoundingClientRect().right, 'the selected tab is fully in view');
  assert.equal(window.scrollY, pageY, 'the page did not move');
  // Home brings the first tab back from the left edge.
  last.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
  await settle();
  assert.ok(tabs[0].getBoundingClientRect().left >= list.getBoundingClientRect().left, 'the first tab is fully in view again');
});

test('the header is one quiet line and Refresh is an A2 quiet button', async () => {
  const old = await desk([fx.TEAM]);
  assert.equal(old.querySelectorAll('[data-dev-desk-sub][data-dev-desk-line]').length, 1, 'an older server: one Watching line in the header');
  mounted.pop()();
  const host = await desk([fx.TEAM], { status: 'watching' });
  const refresh = host.querySelector('[data-dev-refresh]');
  assert.ok(refresh.classList.contains('kw-button') && refresh.classList.contains('kw-button-quiet'));
  // M1a (Mira, #1638): a server with a status line gets no header subtitle; the status line is the one line.
  assert.equal(host.querySelectorAll('[data-dev-desk-sub]').length, 0, 'no [data-dev-desk-sub] when dev.status is set');
  assert.equal(host.querySelectorAll('[data-dv-status-text]').length, 1);
});

test('M1b: on a phone the status row stays one line unless an action shows', async () => {
  const { readFile } = await import('node:fs/promises');
  const css = await readFile(new URL('../src/styles/devStatus.css', import.meta.url), 'utf8');
  const phone = css.slice(css.indexOf('@media (max-width: 639px)'), css.indexOf('}\n', css.indexOf('[data-dv-repo-forge=')) + 1);
  assert.match(phone, /\.kw-dv-statusline \.txt \{ flex-wrap: nowrap; min-width: 0; \}/);
  assert.match(phone, /\.dv-led \+ span \{ overflow: hidden; text-overflow: ellipsis; white-space: nowrap; \}/);
  assert.match(phone, /:not\(:has\(\.act\)\) \.checked \{ flex: none; white-space: nowrap; margin-left: auto; \}/);
  assert.match(phone, /\[data-dv-repo-forge='line'\] \{ display: none; \}/);
});

test('Rigel B2: phone tabs use 6 px sides and a 4 px label gap so four tabs fit a 358 px track', async () => {
  const { readFile } = await import('node:fs/promises');
  const css = await readFile(new URL('../src/styles/devStatus.css', import.meta.url), 'utf8');
  assert.match(css, /@media \(max-width: 639px\) \{ \.kw-dv-tab \{ min-height: 44px; padding: 0 6px; gap: 4px; \} \}/);
});

test('Rigel B1: a failed action never reads as a failed load, and only a failed load offers Try again', async () => {
  const { readFile } = await import('node:fs/promises');
  const src = await readFile(new URL('../src/components/DevDesk.tsx', import.meta.url), 'utf8');
  // errors-once IR-05 (#1838) replaced main's chip card with two plain messages in one block.
  const block = src.slice(src.indexOf('data-dev-desk-problem'), src.indexOf('data-dev-desk-problem') + 1200);
  const load = block.slice(0, block.indexOf('{actionError && <PlainMessage'));
  const action = block.slice(block.indexOf('{actionError && <PlainMessage'), block.indexOf('problem="devdesk-action"') + 30);
  assert.match(load, /\{desk\.error && \(/, 'the load message shows only for a failed load');
  assert.match(load, /retry=\{\{ label: 'Try again'/, 'Try again belongs to the load message');
  assert.match(action, /plainError\(actionError\.err, \{ what: actionError\.what \}\)/, 'a failed action gets its own message');
  assert.doesNotMatch(action, /retry=/, 'a failed action offers no Try again');
  assert.doesNotMatch(block.slice(0, block.indexOf('</div>')), /Can’t load/, 'no "Can’t load" label for an action');
});
