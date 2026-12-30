// The AI accounts page and a bot's settings box in a real browser with made-up accounts, for what jsdom can't answer:
// widths. src/ is bundled, styled with the real Tailwind build and served from memory.
import { execFile } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { whatsNewModule } from './bundle.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));

// The accounts sit where Settings has them, inside "Sign-ins and settings", so they get the same width.
const ENTRY = `
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { AppsAccounts } from './src/components/AppsAccounts';
import { EnginesPanel } from './src/components/EnginesPanel';
import { ModelPicker } from './src/components/ModelPicker';
import { applyAppearance } from './src/appearance';
const q = new URLSearchParams(location.search), noop = () => {}, nope = async () => {};
localStorage.setItem('kwant_theme', q.get('theme'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
const { profiles, engines, now } = window.PAGE;
// An AI's switch flips and is sent to the server, like useEngines does it.
const Accounts = () => {
  const [list, setList] = useState(engines);
  const setEnabled = async (id, enabled) => { setList((l) => l.map((e) => (e.id === id ? { ...e, enabled } : e))); await fetch('/api/engines/' + id, { method: 'PUT', body: JSON.stringify({ enabled }) }); return true; };
  const api = { engines: list, error: null, rechecking: false, recheck: nope, reload: nope, setEnabled, apply: noop };
  return <AppsAccounts spaceName="Home" spaceMode="ask" kwants={[]} phone={innerWidth < 640} focusClaudeSignIn={1} data={{ connections: [], counts: {}, vault: { status: 'ok' }, catalog: [] }}
  profiles={profiles} engines={engines} advanced={() => null} manageAccounts={() => <EnginesPanel api={api} accounts={{ profiles, error: null, reload: nope }} now={now} hideRoutes />} />;
};
const Bot = ({ value }) => { const [v, set] = useState(value); return <div data-bot={value} className="max-w-xl"><ModelPicker value={v} profileId={null} profiles={profiles} engines={engines} onChange={set} onPickAccount={noop} onOpenSettings={noop} /></div>; };
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-screen w-screen text-zinc-100 overflow-y-auto font-sans"><div className="p-4 sm:p-6 max-w-3xl space-y-4">
  {q.get('view') === 'bot' ? <><Bot value="auto" /><Bot value="claude" /></> : <Accounts />}
</div></div>);
`;

/** The page's script and stylesheet. `plugins` go first, so a picture can load an older file. */
export async function buildPage(plugins = []) {
  const stubs = { name: 'accounts-page', setup(b) {
    b.onResolve({ filter: /^virtual:kwant-whatsnew$/ }, (a) => ({ path: a.path, namespace: 'whatsnew' }));
    b.onLoad({ filter: /.*/, namespace: 'whatsnew' }, () => ({ contents: whatsNewModule(), loader: 'js' }));
    b.onResolve({ filter: /^mermaid$/ }, (a) => ({ path: a.path, namespace: 'none' }));
    b.onLoad({ filter: /.*/, namespace: 'none' }, () => ({ contents: 'export default {}', loader: 'js' }));
  } };
  const sheets = [...readFileSync(`${root}src/main.tsx`, 'utf8').matchAll(/import '\.\/(.+\.css)'/g)].map((m) => readFileSync(`${root}src/${m[1]}`, 'utf8'));
  const tailwind = promisify(execFile)(process.execPath, [`${root}node_modules/tailwindcss/lib/cli.js`, '-i', '-'], { cwd: root, maxBuffer: 1 << 26 });
  tailwind.child.stdin.end(sheets.join('\n'));
  const [js, css] = await Promise.all([
    build({ stdin: { contents: ENTRY, resolveDir: root, loader: 'tsx' }, bundle: true, minify: true, write: false, format: 'iife', platform: 'browser', jsx: 'automatic', logLevel: 'silent',
      define: { 'process.env.NODE_ENV': '"production"', 'import.meta.env': '{}' }, loader: { '.css': 'empty' }, plugins: [...plugins, stubs] }).then((r) => r.outputFiles[0].text),
    tailwind.then((r) => r.stdout),
  ]);
  return { js, css };
}

const NOW = Date.parse('2026-12-28T12:00:00Z');
const engine = (id, name, over = {}) => ({ id, name, kind: 'api', status: 'not_installed', detail: 'No API key: add one in Settings', version: null, models: [], checked_at: '2026-12-28T11:50:00Z', enabled: true, ready: false, uses: null, ...over });
const account = (id, name, over = {}) => ({
  id, name, engine: 'claude', kind: 'api_key', enabled: true, is_default: false, priority: 10, home_dir: null, has_key: true, signed_in: null,
  account_label: null, limited_until: null, last_error: null, custom: null, usage: null, created_at: '2026-12-01T08:00:00Z', ...over,
});
export const LONG = 'Neighbourhood Bakery Website Relaunch with the Whole Team';
/** One signed in, one refused key, one long name, one that's off, and a server of their own with a refused key. */
export const ACCOUNTS = [
  account('home', 'Home', { kind: 'cli_home', has_key: false, signed_in: true, account_label: 'ann@example.test', is_default: true }),
  account('work', 'Work', { last_error: 'auth', priority: 20 }),
  account('long', LONG, { priority: 30 }),
  account('off', 'Spare', { enabled: false, priority: 40 }),
  account('server', 'Team server', { engine: 'custom', kind: 'custom_api', priority: 50, custom: { protocol: 'openai-chat', base_url: 'https://llm.example.test/v1', model: null, status: 'key_rejected', detail: 'The server refused the key (HTTP 401). Replace it.', checked_at: null, models: [], supports_tools: true } }),
];
const ENGINES = [
  engine('claude', 'Claude Code', { kind: 'cli', status: 'ready', detail: 'Signed in', version: '2.1', ready: true, uses: { profile_id: 'home', label: 'Home' } }),
  engine('anthropic_api', 'Anthropic API'), engine('custom_api', 'Custom API'),
];
const machine = account('machine', 'This machine', { kind: 'system', has_key: false, signed_in: true, account_label: 'ann@example.test', is_default: true });
/** Claude Code with nothing but "This machine", on or off. */
export const ONE = { profiles: [machine], engines: [ENGINES[0]] };
export const ONE_OFF = { profiles: [{ ...machine, enabled: false }], engines: [ENGINES[0]] };
/** Limits read hours ago: the bars are dim and Check now is a whole button. */
const usage = { checked_at: '2026-12-28T04:00:00Z', source: 'turn', status: 'ok', windows: [{ kind: 'five_hour', used_pct: 40, resets_at: '2026-12-28T15:00:00Z' }, { kind: 'weekly', used_pct: 20, resets_at: '2026-12-31T08:00:00Z' }] };
/** "This machine" and two sign-ins on one card, one of them off, one more that isn't signed in, and accounts with a key. */
export const MANY = {
  profiles: [
    machine, account('home', 'Home', { kind: 'cli_home', has_key: false, signed_in: true, account_label: 'ben@example.test', usage }),
    account('old', 'Old laptop', { kind: 'cli_home', has_key: false, signed_in: true, enabled: false, priority: 15 }),
    account('out', 'Signed out', { kind: 'cli_home', has_key: false, signed_in: false, priority: 16 }), ...ACCOUNTS.slice(1),
  ],
  engines: ENGINES,
};
const ai = (id, name, over = {}) => engine(id, name, { kind: 'cli', status: 'ready', detail: 'Ready', ready: true, ...over });
/** One AI of each kind: ready, not signed in (Claude's button on its own card), ready without accounts, off with and without
 *  accounts, and not installed (its link, no switch). */
export const AIS = {
  profiles: [
    account('codex', 'This machine', { engine: 'codex', kind: 'system', has_key: false, signed_in: true, account_label: 'ann@example.test', is_default: true }),
    account('openai', 'Work', { engine: 'codex' }), account('grok', 'Home', { engine: 'grok', kind: 'cli_home', has_key: false, signed_in: true }),
  ],
  engines: [
    ai('codex', 'Codex', { version: '0.98', models: ['GPT-5 Codex', 'GPT-5', 'GPT-5 mini'].map((label) => ({ id: label, label })), uses: { profile_id: 'codex', label: 'This machine' } }),
    ai('claude', 'Claude Code', { status: 'signed_out', detail: 'Not signed in: run `claude login`', ready: false }),
    ai('ollama', 'Ollama', { kind: 'local', models: [{ id: 'llama', label: 'Llama 3.3' }] }), ai('openai_api', 'OpenAI API', { kind: 'api', enabled: false }), engine('mistral_api', 'Mistral API', { enabled: false }),
    ai('grok', 'Grok', { status: 'not_installed', detail: "Grok isn't installed", ready: false }),
  ],
};
/** Claude Code signed in, without a "This machine" row: Sign out is on its own card. */
export const SIGNED_IN = { profiles: [ACCOUNTS[0]], engines: [ENGINES[0]] };
/** For the bot's settings: Claude Code isn't installed and the only key was refused, so nothing can run. */
const STOPPED = { profiles: [ACCOUNTS[1]], engines: [engine('claude', 'Claude Code', { kind: 'cli', detail: "Claude Code isn't installed" }), engine('anthropic_api', 'Anthropic API')] };

export async function openPage(browser, { js, css }, { width, height = 900, theme = 'dark', view = 'accounts', touch = false, scale = 1, data = { profiles: ACCOUNTS, engines: ENGINES } }) {
  const fonts = `${root}src/assets/fonts/`;
  const html = readFileSync(`${root}index.html`, 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, hasTouch: touch, colorScheme: theme, reducedMotion: 'reduce', timezoneId: 'UTC', locale: 'en-US' });
  const page = await context.newPage();
  page.errors = [];
  page.on('pageerror', (e) => page.errors.push(e.message));
  await page.clock.setFixedTime(NOW);
  await page.addInitScript((d) => { window.PAGE = d; }, { now: NOW, ...(view === 'bot' ? STOPPED : data) });
  await page.route('**/*', (route) => {
    const path = new URL(route.request().url()).pathname, file = path.split('/').pop();
    if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
    if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: js });
    if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: `${css}\n*, ::before, ::after { transition: none !important; }` });
    if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
    return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
  });
  await page.goto(`http://localhost/?${new URLSearchParams({ theme, view })}`, { waitUntil: 'commit' });
  await page.locator(view === 'bot' ? '[data-bot="claude"] [role="status"]' : `[data-manage-accounts] [data-profile-id="${data.profiles.at(-1).id}"]`).waitFor();
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** Every account's row, the page's header and what sticks out sideways, in px. */
export async function readAccounts(page) {
  return page.evaluate(async () => {
    for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
    const px = (n) => Math.round(n * 100) / 100, at = (e) => { const b = e.getBoundingClientRect(); return { left: px(b.left), top: px(b.top), right: px(b.right), bottom: px(b.bottom), width: px(b.width), height: px(b.height) }; };
    const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); return px(r.getBoundingClientRect().width); };
    const shown = (e) => !!e && e.getClientRects().length > 0;
    const panel = document.querySelector('section[aria-labelledby="engines-title"]'), header = panel.firstElementChild, time = header.querySelector('[title^="Checked"]');
    const rows = Object.fromEntries([...panel.querySelectorAll('[data-profile-id]')].map((row) => {
      const name = row.querySelector(`#account-${row.dataset.profileId}-name`), sw = row.querySelector('[role="switch"]'), style = getComputedStyle(row), box = at(row);
      return [row.dataset.profileId, {
        name: { ...at(name), text: name.textContent, words: words(name), cut: name.scrollWidth > name.clientWidth, lines: name.getClientRects().length },
        line: at(name.closest('div').nextElementSibling), pencil: at(name.nextElementSibling), chip: { ...at(sw.previousElementSibling), text: sw.previousElementSibling.textContent }, switch: at(sw),
        inside: { left: px(box.left + parseFloat(style.borderLeftWidth) + parseFloat(style.paddingLeft)), right: px(box.right - parseFloat(style.borderRightWidth) - parseFloat(style.paddingRight)) },
        main: [...row.querySelectorAll('button:not([role="switch"])')].filter((b) => b.classList.contains('bg-sky-600')).map((b) => b.textContent.trim()),
      }];
    }));
    const edge = at(header).right;
    return { rows, header: { right: edge, time: shown(time) ? { text: time.innerText.trim(), cut: time.scrollWidth > time.clientWidth } : null, recheck: { ...at(header.querySelector('button')), text: header.querySelector('button').textContent } },
      sideways: document.documentElement.scrollWidth > innerWidth || [...document.querySelectorAll('.kw-canvas')].some((e) => e.scrollWidth > e.clientWidth),
      out: [...panel.querySelectorAll('button, p, span, li')].filter((e) => shown(e) && e.getBoundingClientRect().right > at(panel).right + 0.5).map((e) => e.textContent.trim()) };
  });
}

/** The box in a bot's settings, for a bot on Auto and one set to Claude: where its text ends and where its link is. */
export async function readHints(page) {
  return page.evaluate(async () => {
    for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
    return Object.fromEntries([...document.querySelectorAll('[data-bot]')].map((bot) => {
      const link = bot.querySelector('[role="status"] button'), text = document.createRange(), p = link.closest('p');
      text.setStart(p, 0); text.setEndBefore(link);
      const rects = [...text.getClientRects()].filter((r) => r.width > 0.5), last = rects.at(-1), at = link.getBoundingClientRect(), box = p.getBoundingClientRect();
      return [bot.dataset.bot, { link: link.textContent.trim(), text: text.toString().trim(), height: Math.round(at.height * 100) / 100, below: at.top >= last.bottom - 1, beside: at.left >= last.right - 1 && at.top < last.bottom && at.bottom > last.top, left: Math.round(at.left - box.left), wide: Math.round(at.width) < Math.round(box.width),
        sideways: document.documentElement.scrollWidth > innerWidth }];
    }));
  });
}
