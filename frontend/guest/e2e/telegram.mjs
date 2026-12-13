// tg-mini-app (santa-public/telegram-mini-app.md, Iris's PR 2): the guest page as a Telegram Mini App, in a real Chrome
// under pa1's pocket CSP, from the fakes (desk-santa-tg, desk-santa-join-tg, k7xq2m). Telegram's app is stubbed with an
// init script (window.TelegramWebviewProxy records each event); the launch params are the hash Telegram opens with.
// Checks: the bridge says ready and expand and sets Telegram's header and background to the page's own background;
// light and dark follow Telegram's theme; Send in Telegram leads the ready card and opens t.me/share/url with the join
// code only; a start param for another Santa moves the tab there; the join name is prefilled; no request carries
// Telegram data; outside Telegram the bridge chunk is never fetched and the page is as before.
// Shoots 390 px (2x) in Telegram light and dark, and outside Telegram.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/telegram.mjs <out dir>
// Needs the built page in frontend/dist/pocket (npm run build:guest).
import fs from 'node:fs';
import path from 'node:path';
import { startFake } from '../fake/server.mjs';
import { CSP } from '../fake/views.mjs';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'guest-shots');
fs.mkdirSync(out, { recursive: true });
const fake = await startFake({ port: 0, actionDelayMs: 150 });
const origin = `http://127.0.0.1:${fake.port}`;
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
let n = 0;

const USER = { id: 987654321, first_name: 'Olena', last_name: 'K', username: 'olena_secret', photo_url: 'https://t.me/i/userpic/320/olena.jpg' };
const THEME = { light: { bg_color: '#ffffff', text_color: '#000000', button_color: '#2481cc' }, dark: { bg_color: '#17212b', text_color: '#f5f5f5', button_color: '#5288c1' } };
const SECRETS = ['987654321', 'olena_secret', 'userpic', 'query_id', 'AAHdF6IQ', 'tgWebApp', 'auth_date'];
const launch = ({ dark, start } = {}) => {
  const data = new URLSearchParams({ query_id: 'AAHdF6IQAAAAAN0XohDhrOrc', user: JSON.stringify(USER), auth_date: '1765300000', ...(start ? { start_param: start } : {}), hash: 'c501b71e775f74ce10e377dea85a7ea24ecd640b' });
  return `#${new URLSearchParams({ tgWebAppData: data.toString(), tgWebAppVersion: '8.0', tgWebAppPlatform: 'ios', tgWebAppThemeParams: JSON.stringify(dark ? THEME.dark : THEME.light) })}`;
};

async function open(code, { dark = false, seated = false, telegram = true, hash = '', search = '' } = {}) {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, locale: 'en-US', timezoneId: 'Europe/Lisbon', colorScheme: dark ? 'dark' : 'light' });
  await ctx.addInitScript((tg) => {
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
    window.__tg = [];
    if (tg) window.TelegramWebviewProxy = { postEvent: (type, data) => window.__tg.push([type, JSON.parse(data)]) };
  }, telegram);
  if (seated) await ctx.addCookies([{ name: `kp_${code}`, value: 'fake', url: `${origin}/api/pocket/${code}` }]);
  const page = await ctx.newPage();
  const log = [];
  const requests = [];
  // A 401 before the join and the fake's own 404s are the page's normal start; anything else the console says is a problem.
  page.on('console', (m) => !/Failed to load resource/.test(m.text()) && log.push(`console: ${m.text()}`));
  page.on('response', (r) => r.status() === 404 && log.push(`404: ${r.url()}`));
  page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
  page.on('request', (r) => {
    const u = r.url();
    requests.push(`${u} ${r.postData() ?? ''} ${JSON.stringify(r.headers())}`);
    if (!u.startsWith('http://127.0.0.1:') && !u.startsWith('ws://127.0.0.1:') && !u.startsWith('data:')) log.push(`third-party request: ${u}`);
  });
  const res = await page.goto(`${origin}/p/${code}${search}${hash}`);
  if (res.headers()['content-security-policy'] !== CSP) problems.push(`${code}: wrong CSP header`);
  return { ctx, page, log, requests };
}

async function shot(p, file, wait) {
  try {
    await p.page.waitForSelector(wait, { timeout: 15000 });
  } catch {
    problems.push(`${file}: never showed ${wait}`);
  }
  await p.page.waitForTimeout(400);
  await p.page.screenshot({ path: path.join(out, `${file}.png`), fullPage: true });
  for (const x of await p.page.evaluate(() => window.__violations)) problems.push(`${file}: CSP violation: ${x}`);
  for (const x of p.log.splice(0)) problems.push(`${file}: ${x}`);
  const layout = await p.page.evaluate(() => {
    const small = [];
    for (const el of document.querySelectorAll('button, input:not(.vh), select, a')) {
      const r = el.tagName === 'INPUT' && el.closest('label') ? el.closest('label').getBoundingClientRect() : el.getBoundingClientRect();
      if (!r.width || !r.height || getComputedStyle(el).visibility === 'hidden') continue;
      if (el.closest('p, li, footer') && el.tagName === 'A' && !el.classList.contains('gbtn')) continue;
      if (r.height < 44 || r.width < 44) small.push(`${el.tagName.toLowerCase()}.${el.className} "${(el.textContent || '').trim().slice(0, 24)}" ${Math.round(r.width)}x${Math.round(r.height)}`);
    }
    return { sw: document.documentElement.scrollWidth, small, href: location.href, txt: document.body.innerText, stored: JSON.stringify({ ...sessionStorage }) + JSON.stringify({ ...localStorage }) + document.cookie };
  });
  if (layout.sw > 390) problems.push(`${file}: scrolls sideways (${layout.sw} px)`);
  for (const s of layout.small) problems.push(`${file}: tap target under 44 px: ${s}`);
  if (/undefined|\bnull\b|NaN|\[object/.test(layout.txt)) problems.push(`${file}: internal words on screen`);
  for (const s of SECRETS) {
    if (layout.href.includes(s)) problems.push(`${file}: address bar holds ${s}`);
    if (layout.stored.includes(s)) problems.push(`${file}: storage holds ${s}`);
    if (p.requests.some((r) => r.includes(s))) problems.push(`${file}: a request carries ${s}`);
  }
  n++;
  return layout;
}

const events = (p) => p.page.evaluate(() => window.__tg.splice(0));
const expectEvents = (file, got, want) => {
  if (JSON.stringify(got) !== JSON.stringify(want)) problems.push(`${file}: events ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
};
const RAIL = { light: '#f3f1f9', dark: '#0c0a1c' };

// Every visible button's ink against the fill behind it (walking up past transparent fills), in real Chrome. Telegram
// light must never leave white ink on a light fill (disabled, ghost or an off send arrow).
async function inkProblems(p, file) {
  const low = await p.page.evaluate(() => {
    const rgb = (c) => { const m = c.match(/[\d.]+/g) || []; return m.map(Number); };
    const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    const fill = (el) => { for (let e = el; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c.length === 3 || (c.length === 4 && c[3] > 0.5)) return c.slice(0, 3); } return [255, 255, 255]; };
    const out = [];
    for (const b of document.querySelectorAll('button')) {
      const r = b.getBoundingClientRect();
      if (!r.width || !r.height || getComputedStyle(b).visibility === 'hidden') continue;
      const ink = rgb(getComputedStyle(b).color).slice(0, 3), bg = fill(b);
      const [hi, lo] = [lum(ink), lum(bg)].sort((x, y) => y - x);
      const ratio = (hi + 0.05) / (lo + 0.05);
      if (ratio < 3) out.push(`${(b.textContent || b.getAttribute('aria-label') || b.className).trim().slice(0, 30)} ${ratio.toFixed(2)}:1`);
    }
    return out;
  });
  for (const x of low) problems.push(`${file}: button ink under 3:1: ${x}`);
}

for (const dark of [false, true]) {
  const tag = dark ? 'dark' : 'light';
  const file = `tg-ready-card-390-${tag}`;
  const p = await open('desk-santa-tg', { dark, seated: true, hash: launch({ dark }) });
  await shot(p, file, '[data-santa-card] .sc-tg');
  await inkProblems(p, file);
  const rail = RAIL[tag];
  expectEvents(file, await events(p), [
    ['web_app_set_background_color', { color: rail }],
    ['web_app_set_header_color', { color: rail }],
    ['web_app_ready', ''],
    ['web_app_expand', ''],
  ]);
  const scheme = await p.page.evaluate(() => [document.documentElement.getAttribute('data-tg'), getComputedStyle(document.body).backgroundColor]);
  if (scheme[0] !== tag) problems.push(`${file}: data-tg is ${scheme[0]}`);
  const order = await p.page.$$eval('[data-santa-card] button.pri', (b) => b.map((x) => x.textContent));
  if (JSON.stringify(order) !== '["Send in Telegram"]') problems.push(`${file}: primary buttons ${JSON.stringify(order)}`);
  // Ada, #1912: inside Telegram the invite row is Copy invite only; Share is gone.
  const row = await p.page.$$eval('[data-santa-card] button', (b) => b.map((x) => x.textContent).filter((x) => /Telegram|Copy invite|Share/.test(x)));
  if (JSON.stringify(row) !== '["Send in Telegram","Copy invite"]') problems.push(`${file}: invite buttons ${JSON.stringify(row)}`);
  const span = await p.page.evaluate(() => {
    const row = [...document.querySelectorAll('[data-santa-card] .sc-row')].at(-1);
    const b = row?.querySelector('button');
    return b ? Math.round((b.getBoundingClientRect().width / row.getBoundingClientRect().width) * 100) : 0;
  });
  if (span !== 100) problems.push(`${file}: Copy invite spans ${span}% of its row`);
  await p.page.click('[data-santa-card] .sc-tg');
  const sent = await events(p);
  const want = '/share/url?url=https%3A%2F%2Ft.me%2FkwantSantaBot%3Fstartapp%3Dk7xq2m&text=Join%20Office%20Secret%20Santa!%20It%20opens%20right%20in%20Telegram%2C%20no%20sign-up.';
  expectEvents(`${file} send`, sent, [['web_app_open_tg_link', { path_full: want }]]);
  if (JSON.stringify(sent).includes('host')) problems.push(`${file}: the organizer link went to Telegram`);
  // Keyboard: Tab reaches Send in Telegram.
  const reach = await p.page.evaluate(() => document.querySelector('[data-santa-card] .sc-tg').tabIndex >= 0);
  if (!reach) problems.push(`${file}: Send in Telegram not keyboard reachable`);
  // Telegram's theme changes while the page is open.
  await p.page.evaluate((t) => window.Telegram.WebView.receiveEvent('theme_changed', { theme_params: t }), dark ? THEME.light : THEME.dark);
  const flipped = await p.page.evaluate(() => document.documentElement.getAttribute('data-tg'));
  if (flipped !== (dark ? 'light' : 'dark')) problems.push(`${file}: theme_changed left ${flipped}`);
  await p.ctx.close();
}

// The join screen: the name prefilled from Telegram, still editable, and only the typed name sent.
for (const dark of [false, true]) {
  const file = `tg-desk-join-390-${dark ? 'dark' : 'light'}`;
  const p = await open('desk-santa-join-tg', { dark, hash: launch({ dark }) });
  await shot(p, file, '#d-name');
  await inkProblems(p, file);
  const v = await p.page.inputValue('#d-name');
  if (v !== 'Olena') problems.push(`${file}: name is "${v}"`);
  await p.ctx.close();
}

// A start param for another Santa: Telegram opens the bot's app (here on a desk page) and the tab moves to /p/k7xq2m,
// the friends' join page. Shot in both themes: light is where Join the draw (disabled) and ghost buttons need their ink.
for (const dark of [true, false]) {
  const file = dark ? 'tg-start-param-390-dark' : 'tg-santa-join-390-light';
  const p = await open('desk-santa-join-tg', { dark, hash: launch({ dark, start: 'k7xq2m' }) });
  await p.page.waitForURL(/\/p\/k7xq2m$/, { timeout: 15000 }).catch(() => problems.push(`${file}: never moved to /p/k7xq2m (${p.page.url()})`));
  const l = await shot(p, file, '#s-name');
  await inkProblems(p, file);
  const v = await p.page.inputValue('#s-name').catch(() => '');
  if (v !== 'Olena') problems.push(`${file}: name is "${v}"`);
  if (!/\/p\/k7xq2m$/.test(l.href)) problems.push(`${file}: at ${l.href}`);
  const scheme = await p.page.evaluate(() => document.documentElement.getAttribute('data-tg'));
  if (scheme !== (dark ? 'dark' : 'light')) problems.push(`${file}: data-tg is ${scheme} after the move`);
  await p.ctx.close();
}

// The friends' page after the draw, in Telegram light: the gift-ready toggle off (ghost) and on (done) keeps its ink.
{
  const p = await open('santa-v2-match', { seated: true, hash: launch({ dark: false }) });
  // The fake starts on the unwrap screen: open the match first.
  await p.page.click('[data-open]', { timeout: 15000 }).catch(() => undefined);
  await shot(p, 'tg-santa-gift-390-light', '[data-gift]');
  await inkProblems(p, 'tg-santa-gift-390-light');
  await p.page.click('[data-gift]');
  await p.page.waitForSelector('[data-gift][aria-pressed="true"]', { timeout: 10000 }).catch(() => problems.push('tg-santa-gift-done: toggle never pressed'));
  await shot(p, 'tg-santa-gift-done-390-light', '[data-gift][aria-pressed="true"]');
  await inkProblems(p, 'tg-santa-gift-done-390-light');
  const scheme = await p.page.evaluate(() => document.documentElement.getAttribute('data-tg'));
  if (scheme !== 'light') problems.push(`tg-santa-gift: data-tg is ${scheme}`);
  await p.ctx.close();
}

// Outside Telegram: no bridge chunk, no data-tg, the card as before (Copy invite primary, no Send in Telegram).
for (const dark of [false, true]) {
  const file = `tg-outside-ready-card-390-${dark ? 'dark' : 'light'}`;
  const p = await open('desk-santa-tg', { dark, seated: true, telegram: false });
  const l = await shot(p, file, '[data-santa-card] .sc-qr svg');
  if (/Send in Telegram/.test(l.txt)) problems.push(`${file}: Send in Telegram outside Telegram`);
  const tgAttr = await p.page.evaluate(() => document.documentElement.getAttribute('data-tg'));
  if (tgAttr !== null) problems.push(`${file}: data-tg set outside Telegram`);
  const outRow = await p.page.$$eval('[data-santa-card] button', (b) => b.map((x) => x.textContent).filter((x) => /Telegram|Copy invite|Share/.test(x)));
  if (JSON.stringify(outRow) !== '["Copy invite","Share"]') problems.push(`${file}: invite buttons ${JSON.stringify(outRow)} (Share must stay outside Telegram)`);
  const pri = await p.page.$$eval('[data-santa-card] .pri', (b) => b.map((x) => x.textContent));
  if (!pri.includes('Copy invite')) problems.push(`${file}: Copy invite not primary (${JSON.stringify(pri)})`);
  const bridge = p.requests.filter((r) => /\/g-[\w-]+\.(js|css)/.test(r.split(' ')[0])).map((r) => r.split(' ')[0]);
  const manifest = JSON.parse(fs.readFileSync(new URL('../../dist/pocket/manifest.json', import.meta.url), 'utf8'));
  const tgChunk = Object.entries(manifest).find(([k]) => k.endsWith('src/tg/bridge.ts'))[1];
  for (const f of [tgChunk.file, ...(tgChunk.css ?? [])]) if (bridge.some((u) => u.endsWith(f))) problems.push(`${file}: fetched the bridge (${f}) outside Telegram`);
  if ((await events(p)).length) problems.push(`${file}: events outside Telegram`);
  await p.ctx.close();
}

await browser.close();
await fake.close();
console.log(`${n} shots in ${out}`);
if (problems.length) {
  console.log(problems.join('\n'));
  process.exit(1);
}
console.log('telegram e2e: OK');
