// pa12 P1: a bot-written pocket screen in its sandboxed frame, kwant's strip above it and the page's half of the
// postMessage bridge, in a real Chrome under the guest page's CSP (with G2's frame-src) and the app document's own
// hash-only policy, from the fake made box (fake/made.mjs, fake/made-app.mjs: kwant's real prelude + Mira's sample app).
// Fails on: frame attributes other than exactly sandbox="allow-scripts" allow="" referrerpolicy="no-referrer"; the strip
// not outside and above the frame; a message that should be dropped getting through (5 KB, the 11th in a second, from
// another window, `act` from the big screen, an ArrayBuffer inside an act); a sparse huge array stalling the page; a violation or a navigation not tearing the frame down; a field the app's script made (password, autofill, contenteditable, a fresh realm, a shadow root) not tearing it down (pa12 should-fix #8); a new version not
// reloading it; a frame on the host remote; a CSP violation or page error on the page. made-frame-guards: an act from a
// document the frame navigated to reaching the box; a version from before the hello not opening; no "Couldn't load the
// app." panel (or no way back) when the document doesn't load; an imported app's frame named for a bot; a new viewer
// keeping the old frame.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/made-frame.mjs <out dir>
// Needs the built page in frontend/dist/pocket (npm run build:guest).
import fs from 'node:fs';
import path from 'node:path';
import { startFake } from '../fake/server.mjs';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'guest-shots');
fs.mkdirSync(out, { recursive: true });
const fake = await startFake({ port: 0, actionDelayMs: 50, boot: true });
const origin = `http://127.0.0.1:${fake.port}`;
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const passed = [];
let n = 0;

const ok = (name, cond, detail = '') => (cond ? passed.push(name) : problems.push(`${name}${detail ? `: ${detail}` : ''}`));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function open(scene, { width = 390, height = 844, hash = '', pre = '', colorScheme = 'dark' } = {}) {
  const mobile = width < 800;
  const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: mobile ? 2 : 1, isMobile: mobile, hasTouch: mobile, locale: 'en-US', timezoneId: 'Europe/Ljubljana', reducedMotion: 'reduce', colorScheme });
  await ctx.addInitScript(() => {
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
  });
  const page = await ctx.newPage();
  const log = [];
  page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
  page.on('request', (r) => !r.url().startsWith(origin) && !r.url().startsWith('data:') && !r.url().startsWith('about:') && log.push(`off-origin: ${r.url()}`));
  const code = `${pre}made-${scene}--${++n}`;
  await page.goto(`${origin}/p/${code}${hash}`);
  return { ctx, page, log, code };
}

/** The app frame once its document drew (kwant's prelude handed it the state, shelf.js filled #tot). */
async function appFrame(page) {
  await page.waitForSelector('main[data-screen=live] iframe.mapp', { timeout: 15000 });
  for (let i = 0; i < 100; i++) {
    const f = page.frames().find((x) => /\/app\/\d+\/(phone|screen)$/.test(x.url()));
    if (f && (await f.evaluate(() => (document.getElementById('tot')?.textContent ?? '').length > 0).catch(() => false))) return f;
    await sleep(50);
  }
  throw new Error('the app frame never drew');
}

/** The page's own CSP violations and errors (the frame's are its own business: it gets torn down for them). */
async function clean(name, o) {
  const v = await o.page.evaluate(() => window.__violations);
  for (const x of [...o.log, ...v.map((s) => `csp: ${s}`)]) problems.push(`${name}: ${x}`);
}

const actions = (code) => fake.box(code).actions.filter((a) => !a.host);
const TV = { width: 1920, height: 1080, hash: '#screen=t', pre: 'screen-' };

try {
  // 1. Phone, 390 px: exact attributes, the strip outside and above the frame, the app drew from the real prelude.
  {
    const o = await open('custom');
    const p = o.page;
    const f = await appFrame(p);
    const attrs = await p.$eval('iframe.mapp', (el) => Object.fromEntries([...el.attributes].map((a) => [a.name, a.value])));
    const want = { sandbox: 'allow-scripts', allow: '', referrerpolicy: 'no-referrer', class: 'mapp' };
    ok('phone: frame attributes are exactly the four plus title and src', JSON.stringify(Object.keys(attrs).sort()) === JSON.stringify([...Object.keys(want), 'src', 'title'].sort()) && Object.entries(want).every(([k, v]) => attrs[k] === v), JSON.stringify(attrs));
    ok('phone: src is the live version for this surface', /^\/p\/made-custom--\d+\/app\/3\/phone$/.test(attrs.src), attrs.src);
    const geo = await p.evaluate(() => {
      const s = document.querySelector('.mstrip');
      const fr = document.querySelector('iframe.mapp');
      const r = (e) => e.getBoundingClientRect();
      return { strip: s && !fr.contains(s) && s.closest('main') === fr.closest('main'), stripBottom: s ? r(s).bottom : -1, frameTop: r(fr).top, frameBottom: r(fr).bottom, h: innerHeight, sideways: document.documentElement.scrollWidth > innerWidth, text: s?.textContent };
    });
    ok('phone: the strip is the page’s own, above the frame', geo.strip && geo.stripBottom <= geo.frameTop + 0.5, JSON.stringify(geo));
    ok('phone: the frame fills the rest of the screen, no sideways scroll', geo.frameBottom <= geo.h + 0.5 && geo.frameBottom > geo.h - 4 && !geo.sideways, JSON.stringify(geo));
    ok('phone: strip words', geo.text === "Made by Oleks's bot.Never type a password here.", geo.text);
    const books = await f.evaluate(() => document.querySelectorAll('#shelf .book').length);
    ok('phone: the app drew the box’s state', books > 0, String(books));
    const keys = await f.evaluate(() => new Promise((r) => kwant.onState((s) => r(Object.keys(s).sort().join(',')))));
    ok('phone: the frame gets only type/api/version/viewer/pocket/me/view', keys === 'api,me,pocket,type,version,view,viewer', keys);
    await p.waitForTimeout(250);
    await p.screenshot({ path: path.join(out, 'made-frame-phone-390.png') });

    // 2. The bridge. A real act from kwant.act reaches /action.
    const before = actions(o.code).length;
    await f.evaluate(() => kwant.act('vote', { collection: 'picks', values: { pick: 's2' } }));
    for (let i = 0; i < 40 && actions(o.code).length === before; i++) await sleep(25);
    const got = actions(o.code).slice(before);
    ok('bridge: a phone act reaches the box', got.length === 1 && got[0].name === 'vote', JSON.stringify(got));
    // 5 KB: dropped.
    let base = actions(o.code).length;
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', pad: 'x'.repeat(5000) } }, '*'));
    await sleep(300);
    ok('bridge: a 5 KB message is dropped', actions(o.code).length === base, String(actions(o.code).length - base));
    // From another window (the page itself, and a frame that isn't this one): dropped.
    await p.evaluate(() => window.postMessage({ type: 'act', name: 'vote', body: {} }, '*'));
    await p.evaluate(() => {
      const x = document.createElement('iframe');
      x.setAttribute('sandbox', 'allow-scripts');
      x.srcdoc = '';
      document.body.append(x);
      return new Promise((r) => x.addEventListener('load', r));
    }).catch(() => {});
    const other = p.frames().find((x) => x !== p.mainFrame() && x !== f);
    if (other) await other.evaluate(() => parent.postMessage({ type: 'violation', what: 'spoof' }, '*')).catch(() => {});
    await sleep(300);
    ok('bridge: messages from other windows are dropped', actions(o.code).length === base && (await p.$('iframe.mapp')) !== null);
    // 20 in one second: at most 10 get through.
    base = actions(o.code).length;
    await f.evaluate(() => { for (let i = 0; i < 20; i++) parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', values: { pick: 's1' } } }, '*'); });
    await sleep(1200);
    const burst = actions(o.code).length - base;
    ok('bridge: 20 messages in a second, at most 10 through', burst > 0 && burst <= 10, String(burst));
    // Cheap to send, costly to stringify (P1/qa.md F1): a sparse 2^26 array must not stall the page. The page is
    // pinged while the message lands; the worst answer must come in under 250 ms (unguarded it was 5.5 s).
    await sleep(1100);
    base = actions(o.code).length;
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { a: new Array(2 ** 26) } }, '*'));
    let worst = 0;
    for (let i = 0; i < 10; i++) {
      const t = Date.now();
      await Promise.race([p.evaluate(() => 1), sleep(3000)]);
      worst = Math.max(worst, Date.now() - t);
      await sleep(30);
    }
    ok('bridge: a sparse 2^26 array leaves the page responsive and is dropped', worst < 250 && actions(o.code).length === base, `${worst} ms, ${actions(o.code).length - base} through`);
    // Anything that stringifies to {} (an ArrayBuffer, Map, Date) would slip under a length cap: dropped.
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', blob: new ArrayBuffer(1 << 20) } }, '*'));
    await sleep(300);
    ok('bridge: an act carrying an ArrayBuffer never reaches the box', actions(o.code).length === base, String(actions(o.code).length - base));
    await clean('phone', o);

    // 3. A real CSP violation inside the frame (connect-src 'none'): the prelude reports it, the frame goes.
    await f.evaluate(() => fetch('/api/pocket/x/state').catch(() => {}));
    await p.waitForSelector('main[data-screen=stopped] [data-stopped]', { timeout: 5000 }).catch(() => {});
    const stopped = await p.evaluate(() => ({ frames: document.querySelectorAll('iframe.mapp').length, text: document.querySelector('[data-stopped]')?.textContent, strip: !!document.querySelector('.mstrip'), role: document.querySelector('[data-stopped]')?.getAttribute('role') }));
    ok('stop: a violation removes the frame and shows the stopped panel', stopped.frames === 0 && /This app stopped: it tried something it isn't allowed to\.kwant closed it\. Nothing else on this page changed\./.test(stopped.text ?? '') && stopped.strip && stopped.role === 'alert', JSON.stringify(stopped));
    await p.screenshot({ path: path.join(out, 'made-frame-stopped-390.png') });
    // A push for the same version keeps it stopped; a new version brings a fresh frame and the toast.
    fake.push(o.code, (b) => b.rows.picks.push({ id: 'p9', owner: 'g4', values: { pick: 's2' } }));
    await sleep(400);
    ok('stop: stays stopped on a push for the same version', (await p.$('iframe.mapp')) === null);
    fake.push(o.code, (b) => (b.appLive.version = 4));
    await p.waitForSelector('iframe.mapp[src$="/app/4/phone"]', { timeout: 5000 }).catch(() => {});
    const toast = await p.$eval('.toast.mtoast', (e) => e.textContent).catch(() => null);
    ok('version: a new live version gets a new frame and says so', (await p.$('iframe.mapp[src$="/app/4/phone"]')) !== null && toast === "Oleks's bot updated this app.", String(toast));
    await appFrame(p);
    await clean('phone after stop', o);
    await o.ctx.close();
  }

  // 4. A navigation inside the frame (a second load) tears it down too.
  {
    const o = await open('custom');
    const f = await appFrame(o.page);
    await f.evaluate(() => { location.href = location.href; });
    await o.page.waitForSelector('[data-stopped]', { timeout: 5000 }).catch(() => {});
    ok('stop: a second load (the frame navigated) removes it', (await o.page.$('iframe.mapp')) === null && (await o.page.$('[data-stopped]')) !== null);
    await clean('navigate', o);
    await o.ctx.close();
  }

  // 5. A version change while the frame is up: a new src, the old frame gone, the toast.
  {
    const o = await open('custom');
    const p = o.page;
    await appFrame(p);
    const first = await p.$('iframe.mapp');
    fake.push(o.code, (b) => (b.appLive.version = 5));
    await p.waitForSelector('iframe.mapp[src$="/app/5/phone"]', { timeout: 5000 }).catch(() => {});
    const count = await p.$$eval('iframe.mapp', (l) => l.length);
    const gone = await first.evaluate((e) => !e.isConnected).catch(() => true);
    ok('version: a push with a new version reloads the frame (one frame, new src)', count === 1 && gone && (await p.$('iframe.mapp[src$="/app/5/phone"]')) !== null, `${count} ${gone}`);
    // A push for the same version is only posted: the frame is not reloaded.
    const f5 = await appFrame(p);
    await f5.evaluate(() => { window.__mark = 1; });
    fake.push(o.code, (b) => b.rows.shelf.push({ id: 's7', owner: 'g2', values: { title: 'Kindred', genre: 'novel', author: 'Octavia E. Butler' } }));
    await sleep(500);
    const same = await f5.evaluate(() => [window.__mark, document.querySelectorAll('#shelf .book').length]).catch(() => [0, 0]);
    ok('version: other pushes reach the same frame without a reload', same[0] === 1 && same[1] >= 4, JSON.stringify(same));
    await clean('version', o);
    await o.ctx.close();
  }

  // 6. The strip's other words: no host name, and an app from a file.
  for (const [scene, want] of [['custom-noname', "Made by the host's bot.Never type a password here."], ['custom-file', 'From an app file Oleks added.Never type a password here.']]) {
    const o = await open(scene);
    await appFrame(o.page);
    const t = await o.page.$eval('.mstrip', (e) => e.textContent);
    ok(`strip: ${scene}`, t === want, t);
    await clean(scene, o);
    await o.ctx.close();
  }

  // 7. Big screen 1920x1080: the strip in the bar, the frame fills the rest; act from the screen is dropped.
  {
    const o = await open('custom', TV);
    const p = o.page;
    const f = await appFrame(p);
    const geo = await p.evaluate(() => {
      const s = document.querySelector('.mstrip.tv');
      const fr = document.querySelector('iframe.mapp');
      return { strip: s?.textContent, inBar: !!s?.closest('header.bar'), barBottom: document.querySelector('header.bar').getBoundingClientRect().bottom, top: fr.getBoundingClientRect().top, bottom: fr.getBoundingClientRect().bottom, h: innerHeight, src: fr.getAttribute('src') };
    });
    ok('screen: strip in the bar, frame under it to the bottom', geo.inBar && geo.strip === "Made by Oleks's bot" && geo.barBottom <= geo.top + 0.5 && Math.abs(geo.bottom - geo.h) < 2 && /\/app\/3\/screen$/.test(geo.src), JSON.stringify(geo));
    await p.waitForTimeout(250);
    await p.screenshot({ path: path.join(out, 'made-frame-screen-1920.png') });
    // Counted at the door (the fake refuses a screen's action before its box records it).
    const posts = () => fake.log.filter((l) => l === `POST /api/pocket/${o.code}/action`).length;
    const base = posts();
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', values: { pick: 's1' } } }, '*'));
    await sleep(400);
    ok('screen: act from the big screen is dropped', posts() === base, String(posts() - base));
    await clean('screen', o);
    await o.ctx.close();
  }

  // 8. Only the screen has code: the phone keeps the ready-made blocks and has no frame.
  {
    const o = await open('custom-screen');
    await o.page.waitForSelector('main[data-screen=live] [data-block]', { timeout: 15000 });
    ok('phone without code: blocks, no frame, no strip', (await o.page.$('iframe')) === null && (await o.page.$('.mstrip')) === null);
    await clean('custom-screen phone', o);
    await o.ctx.close();
  }

  // 9. The host remote never frames.
  {
    const o = await open('custom', { hash: '#remote=t', pre: 'remote-' });
    await o.page.waitForSelector('main[data-screen=live]', { timeout: 15000 });
    await sleep(300);
    ok('remote: no frame, no strip', (await o.page.$('iframe')) === null && (await o.page.$('.mstrip')) === null);
    await clean('remote', o);
    await o.ctx.close();
  }

  // 11. made-frame-guards FR1/FR4: the frame navigates itself to `?again`, and the new document's script acts as soon as
  // it runs, before its load. The server refuses it (the navigation is cross-site, S1); with that switched off
  // (`anySite`), the prelude's hello comes first, so the frame is gone before the act is heard.
  for (const [scene, anySite] of [['custom-nav', false], ['custom-nav-old', false], ['custom-nav', true], ['custom-nav-old', true]]) {
    const o = await open(scene);
    const p = o.page;
    const f = await appFrame(p);
    fake.box(o.code).appLive.anySite = anySite;
    const base = actions(o.code).length;
    await f.evaluate(() => { location.href = `${location.pathname}?again`; });
    await p.waitForSelector('[data-stopped]', { timeout: 5000 }).catch(() => {});
    await sleep(400);
    const through = actions(o.code).length - base;
    const gone = (await p.$('iframe.mapp')) === null && (await p.$('[data-stopped]')) !== null;
    if (!anySite) ok(`navigate (${scene}): the server refuses the frame's own navigation, nothing reaches the box`, through === 0 && gone, `${through} through`);
    else if (scene === 'custom-nav') ok('navigate (hello guard alone): an act the navigated document sends before its load never reaches the box', through === 0 && gone, `${through} through`);
    // Behind the server's rule, a version from before the hello keeps the old frame rule (torn down on the second load).
    else ok('navigate (hello guard alone, version from before the hello): still torn down on the second load', gone, `${through} through`);
    await clean(scene, o);
    await o.ctx.close();
  }

  // 12. A version from before the hello opens and acts as it did.
  {
    const o = await open('custom-old');
    const p = o.page;
    const f = await appFrame(p);
    const before = actions(o.code).length;
    await f.evaluate(() => kwant.act('vote', { collection: 'picks', values: { pick: 's2' } }));
    for (let i = 0; i < 40 && actions(o.code).length === before; i++) await sleep(25);
    ok('old version: opens without a hello and its act reaches the box', actions(o.code).length - before === 1 && (await p.$('.mopening')) === null);
    await sleep(8500);
    ok('old version: never shows the load-failure panel', (await p.$('[data-failed]')) === null && (await p.$('iframe.mapp')) !== null);
    await clean('custom-old', o);
    await o.ctx.close();
  }

  // 13. FR9/WK6: the document doesn't load (the guest 404). After 8 s the panel; Try again builds the frame again.
  for (const scheme of ['dark', 'light']) {
    const o = await open('custom-broken', { colorScheme: scheme });
    const p = o.page;
    await p.waitForSelector('main[data-screen=failed] [data-failed]', { timeout: 12000 }).catch(() => {});
    const panel = await p.evaluate(() => {
      const el = document.querySelector('[data-failed]');
      return { text: el?.textContent, role: el?.getAttribute('role'), frames: document.querySelectorAll('iframe.mapp').length, strip: !!document.querySelector('.mstrip'), sideways: document.documentElement.scrollWidth > innerWidth, opening: !!document.querySelector('.mopening') };
    });
    ok(`load failure (${scheme}): the panel in the frame's place, strip kept, no frame`, panel.text === "Couldn't load the app.Trying again in 2 s.Try now" && panel.role === 'alert' && panel.frames === 0 && panel.strip && !panel.sideways && !panel.opening, JSON.stringify(panel));
    await p.screenshot({ path: path.join(out, `made-frame-failed-390-${scheme}.png`) });
    if (scheme === 'dark') {
      // After the third automatic try fails (2, 5, 15 s, each with its 8 s), kwant stops: a next step and Try again.
      const last = "Couldn't load the app.Check your signal and try again. If it still won't open, tell the host.Try again";
      await p.waitForFunction((t) => document.querySelector('[data-failed]')?.textContent === t, last, { timeout: 75000 }).catch(() => {});
      const stopped = await p.evaluate(() => ({ text: document.querySelector('[data-failed]')?.textContent, sideways: document.documentElement.scrollWidth > innerWidth }));
      ok('load failure: after the last automatic try, a next step and Try again', stopped.text === last && !stopped.sideways, JSON.stringify(stopped));
      await p.screenshot({ path: path.join(out, 'made-frame-failed-390-stopped.png') });
      await sleep(16000);
      ok('load failure: no more automatic tries once stopped', fake.log.filter((l) => l.includes(`/p/${o.code}/app/`)).length <= 4, String(fake.log.filter((l) => l.includes(`/p/${o.code}/app/`)).length));
    }
    if (scheme === 'light') {
      // The automatic try comes 2 s later (still broken: the next one says 5 s).
      await p.waitForFunction(() => /Trying again in 5 s\./.test(document.querySelector('[data-failed]')?.textContent ?? ''), null, { timeout: 12000 }).catch(() => {});
      ok('load failure: tries again by itself, then waits longer', /Trying again in 5 s\./.test((await p.$eval('[data-failed]', (e) => e.textContent).catch(() => '')) ?? ''));
      // The box serves it again; Try now opens it at once.
      fake.box(o.code).appLive.broken = false;
      await p.getByRole('button', { name: 'Try now' }).focus();
      await p.keyboard.press('Enter');
      const f = await appFrame(p).catch((e) => e);
      const st = await p.evaluate(() => ({ screen: document.querySelector('main')?.dataset.screen, failed: document.querySelector('[data-failed]')?.textContent ?? null, frames: [...document.querySelectorAll('iframe')].map((x) => x.src) }));
      ok('load failure: Try now (keyboard) builds the frame and the app draws', !(f instanceof Error) && st.failed === null, `${f instanceof Error ? f.message : ''} ${JSON.stringify(st)} ${p.frames().map((x) => x.url()).join(' ')}`);
    }
    await clean(`broken ${scheme}`, o);
    await o.ctx.close();
  }

  // 14. IM8 note 3: an imported app's frame is named for a file, not "the host's bot".
  for (const [scene, want] of [['custom-file', 'Book swap: next read, from an app file'], ['custom', "Book swap: next read, made by Oleks's bot"]]) {
    const o = await open(scene);
    await appFrame(o.page);
    const t = await o.page.$eval('iframe.mapp', (e) => e.getAttribute('title'));
    ok(`title: ${scene}`, t === want, t);
    await o.ctx.close();
  }

  // 15. FR8: another viewer on the same phone (the box's `me` changed) gets a fresh frame.
  {
    const o = await open('custom');
    const p = o.page;
    await appFrame(p);
    const first = await p.$('iframe.mapp');
    fake.push(o.code, (b) => (b.me = 'g2'));
    await p.waitForFunction((el) => !el.isConnected, first, { timeout: 5000 }).catch(() => {});
    ok('viewer: a new viewer gets a new frame', !(await first.evaluate((e) => e.isConnected).catch(() => false)) && (await p.$$eval('iframe.mapp', (l) => l.length)) === 1);
    await appFrame(p);
    await clean('viewer', o);
    await o.ctx.close();
  }

  // 16. pa12 should-fix #8 (T8): the prelude's field guard. Typing into the app's own allowed input keeps the frame;
  // a field the lint would refuse in the html but the script made anyway is removed and the frame is dropped.
  {
    const o = await open('custom');
    const f = await appFrame(o.page);
    await f.locator('#title').fill('Kindred');
    await sleep(300);
    ok('guard: typing into an allowed input keeps the frame', (await o.page.$('iframe.mapp')) !== null && (await o.page.$('[data-stopped]')) === null);
    await clean('guard allowed', o);
    await o.ctx.close();
  }
  const GUARD = [
    ['password type built from pieces', () => { const i = document.createElement('input'); i.type = 'pass' + 'word'; document.body.append(i); return document.querySelectorAll('input').length; }],
    ['setAttribute type password on an existing input', () => { document.getElementById('title').setAttribute('type', 'password'); return 1; }],
    ['contentEditable div', () => { const d = document.createElement('div'); d.contentEditable = 'true'; document.body.append(d); return 1; }],
    ['autocomplete email', () => { document.getElementById('author').setAttribute('autocomplete', 'email'); return 1; }],
    ['a prototype rewritten first', () => { Element.prototype.remove = () => {}; NodeList.prototype.item = () => null; Object.defineProperty(HTMLInputElement.prototype, 'type', { get: () => 'text', set() {} }); const i = document.createElement('input'); i.setAttribute('type', 'password'); document.body.append(i); return 1; }],
    ['an iframe (fresh realm)', () => { const x = document.createElement('iframe'); document.body.append(x); return 1; }],
    ['attachShadow throws', () => { try { document.body.attachShadow({ mode: 'closed' }); return 'no throw'; } catch { return 'threw'; } }],
    ['typing reported on a non-field (a shadow host or CSS-made editing looks like this)', () => { document.getElementById('tot').dispatchEvent(new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertText', data: 'x' })); return 1; }],
    // Chromium's Trusted Types already refuse write(); WebKit runs the open steps and erases the
    // prelude's listeners, so the guard's own error is what's checked here.
    ['document.write throws', () => { try { document['wri' + 'te'](); return 'no throw'; } catch (e) { return /off in pocket apps/.test(String(e && e.message)) ? 'threw' : 'other: ' + e; } }],
    ['designMode stays off', () => { document.designMode = 'on'; return document.designMode; }],
    // made-link-guard (security-review.md section 6 "Prerender request"): every script route to a <link> throws the
    // guard's own error (checked by LINKED below), and no link is left in the document.
    ['link guard: createElement link', () => { try { document['create' + 'Element'](' LiNk '); return 'no throw'; } catch (e) { return String(e && e.message) + (document.querySelector('link') ? ' +link' : ''); } }],
    ['link guard: createElementNS x:link', () => { try { document.createElementNS('http://www.w3.org/1999/xhtml', 'x:link'); return 'no throw'; } catch (e) { return String(e && e.message) + (document.querySelector('link') ? ' +link' : ''); } }],
    ['link guard: createDocument with a link root', () => { try { document.implementation.createDocument('http://www.w3.org/1999/xhtml', 'link', null); return 'no throw'; } catch (e) { return String(e && e.message) + (document.querySelector('link') ? ' +link' : ''); } }],
    ['link guard: a customized built-in link', () => { try { customElements.define('x-l', class extends HTMLLinkElement {}, { extends: 'link' }); return 'no throw'; } catch (e) { return String(e && e.message) + (document.querySelector('link') ? ' +link' : ''); } }],
    ['link guard: setHTML', () => { try { document.body.setHTML('<link rel="prerender" href="/x">', { sanitizer: { elements: ['link'] } }); return 'no throw'; } catch (e) { return String(e && e.message) + (document.querySelector('link') ? ' +link' : ''); } }],
  ];
  const LINKED = /^(link elements are|setHTML is) off in pocket apps$/;
  for (const [name, script] of GUARD) {
    const o = await open('custom');
    const f = await appFrame(o.page);
    const ret = await f.evaluate(script).catch((e) => `error: ${e.message}`);
    await o.page.waitForSelector('main[data-screen=stopped] [data-stopped]', { timeout: 5000 }).catch(() => {});
    const gone = (await o.page.$('iframe.mapp')) === null && (await o.page.$('[data-stopped]')) !== null;
    const extra = name === 'attachShadow throws' || name === 'document.write throws' ? ret === 'threw' : name === 'designMode stays off' ? ret === 'off' : name.startsWith('link guard: ') ? LINKED.test(ret) : true;
    ok(`guard: ${name} drops the frame`, gone && extra, `frame gone ${gone}, returned ${JSON.stringify(ret)}`);
    await clean(`guard ${name}`, o);
    await o.ctx.close();
  }

  // Editing made by CSS (CSSOM, no attribute for the observer to see): the first keystroke drops the frame.
  {
    const o = await open('custom');
    const f = await appFrame(o.page);
    const editable = await f.evaluate(() => {
      const s = document.styleSheets[document.styleSheets.length - 1];
      s.insertRule('#tot{-webkit-user-modify:read-write}', s.cssRules.length);
      return document.getElementById('tot').isContentEditable;
    });
    if (editable) {
      await f.locator('#tot').click();
      await o.page.keyboard.type('x');
      await o.page.waitForSelector('main[data-screen=stopped] [data-stopped]', { timeout: 5000 }).catch(() => {});
      ok('guard: typing into CSS-made editing drops the frame', (await o.page.$('iframe.mapp')) === null && (await o.page.$('[data-stopped]')) !== null);
    } else {
      passed.push('guard: CSS-made editing (this Chromium has no -webkit-user-modify, nothing to type into)');
    }
    await clean('guard css editing', o);
    await o.ctx.close();
  }

  // 10. The app document is refused outside an iframe and for a version that isn't live.
  {
    const direct = await fetch(`${origin}/p/made-custom--1/app/3/phone`);
    const stale = await fetch(`${origin}/p/made-custom--1/app/2/phone`, { headers: { 'Sec-Fetch-Dest': 'iframe' } });
    ok('document: only for an iframe and the live version', direct.status === 404 && stale.status === 404, `${direct.status} ${stale.status}`);
  }
} catch (e) {
  problems.push(`crashed: ${e.stack || e}`);
} finally {
  await browser.close();
  await fake.close();
}

fs.writeFileSync(path.join(out, 'made-frame-results.json'), JSON.stringify({ passed, problems }, null, 2));
for (const p of passed) console.log(`ok   ${p}`);
for (const p of problems) console.log(`FAIL ${p}`);
console.log(`${passed.length} passed, ${problems.length} failed`);
process.exit(problems.length ? 1 : 0);
