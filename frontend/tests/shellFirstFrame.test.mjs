// The app and its other full-window screens fill the window in the first frame after a resize, also with Reduce motion on.
// jsdom draws no frames, so this runs the real ones in a real browser. Nothing depends on the computer's speed: the box is
// read in the same frame as the resize event.
// A chat at its newest message stays there when the phone is turned: its text wraps anew in that same frame.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chromium } from 'playwright-core';
import { NOW, findChrome, server } from './realApp.mjs';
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
const LONG = Array.from({ length: 40 }, (_, i) => ({
  id: `m${i}`, channel_id: 'ch1', direct_kwant_id: null, thread_id: null, sender_role: i % 2 ? 'kwant' : 'user', sender_id: i % 2 ? 'lead' : 'user',
  text: `Message ${i}. ${'The shop is in and the prices are set for the map. '.repeat(3)}`, created_at: new Date(NOW - (3000 - i * 60) * 1000).toISOString(), meta: null,
}));
const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8')
  .replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');

/** Every screen that is as large as the window: what the made-up server answers and what shows that it is open. */
const SCREENS = {
  app: { api: { ...server(), '/api/spaces': [SPACE] }, shows: '[data-chat-header]' },
  start: { api: {}, shows: 'text=Try again' },
  signIn: { api: { '/api/auth/status': { auth_required: true, authenticated: false } }, shows: 'button' },
  sandbox: { api: {}, shows: 'button' },
};
const HIT = { message_id: 'm8', channel_id: 'ch1', channel_name: 'general', kwant_id: null, author: 'You', snippet: '<mark>Message 8</mark>. The shop is in', created_at: LONG[8].created_at };
/** The app on a phone, which opens on its list of chats. #general is longer than any screen. */
const PHONE = {
  api: { ...SCREENS.app.api, '/api/channels/ch1/messages': LONG, '/api/search': [HIT] },
  shows: '[data-phone-search]',
};

async function openScreen(browser, { js, css }, screen, reducedMotion, { api, shows } = SCREENS[screen], more = {}) {
  const page = await (await browser.newContext({ viewport: { width: 600, height: 800 }, reducedMotion, ...more })).newPage();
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

const openPhone = (browser, built, motion, [width, height]) =>
  openScreen(browser, built, 'app', motion, PHONE, { viewport: { width, height }, hasTouch: true, isMobile: true });

/** Turns the phone, if asked to, waits until the chat has held still for 12 frames, and reads how far (px) its end is below what is shown. */
async function fromTheEnd(page, [width, height] = []) {
  if (width) await page.setViewportSize({ width, height });
  return page.evaluate(async (w) => {
    let last = '', same = 0;
    for (const until = performance.now() + 15000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const e = document.querySelector('.kw-chat-log');
      if (!e?.querySelector('[data-message-id="m39"]') || (w && innerWidth !== w)) continue;
      const now = [e.clientWidth, e.clientHeight, e.scrollHeight, e.scrollTop].join();
      same = now === last ? same + 1 : 0;
      last = now;
      if (same >= 12) return Math.round(e.scrollHeight - e.clientHeight - e.scrollTop);
    }
    throw new Error(`the chat never held still: ${last}`);
  }, width);
}

describe('the first frame after a resize', { skip, timeout: 180000, concurrency: 2 }, () => {
  let browser, built;
  const errors = [];
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    built = await buildPage(ENTRY);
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

  const PHONES = [[375, 667], [360, 740]];
  for (const motion of ['reduce', 'no-preference']) {
    const said = `Reduce motion ${motion === 'reduce' ? 'on' : 'off'}`;
    for (const [w, h] of PHONES) {
      test(`${w} x ${h}, ${said}: a turned phone keeps the newest message`, async () => {
        const page = await openPhone(browser, built, motion, [w, h]);
        await page.getByText('general').first().click();
        await fromTheEnd(page);
        assert.deepEqual([await fromTheEnd(page, [h, w]), await fromTheEnd(page, [w, h])], [0, 0], 'px from the end: turned, turned back');
        errors.push(...page.errors);
        await page.context().close();
      });
    }

    test(`${said}: someone who scrolls up while the phone turns stays there`, async () => {
      const page = await openPhone(browser, built, motion, [375, 667]);
      await page.getByText('general').first().click();
      await fromTheEnd(page);
      const touch = await page.context().newCDPSession(page);
      const finger = (type, y) => touch.send('Input.dispatchTouchEvent', { type, touchPoints: y ? [{ x: 180, y }] : [] });
      await finger('touchStart', 150);
      for (let y = 170; y <= 330; y += 20) await finger('touchMove', y);
      const turned = page.setViewportSize({ width: 667, height: 375 });
      await finger('touchEnd');
      await turned;
      const up = await fromTheEnd(page, [667, 375]);
      assert.ok(up > 80, `${up} px from the end`);
      errors.push(...page.errors);
      await page.context().close();
    });
  }

  test('someone who presses Tab while the chat changes size stays at what Tab went to', async () => {
    const page = await openScreen(browser, built, 'app', 'reduce', { api: PHONE.api, shows: '[data-chat-header]' }, { viewport: { width: 1280, height: 800 } });
    await page.getByText('general').first().click();
    assert.equal(await fromTheEnd(page), 0);
    // The focus far up in the chat, the view still at the newest message: Tab takes the view along to the next stop.
    await page.locator('[data-message-id="m20"]').evaluate((m) => m.focus({ preventScroll: true }));
    assert.equal(await fromTheEnd(page), 0, 'the focus alone moved nothing');
    // Narrower by 1 px in every frame, as when a panel opens beside the chat, from 10 frames before the Tab until 10 after it.
    await page.evaluate(() => new Promise((changing) => {
      const from = document.activeElement;
      let px = 0, after = 0;
      const step = () => {
        document.querySelector('#root > .w-screen').style.width = `${1280 - ++px}px`;
        if (document.activeElement !== from) after += 1;
        if (px === 10) changing();
        if (after < 10) requestAnimationFrame(step);
      };
      requestAnimationFrame(step);
    }));
    await page.keyboard.press('Tab');
    assert.ok(await page.evaluate(() => document.querySelector('.kw-chat-log').contains(document.activeElement)), 'Tab went to something in the chat');
    const up = await fromTheEnd(page);
    assert.ok(up > 80, `${up} px from the end`);
    errors.push(...page.errors);
    await page.context().close();
  });
  test('a Tab outside the chat just before the phone turns: the chat keeps the newest message', async () => {
    const page = await openPhone(browser, built, 'reduce', [360, 740]);
    await page.getByText('general').first().click();
    await fromTheEnd(page);
    await page.locator('textarea').last().focus();
    await page.keyboard.press('Tab');
    assert.ok(await page.evaluate(() => !document.querySelector('.kw-chat-log').contains(document.activeElement)), 'the focus is outside the chat');
    assert.equal(await fromTheEnd(page, [740, 360]), 0, 'px from the end');
    errors.push(...page.errors);
    await page.context().close();
  });
  test('a search hit opened from the list of chats is what the chat shows', async () => {
    const page = await openPhone(browser, built, 'reduce', [375, 667]);
    await page.locator('[data-phone-search]').click();
    await page.getByRole('textbox').or(page.getByRole('combobox')).or(page.getByRole('searchbox')).first().fill('Message 8');
    await page.getByText('Message 8.').first().click();
    await page.locator('.kw-chat-log [data-message-id="m8"]').waitFor();
    assert.ok((await fromTheEnd(page)) > 1000, 'not pulled down to the end');
    assert.ok(await page.locator('[data-message-id="m8"]').evaluate((m) => m.getBoundingClientRect().bottom > 0 && m.getBoundingClientRect().top < innerHeight), 'the hit is on screen');
    errors.push(...page.errors);
    await page.context().close();
  });

  test('a search hit opened just as the chat changes size shows at once', async () => {
    const page = await openScreen(browser, built, 'app', 'reduce', { api: PHONE.api, shows: '[data-chat-header]' }, { viewport: { width: 1280, height: 800 } });
    await page.getByText('general').first().click();
    assert.equal(await fromTheEnd(page), 0);
    await page.keyboard.press('Control+k');
    await page.getByRole('textbox').or(page.getByRole('combobox')).or(page.getByRole('searchbox')).last().fill('Message 8');
    const hit = page.locator('mark', { hasText: 'Message 8' }).first();
    await hit.waitFor();
    // The size changes at the moment the app jumps to the hit, so both land in one frame. Read in the next six frames: a jump
    // that was undone lands again only after 200 ms.
    const shown = await hit.evaluate((mark) => new Promise((done) => {
      const jump = Element.prototype.scrollIntoView;
      Element.prototype.scrollIntoView = async function (...how) {
        if (this.dataset.messageId !== 'm8') return jump.apply(this, how);
        Element.prototype.scrollIntoView = jump;
        document.documentElement.style.setProperty('--kwnt-app-height', '600px');
        jump.apply(this, how);
        const seen = [];
        while (seen.length < 6) {
          await new Promise((r) => requestAnimationFrame(r));
          const m = this.getBoundingClientRect();
          seen.push(m.bottom > 0 && m.top < 600);
        }
        done(seen);
      };
      mark.click();
    }));
    assert.deepEqual(shown, [true, true, true, true, true, true], 'the hit is on screen, frame by frame');
    errors.push(...page.errors);
    await page.context().close();
  });
});

// Which row keeps which height for a moment after the turn depends on where the pointer and the focus are (modern.css, .kw-row-lazy)
describe('a turned phone keeps the newest message, wherever the pointer is', { skip, timeout: 300000, concurrency: 2 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
    built = await buildPage(ENTRY);
  });
  after(() => browser?.close());

  const row = (page) => page.locator('.kw-chat-log [data-message-id="m38"]');
  const WHERE = {
    'the pointer just moved off a row': ['click', (page) => page.mouse.move(2, 2)], // opening the chat left it on one
    'the pointer on a row': ['click', (page) => row(page).hover()],
    'the focus in a row': ['tap', (page) => row(page).evaluate((r) => r.focus({ preventScroll: true }))],
    'neither, a finger opened the chat': ['tap', () => {}],
  };
  for (const [where, [press, put]] of Object.entries(WHERE))
    for (const motion of ['reduce', 'no-preference'])
      test(`${where}, Reduce motion ${motion === 'reduce' ? 'on' : 'off'}`, async () => {
        for (const [w, h] of [[375, 667], [360, 740]]) {
          const page = await openPhone(browser, built, motion, [w, h]);
          await page.getByText('general').first()[press]();
          await fromTheEnd(page);
          await put(page);
          assert.deepEqual([await fromTheEnd(page), await fromTheEnd(page, [h, w]), await fromTheEnd(page, [w, h])], [0, 0, 0], `${w} x ${h}, px from the end: before, turned, turned back`);
          assert.deepEqual(page.errors, []);
          await page.context().close();
        }
      });
});
