// The whole app in a real browser with a made-up server, for what jsdom can't answer: widths. The app is bundled from
// src/, styled with the real Tailwind build and every stylesheet main.tsx loads, and served from memory.
import { build } from 'esbuild';
import { execFile } from 'node:child_process';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { whatsNewModule } from './bundle.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));

/** Chrome or Chromium on this computer: CHROMIUM first, then the usual places. Null when there is none. */
export function findChrome() {
  const places = [process.env.CHROMIUM, '/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser',
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/Applications/Chromium.app/Contents/MacOS/Chromium',
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe'];
  return places.find((p) => p && existsSync(p)) ?? null;
}

const ENTRY = `
import { createRoot } from 'react-dom/client';
import { SpaceApp } from './src/App';
import { applyAppearance } from './src/appearance';
import { trackAppHeight } from './src/pwa';
const noop = () => {}, q = new URLSearchParams(location.search);
localStorage.setItem('kwant_theme', q.get('theme'));
if (q.get('side')) localStorage.setItem('kw.sidebar.width.spc_default', q.get('side'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
// What a test sends live events through: every stream, and the newest one
window.liveStreams = [];
window.EventSource = class { constructor() { window.liveStreams.push(this); window.__sse = this; this.readyState = 0; setTimeout(() => { this.readyState = 1; this.onopen?.(new Event('open')); }, 0); } addEventListener() {} removeEventListener() {} close() {} };
const space = { id: 'spc_default', name: 'Home', icon: '', color: '', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 5, ready_accounts: 1, unread: 0 } };
const chat = q.get('chat'); space.approvals = 'smart';
if (q.get('track')) trackAppHeight();
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-[var(--kwnt-app-height,100dvh)] w-screen flex flex-col text-zinc-100 overflow-hidden font-sans"><div className="kw-desk-row flex-1 min-h-0 flex"><SpaceApp space={space} spaces={[space]} initialView={null} initialTarget={chat === 'studio' || chat === 'ch1' ? { channelId: chat } : { botId: chat }} onSwitchSpace={noop} onCreateSpace={noop} onOpenArchived={noop} onSpacesChanged={noop} onSpaceArchived={noop} onChatChange={noop} /></div></div>);
`;

/** The app's script and stylesheet. `entry` is what the page runs: one space, unless a test brings its own. `whatsNew` is
 *  made-up "What's new" content instead of the real files. `dev`: with React's own warnings in the console, which the app
 *  people get doesn't have. */
export async function buildApp(entry = ENTRY, whatsNew, { dev = false } = {}) {
  const stubs = { name: 'real-app', setup(b) {
    b.onResolve({ filter: /^virtual:kwant-whatsnew$/ }, (a) => ({ path: a.path, namespace: 'whatsnew' }));
    b.onLoad({ filter: /.*/, namespace: 'whatsnew' }, () => ({ contents: whatsNewModule(whatsNew), loader: 'js' }));
    b.onResolve({ filter: /^mermaid$/ }, (a) => ({ path: a.path, namespace: 'none' }));
    b.onLoad({ filter: /.*/, namespace: 'none' }, () => ({ contents: 'export default {}', loader: 'js' }));
  } };
  const sheets = [...readFileSync(`${root}src/main.tsx`, 'utf8').matchAll(/import '\.\/(.+\.css)'/g)].map((m) => readFileSync(`${root}src/${m[1]}`, 'utf8'));
  const tailwind = promisify(execFile)(process.execPath, [`${root}node_modules/tailwindcss/lib/cli.js`, '-i', '-'], { cwd: root, maxBuffer: 1 << 26 });
  tailwind.child.stdin.end(sheets.join('\n'));
  const [js, css] = await Promise.all([
    build({ stdin: { contents: entry, resolveDir: root, loader: 'tsx' }, bundle: true, minify: true, write: false, format: 'iife', platform: 'browser', jsx: 'automatic', logLevel: 'silent',
      define: { 'process.env.NODE_ENV': dev ? '"development"' : '"production"', 'import.meta.env': '{}' }, loader: { '.css': 'empty' }, plugins: [stubs] }).then((r) => r.outputFiles[0].text),
    tailwind.then((r) => r.stdout),
  ]);
  return { js, css };
}

export const NOW = Date.parse('2026-12-26T12:00:00Z');
const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const bot = (id, name, title, avatar_sprite) => ({ id, name, title, persona_prompt: '', avatar_sprite, driver_type: 'claude', preferred_model: '', created_at: at(900000) });
export const bots = [bot('art', 'GameArt', 'Artist', 'fox'), bot('economy', 'GameEconomy', 'Economy designer', 'owl'), bot('lead', 'GameLead', 'Team lead', 'cat'), bot('tester', 'GameTester', 'Tester', 'mouse'), bot('script', 'GameScripter', 'Luau coder', 'fox')];
export const turn = (kwant_id, sec, over = {}) => ({ turn_id: `t-${kwant_id}`, kwant_id, context_id: kwant_id, thread_id: null, state: 'running', since: at(sec), queued_position: null, ...over });
const says = (channel_id, direct_kwant_id, id, who, text, sec) => ({ id, channel_id, direct_kwant_id, thread_id: null, sender_role: who === 'user' ? 'user' : 'kwant', sender_id: who, text, created_at: at(sec), meta: null });

/** A team of five with a linked repo, and two bots working. `name` is the team's. */
export function server({ name = 'Roblox Studio', turns = [turn('economy', 13), turn('lead', 265)], more = {} } = {}) {
  const team = { id: 'studio', name, description: 'Hired together: a tiny game team', icon: '🎮', lead_kwant_id: 'lead', member_kwants: bots.map((k) => k.id), repo_url: 'https://github.com/example/tiny-roblox-studio', created_at: at(900000) };
  const chat = (channel, direct, id) => [says(channel, direct, `${id}1`, 'user', 'Please add a coin shop next to the start.', 540), says(channel, direct, `${id}2`, direct ?? 'lead', 'The shop is in. GameEconomy is setting the prices, and I’m checking the map.', 300)];
  return {
    '/api/kwants': bots, '/api/teams': [team], '/api/threads': [], '/api/settings': {}, '/api/turns': { turns },
    '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: bots.map((k) => k.id), created_at: '' }, { id: 'studio', name: `team-${name}`, description: team.description, lead_kwant_id: 'lead', member_kwants: team.member_kwants, routing_mode: 'lead', created_at: '' }],
    '/api/engines': { engines: [{ id: 'claude', name: 'Claude', kind: 'cli', enabled: true, status: 'ready', ready: true, models: [] }] },
    '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
    '/api/away': { since: at(54000), last_seen: at(54000), now: at(0), stuck_after_minutes: 30, waiting: [], finished: [], failed: [], unseen: { waiting: 0, finished: 0, failed: 0, total: 0 } },
    '/api/channels/studio/messages': chat('studio', null, 's'), '/api/channels/ch1/messages': [],
    ...Object.fromEntries(bots.flatMap((k) => [[`/api/channels/${k.id}/messages`, chat(null, k.id, k.id)], [`/api/kwants/${k.id}/threads`, []]])),
    ...more,
  };
}

/** Opens the app at `width` on a chat. The page has reduced motion unless `motion` is set; `touch` makes it a phone's.
 *  `track`: the app's height follows what is in view, as it does outside tests (trackAppHeight). */
export async function openApp(browser, { js, css }, { width, height = 800, theme = 'dark', chat = 'studio', panel = false, side = 0, motion = false, touch = false, api = server(), scale = 1, track = false }) {
  const fonts = `${root}src/assets/fonts/`;
  const html = readFileSync(`${root}index.html`, 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, colorScheme: theme, reducedMotion: motion ? 'no-preference' : 'reduce', isMobile: touch, hasTouch: touch, timezoneId: 'UTC', locale: 'en-US' });
  const page = await context.newPage();
  page.errors = [];
  page.on('pageerror', (e) => page.errors.push(e.message));
  // Only the date is made up. Playwright's own clock also swaps requestAnimationFrame for a timer, and then a "frame" can
  // pass before the browser has laid anything out.
  await page.addInitScript((now) => {
    const Real = Date;
    globalThis.Date = class extends Real { constructor(...a) { super(...(a.length ? a : [now])); } static now() { return now; } };
  }, NOW);
  await page.route('**/*', (route) => {
    const path = new URL(route.request().url()).pathname, file = path.split('/').pop();
    if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
    if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: js });
    if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: css });
    if (api[path]) return route.fulfill({ contentType: 'application/json', body: JSON.stringify(api[path]) });
    if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
    return route.fulfill({ status: 404, contentType: 'application/json', body: '{"error":"not found"}' });
  });
  await page.goto(`http://localhost/?theme=${theme}&chat=${chat}${side ? `&side=${side}` : ''}${track ? '&track=1' : ''}`, { waitUntil: 'commit' });
  await page.locator('[data-chat-header]').waitFor();
  if (Object.keys(api['/api/turns'].turns).length && width >= 768) await page.locator('[data-chat-header] [data-monitor-pill]').waitFor();
  if (panel) await showPanel(page, true);
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** Opens or closes the panel beside the chat. */
export async function showPanel(page, open) {
  const toggle = page.locator('[data-panel-toggle]');
  if ((await toggle.getAttribute('aria-pressed')) !== String(open)) await toggle.click();
}

/** Waits until the chat header has looked the same for `frames` frames in a row, then reads it. Every number is in px. */
export async function readHeader(page, frames = 6) {
  return page.evaluate(async (frames) => {
    const read = () => {
      const h = document.querySelector('[data-chat-header]'), box = (e) => e.getBoundingClientRect(), name = h.querySelector('h2 > span');
      const shown = [...h.querySelectorAll('button')].filter((b) => box(b).width && !b.closest('[data-monitor-popover]'));
      return { width: Math.round(box(h).width), step: h.dataset.fit ?? null, name: Math.round(box(h.querySelector('h2').parentElement).width), nameWhole: name.scrollWidth <= name.clientWidth,
        endGap: Math.round(box(h).right - box(shown.at(-1)).right), buttons: shown.map((b) => ({ name: b.getAttribute('aria-label') || b.textContent, words: b.innerText.trim(), spills: b.scrollWidth > b.clientWidth + 1, width: Math.round(box(b).width), height: Math.round(box(b).height) })),
        sideways: document.documentElement.scrollWidth > innerWidth };
    };
    let last = '', same = 0;
    for (const until = performance.now() + 20000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = read(), key = JSON.stringify(now);
      same = key === last ? same + 1 : 0;
      last = key;
      if (same >= frames) return now;
    }
    throw new Error(`the header never stood still: ${last}`);
  }, frames);
}
