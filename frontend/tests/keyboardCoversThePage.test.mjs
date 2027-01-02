// low-window-rules-reach-an-iphone: iOS 27.2 and older lay the keyboard over the page. The window stays as high as it
// was, so no media query learns that less is in view. trackAppHeight marks <html> then, and the low-window variants
// (tailwind.config.js) read the mark. Here the keyboard is imitated: only visualViewport.height is made small.
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));

/** A window `inner` px high with `view` px of it in view, as trackAppHeight sees it. */
const fakeWindow = (inner, view, scale = 1) => {
  const attrs = new Map(), heard = new Map(), heardVv = new Map();
  const win = {
    innerHeight: inner, scrollY: 0, scrollTo() {},
    visualViewport: { height: view, scale, offsetTop: 0, addEventListener: (k, f) => heardVv.set(k, f), removeEventListener: (k) => heardVv.delete(k) },
    addEventListener: (k, f) => heard.set(k, f), removeEventListener: (k) => heard.delete(k),
    matchMedia: (q) => ({ matches: win.innerHeight >= Number(q.match(/^\(min-height: (\d+)px\)$/)[1]) }),
    document: { documentElement: { style: { setProperty() {} }, setAttribute: (k, v) => attrs.set(k, v), removeAttribute: (k) => attrs.delete(k) } },
  };
  return { win, mark: () => attrs.get('data-kw-covered') ?? null, heard, heardVv };
};

test('the mark: only while much less is in view than the window is high, with every limit that is under it', async () => {
  const { trackAppHeight } = await loadBundled(`export * from './src/pwa.ts';`);
  const marked = (inner, view, scale) => {
    const w = fakeWindow(inner, view, scale);
    trackAppHeight(w.win);
    return w.mark();
  };
  for (const [view, mark] of [[300, '400 460 600 761'], [399, '400 460 600 761'], [400, '460 600 761'], [459, '460 600 761'], [460, '600 761'], [599, '600 761'], [600, '761'], [731, '761'], [761, '']])
    assert.equal(marked(900, view), mark, `${view} of 900 px`);
  assert.equal(marked(667, 667), null, 'no keyboard');
  assert.equal(marked(667, 547), '600 761', '120 px less is a keyboard');
  assert.equal(marked(667, 548), null, 'the browser’s own bars are not');
  assert.equal(marked(360, 360), null, 'the page itself got smaller (Android, iOS 27.3): the media queries see it');
  assert.equal(marked(800, 400, 2), null, 'pinch zoom is not a keyboard');
});

test('the mark follows the keyboard and the window, and its listeners go', async () => {
  const { trackAppHeight } = await loadBundled(`export * from './src/pwa.ts';`);
  const w = fakeWindow(667, 667);
  const stop = trackAppHeight(w.win);
  w.win.visualViewport.height = 360;
  w.heardVv.get('resize')();
  assert.equal(w.mark(), '400 460 600 761');
  // The window's own height can change second, with nothing more from the visual viewport.
  w.win.innerHeight = 360;
  w.heard.get('resize')();
  assert.equal(w.mark(), null);
  stop();
  assert.deepEqual([w.heard.size, w.heardVv.size], [0, 0]);
});

// A height asked of the window by hand would not see the keyboard on iOS 27.2 and older.
test('no height query is written by hand: the low windows are variants (tailwind.config.js)', () => {
  const found = readdirSync(`${root}src`, { recursive: true }).filter((f) => /\.(tsx?|jsx?|css)$/.test(f)).sort()
    .flatMap((f) => readFileSync(`${root}src/${f}`, 'utf8').split('\n')
      .filter((line) => /\((?:max|min)-height\s*:/.test(line))
      .map((line) => `${f.replaceAll('\\', '/')}: ${line.trim()}`));
  assert.deepEqual(found, [
    // Asked together with the mark (useLowView in useMedia.ts).
    'layout.ts: export const LOW_QUERY = `(max-height: ${LOW_HEIGHTS.chat - 0.02}px)`;',
    // How tall the window is, for the mark itself.
    'pwa.ts: if (win.matchMedia?.(`(min-height: ${height + KEYBOARD_TAKES}px)`).matches)',
    // The plugins sheet, which has no box to type in beside what it shortens.
    'styles/plugins.css: @media (max-height: 760px) {',
  ]);
});

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const LONG = 'cp art/signs/open.png build/signs/open.png && cp art/signs/shut.png build/signs/shut.png && ls -la build/signs && rm -r art/old && cp art/map/north.png build/map/north.png && cp art/map/south.png build/map/south.png';
// The server sends the bot's folder with a command, so a real card has "Show details" under it.
const FOLDER = { cwd: '/home/sam/kwnt/spaces/home/bots/gameart' };
const COMMANDS = {
  'a plain command': ['ls art/signs', FOLDER],
  'a plain command without a folder': ['ls art/signs'],
  'a git push grant': ['git push origin signs', { ...FOLDER, grant: { kind: 'program', target: 'git push', label: 'running `git push`' } }],
  'a long command': [LONG, FOLDER],
  'a payment with a long command': [LONG, { ...FOLDER, payment_reason: 'a request that writes to api.stripe.com, a payment service' }],
};
const world = (kind) => {
  const [command, more = {}] = COMMANDS[kind];
  const ask = { kind: 'approval', id: 'a1', kwant_id: 'art', kwant_name: 'GameArt', title: 'Use Bash', summary: 'Use Bash', status: 'open', timestamp: at(60),
    link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, retry: null, tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'GameArt', arguments: { command }, ...more } };
  const chat = Array.from({ length: 24 }, (_, i) => ({ id: `o${i}`, thread_id: null, channel_id: null, direct_kwant_id: 'art', sender_role: i % 2 ? 'kwant' : 'user', sender_id: i % 2 ? 'art' : 'user', text: `Note ${i + 1} about the coin shop, the map and the prices we picked for it.`, created_at: at(9000 - i * 60), meta: null }));
  return server({ turns: [], more: { '/api/channels/art/messages': chat, '/api/away': { since: at(54000), last_seen: at(54000), now: at(0), stuck_after_minutes: 30, waiting: [ask], finished: [], failed: [], unseen: { waiting: 1, finished: 0, failed: 0, total: 1 } } } });
};

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    [built, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  const still = (page) => page.evaluate(async () => {
    let last = '', same = 0;
    for (const until = performance.now() + 15000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = [...document.querySelectorAll('[data-chat-header], textarea, [data-approval-card] :is(button, pre)')].map((e) => JSON.stringify(e.getBoundingClientRect())).join();
      same = now === last ? same + 1 : 0;
      last = now;
      if (same >= 20) return;
    }
    throw new Error('the chat never stood still');
  });
  const open = async (t, width, height, kind) => {
    const page = await openApp(browser, built, { chat: 'art', width, height, touch: true, track: true, api: world(kind) });
    t.after(() => page.context().close());
    await page.locator('.kw-chat-log [data-approval-card]').first().waitFor();
    await still(page);
    return page;
  };
  /** The keyboard over the page: `view` px stay in view, and the window keeps its height. None: it is gone again. */
  const cover = async (page, view) => {
    await page.evaluate((view) => {
      if (view) Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => view });
      else delete visualViewport.height;
      visualViewport.dispatchEvent(new Event('resize'));
    }, view);
    await still(page);
  };
  /** Everything drawn in the chat's header, the card and the composer: where it is, its type, and the edge and arrow
   *  that say a command goes on. */
  const drawn = (page) => page.evaluate(() =>
    [...document.querySelectorAll('[data-chat-header], [data-chat-header] *, .kw-chat-log [data-approval-card], .kw-chat-log [data-approval-card] *, [data-composer-float], [data-composer-float] *')]
      .filter((e) => !e.ownerSVGElement && e.checkVisibility() && e.getBoundingClientRect().height > 0) // an icon's own lines round as they please
      .map((e) => {
        const r = e.getBoundingClientRect(), s = getComputedStyle(e);
        return `${e.tagName} ${[r.left, r.top, r.width, r.height].map(Math.round)} ${s.fontSize} ${s.backgroundImage}`;
      }));
  const mark = (page) => page.evaluate(() => document.documentElement.getAttribute('data-kw-covered'));

  // [window, what stays in view, the command, the mark]
  for (const [width, full, view, kind, marked] of [
    // The window itself is 460 px or more here, what is in view is not.
    [320, 568, 300, 'a plain command', '400 460 600 761'],
    [375, 667, 360, 'a long command', '400 460 600 761'],
    [375, 667, 420, 'a git push grant', '460 600 761'],
    [393, 852, 460, 'a plain command', '600 761'],
    [375, 667, 420, 'a plain command without a folder', '460 600 761'],
    [393, 852, 540, 'a payment with a long command', '600 761'],
    [393, 852, 540, 'a git push grant', '600 761'],
    // An 852 px window is over 760: only the mark can bring the edge of a cut command.
    [393, 852, 700, 'a long command', '761'],
  ])
    test(`${width}x${full}, ${view} px in view, ${kind}: drawn as in a window that small`, async (t) => {
      const covered = await open(t, width, full, kind), small = await open(t, width, full, kind);
      for (const page of [covered, small]) await page.locator('textarea').tap();
      await cover(covered, view);
      await small.setViewportSize({ width, height: view });
      await still(small);
      assert.deepEqual([await mark(covered), await mark(small)], [marked, null]);
      assert.deepEqual(await drawn(covered), await drawn(small));
      assert.deepEqual([covered.errors, small.errors], [[], []]);
    });

  test('the keyboard goes: the mark goes and the card is as it was', async (t) => {
    const page = await open(t, 375, 667, 'a long command');
    const start = await drawn(page);
    assert.equal(await mark(page), null);
    await page.locator('textarea').tap();
    await cover(page, 360);
    assert.notEqual(await mark(page), null);
    await page.locator('textarea').evaluate((e) => e.blur());
    await cover(page, null);
    assert.equal(await mark(page), null);
    assert.deepEqual(await drawn(page), start);
  });
});
