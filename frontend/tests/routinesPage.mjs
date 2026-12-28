// The real Routines page in a real browser with a made-up server, for what jsdom can't answer: widths. src/ is bundled,
// styled with the real Tailwind build and served from memory.
import { execFile } from 'node:child_process';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { whatsNewModule } from './bundle.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
export const chrome = [process.env.CHROMIUM, '/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser',
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/Applications/Chromium.app/Contents/MacOS/Chromium',
  'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe'].find((p) => p && existsSync(p));

const ENTRY = `
import { createRoot } from 'react-dom/client';
import { RoutinesPage } from './src/components/RoutinesPage';
import { applyAppearance } from './src/appearance';
const q = new URLSearchParams(location.search), noop = () => {};
localStorage.setItem('kwant_theme', q.get('theme'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
window.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-screen w-screen flex transition-none text-zinc-100 overflow-hidden font-sans"><RoutinesPage kwants={[{ id: 'k1', name: 'Ann' }]} channels={[]} focus={{ id: 'hint', mode: 'pause', nonce: 1 }} phone={innerWidth < 640} onBack={noop} /></div>);
`;

/** The page's script and stylesheet: src/ bundled, and the real Tailwind build of every sheet main.tsx loads. `entry` is
 *  the script that draws the page. */
export async function buildPage(entry = ENTRY) {
  const stubs = { name: 'routines-page', setup(b) {
    b.onResolve({ filter: /^virtual:kwant-whatsnew$/ }, (a) => ({ path: a.path, namespace: 'whatsnew' }));
    b.onLoad({ filter: /.*/, namespace: 'whatsnew' }, () => ({ contents: whatsNewModule(), loader: 'js' }));
    b.onResolve({ filter: /^mermaid$/ }, (a) => ({ path: a.path, namespace: 'none' }));
    b.onLoad({ filter: /.*/, namespace: 'none' }, () => ({ contents: 'export default {}', loader: 'js' }));
  } };
  const sheets = [...readFileSync(`${root}src/main.tsx`, 'utf8').matchAll(/import '\.\/(.+\.css)'/g)].map((m) => readFileSync(`${root}src/${m[1]}`, 'utf8'));
  const tailwind = promisify(execFile)(process.execPath, [`${root}node_modules/tailwindcss/lib/cli.js`, '-i', '-'], { cwd: root, maxBuffer: 1 << 26 });
  tailwind.child.stdin.end(sheets.join('\n'));
  const [js, css] = await Promise.all([
    build({ stdin: { contents: entry, resolveDir: root, loader: 'tsx' }, bundle: true, minify: true, write: false, format: 'iife', platform: 'browser', jsx: 'automatic', logLevel: 'silent',
      define: { 'process.env.NODE_ENV': '"production"', 'import.meta.env': '{}' }, loader: { '.css': 'empty' }, plugins: [stubs] }).then((r) => r.outputFiles[0].text),
    tailwind.then((r) => r.stdout),
  ]);
  return { js, css };
}

const CHECK = "the bot's turn failed: the browser was busy at `browser_click`, a step that may reach outside (a send, a post, a payment), so it wasn't run again by itself. Check whether it went through before running it again: API Error: 500 Internal server error";
const routine = (id, name, over = {}) => ({
  id, kwant_id: 'k1', channel_id: null, name, instructions: 'Read the new orders and write a short note about them.', enabled: true,
  schedule: { type: 'daily', time: '09:00', tz: 'UTC' }, next_run_at: '2026-12-28T09:00:00Z', last_run_at: '2026-12-26T09:00:00Z',
  last_status: 'ok', last_error: null, created_at: '2026-12-01T09:00:00Z', ...over,
});
export const ROUTINES = [
  routine('plain', 'Morning orders'),
  routine('check', 'Post the daily offer', { last_status: 'error', last_error: CHECK }),
  routine('paused', 'Weekly prices', { enabled: false }),
  routine('started', 'Tidy the inbox'),
  routine('hint', 'Sum up the week'),
];

export async function openPage(browser, { js, css }, { width, height = 900, theme = 'dark', scale = 1, touch = false }) {
  const fonts = `${root}src/assets/fonts/`;
  const html = readFileSync(`${root}index.html`, 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, hasTouch: touch, colorScheme: theme, reducedMotion: 'reduce', timezoneId: 'UTC', locale: 'en-US' });
  const page = await context.newPage();
  page.errors = [];
  page.on('pageerror', (e) => page.errors.push(e.message));
  await page.route('**/*', (route) => {
    const path = new URL(route.request().url()).pathname, file = path.split('/').pop();
    const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
    if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: js });
    if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: `${css}\n*, ::before, ::after { transition: none !important; }` }); // a width read right after a change is the final one
    if (path === '/api/routines') return json(ROUTINES);
    if (/^\/api\/routines\/[^/]+\/run$/.test(path)) return json({ id: 'run1', status: 'skipped' });
    if (/^\/api\/routines\/[^/]+\/runs$/.test(path)) return json([]);
    if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
    return json({ error: 'not found' }, 404);
  });
  await page.goto(`http://localhost/?theme=${theme}`, { waitUntil: 'commit' });
  // Two rows get a line under their buttons: one was just started, one was opened from a card's Pause.
  await page.locator('[data-routine-run="started"]').click();
  await page.getByText('Already running; this one was skipped.').waitFor();
  await page.getByText('Turn the switch off to pause it.').waitFor();
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** The add box, in px: the room its text has, how wide that text is, and where the box, the text and Enter are. */
export async function readAddBox(page) {
  return page.evaluate(async () => {
    for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
    const form = document.querySelector('[data-routine-add-row]'), input = form.querySelector('input'), style = getComputedStyle(input), text = document.createElement('span');
    text.textContent = input.placeholder;
    Object.assign(text.style, { position: 'fixed', whiteSpace: 'pre', fontFamily: style.fontFamily, fontSize: style.fontSize, fontWeight: style.fontWeight, letterSpacing: style.letterSpacing });
    document.body.append(text);
    const width = text.getBoundingClientRect().width, left = form.getBoundingClientRect().left;
    text.remove();
    return { text: input.placeholder, name: input.getAttribute('aria-label'), width, room: input.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight),
      boxes: [form, input, form.querySelector('button')].map((e) => e.getBoundingClientRect()).map((b) => [b.left - left, b.width, b.height].map(Math.round)) };
  });
}

/** Every row's four buttons, in px: where they are, how much room their words have, and the icons that show. */
export async function readRows(page) {
  return page.evaluate(async () => {
    for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
    const px = (n) => Math.round(n * 100) / 100, box = (e) => e.getBoundingClientRect();
    return Object.fromEntries([...document.querySelectorAll('[data-routine-run]')].map((run) => {
      const group = run.parentElement, card = box(run.closest('li')), buttons = [...group.querySelectorAll(':scope > button')];
      return [run.dataset.routineRun, {
        room: px(box(group).width), cardLeft: px(card.left), sideways: document.documentElement.scrollWidth > innerWidth || group.scrollWidth > group.clientWidth,
        notices: [...group.querySelectorAll(':scope > [role="status"]')].map((n) => ({ text: n.textContent, left: px(box(n).left - box(group).left), width: px(box(n).width), top: px(box(n).top) })),
        buttons: buttons.map((b) => {
          const words = document.createRange(), text = [...b.childNodes].findLast((n) => n.nodeType === 3 && n.data.trim()), style = getComputedStyle(b), at = box(b);
          words.selectNodeContents(text);
          const w = words.getBoundingClientRect();
          return { name: text.data.trim(), left: px(at.left), top: px(at.top), width: px(at.width), height: px(at.height), lines: words.getClientRects().length,
            before: px((([...b.querySelectorAll('svg')].map(box).find((s) => s.width) ?? w).left) - at.left - parseFloat(style.borderLeftWidth)), after: px(at.right - parseFloat(style.borderRightWidth) - w.right),
            icons: [...b.querySelectorAll('svg')].filter((s) => getComputedStyle(s).display !== 'none' && s.getClientRects().length).map((s) => ({ width: px(box(s).width), height: px(box(s).height), size: Number(s.getAttribute('width')) })) };
        }),
      }];
    }));
  });
}
