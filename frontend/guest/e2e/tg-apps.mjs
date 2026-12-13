// pocket-telegram (/home/maus/shared/ship-software-safely/pocket-telegram/spec.md): every guest app as a Telegram Mini
// App, and the kwant.si/tg/ launcher, in a real Chrome under pa1's pocket CSP, from the fakes. Telegram's app is stubbed
// (window.TelegramWebviewProxy records each event); /info carries Lin's `telegram: {bot, link}` (startFake telegram).
// The page is served as pocket.localhost so k1 links can name it (k1 never takes an IP address).
// Checks, per app: Telegram's first name is prefilled on the join form and never sent before the guest joins; ready and
// expand run; light and dark follow Telegram; Send in Telegram shows where the app invites and opens Telegram's share
// picker with the pocket's link; no Telegram data in any request, the address bar or storage; no CSP violation, no
// sideways scroll at 390 px, no tap target under 44 px, button ink at least 3:1. k1 routing: the same host moves, another
// host is ignored. Outside Telegram no Send in Telegram and no bridge chunk. The launcher, under a fake
// web.telegram.org: a valid k1 frames https://<host>/p/<code> with the hash and relays the bridge both ways (ready and
// Send in Telegram up, theme_changed down, a forged event dropped); http, an odd host, a bad code and script show the
// calm page, and no link at all the quiet one.
// Shoots 390 px (2x) light and dark, and 1280 desktop.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/tg-apps.mjs <out dir>
// Needs the built page in frontend/dist/pocket (npm run build:guest).
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startFake } from '../fake/server.mjs';
import { CSP } from '../fake/views.mjs';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'tg-apps-shots');
fs.mkdirSync(out, { recursive: true });
const b64 = (s) => Buffer.from(s).toString('base64').replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const LINK = `https://t.me/kwantAppsBot?startapp=k1${b64('pocket.example.com/k7xq2m')}`;
const fake = await startFake({ port: 0, actionDelayMs: 150, telegram: { bot: 'kwantAppsBot', link: LINK } });
const HOST = `pocket.localhost:${fake.port}`;
const origin = `http://${HOST}`;
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox', '--host-resolver-rules=MAP pocket.localhost 127.0.0.1'] });
const problems = [];
let shots = 0;

const USER = { id: 987654321, first_name: 'Olena', last_name: 'K', username: 'olena_secret', photo_url: 'https://t.me/i/userpic/320/olena.jpg' };
const THEME = { light: { bg_color: '#ffffff', text_color: '#000000', button_color: '#2481cc' }, dark: { bg_color: '#17212b', text_color: '#f5f5f5', button_color: '#5288c1' } };
const SECRETS = ['987654321', 'olena_secret', 'userpic', 'query_id', 'AAHdF6IQ', 'tgWebApp', 'auth_date'];
const launch = ({ dark, start } = {}) => {
  const data = new URLSearchParams({ query_id: 'AAHdF6IQAAAAAN0XohDhrOrc', user: JSON.stringify(USER), auth_date: '1765300000', ...(start ? { start_param: start } : {}), hash: 'c501b71e775f74ce10e377dea85a7ea24ecd640b' });
  return `#${new URLSearchParams({ tgWebAppData: data.toString(), tgWebAppVersion: '8.0', tgWebAppPlatform: 'ios', tgWebAppThemeParams: JSON.stringify(dark ? THEME.dark : THEME.light) })}`;
};

async function open(code, { dark = false, seated = false, telegram = true, hash, width = 390, height = 844 } = {}) {
  const mobile = width < 600;
  const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2, isMobile: mobile, hasTouch: mobile, locale: 'en-US', timezoneId: 'Europe/Lisbon', colorScheme: dark ? 'dark' : 'light' });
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
  page.on('console', (m) => !/Failed to load resource/.test(m.text()) && log.push(`console: ${m.text()}`));
  page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
  page.on('request', (r) => {
    const u = r.url();
    requests.push(`${u} ${r.postData() ?? ''} ${JSON.stringify(r.headers())}`);
    if (!u.startsWith(origin) && !u.startsWith(`ws://${HOST}`) && !u.startsWith('data:')) log.push(`third-party request: ${u}`);
  });
  const res = await page.goto(`${origin}/p/${code}${hash ?? (telegram ? launch({ dark }) : '')}`);
  if (res.headers()['content-security-policy'] !== CSP) problems.push(`${code}: wrong CSP header`);
  return { ctx, page, log, requests, width };
}

async function shot(p, file, wait) {
  try {
    await p.page.waitForSelector(wait, { timeout: 15000 });
  } catch {
    problems.push(`${file}: never showed ${wait}`);
  }
  await p.page.waitForTimeout(500);
  await p.page.screenshot({ path: path.join(out, `${file}.png`), fullPage: true });
  shots++;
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
    const send = document.querySelector('[data-tg-send]');
    const sr = send?.getBoundingClientRect();
    const main = send?.closest('main, section')?.getBoundingClientRect();
    return { sw: document.documentElement.scrollWidth, small, href: location.href, txt: document.body.innerText, stored: JSON.stringify({ ...sessionStorage }) + JSON.stringify({ ...localStorage }) + document.cookie, send: sr ? { l: sr.left, r: sr.right, ml: main.left, mr: main.right } : null };
  });
  if (layout.sw > p.width) problems.push(`${file}: scrolls sideways (${layout.sw} px)`);
  for (const s of layout.small) problems.push(`${file}: tap target under 44 px: ${s}`);
  if (layout.send && (layout.send.l < layout.send.ml - 0.5 || layout.send.r > layout.send.mr + 0.5)) problems.push(`${file}: Send in Telegram spills out of its column`);
  if (/undefined|\bnull\b|NaN|\[object/.test(layout.txt)) problems.push(`${file}: internal words on screen`);
  for (const s of SECRETS) {
    if (layout.href.includes(s)) problems.push(`${file}: address bar holds ${s}`);
    if (layout.stored.includes(s)) problems.push(`${file}: storage holds ${s}`);
    if (p.requests.some((r) => r.includes(s))) problems.push(`${file}: a request carries ${s}`);
  }
  return layout;
}

async function inkProblems(p, file) {
  const low = await p.page.evaluate(() => {
    const rgb = (c) => { const n = (c.match(/[\d.]+/g) || []).map(Number); return c.startsWith('color(srgb') ? n.map((v, i) => (i < 3 ? v * 255 : v)) : n; }; // color-mix() computes to color(srgb 0-1 ...)
    const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    const fill = (el) => { for (let e = el; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c.length === 3 || (c.length === 4 && c[3] > 0.5)) return c.slice(0, 3); } return [255, 255, 255]; };
    const out = [];
    for (const b of document.querySelectorAll('button')) {
      const r = b.getBoundingClientRect();
      if (!r.width || !r.height || getComputedStyle(b).visibility === 'hidden' || b.disabled) continue;
      // Measure each visible text node against its own element's ink; icon-only tiles have none.
      const walk = document.createTreeWalker(b, NodeFilter.SHOW_TEXT);
      for (let t = walk.nextNode(); t; t = walk.nextNode()) {
        const el = t.parentElement;
        if (!t.textContent.trim() || !el || el.closest('[aria-hidden="true"]') || !el.getBoundingClientRect().width) continue;
        const ink = rgb(getComputedStyle(el).color).slice(0, 3), bg = fill(el);
        const [hi, lo] = [lum(ink), lum(bg)].sort((x, y) => y - x);
        const ratio = (hi + 0.05) / (lo + 0.05);
        if (ratio < 3) out.push(`${t.textContent.trim().slice(0, 30)} ${ratio.toFixed(2)}:1`);
      }
    }
    return out;
  });
  for (const x of low) problems.push(`${file}: button ink under 3:1: ${x}`);
}

const events = (p) => p.page.evaluate(() => window.__tg.splice(0));

// ---------- prefill on every join form ----------
const JOINS = [
  ['quiz', 'join', 'input#name'],
  ['wall', 'wall-join', 'input[autocomplete="given-name"], input[type="text"]'],
  ['gather', 'gather-rsvp', 'input[type="text"]'],
  ['split', 'split-open', 'input#sp-name'],
  ['queue', 'queue-take-name', 'input[type="text"]'],
  ['made', 'made-shelf-join', 'input#mname'],
];
for (const [app, code, input] of JOINS) {
  for (const dark of [false, true]) {
    const tag = dark ? 'dark' : 'light';
    const file = `tg-${app}-join-390-${tag}`;
    const p = await open(code, { dark });
    await shot(p, file, input);
    await inkProblems(p, file);
    const values = await p.page.$$eval(input, (els) => els.map((e) => e.value));
    if (!values.includes('Olena')) problems.push(`${file}: name not prefilled (${JSON.stringify(values)})`);
    const ev = (await events(p)).map(([t]) => t);
    for (const want of ['web_app_ready', 'web_app_expand']) if (!ev.includes(want)) problems.push(`${file}: no ${want}`);
    const scheme = await p.page.evaluate(() => document.documentElement.getAttribute('data-tg'));
    if (scheme !== tag) problems.push(`${file}: data-tg is ${scheme}`);
    if (p.requests.some((r) => /\/join\b/.test(r) && r.includes('Olena'))) problems.push(`${file}: the name was sent before the guest joined`);
    if (await p.page.$('[data-tg-send]')) problems.push(`${file}: Send in Telegram on a join form`);
    await p.ctx.close();
  }
}

// ---------- Send in Telegram where each app invites ----------
// Mira's design check (design.md "## Design check"): "Invite friends" on app pages, quiet (ghost) where the page already
// has its own filled action (Split, Made, Wall, remote), 700 weight everywhere (Split's `button { font: inherit }` too),
// and each text is one sentence plus TG_TAIL. Gather's three faces each have their own line.
const TAIL = ' It opens right in Telegram, no sign-up.';
const INVITES = [
  ['quiz', 'lobby', { seated: true }, 'Play along in ', false],
  ['wall', 'wall-live', { seated: true }, 'Add your photos to ', true],
  ['gather', 'gather-rsvp-in', { seated: true }, 'Are you coming', false],
  ['gather-vote', 'gather-voted', { seated: true }, 'Vote in ', false],
  ['gather-signup', 'gather-signup-in', { seated: true }, 'Pick a slot in ', false],
  ['split', 'split-costs', { seated: true }, 'Add your costs to ', true],
  ['made', 'made-shelf', { seated: true }, 'Join ', true],
];
for (const [app, code, opts, text, quiet] of INVITES) {
  for (const [dark, width] of [[false, 390], [true, 390], [false, 1280]]) {
    const tag = `${width === 390 ? '390' : 'desktop'}-${dark ? 'dark' : 'light'}`;
    const file = `tg-${app}-send-${tag}`;
    const p = await open(code, { ...opts, dark, width, height: width === 390 ? 844 : 900 });
    await shot(p, file, '[data-tg-send]');
    await inkProblems(p, file);
    const b = await p.page.$('[data-tg-send]');
    if (!b) {
      await p.ctx.close();
      continue;
    }
    const label = await b.evaluate((x) => [x.tagName, x.type, x.textContent]);
    if (JSON.stringify(label) !== '["BUTTON","button","Invite friends"]') problems.push(`${file}: button ${JSON.stringify(label)}`);
    const look = await b.evaluate((x) => { const c = getComputedStyle(x); return { quiet: x.classList.contains('quiet'), weight: c.fontWeight, bg: c.backgroundColor, h: x.getBoundingClientRect().height, r: c.borderTopLeftRadius }; });
    if (look.quiet !== quiet || look.weight !== '700' || look.h < 52 || look.r !== '16px' || (quiet ? look.bg !== 'rgba(0, 0, 0, 0)' : look.bg === 'rgba(0, 0, 0, 0)')) problems.push(`${file}: look ${JSON.stringify(look)}`);
    await events(p);
    await b.focus();
    await p.page.keyboard.press('Enter');
    const ev = await events(p);
    const opened = ev.find(([t]) => t === 'web_app_open_tg_link');
    const q = opened ? new URLSearchParams(opened[1].path_full.split('?')[1]) : null;
    if (!opened || !opened[1].path_full.startsWith('/share/url?') || q.get('url') !== LINK || !q.get('text').startsWith(text) || !q.get('text').endsWith(TAIL)) problems.push(`${file}: share ${JSON.stringify(ev)}`);
    await p.ctx.close();
  }
}

// The quiz host remote and the Santa organizer: Telegram kept from an earlier page in this tab (the bridge's
// sessionStorage), then the host link. Send in Telegram leads the invite.
for (const [app, first, then, text, name, quiet] of [
  ['remote', 'join', 'remote-lobby#remote=tok-tg-1', 'Play along in ', 'Invite friends', true],
  ['santa-organizer', 'desk-santa-join-tg', 'santahost-office#host=fake-host-key-0123456789abcdef', 'Join ', 'Send in Telegram', false],
]) {
  for (const dark of [false, true]) {
    const file = `tg-${app}-send-390-${dark ? 'dark' : 'light'}`;
    const p = await open(first, { dark });
    await p.page.waitForTimeout(800);
    p.requests.length = 0;
    // A remote link works once: each run gets its own token.
    await p.page.goto(`${origin}/p/${then.replace('tok-tg-1', `tok-tg-${dark ? 2 : 1}`)}`);
    await shot(p, file, '[data-tg-send]');
    await inkProblems(p, file);
    const b = await p.page.$('[data-tg-send]');
    if (b) {
      const look = await b.evaluate((x) => ({ label: x.textContent, quiet: x.classList.contains('quiet'), weight: getComputedStyle(x).fontWeight }));
      if (look.label !== name || look.quiet !== quiet || look.weight !== '700') problems.push(`${file}: look ${JSON.stringify(look)}`);
      await events(p);
      await b.click();
      const opened = (await events(p)).find(([t]) => t === 'web_app_open_tg_link');
      const q = opened ? new URLSearchParams(opened[1].path_full.split('?')[1]) : null;
      if (!q || q.get('url') !== LINK || !q.get('text').startsWith(text) || !q.get('text').endsWith(TAIL) || /Secret Santa: /.test(q.get('text'))) problems.push(`${file}: share ${JSON.stringify(opened)}`);
      if (app === 'santa-organizer' && (await p.page.$$eval('.sh-invite button', (x) => x.map((y) => y.textContent))).some((t) => /^Share/.test(t))) problems.push(`${file}: Share still shown in Telegram`);
    }
    await p.ctx.close();
  }
}

// ---------- k1 routing ----------
{
  const here = `k1${b64(`${HOST}/k7xq2m`)}`;
  const p = await open('join', { hash: launch({ start: here }) });
  await p.page.waitForURL(`${origin}/p/k7xq2m`, { timeout: 10000 }).catch(() => problems.push(`k1-same-host: stayed at ${p.page.url()}`));
  await p.ctx.close();
  const q = await open('join', { hash: launch({ start: `k1${b64('other.example.com/k7xq2m')}` }) });
  await shot(q, 'tg-k1-other-host-390-light', 'input#name');
  if (!q.page.url().startsWith(`${origin}/p/join`)) problems.push(`k1-other-host: moved to ${q.page.url()}`);
  await q.ctx.close();
}

// ---------- outside Telegram: nothing new ----------
for (const [code, wait] of [['lobby', 'main'], ['wall-live', 'main'], ['made-shelf', 'main']]) {
  const p = await open(code, { telegram: false, seated: true });
  await shot(p, `out-${code}-390`, wait);
  if (await p.page.$('[data-tg-send], .tg-send-slot')) problems.push(`out-${code}: Send in Telegram outside Telegram`);
  if (p.requests.some((r) => /tg|bridge/.test(r.split(' ')[0].split('/').pop()) && r.includes('/p/_a/'))) problems.push(`out-${code}: a tg chunk was fetched`);
  if (await p.page.evaluate(() => document.documentElement.hasAttribute('data-tg'))) problems.push(`out-${code}: data-tg set`);
  await p.ctx.close();
}

// ---------- the kwant.si/tg/ launcher ----------
// A fake web.telegram.org frames kwant.si/tg/ (the files in site/tg/ under the /tg/* headers), which frames the pocket
// at https://pocket.localhost (the fake, through ctx.route). The pocket's headers are what Lin's box sends when Telegram
// is allowed (spec "UPDATE Dec 10 10:5x"): frame-ancestors web.telegram.org and kwant.si, no X-Frame-Options, and the
// seat cookie as SameSite=None; Secure. Only the launcher may talk to the fake Telegram.
{
  const site = fileURLToPath(new URL('../../../site/', import.meta.url));
  const headers = fs.readFileSync(path.join(site, '_headers'), 'utf8');
  const block = headers.slice(headers.indexOf('/tg/*')).split('\n\n')[0];
  const tgCsp = /Content-Security-Policy: (.+)/.exec(block)?.[1];
  const TYPE = { js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml', html: 'text/html; charset=utf-8' };
  const serve = async (ctx) => {
    await ctx.route('https://kwant.si/tg/**', (r) => {
      const u = new URL(r.request().url());
      const f = u.pathname === '/tg/' ? 'index.html' : u.pathname.slice(4);
      const file = path.join(site, 'tg', f);
      if (!fs.existsSync(file) || f.includes('..')) return r.fulfill({ status: 404, body: '' });
      r.fulfill({ status: 200, body: fs.readFileSync(file), headers: { 'Content-Type': TYPE[f.split('.').pop()] ?? 'text/plain', 'Content-Security-Policy': tgCsp, 'Referrer-Policy': 'no-referrer' } });
    });
    await ctx.route('https://kwant.si/assets/**', (r) => r.fulfill({ status: 200, body: fs.readFileSync(path.join(site, new URL(r.request().url()).pathname)), headers: { 'Content-Type': 'font/woff2' } }));
    await ctx.route('https://kwant.si/favicon.svg', (r) => r.fulfill({ status: 200, body: fs.readFileSync(path.join(site, 'favicon.svg')), headers: { 'Content-Type': 'image/svg+xml' } }));
  };
  const reached = [];
  const pocket = async (ctx) => {
    await ctx.route('https://pocket.localhost/**', async (r) => {
      const u = new URL(r.request().url());
      reached.push({ url: u.href, referer: r.request().headers().referer ?? null });
      const res = await r.fetch({ url: `${origin}${u.pathname}${u.search}` });
      const h = { ...res.headers() };
      delete h['x-frame-options'];
      if (h['content-security-policy']) h['content-security-policy'] = h['content-security-policy'].replace("frame-ancestors 'none'", 'frame-ancestors https://web.telegram.org https://kwant.si');
      if (h['set-cookie']) h['set-cookie'] = h['set-cookie'].replace('SameSite=Strict', 'SameSite=None; Secure');
      r.fulfill({ response: res, headers: h });
    });
  };
  const TG_PAGE = '<!doctype html><meta name="viewport" content="width=device-width, initial-scale=1"><style>html,body{margin:0;height:100%}iframe{border:0;width:100%;height:100%;display:block}</style><iframe id="app" allow="clipboard-write"></iframe><script>window.__got=[];addEventListener("message",(e)=>__got.push({origin:e.origin,fromApp:e.source===document.getElementById("app").contentWindow,data:e.data}));</script>';
  const telegram = async (dark, br = browser) => {
    const ctx = await br.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, locale: 'en-US' });
    await serve(ctx);
    await pocket(ctx);
    await ctx.route('https://web.telegram.org/k/**', (r) => r.fulfill({ status: 200, body: TG_PAGE, headers: { 'Content-Type': 'text/html' } }));
    await ctx.addCookies([{ name: 'kp_gthr2m', value: 'fake', domain: 'pocket.localhost', path: '/api/pocket/gthr2m', secure: true, sameSite: 'None' }]);
    const page = await ctx.newPage();
    const log = [];
    page.on('console', (m) => /Content Security Policy|Refused|Uncaught/.test(m.text()) && log.push(m.text()));
    page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
    page.on('request', (r) => {
      const u = r.url();
      if (!/^https:\/\/(kwant\.si|pocket\.localhost|web\.telegram\.org)\//.test(u) && !u.startsWith('data:')) log.push(`third-party request: ${u}`);
    });
    await page.goto('https://web.telegram.org/k/');
    return { ctx, page, log };
  };
  const frameAt = async (page, prefix) => {
    for (let i = 0; i < 100; i++) {
      const f = page.frames().find((x) => x.url().startsWith(prefix));
      if (f) return f;
      await page.waitForTimeout(100);
    }
    return null;
  };
  const got = (page) => page.evaluate(() => window.__got.map((m) => ({ ...m, data: (() => { try { return JSON.parse(m.data); } catch { return m.data; } })() })));

  // A gather pocket you're in: the launcher frames it, ready reaches Telegram from kwant.si, Send in Telegram reaches the
  // share picker, a forged event is dropped, and theme_changed from Telegram reaches the pocket.
  for (const dark of [true, false]) {
    const file = `launcher-frame-gather-390-${dark ? 'dark' : 'light'}`;
    const t = await telegram(dark);
    const start = `k1${b64('pocket.localhost/gthr2m')}`;
    await t.page.evaluate((src) => (document.getElementById('app').src = src), `https://kwant.si/tg/?tgWebAppStartParam=${start}${launch({ dark, start })}`);
    const gf = await frameAt(t.page, 'https://pocket.localhost/p/gthr2m');
    const lf = await frameAt(t.page, 'https://kwant.si/tg/');
    if (!gf || !lf) {
      problems.push(`${file}: no pocket frame (${t.page.frames().map((f) => f.url())})`);
      await t.ctx.close();
      continue;
    }
    await gf.waitForSelector('[data-tg-send]', { timeout: 15000 }).catch(() => problems.push(`${file}: never showed [data-tg-send]`));
    await t.page.waitForTimeout(300);
    await t.page.screenshot({ path: path.join(out, `${file}.png`) });
    shots++;
    const st = await lf.evaluate(() => document.documentElement.getAttribute('data-state'));
    if (st !== 'open') problems.push(`${file}: launcher state ${st}`);
    if ((await gf.evaluate(() => document.documentElement.getAttribute('data-tg'))) !== (dark ? 'dark' : 'light')) problems.push(`${file}: pocket theme`);
    let msgs = await got(t.page);
    if (msgs.some((m) => m.origin !== 'https://kwant.si' || !m.fromApp)) problems.push(`${file}: Telegram heard someone other than the launcher ${JSON.stringify(msgs.map((m) => m.origin))}`);
    for (const want of ['web_app_ready', 'web_app_expand', 'web_app_set_background_color']) if (!msgs.some((m) => m.data?.eventType === want)) problems.push(`${file}: ${want} never reached Telegram`);
    if (JSON.stringify(msgs).match(new RegExp(SECRETS.join('|')))) problems.push(`${file}: Telegram data in a relayed event`);
    // The pocket forges an event the allowlist doesn't have; then a real Send in Telegram.
    await gf.evaluate(() => parent.postMessage(JSON.stringify({ eventType: 'web_app_open_link', eventData: { url: 'https://evil.example' } }), '*'));
    await gf.click('[data-tg-send]');
    await t.page.waitForTimeout(300);
    msgs = await got(t.page);
    if (msgs.some((m) => m.data?.eventType === 'web_app_open_link')) problems.push(`${file}: a forged event reached Telegram`);
    const share = msgs.find((m) => m.data?.eventType === 'web_app_open_tg_link');
    const q = share ? new URLSearchParams(share.data.eventData.path_full.split('?')[1]) : null;
    if (!share || !share.data.eventData.path_full.startsWith('/share/url?') || q.get('url') !== LINK || !q.get('text').startsWith('Are you coming to ')) problems.push(`${file}: share never reached Telegram ${JSON.stringify(share)}`);
    // Telegram switches theme: down through the launcher to the pocket.
    const to = dark ? THEME.light : THEME.dark;
    await t.page.evaluate((tp) => document.getElementById('app').contentWindow.postMessage(JSON.stringify({ eventType: 'theme_changed', eventData: { theme_params: tp } }), 'https://kwant.si'), to);
    await gf.waitForFunction((want) => document.documentElement.getAttribute('data-tg') === want, dark ? 'light' : 'dark', { timeout: 5000 }).catch(() => problems.push(`${file}: theme_changed never reached the pocket`));
    // The same message from anywhere but Telegram's frame is ignored.
    await lf.evaluate((tp) => window.postMessage(JSON.stringify({ eventType: 'theme_changed', eventData: { theme_params: tp } }), '*'), dark ? THEME.dark : THEME.light);
    await t.page.waitForTimeout(300);
    if ((await gf.evaluate(() => document.documentElement.getAttribute('data-tg'))) !== (dark ? 'light' : 'dark')) problems.push(`${file}: a theme_changed not from Telegram moved the pocket`);
    const sw = await gf.evaluate(() => document.documentElement.scrollWidth);
    if (sw > 390) problems.push(`${file}: pocket scrolls sideways (${sw})`);
    if (reached.some((r) => r.referer && !r.referer.startsWith('https://pocket.localhost/'))) problems.push(`${file}: the pocket got a Referer from outside ${reached.map((r) => r.referer)}`);
    if (reached.some((r) => SECRETS.some((x) => r.url.split('#')[0].includes(x)))) problems.push(`${file}: Telegram data left the hash`);
    for (const l of t.log) problems.push(`${file}: ${l}`);
    await t.ctx.close();
  }

  // The friends' Santa page: Telegram's first name is prefilled through the launcher too.
  {
    const file = 'launcher-frame-santa-390-light';
    const t = await telegram(false);
    const start = `k1${b64('pocket.localhost/k7xq2m')}`;
    await t.page.evaluate((src) => (document.getElementById('app').src = src), `https://kwant.si/tg/?tgWebAppStartParam=${start}${launch({ start })}`);
    const gf = await frameAt(t.page, 'https://pocket.localhost/p/k7xq2m');
    await gf?.waitForSelector('#s-name', { timeout: 15000 }).catch(() => {});
    const v = gf ? await gf.inputValue('#s-name').catch(() => '') : '';
    if (v !== 'Olena') problems.push(`${file}: name is "${v}"`);
    await t.page.screenshot({ path: path.join(out, `${file}.png`) });
    shots++;
    for (const l of t.log) problems.push(`${file}: ${l}`);
    await t.ctx.close();
  }

  // impl-lin.md "Relay change": a webview that blocks the frame's third-party cookie (iOS, Safari). No cookie ever
  // reaches or leaves the pocket here; join's `session` key alone keeps the seat across a reload, sent as X-Pocket-Key,
  // never in a URL, never to the launcher or Telegram.
  // Two webviews: one that partitions storage but drops the frame's cookie (Safari/iOS WKWebView; Chromium here with
  // its third-party block off and the route stripping every cookie) keeps the seat across a reload; Chromium's own
  // default refuses the framed page's storage too, so the key lives in memory and holds the seat for the visit.
  const keep = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox', '--host-resolver-rules=MAP pocket.localhost 127.0.0.1', '--disable-features=BlockThirdPartyCookies'] });
  for (const [file, br, stored] of [['launcher-frame-santa-nocookie-390-light', keep, true], ['launcher-frame-santa-nostorage-390-light', browser, false]]) {
    const t = await telegram(false, br);
    await t.ctx.clearCookies();
    const seen = [];
    await t.ctx.unroute('https://pocket.localhost/**');
    await t.ctx.route('https://pocket.localhost/**', async (r) => {
      const u = new URL(r.request().url());
      const rq = r.request().headers();
      seen.push({ url: u.href, key: rq['x-pocket-key'] ?? null, cookie: rq.cookie ?? null });
      // Node's fetch, not route.fetch: Playwright's request context keeps its own cookie jar and would seat us by cookie.
      const hd = { ...rq };
      for (const k of ['cookie', 'host', 'origin', 'referer']) delete hd[k];
      hd.origin = origin;
      const res = await fetch(`${origin}${u.pathname}${u.search}`, { method: r.request().method(), headers: hd, body: r.request().postDataBuffer() ?? undefined, redirect: 'manual' });
      const h = {};
      res.headers.forEach((v, k) => (h[k] = v));
      delete h['x-frame-options'];
      delete h['set-cookie'];
      delete h['content-encoding'];
      delete h['content-length'];
      if (h['content-security-policy']) h['content-security-policy'] = h['content-security-policy'].replace("frame-ancestors 'none'", 'frame-ancestors https://web.telegram.org https://kwant.si');
      seen.at(-1).status = res.status;
      r.fulfill({ status: res.status, headers: h, body: Buffer.from(await res.arrayBuffer()) });
    });
    const start = `k1${b64('pocket.localhost/k7xq2m')}`;
    const src = `https://kwant.si/tg/?tgWebAppStartParam=${start}${launch({ start })}`;
    const heard = async () => {
      const lf = await frameAt(t.page, 'https://kwant.si/tg/');
      await lf?.evaluate(() => addEventListener('message', (e) => (window.__fromPocket ??= []).push(String(e.data))));
      return lf;
    };
    await t.page.evaluate((x) => (document.getElementById('app').src = x), src);
    let gf = await frameAt(t.page, 'https://pocket.localhost/p/k7xq2m');
    let lf = await heard();
    await gf?.waitForSelector('#s-pin', { timeout: 15000 }).catch(() => problems.push(`${file}: no join form`));
    await gf?.fill('#s-pin', '1234');
    await gf?.click('[data-join]');
    await gf?.waitForSelector('#s-pin', { state: 'detached', timeout: 10000 }).catch(() => problems.push(`${file}: join did not seat`));
    const key = stored ? (gf ? await gf.evaluate(() => localStorage.getItem('kwnt-pocket-key:k7xq2m')) : null) : 'fakeKey_k7xq2m_0123456789';
    if (!key) problems.push(`${file}: no key stored after join`);
    // Within the visit: the next state/action goes with the key, and the box seats it.
    await t.page.waitForTimeout(2500);
    const live = seen.filter((x) => /\/api\/pocket\/k7xq2m\/(state|action)/.test(x.url) && x.key === key && x.status < 400);
    const ws = fake.log.filter((l) => l === 'WSKEY k7xq2m').length;
    if (!live.length && !ws) problems.push(`${file}: after join nothing went with the key ${JSON.stringify(seen.slice(-4))}`);
    let fromPocket = (await lf?.evaluate(() => window.__fromPocket ?? [])) ?? [];
    // Reload: Telegram opens the launcher again; the pocket page starts with no cookie and its stored key.
    seen.length = 0;
    await t.page.evaluate(() => (document.getElementById('app').src = 'about:blank'));
    await t.page.waitForTimeout(200);
    await t.page.evaluate((x) => (document.getElementById('app').src = x), src);
    gf = await frameAt(t.page, 'https://pocket.localhost/p/k7xq2m');
    lf = await heard();
    await gf?.waitForSelector('.gbtn, main', { timeout: 15000 }).catch(() => {});
    await t.page.waitForTimeout(800);
    const again = gf ? await gf.evaluate(() => ({ join: !!document.querySelector('[data-join]'), rejoin: !!document.querySelector('[data-rejoin]'), text: document.body.innerText.slice(0, 200) })) : null;
    const st = seen.filter((x) => /\/api\/pocket\/k7xq2m\/state/.test(x.url));
    if (stored) {
      if (!again || again.join || again.rejoin) problems.push(`${file}: the seat was lost after reload ${JSON.stringify(again)}`);
      if (!st.length || st.some((x) => x.key !== key || x.status >= 400)) problems.push(`${file}: state without the key ${JSON.stringify(st)}`);
    } else if (!again || !(again.join || again.rejoin)) problems.push(`${file}: no storage, yet the reload kept a seat ${JSON.stringify(again)}`);
    if (seen.some((x) => x.cookie)) problems.push(`${file}: a cookie reached the pocket`);
    await t.page.screenshot({ path: path.join(out, `${file}.png`) });
    shots++;
    fromPocket = fromPocket.concat((await lf?.evaluate(() => window.__fromPocket ?? [])) ?? []);
    const toTg = JSON.stringify(await got(t.page));
    if (key && (seen.some((x) => x.url.includes(key)) || fromPocket.some((m) => m.includes(key)) || toTg.includes(key))) problems.push(`${file}: the key left the header (URL, launcher or Telegram)`);
    for (const l of t.log) problems.push(`${file}: ${l}`);
    await t.ctx.close();
  }
  await keep.close();

  // Android: Telegram injects TelegramWebviewProxy into every frame, the pocket's too. The launcher (top frame) uses it;
  // the pocket must still postMessage to the launcher, so the frame opens, no quiet screen at 15 s, and the pocket's own
  // proxy hears nothing.
  for (const dark of [false, true]) {
    const file = `launcher-android-gather-390-${dark ? 'dark' : 'light'}`;
    const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, locale: 'en-US', colorScheme: dark ? 'dark' : 'light' });
    await serve(ctx);
    await pocket(ctx);
    await ctx.addCookies([{ name: 'kp_gthr2m', value: 'fake', domain: 'pocket.localhost', path: '/api/pocket/gthr2m', secure: true, sameSite: 'None' }]);
    await ctx.addInitScript(() => {
      window.__proxy = [];
      window.TelegramWebviewProxy = { postEvent: (t, d) => window.__proxy.push([t, d]) };
    });
    const pg = await ctx.newPage();
    await pg.clock.install();
    const start = `k1${b64('pocket.localhost/gthr2m')}`;
    await pg.goto(`https://kwant.si/tg/?tgWebAppStartParam=${start}${launch({ start, dark })}`);
    const gf = await frameAt(pg, 'https://pocket.localhost/p/gthr2m');
    if (!gf) {
      problems.push(`${file}: no pocket frame`);
      await ctx.close();
      continue;
    }
    await gf.waitForSelector('[data-tg-send]', { timeout: 15000 }).catch(() => problems.push(`${file}: never showed [data-tg-send]`));
    await pg.clock.fastForward(16000);
    await pg.waitForTimeout(300);
    const a = await pg.evaluate(() => ({ state: document.documentElement.getAttribute('data-state'), ready: window.__proxy.filter(([t]) => t === 'web_app_ready').length }));
    const inner = await gf.evaluate(() => (window.__proxy ? window.__proxy.map(([t]) => t) : null));
    if (a.state !== 'open') problems.push(`${file}: launcher state ${a.state} after 16 s`);
    if (a.ready < 2) problems.push(`${file}: the pocket's ready never reached the proxy through the launcher (${a.ready})`);
    if (!inner || inner.length) problems.push(`${file}: the pocket's own proxy heard ${JSON.stringify(inner)}`);
    await gf.click('[data-tg-send]');
    await pg.waitForTimeout(300);
    const share = await pg.evaluate(() => window.__proxy.filter(([t]) => t === 'web_app_open_tg_link').length);
    const inner2 = await gf.evaluate(() => window.__proxy.length);
    if (share !== 1 || inner2) problems.push(`${file}: share went ${share} via launcher, ${inner2} via the pocket's proxy`);
    await pg.screenshot({ path: path.join(out, `${file}.png`) });
    shots++;
    await ctx.close();
  }

  // The opening state, held: the pocket doesn't answer. The launcher says ready itself on first paint; after 15 s (the
  // page clock, fast-forwarded) it shows the quiet "isn't answering" screen and keeps the frame; a late answer opens it.
  for (const dark of [false, true]) {
    const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, colorScheme: dark ? 'dark' : 'light' });
    await serve(ctx);
    let release;
    const held = new Promise((r) => (release = r));
    await ctx.route('https://pocket.localhost/**', async (r) => {
      await held;
      // A late pocket: it says ready to the launcher, at its own origin, from its own frame.
      r.fulfill({ status: 200, body: '<!doctype html><p>late pocket</p><script>parent.postMessage(JSON.stringify({eventType:"web_app_ready",eventData:""}),"https://kwant.si")</script>', headers: { 'Content-Type': 'text/html', 'Content-Security-Policy': "frame-ancestors https://kwant.si" } }).catch(() => {});
    });
    const pg = await ctx.newPage();
    await pg.addInitScript(() => {
      window.__tg = [];
      window.TelegramWebviewProxy = { postEvent: (t, d) => window.__tg.push([t, d]) };
    });
    await pg.clock.install();
    const start = `k1${b64('pocket.localhost/k7xq2m')}`;
    await pg.goto(`https://kwant.si/tg/?tgWebAppStartParam=${start}${launch({ start, dark })}`, { waitUntil: 'domcontentloaded' });
    await pg.waitForFunction(() => document.documentElement.getAttribute('data-state') === 'opening' && window.__tg.length >= 4);
    const ev = await pg.evaluate(() => window.__tg.map(([t]) => t));
    if (ev.join() !== 'web_app_set_background_color,web_app_set_header_color,web_app_ready,web_app_expand') problems.push(`launcher-opening: first paint sent ${ev}`);
    if (!dark) {
      await pg.waitForTimeout(700);
      const st = await pg.evaluate(() => ({ state: document.documentElement.getAttribute('data-state'), host: document.getElementById('host').textContent, op: getComputedStyle(document.querySelector('.st-opening')).opacity, role: document.querySelector('.st-opening').getAttribute('role') }));
      if (st.state !== 'opening' || st.host !== 'pocket.localhost' || st.op !== '1' || st.role !== 'status') problems.push(`launcher-opening: ${JSON.stringify(st)}`);
      await pg.screenshot({ path: path.join(out, 'launcher-opening-390-light.png') });
      shots++;
    }
    await pg.clock.fastForward(14000);
    if ((await pg.evaluate(() => document.documentElement.getAttribute('data-state'))) !== 'opening') problems.push('launcher-quiet: quiet before 15 s');
    await pg.clock.fastForward(1100);
    const file = `launcher-quiet-390-${dark ? 'dark' : 'light'}`;
    const q = await pg.evaluate(() => ({ state: document.documentElement.getAttribute('data-state'), text: document.querySelector('.st-quiet').innerText, vis: getComputedStyle(document.querySelector('.st-quiet')).display, role: document.querySelector('.st-quiet').getAttribute('role'), frames: document.querySelectorAll('iframe').length, sw: document.documentElement.scrollWidth, ready: window.__tg.filter(([t]) => t === 'web_app_ready').length }));
    if (q.state !== 'quiet' || q.vis !== 'flex' || q.role !== 'status' || q.frames !== 1 || q.sw > 390 || q.ready !== 1) problems.push(`${file}: ${JSON.stringify(q)}`);
    if (q.text.replace(/\n+/g, '\n') !== 'This app isn’t answering.\nIts owner’s computer may be asleep or offline.\nTry again') problems.push(`${file}: copy ${JSON.stringify(q.text)}`);
    // The pixel moon beside the creature, one quiet Try again; focus stays where it was (role=status announces it).
    const look = await pg.evaluate(() => {
      const m = document.querySelector('.sleepy .moon').getBoundingClientRect();
      const b = document.getElementById('again');
      const r = b.getBoundingClientRect();
      const cs = getComputedStyle(b);
      return { moon: [Math.round(m.width), getComputedStyle(document.querySelector('.sleepy .moon')).display], btn: [r.width, r.height, cs.borderTopWidth, cs.fontWeight], h1: document.querySelectorAll('.st-quiet h1').length, focus: document.activeElement === b, inside: r.right <= 390 && r.left >= 0 };
    });
    if (look.moon[0] !== 22 || look.moon[1] !== 'block' || look.btn[0] < 160 || look.btn[1] < 44 || look.btn[2] !== '1px' || look.btn[3] !== '600' || look.h1 !== 1 || look.focus || !look.inside) problems.push(`${file}: look ${JSON.stringify(look)}`);
    await pg.screenshot({ path: path.join(out, `${file}.png`) });
    shots++;
    // Try again: back to Opening with a new frame element and a fresh 15 s; still nobody home, so quiet again.
    await pg.evaluate(() => (document.querySelector('iframe').__old = true));
    await pg.focus('#again');
    await pg.keyboard.press('Enter');
    const again = await pg.evaluate(() => ({ state: document.documentElement.getAttribute('data-state'), frames: document.querySelectorAll('iframe').length, fresh: !document.querySelector('iframe').__old, src: document.querySelector('iframe').src }));
    if (again.state !== 'opening' || again.frames !== 1 || !again.fresh || !again.src.startsWith('https://pocket.localhost/p/k7xq2m')) problems.push(`launcher-again: ${JSON.stringify(again)}`);
    // Opening fades in after 300 ms (CSS, real time); the page clock keeps running, so 0.6 s + 13.5 s is still under 15 s.
    await pg.waitForTimeout(600);
    const op = await pg.evaluate(() => getComputedStyle(document.querySelector('.st-opening')).opacity);
    if (op !== '1') problems.push(`launcher-again: Opening not shown (${op})`);
    await pg.screenshot({ path: path.join(out, `launcher-again-390-${dark ? 'dark' : 'light'}.png`) });
    shots++;
    await pg.clock.fastForward(13500);
    if ((await pg.evaluate(() => document.documentElement.getAttribute('data-state'))) !== 'opening') problems.push('launcher-again: quiet before a fresh 15 s');
    await pg.clock.fastForward(1600);
    if ((await pg.evaluate(() => document.documentElement.getAttribute('data-state'))) !== 'quiet') problems.push('launcher-again: not quiet again after 15 s');
    // The pocket wakes up: its ready opens the frame and goes on to Telegram.
    release();
    try {
      await pg.waitForFunction(() => document.documentElement.getAttribute('data-state') === 'open', null, { timeout: 5000 });
    } catch {
      problems.push(`${file}: a late answer did not open the frame`);
    }
    const after = await pg.evaluate(() => window.__tg.filter(([t]) => t === 'web_app_ready').length);
    if (after !== 2) problems.push(`${file}: the pocket's late ready was not passed on (${after})`);
    await ctx.close();
  }

  // Refusals and no link at all: the calm pages, nothing framed.
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true });
  await serve(ctx);
  const framed = [];
  await ctx.route('https://pocket.example.com/**', (r) => {
    framed.push(r.request().url());
    r.fulfill({ status: 200, body: 'pocket', headers: { 'Content-Type': 'text/html' } });
  });
  const BAD = [
    ['http', `k1${b64('http://pocket.example.com/k7xq2m')}`],
    ['odd-host', `k1${b64('evil@pocket.example.com/k7xq2m')}`],
    ['ip', `k1${b64('192.168.1.1/k7xq2m')}`],
    ['bad-code', `k1${b64('pocket.example.com/k7xq2l')}`],
    ['script', `k1${b64('<script>alert(1)</script>/k7xq2m')}`],
    ['raw-script', '<img src=x onerror=alert(1)>'],
    ['empty', ''],
  ];
  for (const [name, param] of BAD) {
    for (const dark of name === 'http' || name === 'empty' ? [false, true] : [false]) {
      const pg = await ctx.newPage();
      await pg.addInitScript(() => {
        window.__tg = [];
        window.__alert = 0;
        window.alert = () => window.__alert++;
        window.TelegramWebviewProxy = { postEvent: (type, data) => window.__tg.push([type, JSON.parse(data)]) };
      });
      const cspHits = [];
      pg.on('console', (m) => /Content Security Policy|Refused/.test(m.text()) && cspHits.push(m.text()));
      await pg.goto(`https://kwant.si/tg/${param ? `?tgWebAppStartParam=${encodeURIComponent(param)}` : ''}${launch({ dark, start: param || undefined })}`);
      await pg.waitForTimeout(400);
      const file = `launcher-${name}-390-${dark ? 'dark' : 'light'}`;
      await pg.screenshot({ path: path.join(out, `${file}.png`), fullPage: true });
      shots++;
      const want = name === 'empty' ? 'empty' : 'broken';
      const st = await pg.evaluate((w) => ({ url: location.href, state: document.documentElement.getAttribute('data-state'), tg: document.documentElement.getAttribute('data-tg'), text: document.querySelector(`.st-${w}`).innerText, vis: getComputedStyle(document.querySelector(`.st-${w}`)).display, frames: document.querySelectorAll('iframe').length, ev: window.__tg.map(([t]) => t), alert: window.__alert, sw: document.documentElement.scrollWidth, body: document.body.innerText }), want);
      if (!st.url.startsWith('https://kwant.si/tg/')) problems.push(`${file}: moved to ${st.url}`);
      const copy = want === 'empty' ? 'Nothing to open yet.\nTap a kwant link someone shared in a chat, and the app opens here.\nMake your own at kwant.si' : 'This link isn’t complete.\nAsk for a new one.';
      if (st.state !== want || st.vis === 'none' || st.text.replace(/\n+/g, '\n').trim() !== copy) problems.push(`${file}: calm page not shown ${JSON.stringify(st)}`);
      if (st.frames) problems.push(`${file}: framed something`);
      if (param && st.body.includes(param.slice(2, 12))) problems.push(`${file}: echoes the parameter`);
      if (st.tg !== (dark ? 'dark' : 'light')) problems.push(`${file}: theme ${st.tg}`);
      if (!st.ev.includes('web_app_ready') || !st.ev.includes('web_app_expand')) problems.push(`${file}: events ${st.ev}`);
      if (st.alert) problems.push(`${file}: script ran`);
      if (st.sw > 390) problems.push(`${file}: scrolls sideways`);
      for (const c of cspHits) problems.push(`${file}: ${c}`);
      if (name === 'empty') {
        const a = await pg.$('.st-empty a');
        await pg.keyboard.press('Tab');
        if (!(await a.evaluate((x) => x === document.activeElement))) problems.push(`${file}: link not keyboard reachable`);
        const box = await a.boundingBox();
        if (box.height < 44) problems.push(`${file}: link target ${box.height} px`);
        if ((await pg.$$('.st-empty h1')).length !== 1) problems.push(`${file}: no h1`);
        // Inside Telegram the link opens through Telegram (web_app_open_link) and the launcher stays put.
        await pg.keyboard.press('Enter');
        await pg.waitForTimeout(300);
        const o = await pg.evaluate(() => ({ url: location.href, ev: window.__tg.filter(([t]) => t === 'web_app_open_link').map(([, d]) => d) }));
        if (!o.url.startsWith('https://kwant.si/tg/') || o.ev.length !== 1 || o.ev[0].url !== 'https://kwant.si/') problems.push(`${file}: own link ${JSON.stringify(o)}`);
      }
      await pg.close();
    }
  }
  if (framed.length) problems.push(`launcher: a refused link was framed ${framed}`);
  const desk = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await serve(desk);
  const dp = await desk.newPage();
  for (const [n, q] of [['broken', '?tgWebAppStartParam=k1zzzz'], ['empty', '']]) {
    await dp.goto(`https://kwant.si/tg/${q}`);
    await dp.waitForTimeout(300);
    await dp.screenshot({ path: path.join(out, `launcher-${n}-desktop.png`) });
    shots++;
  }
  await desk.close();
  await ctx.close();
}

await browser.close();
await fake.close();
if (problems.length) {
  console.error(problems.join('\n'));
  console.error(`FAIL: ${problems.length} problems, ${shots} shots in ${out}`);
  process.exit(1);
}
console.log(`OK: ${shots} shots in ${out}`);
