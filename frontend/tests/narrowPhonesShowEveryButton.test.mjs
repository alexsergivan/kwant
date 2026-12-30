// narrow-phones-show-every-button: on a phone the bar over an open thread shows the thread's name, its chip and every button,
// "Keep" beside "Remove?" on an AI account isn't cut off, and "Save Changes" stays inside Manage team. jsdom has no widths, so
// this measures the real components in a real browser with the app's own stylesheet, with a touch screen on phones (it makes
// the pencil 44 px).
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { buildPage, openPage } from './accountsPage.mjs';
import { buildApp, findChrome } from './realApp.mjs';

const root = fileURLToPath(new URL('..', import.meta.url)), fonts = `${root}src/assets/fonts/`;
const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const PHONES = [320, 360, 390];
const LONG = 'Compare three venues for the summer party and book the best';

// A thread's bar at the top of the page, or Manage team, whichever window.show() asks for.
const ENTRY = `
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { ThreadHeader } from './src/components/ThreadBar';
import { ManageTeamModal } from './src/components/ManageTeamModal';
const nope = async () => {}, noop = () => {};
const root = createRoot(document.getElementById('root'));
const kwants = [{ id: 'k1', name: 'Ada', title: 'Lead', avatar_sprite: 'cat' }], team = { id: 't1', name: 'helpers', lead_kwant_id: 'k1', member_kwants: ['k1'] };
let n = 0;
window.show = ({ title, badge, archived = false, error, manage }) => flushSync(() => root.render(<div key={++n} className="kw-canvas h-screen w-screen text-zinc-100 font-sans">
  {manage ? <ManageTeamModal isOpen team={team} kwants={kwants} onClose={noop} onUpdateTeam={nope} onDeleteTeam={nope} archivedChatId="c1" />
    : <ThreadHeader thread={{ id: 'th', title, kind: 'delegation', archived }} badge={badge} delegatedBy="Assistant" onBack={noop} onStop={async () => error} onArchive={nope} onRename={nope} />}
</div>));
`;
const WORKING = { kind: 'working', label: 'Working' };
const BARS = {
  working: { badge: WORKING }, waiting: { badge: { kind: 'waiting', label: 'Waiting for you' } }, queued: { badge: { kind: 'queued', label: 'Queued · #12' } },
  done: { badge: { kind: 'done', label: 'Done' } }, 'no chip': { badge: null }, archived: { badge: { kind: 'done', label: 'Done' }, archived: true },
};

/** What shows in a row: each part with its place, what sticks out of the row, what covers what, and how much of the name can be read. */
const read = (page, row) => page.locator(row).evaluate(async (row) => {
  await document.fonts.ready;
  const pad = getComputedStyle(row), r = row.getBoundingClientRect(), inside = [r.left + parseFloat(pad.paddingLeft), r.right - parseFloat(pad.paddingRight)];
  const parts = [...row.querySelectorAll('button, input, h3, h3 ~ span, p')].filter((e) => e.getBoundingClientRect().width || e.matches('h3')).map((e) => {
    const b = e.getBoundingClientRect();
    return { what: (e.innerText || e.ariaLabel || e.value || '').trim(), tag: e.tagName, left: b.left, right: b.right, top: b.top, bottom: b.bottom, height: b.height };
  });
  const out = parts.filter((p) => p.left < inside[0] - 0.5 || p.right > inside[1] + 0.5).map((p) => p.what);
  const covered = parts.flatMap((a, i) => parts.slice(i + 1).filter((b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5).map((b) => `${a.what} and ${b.what}`));
  const h3 = row.querySelector('h3'); let letters = null;
  if (h3) {
    const text = h3.firstChild, end = h3.getBoundingClientRect().right, short = h3.scrollWidth > h3.clientWidth, range = document.createRange();
    const dots = document.createElement('canvas').getContext('2d'); dots.font = getComputedStyle(h3).font;
    letters = 0;
    for (let i = 0; i < text.length; i++) { range.setStart(text, i); range.setEnd(text, i + 1); if (range.getBoundingClientRect().right <= end - (short ? dots.measureText('…').width : 0) + 0.5) letters++; else break; }
    if (!short) letters = text.length;
  }
  const cut = parts.filter((p) => p.left < r.left || p.right > r.right).map((p) => p.what); // past the row's own edge, not only into its padding
  return { parts, out, cut, covered, letters, height: r.height, sideways: document.documentElement.scrollWidth > innerWidth };
});
const clean = (r, at) => assert.deepEqual({ out: r.out, covered: r.covered, sideways: r.sideways }, { out: [], covered: [], sideways: false }, at);
const part = (r, what) => r.parts.find((p) => p.what === what);
const sameLine = (a, b) => a.top < b.bottom && b.top < a.bottom;

describe('narrow phones show every button', { skip }, () => {
  let browser, page, phone, desk, accounts;
  const errors = [];
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when a build fails
    const [app, list] = await Promise.all([buildApp(ENTRY), buildPage()]);
    accounts = await openPage(browser, list, { width: 390, touch: true });
    [phone, desk] = await Promise.all([true, false].map((hasTouch) => open(app, hasTouch)));
  });
  const open = async (app, hasTouch) => {
    const page = await browser.newPage({ viewport: { width: 390, height: 800 }, hasTouch, reducedMotion: 'reduce' });
    page.on('pageerror', (e) => errors.push(e.message));
    await page.route('**/*', (route) => {
      const file = new URL(route.request().url()).pathname.split('/').pop();
      if (!file) return route.fulfill({ contentType: 'text/html', body: `<!doctype html><html data-theme="light"><style>${app.css} * { transition: none !important; }</style><body><div id="root"></div></body></html>` });
      if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
      return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
    });
    await page.goto('http://localhost/');
    await page.addScriptTag({ content: app.js });
    assert.equal(await page.evaluate(() => matchMedia('(pointer: coarse)').matches), hasTouch);
    return page;
  };
  after(async () => {
    const all = [...errors, ...(accounts?.errors ?? [])];
    await browser?.close();
    assert.deepEqual(all, []);
  });
  const show = async (width, what, height = 800, text = '', mouse = false) => {
    page = width < 640 && !mouse ? phone : desk;
    await page.setViewportSize({ width, height });
    await page.evaluate(([w, size]) => { document.documentElement.style.fontSize = size; window.show(w); }, [what, text]);
  };
  const bar = async (width, state, title = LONG) => {
    await show(width, { title, ...BARS[state] });
    return read(page, '[data-thread-header]');
  };

  for (const width of PHONES) {
    test(`thread bar, ${width} px: the name can be read, and nothing covers anything or sticks out`, async (t) => {
      for (const state of Object.keys(BARS)) {
        const r = await bar(width, state);
        t.diagnostic(`${state}: ${r.letters} letters, ${r.height} px high`);
        clean(r, state);
        assert.ok(r.letters >= 8, `${state}: only ${r.letters} letters of the name show`);
      }
    });
  }

  test('thread bar, phone: nothing moves when the work ends and Stop goes away', async () => {
    for (const width of PHONES) {
      const [busy, idle] = [await bar(width, 'working'), await bar(width, 'done')];
      assert.equal(busy.height, idle.height, `${width} px`);
      if (width === 320) assert.ok(busy.height <= 112, `the chip isn't beside the name: ${busy.height} px high`);
      for (const what of ['Direct chat', 'Archive']) assert.deepEqual(part(busy, what), part(idle, what), `${width} px: ${what}`);
    }
  });

  test('phone, text at 200 %: every button of the thread bar and Manage team is whole', async () => {
    for (const width of PHONES) {
      await show(width, { title: LONG, ...BARS.working }, 800, '200%');
      const top = await read(page, '[data-thread-header]');
      await show(width, { manage: true }, 800, '200%');
      const foot = await read(page, '[data-form-footer]');
      for (const [what, r] of Object.entries({ top, foot })) assert.deepEqual([r.cut, r.covered], [[], []], `${width} px, ${what}`);
    }
  });

  test('thread bar, phone: a short name keeps its pencil beside it', async () => {
    for (const width of PHONES) {
      const r = await bar(width, 'working', 'Venues');
      assert.equal(r.letters, 6);
      assert.ok(part(r, 'Rename').left - part(r, 'Venues').right <= 9, `${width} px: ${part(r, 'Rename').left - part(r, 'Venues').right} px between them`);
    }
  });

  test('thread bar, phone: Rename has a field wide enough to type in', async () => {
    for (const width of PHONES) for (const state of ['working', 'waiting']) {
      await bar(width, state);
      await page.getByRole('button', { name: 'Rename' }).click();
      const r = await read(page, '[data-thread-header]'), field = r.parts.find((p) => p.tag === 'INPUT');
      clean(r, `${width} px, ${state}`);
      assert.ok(field.right - field.left >= 80, `${width} px, ${state}: ${field.right - field.left} px wide`);
    }
  });

  test('thread bar, phone: an error has its own line under the buttons', async () => {
    for (const width of PHONES) {
      await show(width, { title: LONG, badge: WORKING, error: "Couldn't stop it. Try again in a moment." });
      await page.getByRole('button', { name: 'Stop' }).click();
      await page.getByRole('alert').waitFor();
      const r = await read(page, '[data-thread-header]');
      clean(r, `${width} px`);
      assert.ok(r.parts.find((p) => p.tag === 'P').top >= part(r, 'Stop').bottom, `${width} px`);
    }
  });

  test('guard: thread bar: Tab goes through it in the order it is read, on a phone and on a wide screen', async () => {
    for (const width of [...PHONES, 640, 1440]) {
      await bar(width, 'working');
      const seen = [];
      for (let i = 0; i < 4; i++) {
        await page.keyboard.press('Tab');
        seen.push(await page.evaluate(() => { const e = document.activeElement, b = e.getBoundingClientRect(); return { what: e.innerText.trim() || e.ariaLabel, middle: b.top + b.height / 2, left: b.left }; }));
      }
      assert.deepEqual(seen.map((s) => s.what), ['Direct chat', 'Rename', 'Stop', 'Archive'], `${width} px`);
      for (const [i, s] of seen.slice(1).entries()) assert.ok(s.middle > seen[i].middle + 9 || (Math.abs(s.middle - seen[i].middle) <= 9 && s.left > seen[i].left), `${width} px: ${s.what} comes after ${seen[i].what}`);
    }
  });

  for (const width of PHONES) {
    test(`AI account, ${width} px: "Remove?", Remove and Keep are whole and on one line`, async () => {
      await accounts.setViewportSize({ width, height: 900 });
      for (const open of await accounts.getByRole('button', { name: 'Keep', exact: true }).all()) await open.click(); // left by a test that failed
      const buttons = accounts.getByRole('button', { name: /^Remove (?!key)/ });
      const names = await buttons.evaluateAll((all) => all.map((b) => b.ariaLabel));
      assert.ok(names.length >= 4, `only ${names.length} accounts can be removed`);
      for (const name of names) {
        await accounts.getByRole('button', { name, exact: true }).click();
        const keep = accounts.getByRole('button', { name: 'Keep', exact: true });
        const r = await keep.evaluate((keep) => {
          let row = keep.parentElement; while (!/gap-x-2/.test(row.className)) row = row.parentElement; // the account's row of buttons
          const R = row.getBoundingClientRect(), box = (e) => { const b = e.getBoundingClientRect(); return { left: b.left - R.left, right: R.right - b.right, top: b.top, bottom: b.bottom }; };
          return { keep: box(keep), remove: box(keep.previousElementSibling), ask: box(keep.previousElementSibling.previousElementSibling), width: R.width };
        });
        for (const [what, b] of Object.entries({ keep: r.keep, remove: r.remove, ask: r.ask })) assert.ok(b.left >= -0.5 && b.right >= -0.5, `${name}, ${what}: ${Math.round(-Math.min(b.left, b.right))} px stick out of ${r.width}`);
        assert.ok(Math.abs(r.keep.right) <= 1, `${name}: Keep ends ${r.keep.right} px before the right edge`);
        assert.ok(sameLine(r.ask, r.remove) && sameLine(r.remove, r.keep), name);
        await keep.click();
      }
    });
  }

  const footer = async (width, sure, mouse) => {
    await show(width, { manage: true }, 600, '', mouse); // low enough that the form scrolls under its footer
    if (sure) await page.getByRole('button', { name: 'Delete Team' }).click();
    return read(page, '[data-form-footer]');
  };
  for (const width of PHONES) {
    test(`Manage team, ${width} px: "Save Changes" stays inside, beside "Cancel", and the footer at the bottom`, async () => {
      for (const sure of [false, true]) {
        const r = await footer(width, sure), at = sure ? 'Confirm Delete?' : 'Delete Team', save = part(r, 'Save Changes');
        clean(r, at);
        assert.ok(part(r, at).height < 45, `${at} stands on two lines`);
        assert.ok(sameLine(save, part(r, 'Cancel')), at);
        assert.ok(save.right >= width - 40, `${at}: "Save Changes" ends ${width - save.right} px before the edge`);
        const gap = await page.locator('[data-form-footer]').evaluate((f) => { let box = f.parentElement; while (!/auto|scroll/.test(getComputedStyle(box).overflowY)) box = box.parentElement; return box.getBoundingClientRect().bottom - f.getBoundingClientRect().bottom; });
        assert.ok(gap <= 17, `${at}: the footer ends ${gap} px above the bottom`); // the panel's own padding
      }
    });
  }

  test('Manage team, phone: "Cancel" is as tall as the button beside it, with a mouse too', async () => {
    for (const width of PHONES) for (const mouse of [false, true]) for (const sure of [false, true]) assert.ok(part(await footer(width, sure, mouse), 'Cancel').height >= 44, `${width} px, ${mouse ? 'mouse' : 'touch'}`);
  });

  test('guard: from 640 px up the bar and the footer are one line, and "Cancel" stays low', async () => {
    for (const width of [640, 1440]) {
      for (const state of Object.keys(BARS)) {
        const r = await bar(width, state);
        clean(r, state);
        for (const p of r.parts) assert.ok(sameLine(p, part(r, 'Direct chat')), `${width} px, ${state}: ${p.what}`);
      }
      const r = await footer(width, true);
      clean(r, `${width} px`);
      assert.ok(sameLine(part(r, 'Confirm Delete?'), part(r, 'Save Changes')));
      assert.equal(Math.round(part(r, 'Cancel').height), 28, `${width} px`);
    }
  });
});
