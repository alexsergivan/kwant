// The app and its other full-window screens fill the window in the first frame after a resize, also with Reduce motion on.
// jsdom draws no frames, so this runs the real ones in a real browser. Nothing depends on the computer's speed: the box is
// read in the same frame as the resize event.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chromium } from 'playwright-core';
import { findChrome, server } from './realApp.mjs';
import { buildPage } from './routinesPage.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const ENTRY = `
import { createRoot } from 'react-dom/client';
import { App } from './src/Shell';
import { applyAppearance } from './src/appearance';
import { trackAppHeight } from './src/pwa';
import { AuthGate } from './src/components/AuthGate';
import { SandboxViewer } from './src/components/SandboxViewer';
window.EventSource = class { constructor() { this.readyState = 0; } addEventListener() {} removeEventListener() {} close() {} };
applyAppearance();
trackAppHeight();
createRoot(document.getElementById('root')).render({
  app: <App />, start: <App />, signIn: <AuthGate>in</AuthGate>, sandbox: <SandboxViewer teamId="studio" />,
}[new URLSearchParams(location.search).get('screen')]);
`;
const SPACE = { id: 'spc_default', name: 'Home', icon: '', color: '', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 5, ready_accounts: 1, unread: 0 } };
const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8')
  .replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');

/** Every screen that is as large as the window: what the made-up server answers and what shows that it is open. */
const SCREENS = {
  app: { api: { ...server(), '/api/spaces': [SPACE] }, shows: '[data-chat-header]' },
  start: { api: {}, shows: 'text=Try again' },
  signIn: { api: { '/api/auth/status': { auth_required: true, authenticated: false } }, shows: 'button' },
  sandbox: { api: {}, shows: 'button' },
};

async function openScreen(browser, { js, css }, screen, reducedMotion) {
  const { api, shows } = SCREENS[screen];
  const page = await (await browser.newContext({ viewport: { width: 600, height: 800 }, reducedMotion })).newPage();
  page.errors = [];
  page.on('pageerror', (e) => page.errors.push(e.message));
  await page.route('**/*', (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
    if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: js });
    if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: css });
    return route.fulfill({ status: api[path] ? 200 : 404, contentType: 'application/json', body: JSON.stringify(api[path] ?? { error: 'not found' }) });
  });
  await page.goto(`http://localhost/?screen=${screen}`, { waitUntil: 'commit' });
  await page.locator('#root > .w-screen').locator(shows).first().waitFor();
  return page;
}

/** Resizes the window and reads the screen's box in the first frame that has the new size. */
async function firstFrame(page, width, height) {
  await page.evaluate(([w, h]) => {
    window.firstFrame = new Promise((done) => {
      const resized = () => {
        if (innerWidth !== w || innerHeight !== h) return;
        removeEventListener('resize', resized);
        // A frame's callbacks run after its resize events, so this is still the same frame.
        requestAnimationFrame(() => {
          const box = document.querySelector('#root > .w-screen').getBoundingClientRect();
          done([box.width, box.height]);
        });
      };
      addEventListener('resize', resized);
    });
  }, [width, height]);
  await page.setViewportSize({ width, height });
  return page.evaluate(() => window.firstFrame);
}

/** A phone's keyboard opens and closes. It changes only --kwnt-app-height (trackAppHeight in src/pwa.ts), so this sets that
 *  and reads the height at once. */
const keyboard = (page) => page.evaluate(() => [500, 844].map((h) => {
  document.documentElement.style.setProperty('--kwnt-app-height', `${h}px`);
  return document.querySelector('#root > .w-screen').getBoundingClientRect().height;
}));

describe('the first frame after a resize', { skip, timeout: 120000 }, () => {
  let browser, built;
  const errors = [];
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [built, browser] = await Promise.all([buildPage(ENTRY), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(errors, []);
  });

  const CASES = [...Object.keys(SCREENS).map((screen) => [screen, 'reduce']), ['app', 'no-preference']];
  for (const [screen, motion] of CASES) {
    test(`${screen}, Reduce motion ${motion === 'reduce' ? 'on' : 'off'}: as large as the window`, async () => {
      const page = await openScreen(browser, built, screen, motion);
      assert.equal(await page.evaluate(() => document.documentElement.dataset.motion === 'reduce'), motion === 'reduce');
      for (const [width, height] of [[320, 800], [600, 900], [1280, 800], [390, 844]]) {
        assert.deepEqual(await firstFrame(page, width, height), [width, height], `${width} x ${height}`);
      }
      if (screen === 'app' || screen === 'start') assert.deepEqual(await keyboard(page), [500, 844], "the room a phone's keyboard leaves");
      errors.push(...page.errors);
      await page.context().close();
    });
  }
});
