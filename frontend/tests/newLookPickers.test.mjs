// new-look-pickers F (autonomy/new-look-pickers/brief.md): the big model picker (catalog facts only, blank when
// missing, D9/D13/M3) and the Skills sheet (categories, Favourites in kwant.skillFavs, "/" search, usable while busy).
import assert from 'node:assert/strict';
import test, { after, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
let routes = {};
g.fetch = dom.window.fetch = async (url) => {
  const u = String(url).replace(/^https?:\/\/[^/]+/, '');
  const hit = Object.keys(routes).find((p) => u.startsWith(p));
  if (!hit) return new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
  const r = routes[hit];
  return r === 404 ? new Response('not found', { status: 404 }) : new Response(JSON.stringify(r), { status: 200, headers: { 'Content-Type': 'application/json' } });
};
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.WebSocket = g.window.WebSocket = class { static OPEN = 1; constructor() { this.readyState = 0; } send() {} close() {} };

const m = await loadBundled(`
  export * as cat from './src/modelCatalog';
  export * as sk from './src/components/SkillsSheet';
  export { BigModelPicker } from './src/components/BigModelPicker';
  export { ChatView } from './src/components/ChatView';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
beforeEach(() => { for (const d of [...mounted]) d(); localStorage.clear(); routes = {}; });
const tick = () => new Promise((r) => setTimeout(r, 0));
const act = async (fn) => { m.flushSync(fn); await tick(); await tick(); };
// The picker and Skills sheet are a lazy chunk (ui-perf), so under a busy full run
// they can take more than a tick to appear: wait for the element, up to ~2 s.
const waitFor = async (sel) => {
  for (let i = 0; i < 200; i++) {
    const el = document.querySelector(sel);
    if (el) return el;
    await act(() => {});
    await new Promise((r) => setTimeout(r, 10));
  }
  return null;
};
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const click = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));

const opus = {
  engine: 'claude', engine_kind: 'cli', ready: true, id: 'opus', label: 'Claude Opus (latest)', default: true, known: true, provider: 'anthropic', name: 'Claude Opus 5.5',
  where: 'cloud', context_window: 1000000, max_output: 128000, price_in: 4, price_out: 20, basis: 'list',
  abilities: { vision: true, tools: true, reasoning: true, web: true }, sources: ['https://platform.claude.com/docs/en/about-claude/pricing.md'], checked_on: '2026-12-03', speed_tps: 61.5,
};
const opusApi = { ...opus, engine: 'anthropic_api', engine_kind: 'api', speed_tps: 61.5 };
const haiku = { ...opus, id: 'haiku', label: 'Haiku', name: 'Claude Haiku 5.5', default: false, speed_tps: null, context_window: 200000, price_in: 1, price_out: 5, abilities: { vision: true, tools: true, reasoning: false, web: null } };
const lm = {
  engine: 'custom_api', engine_kind: 'api', ready: true, account_id: 'p_lm', account: 'LM Studio', id: 'shop-tuned-7b', label: 'shop-tuned-7b', default: true, known: false,
  provider: null, name: null, where: 'local', context_window: null, max_output: null, price_in: 0, price_out: 0, basis: 'local',
  abilities: { vision: null, tools: null, reasoning: null, web: null }, sources: [], checked_on: null, unknown_reason: 'local_model', speed_tps: null,
};
const catalog = { checked_on: '2026-12-03', models: [opus, opusApi, haiku, lm] };

// ---- the rows ----

test('catalog rows: one per family and model (the first engine wins), Custom API kept per account, unknown facts stay null', () => {
  const rows = m.cat.rowsFromCatalog(catalog);
  assert.deepEqual(rows.map((r) => r.key), ['claude:opus', 'claude:haiku', 'custom:p_lm:shop-tuned-7b']);
  assert.equal(rows[0].value, 'claude/opus');
  assert.equal(rows[0].group, 'Anthropic');
  assert.equal(rows[0].viaCli, true, 'the CLI is first, so the detail says API price');
  const local = rows[2];
  assert.equal(local.group, m.cat.LOCAL_GROUP);
  assert.equal(local.accountId, 'p_lm');
  assert.equal(local.line, 'LM Studio · no catalog data');
  assert.equal(local.context, null);
  assert.equal(local.speed, null);
});

test('cells: a null is a blank, never a number; speed under 5 runs (null) is blank; local is Free', () => {
  const [o, hk, local] = m.cat.rowsFromCatalog(catalog);
  assert.equal(m.cat.priceCell(o), '$4 / $20');
  assert.equal(m.cat.tokensShort(o.context), '1M');
  assert.equal(m.cat.speedCell(o.speed), '62 tok/s');
  assert.equal(m.cat.speedDetail(o.speed), '62 tok/s on this server');
  assert.equal(m.cat.speedCell(hk.speed), '');
  assert.equal(m.cat.priceCell(local), 'Free');
  assert.equal(m.cat.tokensShort(local.context), '');
  assert.equal(m.cat.priceCell({ priceIn: null, priceOut: null, basis: null, where: 'cloud' }), '');
  assert.equal(m.cat.priceCell({ priceIn: 0.25, priceOut: 2, basis: 'list', where: 'cloud' }), '$0.25 / $2');
  assert.equal(m.cat.contextPages(1000000), 'about 2,500 pages');
});

test('fallback rows (no catalog): what /api/engines offers, every fact blank', () => {
  const engines = [{ id: 'claude', name: 'Claude Code', kind: 'cli', status: 'ready', detail: null, version: null, checked_at: null, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }] }];
  const rows = m.cat.rowsFromEngines(engines, [{ id: 'p_lm', name: 'LM Studio', models: [{ id: 'qwen', label: 'qwen', default: true }] }]);
  assert.deepEqual(rows.map((r) => r.value), ['claude/opus', 'custom:qwen']);
  for (const r of rows) {
    assert.equal(m.cat.priceCell(r), '');
    assert.equal(m.cat.speedCell(r.speed), '');
    assert.equal(r.context, null);
  }
  assert.equal(rows[1].accountId, 'p_lm');
});

test('loadCatalog: 404, a network error or a wrong shape mean no catalog', async () => {
  routes = { '/api/models/catalog': 404 };
  assert.equal(await m.cat.loadCatalog(), null);
  routes = { '/api/models/catalog': { nope: 1 } };
  assert.equal(await m.cat.loadCatalog(), null);
  assert.equal(await m.cat.loadCatalog(async () => { throw new Error('offline'); }), null);
  routes = { '/api/models/catalog': catalog };
  assert.equal((await m.cat.loadCatalog()).models.length, 4);
});

test('filters: Local, and an ability chip keeps only a known yes', () => {
  const rows = m.cat.rowsFromCatalog(catalog);
  assert.deepEqual(m.cat.filterRows(rows, '', { ...m.cat.NO_FILTERS, where: 'local' }).map((r) => r.modelId), ['shop-tuned-7b']);
  assert.deepEqual(m.cat.filterRows(rows, '', { ...m.cat.NO_FILTERS, reasoning: true }).map((r) => r.modelId), ['opus']);
  assert.deepEqual(m.cat.filterRows(rows, 'studio', m.cat.NO_FILTERS).map((r) => r.modelId), ['shop-tuned-7b']);
  assert.deepEqual(m.cat.groupRows(rows).map((g) => g.name), ['Anthropic', 'On this machine']);
});

// ---- the picker ----

const pickerProps = (over = {}) => ({ open: true, botName: 'Fay', value: 'claude/opus', profileId: null, rows: m.cat.rowsFromCatalog(catalog), hasCatalog: true, phone: false, onPick: noop, onClose: noop, ...over });

test('picker: Auto on top, groups, the picked row, Close is labelled, no "sample" wording', async () => {
  const { done } = await mount(h(m.BigModelPicker, pickerProps()));
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  assert.ok(dlg);
  assert.equal(dlg.getAttribute('role'), 'dialog');
  const radios = [...dlg.querySelectorAll('[aria-label="Models"] [role="radio"]')];
  assert.match(radios[0].textContent, /Auto/);
  assert.equal(dlg.querySelector('[data-model-row="claude:opus"]').getAttribute('aria-checked'), 'true');
  assert.ok(dlg.querySelector('button[aria-label="Close"]'));
  assert.doesNotMatch(dlg.textContent, /sample/i);
  assert.match(dlg.textContent, /62 tok\/s on this server/);
  assert.match(dlg.querySelector('[data-model-row="custom:p_lm:shop-tuned-7b"]').textContent, /no catalog data/);
  done();
});

test('picker: choosing a row and Use calls onPick like ModelPicker (value, and the account for Custom API)', async () => {
  const picks = [];
  const { done } = await mount(h(m.BigModelPicker, pickerProps({ onPick: (v, a) => picks.push([v, a]) })));
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  const use = () => [...dlg.querySelectorAll('footer button')].find((b) => /^Us/.test(b.textContent));
  assert.equal(use().disabled, true, 'the current model: nothing to change');
  await act(() => click(dlg.querySelector('[data-model-row="custom:p_lm:shop-tuned-7b"]')));
  assert.equal(use().textContent, 'Use shop-tuned-7b');
  await act(() => click(use()));
  assert.deepEqual(picks, [['custom:shop-tuned-7b', 'p_lm']]);
  done();
});

test('picker: rows that arrive after opening still select the bot\'s model, until the person picks', async () => {
  const { root, done } = await mount(h(m.BigModelPicker, pickerProps({ rows: null })));
  await act(() => root.render(h(m.BigModelPicker, pickerProps())));
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  assert.equal(dlg.querySelector('[data-model-row="claude:opus"]').getAttribute('aria-checked'), 'true');
  await act(() => click(dlg.querySelector('[data-model-row="claude:haiku"]')));
  await act(() => root.render(h(m.BigModelPicker, pickerProps({ rows: [...m.cat.rowsFromCatalog(catalog)] }))));
  assert.equal(dlg.querySelector('[data-model-row="claude:haiku"]').getAttribute('aria-checked'), 'true');
  done();
});

test('picker without a catalog: blank columns, no ability chips, and it says why', async () => {
  const engines = [{ id: 'claude', name: 'Claude Code', kind: 'cli', status: 'ready', detail: null, version: null, checked_at: null, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }] }];
  const { done } = await mount(h(m.BigModelPicker, pickerProps({ rows: m.cat.rowsFromEngines(engines, []), hasCatalog: false })));
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  assert.doesNotMatch(dlg.textContent, /\$|tok\/s/);
  assert.equal(dlg.querySelector('[aria-pressed]'), null);
  assert.match(dlg.textContent, /no model facts yet/);
  done();
});

// ---- skills ----

const skill = (id, name, over = {}) => ({ id, kwant_id: 'k_fay', name, description: `${name} steps`, body: '', status: 'enabled', source: 'user', proposed_by: null, replaces_id: null, created_at: '', updated_at: '', reviewed_at: null, ...over });
const list = [skill('s1', 'reorder-report'), skill('s2', 'weekly-summary', { kwant_id: null }), skill('s3', 'old-one', { status: 'pending' }), skill('s4', 'tidy-copy', { source: 'shown' })];

test('skills: categories with counts, only approved skills, favourites kept in kwant.skillFavs', () => {
  const usable = m.sk.usableSkills(list);
  assert.deepEqual(usable.map((s) => s.name), ['reorder-report', 'tidy-copy', 'weekly-summary']);
  const favs = new Set(['s2']);
  m.sk.writeFavs(favs);
  assert.equal(localStorage.getItem('kwant.skillFavs'), '["s2"]');
  assert.deepEqual([...m.sk.readFavs()], ['s2']);
  localStorage.setItem('kwant.skillFavs', '{bad');
  assert.equal(m.sk.readFavs().size, 0);
  const cats = m.sk.skillCategories(usable, favs, 'Fay');
  assert.deepEqual(cats.map((c) => [c.id, c.count]), [['all', 3], ['favs', 1], ['own', 2], ['shared', 1], ['shown', 1]]);
});

const sheetProps = (over = {}) => ({ open: true, kwantId: 'k_fay', botName: 'Fay', busy: false, phone: false, onUse: noop, onManage: noop, onClose: noop, ...over });

test('sheet: lists skills, "/" focuses search, star saves a favourite, Use puts the ask in the message', async () => {
  routes = { '/api/skills': list };
  const used = [];
  const { host, done } = await mount(h(m.sk.SkillsSheet, sheetProps({ onUse: (t) => used.push(t) })));
  await act(() => {});
  assert.equal(host.querySelectorAll('[data-skill-row]').length, 3);
  document.body.focus();
  window.dispatchEvent(new window.KeyboardEvent('keydown', { key: '/', bubbles: true, cancelable: true }));
  assert.equal(document.activeElement, host.querySelector('input[type="search"]'));
  await act(() => click(host.querySelector('[data-skill-row="tidy-copy"] button[aria-pressed]')));
  assert.deepEqual(JSON.parse(localStorage.getItem('kwant.skillFavs')), ['s4']);
  assert.match(host.textContent, /Favourites\s*1/);
  await act(() => click(host.querySelector('[data-skill-row="weekly-summary"] button[aria-label^="Use"]')));
  assert.deepEqual(used, ['Use the weekly-summary skill: ']);
  done();
});

test('sheet while a reply runs: still usable, buttons say Use next, a working note explains', async () => {
  routes = { '/api/skills': list };
  const { host, done } = await mount(h(m.sk.SkillsSheet, sheetProps({ busy: true })));
  await act(() => {});
  const btn = host.querySelector('[data-skill-row="reorder-report"] button[aria-label^="Use next"]');
  assert.ok(btn);
  assert.equal(btn.disabled, false);
  assert.match(host.textContent, /You can still pick a skill/);
  done();
});

test('sheet on the phone: a modal sheet with a labelled Close', async () => {
  routes = { '/api/skills': [] };
  const { done } = await mount(h(m.sk.SkillsSheet, sheetProps({ phone: true })));
  await act(() => {});
  const dlg = document.querySelector('[data-name="skills-sheet"]');
  assert.equal(dlg.getAttribute('aria-modal'), 'true');
  assert.ok(dlg.querySelector('button[aria-label="Close"]'));
  assert.match(dlg.textContent, /Fay has no skills yet/);
  done();
});

test('sheet on the phone: the whole row uses the skill (one 44 px target), the star stays separate', async () => {
  routes = { '/api/skills': list };
  const used = [];
  const { done } = await mount(h(m.sk.SkillsSheet, sheetProps({ phone: true, onUse: (t) => used.push(t) })));
  await act(() => {});
  const dlg = document.querySelector('[data-name="skills-sheet"]');
  const rowBtn = dlg.querySelector('[data-skill-row="weekly-summary"] button[aria-label="Use: weekly-summary"]');
  assert.match(rowBtn.className, /min-h-\[44px\]/);
  assert.match(rowBtn.textContent, /weekly-summary/);
  assert.equal(dlg.querySelectorAll('[data-skill-row="weekly-summary"] .kw-button').length, 0);
  await act(() => click(rowBtn));
  assert.deepEqual(used, ['Use the weekly-summary skill: ']);
  done();
});

// ---- the chips in the composer ----

const fay = { id: 'k_fay', name: 'Fay', title: 'Buyer', avatar_sprite: 'fay', is_active: true, preferred_model: 'claude/opus' };
const engines = [{ id: 'claude', name: 'Claude Code', kind: 'cli', status: 'ready', detail: null, version: null, checked_at: null, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }] }];
const chatProps = (over = {}) =>
  new Proxy(
    { title: 'Fay', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [fay], teams: [], canRun: true, teamId: 'k-chat', spaceId: 'spc_a', home: { kind: 'bot', bot: fay }, engines, profiles: [], ...over },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );

test('composer: a bot chat shows Skills and Model chips; the Model chip opens the picker and saves through onSetBotModel', async () => {
  routes = { '/api/models/catalog': catalog };
  const saved = [];
  const { host, done } = await mount(h(m.ChatView, chatProps({ onSetBotModel: (id, v, a) => saved.push([id, v, a]) })));
  const modelChip = host.querySelector('[data-model-chip]');
  assert.ok(host.querySelector('[data-skills-chip]'));
  assert.ok(modelChip);
  assert.match(modelChip.textContent, /Claude Opus/);
  await act(() => click(modelChip));
  await waitFor('[data-model-row="claude:haiku"]');
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  assert.ok(dlg);
  await act(() => click(dlg.querySelector('[data-model-row="claude:haiku"]')));
  await act(() => click([...dlg.querySelectorAll('footer button')].find((b) => /^Use/.test(b.textContent))));
  assert.deepEqual(saved, [['k_fay', 'claude/haiku', undefined]]);
  done();
});

test('composer: the catalog route missing (404) still opens the picker, with blank columns', async () => {
  routes = { '/api/models/catalog': 404 };
  // The catalog is read once per space (settings-model-name-match), so a server without it is another space here.
  const { host, done } = await mount(h(m.ChatView, chatProps({ spaceId: 'spc_404', onSetBotModel: noop })));
  await act(() => click(host.querySelector('[data-model-chip]')));
  await waitFor('[data-model-row="claude:opus"]');
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  assert.ok(dlg.querySelector('[data-model-row="claude:opus"]'));
  assert.doesNotMatch(dlg.textContent, /\$\d/);
  done();
});

test('composer: no chips in a team chat without an @mention', async () => {
  const { host, done } = await mount(h(m.ChatView, chatProps({ home: { kind: 'team' }, onSetBotModel: noop })));
  assert.equal(host.querySelector('[data-model-chip]'), null);
  assert.equal(host.querySelector('[data-skills-chip]'), null);
  done();
});

test('App saves the pick with the fields PUT /api/kwants/:id requires, keeping the soul', async () => {
  const { readFileSync } = await import('node:fs');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const fn = app.slice(app.indexOf('const setBotModel'), app.indexOf('const handleCreateAgent'));
  for (const f of ['name: k.name', "persona_prompt: k.persona_prompt ?? ''", "soul: k.soul ?? ''", 'avatar_sprite: k.avatar_sprite', 'preferred_model: value'])
    assert.ok(fn.includes(f), f);
  assert.match(fn, /pushToast\("Couldn't change the model"/);
});

test('phone touch targets (Mira 1-4, 6, 7): 44 px filters in one scrolling row, h-11 footer, short footnote, a check on the pick, no New skill', async () => {
  const { done } = await mount(h(m.BigModelPicker, pickerProps({ phone: true })));
  const dlg = document.querySelector('[data-name="big-model-picker"]');
  const row = dlg.querySelector('[data-picker-filters]');
  assert.match(row.className, /flex-nowrap/);
  assert.match(row.className, /overflow-x-auto/);
  for (const b of row.querySelectorAll('[role="radio"], button[aria-pressed]')) assert.match(b.className, /kws-hit/);
  assert.match(dlg.textContent, /Per 1M tokens, in \/ out\. Blank means no data\./);
  assert.ok(dlg.querySelector('[data-model-row="claude:opus"] svg.lucide-check'));
  done();
  routes = { '/api/skills': list };
  const s = await mount(h(m.sk.SkillsSheet, sheetProps({ phone: true })));
  await act(() => {});
  const sheet = document.querySelector('[data-name="skills-sheet"]');
  const manage = [...sheet.querySelectorAll('button')].find((b) => /Manage skills/.test(b.textContent));
  assert.match(manage.className, /h-11/);
  assert.doesNotMatch(sheet.textContent, /New skill/);
  s.done();
});

test('D1: a pinned account is kept by a same-family pick, mistral and custom included, and dropped by another family', () => {
  const pin = m.cat.pinAfterPick;
  // Rigel's D1: a profile's engine is a family id, so mistral and custom must not fall through to "cleared".
  assert.equal(pin('mistral', 'mistral/mistral-large-latest'), undefined);
  assert.equal(pin('mistral', 'mistral-large-latest'), undefined);
  assert.equal(pin('custom', 'custom:llama-3.3-70b'), undefined);
  assert.equal(pin('custom', 'custom/llama-3.3-70b'), undefined);
  assert.equal(pin('claude', 'claude/sonnet'), undefined);
  assert.equal(pin('codex', 'codex/gpt-5.5'), undefined);
  assert.equal(pin('grok', 'grok/grok-5'), undefined);
  // Another family, or Ollama, drops the pin; Auto keeps it; no pin sends nothing; a Custom API row pins its account.
  assert.equal(pin('mistral', 'claude/sonnet'), null);
  assert.equal(pin('custom', 'mistral/mistral-large-latest'), null);
  assert.equal(pin('claude', 'local_ollama'), null);
  assert.equal(pin('mistral', 'auto'), undefined);
  assert.equal(pin(undefined, 'claude/sonnet'), undefined);
  assert.equal(pin('claude', 'custom:llama-3.3-70b', 'acct-1'), 'acct-1');
});

test('D1: App sends the pin from pinAfterPick, never a FAMILY_OF lookup of a profile engine', async () => {
  const { readFileSync } = await import('node:fs');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const fn = app.slice(app.indexOf('const setBotModel'), app.indexOf('const handleCreateAgent'));
  assert.match(fn, /pinAfterPick\(pinned\?\.engine, value, accountId\)/);
  assert.doesNotMatch(fn, /FAMILY_OF/);
});

test('Mira 8: the phone Skills category row keeps the chips 44 px (no vertical clip of kws-hit)', async () => {
  routes = { '/api/skills': [] };
  const s = await mount(h(m.sk.SkillsSheet, sheetProps({ phone: true })));
  await act(() => {});
  const row = document.querySelector('[data-name="skills-sheet"] [role="radiogroup"][aria-label="Categories"]');
  assert.ok(row);
  for (const c of ['overflow-x-auto', 'overflow-y-hidden', 'py-1.5']) assert.ok(row.classList.contains(c), c);
  assert.ok(!row.classList.contains('pb-1'));
  s.done();
});

test('ui-perf: the picker, the Skills sheet, the catalog and ModelPicker stay out of the first load', async () => {
  const { readFileSync } = await import('node:fs');
  const chat = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  for (const mod of ['./BigModelPicker', './SkillsSheet', '../modelCatalog', './ModelPicker', './composerPickers'])
    assert.doesNotMatch(chat, new RegExp(`^import [^;]*from '${mod.replace(/[./]/g, '\\$&')}'`, 'm'), mod);
  assert.match(chat, /lazyPreload\('modelPicker', \(\) => loadPickers\(\)/);
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.doesNotMatch(app, /from '\.\/modelCatalog'/);
});

test('Mira 10: on phone the composer hints row wraps (Answers, Skills, Model, Steps) with a 16 px row gap; desktop stays one row', async () => {
  const orig = g.window.matchMedia;
  const phoneMM = (q) => ({ ...orig(q), matches: /max-width/.test(q) });
  try {
    g.window.matchMedia = g.matchMedia = phoneMM;
    const p = await mount(h(m.ChatView, chatProps({ onSetBotModel: noop })));
    const row = p.host.querySelector('[data-composer-hints]');
    assert.match(row.className, /flex-wrap/);
    assert.match(row.className, /gap-y-4/);
    p.done();
  } finally {
    g.window.matchMedia = g.matchMedia = orig;
  }
  const d = await mount(h(m.ChatView, chatProps({ onSetBotModel: noop })));
  const row = d.host.querySelector('[data-composer-hints]');
  assert.doesNotMatch(row.className, /flex-wrap|gap-y-4/);
  d.done();
});

// ---- skills-popover-escape-focus (Radar sweep 58, new-look-pickers qa D2) ----
// On desktop the Skills popover is a dialog like the model picker: focus moves in on open, Tab stays inside,
// Escape closes it and gives focus back to the Skills chip. Phone is unchanged (covered by "sheet on the phone").

const openSkillsFromChip = async () => {
  routes = { '/api/skills': list };
  const p = await mount(h(m.ChatView, chatProps({ onSetBotModel: noop })));
  const chip = p.host.querySelector('[data-skills-chip]');
  chip.focus();
  await act(() => click(chip));
  const sheet = await waitFor('[data-name="skills-sheet"] [data-skill-row="weekly-summary"]');
  assert.ok(sheet, 'the Skills popover opened with its skills');
  return { ...p, chip, sheet: document.querySelector('[data-name="skills-sheet"]') };
};
// A short name for what has focus: comparing DOM nodes with assert.equal makes a failure print the whole tree.
const where = () => { const a = document.activeElement; return a ? `${a.tagName.toLowerCase()}${a.getAttribute('aria-label') ? ` "${a.getAttribute('aria-label')}"` : ''}` : 'nothing'; };
const key = (k, over = {}) => document.activeElement.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...over }));

test('skills popover (desktop): Escape closes it and focus goes back to the Skills chip, not <body>', async () => {
  const { chip, sheet, done } = await openSkillsFromChip();
  assert.equal(sheet.getAttribute('aria-modal'), null, 'desktop keeps no aria-modal (brief: :249 unchanged)');
  assert.ok(sheet.contains(document.activeElement), 'focus is inside the popover after open');
  await act(() => key('Escape'));
  await act(() => {});
  assert.equal(document.querySelector('[data-name="skills-sheet"]'), null, 'Escape closed the popover');
  assert.ok(document.activeElement !== document.body, 'focus is not lost to <body>');
  assert.ok(document.activeElement === chip, `focus is back on the Skills chip, not ${where()}`);
  assert.equal(chip.getAttribute('aria-expanded'), 'false');
  done();
});

test('skills popover (desktop): Tab from the last control wraps inside, Shift+Tab from the first wraps back', async () => {
  // jsdom has no layout (offsetParent is always null): stub it so focusTargets sees the controls, as in dialogFocusHolds.
  const proto = window.HTMLElement.prototype;
  const real = Object.getOwnPropertyDescriptor(proto, 'offsetParent');
  Object.defineProperty(proto, 'offsetParent', { configurable: true, get() { return this.parentElement; } });
  try {
    const { sheet, done } = await openSkillsFromChip();
    const items = [...sheet.querySelectorAll('button:not(:disabled), input:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])')];
    assert.ok(items.length > 2);
    const first = items[0];
    const last = items[items.length - 1];
    last.focus();
    key('Tab');
    assert.ok(sheet.contains(document.activeElement), 'Tab from the last control stays in the popover');
    assert.ok(document.activeElement === first, `Tab from the last control goes to the first, not ${where()}`);
    key('Tab', { shiftKey: true });
    assert.ok(document.activeElement === last, `Shift+Tab from the first control goes to the last, not ${where()}`);
    done();
  } finally {
    Object.defineProperty(proto, 'offsetParent', real);
  }
});

test('skills popover (desktop): closed while focus is elsewhere (the message box), focus is not pulled back to the chip', async () => {
  const { host, chip, done } = await openSkillsFromChip();
  const box = host.querySelector('textarea');
  box.focus();
  assert.ok(document.activeElement === box);
  await act(() => click(chip));
  await act(() => {});
  assert.equal(document.querySelector('[data-name="skills-sheet"]'), null, 'the chip toggled the popover shut');
  assert.ok(document.activeElement === box, `focus stays where the person put it, not ${where()}`);
  done();
});
