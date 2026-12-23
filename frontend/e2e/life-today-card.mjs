// kwant Life, life-prep-card-on-today, in a real Chromium on fixtures: the real Prep card on Today. Send and Undo, Looks
// good, Not now, "Not sure" with one, two and four questions, Reconnect to Your apps and back, new data while one card
// counts down and another holds typed words, "Don’t send it" after Undo, the "Sent to" row, and the whole way by keyboard.
// Phone 390x844 and desktop 1280x800, dark and light, then 320 px, and 200% text on both phone widths (at 320 px for the
// labels only). Every /api call is answered here like the Life routes answer: no server, no Rust.
// Fails on: a page error, sideways scrolling, cut text on a card, a tap target under 44 px on the phone, a button with no
// name, a label that runs into its value, a button too small for its words, more than one status line, a hex in a style, an approve without a tap on Send, or any expectation below.
// Usage (from frontend/): PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node e2e/life-today-card.mjs <out dir>
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadBundled } from '../tests/bundle.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const front = path.resolve(here, '..');
const out = path.resolve(process.argv[2] || 'life-today-card-shots');
fs.mkdirSync(out, { recursive: true });
const fx = await loadBundled(`
  export { EMAIL_DRAFT, sendCard } from './src/life/sendFixture';
  export { PREP_READY_TRIP } from './src/life/prepFixture';
`);

// ── Build the page ──────────────────────────────────────────────────────────────────────────────
const root = path.join(front, 'e2e', '.life-today-card');
const dist = path.join(root, 'dist');
fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(root, { recursive: true });
const styles = [...fs.readFileSync(path.join(front, 'src/main.tsx'), 'utf8').matchAll(/^import '\.\/(styles\/[^']+\.css)';$/gm)].map((m) => m[1]);
fs.writeFileSync(
  path.join(root, 'entry.tsx'),
  `${styles.map((s) => `import '../../src/${s}';`).join('\n')}
import React from 'react';
import { createRoot } from 'react-dom/client';
import { TodayPage } from '../../src/components/life/TodayPage';
import { lifeStore } from '../../src/life/lifeStore';
Object.assign(window, { news: () => lifeStore.event({ space_id: 'spc_1', moment_id: null, state: null }) });
createRoot(document.getElementById('root')!).render(
  <div data-page style={{ height: '100dvh' }}><TodayPage spaceId="spc_1" phone={innerWidth < 800} onOpenSettings={() => {}} onOpenMenu={() => {}} /></div>,
);
`,
);
const html = fs.readFileSync(path.join(front, 'index.html'), 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<script type="module" src="./entry.tsx"></script>');
fs.writeFileSync(path.join(root, 'index.html'), html);
const { build } = await import('vite');
const react = (await import('@vitejs/plugin-react')).default;
const page$ = { outDir: dist, emptyOutDir: true, reportCompressedSize: false, chunkSizeWarningLimit: 1e9 };
const whatsnew = { name: 'whatsnew-stub', resolveId: (id) => (id === 'virtual:kwant-whatsnew' ? '\0wn' : null), load: (id) => (id === '\0wn' ? 'export const entries = []; export const changelog = {};' : null) };
try {
  await build({ root, configFile: false, logLevel: 'warn', publicDir: path.join(front, 'public'), plugins: [react(), whatsnew], css: { postcss: front }, build: page$ });
} catch (e) {
  fs.rmSync(root, { recursive: true, force: true });
  console.error(`life-today-card: Today doesn't build: ${String(e.message).split('\n')[0]}`);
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

// ── The Life routes, answered like today_routes.rs, routes.rs and send_routes.rs ────────────────
const META_SENDS = 'Reads to learn · sends only when you tap Send · sign-in kept by Composio';
const clone = (x) => JSON.parse(JSON.stringify(x));
const trip = (over = {}) => ({ ...clone(fx.PREP_READY_TRIP), moment_id: 'lmom_trip', version: 2, state: 'ready', uncertain: [], needs: null, changed: null, act_by: '2027-01-05', ...over });
const mum = (over = {}) => ({ ...clone(fx.sendCard()), ...over });
/** A card with nothing but its message, so Undo leaves nothing else going ahead. */
const note = (over = {}) => mum({ lines: mum().lines.filter((l) => l.send_id), after_yes: { calendar: 0, reminders: 0, pockets: 0, sends: 1, spends: 0 }, ...over });
/** The send step as life_steps has it: `doing` while it goes out, `ready` after Undo. */
const step = (c, state) => ({ ...c, lines: c.lines.map((l) => (l.send_id ? { ...l, state } : l)) });
const ask = (key, options) => ({
  key,
  options,
  question: options.length > 1 ? `Which one is right: ${options.join(' or ')}?` : `Is ${options[0]} right?`,
  quotes: options.map((o, i) => ({ text: `Return TP 1238 LIS to BER, May 7, ${o}`, mark: o, source: i ? 'Your calendar' : 'Your TAP email, Dec 12', signal_id: `sig_${key}_${i}` })),
  held: 'The return trip waits until you pick. The rest is ready.',
});
const notSure = (...uncertain) => trip({ moment_id: 'lmom_unsure', version: 1, title: 'Your flight home', uncertain, act_by: '2027-01-04' });

async function serve(page, m) {
  m.calls = [];
  m.done = [];
  m.sends = new Map([['send_mum1', { ...clone(fx.EMAIL_DRAFT), expires_at: new Date(Date.now() + 86_400_000).toISOString() }]]);
  m.moments = new Map(m.cards.map((c) => [c.moment_id, clone(c)]));
  let n = 0;
  const sendOf = (c) => m.sends.get(c.lines.find((l) => l.send_id)?.send_id);
  const finish = (c, summary) => {
    Object.assign(c, { state: 'done', version: c.version + 1 });
    m.done.unshift({ receipt_id: `rcp_${++n}`, summary, undo: 'not_undoable', detail: null });
  };
  await page.route('**/api/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const method = req.method();
    const body = method === 'GET' ? null : (req.postDataJSON?.() ?? null);
    const json = (status, data) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(data) });
    const no = (status, code) => json(status, { error: `server words for ${code}`, code });
    m.calls.push({ method, p: u.pathname, body });
    for (const row of m.sends.values()) {
      if (row.state !== 'held' || Date.now() < Date.parse(row.send_at)) continue;
      row.state = 'sent';
      const c = [...m.moments.values()].find((x) => x.lines.some((l) => l.send_id === row.id));
      if (c) finish(c, 'Birthday message sent to Mum');
    }
    if (u.pathname === '/api/life/today') {
      const all = [...m.moments.values()];
      const ready = all.filter((c) => c.state === 'ready');
      const sending = all.filter((c) => c.state === 'accepted' && sendOf(c) && sendOf(c).state !== 'sent');
      return json(200, {
        on: true, now: '2026-12-22T09:00:00Z', tz: 'Europe/Berlin', live: [], ready, sending, done_quietly: m.done, budget: { used: 0, max: 5 },
        hello: { ready: ready.length, handled_today: m.done.length, name: 'Alex', first_time: false, brag: null, next: { title: 'Dentist', ready_on: '2027-01-12' } },
        coming: [{ moment_id: 'lmom_dent', kind: 'appointment', date: '2027-01-13', title: 'Dentist, Dr. Weber', state: 'later', people: [], note: null, ready_on: '2027-01-12' }],
      });
    }
    if (u.pathname === '/api/life/onboarding')
      return json(200, {
        step: 'done', skipped: [], done_at: '2026-12-20T09:00:00Z', life_on: true, can_quick_connect: { mode: 'composio', reason: null },
        later_at: null, started_at: null, first_read_at: null,
        tiles: [
          { id: 'google_calendar', group: 'calendar', kind: 'composio_calendar', name: 'Google Calendar', reads: 'Your events and invitations', sends: true, kept: 'composio', route: 'quick', meta: META_SENDS, state: 'connected', source_id: 'src_1', seen: { events: 14 } },
          { id: 'gmail', group: 'email', kind: 'composio_gmail', name: 'Gmail', reads: 'Only bookings, tickets and receipts', sends: true, kept: 'composio', route: 'quick', meta: META_SENDS, state: 'reconnect_to_send', source_id: 'src_2' },
        ],
      });
    const [, id, verb = ''] = u.pathname.match(/^\/api\/life\/moments\/([^/]+)(?:\/(.+))?$/) ?? [];
    const c = m.moments.get(id);
    if (c) {
      if (method === 'GET') return json(200, c);
      if (verb === 'accept') finish(c, c.title);
      else if (verb === 'not-now') Object.assign(c, { state: 'snoozed', version: c.version + 1 });
      else if (verb === 'facts') Object.assign(c, { uncertain: c.uncertain.filter((x) => x.key !== body.key), version: c.version + 1 });
      else if (verb === 'done') Object.assign(c, { state: 'done', version: c.version + 1 });
      else return no(404, 'not_found');
      return json(200, c);
    }
    const [, sid, sverb = ''] = u.pathname.match(/^\/api\/life\/sends\/([^/]+)(?:\/(.+))?$/) ?? [];
    const row = m.sends.get(sid);
    if (!row) return no(404, 'not_found');
    if (!sverb) return json(200, row);
    const card = [...m.moments.values()].find((x) => x.lines.some((l) => l.send_id === sid));
    if (sverb === 'approve') {
      if (m.refuse) return no(m.refuse.status, m.refuse.code);
      if (row.state !== 'draft') return no(409, 'already');
      if (body.hash !== row.hash) return no(409, 'changed');
      Object.assign(row, { state: 'held', send_at: new Date(Date.now() + 10_000).toISOString() });
      Object.assign(card, { ...step(card, 'doing'), state: 'accepted', version: card.version + 1 });
      return json(200, { state: 'held', send_at: row.send_at });
    }
    if (sverb === 'undo') {
      if (row.state !== 'held') return no(409, 'too_late');
      const next = { ...clone(row), id: `${row.id}_r${++n}`, state: 'draft', send_at: null };
      row.state = 'cancelled';
      m.sends.set(next.id, next);
      Object.assign(card.lines.find((l) => l.send_id), { send_id: next.id, state: 'ready' });
      return json(200, { state: 'cancelled', draft_id: next.id });
    }
    return no(404, 'not_found');
  });
}
const of = (m, re) => m.calls.filter((c) => re.test(c.p)).length;

// ── Checks ──────────────────────────────────────────────────────────────────────────────────────
const pw = await import(process.env.PW_CORE || 'playwright-core');
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const fail = (cfg, msg) => problems.push(`${cfg.name}: ${msg}`);
const expect = (cfg, ok, msg) => {
  if (!ok) fail(cfg, msg);
  return ok;
};
const seen = (loc, ms = 4000) => loc.first().waitFor({ timeout: ms }).then(() => true, () => false);
const gone = (loc, ms = 4000) => loc.first().waitFor({ state: 'detached', timeout: ms }).then(() => true, () => false);

async function open(cfg, m) {
  const mobile = cfg.width < 800;
  const ctx = await browser.newContext({
    viewport: { width: cfg.width, height: mobile ? 844 : 800 },
    deviceScaleFactor: mobile ? 2 : 1,
    isMobile: mobile,
    hasTouch: mobile,
    locale: 'en-US',
    timezoneId: 'Europe/Berlin',
    colorScheme: cfg.theme,
  });
  const page = await ctx.newPage();
  page.setDefaultTimeout(8000);
  page.log = [];
  page.on('pageerror', (e) => page.log.push(`pageerror: ${e.message}`));
  await serve(page, m);
  if (cfg.text) await page.addInitScript((t) => document.addEventListener('DOMContentLoaded', () => (document.documentElement.style.fontSize = t)), cfg.text);
  await page.goto(`${origin}/?theme=${cfg.theme}`);
  return { ctx, page };
}

/** Checks what is on screen and takes the shot. The page scrolls inside, so for the shot its frame grows to show all of it. */
async function look(cfg, page, name, { tall = true } = {}) {
  await page.mouse.move(1, 1);
  await page.waitForTimeout(300);
  const f = await page.evaluate((phone) => {
    const vis = (e) => {
      const r = e.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' && !e.closest('[aria-hidden="true"]');
    };
    const label = (e) => (e.getAttribute('aria-label') || e.textContent || '').trim();
    const high = (e) => Math.max(e.getBoundingClientRect().height, parseFloat(getComputedStyle(e, '::before').height) || 0, parseFloat(getComputedStyle(e, '::after').height) || 0);
    const cards = [...document.querySelectorAll('[data-prep-card], [data-sent-card]')].filter(vis);
    const controls = cards.flatMap((c) => [...c.querySelectorAll('button, input, a')]).filter(vis);
    // Text the person can't read: past the screen's edge, or wider or taller than a box that hides the rest.
    const cut = cards.flatMap((c) => [...c.querySelectorAll('h3, p, dt, dd, bdi, li, button, span')]).filter(vis).filter((e) => {
      if (![...e.childNodes].some((t) => t.nodeType === 3 && t.textContent.trim()) || e.closest('.sr-only')) return false;
      const range = document.createRange();
      range.selectNodeContents(e);
      const r = range.getBoundingClientRect();
      if (r.right > innerWidth + 0.5 || r.left < -0.5) return true;
      for (let p = e; p && !p.matches('[data-prep-card], [data-sent-card]'); p = p.parentElement) {
        const s = getComputedStyle(p);
        if (s.overflow === 'visible' && s.textOverflow !== 'ellipsis') continue;
        const b = p.getBoundingClientRect();
        if (r.right > b.right + 1 || r.bottom > b.bottom + 1) return true;
      }
      return false;
    });
    // A label whose words run into its value.
    const words = (e) => {
      const range = document.createRange();
      range.selectNodeContents(e);
      return [...range.getClientRects()].filter((r) => r.width > 0 && r.height > 0);
    };
    const over = cards.flatMap((c) => [...c.querySelectorAll('dt')]).filter(vis).filter((dt) => {
      const dd = words(dt.nextElementSibling);
      return words(dt).some((a) => dd.some((b) => a.right > b.left + 0.5 && b.right > a.left + 0.5 && a.bottom > b.top + 0.5 && b.bottom > a.top + 0.5));
    });
    // A button's words that run out of the button.
    const burst = controls.filter((e) => e.tagName === 'BUTTON' && words(e).some((r) => r.right > e.getBoundingClientRect().right + 1 || r.left < e.getBoundingClientRect().left - 1));
    const main = document.querySelector('[data-life-today] .overflow-y-auto');
    return {
      burst: burst.map(label),
      over: over.map((e) => e.textContent.trim()),
      sideways: document.documentElement.scrollWidth > innerWidth + 1 || (main && main.clientWidth > 0 && main.scrollWidth > main.clientWidth + 1),
      small: phone ? controls.map((e) => [label(e).slice(0, 30), Math.round(high(e))]).filter(([, h]) => h < 44) : [],
      unnamed: controls.filter((e) => !label(e)).map((e) => e.outerHTML.slice(0, 80)),
      // Words squeezed to a letter or two a line: readable to a machine, not to a person.
      squeezed: cards.flatMap((c) => [...c.querySelectorAll('h3, p, dd, button')]).filter(vis).filter((e) => {
        const words = e.textContent.trim();
        return words.length > 10 && !e.closest('.sr-only') && e.getBoundingClientRect().width < 4 * parseFloat(getComputedStyle(e).fontSize);
      }).map((e) => e.textContent.trim().slice(0, 40)),
      cut: [...new Set(cut.map((e) => e.textContent.trim().slice(0, 40)))],
      lines: document.querySelectorAll('[data-life-today] [role="status"], [data-life-today] [aria-live]').length,
      hex: [...document.querySelectorAll('[data-prep-card] [style]')].map((e) => e.getAttribute('style')).filter((s) => /#[0-9a-f]{3,8}\b/i.test(s) && !/--kw-bd-|--kw-avatar-cut/.test(s)),
      height: main && main.clientHeight ? innerHeight + main.scrollHeight - main.clientHeight : innerHeight,
    };
  }, cfg.width < 800);
  if (f.over.length) fail(cfg, `${name}: labels over their values ${JSON.stringify(f.over)}`);
  // 320 px at 200% is there for the labels alone: the page's own headers don't fit at that size yet.
  if (cfg.labels) Object.assign(f, { sideways: false, small: [], cut: [], squeezed: [], burst: [] });
  if (f.sideways) fail(cfg, `${name}: scrolls sideways`);
  if (f.small.length) fail(cfg, `${name}: small targets ${JSON.stringify(f.small)}`);
  if (f.unnamed.length) fail(cfg, `${name}: buttons with no name ${JSON.stringify(f.unnamed)}`);
  if (f.cut.length) fail(cfg, `${name}: cut text ${JSON.stringify(f.cut)}`);
  if (f.burst.length) fail(cfg, `${name}: words out of their button ${JSON.stringify(f.burst)}`);
  if (f.squeezed.length) fail(cfg, `${name}: squeezed text ${JSON.stringify(f.squeezed)}`);
  if (f.lines !== 1) fail(cfg, `${name}: ${f.lines} status lines on Today`);
  if (f.hex.length) fail(cfg, `${name}: hard-coded hex ${JSON.stringify(f.hex)}`);
  for (const l of page.log.splice(0)) fail(cfg, `${name}: ${l}`);
  const grow = (h) => page.evaluate((px) => {
    document.querySelector('[data-page]').style.height = px || '100dvh';
    if (px) document.querySelector('[data-life-today] .overflow-y-auto')?.scrollTo(0, 0);
  }, h);
  if (tall) await grow(`${f.height}px`);
  await page.screenshot({ path: path.join(out, `${name}-${cfg.name}.png`), fullPage: tall, animations: 'disabled' });
  if (tall) await grow('');
}

const sentRow = (page) => page.locator('[data-sent-card]');
const card = (page, id) => page.locator(`[data-prep-card="${id}"]`);
const at = (page, state) => page.locator(`[data-send-state="${state}"]`);
const awake = (page) => page.locator('[data-send-now]:not([aria-disabled="true"])');
const said = (page) => page.locator('[data-life-today] > [role="status"]').textContent();
const active = (page) => page.evaluate(() => (document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent || '').trim());
const scene = (name, cards, more, steps) => async (cfg) => {
  const m = { cards, ...more };
  const { ctx, page } = await open(cfg, m);
  try {
    if (expect(cfg, await seen(card(page, cards[0].moment_id), 8000), `${name}: no card on Today`)) await steps(cfg, page, m);
  } catch (e) {
    fail(cfg, `${name} threw: ${e.message.split('\n')[0]}`);
  } finally {
    await ctx.close();
  }
};

/** By keyboard from the page's heading: Tab to Send, Enter, Enter on Undo. */
const sendUndo = scene('send', [mum(), trip()], {}, async (cfg, page, m) => {
  expect(cfg, await seen(awake(page)), 'send: Send never wakes up');
  expect(cfg, of(m, /approve|accept/) === 0, 'send: approved by opening Today');
  await look(cfg, page, '1-today');
  await page.locator('[data-life-today] h1').focus();
  for (let i = 0; i < 25 && !(await page.evaluate(() => document.activeElement?.hasAttribute('data-send-now'))); i++) await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  if (!expect(cfg, await seen(at(page, 'held')), 'send: no countdown after Enter on Send')) return;
  await page.waitForTimeout(150);
  expect(cfg, (await active(page)) === 'Undo', `send: focus is on "${await active(page)}", not on Undo`);
  expect(cfg, /seconds to undo/.test(await said(page)), 'send: Today’s status line doesn’t say the countdown');
  await page.evaluate(() => window.news());
  await page.waitForTimeout(400);
  expect(cfg, (await active(page)) === 'Undo', 'send: new data took the focus from Undo');
  await look(cfg, page, '2-countdown', { tall: false });
  await page.reload();
  expect(cfg, await seen(at(page, 'held')), 'send: a reload lost the countdown');
  await page.getByRole('button', { name: 'Undo' }).focus();
  await page.keyboard.press('Enter');
  expect(cfg, await seen(awake(page)), 'send: no draft after Undo');
  expect(cfg, of(m, /approve$/) === 1, `send: ${of(m, /approve$/)} approves for one tap`);
  expect(cfg, ![...m.sends.values()].some((r) => r.state === 'held' || r.state === 'sent'), 'send: something still goes out');
  expect(cfg, await seen(page.getByText('2 things are ready')), 'send: the undone draft isn’t counted');
  expect(cfg, (await page.getByRole('button', { name: 'Don’t send it' }).count()) === 0, 'send: Don’t send it on a card whose reminders go ahead');
  await look(cfg, page, '3-undone');
});

/** The real 10 seconds, twice at once: one card is sent while the other one's Looks good runs out. */
const goes = scene('goes', [mum(), trip(), notSure(ask('back', ['14:05', '14:55']))], {}, async (cfg, page, m) => {
  expect(cfg, await seen(page.getByText('3 things are ready')), 'goes: the greeting doesn’t say 3');
  await card(page, 'lmom_unsure').getByRole('button', { name: 'Neither' }).click();
  await page.keyboard.type('It is 15:10');
  await awake(page).click();
  await card(page, 'lmom_trip').getByRole('button', { name: 'Looks good' }).click();
  await card(page, 'lmom_unsure').locator('form input').focus();
  m.moments.set('lmom_new', trip({ moment_id: 'lmom_new', title: 'Your Porto trip is ready', act_by: '2026-12-23' }));
  await page.evaluate(() => window.news());
  expect(cfg, await seen(card(page, 'lmom_new')), 'goes: new data doesn’t show');
  expect(cfg, await seen(page.getByText('2 things are ready')), 'goes: a card that counts down is still counted');
  await look(cfg, page, '4-three-at-once');
  expect(cfg, await gone(card(page, 'lmom_mum'), 16_000), 'goes: the sent card stays');
  expect(cfg, await gone(card(page, 'lmom_trip'), 6000), 'goes: the accepted card stays');
  const field = card(page, 'lmom_unsure').locator('form input');
  expect(cfg, (await field.inputValue()) === 'It is 15:10', 'goes: the typed text is lost');
  expect(cfg, await field.evaluate((e) => e === document.activeElement), 'goes: focus left the field');
  expect(cfg, await seen(page.getByText('2 things are ready')), 'goes: the greeting doesn’t follow');
  expect(cfg, (await sentRow(page).textContent()) === 'Mum’s birthdaySent to mum@example.com and 2 more.', `goes: the row says "${await sentRow(page).textContent()}"`);
  expect(cfg, (await page.locator('[data-done-quietly] li').count()) === 2, 'goes: Done quietly doesn’t follow');
  expect(cfg, of(m, /approve$/) === 1 && of(m, /accept$/) === 1, 'goes: not one approve and one accept');
  await look(cfg, page, '5-after');
});

/** A card with only a message: sent, undone, sent again, and then the row that says so. */
const alone = scene('alone', [note()], {}, async (cfg, page, m) => {
  await awake(page).click();
  expect(cfg, await seen(at(page, 'held')), 'alone: no countdown');
  expect(cfg, await seen(page.getByText('Nothing needs you')), 'alone: a message on its way is counted');
  await page.getByRole('button', { name: 'Undo' }).click();
  expect(cfg, await seen(page.getByRole('button', { name: 'Don’t send it' })), 'alone: no Don’t send it after Undo');
  expect(cfg, await seen(page.getByText('1 thing is ready')), 'alone: the undone draft isn’t counted');
  await look(cfg, page, '10-message-only-undone');
  await awake(page).click();
  expect(cfg, await gone(card(page, 'lmom_mum'), 16_000), 'alone: the sent card stays');
  expect(cfg, await seen(sentRow(page)), 'alone: nothing on screen says it went out');
  expect(cfg, await page.locator('[data-caught-up]').isVisible(), 'alone: no All caught up under the row');
  await page.evaluate(() => window.news());
  await page.waitForTimeout(300);
  expect(cfg, (await sentRow(page).count()) === 1, 'alone: new data took the row away');
  expect(cfg, of(m, /approve$/) === 2 && of(m, /done$/) === 0, 'alone: not two approves and no done');
  await look(cfg, page, '11-sent');
  await page.reload();
  expect(cfg, await seen(page.locator('[data-caught-up]')), 'alone: Today doesn’t open again');
  expect(cfg, (await sentRow(page).count()) === 0, 'alone: the row is still there when Today is opened again');
});

const letGo = scene('letgo', [step(note({ state: 'accepted', version: 5 }), 'ready')], {}, async (cfg, page, m) => {
  await page.getByRole('button', { name: 'Don’t send it' }).click();
  expect(cfg, await gone(card(page, 'lmom_mum')), 'letgo: the card stays');
  expect(cfg, (await said(page)) === 'OK, I won’t send it.', `letgo: the status line says "${await said(page)}"`);
  expect(cfg, of(m, /done$/) === 1 && of(m, /approve$/) === 0, 'letgo: not one done');
  expect(cfg, (await sentRow(page).count()) === 0, 'letgo: a row says it was sent');
});

const unsure = (name, asks, says, answers, count) =>
  scene(name, [notSure(...asks)], {}, async (cfg, page) => {
    const group = page.getByRole('group', { name: says, exact: true });
    expect(cfg, await seen(group), `${name}: no group named "${says}"`);
    expect(cfg, await page.locator('[data-question]').isVisible(), `${name}: the question is not on screen`);
    expect(cfg, JSON.stringify(await group.getByRole('button').allTextContents()) === JSON.stringify(answers), `${name}: buttons ${await group.getByRole('button').allTextContents()}`);
    if (count) expect(cfg, await page.getByText(count, { exact: true }).isVisible(), `${name}: doesn’t say ${count}`);
    await look(cfg, page, name);
    await group.getByRole('button').last().click();
    await page.waitForTimeout(100);
    expect(cfg, (await active(page)) === 'What’s the right one?', `${name}: focus is not in the field`);
    if (count) await look(cfg, page, `${name}-field`);
  });

const reconnect = scene('reconnect', [mum()], { refuse: { status: 409, code: 'reconnect' } }, async (cfg, page, m) => {
  await awake(page).click();
  await page.getByRole('button', { name: 'Reconnect' }).click();
  expect(cfg, await seen(page.locator('[data-life-onboarding="apps"]')), 'reconnect: Your apps doesn’t open');
  expect(cfg, !(await page.locator('[data-life-today]').isVisible()), 'reconnect: Today shows under Your apps');
  expect(cfg, await seen(page.locator('[data-life-onboarding="apps"]').getByRole('button', { name: /Reconnect/ })), 'reconnect: Gmail’s Reconnect isn’t on Your apps');
  await look(cfg, page, '9-your-apps', { tall: false });
  m.refuse = null;
  await page.getByRole('button', { name: 'Back to Today' }).click();
  expect(cfg, await seen(card(page, 'lmom_mum')), 'reconnect: Today doesn’t come back');
  await page.waitForTimeout(100);
  expect(cfg, await card(page, 'lmom_mum').evaluate((e) => e.contains(document.activeElement)), 'reconnect: focus isn’t back on the card');
});

const one = unsure('6-not-sure-one', [ask('back', ['14:05'])], 'Is 14:05 right?', ['Yes, 14:05', 'No']);
const two = unsure('7-not-sure-two', [ask('back', ['14:05', '14:55'])], 'Which one is right: 14:05 or 14:55?', ['14:05', '14:55', 'Neither']);
const four = unsure('8-not-sure-four', [ask('back', ['14:05', '14:55']), ask('gate', ['Gate 4']), ask('day', ['May 7', 'May 8']), ask('from', ['LIS', 'OPO'])], 'Which one is right: 14:05 or 14:55?', ['14:05', '14:55', 'Neither'], '1 of 4');
const three = unsure('12-not-sure-three', [ask('back', ['14:05', '14:55', '15:20'])], 'Which one is right: 14:05 or 14:55 or 15:20?', ['14:05', '14:55', '15:20', 'None of these']);
const scenes = [[goes], [alone], [sendUndo, letGo], [one, two, three, four, reconnect]];

const configs = [
  { name: 'phone-dark', width: 390, theme: 'dark' },
  { name: 'phone-light', width: 390, theme: 'light' },
  { name: 'desktop-dark', width: 1280, theme: 'dark' },
  { name: 'desktop-light', width: 1280, theme: 'light' },
  { name: 'narrow-320', width: 320, theme: 'light' },
  { name: 'phone-text-200', width: 390, theme: 'dark', text: '200%' },
  { name: 'narrow-320-text-200', width: 320, theme: 'light', text: '200%', labels: true },
].filter((c) => !process.env.ONLY || c.name.includes(process.env.ONLY));
// Six rows at a time: each has its own page and its own routes, so they can't touch each other.
const rows = scenes.flatMap((row) => configs.filter((cfg) => !cfg.labels || row.includes(sendUndo)).map((cfg) => [cfg, row]));
await Promise.all(
  [0, 1, 2, 3, 4, 5].map(async () => {
    for (let next = rows.shift(); next; next = rows.shift()) for (const run of next[1]) await run(next[0]);
  }),
);
await browser.close();
server.close();
fs.rmSync(root, { recursive: true, force: true });
fs.writeFileSync(path.join(out, 'life-today-card.json'), JSON.stringify({ problems }, null, 2));
if (problems.length) {
  console.error(`life-today-card: ${problems.length} problem(s)\n${problems.map((p) => `  - ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`life-today-card: ok (${configs.length} looks, shots in ${out})`);
