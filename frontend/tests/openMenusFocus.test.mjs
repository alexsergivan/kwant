// open-menus-keep-their-place: Pip's "…" menu, a tool note's "⋯" menu on a computer and the calendar help sheet take the
// focus once, when they open. The app draws them again while they are open (a bot starts or ends its answer), and that
// leaves the focus where the person moved it. The real components in a real browser, in a page that draws them again on demand.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { buildApp, findChrome } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

const ENTRY = `
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { GuideLayer, openGuidePanel } from './src/components/PipHome';
import { NoteRow, ToolNotesSection } from './src/components/ToolNotesSection';
import { CalendarHelpSheet } from './src/components/life/CalendarHelpSheet';
import { LifeSettings } from './src/components/life/LifeSettings';
import { lifeSettingsSource, parseLifeSettings } from './src/life/settings';
const never = () => new Promise(() => {}), noop = () => {};
const now = Date.parse('2026-11-10T15:00:00Z');
const note = { id: 'tn_1', tool: 'github', connection: 'github', builtin: false, removed: false, kind: 'broke', state: 'open', text: 'Fails', bot_text: 'Fails', edited_by_person: false, written_by_person: false, count: 1, bots: [{ id: 'k1', name: 'Pixel' }], created_at: '2026-11-08T10:00:00Z', last_at: '2026-11-10T14:02:00Z', updated_at: null, fixed_at: null, purge_at: null, where: { channel_id: null, direct_kwant_id: 'k1', thread_id: null, message_id: 'm9' } };
const list = { notes: [note], counts: { all: 1, broke: 1, tip: 0, missing: 0, fixed: 0 } };
const api = { list: never, add: never, update: never, remove: never };
Object.assign(lifeSettingsSource, { get: async () => parseLifeSettings({ on: true }), sources: async () => [] });
window.said = [];
const say = (x) => window.said.push(x);
const PAGES = {
  pip: () => <><button onClick={() => openGuidePanel('help')}>Open Pip</button><GuideLayer guide={{ id: 'g', name: 'Pip', removed: false }} phone={false} screen={{ id: 'inbox', path: ['Needs you'] }} version={null} onOpenChat={() => say('full chat')} onRemove={async () => null} /></>,
  notes: () => <ToolNotesSection api={api} initialList={list} now={now} onOpenWhere={() => say('where')} />,
  life: () => <LifeSettings spaceId="s" phone={false} onOpenExport={() => {}} />,
  // The menu and the sheet with a caller that says which drawing its onClose is from.
  note: (n) => <ul><NoteRow n={note} now={now} phone={false} readOnly={false} mode="view" menuOpen onMenu={() => say('closed by drawing ' + n)} onMode={noop} onFix={noop} onSave={never} onDelete={noop} onCopy={noop} /></ul>,
  sheet: (n) => <CalendarHelpSheet phone={false} onClose={() => say('closed by drawing ' + n)} />,
};
function Page() {
  const [n, set] = useState(0);
  window.redraw = () => flushSync(() => set((x) => x + 1));
  return <div data-drawing={n}><button id="outside">Somewhere else</button>{PAGES[location.hash.slice(1)](n)}</div>;
}
createRoot(document.getElementById('root')).render(<Page />);
`;

const OPEN = {
  pip: async (page) => {
    await page.getByRole('button', { name: 'Open Pip' }).press('Enter');
    await page.locator('[data-pip-menu-button]').press('Enter');
  },
  notes: (page) => page.getByRole('button', { name: 'More actions for this note' }).press('Enter'),
  life: (page) => page.locator('[data-calendar-help-open]').press('Enter'),
  note: async () => {},
  sheet: async () => {},
};
const LAYER = { pip: '[data-pip-menu]', notes: '[role="menu"]', note: '[role="menu"]', life: '[data-calendar-help]', sheet: '[data-calendar-help]' };

describe('an open menu leaves the focus where the person moved it', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [built, browser] = await Promise.all([buildApp(ENTRY), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** The page `which` with its menu or sheet open; the person uses the keyboard. */
  async function open(which) {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce', locale: 'en-US' });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await page.route('**/*', (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === '/') return route.fulfill({ contentType: 'text/html', body: '<!doctype html><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/app.js"></script>' });
      if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: built.js });
      if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: built.css });
      return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
    });
    await page.goto(`http://localhost/#${which}`);
    await OPEN[which](page);
    const layer = page.locator(LAYER[which]);
    await layer.waitFor();
    return {
      page, layer,
      press: async (...keys) => { for (const k of keys) await page.keyboard.press(k); },
      /** The app draws the page again, `times` times. */
      redraw: async (times = 1) => {
        const drawn = await page.evaluate((times) => {
          const at = () => Number(document.querySelector('[data-drawing]').dataset.drawing), from = at();
          for (let i = 0; i < times; i++) window.redraw();
          return at() - from;
        }, times);
        assert.equal(drawn, times, 'the page was drawn again');
      },
      /** What has the focus, once timers and two frames are over: its name or its words. */
      where: () => page.evaluate(async () => {
        await new Promise((r) => setTimeout(r, 0));
        for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
        const el = document.activeElement;
        if (el === document.body) return 'nowhere';
        return el.getAttribute('aria-label') ?? (el.querySelector('span') ?? el).textContent.trim();
      }),
      said: () => page.evaluate(() => window.said),
      close: async () => {
        assert.deepEqual(errors, []);
        await context.close();
      },
    };
  }

  /** Opened, then moved with `keys` to `place`: it stays there when drawn again once, then three times more. */
  async function stays(which, first, keys, place) {
    const p = await open(which);
    assert.equal(await p.where(), first, 'opening gives the focus to the same place as always');
    await p.press(...keys);
    assert.equal(await p.where(), place, 'the keys move it');
    await p.redraw();
    assert.equal(await p.where(), place, 'drawn again once');
    await p.redraw(3);
    assert.equal(await p.where(), place, 'drawn again three times more');
    return p;
  }

  const PIP = 'Open the full chat with Pip';
  test('Pip’s menu: on the second item the focus stays, and Enter does what it says', async () => {
    const p = await stays('pip', PIP, ['ArrowDown'], 'Stop peeking after updates');
    await p.press('Enter');
    await p.layer.waitFor({ state: 'detached' });
    assert.deepEqual(await p.said(), [], 'the full chat did not open');
    await p.page.locator('[data-pip-menu-button]').press('Enter');
    await p.page.getByRole('menuitemcheckbox', { name: 'Peek after updates again' }).waitFor();
    await p.close();
  });

  test('Pip’s menu: on the last item the focus stays, and Enter does what it says', async () => {
    const p = await stays('pip', PIP, ['ArrowUp'], 'Remove Pip…');
    await p.press('Enter');
    await p.page.getByRole('alertdialog', { name: 'Remove Pip?' }).waitFor();
    assert.deepEqual(await p.said(), [], 'the full chat did not open');
    await p.close();
  });

  const NOTE = 'Open where it happened';
  test('a note’s menu: on the second item the focus stays, and Enter does what it says', async () => {
    const p = await stays('notes', NOTE, ['Tab'], 'Copy text');
    await p.press('Enter');
    await p.layer.waitFor({ state: 'detached' });
    await p.page.locator('[data-notes-said]').filter({ hasText: /Cop/ }).waitFor({ state: 'attached' });
    assert.deepEqual(await p.said(), [], 'the chat did not open');
    await p.close();
  });

  test('a note’s menu: on the last item the focus stays, and Enter does what it says', async () => {
    const p = await stays('notes', NOTE, ['Tab', 'Tab'], 'Delete');
    await p.press('Enter');
    await p.page.getByRole('group', { name: 'Delete this note?' }).waitFor();
    assert.deepEqual(await p.said(), [], 'the chat did not open');
    await p.close();
  });

  const TITLE = 'Where do I find my calendar link?';
  test('the calendar sheet: on the second app the focus stays, and its steps are shown', async () => {
    const p = await stays('life', TITLE, ['Tab', 'Tab', 'ArrowRight'], 'iCloud');
    await p.press('Enter');
    assert.equal(await p.page.getByRole('tab', { selected: true }).textContent(), 'iCloud');
    await p.close();
  });

  test('the calendar sheet: on the last button the focus stays, and Enter closes the sheet', async () => {
    const p = await stays('life', TITLE, ['Shift+Tab'], 'Got it');
    await p.press('Enter');
    await p.layer.waitFor({ state: 'detached' });
    assert.equal(await p.where(), TITLE, 'back on the button that opened it, which has the same words');
    assert.ok(await p.page.evaluate(() => document.activeElement.matches('[data-calendar-help-open]')));
    await p.close();
  });

  test('the calendar sheet: the button that opened it gets the focus back once, when the sheet closes', async () => {
    const p = await open('life');
    await p.page.evaluate(() => {
      window.back = 0;
      document.querySelector('[data-calendar-help-open]').addEventListener('focus', () => window.back++);
    });
    await p.redraw(3);
    assert.equal(await p.page.evaluate(() => window.back), 0, 'not while it is open');
    await p.press('Escape');
    await p.layer.waitFor({ state: 'detached' });
    assert.equal(await p.page.evaluate(() => window.back), 1);
    await p.close();
  });

  // What already worked, and has to go on working when the menu was drawn again.
  for (const [which, name, back] of [['pip', 'Pip’s menu', 'Pip menu'], ['notes', 'a note’s menu', 'More actions for this note'], ['life', 'the calendar sheet', TITLE]]) {
    test(`${name}: Escape closes it after a new drawing, and the focus goes where it always went`, async () => {
      for (const times of [0, 1, 3]) {
        const p = await open(which);
        await p.redraw(times);
        await p.press('Escape');
        await p.layer.waitFor({ state: 'detached' });
        assert.equal(await p.where(), back, `drawn again ${times} times`);
        if (which === 'pip') assert.equal(await p.page.locator('[data-guide-panel]').count(), 1, 'Escape closes the menu, not Pip’s panel');
        await p.close();
      }
    });

    test(`${name}: a click outside closes it after a new drawing`, async () => {
      for (const times of [0, 1, 3]) {
        const p = await open(which);
        await p.redraw(times);
        // The sheet covers the page: a click beside it lands on its backdrop.
        await p.page.mouse.click(...(await p.page.locator('#outside').evaluate((el) => { const r = el.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })));
        await p.layer.waitFor({ state: 'detached' });
        assert.equal(await p.where(), which === 'life' ? back : 'Somewhere else', `drawn again ${times} times`);
        await p.close();
      }
    });
  }

  test('the calendar sheet: Tab stays inside after a new drawing', async () => {
    const p = await open('life');
    await p.redraw(3);
    await p.page.getByRole('button', { name: 'Got it' }).focus();
    await p.press('Tab');
    assert.equal(await p.where(), 'Close', 'from the last to the first');
    await p.press('Shift+Tab');
    assert.equal(await p.where(), 'Got it', 'and back');
    await p.close();
  });

  test('Escape and a click outside use the newest onClose', async () => {
    for (const [which, how] of [['note', 'Escape'], ['note', 'click'], ['sheet', 'Escape'], ['sheet', 'click']]) {
      const p = await open(which);
      await p.redraw(3);
      if (how === 'Escape') await p.press('Escape');
      else await p.page.mouse.click(300, 700);
      await p.where();
      assert.deepEqual(await p.said(), ['closed by drawing 3'], `${which}, ${how}`);
      await p.close();
    }
  });
});
