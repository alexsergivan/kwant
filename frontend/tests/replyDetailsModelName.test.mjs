// reply-details-model-name (Oleks, Dec 15: "Claude is selected, but it displays grok"; after #2207 and #2211):
// a reply's own Details row "Ran on" uses the same model name as Settings, the Model chip and the status bar.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

// One bundle: the Details row and the chip read the same per-space store.
const m = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { ReplyMeta } from './src/components/ReplyMeta';
  export * from './src/modelPick';
  export { rowsFromCatalog } from './src/modelCatalog';
  export { ranOnLabel } from './src/engines';
  export { ranOnWords } from './src/modelUsage';
  export const mountMeta = (props) => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    flushSync(() => root.render(React.createElement(ReplyMeta, { name: 'Backtester', ...props })));
    return { host, unmount: () => (root.unmount(), host.remove()) };
  };
`);
const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), 'utf8');
const tick = () => new Promise((r) => setTimeout(r, 0));

const ENGINES = [
  { id: 'claude', name: 'Claude Code CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }, { id: 'haiku', label: 'Claude Haiku (latest)', default: false }] },
  { id: 'grok', name: 'Grok CLI', kind: 'cli', status: 'ready', ready: true, enabled: true, models: [{ id: 'grok-4.7-build-fast', label: 'grok-4.7-build-fast', default: true }] },
];
const CATALOG = {
  checked_on: '2026-12-01',
  models: [
    { engine: 'claude', engine_kind: 'cli', ready: true, id: 'opus', label: 'Claude Opus (latest)', default: true, known: true, name: 'Claude Opus 5.5', provider: 'anthropic' },
    { engine: 'claude', engine_kind: 'cli', ready: true, id: 'haiku', label: 'Claude Haiku (latest)', default: false, known: true, name: 'Claude Haiku 5.5', provider: 'anthropic' },
    { engine: 'grok', engine_kind: 'cli', ready: true, id: 'grok-4.7-build-fast', label: 'grok-4.7-build-fast', default: true, known: false },
  ],
};
const fallback = () => m.engineRows(ENGINES, []);
const meta = (ran_on) => JSON.stringify({ ran_on });
const OPUS = meta({ engine: 'claude', family: 'claude', model: 'opus', model_label: 'Claude Opus (latest)', account: 'This machine' });
/** The same pick, saved with the model that wrote it. */
const OPUS_55 = meta({ engine: 'claude', family: 'claude', model: 'opus', model_label: 'Claude Opus (latest)', reported_model: 'claude-opus-5-5', reported_name: 'Claude Opus 5.5', account: 'This machine' });
const GROK = meta({ engine: 'grok', family: 'grok', model: 'grok-4.7-build-fast', model_label: 'grok-4.7-build-fast', account: 'This machine' });
const OLD = meta({ engine: 'claude', family: 'claude', model: 'claude-3-opus-20240229', model_label: 'Claude 3 Opus', account: 'This machine' });

/** The Details row as people read it, with its effort. */
async function ranOnRow(props) {
  const { host, unmount } = m.mountMeta(props);
  [...host.querySelectorAll('button')].find((b) => /Details/.test(b.textContent)).dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await tick();
  await tick();
  const row = [...host.querySelectorAll('[data-reply-details] dt')].find((dt) => dt.textContent === 'Ran on');
  const text = row?.nextElementSibling.textContent ?? null;
  unmount();
  return text;
}

test('replyModelName: a reply is named like the chip, catalog first, the same fallback before it', () => {
  assert.equal(typeof m.replyModelName, 'function', 'modelPick has one name for a reply');
  const space = 'rd-cat';
  assert.equal(m.replyModelName(OPUS, m.catalogRowsOf(space), fallback()), 'Claude Opus', 'before the catalog: the bar\'s fallback');
  m.setCatalogRows(space, m.rowsFromCatalog(CATALOG));
  const chip = m.modelChipLabel({ preferred_model: 'claude/opus' }, m.catalogRowsOf(space), fallback());
  assert.equal(chip, 'Claude Opus 5.5');
  assert.equal(m.replyModelName(OPUS_55, m.catalogRowsOf(space), fallback()), chip, 'Details names it like the chip');
  const grokChip = m.modelChipLabel({ preferred_model: 'grok/grok-4.7-build-fast' }, m.catalogRowsOf(space), fallback());
  assert.equal(m.replyModelName(GROK, m.catalogRowsOf(space), fallback()), grokChip);
  assert.equal(grokChip, 'Grok · grok-4.7-build-fast');
});

test('replyModelName: a reply written by 5.5 still says 5.5 once the alias means 5.6', () => {
  const now = m.rowsFromCatalog({ ...CATALOG, models: CATALOG.models.map((x) => (x.id === 'opus' ? { ...x, name: 'Claude Opus 5.6' } : x)) });
  assert.equal(m.modelChipLabel({ preferred_model: 'claude/opus' }, now, fallback()), 'Claude Opus 5.6', 'the pick moved on');
  assert.equal(m.replyModelName(OPUS_55, now, fallback()), 'Claude Opus 5.5');
  assert.equal(m.replyModelName(OPUS_55, null, null), 'Claude Opus 5.5', 'it needs no list');
  assert.equal(m.ranOnLabel(OPUS_55), 'Claude · Opus 5.5');
});

test('replyModelName: an old reply that kept only the alias says "Claude Opus", never a guessed version', () => {
  for (const rows of [m.rowsFromCatalog(CATALOG), null]) assert.equal(m.replyModelName(OPUS, rows, fallback()), 'Claude Opus');
  assert.equal(m.replyModelName(OPUS, null, null), 'Claude Opus');
  assert.equal(m.ranOnLabel(OPUS), 'Claude · Opus');
  for (const [alias, name] of [['sonnet', 'Claude Sonnet'], ['haiku', 'Claude Haiku'], ['fable', 'Claude Fable']]) {
    assert.equal(m.replyModelName(meta({ engine: 'claude', family: 'claude', model: alias }), m.rowsFromCatalog(CATALOG), fallback()), name);
  }
});

test('replyModelName: an old reply nobody lists, or no ran_on, gives no new name (today\'s words stay)', () => {
  m.setCatalogRows('rd-old', m.rowsFromCatalog(CATALOG));
  assert.equal(m.replyModelName(OLD, m.catalogRowsOf('rd-old'), fallback()), null);
  assert.equal(m.replyModelName(null, m.catalogRowsOf('rd-old'), fallback()), null);
  assert.equal(m.replyModelName('{"usage":{}}', m.catalogRowsOf('rd-old'), fallback()), null);
  assert.equal(m.replyModelName('not json', null, fallback()), null);
});

test('ranOnWords takes the shared name and keeps the account words', () => {
  assert.equal(m.ranOnWords('Claude · Opus', 'This machine', 'Claude Opus 5.5'), 'Claude Opus 5.5, on this machine');
  assert.equal(m.ranOnWords('Claude · Opus', 'Work account', 'Claude Opus 5.5'), 'Claude Opus 5.5, on your Work account');
  assert.equal(m.ranOnWords('Claude · Opus', 'Booktuning', 'Claude Opus 5.5'), 'Claude Opus 5.5, on the Booktuning account');
  assert.equal(m.ranOnWords('Grok · grok-4.7-build-fast', null, 'Grok · grok-4.7-build-fast'), 'Grok · grok-4.7-build-fast');
  // Without a shared name: today's words.
  assert.equal(m.ranOnWords('Claude · Claude 3 Opus', 'This machine', null), 'Claude Claude 3 Opus, on this machine');
});

test('Details row: "Ran on Claude Opus 5.5, on this machine · low effort", like the chip', async () => {
  m.setCatalogRows('rd-ui', m.rowsFromCatalog(CATALOG));
  const model = m.replyModelName(OPUS_55, m.catalogRowsOf('rd-ui'), fallback());
  const text = await ranOnRow({ ranOn: m.ranOnLabel(OPUS_55), account: 'This machine', effort: 'low effort', model });
  assert.equal(text, 'Claude Opus 5.5, on this machine · low effort');
  const alias = await ranOnRow({ ranOn: m.ranOnLabel(OPUS), account: 'This machine', effort: 'low effort', model: m.replyModelName(OPUS, m.catalogRowsOf('rd-ui'), fallback()) });
  assert.equal(alias, 'Claude Opus, on this machine · low effort', 'an old reply: no version');
  const grok = await ranOnRow({ ranOn: m.ranOnLabel(GROK), account: 'This machine', model: m.replyModelName(GROK, m.catalogRowsOf('rd-ui'), fallback()) });
  assert.equal(grok, 'Grok · grok-4.7-build-fast, on this machine');
  const old = await ranOnRow({ ranOn: m.ranOnLabel(OLD), account: 'This machine', effort: 'low effort', model: m.replyModelName(OLD, m.catalogRowsOf('rd-ui'), fallback()) });
  assert.equal(old, `${m.ranOnWords(m.ranOnLabel(OLD), 'This machine')} · low effort`, 'an old reply keeps today\'s words');
});

test('ChatView gives each reply the shared name from the per-space store, with no fetch of its own', () => {
  const chat = src('components/ChatView.tsx');
  assert.ok(/replyModelName\(msg\.meta,\s*catalogRows,\s*fallbackRows\)/.test(chat), 'ChatView names the reply from catalogRows and fallbackRows');
  assert.ok(/model=\{replyModel\}/.test(chat), 'ReplyMeta gets the name');
  // The rows redraw only when a value in rowDeps changes (33j): the catalog arriving after idle must be one of them.
  const deps = chat.slice(chat.indexOf('const rowDeps = ['), chat.indexOf('];', chat.indexOf('const rowDeps = [')));
  assert.ok(/\bcatalogRows\b/.test(deps) && /\bfallbackRows\b/.test(deps), 'rowDeps lists catalogRows and fallbackRows');
  assert.ok(/const fallbackRows = useMemo\(/.test(chat), 'fallbackRows is stable, so a keystroke does not redraw the rows');
  const meta = src('components/ReplyMeta.tsx');
  assert.ok(/ranOnWords\(ranOn,\s*account,\s*model\)/.test(meta), 'Details uses the shared name');
  assert.ok(!/loadCatalog|catalogFor\(/.test(meta), 'ReplyMeta does no catalog read');
});
