// kwant Life "Get to know you" (G1j) in a real Chromium, on fixtures: Today's start card, steps 1–5, every app tile
// state the screens can reach, the key sheet, the resume chip. Phone 390x844 and desktop 1280x800, dark and light, and
// reduced motion. Every /api call is answered here (a small model of G1a's onboarding route and the spec's G1b–G1f
// shapes), so no server or Rust build is needed. Fails on: a page error, sideways scrolling or a tap target under
// 44 px on the phone, a step whose heading doesn't take focus, a button with no name, moving art under reduced motion,
// or any expectation below.
// Usage (from frontend/): PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node e2e/life-onboarding.mjs <out dir>
// Builds its own page from src/ with Vite (the app's CSS in main.tsx's order around <TodayPage>).
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const front = path.resolve(here, '..');
const out = path.resolve(process.argv[2] || 'life-onboarding-shots');
fs.mkdirSync(out, { recursive: true });

// ── Build the page ──────────────────────────────────────────────────────────────────────────────
const root = path.join(front, 'e2e', '.life-onboarding');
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
const phone = innerWidth < 800;
createRoot(document.getElementById('root')!).render(
  <div style={{ height: '100dvh' }}><TodayPage spaceId="sp1" phone={phone} /></div>,
);
`,
);
const html = fs.readFileSync(path.join(front, 'index.html'), 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<script type="module" src="./entry.tsx"></script>');
fs.writeFileSync(path.join(root, 'index.html'), html);
const { build } = await import('vite');
const react = (await import('@vitejs/plugin-react')).default;
await build({ root, configFile: false, logLevel: 'warn', publicDir: path.join(front, 'public'), plugins: [react(), { name: 'whatsnew-stub', resolveId: (id) => (id === 'virtual:kwant-whatsnew' ? '\0wn' : null), load: (id) => (id === '\0wn' ? 'export const entries = []; export const changelog = {};' : null) }], css: { postcss: front }, build: { outDir: dist, emptyOutDir: true, reportCompressedSize: false, chunkSizeWarningLimit: 1e9 } });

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

// ── The fixture server ──────────────────────────────────────────────────────────────────────────
const META_SENDS = 'Reads to learn · sends only when you tap Send · sign-in kept by Composio';
const META_COMPOSIO = 'Reads to learn · sign-in kept by Composio';
const META_ONLY = 'Reads only · stays in your kwant';
const TILES = [
  { id: 'google_calendar', group: 'calendar', kind: 'composio_calendar', name: 'Google Calendar', reads: 'Your events and invitations', sends: true, kept: 'composio', route: 'quick', meta: META_SENDS },
  { id: 'calendar_link', group: 'calendar', kind: 'ics', name: 'Calendar link', reads: 'Events from any calendar’s private link', sends: false, kept: 'kwant', route: 'link', meta: META_ONLY },
  { id: 'gmail', group: 'email', kind: 'composio_gmail', name: 'Gmail', reads: 'Only bookings, tickets and receipts', sends: true, kept: 'composio', route: 'quick', meta: META_SENDS },
  { id: 'notion', group: 'notes', kind: 'composio_notion', name: 'Notion', reads: 'Only the pages you pick', sends: false, kept: 'composio', route: 'quick', meta: META_COMPOSIO },
  { id: 'notion_token', group: 'notes', kind: 'notion_token', name: 'Notion token', reads: 'Only the pages you pick', sends: false, kept: 'kwant', route: 'token', meta: META_ONLY },
  { id: 'mailbox', group: 'email', kind: 'mailbox', name: 'Any mailbox (IMAP)', reads: 'Only bookings, tickets and receipts', sends: false, kept: 'kwant', route: 'imap', meta: META_ONLY },
  { id: 'todoist', group: 'tasks', kind: 'ics', name: 'Todoist', reads: 'Tasks with a date, from its calendar feed link', sends: false, kept: 'kwant', route: 'link', meta: META_ONLY },
  { id: 'contacts_file', group: 'people', kind: 'vcard', name: 'Contacts file', reads: 'Names and birthdays only', sends: false, kept: 'kwant', route: 'upload', meta: META_ONLY },
];
const STEPS = ['hello', 'you', 'people', 'apps', 'nudge', 'found', 'done'];

function model(o = {}) {
  return {
    step: 'hello',
    skipped: [],
    skipped_tiles: [],
    later_at: null,
    done_at: null,
    started_at: null,
    reason: 'needs_key',
    connected: {},
    reconnect: [],
    about: [{ key: 'name', value: 'Oleks' }],
    people: [{ id: 'p1', name: 'Anna', relation: 'Partner', birthday: '12-23' }],
    settings: { on: true, quiet_max: 3, quiet_from: '22:00', quiet_to: '07:00', geo_on: true, prep_bot: null, kinds: {}, my_birthday: null, hosted: false, forward_address: null },
    statusCalls: 0,
    calls: [],
    ...o,
  };
}
const answer = (m) => ({
  step: m.step,
  skipped: m.skipped,
  later_at: m.later_at,
  done_at: m.done_at,
  started_at: m.started_at,
  first_read_at: null,
  life_on: m.step !== 'hello',
  can_quick_connect: { mode: m.reason ? 'none' : 'own', reason: m.reason },
  tiles: TILES.filter((t) => !(m.reason === 'cloud_off' && t.route === 'quick')).map((t) => ({
    ...t,
    state: m.connected[t.id] ? (m.reconnect.includes(t.id) ? 'reconnect_to_send' : 'connected') : m.skipped_tiles.includes(t.id) ? 'skipped' : t.route === 'quick' && m.reason ? m.reason : 'not_connected',
    ...(m.connected[t.id] ? { source_id: m.connected[t.id], seen: t.id === 'google_calendar' ? { events: 14 } : undefined } : {}),
  })),
});
const TODAY_EMPTY = { on: true, now: '2026-12-14T13:30:00Z', tz: 'Europe/Berlin', hello: { ready: 0, handled_today: 0, name: 'Oleks', brag: null, next: null, first_time: true }, live: [], ready: [], coming: [], done_quietly: [], budget: { used: 0, max: 3 } };

async function serve(page, m) {
  await page.route('**/api/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const p = u.pathname;
    const method = req.method();
    let body = null;
    try {
      body = req.postData() ? JSON.parse(req.postData()) : null;
    } catch {
      body = req.postData();
    }
    m.calls.push({ method, p, body });
    const json = (status, data) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(data ?? {}) });
    if (p === '/api/life/today') return json(200, TODAY_EMPTY);
    if (p === '/api/life/onboarding') {
      if (method === 'GET') return json(200, answer(m));
      m.started_at ??= '2026-12-14T13:30:00Z';
      if (body.skip_tile && !m.skipped_tiles.includes(body.skip_tile)) m.skipped_tiles.push(body.skip_tile);
      if (body.later) m.later_at = '2026-12-14T13:31:00Z';
      const from = STEPS.indexOf(m.step);
      if (body.skip) {
        if (!m.skipped.includes(m.step)) m.skipped.push(m.step);
        m.step = STEPS[from + 1];
      } else if (body.step) {
        if (STEPS.indexOf(body.step) < from && !body.back) return json(422, { error: 'onboarding only moves forward' });
        m.step = body.step;
        if (body.step === 'done') m.done_at = '2026-12-14T13:40:00Z';
      }
      return json(200, answer(m));
    }
    if (p === '/api/life/about') {
      if (method === 'GET') {
        if (m.aboutDelay) await new Promise((r) => setTimeout(r, m.aboutDelay));
        return json(200, { facts: m.about });
      }
      if (body.home && body.apply_everywhere === undefined) return json(200, { location_differs: 'Berlin' });
      // As G1b's about.rs: work_hours is exactly {from, to, days} (deny_unknown_fields) and comes back as one string.
      const w = body.work_hours;
      if (w && (Object.keys(w).sort().join() !== 'days,from,to' || !Array.isArray(w.days))) return json(422, { error: 'unknown field in work_hours', code: 'bad_value' });
      const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];
      const stored = (k, v) => (k === 'work_hours' && v ? `${v.from}-${v.to} ${DAYS.filter((d) => v.days.includes(d)).join(',')}` : v);
      for (const [k, v] of Object.entries(body)) if (k !== 'apply_everywhere') m.about = [...m.about.filter((f) => f.key !== k), ...(v === null ? [] : [{ key: k, value: stored(k, v) }])];
      return json(200, {});
    }
    if (p === '/api/life/people' && method === 'GET') return json(200, { people: m.people });
    if (p === '/api/life/people' && method === 'POST') {
      const person = { id: `p${m.people.length + 1}`, ...body };
      m.people.push(person);
      return json(200, person);
    }
    if (p.startsWith('/api/life/people/') && method === 'DELETE') {
      m.people = m.people.filter((x) => x.id !== p.split('/').pop());
      return route.fulfill({ status: 204 });
    }
    if (p === '/api/life/composio/key') {
      if (String(body.key).includes('bots')) return json(422, { error: 'same project', code: 'same_as_bots' });
      m.reason = null;
      return json(200, {});
    }
    const tk = /^\/api\/life\/composio\/([a-z]+)\/(link|status|pages)$/.exec(p);
    if (tk && tk[2] === 'link') return json(200, { url: `${origin}/fake-composio-sign-in?app=${tk[1]}` });
    if (tk && tk[2] === 'status') return json(200, { connected: ++m.statusCalls >= 2 });
    if (tk && tk[2] === 'pages') return json(200, { pages: [{ id: 'n1', title: 'Trips' }, { id: 'n2', title: 'Wishlist' }, { id: 'n3', title: 'Family' }] });
    if (p === '/api/life/sources' && method === 'POST') {
      const tile = body.kind === 'ics' ? (body.label === 'Todoist' ? 'todoist' : 'calendar_link') : TILES.find((t) => t.kind === body.kind)?.id;
      if (body.kind === 'ics' && !/^https:\/\//.test(body.url)) return json(422, { error: 'That link didn’t open.' });
      const id = `src_${tile}`;
      m.connected[tile] = id;
      return json(200, { id });
    }
    const src = /^\/api\/life\/sources\/([^/]+)(\/bots)?$/.exec(p);
    if (src && src[2]) return json(409, { error: 'bots need composio', code: 'bots_need_composio' });
    if (src && method === 'DELETE') {
      for (const [k, v] of Object.entries(m.connected)) if (v === src[1]) delete m.connected[k];
      return route.fulfill({ status: 204 });
    }
    if (src && method === 'PATCH') return json(200, {});
    if (p === '/api/spaces/sp1/life') {
      if (method === 'PUT') Object.assign(m.settings, body);
      return json(200, m.settings);
    }
    return json(404, { error: 'not in this fixture' });
  });
  await page.route('**/fake-composio-sign-in**', (r) => r.fulfill({ status: 200, contentType: 'text/html', body: '<title>Composio</title><p>Signed in</p>' }));
}

// ── Checks ──────────────────────────────────────────────────────────────────────────────────────
const pw = await import(process.env.PW_CORE || 'playwright-core');
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const fail = (cfg, msg) => problems.push(`${cfg.name}: ${msg}`);
/** Polls `read` until `ok(value)` or `ms` pass, and hands back the last value: for state that arrives from the server. */
const until = async (read, ok, ms = 4000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = await read();
    if (ok(v) || Date.now() > end) return v;
    await new Promise((r) => setTimeout(r, 100));
  }
};
const expect = (cfg, ok, msg) => {
  if (!ok) fail(cfg, msg);
  return ok;
};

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
    reducedMotion: cfg.reduced ? 'reduce' : 'no-preference',
    permissions: ['clipboard-read', 'clipboard-write'],
  });
  const page = await ctx.newPage();
  page.log = [];
  page.on('pageerror', (e) => page.log.push(`pageerror: ${e.message}`));
  await serve(page, m);
  await page.goto(`${origin}/?theme=${cfg.theme}`);
  return { ctx, page };
}

async function look(cfg, page, name) {
  // Park the pointer: a click leaves it over the next screen's button, and the shot would show a hover that isn't there.
  await page.mouse.move(1, 1);
  await page.waitForTimeout(cfg.reduced ? 50 : 700);
  const f = await page.evaluate((phone) => {
    const vis = (e) => {
      const r = e.getBoundingClientRect();
      const s = getComputedStyle(e);
      return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && !e.closest('[aria-hidden="true"]');
    };
    const name = (e) => (e.getAttribute('aria-label') || [...(e.labels || [])].map((l) => l.textContent).join(' ') || e.getAttribute('aria-labelledby') && document.getElementById(e.getAttribute('aria-labelledby'))?.textContent || e.textContent || '').trim();
    const controls = [...document.querySelectorAll('[data-life-onboarding] button, [data-life-onboarding] input:not([type=checkbox]), [data-life-onboarding] select, [data-life-sheet] button, [data-ob-start] button, [data-ob-resume] button')].filter(vis);
    return {
      sideways: document.documentElement.scrollWidth > innerWidth + 1,
      small: phone ? controls.map((e) => [name(e).slice(0, 30), Math.round(e.getBoundingClientRect().height)]).filter(([, h]) => h < 44) : [],
      unnamed: controls.filter((e) => !name(e)).map((e) => e.outerHTML.slice(0, 80)),
      h1: [...document.querySelectorAll('[data-life-onboarding] h1')].map((e) => e.textContent.trim()),
      focus: document.activeElement?.tagName === 'H1' ? document.activeElement.textContent.trim() : `${document.activeElement?.tagName} ${(document.activeElement?.textContent || '').trim().slice(0, 30)}`,
      moving: [...document.querySelectorAll('.kw-ob-buddy, .kw-ob-buddy *, .kw-ob-app, .kw-ob-bub, .kw-ob-say')].flatMap((e) => e.getAnimations().filter((a) => a.playState === 'running').map(() => e.className.toString().slice(0, 40))),
      // The bot's own avatar palette (ModernAvatar's --kw-bd-* data colours) is the one allowed source of a hex.
      hex: [...document.querySelectorAll('[data-life-onboarding] [style], [data-ob-start] [style]')]
        .map((e) => e.getAttribute('style')).filter((s) => /#[0-9a-f]{3,8}\b/i.test(s) && !/--kw-bd-|--kw-avatar-cut/.test(s)),
    };
  }, cfg.width < 800);
  if (f.sideways) fail(cfg, `${name}: scrolls sideways`);
  if (f.small.length) fail(cfg, `${name}: small targets ${JSON.stringify(f.small)}`);
  if (f.unnamed.length) fail(cfg, `${name}: buttons with no name ${JSON.stringify(f.unnamed)}`);
  if (cfg.reduced && f.moving.length) fail(cfg, `${name}: moving under reduced motion ${JSON.stringify(f.moving.slice(0, 4))}`);
  if (f.hex.length) fail(cfg, `${name}: hard-coded hex ${JSON.stringify(f.hex)}`);
  for (const l of page.log.splice(0)) fail(cfg, `${name}: ${l}`);
  await page.screenshot({ path: path.join(out, `${name}-${cfg.name}.png`), fullPage: false });
  return f;
}

const primary = (page) => page.locator('[data-ob-primary]');
async function stepIs(cfg, page, title, name) {
  const h = page.locator('[data-life-onboarding] h1', { hasText: title });
  if (!expect(cfg, await h.waitFor({ timeout: 4000 }).then(() => true, () => false), `${name}: no heading "${title}"`)) return null;
  await page.waitForTimeout(80);
  const f = await look(cfg, page, name);
  expect(cfg, f.focus === title, `${name}: focus is on "${f.focus}", not the step heading`);
  return f;
}

async function walk(cfg) {
  const m = model();
  const { ctx, page } = await open(cfg, m);
  try {
    // Today: the start card takes the place of "Connect a calendar".
    const start = page.locator('[data-ob-start]');
    if (!expect(cfg, await start.waitFor({ timeout: 6000 }).then(() => true, () => false), 'empty Today shows no "Let’s get to know each other" start card')) return;
    expect(cfg, (await page.getByRole('button', { name: 'Connect a calendar' }).count()) === 0, 'Connect a calendar still shows beside the start card');
    expect(cfg, await page.getByText('Or tell me one thing that’s coming up.').isVisible(), 'no try-chip line under the start card');
    await look(cfg, page, '00-today-start');
    await start.getByRole('button', { name: 'Start' }).click();

    // 1 Hello
    await stepIs(cfg, page, 'Hi, I’m kwant', '01-hello');
    expect(cfg, (await primary(page).textContent()).includes('Let’s go'), 'Hello primary is not "Let’s go"');
    await primary(page).click();

    // 2 You: name prefilled, home asks "Use Ljubljana everywhere?", focus is one pick, work hours are not sent unless confirmed.
    await stepIs(cfg, page, 'Nice to meet you', '02-you');
    const nameBox = page.getByLabel('What should I call you?');
    expect(cfg, (await nameBox.inputValue()) === 'Oleks', 'name is not prefilled from what kwant knows');
    await page.getByLabel('Where’s home?').fill('Ljubljana');
    const trips = page.getByRole('radio', { name: 'Trips' });
    await trips.click();
    expect(cfg, (await trips.getAttribute('aria-checked')) === 'true', 'Trips is not picked');
    await trips.click();
    expect(cfg, (await trips.getAttribute('aria-checked')) === 'false', 'tapping the picked focus again does not clear it');
    await trips.click();
    expect(cfg, (await page.getByRole('radiogroup', { name: 'What should I get ready first?' }).count()) === 1, 'focus is not a radiogroup');
    await page.getByRole('button', { name: /Change work hours/ }).click();
    await look(cfg, page, '02b-you-work');
    await page.getByRole('button', { name: 'Cancel' }).click();
    await primary(page).click();
    const ask = page.locator('[data-ob-ask="location"]');
    expect(cfg, await ask.waitFor({ timeout: 3000 }).then(() => true, () => false), 'a different home city does not ask "Use Ljubljana everywhere?"');
    await look(cfg, page, '02c-you-ask');
    const firstAbout = m.calls.find((c) => c.p === '/api/life/about' && c.method === 'PUT');
    expect(cfg, firstAbout && firstAbout.body.home === 'Ljubljana' && firstAbout.body.focus === 'trips' && !('work_hours' in firstAbout.body) && !('name' in firstAbout.body), `You sent ${JSON.stringify(firstAbout?.body)}`);
    await page.getByRole('button', { name: 'Only for Life' }).click();
    expect(cfg, m.calls.some((c) => c.p === '/api/life/about' && c.body?.apply_everywhere === false), 'Only for Life did not send apply_everywhere: false');

    // 3 People: Anna is there; add Ben (Jan 3, Friend) with the keyboard.
    await stepIs(cfg, page, 'Who matters most?', '03-people');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await page.keyboard.type('Ben');
    await page.getByLabel('Day').selectOption('3');
    await page.getByLabel('Month').selectOption('1');
    await page.getByRole('button', { name: 'Friend' }).click();
    await look(cfg, page, '03b-people-add');
    await page.getByRole('button', { name: 'Add Ben' }).press('Enter');
    expect(cfg, await page.getByRole('button', { name: 'Ben, Jan 3' }).waitFor({ timeout: 3000 }).then(() => true, () => false), 'Ben did not appear as a bubble with Jan 3');
    expect(cfg, m.people.some((p) => p.name === 'Ben' && p.birthday === '01-03' && p.relation === 'Friend'), `people sent ${JSON.stringify(m.people)}`);
    await look(cfg, page, '03c-people-added');
    await primary(page).click();

    // 4 Apps: needs a key; the key sheet; a calendar link; quick connect after the key; bots need their own Composio.
    await stepIs(cfg, page, 'Where does your life live?', '04-apps');
    const gmail = page.locator('[data-ob-tile="gmail"]');
    expect(cfg, (await gmail.getAttribute('data-ob-view')) === 'needs_key', 'Gmail tile is not in its needs-a-key state');
    expect(cfg, (await page.locator('[data-ob-tile="contacts_file"]').count()) === 0 || (await page.locator('[data-life-onboarding] [data-ob-tile="contacts_file"]').count()) === 0, 'contacts tile shows on Apps');
    expect(cfg, await page.getByText('Or paste a Notion token.').isVisible(), 'no Notion token line under Notion');
    for (const t of await page.locator('[data-ob-tile] li').allTextContents()) if (/I only read|never send/i.test(t)) fail(cfg, `banned words on a tile: ${t}`);
    // Calendar link: the calendar page is refused with its reason, a webcal link connects.
    await page.locator('[data-ob-tile="calendar_link"]').getByRole('button', { name: /Add link/ }).click();
    const link = page.getByLabel('Your calendar’s private link');
    await link.fill('https://calendar.google.com/calendar/r');
    await link.press('Enter');
    expect(cfg, await page.getByText('That’s the address of the calendar page').isVisible(), 'a calendar page link is not refused with its reason');
    await look(cfg, page, '04b-apps-link');
    // "Send me these steps": the share sheet where there is one, else a copy; never a server call.
    const sendSteps = page.locator('[data-ob-send-steps]');
    const mode = await sendSteps.getAttribute('data-ob-send-steps');
    const before = m.calls.length;
    await sendSteps.getByRole('button', { name: mode === 'share' ? 'Send me these steps' : 'Copy these steps' }).click();
    if (mode === 'copy') {
      expect(cfg, await sendSteps.getByText('Copied. Paste them into a note or a message to yourself.').waitFor({ timeout: 2000 }).then(() => true, () => false), 'Copy these steps did not say Copied');
      const copied = await page.evaluate(() => navigator.clipboard.readText()).catch(() => '');
      expect(cfg, /calendar\.google\.com/.test(copied) && copied.includes(new URL(page.url()).origin), `copied steps were ${JSON.stringify(copied.slice(0, 80))}`);
    }
    expect(cfg, m.calls.length === before, 'Send me these steps called the server');
    await sendSteps.scrollIntoViewIfNeeded();
    await look(cfg, page, '04b2-apps-send-steps');
    await link.fill('webcal://example.com/basic.ics');
    await link.press('Enter');
    const cal = page.locator('[data-ob-tile="calendar_link"][data-ob-view="connected"]');
    expect(cfg, await cal.waitFor({ timeout: 3000 }).then(() => true, () => false), 'the calendar link tile did not turn Connected');
    // Gmail → key sheet → a bots key is refused → the right key connects in the tab it opened.
    await gmail.getByRole('button', { name: /Connect: Gmail/ }).click();
    const sheet = page.locator('[data-life-sheet="life-key"]');
    expect(cfg, await sheet.waitFor({ timeout: 3000 }).then(() => true, () => false), 'Connect without a key does not open the key sheet');
    await look(cfg, page, '04c-apps-key-sheet');
    const keyBox = sheet.getByLabel('Your Composio API key');
    await keyBox.fill('ak_bots_project');
    let popup = page.waitForEvent('popup', { timeout: 3000 }).catch(() => null);
    await sheet.getByRole('button', { name: 'Save key and connect Gmail' }).click();
    await (await popup)?.close();
    // The refusal comes after the key check answers; the popup opens before it, so wait for the line (CI is slower).
    const refused = sheet.getByText('That key is your bots’ project. Life uses its own Composio project, so your bots can’t reach these apps.');
    expect(cfg, await refused.waitFor({ timeout: 3000 }).then(() => true, () => false), 'the bots’ project key is not refused with Ada’s line');
    await keyBox.fill('ak_life_project');
    popup = page.waitForEvent('popup', { timeout: 3000 }).catch(() => null);
    await sheet.getByRole('button', { name: 'Save key and connect Gmail' }).click();
    const tab = await popup;
    expect(cfg, !!tab, 'quick connect did not open the sign-in tab');
    expect(cfg, await gmail.locator('[role=status]', { hasText: 'Finish signing in on the other tab' }).waitFor({ timeout: 3000 }).then(() => true, () => false), 'no "Finish signing in" status while connecting');
    await look(cfg, page, '04d-apps-connecting');
    if (tab) {
      await tab.waitForLoadState().catch(() => undefined);
      expect(cfg, tab.url().includes('/fake-composio-sign-in?app=gmail'), `the tab went to ${tab.url()}`);
      await tab.close();
    }
    expect(cfg, await page.locator('[data-ob-tile="gmail"][data-ob-view="connected"]').waitFor({ timeout: 8000 }).then(() => true, () => false), 'Gmail did not turn Connected after the sign-in');
    await page.locator('[data-ob-tile="gmail"]').getByText('My bots may use it too').click();
    expect(cfg, await page.getByText('Your bots need their own Composio first.').waitFor({ timeout: 3000 }).then(() => true, () => false), '409 bots_need_composio does not say what to do');
    expect(cfg, !(await page.locator('[data-ob-tile="gmail"] input[type=checkbox]').isChecked()), 'the bots box stays ticked after a refusal');
    await look(cfg, page, '04e-apps-connected');
    // Disconnect asks first, Keep it keeps it.
    await page.locator('[data-ob-tile="gmail"]').getByRole('button', { name: 'Disconnect and forget what I learned' }).click();
    expect(cfg, await page.getByRole('group', { name: 'Disconnect Gmail?' }).isVisible(), 'Disconnect does not ask first');
    await look(cfg, page, '04f-apps-disconnect');
    await page.getByRole('button', { name: 'Keep it' }).click();
    // Skip for now: the tiles not connected say Skipped from now on.
    await page.locator('[data-life-onboarding] [data-ob-quiet]').first().click();

    // 5 Nudges: saved values, one change, "I prepare, you tap Send" is locked.
    await stepIs(cfg, page, 'How should I nudge you?', '05-nudges');
    const nudge = await page.evaluate((phone) => {
      const segs = [...document.querySelectorAll('[aria-labelledby="ob-where"] button')];
      const skip = document.querySelector('[data-ob-quiet]');
      return {
        clipped: segs.filter((b) => b.scrollWidth > b.clientWidth + 1 || (phone && b.getBoundingClientRect().height < 44)).map((b) => b.textContent),
        inside: segs.every((b) => b.getBoundingClientRect().right <= b.parentElement.getBoundingClientRect().right - 2),
        skipBg: skip ? getComputedStyle(skip).backgroundColor : 'none',
      };
    }, cfg.width < 800);
    expect(cfg, nudge.clipped.length === 0 && nudge.inside, `Where should nudges go? segments don't fit: ${JSON.stringify(nudge)}`);
    expect(cfg, /rgba\(0, 0, 0, 0\)|transparent|none/.test(nudge.skipBg), `Skip is filled at rest on Nudges: ${nudge.skipBg}`);
    expect(cfg, m.skipped.includes('apps') && m.skipped_tiles.includes('google_calendar') && m.skipped_tiles.includes('notion') && !m.skipped_tiles.includes('gmail'), `Skip for now kept ${JSON.stringify({ skipped: m.skipped, tiles: m.skipped_tiles })}`);
    expect(cfg, await page.getByText('I prepare, you tap Send').isVisible(), 'no "I prepare, you tap Send"');
    await page.getByRole('button', { name: 'More nudges' }).click();
    await primary(page).click();
    await page.waitForTimeout(300);
    expect(cfg, m.settings.quiet_max === 4 && m.settings.quiet_from === '22:00', `nudges saved ${JSON.stringify(m.settings)}`);

    // 6 (Iris's) stand-in, then Today.
    await stepIs(cfg, page, 'Having a look', '06-found-standin');
    await primary(page).click();
    expect(cfg, await page.locator('[data-life-today]').waitFor({ timeout: 3000 }).then(() => true, () => false), 'Skip to Today did not go back to Today');
    expect(cfg, m.step === 'done', `ended at ${m.step}`);
    expect(cfg, (await page.locator('[data-ob-resume], [data-ob-start]').count()) === 0, 'start card or resume chip still shows after done');
  } finally {
    await ctx.close();
  }
}

/** Later on step 3: Today says "Finish setting up, 4 steps left"; Continue goes back to it; × hides it for good. */
async function resume(cfg) {
  const m = model({ step: 'people', started_at: '2026-12-14T13:00:00Z', later_at: '2026-12-14T13:05:00Z', reason: 'cloud_off' });
  const { ctx, page } = await open(cfg, m);
  try {
    const chip = page.locator('[data-ob-resume]');
    if (!expect(cfg, await chip.waitFor({ timeout: 6000 }).then(() => true, () => false), 'no resume chip after Later')) return;
    expect(cfg, /Finish setting up, 4 steps left/.test(await chip.textContent()), `resume chip says ${await chip.textContent()}`);
    expect(cfg, (await page.locator('[data-ob-start]').count()) === 0, 'the start card shows beside the resume chip');
    await look(cfg, page, '07-today-resume');
    await chip.getByRole('button', { name: 'Continue' }).click();
    await stepIs(cfg, page, 'Who matters most?', '07b-resume-people');
    await primary(page).click();
    // kwant Cloud without a key: only the no-account routes, and the line says why.
    await stepIs(cfg, page, 'Where does your life live?', '08-apps-cloud');
    expect(cfg, (await page.locator('[data-ob-tile="gmail"]').count()) === 0, 'cloud_off still lists Gmail quick connect');
    expect(cfg, await page.getByText('On kwant Cloud, Google connects by its private link for now.').isVisible(), 'no cloud line');
    // Finish later goes back to Today with the chip; × hides it, and it stays hidden after a reload.
    await page.getByRole('button', { name: 'Finish later' }).click();
    await chip.waitFor({ timeout: 3000 });
    await chip.getByRole('button', { name: 'Hide until I open Settings › Life' }).click();
    expect(cfg, (await chip.count()) === 0, 'the resume chip did not hide');
    await page.reload();
    await page.locator('[data-life-today]').waitFor();
    await page.waitForTimeout(500);
    expect(cfg, (await chip.count()) === 0, 'the hidden resume chip came back after a reload');
  } finally {
    await ctx.close();
  }
}

/** Saved Mon–Fri 09:00–18:00 pre-fills You; a change goes back as {from, to, days} and reads back after a reload. */
async function hours(cfg) {
  const m = model({ step: 'you', started_at: '2026-12-14T13:00:00Z', later_at: '2026-12-14T13:05:00Z', about: [{ key: 'name', value: 'Oleks' }, { key: 'work_hours', value: '09:00-18:00 mon,tue,wed,thu,fri', statement: 'Usually works 09:00–18:00 on Monday, Tuesday, Wednesday, Thursday and Friday.' }] });
  const { ctx, page } = await open(cfg, m);
  const toYou = async () => {
    const chip = page.locator('[data-ob-resume]');
    await chip.waitFor({ timeout: 6000 });
    await chip.getByRole('button', { name: 'Continue' }).click();
    await page.locator('[data-life-onboarding] h1', { hasText: 'Nice to meet you' }).waitFor({ timeout: 4000 });
  };
  try {
    await toYou();
    // The You step shows the 9–18 default until GET /api/life/about answers, so wait for the saved value, don't sample it.
    const row = page.locator('[data-ob-work]');
    expect(cfg, (await until(() => row.getAttribute('data-ob-work'), (v) => v === 'told')) === 'told', 'a saved 09:00-18:00 mon–fri does not show as told');
    await page.getByRole('button', { name: /Change work hours/ }).click();
    expect(cfg, (await page.getByText('Work hours, Monday to Friday').count()) === 1, 'saved days do not read as Monday to Friday');
    await page.locator('[data-ob-work="edit"] input[type=time]').first().fill('08:30');
    await page.getByRole('button', { name: 'Keep these hours' }).click();
    await primary(page).click();
    await page.locator('[data-life-onboarding] h1', { hasText: 'Who matters most?' }).waitFor({ timeout: 4000 });
    const put = m.calls.find((c) => c.p === '/api/life/about' && c.method === 'PUT' && c.body?.work_hours);
    expect(cfg, JSON.stringify(put?.body.work_hours) === JSON.stringify({ from: '08:30', to: '18:00', days: ['mon', 'tue', 'wed', 'thu', 'fri'] }), `work_hours sent ${JSON.stringify(put?.body)}`);
    expect(cfg, m.about.find((f) => f.key === 'work_hours')?.value === '08:30-18:00 mon,tue,wed,thu,fri', `server kept ${JSON.stringify(m.about)}`);
    // Back on Today and in again: the new hours read back from the server's string. About answers slowly this time and
    // home is typed before it does: the late answer fills the hours but keeps what was typed.
    m.step = 'you';
    m.aboutDelay = 1000;
    await page.goto(`${origin}/?theme=${cfg.theme}`);
    await toYou();
    const homeBox = page.getByLabel('Where’s home?');
    await homeBox.fill('Ljubljana');
    const readBack = async () => ({
      label: await page.getByRole('button', { name: /Change work hours/ }).getAttribute('aria-label'),
      state: await page.locator('[data-ob-work]').getAttribute('data-ob-work'),
    });
    const back = await until(readBack, (v) => /8:30/.test(v.label) && v.state === 'told');
    expect(cfg, /8:30/.test(back.label) && back.state === 'told', `after a reload work hours read ${back.label} (${back.state})`);
    expect(cfg, (await homeBox.inputValue()) === 'Ljubljana', `a late About answer replaced the typed home with "${await homeBox.inputValue()}"`);
  } finally {
    await ctx.close();
  }
}

const configs = [
  { name: 'phone-dark', width: 390, theme: 'dark' },
  { name: 'phone-light', width: 390, theme: 'light' },
  { name: 'desktop-dark', width: 1280, theme: 'dark' },
  { name: 'desktop-light', width: 1280, theme: 'light' },
  { name: 'phone-dark-reduced', width: 390, theme: 'dark', reduced: true },
];
const only = process.env.ONLY;
for (const cfg of configs) {
  if (only && !cfg.name.includes(only)) continue;
  try {
    await walk(cfg);
  } catch (e) {
    fail(cfg, `walk threw: ${e.message.split('\n')[0]}`);
  }
  try {
    await resume(cfg);
  } catch (e) {
    fail(cfg, `resume threw: ${e.message.split('\n')[0]}`);
  }
  try {
    await hours(cfg);
  } catch (e) {
    fail(cfg, `hours threw: ${e.message.split('\n')[0]}`);
  }
}
await browser.close();
server.close();
fs.rmSync(root, { recursive: true, force: true });
fs.writeFileSync(path.join(out, 'life-onboarding.json'), JSON.stringify({ problems }, null, 2));
if (problems.length) {
  console.error(`life-onboarding: ${problems.length} problem(s)\n${problems.map((p) => `  - ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`life-onboarding: ok (${configs.filter((c) => !only || c.name.includes(only)).length} looks, shots in ${out})`);
