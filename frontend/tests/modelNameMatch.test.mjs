// settings-model-name-match (Oleks, Dec 15: "Claude is selected, but it displays grok"): one name for a model in the
// bot's Settings, the Model chip, the status bar at rest and running, and the drawer's "Ran on".
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };
globalThis.window ??= { addEventListener: () => {}, removeEventListener: () => {} };

// One bundle, so Settings, the chip and the bar share one per-space store, as in the app.
const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModelPicker } from './src/components/ModelPicker';
  import { StatusBar } from './src/components/StatusBar';
  export * from './src/modelPick';
  export { rowsFromCatalog } from './src/modelCatalog';
  export { turnRunsOn, turnStarted, turnEnded } from './src/kwantActivity';
  export { resetUsage, noteRunsOnUsage, noteTurnStartedUsage } from './src/statusBar';
  export const picker = (p) => renderToStaticMarkup(React.createElement(ModelPicker, { onChange: () => {}, profiles: [], ...p }));
  export const bar = (p) => renderToStaticMarkup(React.createElement(StatusBar, { contextId: 'c1', turn: null, action: null, steps: null, profiles: [], ...p }));
`);
const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), 'utf8');

const ENGINES = [
  { id: 'claude', name: 'Claude Code CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }, { id: 'haiku', label: 'Claude Haiku (latest)', default: false }] },
  { id: 'grok', name: 'Grok CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'grok-4.7-build-fast', label: 'grok-4.7-build-fast', default: true }] },
];
/** What GET /api/models/catalog says for those engines: the aliases resolved to today's versions, Grok unknown. */
const CATALOG = {
  checked_on: '2026-12-01',
  models: [
    { engine: 'claude', engine_kind: 'cli', ready: true, id: 'opus', label: 'Claude Opus (latest)', default: true, known: true, name: 'Claude Opus 5.5', provider: 'anthropic' },
    { engine: 'claude', engine_kind: 'cli', ready: true, id: 'haiku', label: 'Claude Haiku (latest)', default: false, known: true, name: 'Claude Haiku 5.5', provider: 'anthropic' },
    { engine: 'grok', engine_kind: 'cli', ready: true, id: 'grok-4.7-build-fast', label: 'grok-4.7-build-fast', default: true, known: false },
  ],
};
const fallback = () => m.engineRows(ENGINES, []);
const chipOf = (bot, space) => m.modelChipLabel(bot, m.catalogRowsOf(space), fallback());
/** The text of Settings' selected Model option. */
const settingsModel = (value, spaceId) => {
  const html = m.picker({ value, engines: ENGINES, spaceId });
  const sel = html.match(/<select[^>]*id="[^"]*-model"[^>]*>([\s\S]*?)<\/select>/)[1];
  return sel.match(/<option[^>]*selected=""[^>]*>([^<]*)<\/option>/)[1].replace(/&#x27;/g, "'").replace(/&amp;/g, '&');
};
/** The bar's model cell (the closed line is "Bot, Model, Action, …"). */
const barModel = (p) => {
  const words = m.bar(p).match(/<button[^>]*kw-sb-line[\s\S]*?<\/button>/)[0].replace(/<[^>]+>/g, '');
  return words.split(', ')[1];
};
const drawer = (p) => {
  const was = globalThis.localStorage;
  globalThis.localStorage = { getItem: () => '1', setItem: () => {}, removeItem: () => {} };
  try {
    return m.bar(p).replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ');
  } finally {
    globalThis.localStorage = was;
  }
};
const opusBot = { id: 'nm-opus', name: 'Backtester', preferred_model: 'claude/opus' };

test('name match: Settings shows the chip’s words for the chosen model, before the catalog is read', () => {
  const chip = chipOf(opusBot, 'nm-none');
  const text = settingsModel('claude/opus', 'nm-none');
  assert.ok(text.includes(chip), `Settings "${text}" contains the chip's "${chip}"`);
  assert.doesNotMatch(text, /\)\s*\(/, 'no "(latest) (default)" double brackets');
  assert.match(text, /default/i, 'still says which is the default');
});

test('name match: once the catalog is read, Settings and the chip both say "Claude Opus 5.5"', () => {
  m.setCatalogRows('nm-cat', m.rowsFromCatalog(CATALOG));
  assert.equal(chipOf(opusBot, 'nm-cat'), 'Claude Opus 5.5');
  const text = settingsModel('claude/opus', 'nm-cat');
  assert.ok(text.includes('Claude Opus 5.5'), `Settings says "${text}"`);
  assert.doesNotMatch(text, /\)\s*\(/);
  assert.match(text, /new version|latest/i, 'still clear that it follows new versions');
});

test('name match: the catalog is read once per space ahead of the picker, quietly when it fails', async () => {
  const was = globalThis.fetch;
  const calls = [];
  globalThis.fetch = async (url) => {
    calls.push(String(url));
    if (calls.length > 1 && String(url).includes('models/catalog') && globalThis.__nm404) return { ok: false, status: 404, json: async () => ({}) };
    return { ok: true, status: 200, json: async () => CATALOG };
  };
  try {
    assert.equal(typeof m.preloadCatalog, 'function', 'modelPick.ts reads the catalog ahead of the big picker');
    await m.preloadCatalog('nm-pre');
    await m.preloadCatalog('nm-pre');
    assert.deepEqual(calls, ['/api/models/catalog'], 'once per space');
    assert.equal(chipOf(opusBot, 'nm-pre'), 'Claude Opus 5.5', 'the chip has its final name before the picker opens');
    globalThis.__nm404 = true;
    await m.preloadCatalog('nm-old-server');
    assert.equal(m.catalogRowsOf('nm-old-server'), null, 'an older server: the engine names stay, nothing breaks');
    assert.match(chipOf(opusBot, 'nm-old-server'), /^Claude Opus/);
  } finally {
    globalThis.fetch = was;
    delete globalThis.__nm404;
  }
});

test('name match: the chat and Settings start the read; the big picker uses the same one', () => {
  assert.ok(/preloadCatalog\(/.test(src('components/ChatView.tsx')), 'the chat reads it once idle');
  assert.ok(/preloadCatalog\(/.test(src('components/NewAgentModal.tsx')), 'Settings reads it when it opens');
  assert.ok(/catalogFor\(/.test(src('components/BigModelPicker.tsx')), 'the picker shares the read');
});

for (const space of ['nm-none2', 'nm-cat2']) {
  test(`name match: running and at rest name the same model the same way (${space === 'nm-cat2' ? 'with' : 'without'} the catalog)`, () => {
    if (space === 'nm-cat2') m.setCatalogRows(space, m.rowsFromCatalog(CATALOG));
    m.resetUsage();
    const haiku = { engine: 'claude', family: 'claude', model: 'haiku', model_label: 'Claude Haiku (latest)', picked_by: 'pinned' };
    // Pinned Haiku: the chip, the bar at rest and the bar running.
    const pinned = { id: `nm-h-${space}`, name: 'Fay', preferred_model: 'claude/haiku' };
    const chip = chipOf(pinned, space);
    assert.equal(barModel({ bot: pinned, engines: ENGINES, spaceId: space }), chip, 'at rest: the chip’s words');
    m.turnStarted(pinned.id, `t-${space}`);
    m.turnRunsOn(pinned.id, haiku);
    const running = barModel({ bot: pinned, engines: ENGINES, spaceId: space, turn: { turn_id: `t-${space}` }, action: 'thinking' });
    assert.equal(running, chip, `running says "${running}", at rest "${chip}"`);
    m.turnEnded(pinned.id, `t-${space}`);
    // Auto whose last reply ran on Haiku: "Auto · last reply: <same name>", from the model the engine reported.
    const saved = { ...haiku, reported_model: 'claude-haiku-5-5', reported_name: chip };
    const auto = { id: `nm-a-${space}`, name: 'Fay', preferred_model: 'auto', last_ran_on: saved };
    assert.equal(barModel({ bot: auto, engines: ENGINES, spaceId: space }), `Auto · last reply: ${chip}`);
    // Set to Opus, last reply on Haiku: the drawer's "Ran on" uses the same name.
    const moved = { id: `nm-m-${space}`, name: 'Fay', preferred_model: 'claude/opus', last_ran_on: saved };
    assert.match(drawer({ bot: moved, engines: ENGINES, spaceId: space }), new RegExp(`Ran on ${chip.replace(/[.()]/g, '\\$&')}\\.`));
  });
}

test('name match: at rest, a last reply names the version that wrote it, never the one its alias means now', () => {
  const now = { ...CATALOG, models: CATALOG.models.map((x) => (x.id === 'opus' ? { ...x, name: 'Claude Opus 5.6' } : x)) };
  m.setCatalogRows('nm-moved', m.rowsFromCatalog(now));
  m.resetUsage();
  const opus = { engine: 'claude', family: 'claude', model: 'opus', model_label: 'Claude Opus (latest)', picked_by: 'laya' };
  const rest = (id, last_ran_on) => barModel({ bot: { id, name: 'Fay', preferred_model: 'auto', last_ran_on }, engines: ENGINES, spaceId: 'nm-moved' });
  assert.equal(rest('nm-v1', { ...opus, reported_model: 'claude-opus-5-5', reported_name: 'Claude Opus 5.5' }), 'Auto · last reply: Claude Opus 5.5');
  assert.equal(rest('nm-v2', { ...opus, reported_model: 'claude-opus-9' }), 'Auto · last reply: Claude · claude-opus-9', 'a model without a name: its id');
  assert.equal(rest('nm-v3', opus), 'Auto · last reply: Claude Opus', 'an old reply: no version');
  // This window saw the turn start (it knew only the pick); the saved reply knows more.
  m.noteTurnStartedUsage({ kwant_id: 'nm-v4', turn_id: 't4', context_id: 'c1' });
  m.noteRunsOnUsage({ kwant_id: 'nm-v4', turn_id: 't4', context_id: 'c1', ...opus });
  assert.equal(rest('nm-v4', null), 'Auto · last reply: Claude Opus 5.6', 'just now: what the alias means now');
  assert.equal(rest('nm-v4', { ...opus, reported_model: 'claude-opus-5-5', reported_name: 'Claude Opus 5.5' }), 'Auto · last reply: Claude Opus 5.5');
  m.resetUsage();
});

test('name match: moving Claude into or out of the VM reads the open space\'s names again', async () => {
  const was = globalThis.fetch;
  let name = 'Claude Opus 5.6';
  let calls = 0;
  globalThis.fetch = async () => (calls++, { ok: true, status: 200, json: async () => ({ ...CATALOG, models: CATALOG.models.map((x) => (x.id === 'opus' ? { ...x, name } : x)) }) });
  try {
    await m.preloadCatalog('nm-left');
    await m.preloadCatalog('nm-open');
    assert.equal(chipOf(opusBot, 'nm-open'), 'Claude Opus 5.6');
    name = 'Claude Opus 5.5';
    m.rereadCatalog();
    assert.equal(chipOf(opusBot, 'nm-open'), 'Claude Opus 5.6', 'the old name stays until the new one is read');
    await m.preloadCatalog('nm-open');
    assert.equal(calls, 3, 'one read for the open space, shared');
    assert.equal(chipOf(opusBot, 'nm-open'), 'Claude Opus 5.5');
    await m.preloadCatalog('nm-left');
    assert.equal(calls, 4, 'another space is read again when it is next opened');
  } finally {
    globalThis.fetch = was;
  }
  const sw = src('components/ComputerModeSwitch.tsx');
  assert.match(sw, /saveComputerMode\(mode\)\.then\(\(r\) => \{\s*if \(r\.ok\) \{\s*rereadCatalog\(\)/);
  assert.match(sw, /saveIsolateClaude\(on\)[\s\S]*?if \(r\.ok\) \{\s*rereadCatalog\(\)/);
});

test('name match: a model without a name keeps its AI in front ("Ran on Grok · grok-4.7-build-fast.", Mira n1)', () => {
  m.setCatalogRows('nm-grok', m.rowsFromCatalog(CATALOG));
  const ranGrok = { engine: 'grok', family: 'grok', model: 'grok-4.7-build-fast', model_label: 'grok-4.7-build-fast', picked_by: 'pinned' };
  for (const space of ['nm-grok', 'nm-none3']) {
    const bot = { id: `nm-g-${space}`, name: 'Backtester', preferred_model: 'claude/opus', last_ran_on: ranGrok };
    assert.match(drawer({ bot, engines: ENGINES, spaceId: space }), /Ran on Grok · grok-4\.7-build-fast\./);
    const grokBot = { ...bot, id: `nm-gg-${space}`, preferred_model: 'grok/grok-4.7-build-fast' };
    assert.equal(chipOf(grokBot, space), 'Grok · grok-4.7-build-fast');
    assert.equal(barModel({ bot: grokBot, engines: ENGINES, spaceId: space }), 'Grok · grok-4.7-build-fast');
  }
});
