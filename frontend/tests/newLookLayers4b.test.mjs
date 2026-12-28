// new-look-layers 4b: Routines as a page (build-list row 4b). The sidebar's Pinned row, Settings › Routines and
// every "open Routines" link land on one page in the main sheet; the add row's Enter opens New routine with the
// words in Instructions (the sentence-to-draft call is PR 6c); no This space / All spaces tabs on the page.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
const app = read('src/App.tsx');
const nav = await loadBundled(`export * from './src/nav';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { RoutineForm, RoutinesPanel } from './src/components/RoutinesPanel';
  import { RoutinesPage } from './src/components/RoutinesPage';
  import { Sidebar } from './src/components/Sidebar';
  const r = (C) => (props) => renderToStaticMarkup(React.createElement(C, props));
  export const form = r(RoutineForm);
  export const panel = r(RoutinesPanel);
  export const page = r(RoutinesPage);
  export const sidebar = r(Sidebar);
`);
const noop = () => {};
const kwants = [{ id: 'k1', name: 'Ben', title: 'Researcher' }];

test('addresses: /routines is the page; settings/routines is an old address for it', () => {
  assert.deepEqual(nav.parseView('routines'), { view: { kind: 'routines' }, legacy: false });
  assert.equal(nav.viewSegment({ kind: 'routines' }), 'routines');
  const old = nav.parseView('settings/routines');
  assert.equal(old.legacy, true);
  assert.deepEqual(old.view, { kind: 'routines' });
});

test('App: Routines is a main page; every way in lands on it', () => {
  assert.match(app, /type MainPage = [^;]*'routines'/);
  assert.match(app, /page === 'routines' \? routinesPage/);
  // openSpaceSettings('routines') (cards, notifications, Show me, the sidebar and the phone Pinned tile) opens the page.
  assert.match(app, /if \(tab === 'routines'\) \{\s*showPageRef\.current\('routines'\);/);
  // Settings › Routines closes Settings and opens the same page.
  assert.match(app, /const changeSpaceSettingsTab = [\s\S]{0,200}if \(tab === 'routines'\) showPageRef\.current\('routines'\);/);
  assert.match(app, /routinesActive=\{page === 'routines' && !spaceSettingsTab\}/);
  // Pip still gets the Routines screen id its manual knows.
  assert.match(app, /page === 'routines'\) return \{ id: 'settings\/routines'/);
});

test('sidebar: the Routines row is raised and aria-current while its page is open', () => {
  const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
    created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
  const base = { space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop,
    onOpenSearch: noop, kwants: [], channels: [], teams: [], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop,
    onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenRoutines: noop };
  const btn = (h) => h.slice(h.lastIndexOf('<button', h.indexOf('data-routines-row')), h.indexOf('data-routines-row'));
  const off = btn(ui.sidebar(base));
  assert.doesNotMatch(off, /aria-current/);
  assert.doesNotMatch(off, /kw-raise-on/);
  const on = btn(ui.sidebar({ ...base, routinesActive: true }));
  assert.match(on, /aria-current="page"/);
  assert.match(on, /kw-raise-on/);
});

test('page: title, today\'s Routines content, the add row, and no This space / All spaces tabs', () => {
  const h = ui.page({ kwants, channels: [] });
  assert.match(h, /data-routines-page/);
  assert.match(h, /<h1[^>]*>Routines<\/h1>/);
  assert.match(h, /data-routine-add-row/);
  assert.match(h, /placeholder="Add a routine, like &quot;every Monday at 9 sum up the week&quot;, press Enter"/);
  assert.match(h, /Loading routines/);
  assert.doesNotMatch(h, /This space|All spaces/);
  assert.doesNotMatch(h, /role="tablist"/);
  // The phone gets Back to Pinned; the desktop shows the icon instead.
  const ph = ui.page({ kwants, channels: [], phone: true, onBack: noop });
  assert.match(ph, /aria-label="Back to Pinned"/);
  assert.match(ph, /placeholder="Add a routine"/, 'the phone\'s short add row: whole at every width');
  assert.match(ph, /class="group -mr-1\.5 flex min-h-11/, 'the Enter keycap is a 44 px target');
});

test('the add row is page-only and its Enter fills New routine\'s Instructions (no draft call in 4b)', () => {
  assert.doesNotMatch(ui.panel({ kwants, channels: [] }), /data-routine-add-row/, 'Edit bot › Routines has no add row');
  const f = ui.form({ kwants, channels: [], startInstructions: 'every Monday at 9 sum up the week', onCancel: noop, onSaved: noop });
  assert.match(f, />every Monday at 9 sum up the week<\/textarea>/);
  const src = read('src/components/RoutinesPanel.tsx');
  assert.match(src, /openNew\(addText\.trim\(\) \|\| undefined, 'add'\)/);
  assert.doesNotMatch(src, /routines\/draft/);
});

test('round 2: New routine never reuses old add-row words; the add row has a 2 px focus ring; focus goes back to where New routine opened', () => {
  const src = read('src/components/RoutinesPanel.tsx');
  // Rigel D1: both New routine buttons go through openNew(), which resets the seed; Save clears it too.
  assert.doesNotMatch(src, /setEditing\('new'\)\}/);
  assert.equal((src.match(/onClick=\{\(\) => openNew\(\)\}/g) || []).length, 2);
  assert.match(src, /const openNew = [\s\S]{0,300}setAddSeed\(text \? \{ text, n: Date\.now\(\) \} : null\);/);
  assert.match(src, /const saved = \(\) => \{[\s\S]{0,120}setAddSeed\(null\);/);
  // Mira fix 1: the ring shows only while the input has keyboard focus (layers.css:138).
  assert.match(src, /has-\[input:focus-visible\]:outline-2 has-\[input:focus-visible\]:outline-offset-1 has-\[input:focus-visible\]:outline-sky-500/);
  // Rigel N2: a form opened from the add row gives focus back to its input.
  assert.match(src, /newFrom\.current === 'add' \? '\[data-routine-add-row\] input'/);
});

test('restack after #1728: the Routines page hands the open space to RoutinesPanel, so History\'s move tip can show', () => {
  // Settings › Routines (SpaceSettings) is unreachable from 4b on, so the page is the only place the tip lives.
  const page = read('src/components/RoutinesPage.tsx');
  assert.match(page, /space\?: Space \| null;/);
  assert.match(page, /<RoutinesPanel [^>]*space=\{space\} \/>/);
  assert.match(app, /<RoutinesPage\s[\s\S]{0,200}space=\{space\}/);
  const panel = read('src/components/RoutinesPanel.tsx');
  assert.match(panel, /addRow = false, space \}\) =>/);
});
