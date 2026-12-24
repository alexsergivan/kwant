// H2 h2-hosted-ui (kwant Cloud slice H2, brief kwant-cloud/h2-hosted-ui/brief.md): on kwant Cloud (GET /api/hosted
// says hosted: true) the app shows no engine, sign-in or API key controls, the server-admin rows of §8.3 are not in
// the page (so "Find a setting" can't find them), Settings › All spaces › Usage is "kwant AI", a bot's Engine is a
// read-only "kwant AI · Automatic", and first run has no AI step. Hosted false (own kwant) stays as it was.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/settings/app', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLDetailsElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SubmitEvent', 'HTMLFormElement', 'CustomEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.Element.prototype.scrollIntoView = function () {};
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;

const SETTINGS = {
  anthropic_api_key: '', xai_api_key: '', openai_api_key: '', ollama_url: '',
  claude_cli_found: false, claude_cli_path: null, grok_cli_found: false, grok_cli_path: null, codex_cli_found: false, codex_cli_path: null,
  notify_webhook_url: '', notify_on: ['approval'], max_turns_per_agent: 2, max_turns_global: 6, delegation_follow_up_minutes: 10,
  agent_tools: true, timezone: 'Europe/Ljubljana', location: '', chain_token_budget: 0, mission_default_task_budget_tokens: 0,
  mission_default_budget_tokens: 0, daily_spend_stop_tokens: 0, decide_first: false, work_ahead: true, work_ahead_daily_cap: 3,
  idea_jar_daily_cap: 0, mission_board: true,
};
let hostedBody = { hosted: false };
let hostedCalls = 0;
const SERVERS = [
  { id: 'srv_shop', name: 'shop-admin', transport: 'http', enabled: true, args: [], env: {}, headers: {}, command: null, url: 'https://shop.test/mcp', timeout_secs: 30, created_at: null },
];
const posts = [];
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
g.fetch = g.window.fetch = async (url, init) => {
  const path = String(url).split('?')[0];
  if (path === '/api/hosted') {
    hostedCalls++;
    return hostedBody instanceof Error ? Promise.reject(hostedBody) : json(hostedBody);
  }
  if (init?.method && init.method !== 'GET') {
    posts.push({ path, body: init.body ? JSON.parse(init.body) : null });
    return json({ ok: true, id: 'k_new' });
  }
  if (path === '/api/settings') return json(SETTINGS);
  if (path === '/api/mcp/servers') return json(SERVERS);
  if (/^\/api\/kwants\/[^/]+\/mcp-servers$/.test(path)) return json({ server_ids: ['srv_shop'] });
  return json([]);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { parseHosted, loadHosted, hostedStore, NOT_HOSTED, KWANT_AI_LABEL, MANAGED_BY_CLOUD } from './src/hosted';
  export { KwantAiPanel, KwantAiEngineField, HostedFirstAnswer, FIRST_ANSWER_STARTERS, ManagedByCloud } from './src/components/HostedBits';
  export { SettingsModal } from './src/components/SettingsModal';
  export { appPagesFor, APP_PAGES } from './src/components/SpaceSettings';
  export { filterSettingRows } from './src/settingsFilter';
  export { NewAgentModal } from './src/components/NewAgentModal';
  export { GuideLayer, openGuidePanel, closeGuidePanel } from './src/components/PipHome';
  export { questionsFor } from './src/guide';
  export { KwantToolsPicker } from './src/components/KwantToolsPicker';
  export { PanelTools } from './src/components/PanelTools';
  export { StatusBar } from './src/components/StatusBar';
`);
const { React } = m;
const h = React.createElement;
const noop = () => {};
const settle = async () => {
  for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0));
};
const q = (s, root = document) => root.querySelector(s);
const qa = (s, root = document) => [...root.querySelectorAll(s)];
let roots = [];
afterEach(() => {
  for (const r of roots) r.unmount();
  roots = [];
  document.body.innerHTML = '';
  posts.length = 0;
  m.hostedStore.reset();
});
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  roots.push(root);
  m.flushSync(() => root.render(el));
  await settle();
  return host;
};
const CLOUD = { hosted: true, accountUrl: 'https://kwant.si/account' };
const OWN = { hosted: false, accountUrl: null };
const as = (info) => m.hostedStore.prime(info);
const settings = (page) => h(m.SettingsModal, { embedded: true, isOpen: true, onClose: noop, page, onOpenApiKeys: noop, onOpenExport: noop });
const shown = (el) => !el.closest('[hidden]') && !el.closest('[data-find-hidden]');
const ENGINE_WORDS = /API key|Sign in|sign in to|Claude Code|Codex|Ollama|docker compose|Engine and model|Account/;

// ---------------------------------------------------------------------------------------------------- the hook

test('only hosted: true counts; account_url is kept only when it is https', () => {
  assert.deepEqual(m.parseHosted({ hosted: true, account_url: 'https://kwant.si/a' }), { hosted: true, accountUrl: 'https://kwant.si/a' });
  assert.deepEqual(m.parseHosted({ hosted: true, account_url: 'javascript:alert(1)' }), { hosted: true, accountUrl: null });
  assert.deepEqual(m.parseHosted({ hosted: true, account_url: null }), { hosted: true, accountUrl: null });
  for (const junk of [{ hosted: false }, { hosted: 'true' }, { hosted: 1 }, null, 'x', [], {}]) assert.deepEqual(m.parseHosted(junk), m.NOT_HOSTED, JSON.stringify(junk));
});

test('GET /api/hosted is asked once; a failure or an error status means not hosted', async () => {
  hostedCalls = 0;
  hostedBody = { hosted: true, name: null, plan: null, account_url: 'https://kwant.si/account', support_grant: null, ai: null };
  await m.loadHosted();
  await m.loadHosted();
  assert.equal(hostedCalls, 1, 'once per page load');
  assert.deepEqual(m.hostedStore.get(), CLOUD);
  m.hostedStore.reset();
  hostedBody = new Error('offline');
  await m.loadHosted();
  assert.deepEqual(m.hostedStore.get(), OWN);
  m.hostedStore.reset();
  await m.loadHosted(async () => json({ error: 'no' }, 500));
  assert.deepEqual(m.hostedStore.get(), OWN);
  hostedBody = { hosted: false };
});

// ---------------------------------------------------------------------------------------------------- Settings nav

test('Settings nav says "kwant AI" on Cloud only; own kwant keeps Usage', () => {
  const label = (hosted) => m.appPagesFor(hosted).find((p) => p.id === 'usage').label;
  assert.equal(label(true), 'kwant AI');
  assert.equal(label(false), 'Usage');
  assert.deepEqual(m.appPagesFor(false), m.APP_PAGES, 'own kwant: the pages as they were');
  assert.deepEqual(m.appPagesFor(true).map((p) => p.id), m.APP_PAGES.map((p) => p.id), 'same pages, same order');
});

// ---------------------------------------------------------------------------------------------------- kwant AI page

test('Cloud: the kwant AI page explains how it works, with two Automatic rows and the plan link; no token or budget rows', async () => {
  as(CLOUD);
  const host = await mount(settings('usage'));
  const panel = q('[data-kwant-ai-panel]', host);
  assert.ok(panel && shown(panel));
  assert.equal(q('#kwant-ai-h', panel).textContent, 'kwant AI');
  assert.match(q('[data-included-pill]', panel).textContent, /Included in your plan/);
  const rows = qa('[data-how-it-works] li', panel);
  assert.equal(rows.length, 4);
  assert.deepEqual(rows.map((r) => /Automatic/.test(r.textContent)), [true, true, false, false]);
  const plan = q('a[data-plan-link]', panel);
  assert.equal(plan.getAttribute('href'), 'https://kwant.si/account');
  assert.equal(plan.getAttribute('target'), '_blank');
  assert.match(plan.getAttribute('rel'), /noreferrer/);
  assert.ok(q('[data-ai-meter-slot]', panel), 'slot for the AI5 meter');
  for (const sel of ['[data-token-limits]', '[data-spend-stop]', '[data-usage-section]']) assert.equal(q(sel, host), null, sel);
  assert.equal(qa('input, select', panel).length, 0, 'nothing to set');
});

test('Cloud without account_url: no plan link, the rest still explains', async () => {
  as({ hosted: true, accountUrl: null });
  const html = m.renderToStaticMarkup(h(m.KwantAiPanel, { accountUrl: null }));
  assert.ok(!html.includes('data-plan-link'));
  assert.ok(html.includes('data-how-it-works'));
});

test('own kwant: the Usage page is as before, no kwant AI panel', async () => {
  as(OWN);
  const host = await mount(settings('usage'));
  assert.equal(q('[data-kwant-ai-panel]', host), null);
  assert.ok(q('[data-token-limits]', host));
  assert.ok(q('[data-spend-stop]', host));
});

// ---------------------------------------------------------------------------------------------------- hidden rows

test('Cloud: server-admin rows are not in the page at all, and the empty card says Managed by kwant Cloud', async () => {
  as(CLOUD);
  const host = await mount(settings('general'));
  assert.equal(q('[data-computer-card]', host), null, 'computer/Docker card');
  assert.equal(q('[data-version-update]', host), null, 'update install');
  assert.equal(q('[data-version-recheck]', host), null);
  assert.ok(!/Picking who answers/.test(host.textContent), 'Laya model server');
  assert.equal(qa('[data-hosted-hidden]', host).length, 0, 'not rendered, not just disabled');
  assert.ok(!/API keys/.test(host.textContent), 'no API keys link');
  assert.ok(!/docker compose/.test(host.textContent));
  const managed = q('[data-managed-by-cloud]', host);
  assert.ok(managed);
  assert.match(managed.textContent, /Managed by kwant Cloud/);
});

test('own kwant: the same rows are still there', async () => {
  as(OWN);
  const host = await mount(settings('general'));
  assert.ok(/Picking who answers/.test(host.textContent), 'Laya');
  assert.ok(/API keys/.test(host.textContent), 'API keys link');
  assert.equal(q('[data-managed-by-cloud]', host), null);
  assert.ok(qa('[data-hosted-hidden]', host).length >= 2);
  assert.match(readFileSync(new URL('../src/components/SettingsModal.tsx', import.meta.url), 'utf8'), /\) : computer\.state\.settings && \(\s*<div data-computer-card data-hosted-hidden/, 'computer card on own kwant');
});

test('Find a setting can never find a hosted-hidden row on Cloud, and still finds it on own kwant', () => {
  const root = document.createElement('div');
  root.innerHTML = `
    <section data-settings-section><div data-setting-row data-hosted-hidden><label>Docker host</label></div></section>
    <section data-settings-section><div data-setting-row><label>Time zone</label></div></section>`;
  document.body.appendChild(root);
  const [dockerRow, tzRow] = qa('[data-setting-row]', root);
  m.filterSettingRows(root, 'docker', true);
  assert.ok(dockerRow.hasAttribute('data-find-hidden'), 'Cloud: search skips it');
  assert.ok(dockerRow.closest('section').hasAttribute('data-find-hidden'), 'and its now-empty section');
  m.filterSettingRows(root, '', true);
  assert.ok(dockerRow.hasAttribute('data-find-hidden'), 'Cloud: hidden with no search too');
  assert.ok(!tzRow.hasAttribute('data-find-hidden'));
  m.filterSettingRows(root, 'docker', false);
  assert.ok(!dockerRow.hasAttribute('data-find-hidden'), 'own kwant: found');
  m.filterSettingRows(root, '', false);
  assert.ok(!dockerRow.hasAttribute('data-find-hidden'));
});

// ---------------------------------------------------------------------------------------------------- a bot's Engine

const editBot = () =>
  h(m.NewAgentModal, {
    isOpen: true,
    kwantId: 'k_sandy',
    initial: { name: 'Sandy', title: 'Writer', persona_prompt: 'p', avatar_sprite: 'architect', preferred_model: 'auto' },
    onClose: noop,
    onSubmit: (body) => {
      posts.push({ path: 'submit', body });
    },
  });
const newBot = () => h(m.NewAgentModal, { isOpen: true, onClose: noop, onSubmit: (body) => {
  posts.push({ path: 'submit', body });
} });

test('Cloud: a bot’s Engine is read-only "kwant AI" with a muted Automatic; no model, account or failover controls', async () => {
  as(CLOUD);
  const host = await mount(editBot());
  const field = q('[data-kwant-ai-engine]', document.body);
  assert.ok(field);
  assert.match(field.textContent, /kwant AI, picked for each job/);
  assert.match(q('.text-muted', field).textContent, /Automatic/);
  assert.equal(qa('input, select, button', field).length, 0, 'read-only');
  assert.equal(q('select[id$="-engine"]', document.body), null, 'no engine picker');
  assert.equal(q('#agent-profile', document.body), null, 'no account picker');
  assert.ok(!/next account when this one runs out/.test(document.body.textContent), 'no failover');
  assert.equal(q('[data-prompt-mode]', document.body), null, 'no short-prompt tuning for local models');
  assert.ok(![...document.body.querySelectorAll('[role="tab"], button')].some((b) => b.textContent.trim() === 'Usage'), 'no per-bot caps tab on Cloud (AI5 adds the read-only line)');
  void host;
});

test('Cloud: saving a bot sends no model change, account or failover, and a new bot asks for auto', async () => {
  as(CLOUD);
  await mount(editBot());
  const form = q('form', document.body);
  form.dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  const edit = posts.find((p) => p.path === 'submit')?.body;
  assert.ok(edit, 'edit submitted');
  assert.equal(edit.preferred_model, 'auto', 'unchanged');
  assert.equal(edit.profile_id, undefined);
  assert.equal(edit.profile_failover, undefined);
  for (const r of roots) r.unmount();
  roots = [];
  document.body.innerHTML = '';
  posts.length = 0;
  await mount(newBot());
  const name = q('#agent-name', document.body) ?? q('input', document.body);
  const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  setter.call(name, 'Ivy');
  name.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  q('form', document.body).dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  const created = posts.find((p) => p.path === 'submit')?.body;
  if (created) {
    assert.equal(created.preferred_model, 'auto');
    assert.equal(created.profile_id, undefined);
    assert.equal(created.profile_failover, undefined);
  }
});

test('own kwant: the bot form still has its engine picker', async () => {
  as(OWN);
  await mount(editBot());
  assert.equal(q('[data-kwant-ai-engine]', document.body), null);
  assert.ok(q('select[id$="-engine"]', document.body), 'engine picker');
  assert.ok(q('[data-prompt-mode]', document.body), 'short prompt');
});

// ---------------------------------------------------------------------------------------------------- first run

test('Cloud first run: Pip greets with three starters, no engine, sign-in or key step', () => {
  const picked = [];
  const html = m.renderToStaticMarkup(h(m.HostedFirstAnswer, { guide: { id: 'k_pip', name: 'Pip' }, onStarter: (t) => picked.push(t) }));
  assert.match(html, /Your kwant is ready, and the AI is already included\./);
  assert.match(html, /Ask me anything, or try one of these:/);
  assert.deepEqual([...html.matchAll(/data-starter[^>]*>([^<]+)</g)].map((x) => x[1]), [...m.FIRST_ANSWER_STARTERS]);
  assert.ok(!ENGINE_WORDS.test(html.replace(/kwant AI/g, '')), 'no engine, sign-in or key words');
});

test('Cloud first run: a starter goes into the composer, the person still presses Send', async () => {
  const picked = [];
  await mount(h(m.HostedFirstAnswer, { guide: { id: 'k_pip', name: 'Pip' }, onStarter: (t) => picked.push(t) }));
  const btn = qa('[data-starter]', document.body)[0];
  btn.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  assert.deepEqual(picked, ['Plan my week']);
  assert.equal(posts.length, 0, 'nothing sent');
});

test('App wires first run: Cloud skips Get started and the setup banner, shows the first answer in empty #general', () => {
  const src = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(src, /const getStartedEligible = !hosted && showGetStarted\(/);
  assert.match(src, /const setupBanner = !hosted && showSetupBanner\(/);
  assert.match(src, /const hostedFirstAnswer = hosted && loaded && [^\n]*isGeneral && messages\.length === 0;/);
  assert.match(src, /hostedFirstAnswer \? \(\s*<HostedFirstAnswer/);
  assert.match(src, /suggestions=\{hostedFirstAnswer \? NO_SUGGESTIONS : chatSuggestions\}/, 'one row of starters (02f): the composer row waits');
  assert.match(src, /onStarter=\{\(text\) => askAbout\(text\)\}/);
});

test('Cloud hides the composer model chip, the move-to-server menu item and the move tip; own kwant keeps them', () => {
  const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');
  assert.match(read('components/ChatView.tsx'), /const showModelChip = !hosted && /);
  assert.match(read('components/Spaces.tsx'), /const canMove = !hosted && /);
  assert.match(read('components/RoutinesPanel.tsx'), /const tipId = !hosted && /);
  assert.match(read('components/SpaceSettings.tsx'), /!hosted && <LocalDictationSetting|\{!hosted && \(\s*<LocalDictationSetting/);
});

test('Cloud: the space line counts bots only and the sidebar has no "signed in" footer', async () => {
  const { spaceSummary, spaceSummaryTitle } = await loadBundled(`export { spaceSummary, spaceSummaryTitle } from './src/spaces';`);
  const c = { bots: 7, ready_accounts: 1 };
  assert.equal(spaceSummary(c, true), '7 bots');
  assert.equal(spaceSummaryTitle(c, true), '7 bots');
  assert.equal(spaceSummary(c, false), '7 bots · 1 account');
  assert.match(readFileSync(new URL('../src/components/Sidebar.tsx', import.meta.url), 'utf8'), /const accountsLine = [^;]*!hosted && engines\.engines/);
});

test('Cloud first run shows one row of starters: no composer "Suggested prompts" row while #general is empty (02f)', async () => {
  const { suggestedShows } = await loadBundled(`export { suggestedShows } from './src/composer';`);
  const at = (suggestions, messages) => suggestedShows({ messages, suggestions, showHome: false, canRun: true, streaming: false });
  assert.equal(at(0, 0), false, 'App passes no suggestions while HostedFirstAnswer shows');
  assert.equal(at(3, 0), true, 'own kwant: the row as before');
});

// ---------------------------------------------------------------------------------------------------- Pip's questions

const pipChips = async (id, phone = false) => {
  const host = await mount(h(m.GuideLayer, { guide: { id: 'k_pip', name: 'Pip', removed: false }, phone, screen: { id, path: ['Here'] }, version: '0.12.36', onOpenChat: noop, onRemove: async () => null }));
  m.flushSync(() => m.openGuidePanel('help'));
  await settle();
  const chips = qa('[data-guide-chips] button', host).map((b) => b.textContent);
  m.flushSync(() => m.closeGuidePanel());
  return chips;
};
const APPS_OWN = ['How do I add an AI account?', 'Which account goes first?', 'What does dictation use?'];
const APPS_CLOUD = ['How do I connect an app like Gmail?', 'How do I add an MCP server?', 'How do I connect Telegram?'];
const BOT_OWN = ['What can this bot do?', 'How do I change its model?', 'How do I give it a document?'];
const BOT_CLOUD = ['What can this bot do?', 'How do I add a skill?', 'How do I give it a document?'];

test('Cloud: Pip on Apps & accounts asks about apps, not AI accounts or dictation; own kwant as before', async () => {
  as(CLOUD);
  assert.deepEqual(await pipChips('settings/apps'), APPS_CLOUD);
  assert.deepEqual(await pipChips('settings/apps', true), APPS_CLOUD, 'phone');
  as(OWN);
  assert.deepEqual(await pipChips('settings/apps'), APPS_OWN);
});

test('Cloud: Pip in a bot’s chat has no model question; own kwant as before', async () => {
  as(CLOUD);
  assert.deepEqual(await pipChips('chat/bot'), BOT_CLOUD);
  as(OWN);
  assert.deepEqual(await pipChips('chat/bot'), BOT_OWN);
});

test('Cloud: the other screens keep their questions, and none is about accounts, models or dictation', () => {
  const ids = ['settings/app/bots', 'plugins', 'settings/routines', 'settings/general', 'settings/app/usage', 'chat/general', 'chat/channel', 'chat/team', 'inbox', 'board', 'jar', 'other'];
  for (const id of ids) assert.deepEqual(m.questionsFor({ id, path: [] }, true), m.questionsFor({ id, path: [] }), id);
  for (const id of [...ids, 'settings/apps', 'chat/bot']) assert.ok(!/account|model|engine|dictation|API key/i.test(m.questionsFor({ id, path: [] }, true).join(' ')), id);
});

test('every question Pip suggests, on Cloud and on own kwant, has its line in the manual eval', () => {
  const lines = readFileSync(new URL('../../tests/kwant_help_eval.tsv', import.meta.url), 'utf8').split('\n').map((l) => l.split('\t'));
  for (const hosted of [true, false])
    for (const id of ['settings/apps', 'chat/bot'])
      for (const question of m.questionsFor({ id, path: [] }, hosted)) assert.ok(lines.some((l) => l[0] === 'chips' && l[1] === question && l[3] === id), `${id}: ${question}`);
});

// ---------------------------------------------------------------------------------------------------- Pip's footer

const pipFooter = async (phone, version) => {
  const host = await mount(h(m.GuideLayer, { guide: { id: 'k_pip', name: 'Pip', removed: false }, phone, screen: { id: 'chat/bot', path: ['Here'] }, version, onOpenChat: noop, onRemove: async () => null }));
  m.flushSync(() => m.openGuidePanel('help'));
  await settle();
  const line = qa('form p', host).map((p) => p.textContent).find((t) => t.startsWith('Answers come from'));
  m.flushSync(() => m.closeGuidePanel());
  return line;
};

test('Cloud: Pip’s footer ends after "manual", on a computer and on a phone', async () => {
  as(CLOUD);
  for (const phone of [false, true]) {
    assert.equal(await pipFooter(phone, '0.12.36'), 'Answers come from the kwant 0.12.36 manual.', `phone: ${phone}`);
    assert.equal(await pipFooter(phone, null), 'Answers come from the kwant manual.', `no version, phone: ${phone}`);
  }
});

test('own kwant: Pip’s footer still says the manual is on this computer', async () => {
  as(OWN);
  for (const phone of [false, true]) assert.equal(await pipFooter(phone, '0.12.36'), 'Answers come from the kwant 0.12.36 manual on this computer.', `phone: ${phone}`);
});

// ---------------------------------------------------------------------------------------------------- the bar under a chat

const barModel = async (over = {}) => {
  const bot = { id: 'k_sandy', name: 'Sandy', avatar_sprite: 'architect', preferred_model: 'auto', ...over.bot };
  const host = await mount(h(m.StatusBar, { bot, contextId: 'c1', turn: over.turn ?? null, action: over.turn ? 'working on it' : null, steps: null, engines: null }));
  return q('[data-statusbar] .truncate.text-ink', host).textContent;
};
const TURN = { turn_id: 't1', since: new Date().toISOString() };

test('Cloud: the bar under a chat says "kwant AI" where it said "Auto", at rest and as a reply starts', async () => {
  as(CLOUD);
  assert.equal(await barModel(), m.KWANT_AI_LABEL);
  assert.equal(await barModel({ bot: { preferred_model: null } }), m.KWANT_AI_LABEL, 'nothing saved is Auto too');
  assert.equal(await barModel({ turn: TURN }), m.KWANT_AI_LABEL, 'until the server says what it runs on');
});

test('own kwant: the bar under a chat still says "Auto"', async () => {
  as(OWN);
  assert.equal(await barModel(), 'Auto');
  assert.equal(await barModel({ bot: { preferred_model: null } }), 'Auto');
  assert.equal(await barModel({ turn: TURN }), 'Auto');
});

// ---------------------------------------------------------------------------------------------------- a bot's tools

const ENGINE_NOTE = /kwant picks the AI|Claude Code|Codex|Grok|Ollama|API key/;
const picker = (model) => h(m.KwantToolsPicker, { model, selected: ['srv_shop'], onChange: noop, onManageServers: noop });
const toolsTab = (model) => h(m.PanelTools, { kwantId: 'k_sandy', botName: 'Sandy', model, approvalsOff: false, save: async () => {}, onManageServers: noop, onAddServer: noop, log: [], onJump: noop });

for (const [where, list] of [['the bot’s form', picker], ['the Tools tab', toolsTab]]) {
  test(`Cloud: no sentence about engines above the tools in ${where}, and the list is never dimmed`, async () => {
    as(CLOUD);
    // grok and codex: a bot brought over from an own kwant can still have one saved
    for (const model of ['auto', 'grok', 'codex']) {
      const host = await mount(list(model));
      assert.doesNotMatch(host.textContent, ENGINE_NOTE, model);
      const sw = q('[role="switch"]', host);
      assert.match(sw.textContent, /shop-admin/, 'the tools are there');
      assert.equal(sw.closest('.opacity-60'), null, model);
    }
  });

  test(`own kwant: the sentence about engines stays above the tools in ${where}`, async () => {
    as(OWN);
    assert.match((await mount(list('auto'))).textContent, /kwant picks the AI for each message\. Tools work with Claude Code, Ollama and API keys, but not with Codex or Grok signed in on this computer\./);
    const grok = await mount(list('grok'));
    assert.match(grok.textContent, /Grok on this computer can’t use tools yet/);
    assert.ok(q('[role="switch"]', grok).closest('.opacity-60'), 'dimmed');
  });
}
