// new-look-monitor (B2a) shots: the "N working · View" pill and its popover at 1440 and 390, one theme per run.
// Not a CI check. Built on e2e/shell-shots.mjs (B1).
//
//   THEME=dark|light WIDTH=1440|390 TAG=after DIST=dist node e2e/monitor-shots.mjs <kwnt binary> [port] [out dir]
//
// Seeds 5 bots, a team of 3 (Kitchen) and a #launch channel. The running turns (/api/turns) and the attention list
// (/api/away) are FAKED in the DIST proxy on top of the real server's answers: Pike asks (so it is never in the
// monitor), Moss is stuck, and 0, 1 or 3 of Ash (#launch), Wren (direct chat) and Fern (a side task) are working.
// Stop is the real request to the real server.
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
const fake = { working: 0 };
const patch = (p, fn) => { fakes[p] = fn; };
let spaceId = '';
async function fakeStates() {
  const chans = await api('GET', '/api/channels').catch(() => []);
  const launch = (Array.isArray(chans) ? chans : chans?.channels ?? []).find((c) => c.name === 'launch');
  spaceId = spaceList[0]?.id ?? '';
  patch('/api/away', (j) => ({ ...(j || {}), since: ago(60), last_seen: null, now: ago(0), stuck_after_minutes: 30,
    waiting: [item({ kind: 'question', id: 'q-pike', kwant_id: pike, kwant_name: 'Pike', title: 'Which logo goes to the printer, the bold one or the quiet one?', choices: ['Bold', 'Quiet'], timestamp: ago(12) })],
    failed: [item({ kind: 'delegation', id: 'f-moss', kwant_id: moss, kwant_name: 'Moss', title: 'Build crashed', status: 'failed', timestamp: ago(30) })],
    finished: [],
    unseen: { waiting: 1, failed: 1, finished: 0, total: 2 } }));
  patch('/api/inbox', (j) => ({ ...(j || {}), counts: { ...((j || {}).counts || {}), badge: 2 } }));
  const all = [
    { turn_id: 'turn-ash', kwant_id: ash, context_id: launch?.id ?? '', thread_id: null, state: 'running', since: ago(2.7) },
    { turn_id: 'turn-wren', kwant_id: wren, context_id: wren, thread_id: null, state: 'running', since: ago(0.7) },
    { turn_id: 'turn-fern', kwant_id: fern, context_id: fern, thread_id: 'th-fern', state: 'running', since: ago(6.2) },
  ];
  patch('/api/turns', (j) => ({ ...(j || {}), turns: all.slice(0, fake.working) }));
}
const ready = async () => {
  await page.locator('[data-chat-header]').or(page.getByText('Channels', { exact: true })).filter({ visible: true }).first().waitFor({ timeout: 15000 });
  await page.waitForTimeout(Number(process.env.SETTLE || 3000));
};
const reloadWith = async (n) => {
  fake.working = n;
  await page.reload();
  await ready();
};
const openWren = async () => {
  await page.locator('[data-bot-row]').filter({ hasText: 'Wren' }).first().locator('button').first().click({ timeout: 4000 }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
  await page.waitForTimeout(800);
};
async function states() {
  if (WIDTH < 600) {
    // The phone: no pill (B3 puts it in the top bar); the Chats tab lists the same working bots.
    await reloadWith(3);
    const head = page.locator('[data-chat-header]').filter({ visible: true });
    if (await head.count()) await head.locator('button').first().click();
    await page.getByText('Channels', { exact: true }).filter({ visible: true }).first().waitFor({ timeout: 5000 }).catch(() => console.log('no chats list'));
    await page.getByText(/^Working/).filter({ visible: true }).first().scrollIntoViewIfNeeded({ timeout: 4000 }).catch((e) => console.log(`no Working section: ${e.message.split('\n')[0]}`));
    await shot('monitor-phone-chats');
    await page.getByText('Wren', { exact: true }).filter({ visible: true }).last().click({ timeout: 4000, force: true }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
    await page.waitForTimeout(800);
    await shot('monitor-phone-chat');
    return;
  }
  for (const n of [0, 1, 3]) {
    await reloadWith(n);
    await openWren();
    await shot(`monitor-pill-${n}`);
  }
  const pill = page.locator('[data-monitor-pill]');
  await pill.click();
  await shot('monitor-open');
  // Keyboard: Tab from Open to Stop on the first row, so the focus ring shows; then press it
  await page.keyboard.press('Tab');
  await shot('monitor-focus-stop');
  // The header stacks above the message list, or the list takes the popover's clicks (fixed in ChatView: relative z-20)
  const hit = await page.evaluate(() => {
    const b = document.querySelector('[data-monitor-stop]').getBoundingClientRect();
    return !!document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.closest('[data-monitor-popover]');
  });
  console.log(`Stop takes the click: ${hit}`);
  if (!hit) throw new Error('the popover does not take the click');
  await page.locator('[data-monitor-stop]').first().click();
  await page.waitForTimeout(600);
  await shot('monitor-stop-pressed');
  await page.keyboard.press('Escape');
  // Mira R2-1: the team rollup on its own line, at the narrowest sidebar and at 240
  await reloadWith(1);
  const grip = page.locator('[data-sidebar-resize]');
  await grip.focus();
  await page.keyboard.press('Home');
  await shot('rollup-216');
  // Mira R2-2: + New with focus on a template row, the sidebar at 240 px
  if (spaceId) {
    await page.evaluate((k) => localStorage.setItem(k, '240'), `kw.sidebar.width.${spaceId}`);
    await page.reload();
    await ready();
  }
  // Open it from the keyboard and arrow to the first template row (Bot, Team, Channel, then the templates), so the
  // focus ring is the keyboard one
  const plus = page.locator('[data-new-menu-opener]').first();
  await plus.focus();
  await page.keyboard.press('ArrowDown');
  for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowDown');
  const on = await page.evaluate(() => document.activeElement?.getAttribute('data-new-item'));
  console.log(`focused: ${on}`);
  const box = await page.locator('[data-new-menu]').boundingBox();
  const side = await page.locator('[data-sidebar-resize]').boundingBox().catch(() => null);
  console.log(`menu x=${box?.x} w=${box?.width}; grip x=${side?.x}`);
  await shot('newmenu-template-240');
  await page.keyboard.press('Escape');
  if (spaceId) await page.evaluate((k) => localStorage.removeItem(k), `kw.sidebar.width.${spaceId}`);
}
const q = `?theme=${THEME}`;
let code = 0;
try {
  await api('POST', '/api/channels', { name: 'launch', description: 'Launch day', lead_kwant_id: wren, member_kwants: [wren, pike], routing_mode: 'auto' }).catch((e) => console.log(`channel: ${e.message}`));
  await fakeStates();
  await page.goto(`${APP}/${q}`);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 1000 }).catch(() => {});
  await ready();
  await states();
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
} catch (e) {
  console.log(`FAILED: ${e.message.split('\n')[0]}`);
  await shot('FAILED').catch(() => {});
  code = 1;
} finally {
  await browser.close();
  stop();
}
process.exit(code);
