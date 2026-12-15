// a11y-pass (UX polish #1818: #1817, plus the two #1803 leftovers). autonomy/a11y-pass/brief.md.
// Every test here fails on main (dce9b7612): the row buttons were 15px, the composer was a combobox
// named by its title, the team-row buttons fell back to the browser's ring, Turn on was a second
// primary on This space › General, and the Shine hint said "holo".
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = g.window.matchMedia || ((q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} }));
g.IS_REACT_ACT_ENVIRONMENT = false;

const off = { on: false, repo: null, branch: null, deploy_hint: null, backup_command: null, last_seen_sha: null, polled_at: null, poll_error: null, calls_today: null, calls_cap: null };
let devState = off;
g.fetch = g.window.fetch = async (url) => {
  const body = String(url).includes('/dev_mode') ? devState : [];
  return new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { Sidebar } from './src/components/Sidebar';
  export { devStore } from './src/devMode';
  export { DevModeSettings } from './src/components/DevModeSettings';
`);
const { React } = m;
const h = React.createElement;
const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8');
const noop = () => {};
const settle = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};

const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const kwants = [bot('k1', 'Ada'), bot('k2', 'Lin'), bot('k3', 'Loner')];
const team = { id: 't1', name: 'Ship', icon: '🚢', lead_kwant_id: 'k1', member_kwants: ['k1', 'k2'] };
const sidebarProps = (over = {}) => ({
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants, channels: [], teams: [team], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true,
  onEditKwant: noop, onUpdateTeamMembers: noop, onManageTeam: noop,
  ...over,
});
const parse = (html) => {
  const host = document.createElement('div');
  host.innerHTML = html;
  return host;
};
const cls = (el) => el.getAttribute('class').split(/\s+/);
const TABLET = '[@media(min-width:768px)_and_(pointer:coarse)]';

// ---------------------------------------------------------------------------
// #1817: the sidebar's row buttons

test('#1817: Edit and Remove on a desktop row are 24×24 (WCAG 2.5.8), the icon stays 11px', () => {
  const host = parse(m.renderToStaticMarkup(h(m.Sidebar, sidebarProps())));
  const edits = [...host.querySelectorAll('[data-bot-row-actions] button[aria-label^="Edit or delete"]')];
  const removes = [...host.querySelectorAll('[data-bot-row-actions] button[data-remove-member]')];
  assert.ok(edits.length >= 3, 'every bot row has Edit');
  assert.equal(removes.length, 1, 'Lin, the one member who is not the lead');
  for (const b of [...edits, ...removes]) {
    const c = cls(b);
    assert.ok(c.includes('w-6') && c.includes('h-6'), `24px box: ${b.getAttribute('aria-label')}`);
    assert.ok(!c.includes('p-0.5'), 'no 15px box');
    assert.equal(b.querySelector('svg').getAttribute('width'), '11', 'the icon keeps its size');
    assert.ok(c.includes('kw-focus'), 'the shared ring');
    assert.ok(!c.includes('transition-all'), 'the ring never animates in from the browser default');
  }
});

test('#1817: the status line makes room for the bigger buttons, two buttons need more than one', () => {
  const host = parse(m.renderToStaticMarkup(h(m.Sidebar, sidebarProps())));
  const room = (name) => {
    const row = [...host.querySelectorAll('[data-bot-name-line]')].find((x) => x.textContent.includes(name)).parentElement;
    return cls(row.querySelector('[data-bot-name-line] + p'));
  };
  assert.ok(room('Lin').includes('group-hover/fleet:pr-14'), 'Edit + Remove: 2×24 + gap + inset');
  assert.ok(room('Lin').includes('group-focus-within/fleet:pr-14'));
  assert.ok(room('Loner').includes('group-hover/fleet:pr-9'), 'Edit alone keeps the old room');
});

test('#1817: touch tablets (≥768px, coarse pointer) get the 44px ⋯ instead of hover-only buttons', () => {
  const host = parse(m.renderToStaticMarkup(h(m.Sidebar, sidebarProps())));
  const actions = [...host.querySelectorAll('[data-bot-row-actions]')];
  assert.ok(actions.length >= 3);
  for (const a of actions) assert.ok(cls(a).includes(`${TABLET}:hidden`), 'no hover-only buttons on a touch tablet');
  const mores = [...host.querySelectorAll('button[data-row-more]')];
  assert.equal(mores.length, actions.length, 'one ⋯ per row that has actions');
  for (const b of mores) {
    const c = cls(b);
    assert.ok(c.includes('hidden'), 'hidden with a mouse');
    assert.ok(c.includes(`${TABLET}:inline-flex`), 'shown on a touch tablet');
    assert.ok(c.includes('w-11') && c.includes('h-11'), '44×44, like the phone ⋯');
    assert.equal(b.getAttribute('aria-haspopup'), 'dialog');
    assert.match(b.getAttribute('aria-label'), /^More for /);
    assert.ok(b.hasAttribute('data-member-opener'), 'focus comes back to it when the sheet closes');
  }
  // Phones keep their own ⋯ (always shown) and no desktop actions.
  const phone = parse(m.renderToStaticMarkup(h(m.Sidebar, sidebarProps({ phone: true }))));
  assert.equal(phone.querySelectorAll('[data-bot-row-actions]').length, 0);
  for (const b of phone.querySelectorAll('button[data-row-more]')) assert.ok(!cls(b).includes('hidden'));
});

test('#1817: the touch-tablet ⋯ opens the bot sheet with Edit and Remove', async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.Sidebar, sidebarProps()));
  await settle();
  try {
  const lin = host.querySelector('button[data-row-more][aria-label="More for Lin"]');
  assert.ok(lin);
  lin.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  const sheet = document.querySelector('[role="dialog"]');
  assert.ok(sheet, 'the sheet opens');
  assert.match(sheet.textContent, /Edit or delete Lin/);
  assert.match(sheet.textContent, /Remove/);
  } finally {
    root.unmount();
    host.remove();
  }
});

test('#1817: closing the ⋯ sheet of a removable member puts focus back on that ⋯ (QA a11y-pass F1)', async () => {
  // A touch tablet: the hover pill is display:none (no boxes), the ⋯ is rendered. jsdom has no layout,
  // so the boxes are stubbed the way Chromium reports them.
  const proto = g.window.Element.prototype;
  const real = proto.getClientRects;
  proto.getClientRects = function () { return this.closest('[data-bot-row-actions]') ? [] : [{}]; };
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.Sidebar, sidebarProps()));
  await settle();
  try {
    const more = host.querySelector('button[data-row-more][aria-label="More for Lin"]');
    assert.ok(more, 'Lin is a removable member of @Ship');
    assert.equal(host.querySelectorAll('[data-member-opener="t1:k2"]').length, 2, 'the hidden ✕ and the ⋯ share the opener mark');
    more.focus();
    more.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await settle();
    assert.ok(document.querySelector('[role="dialog"]'), 'the sheet opens');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await settle();
    assert.equal(document.querySelector('[role="dialog"]'), null, 'the sheet closed');
    const at = document.activeElement;
    assert.ok(at === more, `focus is back on "More for Lin", not on the hidden ✕ or <body> (got ${at?.getAttribute?.('aria-label') ?? at?.tagName})`);
  } finally {
    proto.getClientRects = real;
    root.unmount();
    host.remove();
  }
});

test('#1817: Hide/Show members and Team settings use the shared focus ring', () => {
  const host = parse(m.renderToStaticMarkup(h(m.Sidebar, sidebarProps())));
  const toggle = host.querySelector('button[aria-label="Hide @Ship members"], button[aria-label="Show @Ship members"]');
  const gear = host.querySelector('button[aria-label="Team settings for @Ship"]');
  assert.ok(toggle && gear);
  assert.ok(cls(toggle).includes('kw-focus'));
  assert.ok(cls(gear).includes('kw-focus'));
});

test('#1817: Add member\'s Cancel is 24×24 with the shared ring', () => {
  const sidebar = src('components/Sidebar.tsx');
  const cancel = sidebar.match(/<button type="button" onClick=\{\(\) => setAddingTo\(null\)\}[^>]*>/)[0];
  assert.match(cancel, /\bw-6\b/);
  assert.match(cancel, /\bh-6\b/);
  assert.match(cancel, /\bkw-focus\b/);
  assert.doesNotMatch(cancel, /\bp-0\.5\b/);
});

// ---------------------------------------------------------------------------
// #1817: the composer

test('#1817: the composer is a named textbox, not a combobox (axe label-title-only, aria-allowed-role)', () => {
  const ta = src('components/ChatView.tsx').match(/<textarea\s+ref=\{textareaRef\}\s+data-composer[\s\S]*?\/>/)[0];
  assert.match(ta, /aria-label=\{removed \? `\$\{removed\.name\} was deleted` : `Message \$\{title\}`\}/, 'named like the form: "Message #general"; a deleted bot\'s says so');
  assert.doesNotMatch(ta, /role="combobox"/);
  assert.doesNotMatch(ta, /aria-expanded/, 'not allowed on a textbox');
  // ARIA 1.2: a textbox can still point at its popup's options.
  assert.match(ta, /aria-autocomplete="list"/);
  assert.match(ta, /aria-controls=\{/);
  assert.match(ta, /aria-activedescendant=\{/);
});

// ---------------------------------------------------------------------------
// #1803 leftovers

const mountDev = async (state) => {
  devState = state;
  m.devStore._reset();
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.DevModeSettings, { spaceId: 'spc_demo', spaceName: 'Demo' }));
  await settle();
  return { host, done: () => { root.unmount(); host.remove(); } };
};

test('#1803: while Dev mode is off, Turn on is a quiet button, so the page keeps one primary (the space Save)', async () => {
  const opened = [];
  try {
  for (const state of [off, { ...off, repos: [{ key: 'github.com/o/r', repo: 'o/r', host: 'github.com', team: 'Dev', team_id: 't1', from: 'repo', branch: 'main', status: 'not_connected', added_by: 'team', provider: 'github', forge: 'github' }] }]) {
    const v = await mountDev(state);
    opened.push(v);
    const on = v.host.querySelector('[data-dev-turn-on]');
    assert.ok(on, 'Turn on shows');
    assert.doesNotMatch(on.className, /bg-sky-600|bg-accent\b|kw-button-primary/, 'not primary');
    assert.match(on.className, /kw-focus/);
    assert.equal(on.getAttribute('type'), 'submit', 'Enter in the repo field still turns it on');
  }
  const v = await mountDev({ ...off, on: true, repo: 'o/r', branch: 'main' });
  opened.push(v);
  assert.match(v.host.querySelector('[data-dev-settings] button[type="submit"]').className, /bg-sky-600/, 'On: Save stays primary');
  } finally {
    for (const v of opened) v.done();
  }
});

test('#1803: the Shine hint says what it does without "holo"', () => {
  const shine = src('components/AppearanceSettings.tsx').match(/<Toggle id="kw-shine" label="Shine" hint="[^"]*"/)[0];
  assert.doesNotMatch(shine, /holo/i);
  assert.match(shine, /hint="[^"]+"/);
});
