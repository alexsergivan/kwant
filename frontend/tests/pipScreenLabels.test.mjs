// pip-smarter P3 (Ada's #1568 review): the Settings path Pip is told must be the words the person sees.
// It sent "Apps", "Docs", "Import" and "Bots" for "Apps & accounts", "Documents", "Import & export" and
// "Bots on their own". Every This space tab and All spaces page is rendered here and its nav button,
// page heading and scope tab are read back and compared with settingsScreen's path.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.fetch = g.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { SpaceSettings } from './src/components/SpaceSettings';
  export { SPACE_SETTINGS_TABS, APP_SETTINGS_PAGES, settingsScreen, viewSegment, parseView } from './src/nav';
  export { guideScreenBody } from './src/guide';
  export { lifeApi } from './src/life/settings';
`);
const noop = () => {};
const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
const props = (over) => ({
  space, spaces: [space], scope: 'space', onScope: noop, tab: 'general', onTab: noop, onClose: noop,
  onOpenPlugins: noop, pluginCounts: null, appSettings: () => null, onOpenArchived: noop, kwants: [], channels: [], teams: [],
  onSpaceSaved: noop, onArchived: noop, onNewBot: noop, onEditBot: noop, onOpenSkills: noop, onNewTeam: noop, onManageTeam: noop, onOpenTools: noop,
  ...over,
});
const render = (over) => {
  const host = document.createElement('div');
  host.innerHTML = m.renderToStaticMarkup(m.React.createElement(m.SpaceSettings, props(over)));
  return host;
};
const text = (el) => el?.textContent.replace(/\s+/g, ' ').trim();
const seen = (host) => ({
  scope: text(host.querySelector('[data-settings-scope][aria-selected="true"]')),
  nav: text(host.querySelector('nav [aria-current="page"]')),
  heading: text(host.querySelector('h3')),
});

test('every This space tab: Pip is told the scope and tab names shown on screen', () => {
  assert.equal(m.SPACE_SETTINGS_TABS.length, 9);
  for (const tab of m.SPACE_SETTINGS_TABS) {
    // Life only shows once S2 is live (kwant-life F3); with it on, its tab is labelled like the rest.
    m.lifeApi.ready = tab === 'life';
    const shown = seen(render({ scope: 'space', tab }));
    m.lifeApi.ready = false;
    const s = m.settingsScreen('space', tab, 'general');
    assert.equal(s.id, `settings/${tab}`);
    assert.deepEqual(s.path, ['Settings', shown.scope, shown.nav], tab);
    assert.equal(shown.heading, shown.nav, `${tab}: heading and tab agree`);
    assert.ok(shown.nav, `${tab} has a visible label`);
    // The server keeps it: within guideScreenBody's limits, nothing cut.
    assert.deepEqual(m.guideScreenBody(s), s, tab);
  }
});

test('every All spaces page: Pip is told the scope and page names shown on screen', () => {
  assert.equal(m.APP_SETTINGS_PAGES.length, 5);
  for (const page of m.APP_SETTINGS_PAGES) {
    const shown = seen(render({ scope: 'app', appPage: page }));
    const s = m.settingsScreen('app', 'general', page);
    assert.equal(s.id, page === 'general' ? 'settings/app' : `settings/app/${page}`);
    assert.deepEqual(s.path, ['Settings', shown.scope, shown.nav], page);
    assert.equal(shown.heading, shown.nav, `${page}: heading and page agree`);
    assert.deepEqual(m.guideScreenBody(s), s, page);
  }
});

test('the words Ada caught are the real ones now', () => {
  assert.deepEqual(m.settingsScreen('space', 'apps', 'general').path, ['Settings', 'This space', 'Apps & accounts']);
  assert.deepEqual(m.settingsScreen('space', 'docs', 'general').path, ['Settings', 'This space', 'Documents']);
  assert.deepEqual(m.settingsScreen('space', 'import', 'general').path, ['Settings', 'This space', 'Import & export']);
  assert.deepEqual(m.settingsScreen('app', 'general', 'bots').path, ['Settings', 'All spaces', 'Bots on their own']);
});

test('one source: App.tsx and SpaceSettings take the labels from nav.ts, no capitalised ids or second list', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /if \(spaceSettingsTab\) return settingsScreen\(settingsScope, spaceSettingsTab, appSettingsPage\);/);
  assert.doesNotMatch(app, /cap\(spaceSettingsTab\)|cap\(appSettingsPage\)/);
  const ss = readFileSync(new URL('../src/components/SpaceSettings.tsx', import.meta.url), 'utf8');
  for (const m2 of ss.matchAll(/\{ id: '(\w+)', label: ([^,]+),/g)) assert.match(m2[2], /^(SPACE_SETTINGS_TAB_LABELS|APP_SETTINGS_PAGE_LABELS|SETTINGS_SCOPE_LABELS)\./, `${m2[1]}: ${m2[2]}`);
});
