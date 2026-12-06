// new-look-shell (B1) before/after shots: the shell at 1440 and 390, one theme per run. Not a CI check.
//
//   THEME=dark|light WIDTH=1440|390 TAG=before|after DIST=dist node e2e/shell-shots.mjs <kwnt binary> [port] [out dir]
//
// Seeds 5 bots, a team of 3 (Kitchen) and a #launch channel, then saves <screen>-<tag>-<theme>-<width>.png.
//
// STATES=1 (Mira's M5, needs DIST): B1's live states instead, saved as states-<tag>-<theme>-<width>-<a..f>.png. The attention
// list (/api/away), the inbox count (/api/inbox), the running turns (/api/turns) and a second space's unread count
// (/api/spaces) are FAKED in the DIST proxy on top of the real server's answers: Pike asks, Moss is stuck, Fern
// finished, Ash is working in #launch, and the second space has unseen activity.
import { spawn } from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
const pw = await import(process.env.PW_CORE || 'playwright-core');

const [BIN, PORT = '9696', OUT = fs.mkdtempSync(path.join(os.tmpdir(), 'shell-shots-'))] = process.argv.slice(2);
if (!BIN) throw new Error('usage: node e2e/shell-shots.mjs <kwnt binary> [port] [out dir]');
const THEME = process.env.THEME === 'light' ? 'light' : 'dark';
const WIDTH = Number(process.env.WIDTH || 1440);
const TAG = process.env.TAG || 'after';
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(OUT, { recursive: true });

// ---------- a real server, with a team and two bots ----------
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'shell-shots-home-'));
const dataDir = path.join(home, '.kwnt');
const srv = spawn(BIN, ['serve', '--host', '127.0.0.1', '--port', PORT, '--no-laya', '--data-dir', dataDir], {
  env: { ...process.env, HOME: home, RUST_LOG: 'warn' },
  stdio: ['ignore', fs.openSync(path.join(OUT, 'serve.log'), 'w'), 'inherit'],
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
const bot = async (name) =>
  (await api('POST', '/api/kwants', { name, title: 'Tester', persona_prompt: `You are ${name}, invented for a test.`, soul: '', avatar_sprite: 'architect', driver_type: 'cli', preferred_model: 'claude' })).id;
const wren = await bot('Wren');
const pike = await bot('Pike');
const moss = await bot('Moss');
const fern = await bot('Fern');
const ash = await bot('Ash the long-named researcher');
const folder = path.join(home, 'kitchen');
fs.mkdirSync(folder, { recursive: true });
const team = await api('POST', '/api/teams', { name: 'Kitchen', description: 'Test team', icon: null, lead_kwant_id: wren, member_kwants: [wren, pike, moss], workspace_path: folder });
// Dev mode on, with a (made-up) repo linked to the team, so the Dev desk opens.
const spaces = await api('GET', '/api/spaces').catch(() => null);
const spaceList = Array.isArray(spaces) ? spaces : spaces?.spaces ?? [];
for (const sp of spaceList) {
  const at = `/api/spaces/${encodeURIComponent(sp.id)}/dev_mode`;
  await api('PUT', at, { on: true }).catch((e) => console.log(`dev mode: ${e.message}`));
  await api('PUT', at, { repo: 'example/kitchen', team: team?.id ?? null }).catch((e) => console.log(`dev repo: ${e.message}`));
}

// ---------- DIST: this build in front of the binary's API ----------
const fakes = {};
let APP = BASE;
if (process.env.DIST) {
  const dist = path.resolve(process.env.DIST);
  const types = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.png': 'image/png', '.json': 'application/json', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json', '.wasm': 'application/wasm' };
  const appPort = Number(PORT) + 1;
  const proxy = http.createServer((req, res) => {
    if (req.url.startsWith('/api')) {
      const up = http.request({ host: '127.0.0.1', port: PORT, path: req.url, method: req.method, headers: req.headers }, (r) => {
        // STATES=1: a faked answer on top of the real one (see fakeStates)
        const fn = req.method === 'GET' ? fakes[new URL(req.url, 'http://x').pathname] : null;
        if (fn) {
          const chunks = [];
          r.on('data', (c) => chunks.push(c));
          r.on('end', () => {
            let j = null;
            try { j = JSON.parse(Buffer.concat(chunks).toString()); } catch {}
            const out = JSON.stringify(fn(j));
            const h = { ...r.headers };
            delete h['content-length']; delete h['content-encoding']; delete h['transfer-encoding'];
            res.writeHead(r.statusCode, { ...h, 'content-length': Buffer.byteLength(out) });
            res.end(out);
          });
          return;
        }
        res.writeHead(r.statusCode, r.headers);
        // An event stream sends nothing until something happens: send its headers now, so the app's onopen runs
        res.flushHeaders();
        r.pipe(res);
      });
      up.on('error', () => res.writeHead(502).end());
      return req.pipe(up);
    }
    const rel = decodeURIComponent(new URL(req.url, 'http://x').pathname).replace(/^\/+/, '');
    let f = path.join(dist, rel);
    if (!f.startsWith(dist) || !rel || !fs.existsSync(f) || fs.statSync(f).isDirectory()) f = path.join(dist, 'index.html');
    res.writeHead(200, { 'Content-Type': types[path.extname(f)] || 'application/octet-stream' });
    fs.createReadStream(f).pipe(res);
  });
  proxy.on('upgrade', (req, sock, head) => {
    const up = net.connect(Number(PORT), '127.0.0.1', () => {
      up.write(`${req.method} ${req.url} HTTP/1.1\r\n${Object.entries(req.headers).map(([k, v]) => `${k}: ${v}`).join('\r\n')}\r\n\r\n`);
      up.write(head);
      sock.pipe(up).pipe(sock);
    });
    up.on('error', () => sock.destroy());
    sock.on('error', () => up.destroy());
  });
  await new Promise((r) => proxy.listen(appPort, '127.0.0.1', r));
  process.on('exit', () => proxy.close());
  APP = `http://127.0.0.1:${appPort}`;
}

// ---------- the browser ----------
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const ctx = await browser.newContext({ viewport: { width: WIDTH, height: WIDTH < 600 ? 844 : 900 }, colorScheme: THEME, serviceWorkers: 'block' });
await ctx.addInitScript(() => {
  try {
    localStorage.setItem('kwant:whatsnew:seen', '9.9.9');
    localStorage.setItem('kwnt.installTip.dismissed', '1');
  } catch {}
});
const page = await ctx.newPage();
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
if (process.env.DEBUG) page.on('request', (r) => r.url().includes('/api/') && console.log('req', r.method(), r.url().split('/api')[1].slice(0, 80)));

const shot = async (id) => {
  await page.waitForTimeout(800);
  const f = path.join(OUT, `${id}-${TAG}-${THEME}-${WIDTH}.png`);
  await page.screenshot({ path: f });
  console.log(`saved ${f}`);
};
const ago = (m) => new Date(Date.now() - m * 60000).toISOString();
const item = (o) => ({ summary: '', status: 'open', link: { thread_id: null, channel_id: null, direct_kwant_id: o.kwant_id }, ...o });
const fake = { asks: true };
const patch = (p, fn) => { fakes[p] = fn; };
async function fakeStates() {
  const side = await api('POST', '/api/spaces', { name: 'Side projects', icon: '🧪', color: '#22c55e' }).catch((e) => console.log(`space2: ${e.message}`));
  const chans = await api('GET', '/api/channels').catch(() => []);
  const launch = (Array.isArray(chans) ? chans : chans?.channels ?? []).find((c) => c.name === 'launch');
  patch('/api/away', (j) => ({ ...(j || {}), since: ago(60), last_seen: null, now: ago(0), stuck_after_minutes: 30,
    waiting: fake.asks ? [item({ kind: 'question', id: 'q-pike', kwant_id: pike, kwant_name: 'Pike', title: 'Which logo goes to the printer, the bold one or the quiet one?', choices: ['Bold', 'Quiet'], timestamp: ago(12) })] : [],
    failed: fake.asks ? [item({ kind: 'delegation', id: 'f-moss', kwant_id: moss, kwant_name: 'Moss', title: 'Build crashed', status: 'failed', timestamp: ago(30) })] : [],
    finished: [item({ kind: 'delegation', id: 'd-fern', kwant_id: fern, kwant_name: 'Fern', title: 'Report ready', status: 'done', timestamp: ago(5) })],
    unseen: fake.asks ? { waiting: 1, failed: 1, finished: 1, total: 3 } : { waiting: 0, failed: 0, finished: 1, total: 1 } }));
  patch('/api/inbox', (j) => ({ ...(j || {}), counts: { ...((j || {}).counts || {}), badge: fake.asks ? 3 : 1 } }));
  patch('/api/turns', (j) => ({ ...(j || {}), turns: [{ turn_id: 'turn-ash', kwant_id: ash, context_id: launch?.id ?? '', thread_id: null, state: 'running', since: ago(2) }] }));
  patch('/api/spaces', (j) => {
    const list = Array.isArray(j) ? j : j?.spaces ?? [];
    const out = list.map((sp) => (sp.id === side?.id ? { ...sp, counts: { ...(sp.counts || {}), unread: 3 } } : sp));
    return Array.isArray(j) ? out : { ...(j || {}), spaces: out };
  });
}
async function states() {
  const sb = page.locator('[data-kw-sidebar]').first();
  if (WIDTH < 600) {
    await shot('states-chats');
    await page.getByRole('button', { name: /^Bots/ }).or(page.getByRole('tab', { name: /^Bots/ })).first().click({ timeout: 3000 }).catch((e) => console.log(`bots tab: ${e.message.split('\n')[0]}`));
    await shot('states-bots');
    return;
  }
  // (a) the Needs you count, calm (only a finished report) then amber (a real ask)
  fake.asks = false;
  await page.reload(); await page.getByText('Wren', { exact: true }).first().waitFor({ timeout: 10000 }); await page.waitForTimeout(Number(process.env.SETTLE || 4000));
  await shot('states-a-calm');
  fake.asks = true;
  await page.reload(); await page.getByText('Wren', { exact: true }).first().waitFor({ timeout: 10000 }); await page.waitForTimeout(Number(process.env.SETTLE || 4000));
  await shot('states-a-amber');
  // (b) Pike's ask row with its tooltip, opened by keyboard focus; (c) Moss stuck, Ash working; (d) Kitchen's rollup
  await page.locator('[data-bot-row]').filter({ hasText: 'Pike' }).first().locator('button').first().focus().catch((e) => console.log(`focus pike: ${e.message.split('\n')[0]}`));
  await shot('states-bcd');
  await page.locator('body').click({ position: { x: 900, y: 450 } }).catch(() => {});
  // (e) the second space's rail dot: shown on the rail in every shot above; hover it for its title
  await page.locator('[data-rail-dot]').first().locator('..').hover().catch((e) => console.log(`rail: ${e.message.split('\n')[0]}`));
  await shot('states-e');
  // (f) the sidebar at its narrowest and widest, the handle focused
  const grip = page.locator('[data-sidebar-resize]');
  await grip.focus();
  await page.keyboard.press('Home');
  await shot('states-f-216');
  await page.keyboard.press('End');
  await shot('states-f-420');
  await page.keyboard.press('Home');
  await page.keyboard.press('End');
  await grip.dblclick();
  void sb;
}
const q = `?theme=${THEME}`;
let code = 0;
try {
  await api('POST', '/api/channels', { name: 'launch', description: 'Launch day', lead_kwant_id: wren, member_kwants: [wren, pike], routing_mode: 'auto' }).catch((e) => console.log(`channel: ${e.message}`));
  if (process.env.STATES) await fakeStates();
  await page.goto(`${APP}/${q}`);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 1000 }).catch(() => {});
  await page.getByText('Wren', { exact: true }).first().waitFor({ timeout: 10000 });
  if (process.env.STATES) {
    await states();
  } else {
  await shot('shell');
  if (WIDTH >= 600) {
    const plus = page.locator('[data-new-menu-opener]').first();
    if (await plus.isVisible().catch(() => false)) {
      await plus.click();
      await shot('newmenu');
      await page.keyboard.press('Escape');
    }
  } else {
    await page.getByRole('button', { name: /^Bots/ }).or(page.getByRole('tab', { name: /^Bots/ })).first().click({ timeout: 3000 }).catch((e) => console.log(`bots tab: ${e.message.split('\n')[0]}`));
    await shot('bots');
  }
  }
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
} catch (e) {
  console.log(`FAILED: ${e.message}`);
  code = 1;
} finally {
  await browser.close();
  stop();
}
process.exit(code);
