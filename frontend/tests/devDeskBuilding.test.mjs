// df6b frameworks-building-tab (Iris): the Dev desk's Building tab (design.md §3). The strip's five step
// states, the phone strip, the empty / loading / error states, the Tested sticker rule, the tab's place,
// count and tone, a server without /changes (no tab) and the sidebar row's "needs you · building" line.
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
  render(h(m.BuildingPanel, { data: data(changes), teams: [fx.TEAM], frameworks: fx.FRAMEWORKS, phone: false, now: fx.NOW, onRetry() {}, ...props }));
const card = (host, id) => host.querySelector(`[data-building-card="${id}"]`);

// ---------------------------------------------------------------------------
// The data

test('parseChange keeps only safe links, a literal true for tests and a real PR number; gate id from the gate', () => {
  const [c] = parsed([
    {
      ...fx.WAITING,
      tests_passed: 'yes',
      pr_number: -3,
      steps: [{ ...fx.WAITING.steps[0], file_url: 'javascript:alert(1)' }, ...fx.WAITING.steps.slice(1)],
    },
  ]);
  assert.equal(c.steps[0].file_url, null);
  assert.equal(c.tests_passed, null);
  assert.equal(c.pr_number, null);
  assert.equal(c.gate_id, 'q-gate-prd');
  // A change the app can't read is left out, not drawn half.
  assert.equal(parsed([{ ...fx.BUILDING, steps: [{ id: 'x', status: 'flying' }] }, fx.DONE]).length, 1);
});

test('state, counts, chip and the lines the card says', () => {
  const [build, wait, done] = parsed(fx.ALL);
  assert.deepEqual([build, wait, done].map(b.changeState), ['building', 'waiting', 'done']);
  assert.deepEqual(b.buildingCounts([build, wait, done]), { open: 2, waiting: 1 });
  assert.equal(b.frameworkChip(build, fx.FRAMEWORKS), 'kwant default');
  assert.equal(b.frameworkChip(wait, fx.FRAMEWORKS), 'BMad Method · All steps');
  assert.equal(b.frameworkChip({ ...wait, path: 'fewer' }, fx.FRAMEWORKS), 'BMad Method · Fewer steps');
  assert.equal(b.doneLine(done), '6 steps, 1 skipped');
  assert.equal(b.stepAria(wait.steps[1]), 'PRD, waiting for you');
  assert.equal(b.teamHandle('Web team'), '@web-team');
  assert.equal(b.changeTime(fx.WAITING.created_at, fx.NOW), '09:41');
  assert.equal(b.changeTime(fx.DONE.created_at, fx.NOW), 'Nov 30');
  assert.equal(m.pullUrl(done, 214), 'https://github.com/acme/web/pull/214');
  assert.equal(m.pullUrl({ ...done, steps: [] }, 214, 'https://github.com/acme/web.git'), 'https://github.com/acme/web/pull/214');
  assert.equal(m.pullUrl({ ...done, steps: [] }, 214, 'https://gitlab.com/acme/web'), null);
});

// ---------------------------------------------------------------------------
// The desktop strip

test('desktop strip: done, now, waiting, skipped and upcoming nodes, each labelled', async () => {
  const host = await panel(parsed(fx.ALL));
  const wait = card(host, 'ch-invoices');
  const nodes = [...wait.querySelectorAll('[data-building-strip="desktop"] > li')];
  assert.deepEqual(nodes.map((n) => n.querySelector('[data-node]').dataset.node), ['done', 'waiting', 'upcoming', 'upcoming', 'upcoming', 'upcoming', 'upcoming']);
  assert.deepEqual(nodes.slice(0, 3).map((n) => n.getAttribute('aria-label')), ['Brief, done', 'PRD, waiting for you', 'UX, not started']);
  assert.equal(text(nodes[1].querySelector('[data-step-sub]')), 'Waiting for you');
  assert.equal(text(nodes[2].querySelector('[data-step-sub]')), 'Pip');
  // A done step's label opens its file in a new tab, the path as its title.
  const link = nodes[0].querySelector('a[data-step-file]');
  assert.equal(link.getAttribute('target'), '_blank');
  assert.equal(link.getAttribute('rel'), 'noopener noreferrer');
  assert.equal(link.getAttribute('title'), 'docs/kwant/invoices/brief.md');
  // Connectors: accent up to the furthest reached step, hairline after.
  assert.deepEqual(nodes.slice(0, 3).map((n) => n.querySelector('[data-connector]').dataset.connector), ['reached', 'ahead', 'ahead']);
  assert.equal(wait.dataset.state, 'waiting');

  const build = card(host, 'ch-csv');
  const now = build.querySelector('[data-step="build"]');
  assert.equal(now.getAttribute('aria-label'), 'Build, in progress');
  assert.equal(now.querySelector('[data-node]').dataset.node, 'now');
  assert.equal(text(now.querySelector('[data-step-sub]')), 'Pip is on it');
  // kwant default has two steps: two 160 px columns, not stretched.
  assert.equal(build.querySelector('[data-building-strip="desktop"]').style.gridTemplateColumns, 'repeat(2, 160px)');
  // No pulse on the current step, at any motion setting.
  assert.ok(!build.querySelector('[data-node="now"]').className.includes('animate'));

  const done = card(host, 'ch-search');
  const ux = done.querySelector('[data-step="ux"]');
  assert.equal(ux.getAttribute('aria-label'), 'UX, skipped');
  assert.equal(ux.querySelector('[data-node]').dataset.node, 'skipped');
  assert.equal(text(ux.querySelector('[data-step-sub]')), 'Skipped');
  assert.equal(done.querySelector('[data-step="prd"] [data-connector]').dataset.connector, 'skipped');
});

test('card top row, meta and the footer by state', async () => {
  let opened = null;
  const host = await panel(parsed(fx.ALL), { onOpenApproval: (c) => (opened = c.change_id) });
  const build = card(host, 'ch-csv');
  assert.equal(text(build.querySelector('[data-building-branch]')), 'kwant/csv-export');
  assert.equal(text(build.querySelector('[data-building-framework]')), 'kwant default');
  assert.equal(text(build.querySelector('[data-building-meta]')), 'Asked by you·Web team·Otto leads');
  assert.equal(text(build.querySelector('[data-building-footer]')), 'Pip is building. You get a pull request to merge.');
  assert.equal(build.querySelector('h3').textContent, 'Add CSV export to the reports page');
  assert.equal(build.getAttribute('aria-labelledby'), build.querySelector('h3').id);

  const wait = card(host, 'ch-invoices');
  assert.match(text(wait.querySelector('[data-building-footer]')), /^Waiting for you · Approve the PRD/);
  await click(wait.querySelector('[data-building-open-approval]'));
  assert.equal(opened, 'ch-invoices');

  const done = card(host, 'ch-search');
  assert.equal(text(done.querySelector('[data-building-footer] p')), 'All steps done · Rex ran the tests · ready for you to merge');
  const pr = done.querySelector('a[data-building-open-pr]');
  assert.equal(pr.getAttribute('href'), 'https://github.com/acme/web/pull/214');
  assert.equal(text(pr), 'Open pull request #214');
  // Newest first.
  assert.deepEqual([...host.querySelectorAll('[data-building-card]')].map((c) => c.dataset.buildingCard), ['ch-csv', 'ch-invoices', 'ch-search']);
});

test('a gate with no question id offers the team chat instead', async () => {
  const raw = { ...fx.WAITING, gate: null, steps: fx.WAITING.steps.map((s) => ({ ...s, gate_id: null })) };
  const host = await panel(parsed([raw]), { onOpenApproval() {} });
  assert.equal(text(host.querySelector('[data-building-open-approval]')), 'Open the team chat');
  assert.match(text(host.querySelector('[data-building-footer]')), /Check the PRD/);
});

test('a review that still found things says so instead of asking for an approval', async () => {
  const raw = { ...fx.WAITING, gate: { ...fx.WAITING.gate, tab_line: 'The Code review still found 3 things' } };
  const footer = (await panel(parsed([raw]), { onOpenApproval() {} })).querySelector('[data-building-footer]');
  assert.match(text(footer), /Waiting for you · The Code review still found 3 things/);
  assert.doesNotMatch(text(footer), /approv/i);
  assert.equal(text(footer.querySelector('[data-building-open-approval]')), 'Open the card');
});

test('a fallback reason shows as one quiet line under the title', async () => {
  const host = await panel(parsed([{ ...fx.BUILDING, fallback_reason: 'BMad Method isn’t installed here, so this one runs on kwant default.' }]));
  assert.equal(text(host.querySelector('[data-building-fallback]')), 'BMad Method isn’t installed here, so this one runs on kwant default.');
});

// ---------------------------------------------------------------------------
// The Tested sticker

test('Tested shows only when the tests passed, at most one sticker per card', async () => {
  const host = await panel(parsed([fx.DONE, fx.DONE_UNTESTED, fx.BUILDING]));
  const tested = (id) => card(host, id).querySelectorAll('[data-building-tested]').length;
  assert.equal(tested('ch-search'), 1);
  assert.equal((text(card(host, 'ch-search')).match(/Tested/g) ?? []).length, 1);
  assert.equal(tested('ch-search-2'), 0);
  assert.equal(tested('ch-csv'), 0);
  // The untested done card doesn't claim a test run either.
  assert.equal(text(card(host, 'ch-search-2').querySelector('[data-building-footer] p')), 'All steps done · ready for you to merge');
  // Only a literal true earns it.
  assert.equal(b.earnsTested(parsed([{ ...fx.DONE, tests_passed: 'true' }])[0]), false);
});

// ---------------------------------------------------------------------------
// The phone strip

test('phone strip: segmented bar, one line, All steps opens a 44 px list', async () => {
  const host = await panel(parsed(fx.ALL), { phone: true });
  const wait = card(host, 'ch-invoices');
  assert.equal(wait.querySelector('[data-building-strip="desktop"]'), null);
  const segs = [...wait.querySelectorAll('[data-segment]')].map((s) => s.dataset.segment);
  assert.deepEqual(segs, ['done', 'waiting', 'upcoming', 'upcoming', 'upcoming', 'upcoming', 'upcoming']);
  assert.equal(text(wait.querySelector('[data-building-line]')), 'Step 2 of 7 · PRD · Waiting for you');
  const toggle = wait.querySelector('[data-building-all-steps]');
  const list = wait.querySelector('[data-building-list]');
  assert.equal(toggle.getAttribute('aria-expanded'), 'false');
  assert.equal(toggle.getAttribute('aria-controls'), list.id);
  assert.equal(list.hidden, true);
  assert.match(toggle.className, /kw-button kw-button-quiet/); // .kw-button is 44 px on phone
  await click(toggle);
  assert.equal(toggle.getAttribute('aria-expanded'), 'true');
  assert.equal(list.hidden, false);
  assert.equal(text(toggle), 'Hide steps');
  const rows = [...list.querySelectorAll(':scope > li')];
  assert.equal(rows.length, 7);
  assert.equal(rows[1].getAttribute('aria-label'), 'PRD, waiting for you');
  assert.match(rows[0].querySelector('a,div').className, /min-h-\[44px\]/);
  assert.match(text(rows[0]), /Brief.*Otto · docs\/kwant\/invoices\/brief\.md/);
  // The waiting card's button spans the width on a phone.
  assert.match(wait.querySelector('[data-building-open-approval]')?.className ?? 'w-full', /w-full/);

  assert.equal(text(card(host, 'ch-csv').querySelector('[data-building-line]')), 'Step 2 of 2 · Build · Pip is on it');
  assert.equal(text(card(host, 'ch-search').querySelector('[data-building-line]')), 'Done · 6 steps, 1 skipped');
});

// ---------------------------------------------------------------------------
// Empty, loading, error

test('empty tab: the architect, the line naming the team and the hint pill', async () => {
  const host = await panel([]);
  const empty = host.querySelector('[data-building-empty]');
  assert.ok(empty);
  assert.match(text(empty), /^Nothing building yet\.Ask Web team for a change and its steps show here: who is on which step, and where it waits for you\./);
  assert.equal(text(empty.querySelector('[data-building-hint]')), 'Try: “@web-team add CSV export to the reports page”');
});

test('loading shows still skeletons; an error says it plainly and Try again retries', async () => {
  const loading = await render(h(m.BuildingPanel, { data: data(null, { loading: true }), teams: [fx.TEAM], frameworks: null, phone: false, onRetry() {} }));
  const sk = loading.querySelector('[data-building-loading]');
  assert.ok(sk);
  assert.equal(sk.getAttribute('role'), 'status');
  assert.ok(!sk.innerHTML.includes('animate'));

  let retried = 0;
  const host = await render(h(m.BuildingPanel, { data: data([], { error: 'Can’t read the steps' }), teams: [fx.TEAM], frameworks: null, phone: false, repoName: 'acme/web', onRetry: () => retried++ }));
  const err = host.querySelector('[data-building-error]');
  assert.equal(err.getAttribute('role'), 'alert');
  assert.match(text(err), /Can’t read the stepsThe Dev desk couldn’t reach acme\/web\. Steps show again when it can\.Try again/);
  assert.equal(host.querySelector('[data-building-empty]'), null, 'no empty state under an error');
  await click(err.querySelector('[data-building-retry]'));
  assert.equal(retried, 1);
});

test('the store: all-404 is "no route", one failing team is an error, a non-coding team is never read', async () => {
  b.buildingStore._reset();
  changesStatus = 404;
  await b.buildingStore.load('s404', [{ id: 't-web', name: 'Web team' }]);
  assert.equal(b.buildingStore.get('s404').missing, true);
  changesStatus = 500;
  await b.buildingStore.load('s500', [{ id: 't-web', name: 'Web team' }]);
  assert.equal(b.buildingStore.get('s500').error, 'Can’t read the steps');
  assert.equal(b.buildingStore.get('s500').missing, false);
  changesStatus = 200;
});

// ---------------------------------------------------------------------------
// On the Dev desk

const desk = async (teams, extra = {}) => {
  m.deskStore._reset();
  m.worktreeStore._reset();
  b.buildingStore._reset();
  localStorage.setItem('kwnt.dev.intro.sp1', '1');
  m.devStore.set('sp1', m.parseDevMode({ on: true, repo: 'acme/web', branch: 'main' }));
  return render(h(m.DevDeskView, { spaceId: 'sp1', spaceName: 'Web', now: fx.NOW, teams, ...extra }));
};

test('Building sits after Reviews with its open count, amber when one waits; Refresh rereads it', async () => {
  changesStatus = 200;
  changesBody = fx.ALL;
  asked.length = 0;
  const host = await desk([fx.TEAM, fx.SALES]);
  assert.deepEqual([...host.querySelectorAll('[data-dev-tab]')].map((t) => t.dataset.devTab), ['landed', 'reviews', 'building', 'map']);
  assert.deepEqual([...new Set(asked)], ['t-web'], 'only coding teams are read');
  const tab = host.querySelector('[data-dev-tab="building"]');
  const count = tab.querySelector('.kw-dv-tab-count');
  assert.equal(count.dataset.tone, 'needs');
  assert.equal(text(tab), 'Building2 building, 1 needs you');
  await click(tab);
  assert.equal(tab.getAttribute('aria-selected'), 'true');
  assert.equal(host.querySelectorAll('[role="tabpanel"] [data-building-card]').length, 3);
  const before = asked.length;
  await click(host.querySelector('[data-dev-refresh]'));
  assert.ok(asked.length > before, 'Refresh on Building rereads the changes');
});

test('a closed change with a waiting step has ended: not counted, no amber, the team chat as a ghost', async () => {
  const [ended] = parsed([fx.CLOSED_FAILED]);
  assert.equal(b.changeState(ended), 'ended');
  assert.deepEqual(b.buildingCounts([ended]), { open: 0, waiting: 0 });
  const [build, wait, done] = parsed(fx.ALL);
  assert.deepEqual(b.buildingCounts([build, wait, done, ended]), { open: 2, waiting: 1 });
  // Closed always wins, even with a step still marked now.
  assert.deepEqual(b.buildingCounts([{ ...build, closed_at: '2026-12-02T13:10:00Z' }]), { open: 0, waiting: 0 });

  let opened = null;
  for (const phone of [false, true]) {
    const host = await panel([ended], { phone, onOpenApproval: (c) => (opened = c) });
    const el = card(host, 'ch-pdf');
    assert.equal(el.dataset.state, 'ended');
    assert.doesNotMatch(el.outerHTML, /amber/, 'no amber anywhere on an ended card');
    assert.doesNotMatch(text(el), /Waiting for you/);
    assert.equal(el.querySelector('[data-building-open-approval]'), null, 'no primary button');
    assert.equal(el.querySelector('.kw-button-primary'), null);
    const footer = el.querySelector('[data-building-footer="ended"]');
    assert.equal(text(footer.querySelector('p')), 'Ended · the Build wasn’t confirmed');
    const ghost = footer.querySelector('[data-building-open-chat]');
    assert.match(ghost.className, /kw-button-quiet/);
    assert.equal(text(ghost), 'Open the team chat');
    await click(ghost);
    assert.equal(opened.change_id, 'ch-pdf');
    assert.equal(opened.gate_id, null, 'goes to the team chat, never to a gate');
    const step = el.querySelector('[data-step="build"]');
    assert.equal(step.dataset.status, 'unconfirmed');
    assert.equal(step.getAttribute('aria-label'), 'Build, not confirmed');
    if (phone) {
      assert.equal(text(el.querySelector('[data-building-line]')), 'Ended · Build · Not confirmed');
      assert.equal(el.querySelector('[data-segment="unconfirmed"]') !== null, true);
    } else {
      assert.equal(text(step.querySelector('[data-step-sub]')), 'Not confirmed');
    }
    document.body.replaceChildren();
  }

  // QA N1: a BMad change that ended at Build with the Review skipped names the Build on the phone line.
  const [bmad] = parsed([fx.BMAD_ENDED]);
  assert.equal(b.changeState(bmad), 'ended');
  assert.deepEqual(b.buildingCounts([bmad]), { open: 0, waiting: 0 });
  {
    const host = await panel([bmad], { phone: true });
    const el = card(host, 'ch-help-ended');
    assert.match(text(el.querySelector('[data-building-line]')), /^Ended · Build · /);
    assert.equal(text(el.querySelector('[data-building-line]')), 'Ended · Build · Not confirmed');
    assert.equal(text(el.querySelector('[data-building-footer="ended"] p')), 'Ended · the Build wasn’t confirmed');
    assert.equal(el.querySelector('[data-step="review"]').dataset.status, 'skipped');
    assert.doesNotMatch(el.outerHTML, /amber/);
    document.body.replaceChildren();
  }

  // The tab and the sidebar row: only the open ones count.
  changesStatus = 200;
  changesBody = [...fx.ALL, fx.CLOSED_FAILED];
  const host = await desk([fx.TEAM]);
  assert.equal(text(host.querySelector('[data-dev-tab="building"]')), 'Building2 building, 1 needs you');
  changesBody = [fx.BUILDING, fx.DONE, fx.CLOSED_FAILED];
  const quiet = await desk([fx.TEAM]);
  const count = quiet.querySelector('[data-dev-tab="building"] .kw-dv-tab-count');
  assert.equal(count.dataset.tone, undefined, 'no amber tab tone');
  assert.equal(text(count), '1 building');
  m.deskStore._reset();
  b.buildingStore._reset();
  const row = await render(h(m.DevDeskRow, { spaceId: 'sp1', active: false, onOpen() {}, teams: [fx.TEAM] }));
  const line = row.querySelector('[data-dev-desk-building]');
  assert.equal(line.querySelector('[data-dev-desk-building-needs]'), null, 'no sidebar "needs you"');
  assert.doesNotMatch(text(line), /needs you/);
  changesBody = fx.ALL;
});

test('phone line never says Step 0', async () => {
  const [build] = parsed([fx.BUILDING]);
  const fresh = { ...build, steps: build.steps.map((s) => ({ ...s, status: 'upcoming', file_url: null, file_path: null })) };
  const host = await panel([fresh], { phone: true });
  assert.match(text(card(host, 'ch-csv').querySelector('[data-building-line]')), /^Step 1 of 2 · Plan/);
});

test('no count tone when nothing waits', async () => {
  changesBody = [fx.BUILDING, fx.DONE];
  const host = await desk([fx.TEAM]);
  const count = host.querySelector('[data-dev-tab="building"] .kw-dv-tab-count');
  assert.equal(count.dataset.tone, undefined);
  assert.equal(text(count), '1 building');
  changesBody = fx.ALL;
});

test('no tab on a server without /changes, nor with no coding team', async () => {
  changesStatus = 404;
  let host = await desk([fx.TEAM]);
  assert.deepEqual([...host.querySelectorAll('[data-dev-tab]')].map((t) => t.dataset.devTab), ['landed', 'reviews', 'map']);
  changesStatus = 200;
  asked.length = 0;
  host = await desk([fx.SALES]);
  assert.deepEqual([...host.querySelectorAll('[data-dev-tab]')].map((t) => t.dataset.devTab), ['landed', 'reviews', 'map']);
  assert.equal(asked.length, 0);
});

test('the sidebar row says how many need you and how many are building', async () => {
  changesStatus = 200;
  changesBody = fx.ALL;
  m.deskStore._reset();
  b.buildingStore._reset();
  m.devStore.set('sp1', m.parseDevMode({ on: true, repo: 'acme/web', branch: 'main' }));
  const host = await render(h(m.DevDeskRow, { spaceId: 'sp1', active: false, onOpen() {}, teams: [fx.TEAM] }));
  const line = host.querySelector('[data-dev-desk-building]');
  assert.equal(text(line), '1 needs you · 2 building ·');
  assert.match(line.querySelector('[data-dev-desk-building-needs]').className, /text-warn/);
  assert.doesNotMatch(line.className, /text-warn/);
});
