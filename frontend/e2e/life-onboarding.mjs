// kwant Life "Get to know you" (G1j) in a real Chromium, on fixtures: Today's start card, steps 1–5, every app tile
// state the screens can reach, the key sheet, the resume chip. Phone 390x844 and desktop 1280x800, dark and light, and
// reduced motion. Every /api call is answered here (a small model of G1a's onboarding route and the spec's G1b–G1f
// shapes), so no server or Rust build is needed. Fails on: a page error, sideways scrolling or a tap target under
// 44 px on the phone, a step whose heading doesn't take focus, a button with no name, moving art under reduced motion,
// text or a button cut off at 200% text on the phone, or any expectation below.
// ONLY=<part of a look's name> runs those looks; PART=<scenario> runs only that one (walk, botsBox, …); AT_ONCE=3 runs that many side by side (one by one when unset).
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
// Its own folder per run, so two runs on one machine don't wipe each other's page.
const root = path.join(front, 'e2e', `.life-onboarding-${process.pid}`);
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
// Optional, so this same check still builds, and fails on what is missing, where the step on its own doesn't exist.
const { StepAgain = () => null } = Object.values(import.meta.glob('../../src/components/life/onboarding/StepAgain.tsx', { eager: true }))[0] ?? {};
const phone = innerWidth < 800;
const again = new URLSearchParams(location.search).get('again') as 'people' | 'apps' | null;
createRoot(document.getElementById('root')!).render(
  <div style={{ height: '100dvh' }}>
    {again ? <StepAgain spaceId="sp1" phone={phone} step={again} onClose={() => { document.title = 'closed'; }} /> : <TodayPage spaceId="sp1" phone={phone} />}
  </div>,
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
    /** "My bots may use it too" by source id, and how the next change is answered: need, ok, signin, fail. */
    bots: {},
    botsMode: 'need',
    botsSignedIn: false,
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
  can_quick_connect: { mode: m.reason ? 'none' : (m.mode ?? 'vault'), reason: m.reason },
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
        if (m.aboutDown) return json(500, { error: 'internal' });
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
    if (p === '/api/life/people/import') {
      const cards = String(body).split('BEGIN:VCARD').slice(1);
      const found = cards.map((c) => ({ name: /FN:(.*)/.exec(c)?.[1].trim(), birthday: /BDAY:\d{4}-?(\d\d)-?(\d\d)/.exec(c)?.slice(1, 3).join('-') })).filter((c) => c.birthday);
      // As people_routes.rs: `skipped` is every card that wasn't added, `over_cap` only those the full list (200) left out.
      const added = found.slice(0, Math.max(0, 200 - m.people.length));
      for (const c of added) m.people.push({ id: `v${m.people.length + 1}`, relation: null, ...c });
      return json(200, { imported: added.length, skipped: cards.length - added.length, over_cap: found.length - added.length, people: m.people.length });
    }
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
      // As G1c: the code sits in `error` and `code`, the sentence in `message`.
      const no = (status, code) => json(status, { error: code, code, message: `server says ${code}` });
      if (!String(body.key).startsWith('ak_')) return no(422, 'needs_project_key');
      if (body.key.includes('bots')) return no(422, 'same_as_bots');
      if (body.key.includes('refused')) return no(409, 'key_refused');
      if (body.key.includes('down')) return no(409, 'unreachable');
      m.reason = null;
      m.keyRevoked = false;
      return json(200, {});
    }
    const tk = /^\/api\/life\/composio\/([a-z]+)\/(link|status|pages)$/.exec(p);
    // As life_composio.rs: a saved key Composio no longer takes.
    if (tk && tk[2] === 'link' && m.keyRevoked) return json(409, { error: 'key_refused', code: 'key_refused', message: m.mode === 'env' ? 'kwant Cloud\'s Composio project isn\'t answering right now; try again later.' : 'Composio didn\'t accept Life\'s key. Paste a new one on the Life key sheet.' });
    if (tk && tk[2] === 'link' && m.composioDown) return json(502, { error: 'unreachable', code: 'unreachable', message: 'Composio couldn\'t be reached; try again in a minute.' });
    if (tk && tk[2] === 'link') return json(200, { url: `${origin}/fake-composio-sign-in?app=${tk[1]}` });
    if (tk && tk[2] === 'status') return json(200, { connected: ++m.statusCalls >= 2 });
    if (tk && tk[2] === 'pages') return json(200, { pages: [{ id: 'n1', title: 'Trips' }, { id: 'n2', title: 'Wishlist' }, { id: 'n3', title: 'Family' }] });
    if (p === '/api/life/sources' && method === 'GET') {
      if (m.sourcesDown) return json(500, { error: 'internal' });
      return json(200, { sources: Object.entries(m.connected).map(([tile, id]) => ({ id, ...(TILES.find((t) => t.id === tile).kept === 'composio' ? { bots: { offered: true, on: !!m.bots[id] } } : {}) })) });
    }
    if (p === '/api/life/sources' && method === 'POST') {
      const tile = body.kind === 'ics' ? (body.label === 'Todoist' ? 'todoist' : 'calendar_link') : TILES.find((t) => t.kind === body.kind)?.id;
      if (body.kind === 'ics' && !/^https:\/\//.test(body.url)) return json(422, { error: 'That link didn’t open.' });
      const id = `src_${tile}`;
      m.connected[tile] = id;
      return json(200, { id });
    }
    const src = /^\/api\/life\/sources\/([^/]+)(\/bots)?$/.exec(p);
    if (src && src[2]) {
      // As #2574: `on: true` is the only yes; `waiting` carries the bots' own sign-in; a refusal says what is saved now.
      const id = src[1];
      const no = (status, code) => json(status, { state: 'failed', on: !!m.bots[id], code, error: code, message: `server says ${code}` });
      if (m.botsDelay) await new Promise((r) => setTimeout(r, m.botsDelay));
      if (m.botsMode === 'fail') return no(502, 'try_again');
      if (!body.on) {
        m.bots[id] = false;
        return json(200, { state: 'off', on: false, url: null, message: null });
      }
      if (m.botsMode === 'need') return no(409, 'bots_need_composio');
      if (m.botsMode === 'signin' && !m.botsSignedIn) return json(200, { state: 'waiting', on: false, url: body.done ? null : 'https://composio.test/fake-composio-sign-in?for=bots', message: 'Finish signing in to Gmail for your bots. It’s off until then.' });
      m.bots[id] = true;
      return json(200, { state: 'on', on: true, url: null, message: null });
    }
    if (src && method === 'DELETE') {
      for (const [k, v] of Object.entries(m.connected)) if (v === src[1]) delete m.connected[k];
      return route.fulfill({ status: 204 });
    }
    if (src && method === 'PATCH') return json(200, {});
    if (p === '/api/spaces/sp1/life') {
      if (m.settingsDown && method === 'GET') return json(500, { error: 'internal' });
      if (method === 'PUT') Object.assign(m.settings, body);
      return json(200, m.settings);
    }
    return json(404, { error: 'not in this fixture' });
  });
  await page.context().route('**/fake-composio-sign-in**', (r) => r.fulfill({ status: 200, contentType: 'text/html', body: '<title>Composio</title><p>Signed in</p>' }));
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

/** Closes a sign-in tab once its page has loaded: closing it mid-load can leave Chromium unable to close the context. */
const shut = async (tab) => {
  await tab?.waitForLoadState('load', { timeout: 4000 }).catch(() => {});
  await tab?.close();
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
  // Large text: every size in the app is in rem, so the root size is what a phone's text setting changes.
  // This browser's permission to ping: `notify` in sessionStorage (default when unset). A question stays open until answer().
  await page.addInitScript(() => {
    let now = sessionStorage.getItem('e2e.notify') || 'default';
    if (now === 'unsupported') return void delete window.Notification;
    window.Notification = class {
      static get permission() {
        return now;
      }
      static requestPermission() {
        return new Promise((done) => {
          window.e2eAnswer = (p) => {
            now = p;
            done(p);
          };
        });
      }
    };
  });
  if (cfg.big) await page.addInitScript(() => document.addEventListener('DOMContentLoaded', () => { document.documentElement.style.fontSize = '200%'; }));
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
    // Cut off: words wider than their own box, or anything past the edge of the screen. "truncate" is meant to end in ….
    const cut = [...document.querySelectorAll(':is([data-life-onboarding], [data-life-sheet], [data-ob-start], [data-ob-resume]) :is(button, h1, h2, h3, p, li, label, b, small, article, input)')]
      .filter((e) => vis(e) && !e.closest('.sr-only, .truncate'))
      .filter((e) => {
        const r = e.getBoundingClientRect();
        return r.right > innerWidth + 1 || r.left < -1 || (e.tagName !== 'INPUT' && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline');
      });
    const panes = [...document.querySelectorAll('[data-life-onboarding] main, [data-life-sheet] .overflow-y-auto')];
    // The phone's top row: "n of 6" must not run under Skip.
    const row = [...document.querySelectorAll('[data-life-onboarding] > header > *, [data-life-onboarding] > header > div > span')].filter((e) => e.children.length === 0 || e.tagName === 'BUTTON').map((e) => e.getBoundingClientRect()).sort((a, b) => a.left - b.left);
    return {
      cut: phone ? cut.map((e) => `${e.tagName.toLowerCase()} "${(e.textContent || '').trim().slice(0, 40)}"`) : [],
      pane: panes.some((p) => p.scrollWidth > p.clientWidth + 1),
      header: row.some((r, i) => i > 0 && r.left < row[i - 1].right - 1),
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
  if (f.pane) fail(cfg, `${name}: the step or its sheet scrolls sideways`);
  if (f.header) fail(cfg, `${name}: the top row overlaps`);
  if (f.cut.length) fail(cfg, `${name}: cut off ${JSON.stringify(f.cut.slice(0, 4))}`);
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
    expect(cfg, await page.getByText('Or tell me one thing that’s coming up.').isVisible(), 'no line to the text box under the start card');
    expect(cfg, (await page.getByRole('button', { name: /^(I fly|We fly|Dentist|Dinner|Rent|My )/ }).count()) === 0, 'the examples show under the start card as well');
    await look(cfg, page, '00-today-start');
    await start.getByRole('button', { name: 'Start' }).click();

    // 1 Hello
    await stepIs(cfg, page, 'Hi, I’m kwant', '01-hello');
    expect(cfg, (await primary(page).textContent()).includes('Let’s go'), 'Hello primary is not "Let’s go"');
    expect(cfg, await page.getByText('I’ll learn a little about you, then start getting things ready before you need them.', { exact: true }).isVisible(), 'Hello does not say Mira’s line');
    expect(cfg, (await page.locator('[data-life-onboarding]').getByText(/two minutes|about 2 minutes/i).count()) === 0, 'the flow says how long it takes a second time');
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
    expect(cfg, (await page.getByText(/Quick connect needs a free Composio key first/).count()) === 1, 'the key line is not said exactly once above the tiles');
    expect(cfg, (await page.getByText(/when you tap Send|until you tap Send/i).count()) === 1, '"until you tap Send" is not said exactly once on Apps');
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
    expect(cfg, (await sheet.locator('a[href*="composio"], [data-key-link]').count()) === 1, 'the key sheet does not link to the key page exactly once');
    expect(cfg, (await sheet.getByText('Kept in your kwant’s vault. Your app sign-ins stay on Composio.').count()) === 1, 'the key sheet does not say the vault line exactly once');
    const keyBox = sheet.getByLabel('Your Composio API key');
    let popup;
    for (const [key, shot, says] of [
      ['sk_a_typo', '04c2-apps-key-typo', 'That doesn’t look like a Composio key. It starts with ak_. Copy it again from Settings, then API keys.'],
      ['ak_refused', '04c3-apps-key-refused', 'Composio didn’t accept that key. Copy it again from Settings, then API keys.'],
      ['ak_down', null, 'I couldn’t reach Composio to check the key.'],
      ['ak_bots_project', null, 'That key is your bots’ project. Life uses its own Composio project, so your bots can’t reach these apps.'],
    ]) {
      await keyBox.fill(key);
      popup = page.waitForEvent('popup', { timeout: 3000 }).catch(() => null);
      await sheet.getByRole('button', { name: 'Save key and connect Gmail' }).click();
      await shut(await popup);
      // The refusal comes after the key check answers; the popup opens before it, so wait for the line (CI is slower).
      expect(cfg, await sheet.getByText(says).waitFor({ timeout: 8000 }).then(() => true, () => false), `the key ${key} is not answered with "${says}"`);
      if (shot) await look(cfg, page, shot);
    }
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
      await shut(tab);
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

    // 5 Nudges: this browser wasn't asked yet, so nothing is picked and no rows show; Telegram brings them.
    await stepIs(cfg, page, 'How should I nudge you?', '05-nudges');
    expect(cfg, (await picked(page)) === '', `nudges opens on "${await picked(page)}", not on nothing`);
    expect(cfg, (await until(() => told(page), (v) => v === `${A.default} ${stays(3)}`)) === `${A.default} ${stays(3)}`, `nothing picked says "${await told(page)}"`);
    for (const t of ['Nudges a day', '“Leave now” always comes through', 'Quiet hours']) expect(cfg, (await page.getByText(t, { exact: true }).count()) === 0, `nothing picked still shows "${t}"`);
    await page.getByRole('button', { name: 'Telegram' }).click();
    for (const t of ['Nudges a day', '“Leave now” always comes through', 'Quiet hours']) expect(cfg, await page.getByText(t, { exact: true }).isVisible(), `Telegram does not show "${t}"`);
    expect(cfg, await page.evaluate(() => document.querySelector('#ob-where').compareDocumentPosition(document.querySelector('[aria-label="Nudges a day"]')) === Node.DOCUMENT_POSITION_FOLLOWING), '"Where should nudges go?" is not first');
    await look(cfg, page, '05b-nudges-telegram');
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
    expect(cfg, (await page.getByText(/tap Send/).count()) === 0, 'Nudges says "tap Send" again');
    await page.getByRole('button', { name: 'More nudges' }).click();
    await primary(page).click();
    await page.waitForTimeout(300);
    expect(cfg, m.settings.quiet_max === 4 && m.settings.quiet_from === '22:00', `nudges saved ${JSON.stringify(m.settings)}`);

    // 6 (Iris's) stand-in, then Today.
    await stepIs(cfg, page, 'Having a look', '06-found-standin');
    await primary(page).click();
    expect(cfg, await page.locator('[data-life-today]').waitFor({ timeout: 3000 }).then(() => true, () => false), 'Skip to Today did not go back to Today');
    expect(cfg, m.step === 'done', `ended at ${m.step}`);
    const at = await until(() => page.evaluate(() => `${document.activeElement?.tagName} ${document.activeElement?.textContent}`), (v) => v === 'H1 Today');
    expect(cfg, at === 'H1 Today', `after the flow focus is on "${at}", not the Today heading`);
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

/** Opens the flow at the model's step through the resume chip. */
async function goOn(page, title) {
  const chip = page.locator('[data-ob-resume]');
  await chip.waitFor({ timeout: 8000 });
  await chip.getByRole('button', { name: 'Continue' }).click();
  await page.locator('[data-life-onboarding] h1', { hasText: title }).waitFor({ timeout: 6000 });
}
const LEFT = { started_at: '2026-12-14T13:00:00Z', later_at: '2026-12-14T13:05:00Z' };
/** A day `n` days from today, on the browser's clock (Europe/Berlin). */
const day = (n) => new Intl.DateTimeFormat('en-CA', { timeZone: 'Europe/Berlin', month: '2-digit', day: '2-digit' }).format(Date.now() + n * 864e5);
const dayText = (n) => new Intl.DateTimeFormat('en-US', { timeZone: 'Europe/Berlin', month: 'short', day: 'numeric' }).format(Date.now() + n * 864e5);
const vcf = (list) => ({ name: 'contacts.vcf', mimeType: 'text/vcard', buffer: Buffer.from(list.map(([n, b]) => `BEGIN:VCARD\nVERSION:3.0\nFN:${n}\n${b ? `BDAY:1990-${b}\n` : ''}END:VCARD\n`).join('')) });

/** D1 and Mira 10: four birthdays say four, next up counts from today; a file with none says so without the green. */
async function contacts(cfg) {
  const m = model({ step: 'people', ...LEFT, people: [] });
  const { ctx, page } = await open(cfg, m);
  try {
    await goOn(page, 'Who matters most?');
    const tile = page.locator('[data-ob-tile="contacts_file"]');
    await tile.locator('input[type=file]').setInputFiles(vcf([['Nobody Known', null]]));
    expect(cfg, await tile.getByText('No birthdays in that file.').waitFor({ timeout: 4000 }).then(() => true, () => false), 'a file with no birthdays does not say so');
    expect(cfg, (await tile.getByText('Added', { exact: true }).count()) === 0, 'a file with no birthdays still says Added');
    await page.reload();
    await goOn(page, 'Who matters most?');
    await tile.locator('input[type=file]').setInputFiles(vcf([['Yesterday Yan', day(-1)], ['Soon Sue', day(5)], ['Later Lee', day(40)], ['Far Fay', day(200)]]));
    const says = `Found 4 birthdays. Next up: Soon Sue, ${dayText(5)}.`;
    expect(cfg, await tile.getByText(says).waitFor({ timeout: 4000 }).then(() => true, () => false), `after 4 birthdays the tile says "${await tile.locator('[role=status]').textContent().catch(() => '')}", not "${says}"`);
    await tile.scrollIntoViewIfNeeded();
    await look(cfg, page, '03d-people-contacts');
  } finally {
    await ctx.close();
  }
}

/** F7: people without a birthday never make the list "full"; only the ones over 200 do, with their own number. */
async function contactsFull(cfg) {
  const m = model({ step: 'people', ...LEFT, people: [] });
  const { ctx, page } = await open(cfg, m);
  const tile = page.locator('[data-ob-tile="contacts_file"]');
  // The sentence fills in as the answers arrive (count first, then who's next), so wait for all of it.
  const add = async (list, want) => {
    await tile.locator('input[type=file]').setInputFiles(vcf(list));
    const said = () => page.evaluate(() => document.querySelector('[data-ob-tile="contacts_file"] [role=status]')?.textContent.trim() ?? '');
    const until = Date.now() + 15000;
    let got = await said();
    while (got !== want && Date.now() < until) {
      await page.waitForTimeout(100);
      got = await said();
    }
    return got;
  };
  const again = async () => {
    await page.reload();
    await goOn(page, 'Who matters most?');
  };
  const NONE = [['No Bday One', null], ['No Bday Two', null], ['No Bday Three', null]];
  try {
    await goOn(page, 'Who matters most?');
    let want = 'No birthdays in that file. Add them one by one above.';
    let got = await add(NONE, want);
    expect(cfg, got === want, `three contacts, no birthday: "${got}"`);
    await tile.scrollIntoViewIfNeeded();
    await look(cfg, page, '03e-people-contacts-none');
    await again();
    want = `Found 2 birthdays. Next up: Soon Sue, ${dayText(5)}.`;
    got = await add([...NONE, ['Soon Sue', day(5)], ['Later Lee', day(40)]], want);
    expect(cfg, got === want, `two birthdays and three without: "${got}"`);
    m.people = [];
    await again();
    want = `Found 200 birthdays. Next up: Soon Sue, ${dayText(5)}. Your list is full at 200, so I left 5 out.`;
    got = await add([...NONE, ['Soon Sue', day(5)], ...Array.from({ length: 204 }, (_, i) => [`Friend ${i + 1}`, day(40 + (i % 200))])], want);
    expect(cfg, got === want, `205 birthdays and three without: "${got}"`);
    await tile.scrollIntoViewIfNeeded();
    await look(cfg, page, '03f-people-contacts-full');
  } finally {
    await ctx.close();
  }
}

/** F13: Mira's words for the Nudges step (pings-off-words.md). */
const A = { default: 'Nudges aren’t on in this browser yet. Pick My phone and it’ll ask if that’s OK.', denied: 'This browser doesn’t allow notifications.', unsupported: 'This browser can’t show notifications.' };
const stays = (n) => `If you don’t pick, nothing changes${n ? `: up to ${n} nudges a day, wherever you’ve already set them up` : ''}.`;
const OFF = 'Daily nudges are off, and everything is in Today. If something can’t wait, like “Leave now”, I can still ping a phone or Telegram you’ve set up.';
const TELEGRAM = 'Connect Telegram in Settings › Connections, and your nudges go there too.';
const WHERE = '[aria-labelledby="ob-where"]';
/** The picked button's name ('' for none), and the texts under the buttons from top to bottom, note first. */
const picked = (page) => page.evaluate((w) => [...document.querySelectorAll(`${w} button[aria-pressed="true"]`)].map((b) => b.textContent.trim()).join('+'), WHERE);
const told = (page) => page.evaluate((w) => [...document.querySelectorAll(`${w} ~ p`)].map((p) => p.textContent.trim()).filter(Boolean).join(' | '), WHERE);
const reply = (page, p) => page.evaluate((v) => window.e2eAnswer(v), p);
/** Opens the step in a browser that remembers no pick, with `max` saved (null: can't be read) and this permission. */
async function nudgesAt(page, m, max, permission) {
  Object.assign(m, { step: 'nudge', settingsDown: max === null, calls: [] });
  Object.assign(m.settings, { quiet_max: max ?? 5 });
  await page.evaluate((p) => {
    localStorage.clear();
    sessionStorage.setItem('e2e.notify', p);
  }, permission);
  const read = page.waitForResponse((r) => r.url().endsWith('/api/spaces/sp1/life'), { timeout: 8000 }).catch(() => null);
  await page.reload();
  await goOn(page, 'How should I nudge you?');
  await read;
  await page.waitForTimeout(200);
}

/** F13: nothing is picked while nudges are on and this browser can't ping, and a refusal of My phone keeps the earlier pick. */
async function noPings(cfg) {
  const m = model({ step: 'nudge', ...LEFT });
  const { ctx, page } = await open(cfg, m);
  const tap = (name) => page.locator(WHERE).getByRole('button', { name }).click();
  const says = async (what, pick, text) => {
    const now = await until(async () => [await picked(page), await told(page)], (v) => v[0] === pick && v[1] === text, 2000);
    expect(cfg, now[0] === pick, `${what}: picked "${now[0]}", not "${pick}"`);
    expect(cfg, now[1] === text, `${what}: says "${now[1]}", not "${text}"`);
    const rows = await page.locator('[aria-label="Nudges a day"]').count();
    expect(cfg, rows === (pick === 'My phone' || pick === 'Telegram' ? 1 : 0), `${what}: ${rows ? 'shows' : 'hides'} the rows`);
  };
  const next = async (what, want) => {
    await primary(page).click();
    expect(cfg, await page.locator('[data-life-onboarding] h1', { hasText: 'Having a look' }).waitFor({ timeout: 4000 }).then(() => true, () => false), `${what}: Next doesn’t go on`);
    const puts = m.calls.filter((c) => c.p === '/api/spaces/sp1/life' && c.method === 'PUT').map((c) => c.body);
    expect(cfg, JSON.stringify(puts) === JSON.stringify(want), `${what}: sent ${JSON.stringify(puts)}, not ${JSON.stringify(want)}`);
  };
  const site = 'To use My phone, allow them in the browser’s site settings, then pick it again.';
  const home = 'To use My phone, add kwant to your home screen and open it from there.';
  const again = 'again when you’re ready, and choose Allow when the browser asks.';
  try {
    for (const p of ['default', 'denied', 'unsupported']) {
      await nudgesAt(page, m, 5, p);
      await says(`saved 5, ${p}`, '', `${A[p]} ${stays(5)}`);
      if (p === 'default') await look(cfg, page, '05d-nudges-nothing-picked');
      await next(`saved 5, ${p}`, []);
      await nudgesAt(page, m, 0, p);
      await says(`saved 0, ${p}`, 'Only in Today', OFF);
      if (p === 'default') await look(cfg, page, '05e-nudges-saved-0');
      await next(`saved 0, ${p}`, []);
      await nudgesAt(page, m, null, p);
      await says(`not read, ${p}`, '', `${A[p]} ${stays()}`);
    }
    // Refused with nothing picked: still nothing, and the note is an element that was there before it had words.
    await nudgesAt(page, m, 5, 'denied');
    const live = await page.locator(`${WHERE} ~ [role="status"]`).elementHandle({ timeout: 2000 }).catch(() => null);
    await tap('My phone');
    await says('nothing, then refused', '', `This browser doesn’t allow notifications. ${site} | ${stays(5)}`);
    expect(cfg, !!live && (await live.evaluate((e) => e.isConnected && e.textContent !== '')), 'the note is a new element, so a screen reader may miss it');
    await next('nothing, then refused', []);
    // Only in Today, then refused: it is back, and still saves 0.
    await nudgesAt(page, m, 5, 'denied');
    await tap('Only in Today');
    await tap('My phone');
    await says('Only in Today, then refused', 'Only in Today', `This browser doesn’t allow notifications, so I’ve kept Only in Today. ${site} | ${OFF}`);
    await look(cfg, page, '05f-nudges-refused');
    await next('Only in Today, then refused', [{ quiet_max: 0 }]);
    // Telegram with a changed number, and the question closed without an answer.
    await nudgesAt(page, m, 5, 'default');
    await tap('Telegram');
    await page.getByRole('button', { name: 'More nudges' }).click();
    await tap('My phone');
    await says('the question is open', 'Telegram', TELEGRAM);
    await reply(page, 'default');
    await says('Telegram, then closed', 'Telegram', `My phone isn’t on yet, so I’ve kept Telegram. Tap My phone ${again} | ${TELEGRAM}`);
    expect(cfg, (await page.locator('[aria-label="Nudges a day"] b').textContent()) === '6', 'Telegram came back without its number');
    await tap('Telegram');
    await says('the next tap', 'Telegram', TELEGRAM);
    await next('Telegram, then closed', [{ quiet_max: 6 }]);
    // Saved 0 in a browser with no notifications: My phone must not turn nudges on.
    await nudgesAt(page, m, 0, 'unsupported');
    await tap('My phone');
    await says('saved 0, then unsupported', 'Only in Today', `This browser can’t show notifications, so I’ve kept Only in Today. ${home} | ${OFF}`);
    await next('saved 0, then unsupported', []);
    // Next while the question is open: My phone isn't picked yet.
    await nudgesAt(page, m, 0, 'default');
    await tap('My phone');
    await next('Next while the question is open', []);
    // Another pick while it is open: the late answer changes nothing.
    for (const late of ['denied', 'granted']) {
      await nudgesAt(page, m, 0, 'default');
      await tap('My phone');
      await tap('Telegram');
      await reply(page, late);
      await page.waitForTimeout(200);
      await says(`Telegram, then a late ${late}`, 'Telegram', TELEGRAM);
      await next(`Telegram, then a late ${late}`, [{ quiet_max: 3 }]);
    }
    // And yes means yes.
    await nudgesAt(page, m, 0, 'default');
    await tap('My phone');
    await reply(page, 'granted');
    expect(cfg, (await until(() => picked(page), (v) => v === 'My phone')) === 'My phone', 'allowed, but My phone is not picked');
    await next('allowed', [{ quiet_max: 3 }]);
    for (const l of page.log.splice(0)) fail(cfg, `noPings: ${l}`);
  } finally {
    await ctx.close();
  }
}

/** Mira 6: Only in Today is saved, and still picked when the step opens again. */
async function pingsOff(cfg) {
  const m = model({ step: 'nudge', ...LEFT });
  m.settings.quiet_max = 5;
  const { ctx, page } = await open(cfg, m);
  const pressed = (name) => page.getByRole('button', { name }).getAttribute('aria-pressed');
  try {
    await goOn(page, 'How should I nudge you?');
    await page.getByRole('button', { name: 'Telegram' }).click();
    expect(cfg, (await page.locator('[aria-label="Nudges a day"] b').textContent()) === '5', 'the saved 5 nudges a day do not show');
    await page.getByRole('button', { name: 'Only in Today' }).click();
    await primary(page).click();
    await page.locator('[data-life-onboarding] h1', { hasText: 'Having a look' }).waitFor({ timeout: 4000 });
    expect(cfg, m.settings.quiet_max === 0, `Only in Today saved quiet_max ${m.settings.quiet_max}, not 0`);
    m.step = 'nudge';
    await page.reload();
    await goOn(page, 'How should I nudge you?');
    expect(cfg, (await until(() => pressed('Only in Today'), (v) => v === 'true')) === 'true', 'Only in Today is not picked after opening the step again');
    await page.getByRole('button', { name: 'Telegram' }).click();
    expect(cfg, (await page.locator('[aria-label="Nudges a day"] b').textContent()) === '5', 'turning pings on again lost the 5 nudges a day');
    await primary(page).click();
    await page.locator('[data-life-onboarding] h1', { hasText: 'Having a look' }).waitFor({ timeout: 4000 });
    m.step = 'nudge';
    await page.reload();
    await goOn(page, 'How should I nudge you?');
    expect(cfg, m.settings.quiet_max === 5 && (await until(() => pressed('Telegram'), (v) => v === 'true')) === 'true', 'Telegram is not kept after opening the step again');
  } finally {
    await ctx.close();
  }
}

/** F9 and F10: Next saves only what was changed here, and never a default over settings it couldn't read. */
async function onlyMine(cfg) {
  const m = model({ step: 'nudge', ...LEFT });
  const mine = { quiet_max: 5, quiet_from: '20:00', quiet_to: '09:00' };
  const { ctx, page } = await open(cfg, m);
  const puts = () => m.calls.filter((c) => c.p === '/api/spaces/sp1/life' && c.method === 'PUT').map((c) => c.body);
  // Every round is a device that never picked anything: this browser's own choice is cleared.
  const visit = async (act, down = false) => {
    Object.assign(m, { step: 'nudge', settingsDown: down, calls: [] });
    Object.assign(m.settings, mine);
    await page.evaluate(() => localStorage.clear());
    const read = page.waitForResponse((r) => r.url().endsWith('/api/spaces/sp1/life'), { timeout: 8000 }).catch(() => null);
    await page.reload();
    await goOn(page, 'How should I nudge you?');
    await read;
    await page.waitForTimeout(200);
    await act?.();
    await primary(page).click();
  };
  const moved = () => page.locator('[data-life-onboarding] h1', { hasText: 'Having a look' }).waitFor({ timeout: 4000 }).then(() => true, () => false);
  const btn = (name) => page.getByRole('button', { name });
  const sent = async (what, want) => {
    expect(cfg, await moved(), `${what}: Next doesn’t go on`);
    expect(cfg, JSON.stringify(puts()) === JSON.stringify(want), `${what}: sent ${JSON.stringify(puts())}, not ${JSON.stringify(want)}`);
  };
  try {
    await visit();
    await sent('nothing changed on a second device', []);
    await visit(() => btn('Only in Today').click());
    await sent('Only in Today picked there', [{ quiet_max: 0 }]);
    await visit(async () => {
      await btn('Telegram').click();
      await btn('More nudges').click();
    });
    await sent('one more a day', [{ quiet_max: 6 }]);
    await visit(null, true);
    await sent('settings not read, nothing changed', []);
    // Pings on without a number, and the saved number still can't be read: it stays and says so, then saves nothing over the 5.
    await visit(() => btn('Telegram').click(), true);
    expect(cfg, await page.getByText('That didn’t save').first().waitFor({ timeout: 4000 }).then(() => true, () => false), 'settings not read, Telegram picked: it doesn’t say it didn’t save');
    expect(cfg, puts().length === 0, `settings not read, Telegram picked: sent ${JSON.stringify(puts())}`);
    await look(cfg, page, '05c-nudges-not-read');
    m.settingsDown = false;
    await primary(page).click();
    await sent('read on the second try', []);
    // The You step: a name filled in from the profile isn't saved over an About that couldn't be read.
    Object.assign(m, { step: 'you', aboutDown: true, calls: [] });
    await page.reload();
    await goOn(page, 'Nice to meet you');
    await page.waitForTimeout(300);
    await primary(page).click();
    await page.locator('[data-life-onboarding] h1', { hasText: 'Who matters most?' }).waitFor({ timeout: 4000 });
    const about = m.calls.filter((c) => c.p === '/api/life/about' && c.method === 'PUT').map((c) => c.body);
    expect(cfg, about.length === 0, `About not read, nothing changed: sent ${JSON.stringify(about)}`);
  } finally {
    await ctx.close();
  }
}

/** F8: connecting a second app keeps the first app's bots' sign-in on screen, and it still turns on. */
async function botsStay(cfg) {
  const m = model({ step: 'apps', ...LEFT, reason: null, connected: { gmail: 'src_gmail' }, botsMode: 'signin' });
  const { ctx, page } = await open(cfg, m);
  try {
    await goOn(page, 'Where does your life live?');
    const tile = page.locator('[data-ob-tile="gmail"]');
    const line = tile.locator('[data-ob-bots]');
    let popup = page.waitForEvent('popup', { timeout: 4000 }).catch(() => null);
    await tile.getByText('My bots may use it too').click();
    await shut(await popup);
    await line.getByText('Finish signing in to Gmail').waitFor({ timeout: 4000 });
    const before = await line.textContent();
    popup = page.waitForEvent('popup', { timeout: 4000 }).catch(() => null);
    const list = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/life/sources' && r.request().method() === 'GET', { timeout: 15000 }).catch(() => null);
    await page.getByRole('button', { name: /Connect: Google Calendar/ }).click();
    await shut(await popup);
    await page.locator('[data-ob-tile="google_calendar"][data-ob-view="connected"]').waitFor({ timeout: 15000 });
    await list;
    await page.waitForTimeout(300);
    expect(cfg, (await line.textContent()) === before, `after a second app the bots’ line says "${await line.textContent()}", not "${before}"`);
    for (const name of [/Open it again/, 'Cancel']) expect(cfg, (await line.getByRole('button', { name }).or(line.getByRole('link', { name })).count()) === 1, `after a second app ${name} is gone`);
    await line.scrollIntoViewIfNeeded();
    await look(cfg, page, '04j-apps-bots-second-app');
    m.botsSignedIn = true;
    expect(cfg, await until(() => tile.locator('input[type=checkbox]').isChecked(), (v) => v, 9000), 'after a second app the box does not turn on when the sign-in is finished');
  } finally {
    await ctx.close();
  }
}

/** Mira 7: the bots box shows only what the server confirmed. */
async function botsBox(cfg) {
  const m = model({ step: 'apps', ...LEFT, reason: null, connected: { gmail: 'src_gmail', google_calendar: 'src_cal' }, bots: { src_cal: true }, botsMode: 'fail', botsDelay: 500 });
  const { ctx, page } = await open(cfg, m);
  try {
    await goOn(page, 'Where does your life live?');
    const box = (tile) => page.locator(`[data-ob-tile="${tile}"] input[type=checkbox]`);
    const line = (tile) => page.locator(`[data-ob-tile="${tile}"] [data-ob-bots]`);
    expect(cfg, await until(() => box('google_calendar').isChecked(), (v) => v), 'a grant the server has does not show as on');
    expect(cfg, !(await box('gmail').isChecked()), 'Gmail shows on without a grant');
    // Fails: off the whole way, then Mira's sentence.
    const tick = async (tile) => {
      await page.locator(`[data-ob-tile="${tile}"]`).getByText('My bots may use it too').click();
    };
    await tick('gmail');
    await page.waitForTimeout(150);
    expect(cfg, !(await box('gmail').isChecked()), 'the box is on before the server answered');
    expect(cfg, await line('gmail').getByText('That didn’t save. Your bots can’t use it yet.', { exact: true }).waitFor({ timeout: 4000 }).then(() => true, () => false), 'a failed change does not say Mira’s line');
    expect(cfg, !(await box('gmail').isChecked()), 'the box is not back to off after a failure');
    await line('gmail').scrollIntoViewIfNeeded();
    await look(cfg, page, '04g-apps-bots-failed');
    // Turning off fails: it stays on, because the bots still have it.
    await tick('google_calendar');
    expect(cfg, await line('google_calendar').getByText('That didn’t save. Your bots can still use it.').waitFor({ timeout: 4000 }).then(() => true, () => false), 'a failed turn-off does not say the bots still have it');
    expect(cfg, await box('google_calendar').isChecked(), 'a failed turn-off shows as off');
    // A second sign-in: off while it waits; Cancel stops it; then on once the server says so.
    m.botsMode = 'signin';
    let popup = page.waitForEvent('popup', { timeout: 4000 }).catch(() => null);
    await tick('gmail');
    const tab = await popup;
    expect(cfg, !!tab && tab.url().includes('for=bots'), `the bots' sign-in opened ${tab?.url()}`);
    await shut(tab);
    expect(cfg, await line('gmail').getByText('Finish signing in to Gmail for your bots. It’s off until then.').waitFor({ timeout: 4000 }).then(() => true, () => false), 'waiting for the bots’ sign-in is not said');
    expect(cfg, !(await box('gmail').isChecked()), 'the box is on while the sign-in waits');
    await line('gmail').scrollIntoViewIfNeeded();
    await look(cfg, page, '04h-apps-bots-waiting');
    await line('gmail').getByRole('button', { name: 'Cancel' }).click();
    expect(cfg, (await until(() => line('gmail').getAttribute('data-ob-bots'), (v) => v === 'off')) === 'off', 'Cancel does not stop waiting');
    expect(cfg, await box('gmail').evaluate((e) => e === document.activeElement), 'after Cancel focus is not on the box');
    popup = page.waitForEvent('popup', { timeout: 4000 }).catch(() => null);
    await tick('gmail');
    await shut(await popup);
    m.botsSignedIn = true;
    expect(cfg, await until(() => box('gmail').isChecked(), (v) => v, 9000), 'the box does not turn on after the sign-in is finished');
    await look(cfg, page, '04i-apps-bots-on');
    // The list can't be read: it says so instead of showing off.
    m.sourcesDown = true;
    await page.reload();
    await goOn(page, 'Where does your life live?');
    const gmail = page.locator('[data-ob-tile="gmail"]');
    expect(cfg, await gmail.getByText('I couldn’t check if your bots use it.').waitFor({ timeout: 4000 }).then(() => true, () => false), 'an unread grant is not said');
    m.sourcesDown = false;
    await gmail.getByRole('button', { name: 'Try again' }).click();
    expect(cfg, await until(async () => (await box('gmail').count()) === 1 && box('gmail').isChecked(), (v) => v), 'Try again does not bring the saved grant');
  } finally {
    await ctx.close();
  }
}

/** Mira: inside a tile the message's button sits under its words and is as wide as the box. */
const stacked = (tile) => tile.locator('.kw-msg').evaluate((e) => {
  const [box, body, act] = [e, e.querySelector('.kw-msg-body'), e.querySelector('.kw-msg-act')].map((x) => x.getBoundingClientRect());
  return act.top >= body.bottom && act.width > box.width * 0.85;
});

/** G1n F9: a saved key Composio revoked opens the key sheet; the new key carries on with the same app. */
async function keyRevoked(cfg) {
  const m = model({ step: 'apps', ...LEFT, reason: null, keyRevoked: true });
  const { ctx, page } = await open(cfg, m);
  try {
    await goOn(page, 'Where does your life live?');
    const gmail = page.locator('[data-ob-tile="gmail"]');
    const sheet = page.locator('[data-life-sheet="life-key"]');
    const press = async (button) => {
      const popup = page.waitForEvent('popup', { timeout: 3000 }).catch(() => null);
      await button.click();
      return popup;
    };
    void (await press(gmail.getByRole('button', { name: /Connect: Gmail/ })));
    if (!expect(cfg, await sheet.waitFor({ timeout: 4000 }).then(() => true, () => false), 'a refused saved key does not open the key sheet')) return;
    const keyBox = sheet.getByLabel('Your Composio API key');
    expect(cfg, await until(() => keyBox.evaluate((e) => e === document.activeElement), (v) => v), 'focus is not in the key field');
    expect(cfg, (await sheet.getByRole('heading', { name: 'Composio didn’t accept your key', exact: true }).count()) === 1, 'the key sheet’s title does not say why it opened');
    await look(cfg, page, '04k-apps-key-replace');
    await page.keyboard.press('Escape');
    await sheet.waitFor({ state: 'detached', timeout: 3000 });
    const again = gmail.getByRole('button', { name: 'Paste a new key' });
    expect(cfg, await until(() => again.evaluate((e) => e === document.activeElement), (v) => v), 'after Escape focus is not on the tile’s button');
    await gmail.scrollIntoViewIfNeeded();
    expect(cfg, await stacked(gmail), 'the button is not under the message, as wide as it');
    await look(cfg, page, '04l-apps-key-refused-tile');
    await again.click();
    await keyBox.fill('ak_new_one');
    const tab = await press(sheet.getByRole('button', { name: 'Save key and connect Gmail' }));
    expect(cfg, await gmail.getByText('Finish signing in on the other tab').waitFor({ timeout: 4000 }).then(() => true, () => false), 'a new key does not carry on with Gmail');
    expect(cfg, await until(() => gmail.getByRole('button', { name: 'Cancel' }).evaluate((e) => e === document.activeElement), (v) => v), 'after saving the key focus is not on the tile');
    await shut(tab);
    expect(cfg, await page.locator('[data-ob-tile="gmail"][data-ob-view="connected"]').waitFor({ timeout: 8000 }).then(() => true, () => false), 'Gmail did not connect with the new key');
    // kwant Cloud brings its own key: nobody can paste one there.
    Object.assign(m, { mode: 'env', keyRevoked: true });
    await page.reload();
    await goOn(page, 'Where does your life live?');
    const calendar = page.locator('[data-ob-tile="google_calendar"]');
    const says = async (why) => {
      const want = `I can’t connect Google Calendar right now|${why}|Connect again`;
      const got = await until(() => calendar.evaluate((e) => ['head', 'why', 'act'].map((c) => e.querySelector(`[role=alert] .kw-msg-${c}`)?.textContent ?? '').join('|')), (v) => v === want);
      return expect(cfg, got === want, `a failed sign-in says "${got}", not "${want}"`);
    };
    await press(page.getByRole('button', { name: /Connect: Google Calendar/ }));
    await says('The problem is on kwant Cloud’s side. Nothing was saved. Try again in a little while.');
    expect(cfg, (await sheet.count()) === 0, 'the key sheet opens on kwant Cloud');
    expect(cfg, await stacked(calendar), '"Connect again" is not under its message, as wide as it');
    await calendar.scrollIntoViewIfNeeded();
    await look(cfg, page, '04m-apps-cant-connect-cloud');
    Object.assign(m, { mode: 'vault', keyRevoked: false, composioDown: true });
    await page.reload();
    await goOn(page, 'Where does your life live?');
    await press(page.getByRole('button', { name: /Connect: Google Calendar/ }));
    await says('I couldn’t reach Composio. Nothing was saved. Try again in a minute.');
    await calendar.scrollIntoViewIfNeeded();
    await look(cfg, page, '04n-apps-cant-connect-down');
  } finally {
    await ctx.close();
  }
}

/** Mira 8: the people and apps steps opened again on their own, without moving the flow. */
async function again(cfg) {
  const m = model({ step: 'done', done_at: '2026-12-14T13:40:00Z', reason: null });
  const { ctx, page } = await open(cfg, m);
  try {
    for (const [step, title] of [['people', 'Who matters most?'], ['apps', 'Where does your life live?']]) {
      await page.goto(`${origin}/?theme=${cfg.theme}&again=${step}`);
      await stepIs(cfg, page, title, `09-again-${step}`);
      await page.getByRole('button', { name: 'Done', exact: true }).click();
      expect(cfg, (await page.title()) === 'closed', `Done does not close ${step}`);
    }
    expect(cfg, !m.calls.some((c) => c.p === '/api/life/onboarding' && c.method !== 'GET'), 'opening a step again moved the flow');
  } finally {
    await ctx.close();
  }
}

/** Mira 12: every step and the key sheet at 200% text, top and bottom. `look` fails on anything cut off. */
async function bigText(cfg) {
  const m = model({ step: 'hello' });
  const { ctx, page } = await open(cfg, m);
  const both = async (name) => {
    await look(cfg, page, name);
    const moved = await page.evaluate(() => {
      const p = [...document.querySelectorAll('[data-life-sheet] .overflow-y-auto, [data-life-onboarding] main')].pop();
      const box = document.querySelector('[data-life-sheet] .overflow-y-auto') ?? p;
      if (!box || box.scrollHeight <= box.clientHeight + 1) return false;
      box.scrollTop = box.scrollHeight;
      return true;
    });
    if (moved) await look(cfg, page, `${name}-end`);
  };
  try {
    const start = page.locator('[data-ob-start]');
    await start.waitFor({ timeout: 8000 });
    await look(cfg, page, '00-today-start');
    await start.getByRole('button', { name: 'Start' }).click();
    await page.locator('[data-life-onboarding] h1', { hasText: 'Hi, I’m kwant' }).waitFor({ timeout: 4000 });
    await both('01-hello');
    Object.assign(m, LEFT);
    for (const [step, title, name] of [['you', 'Nice to meet you', '02-you'], ['people', 'Who matters most?', '03-people'], ['apps', 'Where does your life live?', '04-apps'], ['nudge', 'How should I nudge you?', '05-nudges']]) {
      m.step = step;
      if (step === 'apps') m.connected = { google_calendar: 'src_cal' };
      await page.reload();
      await goOn(page, title);
      await both(name);
      if (step === 'apps') {
        await page.getByRole('button', { name: /Connect: Gmail/ }).click();
        await page.locator('[data-life-sheet="life-key"]').waitFor({ timeout: 3000 });
        await both('04c-apps-key-sheet');
        await page.keyboard.press('Escape');
        Object.assign(m, { reason: null, keyRevoked: true });
        await page.reload();
        await goOn(page, title);
        await page.getByRole('button', { name: /Connect: Gmail/ }).click();
        await page.locator('[data-life-sheet="life-key"]').waitFor({ timeout: 4000 });
        const reason = page.locator('[data-life-sheet="life-key"]').getByRole('heading', { name: 'Composio didn’t accept your key', exact: true });
        const at = await reason.boundingBox({ timeout: 2000 }).catch(() => null);
        expect(cfg, !!at && at.y >= 0 && at.y + at.height < 844, `at 200% text the reason is out of view: ${JSON.stringify(at)}`);
        await both('04k-apps-key-replace');
        await page.keyboard.press('Escape');
        await page.locator('[data-ob-tile="gmail"]').getByRole('button', { name: 'Paste a new key' }).scrollIntoViewIfNeeded();
        await look(cfg, page, '04l-apps-key-refused-tile');
      }
      if (step === 'nudge') {
        await page.getByRole('button', { name: 'Telegram' }).click();
        await both('05b-nudges-telegram');
        await nudgesAt(page, m, 0, 'default');
        await both('05e-nudges-saved-0');
        await nudgesAt(page, m, 5, 'denied');
        await page.getByRole('button', { name: 'Only in Today' }).click();
        await page.getByRole('button', { name: 'My phone' }).click();
        await both('05f-nudges-refused');
      }
    }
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
  { name: 'phone-light-big', width: 390, theme: 'light', big: true },
  { name: 'phone-dark-big', width: 390, theme: 'dark', big: true },
];
const only = process.env.ONLY;
const parts = (cfg) => (cfg.big ? { bigText } : { walk, resume, hours, contacts, contactsFull, pingsOff, noPings, onlyMine, botsBox, botsStay, keyRevoked, again });
const jobs = configs.filter((c) => !only || c.name.includes(only)).flatMap((cfg) => Object.entries(parts(cfg)).filter(([name]) => !process.env.PART || name === process.env.PART).map(([name, run]) => ({ cfg, name, run })));
const next = async () => {
  for (let j = jobs.shift(); j; j = jobs.shift()) {
    try {
      await j.run(j.cfg);
    } catch (e) {
      fail(j.cfg, `${j.name} threw: ${e.message.split('\n')[0]}`);
    }
  }
};
await Promise.all(Array.from({ length: Math.max(1, Number(process.env.AT_ONCE) || 1) }, next));
await browser.close();
server.close();
fs.rmSync(root, { recursive: true, force: true });
fs.writeFileSync(path.join(out, 'life-onboarding.json'), JSON.stringify({ problems }, null, 2));
if (problems.length) {
  console.error(`life-onboarding: ${problems.length} problem(s)\n${problems.map((p) => `  - ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`life-onboarding: ok (${configs.filter((c) => !only || c.name.includes(only)).length} looks, shots in ${out})`);
