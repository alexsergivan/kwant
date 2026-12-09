// new-look-foundation (PR A) light coverage check, plan.md §4 A, gates D7. Opens the 5 core screens on a real
// `kwnt serve` with ?theme=light and, on each, runs axe-core's colour-contrast rule and a scan for text whose
// computed colour equals its background (invisible text). Reports per screen. When all 5 pass, Light can go
// visible: set LIGHT_READY = true in frontend/index.html (the one switch; Settings and System follow it).
// The same run with THEME=dark checks the dark side with the same rules.
//
//   node e2e/light-check.mjs <kwnt binary> [port] [out dir]       THEME=dark for the dark run, WIDTH=390 for phones
//   DIST=frontend/dist  serve that build on port+1 (API and websockets proxied to the binary) instead of the
//                       binary's embedded app: checks a frontend change without rebuilding the Rust side.
//
// The 5 screens (brief.md): home/chat, sidebar/shell, team/bot list, inbox/needs you, dev desk.
import { spawn } from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const pw = await import(process.env.PW_CORE || 'playwright-core');

const [BIN, PORT = '9686', OUT = fs.mkdtempSync(path.join(os.tmpdir(), 'light-check-'))] = process.argv.slice(2);
if (!BIN) throw new Error('usage: node e2e/light-check.mjs <kwnt binary> [port] [out dir]');
const THEME = process.env.THEME === 'dark' ? 'dark' : 'light';
const WIDTH = Number(process.env.WIDTH || 1440);
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(OUT, { recursive: true });
const axeSource = fs.readFileSync(process.env.AXE_CORE || fileURLToPath(new URL('../node_modules/axe-core/axe.min.js', import.meta.url)), 'utf8');

// ---------- a real server, with a team and two bots ----------
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'light-check-home-'));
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
const folder = path.join(home, 'kitchen');
fs.mkdirSync(folder, { recursive: true });
const team = await api('POST', '/api/teams', { name: 'Kitchen', description: 'Test team', icon: null, lead_kwant_id: wren, member_kwants: [wren, pike], workspace_path: folder });
// Dev mode on, with a (made-up) repo linked to the team, so the Dev desk opens.
const spaces = await api('GET', '/api/spaces').catch(() => null);
const spaceList = Array.isArray(spaces) ? spaces : spaces?.spaces ?? [];
for (const sp of spaceList) {
  const at = `/api/spaces/${encodeURIComponent(sp.id)}/dev_mode`;
  await api('PUT', at, { on: true }).catch((e) => console.log(`dev mode: ${e.message}`));
  await api('PUT', at, { repo: 'example/kitchen', team: team?.id ?? null }).catch((e) => console.log(`dev repo: ${e.message}`));
}

// ---------- DIST: this build in front of the binary's API ----------
let APP = BASE;
if (process.env.DIST) {
  const dist = path.resolve(process.env.DIST);
  const types = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.png': 'image/png', '.json': 'application/json', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json', '.wasm': 'application/wasm' };
  const appPort = Number(PORT) + 1;
  const proxy = http.createServer((req, res) => {
    if (req.url.startsWith('/api')) {
      const up = http.request({ host: '127.0.0.1', port: PORT, path: req.url, method: req.method, headers: req.headers }, (r) => {
        res.writeHead(r.statusCode, r.headers);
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

const results = [];
const report = (id, name, pass, detail = {}) => {
  results.push({ id, name, pass: !!pass, ...detail });
  console.log(`${pass ? 'PASS' : 'FAIL'} ${id}: ${name}${pass ? '' : ` -> ${JSON.stringify(detail).slice(0, 600)}`}`);
};

async function screen(id, name, marker) {
  await page.waitForTimeout(700);
  const opened = marker ? await page.locator(marker).first().isVisible().catch(() => false) : true;
  const theme = await page.evaluate(() => document.documentElement.dataset.theme);
  await page.addScriptTag({ content: axeSource });
  const contrast = await page.evaluate(async () => {
    const r = await window.axe.run(document, { runOnly: { type: 'rule', values: ['color-contrast'] } });
    return r.violations.flatMap((v) => v.nodes.map((n) => ({ target: n.target.join(' '), why: (n.any[0]?.message || '').slice(0, 160), html: n.html.slice(0, 120) })));
  });
  // Text whose colour is its background: the light stragglers (white on white, black on black) axe can miss when
  // the background is an image/gradient or the element is clipped.
  const invisible = await page.evaluate(() => {
    const bgOf = (el) => {
      for (let e = el; e; e = e.parentElement) {
        const s = getComputedStyle(e);
        if (s.backgroundImage !== 'none') return null; // a gradient or picture: axe's job
        const m = /rgba?\(([^)]+)\)/.exec(s.backgroundColor);
        if (m) {
          const p = m[1].split(/[ ,/]+/).filter(Boolean).map(Number);
          if (p.length < 4 || p[3] >= 0.99) return p.slice(0, 3).join(',');
          if (p[3] > 0) return null; // translucent: blended, axe's job
        }
      }
      return '255,255,255';
    };
    const out = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const seen = new Set();
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const el = n.parentElement;
      if (!el || seen.has(el) || !n.textContent.trim()) continue;
      seen.add(el);
      const s = getComputedStyle(el);
      const box = el.getBoundingClientRect();
      if (s.visibility === 'hidden' || s.display === 'none' || !box.width || !box.height || Number(s.opacity) === 0) continue;
      if (el.closest('[hidden],[aria-hidden="true"],.sr-only')) continue;
      const fg = /rgba?\(([^)]+)\)/.exec(s.color)?.[1].split(/[ ,/]+/).filter(Boolean).map(Number);
      if (!fg || (fg.length > 3 && fg[3] === 0)) continue;
      const bg = bgOf(el);
      if (bg && fg.slice(0, 3).join(',') === bg) out.push({ text: n.textContent.trim().slice(0, 40), cls: String(el.className).slice(0, 120), color: s.color });
    }
    return out;
  });
  const shot = path.join(OUT, `${id}-${THEME}-${WIDTH}.png`);
  await page.screenshot({ path: shot });
  fs.writeFileSync(path.join(OUT, `${id}-${THEME}-${WIDTH}.json`), JSON.stringify({ theme, contrast, invisible }, null, 1));
  report(id, `${name} (${THEME}, ${WIDTH})`, opened && theme === THEME && contrast.length === 0 && invisible.length === 0, {
    opened: marker ? `${marker}: ${opened}` : 'n/a',
    theme,
    contrastNodes: contrast.length,
    invisibleText: invisible.length,
    first: [...contrast.slice(0, 3), ...invisible.slice(0, 2)],
  });
}

const q = `?theme=${THEME}`;
try {
  await page.goto(`${APP}/${q}`);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Got it' }).click({ timeout: 1000 }).catch(() => {});
  await page.getByText('Wren', { exact: true }).first().waitFor({ timeout: 10000 }); // phones open on the list, desktops on the space home
  const space = /\/s\/([^/?#]+)/.exec(page.url())?.[1];
  await screen('shell', 'sidebar/shell: first load, the space home');

  await page.getByRole('button', { name: /^Wren/ }).first().click();
  await page.locator('[data-composer-form]').first().waitFor({ timeout: 10000 });
  await page.locator('textarea').first().click();
  await page.keyboard.type('a message with a ```js\ncode fence\n``` block', { delay: 5 });
  await page.keyboard.press('Enter');
  await screen('chat', 'home/chat: a bot chat with a sent message', '[data-composer-form]');

  await page.goto(`${APP}/${space ? `s/${space}/` : ''}${q}`);
  if (WIDTH < 600) await page.getByRole('button', { name: /^(Back|Chats)/ }).first().click({ timeout: 3000 }).catch(() => {}); // the phone list
  await page.getByRole('button', { name: /Kitchen/ }).or(page.getByText(/^@?Kitchen$/)).first().click({ timeout: 5000 });
  await screen('team', 'team/bot list: the Kitchen team', '[data-team-home-title]');

  await page.goto(`${APP}/${space ? `s/${space}/inbox` : 'inbox'}${q}`);
  await screen('inbox', 'inbox/needs you', '[data-inbox]');

  await page.goto(`${APP}/${space ? `s/${space}/dev` : 'dev'}${q}`);
  await screen('dev', 'dev desk', '[data-dev-desk]');

  if (pageErrors.length) report('console', 'no uncaught page errors across the run', false, { pageErrors });
} catch (e) {
  await page.screenshot({ path: path.join(OUT, `run-fail-${THEME}-${WIDTH}.png`) }).catch(() => {});
  report('run', 'the run finished', false, { error: e.stack?.split('\n').slice(0, 4).join(' / ') });
} finally {
  await ctx.close();
  await browser.close();
  stop();
}
fs.writeFileSync(path.join(OUT, `results-${THEME}-${WIDTH}.json`), JSON.stringify(results, null, 1));
const failed = results.filter((r) => !r.pass).length;
console.log(`${THEME} ${WIDTH}: ${results.length - failed}/${results.length} screens clean (out: ${OUT})`);
process.exit(failed ? 1 : 0);
