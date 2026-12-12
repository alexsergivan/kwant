// new-look-composer (C1) shots: the floating frosted composer over a clean stream, Hide chat (Panel open on desktop),
// and Show more detail, one theme and width per run. Not a CI check. Built on e2e/panel-tools-shots.mjs (B2c).
//
//   THEME=dark|light WIDTH=1440|390 TAG=after DIST=dist node e2e/composer-shots.mjs <kwnt binary> [port] [out dir]
//
// Real: the server, bots, team and the composer's send (POST through the real API). FAKED in the DIST proxy: three
// earlier messages on Wren's direct chat (one reply with reasoning and tool_calls), so the stream has something to show.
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
const measure = () => page.evaluate(() => {
  const log = document.querySelector('[role="log"]');
  const wrap = document.querySelector('[data-composer-float]');
  const form = document.querySelector('[data-composer-form]');
  const last = [...document.querySelectorAll('[data-message-id]')].pop();
  const cs = form && getComputedStyle(form);
  return {
    float: wrap?.getAttribute('data-composer-float'), room: log?.getAttribute('data-composer-room'), pad: log?.style.paddingBottom,
    lastBottom: last ? Math.round(last.getBoundingClientRect().bottom) : null, formTop: form ? Math.round(form.getBoundingClientRect().top) : null,
    formW: form ? Math.round(form.getBoundingClientRect().width) : null, blur: cs?.backdropFilter, text: getComputedStyle(document.querySelector('textarea[data-composer]')).fontSize,
  };
});
async function states() {
  if (WIDTH < 600) {
    const head = page.locator('[data-chat-header]').filter({ visible: true });
    if (await head.count()) await head.locator('button').first().click().catch(() => {});
  }
  await openWren();
  // scrolled to the newest: the last reply clears the floating composer
  await page.locator('[role="log"]').evaluate((el) => (el.scrollTop = el.scrollHeight));
  await page.waitForTimeout(400);
  console.log(`chat: ${JSON.stringify(await measure())}`);
  await shot('composer-chat');
  await page.locator('textarea[data-composer]').filter({ visible: true }).first().focus();
  await page.keyboard.type('Which store should reorder first?');
  await shot('composer-focus');
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.type('And by when?');
  console.log(`after Shift+Enter, ${JSON.stringify(await page.locator('textarea[data-composer]').filter({ visible: true }).first().inputValue())}`);
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Backspace');
  if (WIDTH >= 600) {
    // the Panel, then Hide chat
    if (!(await page.locator('[data-panel]').count())) await page.locator('[data-panel-toggle]').click();
    await page.waitForTimeout(800);
    await shot('composer-panel');
    await page.locator('[data-panel-enlarge]').click();
    await page.waitForTimeout(600);
    console.log(`hidden: ${JSON.stringify(await measure())}, peek: ${JSON.stringify(await page.locator('[data-reply-peek]').textContent())}, kept: ${await page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith('kwant.chatHidden')).join(','))}`);
    await shot('hide-chat');
    // remembered: reload, it opens hidden again
    // (not reload: with the Panel open the address is /live, which for an idle bot is the "isn't browsing now" page)
    await page.goto(`${APP}/${q}`);
    await ready();
    await openWren();
    if (!(await page.locator('[data-panel]').count())) await page.locator('[data-panel-toggle]').click();
    await page.waitForTimeout(800);
    console.log(`after reload: Hide chat ${await page.locator('[data-panel-enlarge]').getAttribute('data-panel-hide-chat')}`);
    // Esc shows the chat again
    await page.locator('[data-panel-enlarge]').focus();
    await page.keyboard.press('Escape');
    await page.waitForTimeout(400);
    console.log(`after Esc: Hide chat ${await page.locator('[data-panel-enlarge]').getAttribute('data-panel-hide-chat')}, focus ${await page.evaluate(() => document.activeElement?.getAttribute('aria-label'))}`);
    await page.locator('[data-panel-close]').click();
  }
  // Show more detail on: tool calls and reasoning open by default
  await page.evaluate(() => {
    const k = 'kwant:appearance';
    const a = JSON.parse(localStorage.getItem(k) || '{}');
    localStorage.setItem(k, JSON.stringify({ ...a, moreDetail: true }));
  });
  await page.goto(`${APP}/${q}`);
  await ready();
  if (WIDTH < 600) {
    const head = page.locator('[data-chat-header]').filter({ visible: true });
    if (await head.count()) await head.locator('button').first().click().catch(() => {});
  }
  await openWren();
  const r = page.locator('[data-reasoning-toggle]').first();
  await r.scrollIntoViewIfNeeded().catch(() => {});
  console.log(`more detail: reasoning ${await r.getAttribute('aria-expanded').catch(() => 'none')}, open tool rows ${await page.locator('details[open]').count()}`);
  await shot('composer-more-detail');
  // a real send: Enter
  await page.locator('textarea[data-composer]').filter({ visible: true }).first().fill('Thanks, reorder Denver.');
  const sent = page.waitForRequest((q) => q.method() === 'POST' && /\/api\//.test(q.url()), { timeout: 6000 }).catch(() => null);
  await page.keyboard.press('Enter');
  const req = await sent;
  console.log(`Enter sent: ${req ? `${req.method()} ${new URL(req.url()).pathname}` : 'no request'}`);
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
