// The Routines page's add box keeps its words when a phone is turned or the window crosses 768 px. A phone and a wide
// window draw the page in different places, so only the whole app (Shell, as main.tsx starts it) in a real browser shows it.
import { after, afterEach, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chromium } from 'playwright-core';
import { buildApp, findChrome, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const ENTRY = `
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './src/Shell';
window.EventSource = class { constructor() { this.readyState = 0; setTimeout(() => { this.readyState = 1; this.onopen?.(new Event('open')); }, 0); } addEventListener() {} removeEventListener() {} close() {} };
const app = <App />;
createRoot(document.getElementById('root')).render(new URLSearchParams(location.search).has('strict') ? <StrictMode>{app}</StrictMode> : app);
`;
const space = (id, name, sort) => ({ id, name, icon: '', color: '', sort, is_default: !sort, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 5, ready_accounts: 1, unread: 0 } });
const api = server({ turns: [], more: { '/api/spaces': [space('spc_default', 'Home', 0), space('spc_shop', 'Shop', 1)], '/api/routines': [] } });
const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
const WORDS = 'every Monday at 9 sum up the week';
const PHONE = { width: 390, height: 844 }, TURNED = { width: 844, height: 390 };

describe('the add box on the Routines page', { skip }, () => {
  let browser, app, page;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    app = await buildApp(ENTRY);
  });
  after(() => browser?.close());
  afterEach(async () => {
    const errors = page?.errors;
    await page?.context().close();
    page = null;
    assert.deepEqual(errors, []);
  });

  const box = () => page.locator('[data-routine-add-row] input');
  const form = () => page.getByRole('form', { name: 'New routine' });
  const inBox = () => box().evaluate((e) => ({ text: e.value, focused: e === document.activeElement, selection: [e.selectionStart, e.selectionEnd] }));
  async function open(viewport, query = '') {
    const context = await browser.newContext({ viewport, hasTouch: viewport.width < 768, reducedMotion: 'reduce', timezoneId: 'UTC', locale: 'en-US' });
    page = await context.newPage();
    page.errors = [];
    page.on('pageerror', (e) => page.errors.push(e.message));
    await page.route('**/*', (route) => {
      const path = new URL(route.request().url()).pathname;
      if (route.request().isNavigationRequest()) return route.fulfill({ contentType: 'text/html', body: html });
      if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: app.js });
      if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: app.css });
      if (api[path]) return route.fulfill({ contentType: 'application/json', body: JSON.stringify(api[path]) });
      return route.fulfill({ status: 404, contentType: 'application/json', body: '{"error":"not found"}' });
    });
    await page.goto(`http://localhost/s/spc_default/routines${query}`, { waitUntil: 'commit' });
    await box().waitFor();
  }
  /** Turns the phone, or resizes the window, and waits until the app drew the page for that width. */
  async function resize(viewport) {
    await page.setViewportSize(viewport);
    await page.locator('[data-phone-top], [aria-label="Back to Pinned"]').first().waitFor({ state: viewport.width < 768 ? 'visible' : 'detached' });
    await box().waitFor();
  }

  for (const [name, from, to, query] of [
    ['a phone turned to its side and back', PHONE, TURNED],
    ['a window made narrower than 768 px and wide again', { width: 1280, height: 800 }, { width: 700, height: 800 }],
    ['a phone turned to its side and back, in strict mode', PHONE, TURNED, '?strict'],
  ]) {
    test(`${name}: the words stay`, async () => {
      await open(from, query);
      await box().fill(WORDS);
      await resize(to);
      assert.equal(await box().inputValue(), WORDS, 'after the first turn');
      await resize(from);
      assert.equal(await box().inputValue(), WORDS, 'after turning back');
    });
  }

  test('the box keeps the focus and what was selected in it, so typing goes on where it was', async () => {
    await open(PHONE);
    await box().fill(WORDS);
    await box().evaluate((e) => e.setSelectionRange(6, 12));
    await resize(TURNED);
    assert.deepEqual(await inBox(), { text: WORDS, focused: true, selection: [6, 12] });
    await page.keyboard.type('Friday');
    await resize(PHONE);
    assert.deepEqual(await inBox(), { text: 'every Friday at 9 sum up the week', focused: true, selection: [12, 12] });
  });

  test('guard: a box without the focus doesn’t take it', async () => {
    await open(PHONE);
    await box().fill(WORDS);
    await box().blur();
    await resize(TURNED);
    assert.equal((await inBox()).focused, false);
  });

  test('guard: another space starts with an empty box', async () => {
    await open({ width: 1280, height: 800 });
    await box().fill(WORDS);
    await page.getByRole('button', { name: /^Shop/ }).first().click();
    await page.waitForURL(/\/s\/spc_shop/);
    await page.locator('[data-routines-row]').click();
    await box().waitFor();
    assert.equal(await box().inputValue(), '');
  });

  test('guard: leaving the page and coming back starts with an empty box, also after a turn', async () => {
    await open(PHONE);
    await box().fill(WORDS);
    await page.getByRole('button', { name: 'Back to Pinned' }).click();
    await box().waitFor({ state: 'detached' });
    await page.goBack();
    await box().waitFor();
    assert.equal(await box().inputValue(), '');
    await box().fill(WORDS);
    await resize(TURNED);
    await page.locator('[data-routines-page]').waitFor();
    await page.goBack();
    await box().waitFor({ state: 'detached' });
    await page.goForward();
    await box().waitFor();
    assert.equal(await box().inputValue(), '');
  });

  test('guard: Enter opens New routine with the words, and saving it empties the box', async () => {
    await open(PHONE);
    await box().fill(WORDS);
    await box().press('Enter');
    assert.equal(await form().getByLabel('What to do').inputValue(), WORDS);
    await form().getByLabel('Name').fill('Week in short');
    await form().getByLabel('Name').press('Enter');
    await box().waitFor();
    assert.equal(await box().inputValue(), '');
    await resize(TURNED);
    assert.equal(await box().inputValue(), '');
  });
});
