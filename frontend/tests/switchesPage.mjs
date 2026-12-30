// The screens with an on/off switch, in a real browser with a made-up server, for what jsdom can't answer: where a tap
// lands. src/ is bundled, styled with the real Tailwind build and served from memory.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { buildPage } from './routinesPage.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));

const ENTRY = `
import { createRoot } from 'react-dom/client';
import { SettingsModal } from './src/components/SettingsModal';
import { NewSpaceModal } from './src/components/Spaces';
import { NewAgentModal } from './src/components/NewAgentModal';
import { McpServersModal } from './src/components/McpServersModal';
import { SkillsPanel } from './src/components/SkillsPanel';
import { emitContinuity } from './src/continuity';
import { applyAppearance } from './src/appearance';
const q = new URLSearchParams(location.search), noop = () => {}, view = q.get('view');
localStorage.setItem('kwant_theme', q.get('theme'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
window.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
window.skillUpdated = (data) => emitContinuity({ type: 'skill_updated', data });
const bot = { id: 'k1', name: 'Ann', title: 'Baker', persona_prompt: '', avatar_sprite: 'fox', preferred_model: 'claude' };
const PAGES = {
  space: () => <NewSpaceModal spaces={[]} onClose={noop} onCreated={noop} />,
  skills: () => <NewAgentModal isOpen initial={bot} kwantId="k1" kwants={[bot]} channels={[]} initialTab="skills" onClose={noop} onSubmit={noop} />,
  tools: () => <McpServersModal isOpen onClose={noop} kwants={[{ id: 'k1', name: 'Ann' }]} />,
  picker: () => <NewAgentModal isOpen onClose={noop} onSubmit={noop} onManageServers={noop} />,
};
const Settings = () => <div className="max-w-2xl mx-auto p-4 sm:p-6 space-y-5"><SettingsModal embedded isOpen onClose={noop} page={view} /></div>;
const View = PAGES[view] ?? Settings;
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-screen w-screen text-zinc-100 overflow-y-auto font-sans"><View /></div>);
`;

/** The page's script and stylesheet. */
export const buildSwitches = () => buildPage(ENTRY);

const SETTINGS = {
  anthropic_api_key: '', xai_api_key: '', openai_api_key: '', ollama_url: '', notify_webhook_url: '', notify_on: ['approval'], max_turns_per_agent: 2, max_turns_global: 6,
  delegation_follow_up_minutes: 10, agent_tools: true, timezone: 'UTC', location: '', chain_token_budget: 0, mission_default_task_budget_tokens: 0, mission_default_budget_tokens: 0,
  daily_spend_stop_tokens: 0, decide_first: false, mission_board: true,
};
const skill = (id, name, over = {}) => ({
  id, kwant_id: 'k1', name, description: 'When an order comes in.', body: '1. Read the order.\n2. Write it on the list.', status: 'enabled', source: 'user', proposed_by: null,
  replaces_id: null, created_at: '2026-12-01T09:00:00Z', updated_at: '2026-12-01T09:00:00Z', reviewed_at: null, ...over,
});
const shown = { recording_id: 'r1', shown_at: '2026-12-20T09:00:00Z', shown_on: 'Dec 20, 2026', step_count: 4, inputs: [], steps_expire_at: '2027-01-19T09:00:00Z', steps_deleted: false };
/** Names as short as they get, a long one, one shown by the person (a line and a button right below it) and one that's off. */
const SKILLS = [
  skill('short', 'orders'), skill('shown', 'post-the-offer', { source: 'shown', shown }),
  skill('long', 'weekly-price-list-for-every-shop-and-market', { kwant_id: null, description: 'When the prices of the week are in and every shop and every market needs its own list, by Monday.' }),
  skill('sleeping', 'tidy-inbox', { status: 'disabled' }),
];
const mcp = (id, name, over = {}) => ({ id, name, transport: 'stdio', command: 'npx', args: ['-y', `${id}-mcp`], url: null, env: {}, headers: {}, enabled: true, timeout_secs: 60, created_at: null, disabled_for_kwants: [], ...over });
/** A command, one that's signed in (one more button beside it) and one that's paused. */
const SERVERS = [
  mcp('files', 'Files'), mcp('shop', 'Shop', { transport: 'http', command: null, args: [], url: 'https://shop.example.test/mcp', oauth: { connected: true, expires_at: null } }),
  mcp('calendar', 'Calendar', { enabled: false }),
];
const READY = { general: '#sfx-label', bots: '#agent-tools-label', notifications: '#nudges-label', space: '#space-this-machine', skills: '#agent-panel-skills li [role="switch"]', tools: '[data-server-card="calendar"]', picker: '#agent-more-options li [role="switch"]' };

/** One screen. `page.sent` has every change the page asked the server for. */
export async function openSwitches(browser, { js, css }, { view, width, height = 900, theme = 'dark', touch = true, scale = 1 }) {
  const fonts = `${root}src/assets/fonts/`;
  const html = readFileSync(`${root}index.html`, 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, hasTouch: touch, colorScheme: theme, reducedMotion: 'reduce', timezoneId: 'UTC', locale: 'en-US' });
  const page = await context.newPage(), servers = structuredClone(SERVERS), skills = structuredClone(SKILLS);
  page.setDefaultTimeout(10000);
  page.errors = [];
  page.sent = [];
  page.on('pageerror', (e) => page.errors.push(e.message));
  await page.route('**/*', async (route) => {
    const r = route.request(), path = new URL(r.url()).pathname, file = path.split('/').pop(), method = r.method();
    const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
    if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: js });
    if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: `${css}\n*, ::before, ::after { transition: none !important; }` });
    if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
    const one = [...servers, ...skills].find((s) => s.id === file);
    if (method !== 'GET') page.sent.push([method, path, r.postDataJSON()?.enabled]);
    if (method === 'PUT' && one) return json(Object.assign(one, { enabled: r.postDataJSON().enabled }));
    if (method === 'PATCH' && one) {
      Object.assign(one, { status: r.postDataJSON().enabled ? 'enabled' : 'disabled' });
      await json(one);
      return page.evaluate((s) => window.skillUpdated(s), one);
    }
    if (method !== 'GET') return json({ ok: false, error: 'It didn’t answer.' });
    if (path === '/api/settings') return json(SETTINGS);
    if (path === '/api/mcp/servers') return json(servers);
    if (path === '/api/skills') return json(skills);
    return json({ error: 'not found' }, 404);
  });
  await page.goto(`http://localhost/?${new URLSearchParams({ theme, view })}`, { waitUntil: 'commit' });
  if (view === 'picker') await page.locator('[aria-controls="agent-more-options"][aria-expanded]').click();
  await page.locator(READY[view]).first().waitFor();
  // An empty name gets its error as soon as you leave it, and that moves everything below it.
  if (view === 'space') await page.locator('#space-name').fill('Bakery');
  await page.evaluate(() => document.fonts.ready);
  return page;
}
