// The screens whose controls have no focus ring of their own, in a real browser with a made-up server: what a ring looks
// like and whether something cuts it off, jsdom can't say. src/ is bundled and styled with the real Tailwind build.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { buildPage } from './routinesPage.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));

const ENTRY = `
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { NewSpaceModal } from './src/components/Spaces';
import { NewAgentModal } from './src/components/NewAgentModal';
import { McpServersModal } from './src/components/McpServersModal';
import { FolderBrowserModal } from './src/components/FolderBrowserModal';
import { LooseEndsView } from './src/components/LooseEndsView';
import { LetterPages } from './src/components/LetterView';
import { VirtualMachinePane } from './src/components/VirtualMachinePane';
import { Button } from './src/components/Button';
import { ReviewCard } from './src/components/dev/ReviewCard';
import { parseReview } from './src/dev/types';
import { REVIEW_294 } from './src/dev/fixtures';
import { applyAppearance } from './src/appearance';
const q = new URLSearchParams(location.search), noop = () => {};
localStorage.setItem('kwant_theme', q.get('theme'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
window.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
const pages = [{ id: 'a1', name: 'water-bill.pdf', mime: 'application/pdf', url: '/bill.pdf' }, { id: 'a2', name: 'page-2.png', mime: 'image/png', url: '/page-2.png' }];
const Loose = () => { const [tab, setTab] = useState('open'); return <LooseEndsView cases={[]} loading={false} running={false} error={null} tab={tab} sources={null} onTab={setTab} onRefresh={noop} onScan={noop} onAction={noop} />; };
const PAGES = {
  space: () => <NewSpaceModal spaces={[]} onClose={noop} onCreated={noop} />,
  tools: () => <McpServersModal isOpen onClose={noop} kwants={[{ id: 'k1', name: 'Ann' }]} />,
  picker: () => <NewAgentModal isOpen onClose={noop} onSubmit={noop} onManageServers={noop} />,
  folder: () => <FolderBrowserModal isOpen initialPath="/home/ann/shop" onClose={noop} onSelectPath={noop} />,
  loose: () => <Loose />,
  letter: () => <div className="p-4"><LetterPages extraction={{ pages, text: '' }} /></div>,
  computer: () => <VirtualMachinePane isOpen onClose={noop} isRunning={false} />,
  review: () => <div className="p-4"><ReviewCard card={parseReview(REVIEW_294)} onFinding={noop} sample forge="github" /></div>,
  // The shared button (a ring of its own) and a dialog's own panel, which takes focus and shows none.
  kit: () => <div className="p-6 space-y-6"><Button id="own">Save</Button><button id="own-near" type="button" className="block rounded-lg px-3 py-2 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500">Near</button>
    <input id="own-field" aria-label="Name" className="block border border-zinc-700 focus:border-sky-500 focus:outline-none" /><div id="panel" tabIndex={-1} data-escape-focus="">Panel</div></div>,
};
const View = PAGES[q.get('view')];
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-screen w-screen text-zinc-100 overflow-y-auto font-sans"><View /></div>);
`;

/** The page's script and stylesheet. */
export const buildRings = () => buildPage(ENTRY);

const mcp = (id, name, over = {}) => ({ id, name, transport: 'stdio', command: 'npx', args: ['-y', `${id}-mcp`], url: null, env: {}, headers: {}, enabled: true, timeout_secs: 60, created_at: null, disabled_for_kwants: [], ...over });
const API = {
  '/api/settings': {}, '/api/skills': [], '/api/mcp/servers': [mcp('files', 'Files'), mcp('shop', 'Shop'), mcp('calendar', 'Calendar', { enabled: false })],
  '/api/system/directories': { current_path: '/home/ann/shop', parent_path: '/home/ann', directories: ['orders', 'prices'], quick_paths: [{ name: 'Home', path: '/home/ann' }] },
};
const READY = { space: '#space-name', tools: '[data-server-card="calendar"]', picker: '#agent-more-options li [role="switch"]', folder: '[title="/home/ann/shop"]', loose: '[role="tablist"]', letter: 'a[href="/bill.pdf"]', computer: 'button', review: 'figure pre', kit: '#own' };

/** One screen. */
export async function openRings(browser, { js, css }, { view, width, height = 900, theme = 'dark', scale = 1, touch = false }) {
  const fonts = `${root}src/assets/fonts/`;
  const html = readFileSync(`${root}index.html`, 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, hasTouch: touch, colorScheme: theme, reducedMotion: 'reduce', timezoneId: 'UTC', locale: 'en-US' });
  const page = await context.newPage();
  page.setDefaultTimeout(20000);
  page.errors = [];
  page.on('pageerror', (e) => page.errors.push(e.message));
  await page.route('**/*', (route) => {
    const path = new URL(route.request().url()).pathname, file = path.split('/').pop();
    if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
    if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: js });
    if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: `${css}\n*, ::before, ::after { transition: none !important; caret-color: transparent !important; }` });
    if (path === '/page-2.png') return route.fulfill({ contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect width="300" height="200" fill="#888"/></svg>' });
    if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
    if (API[path]) return route.fulfill({ contentType: 'application/json', body: JSON.stringify(API[path]) });
    return route.fulfill({ status: 404, contentType: 'application/json', body: '{"error":"not found"}' });
  });
  await page.goto(`http://localhost/?${new URLSearchParams({ theme, view })}`, { waitUntil: 'commit' });
  if (view === 'picker') await page.locator('[aria-controls="agent-more-options"][aria-expanded]').click();
  await page.locator(READY[view]).first().waitFor();
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** In the page: the control with focus, its ring, and what cuts the ring off. Null when nothing has focus. */
export function readRing() {
  const e = document.activeElement;
  if (!e || e === document.body) return null;
  const s = getComputedStyle(e), b = e.getBoundingClientRect(), shown = s.outlineStyle !== 'none' && s.outlineColor !== 'rgba(0, 0, 0, 0)'; // Tailwind's outline-none is a see-through one
  const out = shown ? parseFloat(s.outlineOffset) + parseFloat(s.outlineWidth) : 0, cut = [];
  const ring = { left: b.left - out, top: b.top - out, right: b.right + out, bottom: b.bottom + out };
  const against = (o, name) => { for (const side of ['left', 'top']) if (ring[side] < o[side] - 0.5) cut.push(`${side} by ${name}`); for (const side of ['right', 'bottom']) if (ring[side] > o[side] + 0.5) cut.push(`${side} by ${name}`); };
  let fixed = s.position === 'fixed';
  for (let p = e.parentElement; p && !fixed; p = p.parentElement) {
    const c = getComputedStyle(p), r = p.getBoundingClientRect();
    if (c.overflowX !== 'visible' || c.overflowY !== 'visible') against({ left: r.left + p.clientLeft, top: r.top + p.clientTop, right: r.left + p.clientLeft + p.clientWidth, bottom: r.top + p.clientTop + p.clientHeight }, `${p.tagName.toLowerCase()}.${String(p.className).split(' ').slice(0, 6).join('.')}`);
    fixed = c.position === 'fixed';
  }
  against({ left: 0, top: 0, right: innerWidth, bottom: innerHeight }, 'the window');
  return { tag: e.tagName, name: (e.getAttribute('aria-label') ?? e.getAttribute('title') ?? e.textContent).trim().slice(0, 60), style: shown ? s.outlineStyle : 'none', width: s.outlineWidth, color: s.outlineColor, offset: s.outlineOffset, box: { x: b.x, y: b.y, width: b.width, height: b.height }, cut, cls: String(e.className?.baseVal ?? e.className) };
}
