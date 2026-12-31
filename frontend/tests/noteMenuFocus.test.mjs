// a-menu-item-that-goes-passes-the-focus-on: a tool note's "⋯" menu on a computer and its sheet on a phone give the focus
// back to "⋯", and when the line with the focus goes while they are open, the line in its place takes it. The real
// section in a real browser, with a made-up server whose notes a test can change.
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
import { ToolNotesSection } from './src/components/ToolNotesSection';
const now = Date.parse('2026-11-10T15:00:00Z');
const note = (i) => ({ id: 'tn_' + i, tool: 'tool' + i, connection: 'github', builtin: false, removed: false, kind: 'broke', state: 'open', text: 'Note ' + i, bot_text: 'x', edited_by_person: false, written_by_person: false, count: 1, bots: [{ id: 'k1', name: 'Pixel' }], created_at: '2026-11-08T10:00:00Z', last_at: '2026-11-10T14:02:00Z', updated_at: null, fixed_at: null, purge_at: null, where: { channel_id: null, direct_kwant_id: 'k1', thread_id: null, message_id: 'm9' } });
window.notes = [note(1), note(2)];
window.went = 0;
window.focused = []; // every "⋯" that got the focus, also for a moment
addEventListener('focusin', (e) => e.target.matches('[aria-label^="More actions"]') && window.focused.push(e.target.closest('[data-note]').dataset.note));
const never = () => new Promise(() => {});
const list = () => ({ notes: window.notes.map((n) => ({ ...n })), counts: { all: 2, broke: 2, tip: 0, missing: 0, fixed: 0 } });
// The section reads its list again when it is given another api.
const api = () => ({ list: async () => { window.reads = (window.reads ?? 0) + 1; return list(); }, add: never, update: never, remove: never });
function Page() {
  const [a, set] = useState(api);
  window.reread = () => flushSync(() => set(api()));
  return <div><input aria-label="A text field" /><p id="plain">Plain words</p><ToolNotesSection api={a} initialList={list()} now={now} phone={location.hash === '#phone'} onOpenWhere={() => window.went++} /></div>;
}
createRoot(document.getElementById('root')).render(<Page />);
`;

const WHERE = 'Open where it happened', MORE = 'More actions for this note';

describe('a tool note’s menu passes the focus on', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [built, browser] = await Promise.all([buildApp(ENTRY), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** The page with the first note's menu (or, on a phone, its sheet) opened from the keyboard. */
  async function open(kind = 'computer') {
    const context = await browser.newContext({ viewport: kind === 'phone' ? { width: 390, height: 844 } : { width: 1200, height: 900 }, reducedMotion: 'reduce', locale: 'en-US' });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await page.route('**/*', (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: built.js });
      if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: built.css });
      return route.fulfill({ contentType: 'text/html', body: '<!doctype html><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/app.js"></script>' });
    });
    await page.goto(`http://localhost/#${kind}`);
    const layer = page.locator('[role="menu"], [data-note-sheet]');
    const p = {
      page, layer,
      more: (i) => page.locator(`[data-note="tn_${i}"]`).getByRole('button', { name: MORE }),
      line: (name) => layer.getByText(name, { exact: true }),
      press: async (...keys) => { for (const k of keys) await page.keyboard.press(k); },
      closed: () => layer.waitFor({ state: 'detached' }),
      /** What has the focus, once timers and two frames are over: its words, and the note it is in. */
      where: () => page.evaluate(async () => {
        await new Promise((r) => setTimeout(r, 0));
        for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
        const el = document.activeElement;
        if (el === document.body) return 'nowhere';
        const note = el.closest('[data-note]')?.dataset.note.slice(3);
        return (el.getAttribute('aria-label') ?? el.textContent.trim()) + (note ? `, note ${note}` : '');
      }),
      /** The first note changes on the server, and the page reads the list again. */
      reread: async (change = {}) => {
        await page.evaluate(async (change) => {
          Object.assign(window.notes[0], change);
          const from = window.reads ?? 0;
          window.reread();
          while ((window.reads ?? 0) === from) await new Promise((r) => setTimeout(r, 5));
          await new Promise((r) => setTimeout(r, 30));
        }, change);
      },
      close: async () => {
        assert.deepEqual(errors, []);
        await context.close();
      },
    };
    await p.more(1).press('Enter');
    await layer.waitFor();
    await p.where();
    await page.evaluate(() => { window.focused = []; });
    return p;
  }

  const back = `${MORE}, note 1`;

  test('Escape gives the focus back to “⋯”, and Enter opens the menu again', async () => {
    const p = await open();
    await p.press('Escape');
    await p.closed();
    assert.equal(await p.where(), back);
    await p.press('Enter');
    await p.layer.waitFor();
    assert.equal(await p.where(), `${WHERE}, note 1`);
    await p.close();
  });

  test('“Copy text” copies and gives the focus back to “⋯”', async () => {
    const p = await open();
    await p.line('Copy text').press('Enter');
    await p.closed();
    await p.page.locator('[data-notes-said]').filter({ hasText: /Cop/ }).waitFor({ state: 'attached' });
    assert.equal(await p.where(), back);
    await p.close();
  });

  test('“Open where it happened” goes there once, and leaves the focus on “⋯” while the page stays', async () => {
    const p = await open();
    await p.line(WHERE).press('Enter');
    await p.closed();
    assert.equal(await p.page.evaluate(() => window.went), 1);
    assert.equal(await p.where(), back);
    await p.close();
  });

  for (const kind of ['computer', 'phone']) {
    test(`${kind}: “Delete” asks with the focus on Cancel, and Cancel gives it back to “⋯”`, async () => {
      const p = await open(kind);
      await p.line('Delete').press('Enter');
      await p.closed();
      assert.equal(await p.where(), 'Cancel, note 1');
      await p.press('Enter');
      await p.page.getByRole('group', { name: 'Delete this note?' }).waitFor({ state: 'detached' });
      assert.equal(await p.where(), back);
      await p.close();
    });
  }

  test('two notes, one menu after the other: each gives the focus back to its own “⋯”', async () => {
    const p = await open();
    await p.press('Escape');
    await p.closed();
    assert.equal(await p.where(), back);
    await p.more(2).press('Enter');
    await p.layer.waitFor();
    await p.press('Escape');
    await p.closed();
    assert.equal(await p.where(), `${MORE}, note 2`);
    // And with the mouse from one open menu straight to the other. Upwards: a menu covers the “⋯” below it.
    await p.more(2).click();
    await p.page.getByRole('menu', { name: 'Actions for tool2' }).waitFor();
    await p.more(1).click();
    await p.page.getByRole('menu', { name: 'Actions for tool1' }).waitFor();
    assert.equal(await p.layer.count(), 1);
    assert.equal(await p.where(), `${WHERE}, note 1`);
    await p.press('Escape');
    await p.closed();
    assert.equal(await p.where(), back);
    await p.close();
  });

  test('computer: the line with the focus goes, and “Copy text” takes its place', async () => {
    const p = await open();
    assert.equal(await p.where(), `${WHERE}, note 1`);
    await p.reread({ where: null });
    assert.equal(await p.line(WHERE).count(), 0);
    assert.equal(await p.where(), 'Copy text, note 1');
    await p.press('Escape');
    await p.closed();
    assert.equal(await p.where(), back);
    await p.close();
  });

  test('phone: the line with the focus goes, and the next one takes its place', async () => {
    for (const [line, change, next] of [[WHERE, { where: null }, 'Delete'], ['Edit', { state: 'fixed' }, WHERE]]) {
      const p = await open('phone');
      await p.line(line).focus();
      await p.reread(change);
      assert.equal(await p.line(line).count(), 0);
      assert.equal(await p.where(), `${next}, note 1`, `after “${line}”`);
      await p.close();
    }
  });

  // What must not change.
  test('a click into a text field closes the menu, and the focus stays in the field', async () => {
    const p = await open();
    await p.page.getByLabel('A text field').click();
    await p.closed();
    assert.equal(await p.where(), 'A text field');
    await p.press('h', 'i');
    assert.equal(await p.page.getByLabel('A text field').inputValue(), 'hi');
    assert.deepEqual(await p.page.evaluate(() => window.focused), [], '“⋯” had it not even for a moment');
    await p.close();
  });

  test('a click on plain words closes the menu, and “⋯” does not take the focus', async () => {
    const p = await open();
    await p.page.locator('#plain').click();
    await p.closed();
    assert.equal(await p.where(), 'nowhere');
    assert.deepEqual(await p.page.evaluate(() => window.focused), []);
    await p.close();
  });

  test('Escape after the person moved on with Tab closes the menu and leaves the focus there', async () => {
    const p = await open();
    await p.press('Tab', 'Tab', 'Tab');
    const there = await p.where();
    assert.equal(there, 'Mark fixed, note 2');
    await p.press('Escape');
    await p.closed();
    assert.equal(await p.where(), there);
    await p.close();
  });

  for (const kind of ['computer', 'phone']) {
    test(`${kind}: the list read again leaves the focus on a line that is still there`, async () => {
      const p = await open(kind);
      const place = await p.page.evaluate(() => window.notes[0].where);
      for (const line of kind === 'phone' ? ['Mark fixed', 'Edit', WHERE, 'Delete'] : [WHERE, 'Copy text', 'Delete']) {
        await p.line(line).focus();
        await p.reread({ text: 'New words' });
        assert.equal(await p.where(), `${line}, note 1`);
        if (line !== WHERE) {
          await p.reread({ where: null });
          assert.equal(await p.line(WHERE).count(), 0);
          assert.equal(await p.where(), `${line}, note 1`, 'another line went');
          await p.reread({ where: place });
          assert.equal(await p.line(WHERE).count(), 1);
          assert.equal(await p.where(), `${line}, note 1`, 'and came back');
        }
      }
      await p.close();
    });
  }

  test('phone: Escape, a tap beside the sheet, and Edit then Escape go back to “⋯”', async () => {
    for (const how of [(p) => p.press('Escape'), (p) => p.page.mouse.click(180, 20), async (p) => { await p.line('Edit').press('Enter'); await p.closed(); await p.press('Escape'); }]) {
      const p = await open('phone');
      await how(p);
      await p.closed();
      assert.equal(await p.where(), back);
      await p.close();
    }
  });
});
