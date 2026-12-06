// new-look-panel (B2b) shots: the right Panel (Browser, Browser › Logins, Terminal, Files, Side tasks, the drag
// handle, Enlarge) at 1440, and the phone (unchanged until B3) at 390, one theme per run. Not a CI check.
// Built on e2e/monitor-shots.mjs (B2a).
//
//   THEME=dark|light WIDTH=1440|390 TAG=after DIST=dist node e2e/panel-shots.mjs <kwnt binary> [port] [out dir]
//
// Seeds 5 bots, a team of 3 (Kitchen) and three real side tasks for Wren (one archived from its row). FAKED in the DIST proxy on
// top of the real server's answers: one running turn in Wren's first side task (so its row has Stop), and four files
// on Wren's direct chat (the files list reads the messages' attachments). Stop and Archive are real requests.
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
page.on('console', (m) => m.type() === 'error' && pageErrors.push(m.text().slice(0, 600)));
if (process.env.DEBUG) page.on('request', (r) => r.url().includes('/api/') && console.log('req', r.method(), r.url().split('/api')[1].slice(0, 80)));

const shot = async (id) => {
  await page.waitForTimeout(800);
  const f = path.join(OUT, `${id}-${TAG}-${THEME}-${WIDTH}.png`);
  await page.screenshot({ path: f });
  console.log(`saved ${f}`);
};
const ago = (m) => new Date(Date.now() - m * 60000).toISOString();
const patch = (p, fn) => { fakes[p] = fn; };
const uuid = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
let threads = [];
async function seed() {
  const mk = async (title) => api('POST', `/api/kwants/${encodeURIComponent(wren)}/threads`, { title });
  threads = [await mk('Price check for the spring menu'), await mk('Draft the launch post'), await mk('Old supplier list')];
  const run = threads[0];
  patch('/api/turns', (j) => ({ ...(j || {}), turns: [{ turn_id: 'turn-side', kwant_id: wren, context_id: run.id, thread_id: run.id, state: 'running', since: ago(1.4) }] }));
  const msg = (i, role, at, files, content) => ({
    id: `fake-${i}`, channel_id: null, direct_kwant_id: wren, thread_id: null, sender_role: role, sender_id: role === 'user' ? 'user' : wren,
    text: content, reasoning_content: null, tool_calls: null, tokens_used: 0, created_at: ago(at),
    meta: JSON.stringify({ attachments: files.map(([n, name, mime, size]) => ({ id: uuid(n), name, mime, size })) }),
  });
  const extra = [
    msg(1, 'user', 48, [[1, 'supplier-prices.csv', 'text/csv', 18432]], 'Here are last month’s prices.'),
    msg(2, 'kwant', 31, [[2, 'menu-draft.pdf', 'application/pdf', 43008]], 'The draft menu is ready.'),
    msg(3, 'user', 12, [[3, 'storefront.png', 'image/png', 912384]], 'And a photo of the window.'),
    msg(4, 'kwant', 3, [[4, 'launch-checklist.md', 'text/markdown', 2150]], 'Checklist for Friday.'),
  ];
  if (!process.env.NOFILES) patch(`/api/channels/${wren}/messages`, (j) => (Array.isArray(j) ? [...j, ...extra] : j && Array.isArray(j.messages) ? { ...j, messages: [...j.messages, ...extra] } : extra));
}
const ready = async () => {
  await page.locator('[data-chat-header]').or(page.getByText('Channels', { exact: true })).filter({ visible: true }).first().waitFor({ timeout: 15000 });
  await page.waitForTimeout(Number(process.env.SETTLE || 3000));
};
const openWren = async () => {
  await page.locator('[data-bot-row]').filter({ hasText: 'Wren' }).first().locator('button').first().click({ timeout: 4000 }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
  await page.waitForTimeout(1000);
};
const tab = async (t) => {
  await page.locator(`[data-panel-tabbtn="${t}"]`).click();
  await page.waitForTimeout(500);
};
async function states() {
  if (WIDTH < 600) {
    // The phone keeps the bottom sheet (with its Logins tab) and the thread picker until B3
    const head = page.locator('[data-chat-header]').filter({ visible: true });
    if (await head.count()) await head.locator('button').first().click().catch(() => {});
    await page.getByText('Wren', { exact: true }).filter({ visible: true }).last().click({ timeout: 4000, force: true }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
    await page.waitForTimeout(1000);
    await shot('panel-phone-chat');
    await page.getByRole('button', { name: 'Bot browser' }).filter({ visible: true }).first().click({ timeout: 4000 }).catch((e) => console.log(`browser: ${e.message.split('\n')[0]}`));
    await shot('panel-phone-sheet');
    return;
  }
  await openWren();
  await shot('panel-closed');
  const toggle = page.locator('[data-panel-toggle]');
  await toggle.click();
  await page.waitForTimeout(600);
  const focused = await page.evaluate(() => document.activeElement?.getAttribute('data-panel-tabbtn'));
  console.log(`opened from the toggle, focus on tab: ${focused}`);
  await shot('panel-browser');
  await page.locator('[data-pane-logins]').click();
  await shot('panel-logins');
  await page.getByRole('button', { name: 'Back to Browser' }).click();
  await tab('terminal');
  await shot('panel-terminal');
  await tab('files');
  await shot('panel-files');
  await tab('sidetasks');
  await shot('panel-sidetasks');
  // Archive one from its row (the server's list leaves archived ones out, as the thread bar's did), then open Archived
  await page.locator('[data-side-task]').filter({ hasText: 'Old supplier list' }).locator('[data-side-task-archive]').click();
  await page.waitForTimeout(800);
  await page.locator('[data-side-task-archived]').click();
  await shot('panel-sidetasks-archived');
  // The handle: keyboard focus ring, then a drag with its readout
  const handle = page.locator('[data-panel-handle]');
  await handle.focus();
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  console.log(`after 2 x ArrowLeft: ${await handle.getAttribute('aria-valuenow')} px`);
  await shot('panel-handle-focus');
  const box = await handle.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x - 160, box.y + box.height / 2, { steps: 6 });
  await page.waitForTimeout(200);
  await page.screenshot({ path: path.join(OUT, `panel-drag-${TAG}-${THEME}-${WIDTH}.png`) });
  console.log(`saved panel-drag; width now ${await handle.getAttribute('aria-valuenow')} px`);
  await page.mouse.up();
  const kept = await page.evaluate(() => Object.entries(localStorage).filter(([k]) => k.startsWith('kwant.panelWidth.')));
  console.log(`kept: ${JSON.stringify(kept)}`);
  await page.locator('[data-panel-enlarge]').click();
  await shot('panel-enlarged');
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);
  await page.keyboard.press('Escape');
  await page.waitForTimeout(500);
  const back = await page.evaluate(() => document.activeElement?.hasAttribute('data-panel-toggle'));
  const gone = await page.locator('[data-panel]').count();
  console.log(`Esc twice: panel count ${gone}, focus on toggle: ${back}`);
  if (gone || !back) throw new Error('Esc did not close the Panel back to its toggle');
  await shot('panel-closed-after-esc');
}
const q = `?theme=${THEME}`;
let code = 0;
try {
  await api('POST', '/api/channels', { name: 'launch', description: 'Launch day', lead_kwant_id: wren, member_kwants: [wren, pike], routing_mode: 'auto' }).catch((e) => console.log(`channel: ${e.message}`));
  await seed();
  await page.goto(`${APP}/${q}`);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 1000 }).catch(() => {});
  await ready();
  await states();
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
} catch (e) {
  console.log(`FAILED: ${e.message.split("\n")[0]}`);
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(" | ")}`);
  await shot('FAILED').catch(() => {});
  code = 1;
} finally {
  await browser.close();
  stop();
}
process.exit(code);
