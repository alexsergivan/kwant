// away-p1b-move-ui real-app shots (Mira's p1-design names). Not a CI check.
//
//   THEME=dark|light WIDTH=1440|390 DIST=dist CHROMIUM=<chrome> node e2e/move-shots.mjs <kwnt binary> [port] [out dir]
//
// A real kwnt server with a few bots, and this build (DIST) in front of it. The move's 127.0.0.1 routes
// (/api/move/servers, /api/spaces/:id/move/*) are FAKED in the proxy, since the server half is Lin's #1727 and a
// real move needs a second server. /api/spaces gets `moved` / `moved_in` patched in for 07, and /api/routines plus
// one routine's runs are faked so P0's "Ran late" note is there for the tip (02).
//
// 1440 (the Mac app, window.__KWANT_APP__ = 'mac'): 01-menu 02-tip 03-server (inline error) 04-changes 05-moving
// 06-done 10-move-failed 07-after (popover open). 390 (the server's own web app, opened as home-mini.localhost):
// 07-after-390 with the Spaces sheet and the moved-in card.
import { spawn } from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
const pw = await import(process.env.PW_CORE || 'playwright-core');

const [BIN, PORT = '9796', OUT = fs.mkdtempSync(path.join(os.tmpdir(), 'move-shots-'))] = process.argv.slice(2);
if (!BIN || !process.env.DIST) throw new Error('usage: DIST=dist node e2e/move-shots.mjs <kwnt binary> [port] [out dir]');
const THEME = process.env.THEME === 'light' ? 'light' : 'dark';
const WIDTH = Number(process.env.WIDTH || 1440);
const PHONE = WIDTH < 600;
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(OUT, { recursive: true });

// ---------- a real server, with bots ----------
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'move-shots-home-'));
const dataDir = path.join(home, '.kwnt');
const srv = spawn(BIN, ['serve', '--host', '127.0.0.1', '--port', PORT, '--no-laya', '--data-dir', dataDir], {
  env: { ...process.env, HOME: home, RUST_LOG: 'warn' },
  stdio: ['ignore', fs.openSync(path.join(home, 'serve.log'), 'w'), 'inherit'],
});
const stop = () => { try { srv.kill('SIGTERM'); } catch {} };
process.on('exit', stop);
let token = '';
for (let i = 0; i < 120 && !token; i++) {
  await sleep(500);
  try {
    await fetch(`${BASE}/api/kwants`);
    token = fs.readFileSync(path.join(dataDir, 'api-token'), 'utf8').trim();
  } catch {}
}
if (!token) throw new Error('kwnt serve did not start');
const api = async (method, p, body) => {
  const r = await fetch(BASE + p, { method, headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
  const t = await r.text();
  if (!r.ok) throw new Error(`${method} ${p}: ${r.status} ${t.slice(0, 200)}`);
  return t ? JSON.parse(t) : null;
};
const bot = async (name, sprite) =>
  (await api('POST', '/api/kwants', { name, title: 'Shop helper', persona_prompt: `You are ${name}, invented for a test.`, soul: '', avatar_sprite: sprite, driver_type: 'cli', preferred_model: 'claude' })).id;
const fay = await bot('Fay', 'architect');
const gus = await bot('Gus', 'architect');
await bot('Ann', 'architect');
await bot('Ben', 'architect');
const spaceList = await api('GET', '/api/spaces').then((j) => (Array.isArray(j) ? j : j?.spaces ?? []));
const SPACE = spaceList[0];
if (!SPACE) throw new Error('no space');
const SPACE_NAME = 'Trailhead Outfitters';

// ---------- the faked move ----------
const ago = (m) => new Date(Date.now() - m * 60000).toISOString();
const HOME_MINI = { id: 'srv-home-mini', url: 'https://home-mini.example.net', name: 'home-mini', version: '0.12.0', reachable: true, signed_in: true, added_at: ago(3000), last_ok_at: ago(1) };
const COUNTS = { bots: 7, threads: 214, messages: 3120, memories: 86, routines: 5, skills: 4, teams: 2, channels: 3, files: 312, file_bytes: 240_000_000 };
const st = {
  servers: [HOME_MINI],
  status: { state: 'none', move_id: null, server: null, started_at: null, waiting_for: [], rows_sent: false, files_done_bytes: 0, files_total_bytes: 0, counts: null, server_space_id: null, error: null },
  moved: null,
  movedIn: null,
};
const statusAt = (o) => ({ ...st.status, server: { id: HOME_MINI.id, name: HOME_MINI.name, url: HOME_MINI.url }, move_id: 'mv-1', started_at: ago(1), ...o });
const preview = () => ({
  header: {
    format: 1,
    kwant_version: '0.12.0',
    source: { space_id: SPACE.id, name: SPACE_NAME, icon: '⛺', color: null },
    counts: COUNTS,
    left_behind: {
      keys: [{ kind: 'llm', name: 'OpenAI API key' }, { kind: 'mcp', name: 'Shopify' }],
      tables: { llm_profiles: 1, mcp_servers: 1 },
      folders: [{ path: '~/Documents/Trailhead', why: 'a folder on this Mac' }],
      files: [],
    },
  },
  server: HOME_MINI,
  problems: [],
  running: [],
});
const send = (res, code, body) => {
  const out = body === undefined ? '' : JSON.stringify(body);
  res.writeHead(code, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(out) });
  res.end(out);
};
const readBody = (req) => new Promise((r) => { const c = []; req.on('data', (d) => c.push(d)); req.on('end', () => r(Buffer.concat(c).toString())); });
/** Fully faked routes: true when answered. */
async function moveRoute(req, res, url) {
  const p = url.pathname;
  if (p === '/api/move/servers') {
    if (req.method === 'GET') return send(res, 200, { servers: st.servers }), true;
    if (req.method === 'POST') {
      await readBody(req);
      return send(res, 400, { code: 'link_used', error: 'That sign-in link was already used.' }), true;
    }
  }
  const m = /^\/api\/spaces\/[^/]+\/move\/(preview|start|now|stop|status)$/.exec(p);
  if (!m) return false;
  if (m[1] === 'status') return send(res, 200, st.status), true;
  if (m[1] === 'preview') return send(res, 200, preview()), true;
  if (m[1] === 'start') {
    await readBody(req);
    st.status = statusAt({ state: 'uploading', rows_sent: true, files_done_bytes: 140_000_000, files_total_bytes: 240_000_000, started_at: ago(0.5) });
    return send(res, 200, { move_id: 'mv-1' }), true;
  }
  await readBody(req);
  return send(res, 200, {}), true;
}
const nineToday = (() => { const d = new Date(); d.setHours(9, 0, 0, 0); return d; })();
const ROUTINES = [
  { id: 'rt-digest', kwant_id: fay, channel_id: null, name: 'Morning digest', instructions: 'Sum up yesterday.', schedule: { kind: 'daily', time: '09:00' }, schedule_text: 'every day at 09:00', enabled: true, next_run_at: new Date(nineToday.getTime() + 86400000).toISOString(), last_run_at: ago(40), last_status: 'done', created_at: ago(9000) },
  { id: 'rt-stock', kwant_id: gus, channel_id: null, name: 'Stock check', instructions: 'Count the tents.', schedule: { kind: 'weekdays', time: '18:00' }, schedule_text: 'weekdays at 18:00', enabled: true, next_run_at: new Date(nineToday.getTime() + 9 * 3600000).toISOString(), last_run_at: ago(900), last_status: 'done', created_at: ago(9000) },
];
const run = (id, startedMin, note) => ({ id, routine_id: 'rt-digest', trigger: 'schedule', started_at: ago(startedMin), ended_at: ago(startedMin - 1), status: 'done', error: null, message_id: null, note });
const fakes = {
  '/api/spaces': (j) => {
    const list = Array.isArray(j) ? j : j?.spaces ?? [];
    const out = list.map((sp) => (sp.id === SPACE.id ? { ...sp, name: SPACE_NAME, moved: st.moved, moved_in: st.movedIn } : sp));
    return Array.isArray(j) ? out : { ...(j || {}), spaces: out };
  },
  '/api/routines': () => ROUTINES,
  '/api/routines/rt-digest/runs': () => [run('run-3', 40, "Ran late: kwant wasn't running at 9:00 (this computer was off or kwant was closed)."), run('run-2', 1480, null), run('run-1', 2920, null)],
  '/api/routines/rt-stock/runs': () => [],
};

// ---------- DIST in front of the binary ----------
const dist = path.resolve(process.env.DIST);
const types = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.png': 'image/png', '.json': 'application/json', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json', '.wasm': 'application/wasm' };
const appPort = Number(PORT) + 1;
const proxy = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x');
  if (req.url.startsWith('/api')) {
    if (await moveRoute(req, res, url)) return;
    const headers = { ...req.headers, host: `127.0.0.1:${PORT}` };
    const up = http.request({ host: '127.0.0.1', port: PORT, path: req.url, method: req.method, headers }, (r) => {
      const fn = req.method === 'GET' ? fakes[url.pathname] : null;
      if (fn) {
        const chunks = [];
        r.on('data', (c) => chunks.push(c));
        r.on('end', () => {
          let j = null;
          try { j = JSON.parse(Buffer.concat(chunks).toString()); } catch {}
          send(res, 200, fn(j));
        });
        return;
      }
      res.writeHead(r.statusCode, r.headers);
      res.flushHeaders();
      r.pipe(res);
    });
    up.on('error', () => res.writeHead(502).end());
    return req.pipe(up);
  }
  const rel = decodeURIComponent(url.pathname).replace(/^\/+/, '');
  let f = path.join(dist, rel);
  if (!f.startsWith(dist) || !rel || !fs.existsSync(f) || fs.statSync(f).isDirectory()) f = path.join(dist, 'index.html');
  res.writeHead(200, { 'Content-Type': types[path.extname(f)] || 'application/octet-stream' });
  fs.createReadStream(f).pipe(res);
});
proxy.on('upgrade', (req, sock, head) => {
  const up = net.connect(Number(PORT), '127.0.0.1', () => {
    const h = { ...req.headers, host: `127.0.0.1:${PORT}` };
    up.write(`${req.method} ${req.url} HTTP/1.1\r\n${Object.entries(h).map(([k, v]) => `${k}: ${v}`).join('\r\n')}\r\n\r\n`);
    up.write(head);
    sock.pipe(up).pipe(sock);
  });
  up.on('error', () => sock.destroy());
  sock.on('error', () => up.destroy());
});
await new Promise((r) => proxy.listen(appPort, '127.0.0.1', r));
process.on('exit', () => proxy.close());
// The phone shot is the server's own web app: a host whose short name is home-mini (Chromium sends *.localhost to loopback).
const APP = PHONE ? `http://home-mini.localhost:${appPort}` : `http://127.0.0.1:${appPort}`;

// ---------- the browser ----------
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const ctx = await browser.newContext({ viewport: { width: WIDTH, height: PHONE ? 844 : 900 }, colorScheme: THEME, serviceWorkers: 'block', deviceScaleFactor: 1 });
await ctx.addInitScript((mac) => {
  try {
    localStorage.setItem('kwant:whatsnew:seen', '9.9.9');
    localStorage.setItem('kwnt.installTip.dismissed', '1');
  } catch {}
  if (mac) window.__KWANT_APP__ = 'mac';
}, !PHONE);
const page = await ctx.newPage();
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));

const shot = async (id) => {
  await page.waitForTimeout(900);
  const f = path.join(OUT, `${id}-${WIDTH}-${THEME}.png`);
  await page.screenshot({ path: f });
  console.log(`saved ${f}`);
};
const dialog = () => page.locator('[aria-labelledby="move-title"]');
const ready = async () => {
  await page.waitForTimeout(1200);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 800 }).catch(() => {});
  await page.getByText('Fay', { exact: true }).first().waitFor({ timeout: 15000 });
  await page.waitForTimeout(1500);
};
const openMove = async () => {
  await page.locator('[data-space-toggle]').first().click();
  await page.locator('[data-space-move]').click();
  await dialog().waitFor({ timeout: 5000 });
};

let code = 0;
try {
  if (PHONE) {
    st.movedIn = { moved_at: ago(60), source_version: '0.12.0' };
    await page.goto(`${APP}/?theme=${THEME}`);
    await page.waitForTimeout(3000);
    await page.getByRole('button', { name: 'Got it' }).click({ timeout: 800 }).catch(() => {});
    // the phone opens in #general: back to the Chats list, whose header is the space switcher
    if (!(await page.locator('[data-space-toggle]').first().isVisible().catch(() => false))) await page.getByRole('button', { name: /back/i }).first().click();
    await page.locator('[data-space-toggle]').first().click();
    await page.locator('[data-moved-in-card]').waitFor({ timeout: 5000 });
    await shot('07-after');
  } else {
    await page.goto(`${APP}/?theme=${THEME}`);
    await ready();
    // 01: the space menu with the move row
    await page.locator('[data-space-toggle]').first().click();
    await page.locator('[data-space-move]').waitFor();
    await page.locator('[data-space-move]').hover();
    await shot('01-menu');
    await page.keyboard.press('Escape');
    // 02: Routines, Morning digest's History with the tip under the "Ran late" run
    await page.getByRole('button', { name: /^Routines/ }).first().click();
    await page.getByText('Morning digest').first().waitFor({ timeout: 8000 });
    await page.getByRole('button', { name: /History/ }).first().click().catch((e) => console.log(`history: ${e.message.split('\n')[0]}`));
    await page.locator('[data-move-tip]').waitFor({ timeout: 5000 });
    await shot('02-tip');
    // 03: the tip's button opens the dialog over Settings; Add a server, a spent link, its inline error
    await page.locator('[data-move-tip]').getByRole('button', { name: /Keep it running on a server/ }).click();
    await dialog().waitFor({ timeout: 5000 });
    await dialog().getByRole('radio', { name: /Add a server/ }).click();
    await page.locator('#move-link').fill('https://kwant.example.com/#kwnt_token=7Q4K-M2XD-PL9W');
    await dialog().getByRole('button', { name: /Continue/ }).click();
    await page.waitForTimeout(600);
    await shot('03-server');
    // 04: home-mini, what changes
    await dialog().getByRole('radio', { name: /home-mini/ }).click();
    await dialog().getByRole('button', { name: /Continue/ }).click();
    await page.locator('[data-move-start]').waitFor({ timeout: 5000 });
    await shot('04-changes');
    // 05: moving, files halfway
    await page.locator('[data-move-start]').click();
    await page.locator('[data-move-stop]').waitFor({ timeout: 5000 });
    await shot('05-moving');
    // 10: the move failed (server stopped answering mid-files)
    st.status = statusAt({ state: 'failed', rows_sent: true, files_done_bytes: 140_000_000, files_total_bytes: 240_000_000, error: { code: 'unreachable', error: 'home-mini stopped answering.', at: 'uploading', files_done_bytes: 140_000_000, files_total_bytes: 240_000_000 } });
    await page.locator('[data-move-retry]').waitFor({ timeout: 5000 });
    await shot('10-move-failed');
    // 06: try again, then done with the earned holo "Checked"
    st.status = statusAt({ state: 'uploading', rows_sent: true, files_done_bytes: 200_000_000, files_total_bytes: 240_000_000 });
    await page.locator('[data-move-retry]').click();
    await page.locator('[data-move-stop]').waitFor({ timeout: 5000 });
    st.status = statusAt({ state: 'done', rows_sent: true, files_done_bytes: 240_000_000, files_total_bytes: 240_000_000, counts: COUNTS, server_space_id: 'sp-remote' });
    await page.locator('[data-move-open]').waitFor({ timeout: 5000 });
    await page.waitForTimeout(800);
    await shot('06-done');
    // 07: afterwards, the place line and its details open
    st.moved = { server_url: HOME_MINI.url, server_space_id: 'sp-remote', moved_at: ago(2) };
    st.status = { ...st.status, state: 'none', move_id: null };
    await page.goto(`${APP}/?theme=${THEME}`);
    await ready();
    await page.locator('[data-place-line]').click();
    await page.locator('[data-place-details]').waitFor({ timeout: 5000 });
    await shot('07-after');
  }
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
} catch (e) {
  console.log(`FAILED: ${e.message}`);
  await page.screenshot({ path: path.join(OUT, `FAILED-${WIDTH}-${THEME}.png`) }).catch(() => {});
  code = 1;
} finally {
  await browser.close();
  stop();
}
process.exit(code);
