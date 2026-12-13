// new-look-pickers (F) shots: the big model picker and the Skills sheet, opened from the composer's Model and
// Skills chips in Wren's direct chat, one theme and width per run. Not a CI check. Built on e2e/composer-shots.mjs (C1).
//
//   THEME=dark|light WIDTH=1440|390 TAG=after DIST=dist node e2e/pickers-shots.mjs <kwnt binary> [port] [out dir]
//
// Real: the server, bots, skills (created through POST /api/skills), /api/engines, and the model save (PUT /api/kwants/:id).
// FAKED in the DIST proxy: three earlier messages on Wren's chat and, unless NO_CATALOG=1, a GET /api/models/catalog answer
// (the 0.10.7 binary has no catalog route; #1585 adds it). The catalog numbers are shot fixtures, not real facts.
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
            res.writeHead(fn.status || r.statusCode, { ...h, 'content-length': Buffer.byteLength(out) });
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
  const reply = (i, at, text, extra = {}) => ({
    id: `fake-${i}`, channel_id: null, direct_kwant_id: wren, thread_id: null, sender_role: i % 2 ? 'user' : 'kwant', sender_id: i % 2 ? 'user' : wren,
    text, reasoning_content: null, tool_calls: null, tokens_used: 0, created_at: ago(at), meta: null, ...extra,
  });
  const extra = [
    reply(1, 9, 'Count every tent in all three stores and tell me which store runs out first.'),
    reply(2, 8, "On it. I'll read each store's stock file and compare it with last month's sales, so we know how many days each one has left.", {
      reasoning_content: 'Three stock files, then last month\'s sales\nDays left = stock / daily sales',
      tool_calls: JSON.stringify([
        { name: 'mcp__shop-admin__read_file', arguments: { path: 'boulder.csv' }, result: 'tents,46', status: 'ok', duration_ms: 2000 },
        { name: 'mcp__shop-admin__read_file', arguments: { path: 'denver.csv' }, result: 'tents,31', status: 'ok', duration_ms: 2100 },
      ]),
    }),
    reply(4, 4, 'So far: **Boulder** has 46 tents (about 19 days), **Denver** has 31 (about 9 days). Denver is the one to watch.'),
  ];
  // FAILED_TOOL=1: a newest reply with a failed tool, whose list starts open at the default (Mira M1).
  if (process.env.FAILED_TOOL) {
    extra.push(reply(5, 3, 'Check Golden too.'));
    extra.push(reply(6, 2, "I couldn't read Golden's stock file, so Golden isn't counted yet.", {
      tool_calls: JSON.stringify([
        { name: 'mcp__shop-admin__read_file', arguments: { path: 'golden.csv' }, result: 'No such file: golden.csv', status: 'error', duration_ms: 300 },
        { name: 'mcp__shop-admin__list_files', arguments: { dir: '.' }, result: 'boulder.csv, denver.csv', status: 'ok', duration_ms: 400 },
      ]),
    }));
  }
  patch(`/api/channels/${wren}/messages`, (j) => (Array.isArray(j) ? [...j, ...extra] : j && Array.isArray(j.messages) ? { ...j, messages: [...j.messages, ...extra] } : extra));
}
const ready = async () => {
  await page.locator('[data-chat-header]').or(page.getByText('Channels', { exact: true })).filter({ visible: true }).first().waitFor({ timeout: 15000 });
  await page.waitForTimeout(Number(process.env.SETTLE || 3000));
};
const openWren = async () => {
  if (WIDTH < 600) {
    await page.getByText('Wren', { exact: true }).filter({ visible: true }).last().click({ timeout: 4000, force: true }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
  } else {
    await page.locator('[data-bot-row]').filter({ hasText: 'Wren' }).first().locator('button').first().click({ timeout: 4000 }).catch((e) => console.log(`open wren: ${e.message.split('\n')[0]}`));
  }
  await page.locator('textarea[data-composer]').filter({ visible: true }).first().waitFor({ timeout: 8000 });
  await page.waitForTimeout(1000);
};
// ---------- skills: real, through the API ----------
const skill = async (name, description, kwant_id) => {
  const s = await api('POST', '/api/skills', { name, description, body: `Steps for ${name}.`, kwant_id });
  if (s?.status !== 'enabled') await api('POST', `/api/skills/${s.id}/approve`, {}).catch((e) => console.log(`approve ${name}: ${e.message}`));
};
await skill('reorder-report', "Builds next month's reorder list from stock and sales.", wren);
await skill('supplier-price-compare', 'Checks three suppliers and lists the cheapest.', wren);
await skill('tidy-product-copy', 'Shortens product text and fixes the tone.', wren);
await skill('weekly-sales-summary', 'One page with what sold and what did not.', null);
await skill('customer-reply', 'Drafts a kind reply to an upset customer.', null);
await skill('write-tests', 'Adds tests for the code a bot just changed.', null);
await api('PUT', `/api/kwants/${wren}`, { name: 'Wren', title: 'Tester', persona_prompt: 'You are Wren, invented for a test.', soul: '', avatar_sprite: 'architect', preferred_model: 'claude/opus' }).catch((e) => console.log(`model: ${e.message}`));

// ---------- FAKED: the catalog (#1585 shape). Shot fixtures, not facts. ----------
const cat = (engine, id, label, f) => ({ engine, engine_kind: engine === 'ollama' ? 'local' : 'cli', ready: true, id, label, known: true, sources: ['https://example.com/pricing'], checked_on: '2026-12-01', ...f });
const catalog = {
  checked_on: '2026-12-01',
  models: [
    cat('claude', 'opus', 'Opus', { provider: 'anthropic', name: 'Opus 5.5', where: 'cloud', context_window: 1000000, max_output: 128000, price_in: 5, price_out: 25, basis: 'list', abilities: { vision: true, tools: true, reasoning: true, web: true }, speed_tps: 48, default: true }),
    cat('claude', 'sonnet', 'Sonnet', { provider: 'anthropic', name: 'Sonnet 5.5', where: 'cloud', context_window: 1000000, max_output: 64000, price_in: 3, price_out: 15, basis: 'list', abilities: { vision: true, tools: true, reasoning: true, web: true }, speed_tps: 71 }),
    cat('claude', 'haiku', 'Haiku', { provider: 'anthropic', name: 'Haiku 5.5', where: 'cloud', context_window: 200000, max_output: 64000, price_in: 1, price_out: 5, basis: 'list', abilities: { vision: true, tools: true, reasoning: false, web: false }, speed_tps: null }),
    cat('codex', 'gpt-5.2', 'GPT-5.2', { provider: 'openai', name: 'GPT-5.2', where: 'cloud', context_window: 400000, max_output: 128000, price_in: 1.25, price_out: 10, basis: 'list', abilities: { vision: true, tools: true, reasoning: true, web: true }, speed_tps: 55 }),
    cat('codex', 'gpt-5.2-mini', 'GPT-5.2 mini', { provider: 'openai', name: 'GPT-5.2 mini', where: 'cloud', context_window: 400000, max_output: 128000, price_in: 0.25, price_out: 2, basis: 'list', abilities: { vision: true, tools: true, reasoning: false, web: false }, speed_tps: null }),
    cat('ollama', 'qwen3:14b', 'qwen3:14b', { provider: 'qwen', name: 'Qwen 3 14B', where: 'local', context_window: 128000, max_output: 8000, price_in: 0, price_out: 0, basis: 'local', abilities: { vision: false, tools: true, reasoning: false, web: false }, speed_tps: 31 }),
    cat('ollama', 'shop-tuned-7b', 'shop-tuned-7b', { known: false, where: 'local', unknown_reason: 'not in the catalog', sources: [], checked_on: null }),
  ],
};
if (!process.env.NO_CATALOG) { const f = () => catalog; f.status = 200; patch('/api/models/catalog', f); }

const measurePicker = () => page.evaluate(() => {
  const d = document.querySelector('[role="dialog"]');
  if (!d) return null;
  const rows = [...d.querySelectorAll('[data-model-row]')];
  return { rows: rows.length, picked: d.querySelector('[data-model-row][aria-checked="true"], [data-model-row][aria-selected="true"], [data-model-row].bg-accent-tint')?.textContent?.slice(0, 40), close: d.querySelector('[aria-label="Close"]') ? 'yes' : 'no' };
});

try {
  await page.goto(APP + '/');
  await seed();
  await ready();
  await openWren();
  // Model chip -> the big model picker
  await page.locator('[data-model-chip]').filter({ visible: true }).first().click({ timeout: 5000 });
  await page.locator('[role="dialog"]').filter({ visible: true }).first().waitFor({ timeout: 5000 });
  await page.waitForTimeout(800);
  console.log('picker', JSON.stringify(await measurePicker()));
  await shot(process.env.NO_CATALOG ? 'model-picker-fallback' : 'model-picker');
  // pick Sonnet and save through the real API
  if (!process.env.NO_CATALOG) {
    await page.locator('[data-model-row="claude:sonnet"]').first().click();
    await page.getByRole('button', { name: /^Use / }).filter({ visible: true }).first().click();
    await page.waitForTimeout(800);
    const all = await api('GET', '/api/kwants').catch(() => null);
    const k = (Array.isArray(all) ? all : all?.kwants ?? []).find((x) => x.id === wren);
    console.log('saved preferred_model', k?.preferred_model, 'chip', await page.locator('[data-model-chip]').filter({ visible: true }).first().textContent());
  } else {
    await page.keyboard.press('Escape');
  }
  await page.waitForTimeout(500);
  // Skills chip -> the Skills sheet; star one and shoot
  await page.locator('[data-skills-chip]').filter({ visible: true }).first().click({ timeout: 5000 });
  await page.getByText('reorder-report').filter({ visible: true }).first().waitFor({ timeout: 6000 });
  for (const n of ['reorder-report', 'supplier-price-compare']) {
    await page.getByRole('button', { name: `Add ${n} to favourites` }).first().click({ timeout: 2000 }).catch((e) => console.log(`star ${n}: ${e.message.split('\n')[0]}`));
  }
  await shot('skills');
  console.log('favs', await page.evaluate(() => localStorage.getItem('kwant.skillFavs')));
  // Use one: the text lands in the composer
  await page.getByRole('button', { name: 'Use: reorder-report' }).filter({ visible: true }).first().click({ timeout: 3000 }).catch((e) => console.log(`use: ${e.message.split('\n')[0]}`));
  console.log('composer', JSON.stringify(await page.locator('textarea[data-composer]').filter({ visible: true }).first().inputValue()));
  await shot('skills-used');
  console.log(pageErrors.length ? `page errors:\n${pageErrors.join('\n')}` : 'no page errors');
} finally {
  await browser.close();
  stop();
  process.exit(0);
}
