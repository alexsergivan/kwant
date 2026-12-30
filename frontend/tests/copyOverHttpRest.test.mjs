// copy-works-over-http-rest: every Copy button goes through copyText, so each works at a plain http address, and
// "Copied" shows only when something was copied. Same stand-in for the browser's own Copy as copyOverHttp.test.mjs.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test, { afterEach } from 'node:test';
import { fileURLToPath } from 'node:url';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://192.168.1.20:8787/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.HTMLElement.prototype.scrollIntoView = () => {};
let routes = {};
g.fetch = g.window.fetch = async (url) => {
  const hit = routes[String(url).split('?')[0]];
  return new Response(JSON.stringify(hit ?? {}), { status: hit ? 200 : 404, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { copyText } from './src/copyText';
  export { CodeBox } from './src/components/CodingAgents';
  export { DocViewerSheet } from './src/components/DocViewerSheet';
  export { SavedLoginRow } from './src/components/SavedPasswordsPanel';
  export { SpaceDocsTab } from './src/components/SpaceDocsTab';
  export { WorktreesPanel } from './src/components/dev/WorktreesTab';
  export * as wt from './src/dev/worktrees';
  export * as wtFx from './src/dev/worktreeFixtures';
  export { PrepCard } from './src/components/life/PrepCard';
  export * as prepFx from './src/life/prepFixture';
  export { TelegramSetting } from './src/components/SettingsModal';
  export { VersionCardView } from './src/components/VersionCard';
  export { ImportDialog } from './src/components/ImportDialog';
`);
const { React, createRoot, copyText } = m;
const h = React.createElement;

let taken = [];
const setClipboard = (value) => Object.defineProperty(dom.window.navigator, 'clipboard', { value, configurable: true });
/** The browser's own Copy: 'works', 'refuses' (false) or 'throws'. Records what was selected when it ran. */
const setCopy = (kind) => {
  document.execCommand = (cmd) => {
    assert.equal(cmd, 'copy');
    const el = document.activeElement;
    taken.push(el?.tagName === 'TEXTAREA' ? el.value.slice(el.selectionStart, el.selectionEnd) : null);
    if (kind === 'throws') throw new Error('not here');
    return kind === 'works';
  };
};
/** A plain http address: no clipboard at all. */
const http = (kind) => {
  setClipboard(undefined);
  setCopy(kind);
};
/** An https address where the browser says no. */
const denied = () => {
  setCopy('works');
  setClipboard({ writeText: async () => { throw new DOMException('Write permission denied.', 'NotAllowedError'); } });
};

const mounted = new Set();
const realFocus = dom.window.HTMLElement.prototype.focus;
afterEach(() => {
  dom.window.HTMLElement.prototype.focus = realFocus;
  for (const done of mounted) done();
  mounted.clear();
  document.body.replaceChildren();
  localStorage.clear();
  taken = [];
  routes = {};
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  mounted.add(() => root.unmount());
  root.render(el);
  await settle();
  return host;
}
/** A click as a browser does it: the button takes the focus first. */
const click = async (el) => {
  assert.ok(el, 'the button is there');
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const text = (el) => el.textContent.replace(/\s+/g, ' ').trim();
const unseen = () => document.querySelectorAll('textarea[aria-hidden="true"]').length;

/** Refused at http, refused at https, then a copy that works: the words shown after each. */
async function threeTries(button, shown, wants) {
  for (const [way, set] of [['http', () => http('refuses')], ['https', denied]]) {
    set();
    await click(button());
    const said = shown();
    assert.doesNotMatch(said, /copied/i, `${way}: nothing was copied, so it doesn't say so`);
    assert.match(said, wants.failed, way);
    assert.equal(document.activeElement, button(), `${way}: the focus stays on the button`);
    assert.equal(unseen(), 0);
  }
  http('works');
  taken = [];
  await click(button());
  assert.match(shown(), wants.ok);
  assert.doesNotMatch(shown(), /couldn/i);
  assert.deepEqual(taken, [wants.text]);
  assert.equal(document.activeElement, button());
  assert.equal(unseen(), 0);
}

// ---------------------------------------------------------------------------------------------------
// Every Copy goes through copyText

test('no file writes to the clipboard on its own: only copyText.ts, and the remote browser’s useBrowserStream.ts', () => {
  const src = fileURLToPath(new URL('../src', import.meta.url));
  const files = fs.readdirSync(src, { recursive: true }).filter((f) => /\.tsx?$/.test(f));
  assert.ok(files.length > 100, 'the walk found the app');
  const direct = files
    .filter((f) => /\bclipboard\b[?!]?\s*\.\s*write(Text)?\b|\bwriteText\s*[?(]|execCommand\(\s*['"]copy/.test(fs.readFileSync(path.join(src, f), 'utf8')))
    .map((f) => f.split(path.sep).join('/'))
    .sort();
  assert.deepEqual(direct, ['copyText.ts', 'useBrowserStream.ts']);
});

// ---------------------------------------------------------------------------------------------------
// F1: the person's selection outlives the copy

const pickWords = () => {
  const p = document.body.appendChild(document.createElement('p'));
  p.textContent = 'keep these words';
  document.getSelection().setBaseAndExtent(p.firstChild, 5, p.firstChild, 10);
};

test('no clipboard: the selected text stays selected where moving the focus clears it (Firefox)', async () => {
  http('works');
  const button = document.body.appendChild(document.createElement('button'));
  button.focus();
  pickWords();
  dom.window.HTMLElement.prototype.focus = function (o) {
    realFocus.call(this, o);
    document.getSelection().removeAllRanges();
  };
  assert.equal(await copyText('c'), true);
  assert.equal(document.getSelection().toString(), 'these');
  assert.equal(document.activeElement, button);
});

test('no clipboard: a text field that had the focus keeps its own selection', async () => {
  http('works');
  const field = document.body.appendChild(document.createElement('input'));
  field.value = 'my draft';
  field.focus();
  field.setSelectionRange(3, 8);
  assert.equal(await copyText('c'), true);
  assert.equal(document.activeElement, field);
  assert.deepEqual([field.selectionStart, field.selectionEnd], [3, 8]);
});

// ---------------------------------------------------------------------------------------------------
// The six that said "Copied" whatever happened

test('Coding agents: Copy says "Couldn’t copy" when it couldn’t', async () => {
  const host = await mount(h(m.CodeBox, { text: 'claude mcp add kwant', label: 'Claude Code setup' }));
  const button = () => host.querySelector('button');
  await threeTries(button, () => `${text(button())} ${button().getAttribute('aria-label')}`, { failed: /^Couldn’t copy Couldn’t copy Claude Code setup$/, ok: /^Copied Claude Code setup copied$/, text: 'claude mcp add kwant' });
});

test('Document viewer: Copy quote says "Couldn’t copy" when it couldn’t', async () => {
  routes['/api/spaces/shop/docs/page'] = { file: 'faq.md', page: 1, pages: 1, text_before: 'You can ', match: 'return any item', text_after: ' here.', cut_before: false, cut_after: false };
  await mount(h(m.DocViewerSheet, { open: { space: 'shop', file: 'faq.md', page: 1, quote: 'return any item' }, onClose() {} }));
  const button = () => document.querySelector('[data-copy-quote]');
  await threeTries(button, () => text(button()), { failed: /^Couldn’t copy$/, ok: /^Copied$/, text: 'return any item — faq.md' });
});

const LOGIN = { id: 'c1', origin: 'https://example.com', domain: 'example.com', username: 'alice', created_at: '2026-10-20T07:00:00Z', last_used: null };
const loginRow = () => mount(h(m.SavedLoginRow, { sandboxId: 'k1', login: LOGIN, onThisPage: false, onDeleted() {}, initialRevealed: 'DUMMY-SECRET' }));

test('Saved passwords: no check mark when it couldn’t, and a line says so', async () => {
  const host = await loginRow();
  for (const [what, value] of [['username', 'alice'], ['password', 'DUMMY-SECRET']]) {
    const button = () => host.querySelector(`[aria-label="Copy ${what}"]`);
    const shown = () => `${button().querySelector('.text-ok') ? 'copied' : ''} ${host.querySelector('[role="alert"]')?.textContent ?? ''}`.trim();
    await threeTries(button, shown, { failed: new RegExp(`^Couldn’t copy the ${what}\\.$`), ok: /^copied$/, text: value });
  }
});

test('Space documents: Copy folder says "Couldn’t copy" when it couldn’t', async () => {
  // The folder shows only on the computer kwant runs on.
  dom.reconfigure({ url: 'http://localhost:8787/' });
  try {
    routes['/api/spaces/shop/docs'] = { folder: '/home/kwant/docs/shop', docs: [], limits: {} };
    const host = await mount(h(m.SpaceDocsTab, { spaceId: 'shop', spaceName: 'Shop' }));
    const button = () => host.querySelector('[data-docs-folder] button');
    await threeTries(button, () => text(button()), { failed: /^Couldn’t copy$/, ok: /^Copied$/, text: '/home/kwant/docs/shop' });
  } finally {
    dom.reconfigure({ url: 'http://192.168.1.20:8787/' });
  }
});

test('Worktrees: Copy path says "Path copied" only when it was', async () => {
  const { wt, wtFx } = m;
  wt.worktreeStore._reset();
  const data = { list: wt.parseList(wtFx.LIST), error: null, loading: false, reload() {} };
  const host = await mount(h(m.WorktreesPanel, { space: 'sp1', data, bots: wtFx.BOTS, defaultBotId: null, onOpenChat() {} }));
  const button = host.querySelector('[data-wt-row="w2"] [data-wt-act="copy"]');
  const live = () => text(host.querySelector('[data-wt-live]'));
  for (const set of [() => http('refuses'), denied]) {
    set();
    await click(button);
    assert.equal(live(), 'Couldn’t copy the path.');
    assert.equal(text([...host.querySelectorAll('[data-wt-toast]')].at(-1)), 'Couldn’t copy the path.');
    assert.equal(document.activeElement, button);
  }
  http('works');
  taken = [];
  await click(button);
  assert.equal(live(), 'Path copied');
  assert.deepEqual(taken, [`${wtFx.ROOT}/shop/lin-worktree-routes`]);
});

test('Life: Share on a receipt says "Copied." only when it was', async () => {
  const host = await mount(h(m.PrepCard, { card: JSON.parse(JSON.stringify(m.prepFx.PREP_DONE_TRIP)) }));
  const button = () => [...host.querySelectorAll('button')].find((b) => text(b) === 'Share');
  const shown = () => [...host.querySelectorAll('[aria-live="polite"], p.text-warn')].map(text).join(' ');
  await threeTries(button, shown, { failed: /^Couldn’t copy\. Couldn’t copy\.$/, ok: /^Copied\.$/, text: 'https://kwant.example/p/lisbon-split' });
});

// ---------------------------------------------------------------------------------------------------
// The two that said nothing

test('Settings: Copy for the Mini App address says "Couldn’t copy" when it couldn’t', async () => {
  const host = await mount(h(m.TelegramSetting, { value: 'on', bot: null, publicUrl: 'https://kwant.example' }));
  const button = () => host.querySelector('[data-action="copy-mini-app-address"]');
  await threeTries(button, () => text(button()), { failed: /^Couldn’t copy$/, ok: /^Copied$/, text: text(host.querySelector('[data-mini-app-address]')) });
});

test('How to update: Copy the command says "Couldn’t copy" when it couldn’t', async () => {
  const command = 'docker compose pull kwnt && docker compose up -d';
  const model = { phase: 'idle', status: { current: '0.1.2', available: { version: '0.1.3', notes: '', url: 'https://example.com' }, state: 'available', can_install: false, how: { kind: 'docker', command } } };
  const host = await mount(h(m.VersionCardView, { model, now: 0, onCheck() {}, onInstall() {}, onWhatsNew() {}, onReleaseNotes() {}, howOpen: true }));
  const button = () => host.querySelector('[data-how-to-update] button');
  await threeTries(button, () => text(button()), { failed: /^Couldn’t copy$/, ok: /^Copied$/, text: command });
});

// ---------------------------------------------------------------------------------------------------
// A password is on the page only while the click runs, and the import prompt still helps by hand

for (const kind of ['works', 'refuses', 'throws'])
  test(`Saved passwords at http, the browser's own Copy ${kind}: the field with the password is gone when the click ends`, async () => {
    const host = await loginRow();
    http(kind);
    const button = host.querySelector('[aria-label="Copy password"]');
    button.focus();
    button.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    // Nothing awaited: this is still the click.
    assert.deepEqual(taken, ['DUMMY-SECRET']);
    assert.equal(document.querySelectorAll('textarea').length, 0);
    assert.equal(document.activeElement, button);
    await settle();
  });

test('Import: the prompt copies at http, and is selected for copying by hand only when it couldn’t', async () => {
  const prompt = 'Export everything.\n\n- bots\n- skills\n';
  routes['/api/import/prompts'] = [{ id: 'chatgpt', label: 'ChatGPT', where_to_send: 'Paste it in a new chat.', prompt }];
  let closed = 0;
  await mount(h(m.ImportDialog, { spaceName: 'Home', onClose: () => closed++, onChanged() {} }));
  const named = (re) => [...document.querySelectorAll('button')].find((b) => re.test(text(b)));
  await click(named(/ChatGPT/));
  http('works');
  document.getSelection().removeAllRanges();
  const button = named(/^Copy/);
  await click(button);
  assert.deepEqual(taken, [prompt]);
  assert.equal(text(button), 'Copied');
  assert.equal(document.getSelection().toString(), '');
  assert.equal(document.activeElement, button);
  assert.equal(unseen(), 0);
  http('refuses');
  await click(button);
  assert.equal(document.getSelection().toString(), prompt);
  assert.equal(closed, 0);
});
