// kwant Life G1o in a real Chromium, on fixtures: the send block on the Prep card. Email and invite drafts, the daily
// limit, no way to send from here, Google asking to reconnect, the 10 second countdown with Undo (and a reload inside it),
// sent, failed, unknown, expired and a draft that doesn't load. Phone 390x844 and desktop 1280x800, dark and light, and
// reduced motion. Every /api call is answered here like the send routes answer, so no server or Rust build is needed.
// Fails on: a page error, sideways scrolling, an address or message that is cut, a tap target under 44 px on the phone,
// a button with no name, a moving ring under reduced motion, a hex in a style, an approve without a tap on Send, or any
// expectation below.
// Usage (from frontend/): PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node e2e/life-send-card.mjs <out dir>
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const front = path.resolve(here, '..');
const out = path.resolve(process.argv[2] || 'life-send-card-shots');
fs.mkdirSync(out, { recursive: true });

// ── Build the page ──────────────────────────────────────────────────────────────────────────────
const root = path.join(front, 'e2e', '.life-send-card');
const dist = path.join(root, 'dist');
fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(root, { recursive: true });
const styles = [...fs.readFileSync(path.join(front, 'src/main.tsx'), 'utf8').matchAll(/^import '\.\/(styles\/[^']+\.css)';$/gm)].map((m) => m[1]);
fs.writeFileSync(
  path.join(root, 'entry.tsx'),
  `${styles.map((s) => `import '../../src/${s}';`).join('\n')}
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { PrepCard } from '../../src/components/life/PrepCard';
import * as fx from '../../src/life/sendFixture';
Object.assign(window, { fx });
function App() {
  const q = new URLSearchParams(location.search);
  const [card] = useState(() => fx.sendCard(JSON.parse(q.get('card') || '{}'), q.get('send')!));
  return (
    <main data-page className="min-h-[100dvh] bg-canvas p-4 text-ink sm:p-8">
      <div className="mx-auto max-w-[720px]"><PrepCard card={card} onReconnect={() => { document.title = 'reconnect'; }} /></div>
    </main>
  );
}
createRoot(document.getElementById('root')!).render(<App />);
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
  console.error(`life-send-card: the send block isn't here, or doesn't build: ${String(e.message).split('\n')[0]}`);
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

// ── The send routes, answered like send_routes.rs ───────────────────────────────────────────────
/** m: { which: 'email'|'invite', over: fields changed on the draft, refuse: {status, code} for approve, down: GET fails } */
async function serve(page, m) {
  m.calls = [];
  m.rows = new Map();
  let n = 0;
  await page.route('**/api/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const verbId = u.pathname.match(/^\/api\/life\/sends\/([^/]+)(?:\/(.+))?$/);
    const json = (status, data) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(data) });
    const no = (status, code) => json(status, { error: `server words for ${code}`, code });
    m.calls.push({ method: req.method(), p: u.pathname, body: req.postDataJSON?.() ?? null });
    // After the Send tap the card's yes is given, as the server does it.
    if (/^\/api\/life\/moments\/[^/]+$/.test(u.pathname)) return json(200, await page.evaluate((state) => window.fx.sendCard({ state }), m.yes ? 'accepted' : 'ready'));
    if (!verbId) return no(404, 'not_found');
    const [, id, verb = ''] = verbId;
    if (!m.rows.size) {
      const base = await page.evaluate((w) => (w === 'invite' ? window.fx.INVITE_DRAFT : window.fx.EMAIL_DRAFT), m.which ?? 'email');
      m.rows.set(base.id, { ...base, ...m.over });
    }
    const row = m.rows.get(id);
    if (!row) return no(404, 'not_found');
    if (row.state === 'held' && Date.now() >= Date.parse(row.send_at)) Object.assign(row, { state: 'sent', result: 'server words for sent' });
    const redraft = () => {
      const next = { ...row, id: `${row.id}_r${++n}`, state: 'draft', send_at: null, result: null, check_sent_first: row.state === 'unknown' };
      m.rows.set(next.id, next);
      return next.id;
    };
    if (!verb) return m.down ? no(500, 'x') : json(200, row);
    if (verb === 'approve') {
      if (m.refuse) return no(m.refuse.status, m.refuse.code);
      if (row.state !== 'draft') return no(409, 'already');
      if (req.postDataJSON().hash !== row.hash) return no(409, 'changed');
      m.yes = true;
      Object.assign(row, { state: 'held', send_at: new Date(Date.now() + 10_000).toISOString() });
      return json(200, { state: 'held', send_at: row.send_at });
    }
    if (verb === 'undo') {
      if (row.state !== 'held') return no(409, 'too_late');
      const draft_id = redraft();
      row.state = 'cancelled';
      return json(200, { state: 'cancelled', draft_id });
    }
    if (verb === 'again') return json(200, { draft_id: redraft(), state: 'draft' });
    return no(404, 'not_found');
  });
}
const approves = (m) => m.calls.filter((c) => /\/approve$/.test(c.p)).length;

// ── Checks ──────────────────────────────────────────────────────────────────────────────────────
const pw = await import(process.env.PW_CORE || 'playwright-core');
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const fail = (cfg, msg) => problems.push(`${cfg.name}: ${msg}`);
const expect = (cfg, ok, msg) => {
  if (!ok) fail(cfg, msg);
  return ok;
};
const seen = (loc, ms = 4000) => loc.waitFor({ timeout: ms }).then(() => true, () => false);

async function open(cfg, m, card = {}) {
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
  page.setDefaultTimeout(8000);
  page.log = [];
  page.on('pageerror', (e) => page.log.push(`pageerror: ${e.message}`));
  await serve(page, m);
  await page.goto(`${origin}/?theme=${cfg.theme}&send=${m.which === 'invite' ? 'send_inv1' : 'send_mum1'}&card=${encodeURIComponent(JSON.stringify(card))}`);
  return { ctx, page };
}

async function look(cfg, page, name) {
  await page.mouse.move(1, 1);
  await page.waitForTimeout(cfg.reduced ? 50 : 350);
  const f = await page.evaluate((phone) => {
    const vis = (e) => {
      const r = e.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' && !e.closest('[aria-hidden="true"]');
    };
    const label = (e) => (e.getAttribute('aria-label') || e.textContent || '').trim();
    // The link in the text line has its 44 px from an invisible ::before.
    const high = (e) => Math.max(e.getBoundingClientRect().height, parseFloat(getComputedStyle(e, '::before').height) || 0);
    const controls = [...document.querySelectorAll('[data-page] button, [data-page] input, [data-page] a')].filter(vis);
    const texts = [...document.querySelectorAll('[data-send-address] bdi, [data-send-body], [data-send-content] dd')];
    return {
      sideways: document.documentElement.scrollWidth > innerWidth + 1,
      small: phone ? controls.map((e) => [label(e).slice(0, 30), Math.round(high(e))]).filter(([, h]) => h < 44) : [],
      unnamed: controls.filter((e) => !label(e)).map((e) => e.outerHTML.slice(0, 80)),
      cut: texts.filter((e) => {
        const r = e.getBoundingClientRect();
        const s = getComputedStyle(e);
        return r.right > innerWidth + 0.5 || s.textOverflow === 'ellipsis' || (s.overflow !== 'visible' && e.scrollHeight > e.clientHeight + 1) || (e.clientWidth && e.scrollWidth > e.clientWidth + 1);
      }).map((e) => e.textContent.slice(0, 40)),
      ring: document.querySelector('[data-send-ring]')?.getAttribute('data-send-ring') ?? null,
      hex: [...document.querySelectorAll('[data-page] [style]')].map((e) => e.getAttribute('style')).filter((s) => /#[0-9a-f]{3,8}\b/i.test(s) && !/--kw-bd-|--kw-avatar-cut/.test(s)),
    };
  }, cfg.width < 800);
  if (f.sideways) fail(cfg, `${name}: scrolls sideways`);
  if (f.small.length) fail(cfg, `${name}: small targets ${JSON.stringify(f.small)}`);
  if (f.unnamed.length) fail(cfg, `${name}: buttons with no name ${JSON.stringify(f.unnamed)}`);
  if (f.cut.length) fail(cfg, `${name}: cut text ${JSON.stringify(f.cut)}`);
  if (cfg.reduced && f.ring === 'moving') fail(cfg, `${name}: the ring moves under reduced motion`);
  if (f.hex.length) fail(cfg, `${name}: hard-coded hex ${JSON.stringify(f.hex)}`);
  for (const l of page.log.splice(0)) fail(cfg, `${name}: ${l}`);
  await page.screenshot({ path: path.join(out, `${name}-${cfg.name}.png`), fullPage: true });
}

const at = (page, state) => page.locator(`[data-send-state="${state}"]`);
const send = (page) => page.locator('[data-send-now]:not([aria-disabled="true"])');
/** Opens a page, runs the steps, and always closes it; a throw is a problem, not the end of the run. */
const scene = (name, m, card, steps) => async (cfg) => {
  const own = structuredClone(m);
  const { ctx, page } = await open(cfg, own, card);
  try {
    await steps(cfg, page, own);
  } catch (e) {
    fail(cfg, `${name} threw: ${e.message.split('\n')[0]}`);
  } finally {
    await ctx.close();
  }
};
/** One still state: it shows, and nothing was approved by looking at it. */
const still = (name, m, state, { noSend = true, card = {}, says = [] } = {}) =>
  scene(name, m, card, async (cfg, page, own) => {
    expect(cfg, await seen(at(page, state), 6000), `${name}: no ${state} state`);
    if (noSend) expect(cfg, (await page.locator('[data-send-now]').count()) === 0, `${name}: Send is offered`);
    const words = await page.locator('[data-page]').innerText();
    for (const s of says) expect(cfg, words.includes(s), `${name}: doesn't say "${s}"`);
    if (!noSend) expect(cfg, await seen(send(page)), `${name}: Send never wakes up`);
    await look(cfg, page, name);
    expect(cfg, approves(own) === 0, `${name}: approved without a tap`);
  });
/** A draft whose Send tap the server refuses. */
const refused = (name, m, says, { noSend = true } = {}) =>
  scene(name, m, {}, async (cfg, page, own) => {
    await send(page).click();
    expect(cfg, await seen(page.getByText(says), 4000), `${name}: doesn't say "${says}"`);
    if (noSend) expect(cfg, (await page.locator('[data-send-now]').count()) === 0, `${name}: Send is still offered`);
    expect(cfg, approves(own) === 1, `${name}: ${approves(own)} approves for one tap`);
    await look(cfg, page, name);
  });

const email = scene('email', { over: { dropped: 1 } }, {}, async (cfg, page, m) => {
  if (!expect(cfg, await seen(at(page, 'draft'), 6000), 'email: no draft')) return;
  await seen(send(page));
  const shown = await page.locator('[data-send-address] bdi').allTextContents();
  const want = await page.evaluate(() => [...window.fx.EMAIL_DRAFT.to, ...window.fx.EMAIL_DRAFT.cc]);
  expect(cfg, JSON.stringify(shown) === JSON.stringify(want), `email: addresses ${JSON.stringify(shown)}`);
  expect(cfg, (await page.getByText('New to you').count()) === 1, 'email: New to you is not on exactly one address');
  expect(cfg, await page.locator('[data-send-also]').isVisible(), 'email: does not say what else Send sets up');
  // On a touch phone the source chip stays a 24 px chip; its 44 px tap area is invisible.
  const chip = await page.getByRole('button', { name: /Why am I seeing this/ }).boundingBox();
  expect(cfg, chip.height <= 28, `email: the source chip is ${Math.round(chip.height)} px high`);
  await look(cfg, page, '1-email-draft');

  // By keyboard only: Tab to Send, Enter, and focus lands on Undo.
  for (let i = 0; i < 12 && !(await page.evaluate(() => document.activeElement?.hasAttribute('data-send-now'))); i++) await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  if (!expect(cfg, await seen(at(page, 'held')), 'email: no countdown after Enter on Send')) return;
  await page.waitForTimeout(100);
  expect(cfg, (await page.evaluate(() => document.activeElement?.textContent)) === 'Undo', 'email: focus is not on Undo');
  expect(cfg, /10 seconds to undo/.test(await page.locator('[role="status"][data-send-live]').textContent()), 'email: the countdown is not said once');
  await page.waitForTimeout(1200);
  await look(cfg, page, '2-email-countdown');

  // A reload inside the 10 seconds shows the countdown and Undo again, and approves nothing.
  // The server's card is accepted by then.
  await page.goto(page.url().replace(/&card=.*$/, `&card=${encodeURIComponent('{"state":"accepted"}')}`));
  expect(cfg, await seen(at(page, 'held')), 'email: a reload lost the countdown');
  expect(cfg, approves(m) === 1, `email: ${approves(m)} approves after a reload`);
  await page.getByRole('button', { name: 'Undo' }).click();
  expect(cfg, await seen(page.locator('[data-send-hint="note"]', { hasText: 'It didn’t go out. It’s a draft again. The other steps still go ahead.' })), 'email: Undo does not say what stays');
  await seen(send(page));
  expect(cfg, (await page.locator('[data-send-also]').count()) === 0, 'email: Send also sets up is still there after Undo');
  expect(cfg, (await page.getByRole('button', { name: 'Not now' }).count()) === 0, 'email: Not now is still there after Undo');
  expect(cfg, m.calls.some((c) => /\/moments\//.test(c.p)), 'email: the card is not read again after Undo');
  await look(cfg, page, '3-email-undone');
  expect(cfg, ![...m.rows.values()].some((r) => r.state === 'sent' || r.state === 'held'), 'email: something still goes out after Undo');
  expect(cfg, approves(m) === 1, 'email: Undo sent again');
});

const sent = scene('sent', {}, {}, async (cfg, page, m) => {
  await send(page).click();
  expect(cfg, await seen(at(page, 'held')), 'sent: no countdown');
  expect(cfg, await seen(at(page, 'sent'), 15_000), 'sent: never says sent');
  expect(cfg, (await page.getByRole('button', { name: /^(Send|Undo)$/ }).count()) === 0, 'sent: Send or Undo is still there');
  expect(cfg, approves(m) === 1, `sent: ${approves(m)} approves`);
  await look(cfg, page, '4-email-sent');
});

const unknown = scene('unknown', { over: { state: 'unknown', result: 'server words' } }, { state: 'accepted' }, async (cfg, page) => {
  expect(cfg, await seen(at(page, 'unknown'), 6000), 'unknown: not shown');
  expect(cfg, (await page.locator('[role="alert"]').count()) === 1, 'unknown: not exactly one alert');
  await look(cfg, page, '9-unknown');
  await page.getByRole('button', { name: 'Back to draft' }).click();
  expect(cfg, await seen(page.locator('[data-send-hint="check-first"]')), 'unknown: the new draft does not say to check Sent');
  await seen(send(page));
  await look(cfg, page, '10-check-first');
});

const cap = { status: 429, code: 'daily_cap' };
const scenes = [
  [sent], // The one that waits out the real 10 seconds runs beside the others.
  [
    email,
    still('5-invite-draft', { which: 'invite' }, 'draft', { noSend: false, says: ['Birthday dinner', 'Casa do Rio, Alfama', 'Lisbon time'] }),
    refused('6-daily-cap', { refuse: cap }, 'That’s a lot for today'),
    still('7-no-route-email', { over: { route: 'none' } }, 'draft', { says: ['Open in my mail app'] }),
    still('8-no-route-invite', { which: 'invite', over: { route: 'none' } }, 'draft', { says: ['Add to my calendar'] }),
    unknown,
    still('11-failed', { over: { state: 'failed', result: 'server words' } }, 'failed', { card: { state: 'accepted' }, says: ['That didn’t go out', 'Back to draft'] }),
    still('12-expired', { over: { state: 'expired' } }, 'expired', { says: ['Bring it back'] }),
    refused('13-reconnect', { refuse: { status: 409, code: 'reconnect' } }, 'Reconnect Google to send this', { noSend: false }),
    still('14-not-loaded', { down: true }, 'error', { says: ['Try again'] }),
  ],
];

const configs = [
  { name: 'phone-dark', width: 390, theme: 'dark' },
  { name: 'phone-light', width: 390, theme: 'light' },
  { name: 'desktop-dark', width: 1280, theme: 'dark' },
  { name: 'desktop-light', width: 1280, theme: 'light' },
  { name: 'phone-dark-reduced', width: 390, theme: 'dark', reduced: true },
].filter((c) => !process.env.ONLY || c.name.includes(process.env.ONLY));
// Three rows at a time: each has its own page and its own routes, so they can't touch each other.
const rows = configs.flatMap((cfg) => scenes.map((row) => [cfg, row]));
await Promise.all(
  [0, 1, 2].map(async () => {
    for (let next = rows.shift(); next; next = rows.shift()) for (const run of next[1]) await run(next[0]);
  }),
);
await browser.close();
server.close();
fs.rmSync(root, { recursive: true, force: true });
fs.writeFileSync(path.join(out, 'life-send-card.json'), JSON.stringify({ problems }, null, 2));
if (problems.length) {
  console.error(`life-send-card: ${problems.length} problem(s)\n${problems.map((p) => `  - ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`life-send-card: ok (${configs.length} looks, shots in ${out})`);
