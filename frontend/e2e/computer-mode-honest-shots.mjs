// computer-mode-honest (#1799) design-recheck shots for Mira: the Settings card in the VM-default,
// Docker-missing state (fix 1: keyboard reachable; fix 2: command copyable outside the disabled button).
// Fakes GET /api/settings/computer so the state doesn't depend on whether this host has Docker.
// Not a CI check.
//
//   WIDTH=390|1440 node e2e/computer-mode-honest-shots.mjs <kwnt binary> <dist dir> [port] [out dir]
import { spawn } from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
const pw = await import(process.env.PW_CORE || 'playwright-core');

const [BIN, DIST, PORT = '9697', OUT = fs.mkdtempSync(path.join(os.tmpdir(), 'cmh-shots-'))] = process.argv.slice(2);
if (!BIN || !DIST) throw new Error('usage: node e2e/computer-mode-honest-shots.mjs <kwnt binary> <dist dir> [port] [out dir]');
const WIDTH = Number(process.env.WIDTH || 1440);
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(OUT, { recursive: true });

const LINUX_DOCKER_REASON =
  'Docker is not installed or not running. Docker is optional: only VM mode (a browser of its own for each bot) ' +
  'needs it, and Local mode works without it. To use VM mode, install Docker: curl -fsSL https://get.docker.com | ' +
  'sudo sh && sudo usermod -aG docker $USER   (then log in again), or set KWNT_BROWSER_CDP_URL to a private Chromium';

const computerSettings = {
  mode: 'vm',
  available: { local: true, vm: false },
  reasons: { local: null, vm: LINUX_DOCKER_REASON },
  window: { visible: false, available: false, reason: null },
  isolates: ['browser', 'kwnt_shell'],
  claudeVm: null,
};

// ---------- a real server, one bot (Settings doesn't need more) ----------
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'cmh-shots-home-'));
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
await api('POST', '/api/kwants', { name: 'Wren', title: 'Tester', persona_prompt: 'You are Wren, invented for a test.', soul: '', avatar_sprite: 'architect', driver_type: 'cli', preferred_model: 'claude' });

// ---------- DIST: this build in front of the binary's API, with /api/settings/computer faked ----------
const dist = path.resolve(DIST);
const types = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.png': 'image/png', '.json': 'application/json', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json', '.wasm': 'application/wasm' };
const appPort = Number(PORT) + 1;
const proxy = http.createServer((req, res) => {
  if (new URL(req.url, 'http://x').pathname === '/api/settings/computer' && req.method === 'GET') {
    const out = JSON.stringify(computerSettings);
    res.writeHead(200, { 'Content-Type': 'application/json', 'content-length': Buffer.byteLength(out) });
    res.end(out);
    return;
  }
  if (req.url.startsWith('/api')) {
    const up = http.request({ host: '127.0.0.1', port: PORT, path: req.url, method: req.method, headers: req.headers }, (r) => {
      res.writeHead(r.statusCode, r.headers);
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
const APP = `http://127.0.0.1:${appPort}`;

// ---------- the browser ----------
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const ctx = await browser.newContext({ viewport: { width: WIDTH, height: WIDTH < 600 ? 844 : 900 }, colorScheme: 'dark', serviceWorkers: 'block' });
await ctx.addInitScript(() => {
  try {
    localStorage.setItem('kwant:whatsnew:seen', '9.9.9');
    localStorage.setItem('kwnt.installTip.dismissed', '1');
  } catch {}
});
const page = await ctx.newPage();
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
page.on('console', (m) => m.type() === 'error' && pageErrors.push(m.text().slice(0, 600)));

let code = 0;
try {
  await page.goto(`${APP}/?theme=dark`);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 1000 }).catch(() => {});
  if (WIDTH < 600) {
    // Phone layout: this fresh space opens straight into team setup; back out to chat, then
    // Settings lives in the bottom "More" tab, not the sidebar (which is off-canvas here).
    await page.getByRole('button', { name: 'Back to chats' }).click({ timeout: 10000 }).catch(() => {});
    await page.getByRole('button', { name: 'More' }).click({ timeout: 10000 });
    await page.getByRole('button', { name: 'Settings', exact: true }).click({ timeout: 10000 });
  } else {
    await page.getByRole('button', { name: 'Settings for My space' }).first().click({ timeout: 10000 });
    // The computer-mode card lives under the app-wide "All spaces" settings scope, not "This space".
    await page.locator('[data-settings-scope="app"]').click({ timeout: 10000 });
  }
  await page.waitForSelector('#computer-mode-label', { timeout: 10000 });
  await page.locator('#computer-mode-label').scrollIntoViewIfNeeded();
  await page.waitForTimeout(400);
  const f = path.join(OUT, `computer-mode-honest-vm-no-docker-dark-${WIDTH}.png`);
  await page.screenshot({ path: f });
  console.log(`saved ${f}`);
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
} catch (e) {
  console.log(`FAILED: ${e.message.split('\n')[0]}`);
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
  await page.screenshot({ path: path.join(OUT, `FAILED-${WIDTH}.png`) }).catch(() => {});
  code = 1;
} finally {
  await browser.close();
  stop();
}
process.exit(code);
