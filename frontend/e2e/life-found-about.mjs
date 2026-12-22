// kwant Life G1k in a real Chromium, on fixtures: step 6 "What I found" (reading, found, partial, empty, error) and
// Settings › Life › About you (You, Your people, From your apps, Start over). Phone 390x844 and desktop 1280x800, dark
// and light, and reduced motion. Every /api call is answered here (G1a's onboarding route, G1h's first read, G1b's About,
// G1d's people, spec §8.3's composio_left), so no server or Rust build is needed. Fails on: a page error, sideways
// scrolling or a tap target under 44 px on the phone, a heading that doesn't take focus, a button with no name, moving
// art under reduced motion, a hex in a style, or any expectation below (forget sends nothing until Undo runs out,
// Cancel sends nothing, the line that names what stays at Composio).
// Usage (from frontend/): PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node e2e/life-found-about.mjs <out dir>
// Builds its own page from src/ with Vite: Today, and Settings › Life when Today asks for Settings (or ?view=settings).
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const front = path.resolve(here, '..');
const out = path.resolve(process.argv[2] || 'life-found-about-shots');
fs.mkdirSync(out, { recursive: true });

// ── Build the page ──────────────────────────────────────────────────────────────────────────────
const root = path.join(front, 'e2e', '.life-found-about');
const dist = path.join(root, 'dist');
fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(root, { recursive: true });
const styles = [...fs.readFileSync(path.join(front, 'src/main.tsx'), 'utf8').matchAll(/^import '\.\/(styles\/[^']+\.css)';$/gm)].map((m) => m[1]);
fs.writeFileSync(
  path.join(root, 'entry.tsx'),
  `${styles.map((s) => `import '../../src/${s}';`).join('\n')}
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { TodayPage } from '../../src/components/life/TodayPage';
import { LifeSettings } from '../../src/components/life/LifeSettings';
const phone = innerWidth < 800;
function App() {
  const [view, setView] = useState(new URLSearchParams(location.search).get('view') === 'settings' ? 'settings' : 'today');
  return view === 'settings' ? (
    <div data-settings-page className="h-[100dvh] overflow-y-auto bg-canvas p-4 text-ink sm:p-8"><LifeSettings spaceId="sp1" phone={phone} /></div>
  ) : (
    <div style={{ height: '100dvh' }}><TodayPage spaceId="sp1" phone={phone} onOpenSettings={() => setView('settings')} /></div>
  );
}
createRoot(document.getElementById('root')!).render(<App />);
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

// ── The fixture server (Pixel's life-onboarding.mjs pattern, plus G1h, G1b DELETE, G1d PATCH and §8.3) ──────────
const META_SENDS = 'Reads to learn · sends only when you tap Send · sign-in kept by Composio';
const META_ONLY = 'Reads only · stays in your kwant';
const TILES = [
  { id: 'google_calendar', group: 'calendar', kind: 'composio_calendar', name: 'Google Calendar', reads: 'Your events and invitations', sends: true, kept: 'composio', route: 'quick', meta: META_SENDS },
  { id: 'calendar_link', group: 'calendar', kind: 'ics', name: 'Calendar link', reads: 'Events from any calendar’s private link', sends: false, kept: 'kwant', route: 'link', meta: META_ONLY },
  { id: 'gmail', group: 'email', kind: 'composio_gmail', name: 'Gmail', reads: 'Only bookings, tickets and receipts', sends: true, kept: 'composio', route: 'quick', meta: META_SENDS },
  { id: 'contacts_file', group: 'people', kind: 'vcard', name: 'Contacts file', reads: 'Names and birthdays only', sends: false, kept: 'kwant', route: 'upload', meta: META_ONLY },
];
const STEPS = ['hello', 'you', 'people', 'apps', 'nudge', 'found', 'done'];
const card = (id, kind, title, summary, source) => ({
  moment_id: id, version: 1, kind, state: 'ready', title, summary, why: { source, quote: null, rule: kind }, lines: [], uncertain: [], changed: null,
  after_yes: { calendar: [], reminders: [], pockets: [], sends: [], spends: [] }, act_by: null,
});
const SOURCES = [
  { id: 'src_google_calendar', kind: 'composio_calendar', label: 'Google Calendar', status: 'ok', signals: 14, line: '' },
  { id: 'src_gmail', kind: 'composio_gmail', label: 'Gmail', status: 'ok', signals: 3, line: '' },
];
const MOMENTS = [
  card('m1', 'trip', 'Lisbon, May 3 to 7', 'Flight TP 1234 at 08:10, hotel near Alfama', 'from Gmail'),
  card('m2', 'birthday_theirs', 'Anna’s birthday, Dec 23', 'A wish and a gift idea, ready the day before', 'from your people'),
  card('m3', 'appointment', 'Dentist, Thursday 15:30', 'Leave at 15:05 by bus', 'from your calendar'),
];
const READS = {
  done: { state: 'done', sources: SOURCES, moments: MOMENTS, about: [], people: { count: 2, next_birthday: { name: 'Anna', date: '12-23' } }, line: null },
  partial: { state: 'partial', sources: [SOURCES[0], { ...SOURCES[1], status: 'timeout' }], moments: MOMENTS.slice(2), about: [], people: { count: 2, next_birthday: null }, line: null },
  empty: { state: 'empty', sources: [SOURCES[0]], moments: [], about: [], people: { count: 0, next_birthday: null }, line: null },
};
const ABOUT = [
  { key: 'name', value: 'Oleks', statement: 'Call me Oleks', source: 'you told me' },
  { key: 'home', value: 'Ljubljana', statement: 'Lives in Ljubljana', source: 'you told me' },
  { key: 'work_hours', value: '09:00-18:00 mon,tue,wed,thu,fri', statement: 'Usually works 09:00–18:00 on Monday to Friday', source: 'you told me' },
  { key: 'travel', value: 'TAP', statement: 'Flies TAP from Ljubljana', source: 'from Gmail' },
];
const PEOPLE = [
  { id: 'p1', name: 'Anna', relation: 'Partner', birthday: '12-23', origin: 'typed' },
  { id: 'p2', name: 'Ben', relation: 'Friend', birthday: '01-03', origin: 'typed' },
  { id: 'p3', name: 'Mira K', relation: null, birthday: '04-11', origin: 'contacts' },
  { id: 'p4', name: 'Tom', relation: null, birthday: '09-30', origin: 'contacts' },
];

function model(o = {}) {
  return {
    step: 'found',
    skipped: [],
    skipped_tiles: [],
    later_at: '2026-12-14T13:05:00Z',
    done_at: null,
    started_at: '2026-12-14T13:00:00Z',
    reason: null,
    connected: { google_calendar: 'src_google_calendar', gmail: 'src_gmail' },
    about: structuredClone(ABOUT),
    people: structuredClone(PEOPLE),
    settings: { on: true, quiet_max: 3, quiet_from: '22:00', quiet_to: '07:00', geo_on: true, prep_bot: null, kinds: {}, my_birthday: null, hosted: false, forward_address: null },
    read: 'done',
    readDelay: 0,
    reads: 0,
    aboutFail: false,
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
  life_on: true,
  can_quick_connect: { mode: m.reason ? 'none' : 'own', reason: m.reason },
  tiles: TILES.map((t) => ({
    ...t,
    state: m.connected[t.id] ? 'connected' : m.skipped_tiles.includes(t.id) ? 'skipped' : 'not_connected',
    ...(m.connected[t.id] ? { source_id: m.connected[t.id] } : {}),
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
    m.calls.push({ method, p, search: u.search, body });
    const json = (status, data) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(data ?? {}) });
    if (p === '/api/life/today') return json(200, TODAY_EMPTY);
    if (p === '/api/life/onboarding/first-read' && method === 'POST') {
      m.reads += 1;
      if (m.readDelay) await new Promise((r) => setTimeout(r, m.readDelay));
      if (m.read === 'error' && m.reads === 1) return json(500, { error: 'read failed' });
      return json(200, READS[m.read === 'error' ? 'done' : m.read]);
    }
    if (p === '/api/life/onboarding') {
      if (method === 'GET') return json(200, answer(m));
      const from = STEPS.indexOf(m.step);
      if (body.skip) m.step = STEPS[from + 1];
      else if (body.step) {
        m.step = body.step;
        if (body.step === 'done') m.done_at = '2026-12-14T13:40:00Z';
      }
      return json(200, answer(m));
    }
    if (p === '/api/life/about') {
      if (method === 'GET') return m.aboutFail ? json(500, { error: 'about failed' }) : json(200, { facts: m.about });
      for (const [k, v] of Object.entries(body)) if (k !== 'apply_everywhere') m.about = [...m.about.filter((f) => f.key !== k), ...(v === null ? [] : [{ key: k, value: v, statement: k === 'name' ? `Call me ${v}` : String(v), source: 'you told me' }])];
      return json(200, {});
    }
    const ab = /^\/api\/life\/about\/([^/]+)$/.exec(p);
    if (ab && method === 'DELETE') {
      m.about = m.about.filter((f) => f.key !== decodeURIComponent(ab[1]));
      return json(200, { facts: m.about });
    }
    if (p === '/api/life/people' && method === 'GET') return json(200, { people: m.people });
    const pp = /^\/api\/life\/people\/([^/]+)$/.exec(p);
    if (pp && method === 'PATCH') {
      const person = m.people.find((x) => x.id === pp[1]);
      if (!person) return json(404, { error: 'gone' });
      Object.assign(person, body);
      return json(200, person);
    }
    if (pp && method === 'DELETE') {
      m.people = m.people.filter((x) => x.id !== pp[1]);
      return route.fulfill({ status: 204 });
    }
    const src = /^\/api\/life\/sources\/([^/]+)$/.exec(p);
    if (src && method === 'DELETE') {
      let tk = null;
      for (const [k, v] of Object.entries(m.connected)) if (v === src[1]) (delete m.connected[k], (tk = k));
      // forget=true drops what that app told me (spec §8.3), as the server does.
      if (tk === 'gmail' && /forget=true/.test(u.search)) m.about = m.about.filter((f) => f.source !== 'from Gmail');
      return json(200, { composio_left: tk === 'gmail' ? ['gmail'] : tk === 'google_calendar' ? ['googlecalendar'] : [] });
    }
    if (p === '/api/spaces/sp1/life') {
      if (method === 'PUT') Object.assign(m.settings, body);
      return json(200, m.settings);
    }
    return json(404, { error: 'not in this fixture' });
  });
}

// ── Checks ──────────────────────────────────────────────────────────────────────────────────────
const pw = await import(process.env.PW_CORE || 'playwright-core');
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const fail = (cfg, msg) => problems.push(`${cfg.name}: ${msg}`);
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
const seen = (loc, ms = 4000) => loc.waitFor({ timeout: ms }).then(() => true, () => false);
const gone = (loc, ms = 4000) => loc.waitFor({ state: 'detached', timeout: ms }).then(() => true, () => false);

async function open(cfg, m, view = '') {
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
  });
  const page = await ctx.newPage();
  // A missing control fails in seconds, not Playwright's 30 s, so a red run ends quickly.
  page.setDefaultTimeout(8000);
  page.log = [];
  page.on('pageerror', (e) => page.log.push(`pageerror: ${e.message}`));
  await serve(page, m);
  await page.goto(`${origin}/?theme=${cfg.theme}${view ? `&view=${view}` : ''}`);
  return { ctx, page };
}

const AREAS = '[data-life-onboarding], [data-about-you], [data-life-tabs], [data-undo-toast]';
async function look(cfg, page, name, { full = false } = {}) {
  await page.mouse.move(1, 1);
  await page.waitForTimeout(cfg.reduced ? 50 : 700);
  const f = await page.evaluate(
    ({ phone, areas }) => {
      const vis = (e) => {
        const r = e.getBoundingClientRect();
        const s = getComputedStyle(e);
        return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && !e.closest('[aria-hidden="true"]');
      };
      const name = (e) => (e.getAttribute('aria-label') || [...(e.labels || [])].map((l) => l.textContent).join(' ') || e.textContent || '').trim();
      const inside = areas.split(', ');
      const controls = [...document.querySelectorAll(inside.flatMap((a) => [`${a} button`, `${a} input:not([type=checkbox])`, `${a} select`]).join(', '))].filter(vis);
      return {
        sideways: document.documentElement.scrollWidth > innerWidth + 1 || [...document.querySelectorAll('[data-settings-page]')].some((e) => e.scrollWidth > e.clientWidth + 1),
        small: phone ? controls.map((e) => [name(e).slice(0, 30), Math.round(e.getBoundingClientRect().height)]).filter(([, h]) => h < 44) : [],
        unnamed: controls.filter((e) => !name(e)).map((e) => e.outerHTML.slice(0, 80)),
        focus: document.activeElement?.tagName === 'H1' ? document.activeElement.textContent.trim() : `${document.activeElement?.tagName} ${(document.activeElement?.textContent || '').trim().slice(0, 30)}`,
        moving: [...document.querySelectorAll('.kw-ob-buddy, .kw-ob-buddy *, .kw-ob-scan *, .kw-ob-spin')].flatMap((e) => e.getAnimations().filter((a) => a.playState === 'running').map(() => e.className.toString().slice(0, 40))),
        hex: [...document.querySelectorAll(inside.map((a) => `${a} [style]`).join(', '))].map((e) => e.getAttribute('style')).filter((s) => /#[0-9a-f]{3,8}\b/i.test(s) && !/--kw-bd-|--kw-avatar-cut/.test(s)),
      };
    },
    { phone: cfg.width < 800, areas: AREAS },
  );
  if (f.sideways) fail(cfg, `${name}: scrolls sideways`);
  if (f.small.length) fail(cfg, `${name}: small targets ${JSON.stringify(f.small)}`);
  if (f.unnamed.length) fail(cfg, `${name}: buttons with no name ${JSON.stringify(f.unnamed)}`);
  if (cfg.reduced && f.moving.length) fail(cfg, `${name}: moving under reduced motion ${JSON.stringify(f.moving.slice(0, 4))}`);
  if (f.hex.length) fail(cfg, `${name}: hard-coded hex ${JSON.stringify(f.hex)}`);
  for (const l of page.log.splice(0)) fail(cfg, `${name}: ${l}`);
  await page.screenshot({ path: path.join(out, `${name}-${cfg.name}.png`), fullPage: full });
  return f;
}

const primary = (page) => page.locator('[data-ob-primary]');
async function headingIs(cfg, page, title, name) {
  const h = page.locator('[data-life-onboarding] h1', { hasText: title });
  if (!expect(cfg, await seen(h, 6000), `${name}: no heading "${title}"`)) return null;
  await page.waitForTimeout(80);
  const f = await look(cfg, page, name);
  expect(cfg, f.focus === title, `${name}: focus is on "${f.focus}", not the heading "${title}"`);
  return f;
}
/** From Today's resume chip into step 6. */
async function toStep6(cfg, page) {
  const chip = page.locator('[data-ob-resume]');
  if (!expect(cfg, await seen(chip, 6000), 'no resume chip on Today')) return false;
  await chip.getByRole('button', { name: 'Continue' }).click();
  return true;
}
const sent = (m, method, re) => m.calls.filter((c) => c.method === method && re.test(c.p));

/** Reading, then found: the chips, the done ring, forget + Undo, Cancel, and "See all in About you". */
async function found(cfg) {
  const m = model({ readDelay: 1500 });
  const { ctx, page } = await open(cfg, m);
  try {
    if (!(await toStep6(cfg, page))) return;
    await headingIs(cfg, page, 'Having a look', '06-reading');
    expect(cfg, (await page.locator('[data-found="reading"] [data-reading]').count()) === 3, 'reading shows no row per connected app and your people');
    expect(cfg, (await primary(page).textContent()).includes('Skip to Today'), `reading primary says ${await primary(page).textContent()}`);
    // Mira's design-check: one spinner for the read (on the hint line), and skipping is a quiet button.
    const spins = await page.locator('[data-found="reading"] .kw-ob-spin').count();
    expect(cfg, spins === 1 && (await page.locator('[data-reading-hint] .kw-ob-spin').count()) === 1, `reading shows ${spins} spinners, not one on the hint line`);
    expect(cfg, !/kw-button-primary/.test((await primary(page).getAttribute('class')) ?? ''), 'Skip to Today is a filled primary button');
    await headingIs(cfg, page, 'Here’s what I found', '06-found');
    expect(cfg, (await primary(page).textContent()).includes('Open Today'), `found primary says ${await primary(page).textContent()}`);
    expect(cfg, (await page.locator('.kw-ob-buddy.ring-done').count()) === 1, 'the host has no done ring after a real find');
    const chips = await page.locator('li[data-moment] [data-source-chip]').allTextContents();
    expect(cfg, chips.length === 3 && /From Gmail/.test(chips[0]) && /From your calendar/.test(chips[2]), `moment chips ${JSON.stringify(chips)}`);
    expect(cfg, await page.getByText('3 things coming up. I’ll start getting them ready.').isVisible(), 'no "3 things coming up" line');
    // Forget + Undo: the row goes at once, comes back on Undo, and nothing was sent.
    await page.locator('[data-know]').scrollIntoViewIfNeeded();
    await page.getByRole('button', { name: 'Forget: Flies TAP from Ljubljana' }).click();
    expect(cfg, await seen(page.locator('[data-undo-toast]'), 2000), 'no Undo toast after forget');
    expect(cfg, (await page.locator('[data-about-list="found"] [data-about-row="travel"]').count()) === 0, 'the forgotten row is still on screen');
    // The toast sits above the step footer, so Open Today stays visible and clickable.
    const toastBox = await page.locator('[data-undo-toast]').boundingBox();
    const primaryBox = await primary(page).boundingBox();
    expect(cfg, toastBox && primaryBox && toastBox.y + toastBox.height <= primaryBox.y, `the Undo toast covers Open Today (${JSON.stringify({ toastBox, primaryBox })})`);
    await look(cfg, page, '06b-found-undo');
    await page.locator('[data-undo]').click();
    expect(cfg, (await page.locator('[data-about-list="found"] [data-about-row="travel"]').count()) === 1, 'Undo did not put the row back');
    // Change, then Cancel: nothing sent, focus back on the pencil.
    const pencil = page.getByRole('button', { name: 'Change: Call me Oleks' });
    await pencil.click();
    expect(cfg, await seen(page.locator('[data-about-editor="name"]'), 2000), 'Change opened no editor');
    await look(cfg, page, '06c-found-change');
    await page.keyboard.press('Escape');
    expect(cfg, (await page.locator('[data-about-editor]').count()) === 0, 'Escape did not close the editor');
    expect(cfg, await pencil.evaluate((e) => e === document.activeElement), 'focus did not go back to the pencil after Cancel');
    expect(cfg, sent(m, 'DELETE', /^\/api\/life\/about\//).length === 0 && sent(m, 'PUT', /^\/api\/life\/about$/).length === 0, `forget+Undo or Cancel sent ${JSON.stringify(m.calls.filter((c) => c.method !== 'GET').map((c) => c.method + ' ' + c.p))}`);
    // See all in About you: the flow ends and Settings › Life opens on About you.
    await page.locator('[data-see-all]').click();
    const tab = page.locator('[data-life-tab="about"]');
    expect(cfg, await seen(tab, 6000), 'See all did not open Settings › Life');
    expect(cfg, (await tab.getAttribute('aria-selected')) === 'true', 'Settings did not open on About you');
    expect(cfg, m.step === 'done', `See all left the flow at ${m.step}`);
    expect(cfg, await seen(page.locator('[data-about-row="travel"]'), 4000), 'About you shows no rows');
    await look(cfg, page, '10-about-you', { full: true });
  } finally {
    await ctx.close();
  }
}

/** Partial: one calm warn line for Gmail; Open Today leaves. */
async function partial(cfg) {
  const m = model({ read: 'partial' });
  const { ctx, page } = await open(cfg, m);
  try {
    if (!(await toStep6(cfg, page))) return;
    await headingIs(cfg, page, 'Here’s what I found', '06-partial');
    const w = page.locator('[data-partial="src_gmail"]');
    expect(cfg, (await w.count()) === 1 && (await w.getAttribute('role')) === 'status', 'no calm warn line for Gmail');
    expect(cfg, /Gmail didn’t answer yet/.test(await w.textContent()), `warn says ${await w.textContent()}`);
    expect(cfg, await page.getByText('1 thing coming up. I’ll start getting it ready.').isVisible(), 'no "1 thing coming up" line');
    await primary(page).click();
    expect(cfg, await seen(page.locator('[data-life-today]'), 4000), 'Open Today did not go back to Today');
    expect(cfg, m.step === 'done', `ended at ${m.step}`);
  } finally {
    await ctx.close();
  }
}

/** Empty: calm host, no ring, the try chips; a chip puts its words in Today's box. */
async function empty(cfg) {
  const m = model({ read: 'empty', about: [] });
  const { ctx, page } = await open(cfg, m);
  try {
    if (!(await toStep6(cfg, page))) return;
    await headingIs(cfg, page, 'Nothing coming up yet', '06-empty');
    expect(cfg, (await page.locator('.ring-done').count()) === 0, 'the empty state has the done ring');
    expect(cfg, (await page.locator('[data-know-empty]').count()) === 1, 'no "Nothing yet" line for an empty About');
    await page.getByRole('button', { name: 'I fly to Lisbon May 3' }).click();
    const box = page.getByPlaceholder('Tell kwant what’s coming');
    expect(cfg, await seen(box, 4000), 'the try chip did not go back to Today');
    expect(cfg, (await until(() => box.inputValue(), (v) => v === 'I fly to Lisbon May 3')) === 'I fly to Lisbon May 3', `Today's box says "${await box.inputValue()}"`);
    expect(cfg, m.step === 'done', `ended at ${m.step}`);
  } finally {
    await ctx.close();
  }
}

/** Error: the red block keeps the reading heading; Look again asks once more and shows what came. */
async function error(cfg) {
  const m = model({ read: 'error' });
  const { ctx, page } = await open(cfg, m);
  try {
    if (!(await toStep6(cfg, page))) return;
    const bad = page.locator('[data-problem="first-read"]');
    if (!expect(cfg, await seen(bad, 6000), 'no error block after a failed first read')) return;
    await headingIs(cfg, page, 'Having a look', '06-error');
    expect(cfg, (await bad.getAttribute('role')) === 'alert', 'the error block is not role=alert');
    expect(cfg, (await primary(page).textContent()).includes('Open Today'), 'error primary is not Open Today');
    await bad.getByRole('button', { name: 'Look again' }).click();
    expect(cfg, await seen(page.locator('[data-life-onboarding] h1', { hasText: 'Here’s what I found' }), 4000), 'Look again did not show what came');
    expect(cfg, m.reads === 2, `first read asked ${m.reads} times`);
  } finally {
    await ctx.close();
  }
}

/** Settings › Life › About you: tabs by keyboard, a person's email, forget a person after 6 s, the contacts file,
 *  disconnect with composio_left, and Forget all. */
async function about(cfg) {
  const m = model({ step: 'done', done_at: '2026-12-14T13:40:00Z' });
  const { ctx, page } = await open(cfg, m, 'settings');
  try {
    const over = page.locator('[data-life-tab="overview"]');
    if (!expect(cfg, await seen(over, 6000), 'Settings › Life has no tabs')) return;
    await over.focus();
    await page.keyboard.press('ArrowRight');
    const tab = page.locator('[data-life-tab="about"]');
    expect(cfg, (await tab.getAttribute('aria-selected')) === 'true' && (await tab.evaluate((e) => e === document.activeElement)), 'ArrowRight did not select and focus About you');
    expect(cfg, await seen(page.locator('[data-about-group="you"] [data-about-row="name"]'), 4000), 'About you has no You rows');
    const groups = await page.locator('[data-about-group]').evaluateAll((els) => els.map((e) => e.getAttribute('data-about-group')));
    expect(cfg, JSON.stringify(groups) === JSON.stringify(['you', 'people', 'apps', 'start-over']), `groups ${JSON.stringify(groups)}`);
    // Mira's design-check: no second host under the Life header; what Gmail told me sits in From your apps.
    expect(cfg, (await page.locator('[data-about-you] .kw-ob-buddy').count()) === 0, 'About you draws a second host');
    expect(cfg, (await page.locator('[data-about-group="you"] [data-about-row="travel"]').count()) === 0, 'a fact from Gmail is listed under You');
    expect(cfg, (await page.locator('[data-about-group="apps"] [data-about-list="settings-apps"] [data-about-row="travel"]').count()) === 1, 'a fact from Gmail is not in From your apps');
    await look(cfg, page, '10a-about-you-top');

    // A person's email: PATCH with just what changed.
    await page.getByRole('button', { name: 'Change Anna' }).click();
    const ed = page.locator('[data-person-editor="p1"]');
    expect(cfg, await seen(ed, 2000), 'Change Anna opened no editor');
    await ed.getByLabel(/Email/).fill('anna@example.com');
    await look(cfg, page, '10b-about-you-person');
    await ed.locator('[data-edit-save]').click();
    expect(cfg, await seen(page.getByText('anna@example.com'), 3000), 'the saved email does not show on Anna’s row');
    const patch = sent(m, 'PATCH', /^\/api\/life\/people\/p1$/)[0];
    expect(cfg, patch && JSON.stringify(patch.body) === JSON.stringify({ email: 'anna@example.com' }), `PATCH sent ${JSON.stringify(patch?.body)}`);

    // The contacts file is one row; Show lists them.
    const contacts = page.locator('[data-about-contacts] button').first();
    expect(cfg, /2 birthdays.*From your contacts file/.test(await page.locator('[data-about-contacts]').textContent()), `contacts row says ${await page.locator('[data-about-contacts]').textContent()}`);
    await contacts.click();
    expect(cfg, (await contacts.getAttribute('aria-expanded')) === 'true', 'Show did not expand the contacts file');
    expect(cfg, await seen(page.getByRole('button', { name: 'Forget Mira K' }), 2000), 'the contacts file rows do not show');
    const fileChips = await page.locator('[data-about-contacts] [data-source-chip]').count();
    expect(cfg, fileChips === 1, `the contacts file names its source ${fileChips} times, not once`);
    const tall = await page.locator('[data-source-chip]').evaluateAll((els) => els.filter((e) => e.getBoundingClientRect().height > 32).length);
    expect(cfg, tall === 0, `${tall} source chips wrap onto two lines`);

    // Forget a person: nothing sent before 6 s, the DELETE after.
    await page.getByRole('button', { name: 'Forget Ben' }).click();
    expect(cfg, await seen(page.locator('[data-undo-toast]'), 2000), 'no Undo toast after forgetting Ben');
    await page.waitForTimeout(2000);
    expect(cfg, sent(m, 'DELETE', /^\/api\/life\/people\//).length === 0, 'forgetting Ben was sent before Undo ran out');
    await page.waitForTimeout(4600);
    expect(cfg, sent(m, 'DELETE', /^\/api\/life\/people\/p2$/).length === 1, 'forgetting Ben was not sent after 6 s');
    expect(cfg, (await page.locator('[data-undo-toast]').count()) === 0, 'the toast stayed after 6 s');

    // Disconnect Gmail and forget: the line names what stays at Composio.
    await page.getByRole('button', { name: 'Disconnect Gmail and forget what I learned' }).click();
    const panel = page.locator('[data-disconnect="gmail"]');
    expect(cfg, await seen(panel, 2000), 'no disconnect panel');
    await look(cfg, page, '10c-about-you-disconnect');
    await panel.locator('[data-disconnect-go]').click();
    const left = page.locator('[data-composio-left]');
    expect(cfg, await seen(left, 3000), 'no composio.dev line after disconnecting Gmail');
    expect(cfg, /Remove kwant Life’s Gmail at composio\.dev too/.test(await left.textContent()), `composio line says ${await left.textContent()}`);
    expect(cfg, sent(m, 'DELETE', /^\/api\/life\/sources\/src_gmail$/).some((c) => /forget=true/.test(c.search)), 'disconnect did not ask to forget');
    expect(cfg, await gone(page.locator('[data-about-row="travel"]'), 3000), 'what Gmail told me stays after Disconnect and forget');
    await look(cfg, page, '10d-about-you-composio');

    // Forget all: confirm first, then everything on this page goes.
    await page.locator('[data-forget-all]').click();
    expect(cfg, await seen(page.locator('[data-forget-all-confirm]'), 2000), 'Forget all did not ask first');
    await look(cfg, page, '10e-about-you-forget-all');
    await page.locator('[data-forget-all-go]').click();
    expect(cfg, await seen(page.locator('[data-forget-all-note]'), 4000), 'no note after Forget all');
    expect(cfg, m.about.length === 0 && m.people.length === 0, `left after Forget all: ${JSON.stringify({ about: m.about, people: m.people })}`);
    expect(cfg, await seen(page.locator('[data-about-group="you"] [data-about-empty]'), 3000), 'You does not say nothing yet after Forget all');
    expect(cfg, (await page.locator('[data-forget-all]').count()) === 0, 'Forget all is still offered on a clear page');
    await look(cfg, page, '10f-about-you-cleared');
  } finally {
    await ctx.close();
  }
}

/** About you when About doesn't load: the red block with Try again, which loads it. */
async function aboutError(cfg) {
  const m = model({ step: 'done', aboutFail: true });
  const { ctx, page } = await open(cfg, m, 'settings');
  try {
    const tab = page.locator('[data-life-tab="about"]');
    if (!expect(cfg, await seen(tab, 6000), 'Settings › Life has no About you tab')) return;
    await tab.click();
    const bad = page.locator('[data-about-group="you"] [role="alert"]');
    expect(cfg, await seen(bad, 4000), 'no error when About fails');
    await look(cfg, page, '10g-about-you-error');
    m.aboutFail = false;
    await bad.getByRole('button', { name: 'Try again' }).click();
    expect(cfg, await seen(page.locator('[data-about-group="you"] [data-about-row="name"]'), 4000), 'Try again did not load About');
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
  for (const [name, fn] of Object.entries({ found, partial, empty, error, about, aboutError })) {
    try {
      await fn(cfg);
    } catch (e) {
      fail(cfg, `${name} threw: ${e.message.split('\n')[0]}`);
    }
  }
}
await browser.close();
server.close();
fs.rmSync(root, { recursive: true, force: true });
fs.writeFileSync(path.join(out, 'life-found-about.json'), JSON.stringify({ problems }, null, 2));
if (problems.length) {
  console.error(`life-found-about: ${problems.length} problem(s)\n${problems.map((p) => `  - ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`life-found-about: ok (${configs.filter((c) => !only || c.name.includes(only)).length} looks, shots in ${out})`);
