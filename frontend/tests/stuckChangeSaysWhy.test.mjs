// A team's change that is stuck, and a hand-off that has been running for a long time, have no approval to go to. The
// strip in their chat says "Stuck" and why, with Mark handled as the only button, and in Needs you a long reason gets up to
// three lines of its own instead of being cut off. Tests named "guard:" hold with and without the change.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'getComputedStyle']) {
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
globalThis.window.matchMedia = (q) => ({ matches: q.includes('prefers-reduced-motion'), media: q, addEventListener() {}, removeEventListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { CHECK_FIRST } from './src/askHere';
`);

const at = (min) => new Date(NOW - min * 60_000).toISOString();
const link = (over) => ({ thread_id: null, channel_id: null, direct_kwant_id: null, ...over });
// The stuck lines word for word: `mark_stuck` (src/server/stage_engine.rs), today's and the one for a model that declined,
// and `fallback_summary` (src/server/away.rs) for a hand-off that is only taking long.
const turns = (title) => `Stuck at the Build of “${title}”: kwnt gave it 3 more turns and it didn't end with \`Done:\`.`;
const TURNS = turns('Add an export');
const declined = (bot, step) => `${bot}'s model declined the ${step} step. To go on, write in the chat and word it differently.`;
const DECLINED = declined('GameLead', 'Build');
/** Every step a framework of kwant's own has: the stuck lines name them. */
const METHODS = new URL('../../packs/methods/', import.meta.url);
const STEPS = [...new Set(readdirSync(METHODS, { withFileTypes: true }).filter((d) => d.isDirectory())
  .flatMap((d) => JSON.parse(readFileSync(new URL(`${d.name}/method.json`, METHODS), 'utf8')).stages.map((s) => s.label)))];
const RUNNING = 'Still running with no result yet';
/** As the server sends them: `decide`, though there is no card. */
const stuck = (over) => ({ kind: 'delegation', status: 'stuck', action: 'decide', dismissable: true, routine_id: null, ...over });
const change = (summary = TURNS, over = {}) => stuck({ id: 'chg1', kwant_id: 'lead', kwant_name: 'GameLead', title: 'Add an export', summary, timestamp: at(12), link: link({ channel_id: 'studio' }), ...over });
const handOff = (over = {}) => stuck({ id: 'del1', kwant_id: 'art', kwant_name: 'GameArt', title: 'Draw the coin shop', summary: RUNNING, timestamp: at(42), link: link({ thread_id: 't1' }), ...over });

/** The strip on screen for one item; `t` unmounts it at the end. */
function strip(t, it, props = {}) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  t.after(() => { root.unmount(); host.remove(); });
  const dismissed = [];
  m.flushSync(() => root.render(m.React.createElement(m.NeedsYouStrip, { asks: [it], onAction: () => {}, onDismiss: async (i) => void dismissed.push(i.id), ...props })));
  const text = (sel) => host.querySelector(sel).textContent;
  return { kind: text('[data-strip-kind] > :first-child'), line: text('[data-strip-line]'), hint: text('[data-strip-hint]'), dismissed,
    buttons: [...host.querySelectorAll('[data-strip-buttons] button')].map((b) => b.textContent), press: () => host.querySelector('[data-strip-dismiss]').click() };
}

test('a stuck change: the strip says Stuck and the whole reason, and Mark handled is the only button', (t) => {
  for (const phone of [false, true]) {
    const s = strip(t, change(), { phone });
    assert.deepEqual([s.kind, s.line, s.buttons], ['Stuck', TURNS, ['Mark handled']]);
    assert.equal(s.hint, 'Write to GameLead here to go on. Mark handled only hides this.');
    s.press();
    assert.deepEqual(s.dismissed, ['chg1']);
  }
});

test('a stuck change whose line already says how to go on: the hint doesn’t say it again', (t) => {
  const s = strip(t, change(DECLINED));
  assert.deepEqual([s.kind, s.line, s.hint, s.buttons], ['Stuck', DECLINED, 'Mark handled only hides this.', ['Mark handled']]);
});

test('a hand-off running for over 30 minutes: Stuck, which job, and that it clears by itself', (t) => {
  const s = strip(t, handOff());
  assert.deepEqual([s.kind, s.line, s.buttons], ['Stuck', 'Draw the coin shop: still running with no result yet', ['Mark handled']]);
  assert.equal(s.hint, 'This clears by itself once GameArt finishes. Write here to ask how it’s going.');
});

test('a stuck routine run, which no server sends today, has no approval either', (t) => {
  const s = strip(t, stuck({ ...handOff(), kind: 'routine_run', routine_id: 'r1' }));
  assert.deepEqual([s.kind, s.buttons], ['Stuck', ['Mark handled']]);
});

test('guard: an approval, a watch item, a question and failed work keep their word, hint and button', (t) => {
  const card = { status: 'open', dismissable: false, action: 'decide', summary: 'command: npm run deploy' };
  for (const [it, kind, hint, buttons] of [
    [change('', { ...card, kind: 'approval' }), 'Approval', 'Allow or Deny it on the card in the chat.', ['Go to the approval']],
    [change('', { ...card, kind: 'watch' }), 'Approval', 'Allow or Deny it on the card in the chat.', ['Go to the approval']],
    [change('', { ...card, kind: 'question', action: 'answer' }), 'Question', 'Answer it on the card in the chat.', ['Go to the question']],
    [handOff({ status: 'failed', action: 'retry', task_id: 'task1', summary: 'It failed.' }), 'Failed', 'Retry runs it again from the start.', ['Mark handled', 'Retry']],
    [handOff({ status: 'failed', action: null, summary: 'It failed.' }), 'Failed', 'There’s no button for this one. Ask GameArt again here, or mark it handled once it’s done.', ['Mark handled']],
  ]) {
    const s = strip(t, it);
    assert.deepEqual([s.kind, s.hint, s.buttons], [kind, hint, buttons]);
  }
});

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in the real app', { skip }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  const LONG = 'Save the player’s coins between two sessions and show them on the leaderboard';
  const failed = [change(DECLINED), change(turns(LONG), { id: 'chg2', kwant_id: 'script', kwant_name: 'GameScripter', title: LONG, link: link({ channel_id: 'ch1' }) }), handOff()];
  const open = async (t, width, items = failed) => {
    const base = server({ turns: [] });
    const api = { ...base, '/api/away': { ...base['/api/away'], failed: items } };
    const page = await openApp(browser, app, { width, height: width < 768 ? 844 : 900, chat: 'studio', api });
    page.setDefaultTimeout(15_000);
    t.after(async () => {
      assert.deepEqual(page.errors, []);
      await page.context().close();
    });
    return page;
  };
  /** Needs you with these items: each row's word and reason, by the item's id. */
  const needsYou = async (t, width, items) => {
    const page = await open(t, width, items);
    if (width < 768) {
      await page.locator('[data-chat-header] button').first().click();
      await page.locator('[data-tab="needs"]').click();
    } else await page.getByRole('button', { name: /^Needs you, / }).first().click();
    await page.locator('[data-row="chg1"]').waitFor();
    return page.evaluate(() => Object.fromEntries([...document.querySelectorAll('[data-row]')].map((row) => {
      const word = row.querySelector('[data-status-word]'), why = word.nextElementSibling, w = word.getBoundingClientRect(), b = why.getBoundingClientRect();
      return [row.dataset.row, { word: word.textContent, why: why.textContent, cut: why.scrollWidth > why.clientWidth + 1 || why.scrollHeight > why.clientHeight + 1,
        lines: Math.round(b.height / parseFloat(getComputedStyle(why).lineHeight)), below: b.top >= w.bottom - 1 }];
    })));
  };

  for (const width of [390, 1440]) {
    test(`${width} px: the team’s chat has the strip with the reason and one button`, async (t) => {
      const page = await open(t, width);
      const s = page.locator('[data-needs-you-strip="chg1"]');
      await s.waitFor();
      assert.match(await s.innerText(), /Stuck[\s\S]*declined the Build step\. To go on, write in the chat and word it differently\./);
      assert.doesNotMatch(await s.innerText(), /approval|Allow or Deny/i);
      assert.deepEqual(await s.locator('[data-strip-buttons] button').allInnerTexts(), ['Mark handled']);
    });

    test(`${width} px: in Needs you the whole reason can be read, on two lines at most`, async (t) => {
      const rows = await needsYou(t, width);
      assert.deepEqual(rows.chg1, { word: 'Stuck', why: DECLINED, cut: false, lines: 2, below: true });
      // The title is the sentence right below, so the reason has the room.
      assert.deepEqual(rows.chg2, { word: 'Stuck', why: "Stuck at the Build: kwnt gave it 3 more turns and it didn't end with `Done:`.", cut: false, lines: 2, below: true });
      // A short line stays beside the word, as before.
      assert.deepEqual(rows.del1, { word: 'Stuck', why: RUNNING, cut: false, lines: 1, below: false });
    });
  }

  // 40 characters is the longest name a bot can have (MAX_NAME_CHARS). At 320 px a name that long takes a fourth line.
  const LONGEST = 'Marketing Research and Newsletter Editor';
  for (const [width, bot] of [[320, 'GameLead'], [390, LONGEST], [1440, LONGEST]]) {
    test(`${width} px: no step’s reason is cut in Needs you, with the bot name “${bot}”`, async (t) => {
      const items = STEPS.map((step, i) => change(declined(bot, step), { id: `chg${i + 1}`, kwant_name: bot }));
      const rows = Object.values(await needsYou(t, width, items));
      assert.deepEqual(rows.map((r) => r.why).sort(), items.map((i) => i.summary).sort());
      assert.deepEqual(rows.filter((r) => r.cut || r.lines > 3).map((r) => r.why), []);
      assert.ok(rows.some((r) => r.lines === 3), 'no line needs the third line, so this measures nothing');
    });
  }

  test('guard: 320 px: the line of a routine run to check first keeps its two lines', async (t) => {
    const check = handOff({ id: 'run1', kind: 'routine_run', status: 'failed', action: 'run_again', routine_id: 'r1', summary: m.CHECK_FIRST });
    const { run1 } = await needsYou(t, 320, [change(), check]);
    assert.deepEqual([run1.why, run1.lines], [m.CHECK_FIRST, 2]);
  });
});
