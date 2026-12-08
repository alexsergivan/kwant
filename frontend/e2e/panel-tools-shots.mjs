// new-look-panel-tools (B2c) shots: Panel › Tools in a direct chat (switches, servers, tool log, a real save, keyboard
// focus, the narrowest Panel) at 1440, and the phone (unchanged until B3) at 390, one theme per run. Not a CI check.
// Built on e2e/panel-shots.mjs (B2b).
//
//   THEME=dark|light WIDTH=1440|390 TAG=after DIST=dist node e2e/panel-tools-shots.mjs <kwnt binary> [port] [out dir]
//
// Real: two tool servers registered through /api/mcp/servers (one paused), Wren's server_ids, and the switch save
// (PUT /api/kwants/{id}/mcp-servers, read back after). FAKED in the DIST proxy: three replies with tool_calls on
// Wren's direct chat (the log reads the loaded messages).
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
async function seed() {
  const add = (name, command, enabled = true) => api('POST', '/api/mcp/servers', { name, transport: 'stdio', command, args: [], env: {}, headers: {}, enabled, timeout_secs: 30 });
  const shop = await add('shop-admin', 'shop-admin-mcp');
  const gh = await add('github', 'github-mcp');
  await add('old-crm', 'crm-mcp', false);
  await api('PUT', `/api/kwants/${wren}/mcp-servers`, { server_ids: [shop.id, gh.id] });
  const reply = (i, at, text, calls) => ({
    id: `fake-${i}`, channel_id: null, direct_kwant_id: wren, thread_id: null, sender_role: i % 2 ? 'user' : 'kwant', sender_id: i % 2 ? 'user' : wren,
    text, reasoning_content: null, tool_calls: calls ? JSON.stringify(calls) : null, tokens_used: 0, created_at: ago(at), meta: null,
  });
  const extra = [
    reply(1, 9, 'Count every tent in all three stores and tell me which store runs out first.'),
    reply(2, 8, 'Boulder has 46 tents, Denver 31.', [
      { name: 'mcp__shop-admin__read_file', arguments: { path: 'boulder.csv' }, status: 'ok', duration_ms: 2000 },
      { name: 'mcp__shop-admin__read_file', arguments: { path: 'denver.csv' }, status: 'ok', duration_ms: 2100 },
    ]),
    reply(4, 4, 'Fort Collins is the one to watch.', [
      { name: 'mcp__shop-admin__read_file', arguments: { path: 'fort-collins.csv' }, status: 'ok', duration_ms: 2000 },
      { name: 'mcp__github__search_issues', arguments: { q: 'tent supplier prices' }, status: 'error', duration_ms: 1400 },
    ]),
  ];
  patch(`/api/channels/${wren}/messages`, (j) => (Array.isArray(j) ? [...j, ...extra] : j && Array.isArray(j.messages) ? { ...j, messages: [...j.messages, ...extra] } : extra));
}
const ready = async () => {
  await page.locator('[data-chat-header]').or(page.getByText('Channels', { exact: true })).filter({ visible: true }).first().waitFor({ timeout: 15000 });
  await page.waitForTimeout(Number(process.env.SETTLE || 3000));
};
const openWren = async () => {
  await page.locator('[data-bot-row]').filter({ hasText: 'Wren' }).first().locator('button').first().click({ timeout: 4000 }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
  await page.waitForTimeout(1000);
};
// Reload, open Wren's chat and its Panel › Tools (the Panel and its tab may be remembered)
async function reopen(switches = true) {
  // Another chat and back: the messages load again and Panel › Tools mounts again (its two fetches run anew)
  await page.locator('[data-bot-row]').filter({ hasText: 'Assistant' }).first().locator('button').first().click({ timeout: 4000 });
  await page.waitForTimeout(800);
  await openWren();
  if (!(await page.locator('[data-panel-tabbtn="tools"]').filter({ visible: true }).count())) await page.locator('[data-panel-toggle]').click();
  await page.locator('[data-panel-tabbtn="tools"]').click();
  if (switches) await page.locator('[data-tool-switch]').first().waitFor({ timeout: 8000 });
}
async function states() {
  if (WIDTH < 600) {
    const head = page.locator('[data-chat-header]').filter({ visible: true });
    if (await head.count()) await head.locator('button').first().click().catch(() => {});
    await page.getByText('Wren', { exact: true }).filter({ visible: true }).last().click({ timeout: 4000, force: true }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
    await page.waitForTimeout(1000);
    await shot('panel-tools-phone-chat');
    const tools = await page.locator('[data-panel-tabbtn="tools"]').count();
    console.log(`phone: Tools tab count ${tools} (the phone sheet is B3's)`);
    return;
  }
  await openWren();
  await page.locator('[data-panel-toggle]').click();
  await page.waitForTimeout(600);
  await page.locator('[data-panel-tabbtn="tools"]').click();
  await page.locator('[data-tool-switch]').first().waitFor({ timeout: 8000 });
  await shot('panel-tools');
  // A real save: switch github off, read it back from the server
  await page.locator('[data-tool-switch]').filter({ hasText: 'github' }).click();
  await page.locator('[data-tools-save="saved"]').waitFor({ timeout: 8000 });
  const ids = await api('GET', `/api/kwants/${wren}/mcp-servers`);
  console.log(`after the tab's switch, the server has: ${JSON.stringify(ids.server_ids)}`);
  await shot('panel-tools-saved');
  // Keyboard: Tab from the tab row to the first switch, Space flips it back
  await page.locator('[data-panel-tabbtn="tools"]').focus();
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press('Tab');
    if (await page.evaluate(() => document.activeElement?.getAttribute('data-tool-switch') !== null && document.activeElement?.textContent?.includes('github'))) break;
  }
  await page.keyboard.press('Space');
  await page.locator('[data-tools-save="saved"]').waitFor({ timeout: 8000 });
  console.log(`keyboard Space: ${JSON.stringify((await api('GET', `/api/kwants/${wren}/mcp-servers`)).server_ids)}`);
  await shot('panel-tools-keyboard');
  // A log row shows its reply
  await page.locator('[data-tool-log-row]').first().click();
  await page.waitForTimeout(700);
  console.log(`log click flashed: ${await page.locator('[data-message-id="fake-4"]').getAttribute('class')}`);
  // Mira S2: a failed save (the PUT refused), then the long log, an empty Tools, a failed load
  const putRe = (u) => /\/api\/kwants\/[^/]+\/mcp-servers$/.test(u.pathname);
  await page.route(putRe, (r) => (r.request().method() === 'PUT' ? (console.log('refused PUT'), r.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"disk full"}' })) : r.fallback()));
  await page.locator('[data-tool-switch]').filter({ hasText: 'shop-admin' }).click();
  await page.locator('[data-tools-save="failed"]').waitFor({ timeout: 8000 });
  console.log(`failed save: switch back to ${await page.locator('[data-tool-switch]').filter({ hasText: 'shop-admin' }).getAttribute('aria-checked')}, line "${await page.locator('[data-tools-save]').textContent()}"`);
  await shot('panel-tools-save-failed');
  await page.unroute(putRe);
  const tools = ['read_file', 'list_orders', 'search_issues', 'update_stock'];
  const many = Array.from({ length: 25 }, (_, i) => ({
    name: `mcp__${i % 3 ? 'shop-admin' : 'github'}__${tools[i % 4]}`,
    arguments: { path: `store-${i + 1}.csv` },
    status: i === 22 ? 'denied' : i === 19 ? 'error' : 'ok',
    duration_ms: i === 22 ? 0 : 900 + i * 70,
  }));
  const plain = fakes[`/api/channels/${wren}/messages`];
  patch(`/api/channels/${wren}/messages`, (j) => {
    const out = plain(j);
    const list = Array.isArray(out) ? out : out.messages;
    list.push({ ...list[list.length - 1], id: 'fake-6', text: 'Stock counted in every store.', tool_calls: JSON.stringify(many), created_at: ago(1) });
    return out;
  });
  await reopen();
  await page.locator('[data-full-log]').click();
  await page.waitForTimeout(300);
  console.log(`full log: ${await page.locator('[data-tool-log-row]').count()} rows, ${await page.getByText('Denied', { exact: true }).count()} Denied`);
  await page.locator('[data-full-log]').scrollIntoViewIfNeeded();
  await shot('panel-tools-full-log');
  patch(`/api/channels/${wren}/messages`, (j) => j);
  const listRe = (u) => u.pathname === '/api/mcp/servers';
  await page.route(listRe, (r) => (r.request().method() === 'GET' ? r.fulfill({ status: 200, contentType: 'application/json', body: '[]' }) : r.fallback()));
  await reopen(false);
  await page.locator('[data-panel-empty="servers"]').waitFor({ timeout: 8000 });
  await shot('panel-tools-empty');
  await page.unroute(listRe);
  await page.route(listRe, (r) => (r.request().method() === 'GET' ? r.fulfill({ status: 500, body: 'boom' }) : r.fallback()));
  await reopen(false);
  await page.locator('[data-tools-error]').waitFor({ timeout: 8000 });
  console.log(`load error: ${await page.locator('[data-tool-switch]').count()} switches shown`);
  await shot('panel-tools-load-error');
  await page.unroute(listRe);
  await reopen();
  // The narrowest Panel (320 px): what the phone sheet will hold in B3
  const handle = page.locator('[data-panel-handle]');
  await handle.focus();
  await page.keyboard.press('Home');
  await shot('panel-tools-narrow');
  if (pageErrors.length) console.log(`page errors: ${pageErrors.join(' | ')}`);
}
const q = `?theme=${THEME}`;
let code = 0;
try {
  await seed();
  await page.goto(`${APP}/${q}`);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 1000 }).catch(() => {});
  await ready();
  await states();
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
