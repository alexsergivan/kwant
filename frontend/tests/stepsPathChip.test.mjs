// steps-path-chip (df6c frontend half, Iris; design.md §6): "{Framework} · Lead picks ▾" in the composer hint row,
// only for a team whose Framework has two paths. The pick goes on the next /api/chat/send as `steps_path` and then
// the chip is back to Lead picks.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};

const KWANT = {
  id: 'kwant', name: 'kwant default', available: true, best_for: '', short_steps: null, roles: [], files_line: null, source_line: null, cost_line: null,
  steps: [{ id: 'plan', label: 'Plan', role_id: 'lead', asks_person: true }, { id: 'build', label: 'Build', role_id: 'dev', asks_person: false }],
};
const BMAD = {
  id: 'bmad', name: 'BMad Method', available: true, best_for: '', roles: [], files_line: null, source_line: null, cost_line: null,
  steps: ['Brief', 'PRD', 'UX', 'Architecture', 'Stories', 'Build', 'Review'].map((l) => ({ id: l.toLowerCase(), label: l, role_id: null, asks_person: false })),
  short_steps: ['build', 'review'],
};
const ONEPATH = { ...BMAD, id: 'onepath', name: 'One Path', short_steps: null };
const LATER = { ...BMAD, id: 'later', name: 'Later', available: false };

const sends = [];
globalThis.fetch = dom.window.fetch = async (url, init = {}) => {
  const u = String(url).split('?')[0];
  const json = (b) => new Response(JSON.stringify(b), { status: 200, headers: { 'Content-Type': 'application/json' } });
  if (u === '/api/frameworks') return json([KWANT, BMAD, ONEPATH, LATER]);
  if (u === '/api/chat/send') sends.push(JSON.parse(init.body));
  return json([]);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export * from './src/stepsPath';
  export { ChatView } from './src/components/ChatView';
`);
const h = m.React.createElement;
const settle = async (n = 15) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const chatSrc = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
const appSrc = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
const chipSrc = readFileSync(new URL('../src/components/StepsPathChip.tsx', import.meta.url), 'utf8');

const members = [
  { id: 'k1', name: 'Otto', title: 'Lead', avatar_sprite: 'researcher' },
  { id: 'k2', name: 'Pip', title: 'Builds', avatar_sprite: 'coder' },
];
const noop = () => {};
const propsOf = (over = {}) =>
  new Proxy(
    {
      title: '@web-team', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: members, teams: [],
      teamMembers: members, teamLeadId: 'k1', teamName: 'web-team', canRun: true,
      home: { kind: 'team', team: { name: 'web-team', purpose: '', lead: 'Otto', members } },
      ...over,
    },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );
const team = (framework_id) => ({ id: 't1', name: 'Web team', lead_kwant_id: 'k1', framework_id, stop_mode: 'before_build', hats: [], missing_roles: [] });

async function mount(over) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(m.ChatView, propsOf(over))));
  await settle();
  return { host, done: () => { root.unmount(); host.remove(); } };
}
/** What a send carries besides its own id. */
const pickOf = ({ clientId, ...rest }) => (assert.match(clientId, /^[\w.:-]+$/), rest);
const chipOf = (host) => host.querySelector('[data-steps-chip]');
async function type(host, words) {
  const field = host.querySelector('textarea[data-composer]');
  Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set.call(field, words);
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await settle();
}

// ------------------------------------------------------------------ words

test('words: label per pick, desktop and phone; aria-label; never Fast Lane or Full Depth', () => {
  assert.equal(m.stepsChipLabel('BMad Method', 'lead', false), 'BMad Method · Lead picks');
  assert.equal(m.stepsChipLabel('BMad Method', 'all', false), 'BMad Method · All steps');
  assert.equal(m.stepsChipLabel('BMad Method', 'fewer', false), 'BMad Method · Fewer steps');
  assert.equal(m.stepsChipLabel('BMad Method', 'lead', true), 'Lead picks');
  assert.equal(m.stepsChipLabel('BMad Method', 'fewer', true), 'Fewer steps');
  assert.equal(m.stepsChipAria('BMad Method', 'lead'), 'Steps: Lead picks. BMad Method.');
  const rows = m.stepsRows(BMAD, 'Otto');
  assert.deepEqual(rows.map((r) => r.title), ['Lead picks', 'All steps', 'Fewer steps']);
  assert.equal(rows[0].body, 'Otto chooses by the size of the change and says which in the plan.');
  assert.equal(rows[1].body, 'Brief → PRD → UX → Architecture → Stories → Build → Review.');
  assert.equal(rows[2].body, 'Build → Review. For small fixes.');
  assert.equal(m.stepsRows(BMAD, null)[0].body.startsWith('The lead chooses'), true);
  for (const src of [chatSrc, chipSrc, readFileSync(new URL('../src/stepsPath.ts', import.meta.url), 'utf8')]) assert.doesNotMatch(src, /Fast Lane|Full Depth/);
});

test('body: steps_path only for All steps or Fewer steps; Lead picks adds nothing', () => {
  assert.deepEqual(m.stepsBody('lead'), {});
  assert.deepEqual(m.stepsBody(undefined), {});
  assert.deepEqual(m.stepsBody('all'), { steps_path: 'all' });
  assert.deepEqual(m.stepsBody('fewer'), { steps_path: 'fewer' });
  assert.match(appSrc, /\.\.\.stepsBody\(opts\.stepsPath\)/, 'App spreads it into the /api/chat/send body');
});

test('two paths: only a Framework with short_steps, available', () => {
  const list = [KWANT, BMAD, ONEPATH, LATER];
  assert.equal(m.twoPathFramework(list, team('bmad'))?.id, 'bmad');
  assert.equal(m.twoPathFramework(list, team('kwant')), null);
  assert.equal(m.twoPathFramework(list, {}), null, 'no framework_id is kwant default');
  assert.equal(m.twoPathFramework(list, team('onepath')), null);
  assert.equal(m.twoPathFramework(list, team('later')), null);
  assert.equal(m.twoPathFramework(null, team('bmad')), null);
});

// ------------------------------------------------------------------ in the composer

test('hidden for kwant default, a one-path Framework, and a chat that is not a team', async () => {
  for (const over of [{ frameworkTeam: team('kwant') }, { frameworkTeam: team('onepath') }, { frameworkTeam: null }, {}]) {
    const v = await mount(over);
    assert.equal(chipOf(v.host), null, JSON.stringify(over));
    v.done();
  }
});

test('resting chip after the Answers chip; menu opens with the three rows and the footer', async () => {
  const v = await mount({ frameworkTeam: team('bmad') });
  const chip = chipOf(v.host);
  assert.ok(chip, 'the chip shows');
  const answers = v.host.querySelector('[data-answers-chip]');
  assert.ok(answers.compareDocumentPosition(chip) & 4, 'right after the Answers chip');
  assert.equal(chip.textContent, 'BMad Method · Lead picks');
  assert.equal(chip.getAttribute('aria-label'), 'Steps: Lead picks. BMad Method.');
  assert.equal(chip.getAttribute('aria-haspopup'), 'menu');
  assert.equal(chip.getAttribute('aria-expanded'), 'false');
  assert.doesNotMatch(chip.className, /kw-chip-info/);
  chip.click();
  await settle();
  const menu = v.host.querySelector('[data-steps-menu]');
  assert.ok(menu);
  assert.equal(chip.getAttribute('aria-expanded'), 'true');
  assert.match(menu.textContent, /^Steps for your next message/);
  const items = [...menu.querySelectorAll('[role="menuitemradio"]')];
  assert.deepEqual(items.map((i) => i.getAttribute('aria-checked')), ['true', 'false', 'false']);
  assert.equal(document.activeElement, items[0], 'focus on the picked row');
  assert.match(menu.querySelector('[data-steps-footer]').textContent, /^Only for this message\. Team Framework: BMad Method · Change$/);
  // Arrows move, Esc closes and gives focus back to the chip.
  menu.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
  assert.equal(document.activeElement, items[1]);
  menu.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
  menu.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
  assert.equal(document.activeElement?.getAttribute('data-steps-item'), 'change', 'wraps to the footer link');
  menu.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  assert.equal(v.host.querySelector('[data-steps-menu]'), null);
  assert.equal(document.activeElement, chip);
  assert.match(readFileSync(new URL('../src/components/DictationMic.tsx', import.meta.url), 'utf8'), /document\.querySelector\('[^']*\[data-steps-menu\][^']*'\)\) return;/, 'Esc while dictating closes the menu, not the mic');
  v.done();
});

test('picked: chip turns info with the pick; the send carries steps_path, then it is back to Lead picks', async () => {
  const opts = [];
  const v = await mount({ frameworkTeam: team('bmad'), onSendMessage: (_t, _a, o) => { opts.push(o); return true; } });
  chipOf(v.host).click();
  await settle();
  v.host.querySelector('[data-steps-item="fewer"]').click();
  await settle();
  assert.equal(v.host.querySelector('[data-steps-menu]'), null, 'a pick closes the menu');
  assert.equal(chipOf(v.host).textContent, 'BMad Method · Fewer steps');
  assert.match(chipOf(v.host).className, /kw-chip-info/);
  assert.equal(chipOf(v.host).getAttribute('aria-label'), 'Steps: Fewer steps. BMad Method.');
  await type(v.host, 'fix the empty state');
  assert.deepEqual(pickOf(opts[0]), { stepsPath: 'fewer' });
  assert.equal(chipOf(v.host).textContent, 'BMad Method · Lead picks', 'reset after send');
  assert.doesNotMatch(chipOf(v.host).className, /kw-chip-info/);
  await type(v.host, 'and another');
  assert.deepEqual(pickOf(opts[1]), {}, 'Lead picks sends nothing');
  v.done();
});

// steps-pick-survives-failed-send (Rigel's steps-path-chip QA N1): a send that fails gives the pick back, like a reply.
async function pickAndSendPending(v, pick) {
  chipOf(v.host).click();
  await settle();
  v.host.querySelector(`[data-steps-item="${pick}"]`).click();
  await settle();
}

test('failed send: the pick comes back; Lead picks while it is in flight', async () => {
  const opts = [];
  let resolve;
  const v = await mount({ frameworkTeam: team('bmad'), onSendMessage: (_t, _a, o) => { opts.push(o); return new Promise((r) => { resolve = r; }); } });
  await pickAndSendPending(v, 'fewer');
  await type(v.host, 'fix the empty state');
  assert.deepEqual(pickOf(opts[0]), { stepsPath: 'fewer' });
  assert.equal(chipOf(v.host).textContent, 'BMad Method · Lead picks', 'reset while the send is in flight');
  resolve(false);
  await settle();
  assert.equal(chipOf(v.host).textContent, 'BMad Method · Fewer steps', 'back after the send failed');
  assert.match(chipOf(v.host).className, /kw-chip-info/);
  assert.equal(chipOf(v.host).getAttribute('aria-label'), 'Steps: Fewer steps. BMad Method.');
  v.done();
});

test('failed send: a send that works stays on Lead picks', async () => {
  let resolve;
  const v = await mount({ frameworkTeam: team('bmad'), onSendMessage: () => new Promise((r) => { resolve = r; }) });
  await pickAndSendPending(v, 'all');
  await type(v.host, 'build the whole thing');
  resolve(true);
  await settle();
  assert.equal(chipOf(v.host).textContent, 'BMad Method · Lead picks');
  v.done();
});

test('failed send: a newer pick made while it was in flight wins', async () => {
  let resolve;
  const v = await mount({ frameworkTeam: team('bmad'), onSendMessage: () => new Promise((r) => { resolve = r; }) });
  await pickAndSendPending(v, 'fewer');
  await type(v.host, 'fix the empty state');
  await pickAndSendPending(v, 'all');
  assert.equal(chipOf(v.host).textContent, 'BMad Method · All steps');
  resolve(false);
  await settle();
  assert.equal(chipOf(v.host).textContent, 'BMad Method · All steps', 'the newer pick stays');
  v.done();
});

test('phone: "Lead picks ▾" without the Framework name, 44 px hit area', () => {
  assert.match(chipSrc, /phone \? 'kws-hit h-8' : ''/);
  assert.match(chipSrc, /w-\[min\(358px,calc\(100vw-16px\)\)\]/);
  assert.match(chipSrc, /w-\[340px\]/);
  assert.match(chipSrc, /motion-reduce:animate-none/);
});
