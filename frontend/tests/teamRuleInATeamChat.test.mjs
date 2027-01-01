// a-rule-in-a-team-chat-holds-for-the-team, the part people see: the line in a team's chat with Undo, and the team's rules
// at the top of the Memory tab. The payloads are the server's (src/server/team_rules.rs). Tests named "guard:" hold
// without the change.
import { after, afterEach, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.CSS ??= { escape: (s) => s };
window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = window.matchMedia;
let scrolled = [];
window.HTMLElement.prototype.scrollIntoView = function () { scrolled.push(this.dataset.teamRule); };

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { MemoryPanel } from './src/components/MemoryPanel';
  export { emitContinuity } from './src/continuity';
`);
// The change's own files, apart: without them the guard below still runs
const n = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { TeamRuleLine } from './src/components/TeamRules';
  export * as rules from './src/teamRules.ts';
`).catch((e) => ({ missing: e }));
const ready = () => assert.ok(!n.missing, 'the line’s own files are there');

const RULE = 'From now on, just put finished updates out. You don’t need my OK.';
const SAVED = `Saved for the whole team: ${RULE}`;
const UNDONE = `Undone. No longer a team rule: ${RULE}`;
const line = (over = {}) => ({ kind: 'team_rule', rule_id: 'r1', team_id: 'studio', team: 'Game Studio', rule: RULE, kwant_id: 'art', state: 'saved', ...over });
const message = (meta, text = SAVED) => ({ id: 'm1', channel_id: 'studio', direct_kwant_id: null, thread_id: null, sender_role: 'system', sender_id: 'kwnt', text, created_at: '2026-12-26T11:58:00Z', meta: JSON.stringify(meta) });
const rule = (id, text, said_at) => ({ id, rule: text, said_at, kwant_id: 'art' });
const FOUR = [
  rule('r4', 'Please don’t put anything out on Fridays.', '2026-12-25T09:00:00Z'),
  rule('r1', RULE, '2026-12-24T09:00:00Z'),
  rule('r3', 'Please stop using emojis in texts that players read.', '2026-12-23T09:00:00Z'),
  rule('r2', 'Prices are always in euros.', '2025-12-22T09:00:00Z'),
];
const studio = (rules = FOUR) => ({ team_id: 'studio', team: 'Game Studio', rules });

const flat = (e) => e.textContent.replace(/\s+/g, ' ').trim();
const settle = async () => {
  for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0));
};
let calls = [];
let answers = {};
globalThis.fetch = window.fetch = async (url, init = {}) => {
  const call = `${init.method ?? 'GET'} ${String(url)}`;
  calls.push(call);
  const a = answers[call] ?? (String(url).endsWith('/memory-tidy') ? { enabled: false, runs: [] } : []);
  const [status, body] = Array.isArray(a) && typeof a[0] === 'number' ? a : [200, a];
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
};
const mounted = [];
afterEach(() => {
  for (const u of mounted.splice(0)) u();
  calls = [];
  answers = {};
  scrolled = [];
});
async function mount(what, props, from = m) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = from.createRoot(host);
  root.render(from.React.createElement(what, props));
  await settle();
  mounted.push(() => { root.unmount(); host.remove(); });
  return host;
}
const click = async (el) => {
  assert.ok(el, 'there is something to press');
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};

describe('the line in the chat', () => {
  const chat = (meta, props = {}) => mount(n.TeamRuleLine, { meta: n.rules.parseTeamRule(JSON.stringify(meta)), messageId: 'm1', ...props }, n);
  const row = (host) => host.querySelector('[data-team-rule-line]');

  test('it says the rule, with Undo and See team rules', async () => {
    ready();
    const seen = [];
    const host = await chat(line(), { onOpenRules: (x) => seen.push(x.rule_id) });
    assert.equal(flat(row(host)), `${SAVED}UndoSee team rules`);
    const [undo, see] = row(host).querySelectorAll('button');
    assert.equal(undo.getAttribute('aria-label'), `Undo team rule: ${RULE}`);
    await click(see);
    assert.deepEqual(seen, ['r1']);
    assert.ok(!calls.some((c) => c.includes('team-rules')), 'looking changes nothing');
  });

  test('one tap on Undo: the sentence says so, takes the focus, and the buttons are gone', async () => {
    ready();
    answers['DELETE /api/team-rules/r1?how=undo'] = { state: 'undone', ended_at: '2026-12-26T12:00:00Z' };
    const host = await chat(line(), { onOpenRules() {} });
    await click(row(host).querySelector('[data-team-rule-undo]'));
    assert.equal(flat(row(host)), UNDONE);
    assert.equal(row(host).querySelectorAll('button').length, 0);
    assert.equal(document.activeElement, row(host).querySelector('p'));
  });

  test('an Undo that fails says so and the buttons stay', async () => {
    ready();
    answers['DELETE /api/team-rules/r1?how=undo'] = [500, { error: 'no' }];
    const host = await chat(line(), { onOpenRules() {} });
    await click(row(host).querySelector('[data-team-rule-undo]'));
    assert.equal(flat(row(host).querySelector('[role="alert"]')), 'Couldn’t undo that. Try again.');
    assert.equal(row(host).querySelectorAll('button').length, 2);
    assert.equal(document.activeElement, row(host).querySelector('[data-team-rule-undo]'), 'the keyboard focus stays on Undo');
    answers['DELETE /api/team-rules/r1?how=undo'] = { state: 'undone', ended_at: null };
    await click(row(host).querySelector('[data-team-rule-undo]'));
    assert.equal(flat(row(host)), UNDONE);
  });

  test('ended elsewhere: undone, or removed in the list on a day', async () => {
    ready();
    let host = await chat(line({ state: 'undone', ended_at: '2026-12-26T12:00:00Z' }));
    assert.equal(flat(row(host)), UNDONE);
    host = await chat(line({ state: 'removed', ended_at: new Date().toISOString(), rule: 'No emojis' }));
    const today = new Date().toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
    assert.equal(flat(row(host)), `Removed on ${today}. No longer a team rule: No emojis`);
    assert.equal(row(host).querySelectorAll('button').length, 0);
    host = await chat(line({ state: 'removed', ended_at: null }));
    assert.equal(flat(row(host)), `Removed. No longer a team rule: ${RULE}`);
  });

  test('a line without its rule or id, or any other line, isn’t one', () => {
    ready();
    for (const other of [line({ rule_id: '' }), line({ rule: ' ' }), line({ kind: 'standing_yes_used' }), 'x', null]) assert.equal(n.rules.parseTeamRule(JSON.stringify(other)), null);
  });

  test('See team rules goes to the bot that saved it, or to the lead once that one is gone', () => {
    ready();
    const teams = [{ id: 'studio', lead_kwant_id: 'lead', member_kwants: ['lead', 'art'] }];
    const to = (kwant_id, team_id = 'studio') => n.rules.botForRule({ kwant_id, team_id }, teams);
    assert.deepEqual([to('art'), to('lead'), to('left')], ['art', 'lead', 'lead']);
  });
});

describe('the Memory tab', () => {
  const tab = (teams, props = {}) => {
    answers['GET /api/kwants/art/team-rules'] = teams;
    return mount(m.MemoryPanel, { kwantId: 'art', kwantName: 'Finn', ...props });
  };
  const rows = (host) => [...host.querySelectorAll('[data-team-rule]')].map((r) => r.dataset.teamRule);
  const reads = () => calls.filter((c) => c === 'GET /api/kwants/art/team-rules').length;

  test('the rules stand above the bot’s own notes, the newest first, three and then all', async () => {
    const host = await tab([studio()]);
    const group = host.querySelector('[data-team-rules]');
    assert.equal(group, host.firstElementChild.firstElementChild, 'at the top');
    assert.equal(flat(group.querySelector('h3')), 'Team rules for Game Studio');
    assert.equal(flat(group.querySelector('p')), 'Every bot in Game Studio follows these. You said them in the team’s chat. If two don’t fit together, the newest counts. kwant’s approval cards stay as they are.');
    assert.deepEqual(rows(host), ['r4', 'r1', 'r3']);
    assert.equal(flat(group.querySelector('[data-team-rule="r1"]')), `${RULE}You said this on Dec 24.`);
    assert.equal(flat(host.querySelector('[data-own-notes]')), 'Finn’s own notes');
    const all = group.querySelector('[data-team-rules-all]');
    assert.deepEqual([flat(all), all.getAttribute('aria-expanded')], ['Show all 4', 'false']);
    await click(all);
    assert.deepEqual(rows(host), ['r4', 'r1', 'r3', 'r2']);
    assert.ok(flat(group).includes('You said this on Dec 22, 2025.'), 'the year when it isn’t clear');
    assert.deepEqual([flat(all), all.getAttribute('aria-expanded')], ['Show fewer', 'true']);
  });

  test('Remove, with Undo first; then the list is read again', async () => {
    const host = await tab([studio(FOUR.slice(0, 2))]);
    await click(host.querySelector(`[aria-label="Remove team rule: ${RULE}"]`));
    assert.equal(flat(host.querySelector('[data-undo]')), 'Rule removed. Undo');
    await click(host.querySelector('[data-undo] button'));
    assert.deepEqual(rows(host), ['r4', 'r1']);
    assert.equal(document.activeElement, host.querySelector('[data-team-rule="r1"] button'), 'the keyboard focus is back on its Remove');
    assert.ok(!calls.some((c) => c.startsWith('DELETE')), 'undone in time: nothing was sent');

    await click(host.querySelector(`[aria-label="Remove team rule: ${RULE}"]`));
    answers['DELETE /api/team-rules/r1'] = { state: 'removed', ended_at: '2026-12-26T12:00:00Z' };
    answers['GET /api/kwants/art/team-rules'] = [studio(FOUR.slice(0, 1))];
    const before = reads();
    window.dispatchEvent(new window.Event('pagehide'));
    await settle();
    assert.ok(calls.includes('DELETE /api/team-rules/r1') && reads() > before);
    assert.deepEqual(rows(host), ['r4']);
  });

  test('a Remove that fails says so and the rule stays', async () => {
    const host = await tab([studio()]);
    await click(host.querySelector(`[aria-label="Remove team rule: ${RULE}"]`));
    answers['DELETE /api/team-rules/r1'] = [500, { error: 'no' }];
    window.dispatchEvent(new window.Event('pagehide'));
    await settle();
    assert.equal(flat(host.querySelector('[data-team-rule="r1"] [role="alert"]')), 'Couldn’t remove it. Try again.');
    assert.equal(document.activeElement, host.querySelector('[data-team-rule="r1"] button'), 'the keyboard focus is back on its Remove');
  });

  test('one block per team, also with the bot’s notes off', async () => {
    const shop = { team_id: 'shop', team: 'Coin Shop', rules: [rule('s1', 'Prices are in euros.', '2026-12-24T09:00:00Z')] };
    const host = await tab([shop, studio()], { notesOff: true });
    assert.deepEqual([...host.querySelectorAll('[data-team-rules] h3')].map(flat), ['Team rules for Coin Shop', 'Team rules for Game Studio']);
    assert.ok(flat(host).includes('Notes are off for Finn'));
  });

  test('from the line in the chat: that rule is there, in view and glowing, also when it is the fourth', async () => {
    const host = await tab([studio()], { focusNoteId: 'r2' });
    await new Promise((r) => setTimeout(r, 60));
    assert.deepEqual(rows(host), ['r4', 'r1', 'r3', 'r2']);
    assert.deepEqual(scrolled, ['r2']);
    assert.ok(host.querySelector('[data-team-rule="r2"]').classList.contains('kw-flash'));
  });

  test('a rule saved or ended elsewhere shows at once; a list that can’t be read says so', async () => {
    const host = await tab([500, { error: 'no' }]);
    assert.equal(flat(host.querySelector('[role="alert"]')), 'Couldn’t load the team rules. Try again'.replace('. ', '.'));
    answers['GET /api/kwants/art/team-rules'] = [studio()];
    m.emitContinuity({ type: 'memory_changed', data: { kwant_id: 'art' } });
    await settle();
    assert.equal(rows(host).length, 3);
  });

  test('Try again that works: the keyboard focus goes to the first team’s heading', async () => {
    const host = await tab([500, { error: 'no' }]);
    const button = [...host.querySelectorAll('[role="alert"] button')][0];
    await click(button);
    assert.equal(document.activeElement, button, 'still no luck: it stays');
    answers['GET /api/kwants/art/team-rules'] = [studio()];
    await click(button);
    assert.equal(document.activeElement, host.querySelector('[data-team-rules] h3'));
  });

  test('guard: without rules, or on an older server, the tab is the one from before', async () => {
    for (const none of [[], [404, { error: 'not found' }]]) {
      const host = await tab(none);
      assert.equal(host.querySelectorAll('[data-team-rules], [data-own-notes], [role="alert"]').length, 0);
      assert.ok(flat(host.firstElementChild.firstElementChild).startsWith('Finn reads these at the start of every turn'));
    }
  });
});

const chrome = findChrome();
describe('in the real app', { skip: chrome || process.env.CI ? false : 'no Chromium here' }, () => {
  let browser;
  let app;
  before(async () => {
    [browser, app] = await Promise.all([chromium.launch({ executablePath: chrome }), buildApp()]);
  });
  after(() => browser?.close());

  const LONG = 'From now on every finished update of Sky Harbor and of its test copy can go out without asking me first, as long as nothing in it costs money, all of the tests have passed and it is not a Friday. For anything else, like a new place, a new price or a text that players read, please do ask me before it goes out.';
  const api = (rules = FOUR, over = {}) => {
    const s = server({ name: 'Game Studio', turns: [] });
    s['/api/channels/studio/messages'].splice(1, 0, message(line({ kwant_id: 'art', ...over })));
    s['/api/kwants/art/team-rules'] = [studio(rules)];
    s['/api/kwants/art/memories'] = [];
    s['/api/team-rules/r1'] = { state: 'undone', ended_at: new Date(NOW).toISOString() };
    return s;
  };

  test('320, 390 and 1440 px: nothing is cut, and on a phone Undo and Remove are 44 by 44', async () => {
    await Promise.all([320, 390, 1440].map(async (width) => {
      const phone = width < 640;
      const page = await openApp(browser, app, { width, height: phone ? 844 : 900, api: api([{ ...FOUR[1], rule: LONG }, ...FOUR.filter((r) => r.id !== 'r1')], { rule: LONG }) });
      const row = page.locator('[data-team-rule-line]');
      await row.waitFor();
      const size = (l) => l.evaluate((e) => { const b = e.getBoundingClientRect(); return [Math.round(b.width), Math.round(b.height)]; });
      const inside = (sel) => page.locator(sel).evaluate((e) => {
        const b = e.getBoundingClientRect();
        return { in: b.left >= 0 && b.right <= innerWidth + 0.5, cut: [...e.querySelectorAll('p, button, span')].some((x) => x.scrollWidth > x.clientWidth + 1 && getComputedStyle(x).display !== 'inline'), sideways: document.documentElement.scrollWidth > innerWidth };
      });
      assert.deepEqual(await inside('[data-team-rule-line]'), { in: true, cut: false, sideways: false }, `${width}`);
      const [w, h] = await size(row.locator('[data-team-rule-undo]'));
      if (phone) assert.ok(w >= 44 && h >= 44, `Undo at ${width}: ${w} x ${h}`);
      else assert.ok(h >= 24, `Undo at ${width}: ${h}`);

      await row.locator('[data-team-rule-see]').click();
      const group = page.locator('[data-team-rules]');
      await group.waitFor();
      await page.locator('[data-team-rule="r1"].kw-flash').waitFor();
      assert.deepEqual(await inside('[data-team-rules]'), { in: true, cut: false, sideways: false }, `the list at ${width}`);
      const [rw, rh] = await size(group.locator('[data-team-rule="r1"] button'));
      assert.ok(phone ? rw >= 44 && rh >= 44 : rw >= 28 && rh >= 28, `Remove at ${width}: ${rw} x ${rh}`);
      assert.deepEqual(page.errors, []);
      await page.context().close();
    }));
  });

  test('Undo in the chat, by the keyboard', async () => {
    const page = await openApp(browser, app, { width: 1440, api: api() });
    const row = page.locator('[data-team-rule-line]');
    await row.locator('[data-team-rule-undo]').focus();
    await page.keyboard.press('Enter');
    await page.locator('[data-team-rule-line="undone"]').waitFor();
    assert.equal(await row.innerText(), UNDONE);
    assert.ok(await row.locator('p').evaluate((e) => e === document.activeElement));
    await page.context().close();
  });
});
