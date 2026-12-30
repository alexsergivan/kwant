// rename-lets-the-first-tap-through: with Rename open and the phone's keyboard up, the first tap on Stop, Archive or Direct chat
// saves the name and presses the button, and after Enter or Escape the focus is on the pencil. The bar used to hide between press
// and release. jsdom has no taps and no layout, so this taps the real bar in a real browser; the keyboard is a screen 300 px lower.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { buildApp, findChrome } from './realApp.mjs';
import { loadBundled } from './bundle.mjs';

const root = fileURLToPath(new URL('..', import.meta.url)), fonts = `${root}src/assets/fonts/`;
const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const PHONES = [320, 390];

// The bar over an open thread, with a message box under it. window.log says what was asked for. Answers come
// a moment later, as from a server; with `slow` they wait for window.saved() and window.stopped().
const ENTRY = `
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { ThreadHeader } from './src/components/ThreadBar';
const root = createRoot(document.getElementById('root'));
let n = 0;
window.show = ({ badge, archived = false, nameFails, stopFails, slow }) => {
  window.log = [];
  const say = (what, error) => async (a) => { window.log.push(typeof a === 'string' || typeof a === 'boolean' ? what + ' ' + a : what); return error; };
  const answer = (error) => new Promise((r) => setTimeout(() => r(error), 5));
  const save = (title) => { window.log.push('name ' + title); return slow ? new Promise((r) => { window.saved = r; }) : answer(nameFails); };
  const stop = () => { window.log.push('stop'); return slow ? new Promise((r) => { window.stopped = r; }) : answer(stopFails); };
  flushSync(() => root.render(<div key={++n} className="kw-canvas h-screen w-screen text-zinc-100 font-sans">
    <ThreadHeader thread={{ id: 'th', title: 'Compare three venues for the summer party', kind: 'delegation', archived }} badge={badge} delegatedBy="Assistant" onBack={say('back')} onStop={stop} onArchive={say('archive')} onRename={save} />
    <div id="chat" style={{ height: 150 }}>chat</div>
    <textarea aria-label="Message" />
  </div>));
};
`;
const WORKING = { kind: 'working', label: 'Working' }, WAITING = { kind: 'waiting', label: 'Waiting for you' };

describe('rename lets the first tap through', { skip }, () => {
  let browser, page;
  const errors = [];
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    const app = await buildApp(ENTRY);
    page = await browser.newPage({ viewport: { width: 390, height: 800 }, hasTouch: true, isMobile: true, reducedMotion: 'reduce' });
    page.setDefaultTimeout(5000);
    page.on('pageerror', (e) => errors.push(e.message));
    await page.route('**/*', (route) => {
      const file = new URL(route.request().url()).pathname.split('/').pop();
      if (!file) return route.fulfill({ contentType: 'text/html', body: `<!doctype html><html data-theme="light"><meta name="viewport" content="width=device-width, initial-scale=1.0"><style>${app.css} * { transition: none !important; }</style><body><div id="root"></div></body></html>` });
      if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
      return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
    });
    await page.goto('http://localhost/');
    await page.addScriptTag({ content: app.js });
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(errors, []);
  });

  const bar = () => page.locator('[data-thread-header]');
  const settle = () => page.evaluate(() => new Promise((r) => setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(r)), 0)));
  /** Opens Rename, brings the keyboard up and types a new name. */
  const rename = async (width, what = {}, { keyboard = true, name = 'New name' } = {}) => {
    await page.setViewportSize({ width, height: 800 });
    await page.evaluate((w) => { document.activeElement?.blur(); window.show(w); }, { badge: WORKING, ...what });
    await page.getByRole('button', { name: 'Rename' }).tap();
    if (keyboard) await page.setViewportSize({ width, height: 500 });
    await page.getByLabel('Conversation name').fill(name);
    await settle();
  };
  /** One tap, at `part` of the way down (0.5 is the middle). */
  const tap = async (target, part = 0.5) => {
    const b = await target.boundingBox();
    await page.touchscreen.tap(b.x + b.width / 2, b.y + b.height * part);
    await settle();
  };
  const button = (name) => page.getByRole('button', { name, exact: true });
  const now = () => page.evaluate(() => ({ log: window.log, focus: document.activeElement.ariaLabel || document.activeElement.innerText.trim(), open: !!document.querySelector('[data-thread-header] input') }));

  for (const [name, asked, what] of [['Stop', 'stop'], ['Archive', 'archive true'], ['Unarchive', 'archive false', { archived: true, badge: null }], ['Direct chat', 'back']]) {
    test(`keyboard up: one tap on "${name}" saves the name and presses it`, async () => {
      for (const width of PHONES) {
        await rename(width, what);
        await tap(button(name));
        const { log, open } = await now();
        assert.deepEqual({ log, open }, { log: ['name New name', asked], open: false }, `${width} px`);
        assert.ok(await bar().isVisible(), `${width} px: the bar stays`);
      }
    });
  }

  for (const [key, log] of [['Enter', ['name New name']], ['Escape', []]]) {
    test(`keyboard up: after ${key} the focus is on the pencil`, async () => {
      for (const width of PHONES) {
        await rename(width);
        await page.keyboard.press(key);
        await settle();
        assert.deepEqual(await now(), { log, focus: 'Rename', open: false }, `${width} px`);
        assert.ok(await bar().isVisible(), `${width} px: the bar stays`);
      }
    });
  }

  test('no keyboard: a tap on the top or bottom edge of a button counts, also when the bar changes height as the field closes', async () => {
    for (const width of PHONES) for (const [name, asked] of [['Stop', 'stop'], ['Archive', 'archive true']]) for (const part of [0.08, 0.92]) {
      await rename(width, { badge: WAITING }, { keyboard: false });
      await tap(button(name), part);
      assert.deepEqual((await now()).log, ['name New name', asked], `${width} px, ${name} at ${part}`);
    }
  });

  test('keyboard up: a name that cannot be saved says so, and Stop still stops; when both fail, both say so', async () => {
    const NAME = "Couldn't rename it: network down", STOP = "Couldn't stop it: network down";
    for (const width of PHONES) for (const [what, lines] of [[{ nameFails: NAME }, [NAME]], [{ nameFails: NAME, stopFails: STOP }, [NAME, STOP]]]) {
      await rename(width, what);
      await tap(button('Stop'));
      assert.deepEqual((await now()).log, ['name New name', 'stop']);
      await page.getByRole('alert').nth(lines.length - 1).waitFor();
      assert.deepEqual(await page.getByRole('alert').allInnerTexts(), lines, `${width} px`);
      assert.match(await page.locator('h3').innerText(), /^Compare three venues/, 'the old name is back');
    }
  });

  test('keyboard up: a name saved before Stop is done does not wake Stop up for a second press', async () => {
    await rename(390, { slow: true });
    await tap(button('Stop'));
    await page.evaluate(() => window.saved());
    await settle();
    assert.ok(await button('Stopping…').isDisabled());
    await page.evaluate(() => window.stopped());
    await settle();
    assert.ok(await button('Stop').isEnabled());
  });

  test('guard: a tap outside saves the name and presses nothing', async () => {
    for (const width of PHONES) {
      await rename(width);
      await tap(page.locator('#chat'));
      const { log, open } = await now();
      assert.deepEqual({ log, open }, { log: ['name New name'], open: false }, `${width} px`);
      assert.ok(await bar().isVisible());
    }
  });

  test('guard: a tap into the message box saves the name and hides the bar while the keyboard is up', async () => {
    for (const width of PHONES) {
      await rename(width);
      await tap(page.getByLabel('Message'));
      assert.deepEqual(await now(), { log: ['name New name'], focus: 'Message', open: false }, `${width} px`);
      assert.equal(await bar().isVisible(), false, `${width} px: hidden while typing`);
      await page.setViewportSize({ width, height: 800 });
      await settle();
      assert.ok(await bar().isVisible(), `${width} px: back when the keyboard closes`);
    }
  });

  test('guard: after Rename the message box still hides the bar', async () => {
    await rename(390);
    await page.keyboard.press('Enter');
    await settle();
    await page.setViewportSize({ width: 390, height: 800 });
    await tap(page.getByLabel('Message'));
    await page.setViewportSize({ width: 390, height: 500 });
    await settle();
    assert.equal(await bar().isVisible(), false);
  });

  test('guard: a press that slides off a button presses nothing', async () => {
    await rename(390, {}, { keyboard: false });
    const b = await button('Stop').boundingBox();
    await page.mouse.move(b.x + 5, b.y + 5);
    await page.mouse.down();
    await page.mouse.move(100, 300);
    await page.mouse.up();
    await settle();
    assert.ok(!(await now()).log.includes('stop'));
  });
});

test('a name and Archive saved together: the later answer does not undo the other', async () => {
  const { upsertThread } = await loadBundled(`export { upsertThread } from './src/threads';`);
  const old = { id: 'th', title: 'Old', archived: false };
  const renamed = { ...old, title: 'New' }, archived = { ...old, archived: true }; // each answered before the other was saved
  const both = [{ id: 'th', title: 'New', archived: true }];
  const plain = (list) => list.map(({ id, title, archived }) => ({ id, title, archived }));
  assert.deepEqual(plain(upsertThread(upsertThread([old], archived, 'archived'), renamed, 'title')), both);
  assert.deepEqual(plain(upsertThread(upsertThread([old], renamed, 'title'), archived, 'archived')), both);
});

test('a name that cannot be saved after leaving the conversation is said in a toast', () => {
  const app = readFileSync(`${root}src/App.tsx`, 'utf8');
  assert.match(app, /if \(openThreadIdRef\.current !== t\.id\) return failToast\(err, \{ what: `rename “\$\{t\.title\}”`/);
});
