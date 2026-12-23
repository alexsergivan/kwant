// kwant Life, life-today-small-fixes, in a real Chromium on fixtures: Today filling its area, an empty Today (apps
// connected, none, and a server that takes no notes), cards, Coming up, a note sent, and Reconnect in Your apps.
// 390 and 1280, light and dark, 1440 for the width, and 200% text at 390. Every /api call is answered here: no server.
// Fails on: a page error, sideways scrolling, a word broken over two lines, cut text, a tap target under 44 px on the
// phone, a page narrower than its area, or any expectation below.
// Usage (from frontend/): PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node e2e/life-today-small-fixes.mjs <out dir>
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadBundled } from '../tests/bundle.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const front = path.resolve(here, '..');
const out = path.resolve(process.argv[2] || 'life-today-small-fixes-shots');
fs.mkdirSync(out, { recursive: true });
const fx = await loadBundled(`export { LIFE_TODAY, LIFE_TODAY_CAUGHT_UP } from './src/life/fixture'; export { PREP_READY_TRIP } from './src/life/prepFixture';`);

// ── Build the page ──────────────────────────────────────────────────────────────────────────────
const root = path.join(front, 'e2e', '.life-today-small-fixes');
const dist = path.join(root, 'dist');
fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(root, { recursive: true });
const styles = [...fs.readFileSync(path.join(front, 'src/main.tsx'), 'utf8').matchAll(/^import '\.\/(styles\/[^']+\.css)';$/gm)].map((m) => m[1]);
// The page sits in a flex row, as in App.tsx: that is what left it 782 px wide.
fs.writeFileSync(
  path.join(root, 'entry.tsx'),
  `${styles.map((s) => `import '../../src/${s}';`).join('\n')}
import React from 'react';
import { createRoot } from 'react-dom/client';
import { TodayPage } from '../../src/components/life/TodayPage';
createRoot(document.getElementById('root')!).render(
  <div data-page style={{ height: '100dvh', display: 'flex' }}><TodayPage spaceId="spc_1" phone={innerWidth < 800} onOpenSettings={() => {}} onOpenMenu={() => {}} /></div>,
);
`,
);
const html = fs.readFileSync(path.join(front, 'index.html'), 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<script type="module" src="./entry.tsx"></script>');
fs.writeFileSync(path.join(root, 'index.html'), html);
const { build } = await import('vite');
const react = (await import('@vitejs/plugin-react')).default;
const whatsnew = { name: 'whatsnew-stub', resolveId: (id) => (id === 'virtual:kwant-whatsnew' ? '\0wn' : null), load: (id) => (id === '\0wn' ? 'export const entries = []; export const changelog = {};' : null) };
try {
  await build({ root, configFile: false, logLevel: 'warn', publicDir: path.join(front, 'public'), plugins: [react(), whatsnew], css: { postcss: front }, build: { outDir: dist, emptyOutDir: true, reportCompressedSize: false, chunkSizeWarningLimit: 1e9 } });
} catch (e) {
  fs.rmSync(root, { recursive: true, force: true });
  console.error(`life-today-small-fixes: Today doesn't build: ${String(e.message).split('\n')[0]}`);
  process.exit(1);
}
const server = http.createServer((req, res) => {
  const u = new URL(req.url, 'http://x');
  let f = path.join(dist, decodeURIComponent(u.pathname));
  if (!f.startsWith(dist) || !fs.existsSync(f) || fs.statSync(f).isDirectory()) f = path.join(dist, 'index.html');
  const type = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.woff2': 'font/woff2', '.png': 'image/png' }[path.extname(f)] || 'application/octet-stream';
  res.writeHead(200, { 'content-type': type });
  fs.createReadStream(f).pipe(res);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const origin = `http://127.0.0.1:${server.address().port}`;

// ── The Life routes ─────────────────────────────────────────────────────────────────────────────
const clone = (x) => JSON.parse(JSON.stringify(x));
const NOTHING = { on: true, now: '2026-12-14T13:30:00Z', tz: 'Europe/Berlin', hello: { ready: 0, handled_today: 0, first_time: false }, live: [], ready: [], sending: [], coming: [], done_quietly: [], budget: { used: 0, max: 3 } };
const FULL = { ...clone(fx.LIFE_TODAY), hello: { ...fx.LIFE_TODAY.hello, name: 'Alex' }, prepares: true };
const UNSURE = { ...clone(fx.PREP_READY_TRIP), moment_id: 'lmom_unsure', version: 1, state: 'ready', needs: null, changed: null, title: 'Your flight home', act_by: '2026-12-15', uncertain: [{ key: 'back', options: ['14:05', '14:55'], question: 'Which one is right: 14:05 or 14:55?', quotes: [], held: 'The return trip waits until you pick. The rest is ready.' }] };
const COMING = { ...clone(fx.LIFE_TODAY_CAUGHT_UP), hello: { ...fx.LIFE_TODAY_CAUGHT_UP.hello, name: 'Alex' }, prepares: true, coming: fx.LIFE_TODAY.coming };
const src = (kind, last_status = 'ok') => ({ id: `src_${kind}`, kind, label: kind, enabled: true, last_sync_at: null, last_status, last_error: null });
const tile = (id, group, kind, name, over) => ({ id, group, kind, name, reads: 'Only bookings, tickets and receipts', sends: true, kept: 'composio', route: 'quick', meta: 'Reads to learn · sends only when you tap Send · sign-in kept by Composio', state: 'connected', source_id: `src_${id}`, ...over });
const TILES = [tile('google_calendar', 'calendar', 'composio_calendar', 'Google Calendar', { reads: 'Your events and invitations', seen: { events: 12 } }), tile('gmail', 'email', 'composio_gmail', 'Gmail', { state: 'reconnect_to_send' })];
const OB = { step: 'done', skipped: [], done_at: '2026-12-10T09:00:00Z', started_at: '2026-12-10T08:50:00Z', later_at: null, first_read_at: null, life_on: true, can_quick_connect: { mode: 'composio', reason: null }, tiles: TILES };

const { chromium } = await import(process.env.PW_CORE || 'playwright-core').then((x) => x.default ?? x);
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
let failed = 0;
const fail = (cfg, why) => {
  failed += 1;
  console.error(`✖ ${cfg.name}: ${why}`);
};
const expect = (cfg, ok, why) => ok || fail(cfg, why);

async function open(cfg, w) {
  const ctx = await browser.newContext({ viewport: { width: cfg.width, height: cfg.width < 800 ? 844 : 900 }, colorScheme: cfg.theme, reducedMotion: 'reduce', hasTouch: cfg.width < 800, locale: 'en-US', timezoneId: 'Europe/Berlin' });
  const page = await ctx.newPage();
  page.log = [];
  page.on('pageerror', (e) => page.log.push(`page error: ${e.message}`));
  await page.route('**/api/**', (route) => {
    const req = route.request();
    const p = new URL(req.url()).pathname;
    const json = (status, data) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(data) });
    if (p === '/api/life/today') return json(200, w.today);
    if (p === '/api/life/onboarding' && !w.old) return json(200, OB);
    if (p === '/api/life/sources') return json(200, { sources: w.sources ?? [] });
    if (p === '/api/life/about') return json(200, { facts: [{ key: 'name', value: 'Alex' }] });
    if (p === '/api/life/tell' && !w.old) return req.method() === 'POST' ? json(200, { signals: [{ signal_id: 'sig_1', moment_id: 'lmom_1' }] }) : json(405, {});
    return route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html>' });
  });
  await page.addInitScript((t) => {
    localStorage.setItem('kwnt.theme', t);
  }, cfg.theme);
  if (cfg.text) await page.addInitScript((t) => document.addEventListener('DOMContentLoaded', () => (document.documentElement.style.fontSize = t)), cfg.text);
  await page.goto(`${origin}/?theme=${cfg.theme}`);
  return { ctx, page };
}

/** Checks what is on screen and takes the shot, with the page's own scroller grown to show all of it. */
async function look(cfg, page, name, box = '[data-life-today]') {
  await page.waitForTimeout(250);
  const f = await page.evaluate(({ phone, box }) => {
    const area = document.querySelector(box);
    const vis = (e) => {
      const r = e.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' && !e.closest('.sr-only');
    };
    // A small button may carry a larger tap area in ::before or ::after.
    const high = (e) => Math.max(e.getBoundingClientRect().height, parseFloat(getComputedStyle(e, '::before').height) || 0, parseFloat(getComputedStyle(e, '::after').height) || 0);
    const broken = [];
    const cut = [];
    const walk = document.createTreeWalker(area, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const e = n.parentElement;
      if (!vis(e)) continue;
      for (const w of n.textContent.matchAll(/[\p{L}\p{N}’]+/gu)) {
        const r = document.createRange();
        r.setStart(n, w.index);
        r.setEnd(n, w.index + w[0].length);
        const rects = [...r.getClientRects()].filter((x) => x.width > 0);
        if (new Set(rects.map((x) => Math.round(x.top))).size > 1) broken.push(w[0]);
        const b = r.getBoundingClientRect();
        if (b.right > innerWidth + 0.5 || b.left < -0.5) cut.push(w[0]);
        for (let p = e; p && p !== area; p = p.parentElement) {
          if (p.matches('.overflow-y-auto') || getComputedStyle(p).overflow === 'visible') continue;
          const c = p.getBoundingClientRect();
          if (b.right > c.right + 1 || b.bottom > c.bottom + 1) cut.push(w[0]);
        }
        const btn = e.closest('button, a, label, li, section[class*="ring-"]');
        const c = btn?.getBoundingClientRect();
        if (c && (b.right > c.right + 1 || b.left < c.left - 1 || b.bottom > c.bottom + 1 || b.top < c.top - 1)) cut.push(w[0]);
      }
    }
    const main = area.querySelector('.overflow-y-auto');
    return {
      broken: [...new Set(broken)],
      cut: [...new Set(cut)],
      small: phone ? [...area.querySelectorAll('button, a')].filter(vis).map((e) => [(e.getAttribute('aria-label') || e.textContent).trim().slice(0, 30), Math.round(high(e))]).filter(([, h]) => h < 44) : [],
      sideways: document.documentElement.scrollWidth > innerWidth + 1 || (main && main.scrollWidth > main.clientWidth + 1),
      wide: main ? [...main.querySelectorAll('*')].filter((e) => vis(e) && e.getBoundingClientRect().right > main.getBoundingClientRect().right + 1).slice(0, 4).map((e) => `${e.tagName} ${e.textContent.trim().slice(0, 30)}`) : [],
      width: Math.round(area.getBoundingClientRect().width),
      lines: area.matches('[data-life-today]') ? area.querySelectorAll('[role="status"]:not([data-ob-resume]), [aria-live]').length : 1,
      height: main ? innerHeight + main.scrollHeight - main.clientHeight : innerHeight,
    };
  }, { phone: cfg.width < 800, box });
  expect(cfg, !f.sideways, `${name}: scrolls sideways ${JSON.stringify(f.wide)}`);
  expect(cfg, !f.broken.length, `${name}: broken inside a word ${JSON.stringify(f.broken)}`);
  expect(cfg, !f.cut.length, `${name}: cut text ${JSON.stringify(f.cut)}`);
  expect(cfg, !f.small.length, `${name}: small targets ${JSON.stringify(f.small)}`);
  expect(cfg, f.width === cfg.width, `${name}: ${f.width} px wide in ${cfg.width}`);
  expect(cfg, f.lines === 1, `${name}: ${f.lines} status lines`);
  for (const l of page.log.splice(0)) fail(cfg, `${name}: ${l}`);
  await page.evaluate((h) => (document.querySelector('[data-page]').style.height = `${h}px`), f.height);
  await page.screenshot({ path: path.join(out, `${name}-${cfg.name}.png`), fullPage: true, animations: 'disabled' });
  await page.evaluate(() => (document.querySelector('[data-page]').style.height = '100dvh'));
}

const has = (page, s) => page.getByText(s, { exact: true }).first().isVisible();
const SCENES = {
  'empty-connected': [{ today: NOTHING, sources: [src('composio_gmail'), src('composio_calendar')] }, '[data-life-empty]', async (cfg, page) => {
    expect(cfg, await has(page, 'Nothing needs you, Alex'), 'empty-connected: no heading');
    expect(cfg, await has(page, 'I’m watching your calendar and Gmail. Tell me one thing if it’s not there.'), 'empty-connected: no line');
  }],
  'empty-none': [{ today: NOTHING }, '[data-life-empty]', async (cfg, page) => {
    expect(cfg, await has(page, 'Connect a calendar'), 'empty-none: no button');
  }],
  'empty-no-notes': [{ today: NOTHING, old: true }, '[data-life-empty]', async (cfg, page) => {
    await page.waitForTimeout(150);
    expect(cfg, (await page.locator('form').count()) === 0, 'empty-no-notes: the text box is there');
  }],
  cards: [{ today: { ...FULL, ready: [UNSURE, FULL.ready[0]] } }, '[data-prep-card]', async (cfg, page) => {
    expect(cfg, !(await has(page, 'You just say yes')), 'cards: "You just say yes" beside a question');
  }],
  coming: [{ today: COMING }, '[data-coming]', async (cfg, page) => {
    expect(cfg, (await page.locator('[data-ready-by]').count()) > 0, 'coming: no "ready by" line');
  }],
};
async function run(cfg) {
  for (const name of cfg.only ?? Object.keys(SCENES)) {
    const [w, first, check] = SCENES[name];
    const { ctx, page } = await open(cfg, w);
    try {
      await page.locator(first).first().waitFor({ timeout: 8000 });
      await check(cfg, page);
      await look(cfg, page, name);
      if (name === 'coming') {
        await page.getByPlaceholder('Tell kwant what’s coming').fill('Dentist Thursday 15:30');
        await page.getByRole('button', { name: 'Tell kwant' }).click();
        await page.locator('[data-tell-note]', { hasText: 'Got it. I’ll prepare it and show you here.' }).waitFor({ timeout: 3000 });
        await look(cfg, page, 'told');
      }
      if (name === 'empty-none' && !cfg.text) {
        await page.getByRole('button', { name: 'Connect a calendar' }).click();
        await page.locator('[data-problem="reconnect_to_send"]').waitFor({ timeout: 3000 });
        expect(cfg, !(await page.getByText('More when we’re done here').count()), 'apps: promises a later step');
        await look(cfg, page, 'apps-reconnect', '[data-life-onboarding]');
      }
    } catch (e) {
      fail(cfg, `${name} threw: ${e.message.split('\n')[0]}`);
    } finally {
      await ctx.close();
    }
  }
}
const CONFIGS = [];
for (const theme of ['light', 'dark']) {
  CONFIGS.push({ name: `390-${theme}`, width: 390, theme }, { name: `1280-${theme}`, width: 1280, theme }, { name: `390-200pct-${theme}`, width: 390, theme, text: '200%' });
}
CONFIGS.push({ name: '1440-light', width: 1440, theme: 'light', only: ['empty-connected', 'cards', 'coming'] });
const rows = CONFIGS.filter((c) => !process.env.ONLY || c.name.includes(process.env.ONLY));
await Promise.all([0, 1, 2].map(async () => {
  for (let next = rows.shift(); next; next = rows.shift()) await run(next);
}));
await browser.close();
server.close();
fs.rmSync(root, { recursive: true, force: true });
console.log(failed ? `life-today-small-fixes: ${failed} problems` : `life-today-small-fixes: all good, shots in ${out}`);
process.exit(failed ? 1 : 0);
