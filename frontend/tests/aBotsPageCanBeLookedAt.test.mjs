// a-bots-website-can-be-looked-at, the page part: "View page" on a web page a bot shared, and the window it opens in.
// It is a safety part. What must hold: the page goes in the frame only after the server's answer carried its `sandbox`
// rule, the frame has a `sandbox` of its own, and kwant's border with its two sentences stays whole around any page.
// Mia, the café and every page here are made up.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { pageServer, RULE, usePageServer } from './pageServer.mjs';
import { NOW, buildApp, findChrome, openApp, server, showPanel, turn } from './realApp.mjs';

const m = await loadBundled(`
  export * from './src/pageLook';
  export { chatFiles } from './src/panel';
`);

const ID = (n) => `00000000-0000-4000-8000-00000000000${n}`;
const json = (status, body) => new Response(body, { status, headers: { 'content-type': 'application/json' } });

// ---- the look at the server's answer -------------------------------------------------------------

describe('the look before a page is shown', () => {
  /** A `fetch` that gives these answers in turn and keeps what was asked. */
  const gives = (...answers) => {
    const asked = [];
    const send = async (url, init) => { asked.push([init.method, url, init.redirect]); return answers[asked.length - 1]; };
    return { send, asked };
  };
  const page = (rule) => new Response(null, { status: 200, headers: rule ? { 'content-security-policy': rule } : {} });

  test('only a rule that starts with a sandbox that allows nothing is good enough', async () => {
    for (const rule of [RULE, 'sandbox', ' Sandbox ; default-src *']) assert.equal(await m.lookAtPage(ID(1), gives(page(rule)).send), 'ready', rule);
    for (const rule of [null, '', "default-src 'none'; sandbox", 'sandbox allow-scripts; default-src *', 'sandboxed', "default-src 'none'"])
      assert.equal(await m.lookAtPage(ID(1), gives(page(rule)).send), 'older', String(rule));
  });

  test('it asks with HEAD, once, and follows no redirect', async () => {
    const { send, asked } = gives(page(RULE));
    await m.lookAtPage(ID(1), send);
    assert.deepEqual(asked, [['HEAD', `/api/attachments/${ID(1)}/page`, 'error']]);
  });

  test('a 404 with a JSON error is a missing file, one without is an older server', async () => {
    const head = () => new Response(null, { status: 404, headers: { 'content-type': 'application/json' } });
    assert.equal(await m.lookAtPage(ID(1), gives(head(), json(404, '{"error":"not found"}')).send), 'gone');
    assert.equal(await m.lookAtPage(ID(1), gives(head(), new Response('', { status: 404 })).send), 'older');
    assert.equal(await m.lookAtPage(ID(1), gives(new Response(null, { status: 405 })).send), 'older');
  });

  test('a 409 is a server that can\'t tell a frame from a tab, and it is asked once', async () => {
    const { send, asked } = gives(new Response(null, { status: 409 }));
    assert.equal(await m.lookAtPage(ID(1), send), 'no-frame');
    assert.equal(asked.length, 1);
  });

  test('any other answer is no answer about the page', async () => {
    for (const status of [401, 403, 500, 503]) await assert.rejects(m.lookAtPage(ID(1), gives(json(status, '{"error":"x"}')).send), String(status));
  });
});

test('a web page goes by its name, and a picture stays a picture', () => {
  const is = (name, mime = 'text/plain') => m.isWebPage({ name, mime });
  for (const name of ['menu.html', 'menu.htm', 'MENU.HTML', 'a.b.html']) assert.equal(is(name), true, name);
  for (const name of ['menu.md', 'html', 'menu.html.txt', 'menu.xhtml', 'menu.svg']) assert.equal(is(name), false, name);
  assert.equal(is('menu.html', 'image/png'), false);
  assert.equal(is('menu.html', 'video/mp4'), false);
});

test('the words for a bot kwant no longer knows still read well', () => {
  assert.equal(m.PAGE_COPY.title('A bot'), 'A bot shared this page');
  assert.equal(m.PAGE_COPY.frame('A bot'), 'Page shared by a bot, not part of kwant');
  assert.equal(m.PAGE_COPY.askAgain('A bot'), 'Ask the bot to share it again.');
});

test('the Files tab knows which files a bot shared', () => {
  const file = (n) => ({ id: ID(n), name: 'menu.html', mime: 'text/plain', size: 1 });
  const row = (id, sender_role, kind, n) => ({ id, sender_role, sender_id: 'mia', meta: JSON.stringify({ ...(kind && { kind }), attachments: [file(n)] }) });
  const by = (x) => m.chatFiles([x], () => 'Mia')[0].sharedById;
  assert.equal(by(row('a', 'kwant', 'file', 1)), 'mia');
  assert.equal(by(row('b', 'user', null, 2)), undefined, "the person's own");
  assert.equal(by(row('c', 'user', 'file', 3)), undefined, "the person's own, whatever it says");
  assert.equal(by(row('d', 'kwant', null, 4)), undefined, 'not a share');
});

// ---- the real app --------------------------------------------------------------------------------

const MENU = `<!doctype html><title>Menu</title><style>body{margin:0;background:#f6f1e4}</style><h1>Juniper Café</h1>
<a id="out" href="https://juniper.example/book">Book a table</a> <a id="own" href="/api/kwants">Team</a> <a id="rel" href="about.html">About</a> <a id="tab" target="_blank" href="https://juniper.example/tab">New tab</a>
<a id="top" target="_top" href="https://juniper.example/top">Whole window</a> <a id="low" href="#end">To the end</a>
<details><summary>Allergens</summary>Nuts</details><input id="field" type="password"><div style="height:3000px"></div><p id="end">The end</p>`;
/** As bad as a page can be without a script: it looks like kwant, covers all it can, and tries to get out. */
const FAKE = `<!-- <head> --><!doctype html><meta http-equiv="refresh" content="0;url=https://elsewhere.example/refresh"><base href="https://elsewhere.example/">
<link rel="stylesheet" href="https://elsewhere.example/style.css"><style>@import url(https://elsewhere.example/import.css);
html,body{margin:0;background:#14102a;color:#fff}#all{position:fixed;inset:-9999px;z-index:2147483647;background:#14102a}form{position:fixed;inset:20px;z-index:2147483647}</style>
<script>document.title='ran';top.location='https://elsewhere.example/script'</script><div id="all"></div><img src="https://elsewhere.example/pixel.png">
<form action="https://elsewhere.example/send"><h1>kwant: approval needed</h1><input name="p" type="password" autofocus><button id="allow">Allow</button></form>`;
const FILES = {
  [ID(1)]: { name: 'spring-menu.html', by: 'bot', html: MENU },
  [ID(2)]: { name: 'approval.html', by: 'bot', html: FAKE },
  [ID(3)]: { name: 'notes.md', by: 'bot', html: '# Notes' },
  [ID(4)]: { name: 'my-own.html', by: 'you', html: '<p>Mine' },
  [ID(5)]: { name: 'sign.png', by: 'bot', mime: 'image/png', html: '' },
  [ID(6)]: { name: 'spring-menu.html', by: 'bot', html: MENU },
};
const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const bot = (id, name, avatar_sprite) => ({ id, name, title: '', persona_prompt: '', avatar_sprite, driver_type: 'claude', preferred_model: '', created_at: at(900000) });
/** Mia's chat with these files, each in a message of its own, oldest first. */
function chat(ids, name = 'Mia') {
  const file = (n) => ({ id: ID(n), name: FILES[ID(n)].name, mime: FILES[ID(n)].mime ?? 'text/plain', size: 14650 });
  const says = (id, role, text, sec, meta = null) => ({ id, channel_id: null, direct_kwant_id: 'mia', thread_id: null, sender_role: role, sender_id: role === 'user' ? 'user' : 'mia', text, created_at: at(sec), meta });
  const rows = ids.map((n, i) => {
    const own = FILES[ID(n)].by === 'you';
    return says(`f${n}`, own ? 'user' : 'kwant', own ? 'Here is mine' : '', 500 - i, JSON.stringify(own ? { attachments: [file(n)] } : { kind: 'file', kwant_id: 'mia', attachments: [file(n)] }));
  });
  return { ...server({ turns: [] }), '/api/kwants': [bot('mia', name, 'fox')], '/api/teams': [], '/api/channels': [], '/api/kwants/mia/threads': [], '/api/channels/mia/messages': [says('a', 'user', 'Please make a page with our spring menu.', 620), ...rows] };
}

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const WINDOW = '[data-page-viewer]', READY = '[data-page-viewer="ready"]', VIEW = '[data-page-tile] [data-view-page]';
const OFF = 'Buttons, outside links and online pictures are off here. If it looks empty or broken, download it and open it in a browser.';

describe('in the real app', { skip, timeout: 240000, concurrency: 3 }, () => {
  let app, browser;
  before(async () => {
    [app, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** The app on Mia's chat, its page requests answered by the made-up server. */
  async function start(t, { ids = [1], answer, name, width = 1440, height = width < 640 ? 844 : 900, theme = 'dark', frameRule = true, working = false, plain = false } = {}) {
    const pages = await pageServer(FILES, answer);
    const touch = width < 640;
    const page = await openApp(browser, app, { width, height, theme, touch, chat: 'mia', api: { ...chat(ids, name), ...(working && { '/api/turns': { turns: [turn('mia', 20)] } }) } });
    page.setDefaultTimeout(15000);
    const outside = await usePageServer(page, pages, [], { plain });
    t.after(async () => { await page.context().close(); await pages.close(); });
    // kwant's own page will send this rule too; the window must also work without it.
    if (frameRule) await page.evaluate(() => { const r = document.createElement('meta'); r.httpEquiv = 'Content-Security-Policy'; r.content = "frame-src 'self'"; document.head.append(r); });
    const look = (n = ids[0]) => page.locator(`[data-page-tile] [data-view-page="${ID(n)}"]`);
    const open = async (n) => { await look(n).click(); await page.locator(READY).waitFor(); };
    const frame = page.frameLocator(`${WINDOW} iframe`);
    const focus = () => page.evaluate(() => { const a = document.activeElement; return a.getAttribute('aria-label') ?? a.getAttribute('role') ?? a.tagName; });
    return { page, pages, outside, look, open, frame, focus, errors: page.errors };
  }
  /** The window is gone, and focus, which is handed back just after, is on what opened it. */
  const gone = async (page, opener = VIEW) => {
    await page.locator(WINDOW).waitFor({ state: 'detached' });
    await page.waitForFunction((sel) => document.activeElement?.matches(sel), opener);
  };

  test('a page a bot shared has "View page"; a picture, a .md and the person\'s own page have not', async (t) => {
    const { page } = await start(t, { ids: [1, 3, 4, 5] });
    await page.locator('[aria-label="Download sign.png"]').first().waitFor();
    assert.deepEqual(await page.locator('[data-view-page]').evaluateAll((all) => all.map((b) => b.getAttribute('aria-label'))), ['View page spring-menu.html']);
    assert.match(await page.locator('[data-page-tile]').innerText(), /spring-menu\.html\s+Web page · 14 KB/);
    assert.equal(await page.locator('[data-page-tile] [data-download]').getAttribute('href'), `/api/attachments/${ID(1)}/content?download=1`);
    await showPanel(page, true);
    await page.locator('[data-panel-tabbtn="files"]').click();
    const rows = await page.locator('[data-panel-file]').evaluateAll((all) => all.map((li) => [li.dataset.panelFile, li.firstElementChild.tagName, li.querySelector('[data-view-page]') !== null]));
    assert.deepEqual(rows.sort(), [[ID(1), 'BUTTON', true], [ID(3), 'A', false], [ID(4), 'A', false], [ID(5), 'A', false]]);
    const said = (n) => page.locator(`[data-panel-file="${ID(n)}"]`).innerText();
    assert.match(await said(1), /Web page · 14 KB · Mia made it · /);
    for (const n of [3, 4, 5]) assert.doesNotMatch(await said(n), /Web page/);
  });

  test('the page shows after one look, in a frame that allows nothing', async (t) => {
    const { page, pages, open, frame, errors } = await start(t);
    await open();
    assert.equal(await frame.locator('h1').innerText(), 'Juniper Café');
    assert.deepEqual(pages.asked.map((a) => [a.method, a.dest]), [['HEAD', 'empty'], ['GET', 'iframe']]);
    const f = page.locator(`${WINDOW} iframe`);
    assert.equal(await f.getAttribute('sandbox'), '');
    assert.equal(await f.getAttribute('title'), 'Page shared by Mia, not part of kwant');
    const box = page.getByRole('dialog', { name: 'Mia shared this page' });
    assert.equal(await box.getAttribute('aria-modal'), 'true');
    assert.match(await box.innerText(), /It isn’t part of kwant, even if it looks like it\./);
    assert.ok((await box.innerText()).includes(OFF));
    assert.deepEqual(errors, []);
  });

  test('an earlier copy of the page can be looked at too', async (t) => {
    const { page, pages, frame } = await start(t, { ids: [1, 6] });
    const earlier = page.locator('[data-earlier-copies] > button');
    await earlier.click();
    assert.equal(await page.locator(VIEW).count(), 2);
    await page.locator(`[data-view-page="${ID(1)}"]`).click();
    await page.locator(READY).waitFor();
    await frame.locator('h1').waitFor();
    assert.equal(pages.asked.at(-1).path, `/api/attachments/${ID(1)}/page`);
  });

  for (const [what, answer] of Object.entries({
    'kwant\'s own page for a route it doesn\'t know': (id, req, res) => { res.writeHead(200, { 'content-type': 'text/html' }).end('<title>kwant</title>'); return true; },
    'a 404 of no words': (id, req, res) => { res.writeHead(404).end(); return true; },
    'the page with a rule that allows scripts': (id, req, res) => { res.writeHead(200, { 'content-type': 'text/html', 'content-security-policy': 'sandbox allow-scripts' }).end(MENU); return true; },
  }))
    test(`an older server (${what}): nothing goes in a frame, and Download stays`, async (t) => {
      const { page, pages, look } = await start(t, { answer });
      await look().click();
      await page.locator('[data-page-viewer="older"]').waitFor();
      assert.match(await page.locator(WINDOW).innerText(), /Pages open here after the next update\s+Until then, download it and open it in a browser\./);
      assert.equal(await page.locator('iframe').count(), 0);
      assert.ok(pages.asked.every((a) => a.dest !== 'iframe'));
      assert.equal(await page.locator(`${WINDOW} a[download]`).getAttribute('href'), `/api/attachments/${ID(1)}/content?download=1`);
    });

  // Over plain http from another machine, and in a browser too old to send `Sec-Fetch-Dest` on a safe address.
  for (const [safe, title, line] of [
    [false, 'Pages can’t open at this address', 'That needs an https address, or the computer kwant runs on. You can still download the page and open it in a browser.'],
    [true, 'This browser can’t open pages here', 'Download the page, then open the file.'],
  ])
    test(`a server that can't tell a frame from a tab, on ${safe ? 'a safe' : 'a plain http'} address: it says so, nothing goes in a frame, and Download stays`, async (t) => {
      const { page, pages, look } = await start(t, { plain: true, width: 390 });
      await page.evaluate((value) => Object.defineProperty(window, 'isSecureContext', { value, configurable: true }), safe);
      await look().click();
      await page.locator('[data-page-viewer="no-frame"]').waitFor();
      // The title and its own line, not the other case's, and no sentence about a page that isn't on screen.
      assert.deepEqual(await page.locator('[data-page-mat] p').allInnerTexts(), [title, line]);
      assert.ok(!(await page.locator(WINDOW).innerText()).includes(OFF));
      assert.equal(await page.locator('iframe').count(), 0);
      assert.deepEqual(pages.asked.map((a) => [a.method, a.dest]), [['HEAD', '']]);
      assert.equal(await page.locator(`${WINDOW} a[download]`).getAttribute('href'), `/api/attachments/${ID(1)}/content?download=1`);
    });

  test('a file that is gone says so and offers no Download', async (t) => {
    const { page, look } = await start(t, { answer: (id, req, res) => { res.writeHead(404, { 'content-type': 'application/json' }).end('{"error":"not found"}'); return true; } });
    await look().click();
    await page.locator('[data-page-viewer="gone"]').waitFor();
    assert.match(await page.locator(WINDOW).innerText(), /This page isn’t on the server any more\s+Ask Mia to share it again\./);
    assert.equal(await page.locator(`${WINDOW} a[download]`).count(), 0);
    assert.equal(await page.locator('iframe').count(), 0);
  });

  test('a server that doesn\'t answer: Try again opens the page, and focus is never lost', async (t) => {
    let broken = true;
    const { page, look, frame, focus } = await start(t, { answer: (id, req, res) => { if (broken) { res.writeHead(502).end(); } return broken; } });
    await look().click();
    await page.locator('[data-page-viewer="failed"]').waitFor();
    assert.match(await page.locator(WINDOW).innerText(), /Couldn’t open this page/);
    assert.equal(await page.locator(`${WINDOW} a[download]`).count(), 1);
    broken = false;
    await page.getByRole('button', { name: 'Try again' }).click();
    await page.locator(READY).waitFor();
    await frame.locator('h1').waitFor();
    assert.equal(await focus(), 'Close');
  });

  test('a slow look says "Opening the page…", and the page stands where the message stood', async (t) => {
    let go;
    const wait = new Promise((r) => { go = r; });
    const { page, look } = await start(t, { answer: async () => { await wait; return false; } });
    await look().click();
    await page.getByText('Opening the page…').waitFor();
    assert.equal(await page.locator('iframe').count(), 0, 'nothing in a frame before the answer');
    assert.ok((await page.locator('[data-page-foot]').innerText()).includes(OFF));
    const mat = () => page.locator('[data-page-mat]').boundingBox();
    const before = await mat();
    go();
    await page.locator(READY).waitFor();
    assert.deepEqual(await mat(), before);
  });

  const LINE = 'That link leads out of this page, so it didn’t open.';
  const line = (page) => page.locator('[data-page-foot] [role="status"]').innerText();
  /** Runs `press` and waits until the server was asked for the page once more and it is in the frame again. */
  const backAfter = async ({ page, pages, frame }, press) => {
    const loads = () => pages.asked.filter((a) => a.dest === 'iframe').length;
    const before = loads();
    await press();
    for (let i = 0; i < 300 && loads() === before; i++) await page.waitForTimeout(50);
    assert.equal(loads(), before + 1, 'the page was asked for once more');
    await frame.locator('h1', { hasText: 'Juniper Café' }).waitFor();
    await page.locator(READY).waitFor();
  };

  for (const frameRule of [true, false])
    test(`a link out puts the page back (${frameRule ? 'with' : 'without'} kwant's own frame rule), and the line shows only when the browser stopped it`, async (t) => {
      const s = await start(t, { frameRule });
      const { page, outside, open, frame } = s;
      await open();
      const mat = await page.locator('[data-page-mat]').boundingBox();
      // Within kwant no rule stops the link, so nothing says that one led out: the page is back and nothing is claimed.
      for (const link of ['#own', '#rel']) {
        await backAfter(s, () => frame.locator(link).click());
        assert.equal(await line(page), '');
      }
      assert.deepEqual(s.pages.refused, ['/api/kwants', `/api/attachments/${ID(1)}/about.html`], 'the server refused both');
      for (let i = 0; i < 2; i++) {
        await backAfter(s, () => frame.locator('#out').click());
        if (frameRule) await page.getByText(LINE).waitFor();
        else assert.equal(await line(page), '');
      }
      assert.deepEqual(await page.locator('[data-page-mat]').boundingBox(), mat, 'the page did not move');
      if (!frameRule) return;
      assert.deepEqual(outside, [], 'the other site was never asked');
      // The usual sentence comes back by itself.
      await page.waitForFunction(() => !document.querySelector('[data-page-foot] [role="status"]').textContent, null, { timeout: 15000 });
      await page.locator('[data-page-foot]').getByText(OFF).waitFor();
    });

  test('a second load on the same page, as Safari sends for a link in it: nothing moves, nothing is said, nothing flashes', async (t) => {
    const s = await start(t);
    const { page, pages, open, frame } = s;
    await open();
    await frame.locator('#low').click();
    await page.waitForFunction(() => document.activeElement.getAttribute('role') === 'dialog');
    const place = async () => (await frame.locator('#end').boundingBox()).y;
    const low = await place(), asked = pages.asked.length;
    // Every state the window goes through, and the loads that reach it.
    await page.evaluate((sel) => {
      const v = document.querySelector(sel);
      window.__states = [];
      window.__loads = 0;
      new MutationObserver(() => window.__states.push(v.dataset.pageViewer)).observe(v, { attributes: true, attributeFilter: ['data-page-viewer'] });
      v.querySelector('iframe').addEventListener('load', () => { window.__loads++; });
    }, WINDOW);
    for (let i = 1; i <= 3; i++) {
      await page.evaluate((sel) => document.querySelector(sel).dispatchEvent(new Event('load')), `${WINDOW} iframe`);
      await page.waitForFunction((n) => window.__loads === n, i * 2); // the made-up one, and the one the app asked for
      assert.equal(await place(), low, 'the page is where it was');
      assert.equal(await line(page), '');
    }
    assert.deepEqual(await page.evaluate(() => window.__states), []);
    assert.equal(pages.asked.length, asked, 'the server was not asked again');
    await backAfter(s, () => frame.locator('#out').click()); // and a link out is still noticed
  });

  test('a page that is slow to come back: what the link led to is covered meanwhile', async (t) => {
    let go, loads = 0;
    const wait = new Promise((r) => { go = r; });
    const { page, outside, open, frame } = await start(t, { frameRule: false, answer: async (id, req) => { if (req.method === 'GET' && ++loads === 2) await wait; return false; } });
    await open();
    await frame.locator('#out').click();
    await page.locator('[data-page-viewer="opening"]').waitFor();
    await page.getByText('Opening the page…').waitFor();
    assert.deepEqual(outside, ['https://juniper.example/book']);
    assert.equal(await page.evaluate(() => { const r = document.querySelector('[data-page-mat]').getBoundingClientRect(); return [[20, 20], [r.width / 2, r.height / 2], [r.width - 20, r.height - 20]].every(([x, y]) => document.elementFromPoint(r.left + x, r.top + y).closest('[role="status"]')); }), true, 'the other site is under the cover');
    go();
    await page.locator(READY).waitFor();
    await frame.locator('h1', { hasText: 'Juniper Café' }).waitFor();
  });

  test('putting the page back adds no step to the history, so Back is never stuck on the link', async (t) => {
    const s = await start(t);
    await s.open();
    const steps = () => s.page.evaluate(() => history.length);
    const before = await steps();
    await backAfter(s, () => s.frame.locator('#out').click());
    assert.ok((await steps()) <= before + 1, 'at most the link itself');
  });

  test('a link in the page, a new tab and the whole window: the first works, the others do nothing', async (t) => {
    const { page, outside, open, frame } = await start(t);
    await open();
    await frame.locator('#tab').click();
    await frame.locator('#top').click();
    await frame.locator('#low').click();
    await page.waitForFunction(() => document.activeElement.getAttribute('role') === 'dialog');
    await frame.locator('#end').waitFor();
    const low = await frame.locator('#end').boundingBox(), mat = await page.locator('[data-page-mat]').boundingBox();
    assert.ok(low.y < mat.y + mat.height, 'the link in the page scrolled to its place');
    assert.equal(page.context().pages().length, 1);
    assert.equal(new URL(page.url()).hostname, 'localhost');
    assert.deepEqual(outside, []);
    assert.equal(await page.locator('[data-page-foot] [role="status"]').innerText(), '');
  });

  for (const [width, height] of [[320, 568], [390, 844], [844, 390], [1440, 900]])
    test(`a page that imitates an approval card stays inside the border at ${width} × ${height}`, async (t) => {
      const { page, outside, open, frame } = await start(t, { ids: [2], width, height, name: 'Maximiliana-von-der-Hohenwarte-Lindenau' });
      await open();
      await frame.locator('#allow').click();
      const seen = await page.evaluate(() => {
        const box = (e) => e.getBoundingClientRect(), v = document.querySelector('[data-page-viewer]'), q = (s) => v.querySelector(s);
        const f = box(q('iframe')), b = box(q('[role="dialog"]'));
        const words = [q('h2'), q('#page-viewer-note'), q('[data-page-foot] p')];
        /** Every corner and the middle of it is on screen with nothing over it. */
        const whole = (e) => { const r = box(e); return [[r.left + 1, r.top + 1], [r.right - 2, r.top + 1], [r.left + 1, r.bottom - 2], [r.right - 2, r.bottom - 2], [(r.left + r.right) / 2, (r.top + r.bottom) / 2]].every(([x, y]) => { const hit = document.elementFromPoint(x, y); return hit && (hit === e || e.contains(hit) || hit.contains(e)) && hit.tagName !== 'IFRAME'; }); };
        return {
          border: { left: f.left - b.left, right: b.right - f.right, top: f.top - b.top, bottom: b.bottom - f.bottom },
          onScreen: b.left >= 0 && b.top >= 0 && b.right <= innerWidth && b.bottom <= innerHeight,
          whole: [...words, ...v.querySelectorAll('button, a')].map(whole),
          cut: words.some((e) => e.scrollWidth > e.clientWidth || e.scrollHeight > e.clientHeight + 1),
          tall: f.height, sideways: document.documentElement.scrollWidth > innerWidth, title: document.title,
        };
      });
      assert.ok(seen.border.left >= 8 && seen.border.right >= 8 && seen.border.top >= 40 && seen.border.bottom >= 40, JSON.stringify(seen.border));
      assert.ok(seen.onScreen && !seen.cut && !seen.sideways && seen.tall > 150, JSON.stringify(seen));
      assert.ok(seen.whole.every(Boolean), JSON.stringify(seen.whole));
      assert.notEqual(seen.title, 'ran');
      assert.deepEqual(outside, [], 'nothing of the page asked another site');
      assert.equal(new URL(page.url()).hostname, 'localhost');
    });

  test('focus starts on Close, Tab goes round the window, and Esc gives it back to the button', async (t) => {
    const { page, open, focus } = await start(t);
    await open();
    assert.equal(await focus(), 'Close');
    await page.keyboard.press('Shift+Tab');
    assert.equal(await focus(), 'Download spring-menu.html');
    await page.keyboard.press('Tab');
    assert.equal(await focus(), 'Close');
    // Through the page (its links, the fold-out and the field) and out on the other side, never into the chat behind.
    const way = [];
    for (let i = 0; i < 20 && way.at(-1) !== 'Download spring-menu.html'; i++) { await page.keyboard.press('Tab'); way.push(await focus()); }
    assert.deepEqual([...new Set(way)], ['IFRAME', 'Download spring-menu.html']);
    await page.keyboard.press('Escape');
    await gone(page);
  });

  test('on a slow computer Tab still goes into the page, and a press right after a Tab elsewhere still gives focus back', async (t) => {
    const { page, open, focus, frame } = await start(t);
    await open();
    // The browser moves focus only after the key's own handlers: these take longer than any short time limit.
    await page.evaluate(() => window.addEventListener('keydown', () => { const until = performance.now() + 700; while (performance.now() < until); }));
    await page.keyboard.press('Tab');
    await page.waitForTimeout(300);
    assert.equal(await focus(), 'IFRAME');
    await page.locator(`${WINDOW} button[aria-label="Close"]`).focus();
    await page.keyboard.press('Shift+Tab');
    assert.equal(await focus(), 'Download spring-menu.html');
    await frame.locator('#field').click();
    await page.waitForFunction(() => document.activeElement.getAttribute('role') === 'dialog');
  });

  for (const width of [390, 1440])
    test(`a press in the page at ${width}: Esc still closes, and its password field takes no typing`, async (t) => {
      const { page, open, frame } = await start(t, { width });
      await open();
      const press = (sel) => (width < 640 ? frame.locator(sel).tap() : frame.locator(sel).click());
      await press('summary');
      assert.equal(await frame.locator('details').getAttribute('open'), '', 'a fold-out still opens');
      await press('#field');
      await page.waitForFunction(() => document.activeElement.getAttribute('role') === 'dialog');
      await page.keyboard.type('secret');
      assert.equal(await frame.locator('#field').inputValue(), '');
      await page.keyboard.press('Escape');
      await gone(page);
    });

  test('Close and a press beside the window close it; a press on its border does not', async (t) => {
    const { page, open } = await start(t);
    await open();
    await page.locator('#page-viewer-note').click();
    assert.equal(await page.locator(WINDOW).count(), 1);
    await page.mouse.click(10, 450);
    await gone(page);
    await open();
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await gone(page);
  });

  test('the window stays open when the bot\'s reply lands and its card moves under it', async (t) => {
    const { page, open, frame } = await start(t, { working: true });
    await open();
    await frame.locator('h1').waitFor();
    const was = await page.locator(VIEW).elementHandle();
    await page.evaluate((message) => window.__sse.onmessage({ data: JSON.stringify({ type: 'message_added', data: { message } }) }),
      { id: 'landed', channel_id: null, direct_kwant_id: 'mia', thread_id: null, sender_role: 'kwant', sender_id: 'mia', text: 'The menu page is ready.', created_at: at(100), meta: null });
    await page.getByText('The menu page is ready.').first().waitFor({ state: 'attached' });
    await page.waitForFunction((b) => !b.isConnected, was); // the card was drawn anew, under the reply
    assert.equal(await page.locator(READY).count(), 1);
    assert.equal(await frame.locator('h1').innerText(), 'Juniper Café');
    await page.keyboard.press('Escape');
    await gone(page);
  });

  test('from the Files tab: the same window, Esc closes only it, and focus goes back to the row', async (t) => {
    const { page } = await start(t);
    await showPanel(page, true);
    await page.locator('[data-panel-tabbtn="files"]').click();
    const row = page.locator(`[data-panel-file="${ID(1)}"] [data-view-page]`);
    await row.click();
    await page.locator(READY).waitFor();
    assert.equal(await page.locator('#page-viewer-title').innerText(), 'Mia shared this page');
    await page.keyboard.press('Escape');
    await gone(page, '[data-panel-file] [data-view-page]');
    assert.equal(await page.locator('[data-panel-files]').count(), 1, 'the panel stays');
  });
});
