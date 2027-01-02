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
import { SearchModal } from './src/components/SearchModal';
import { Questions } from './src/components/PocketGallery';
import { ComposerPlusMenu } from './src/components/ComposerPlusMenu';
import { BrowserSwitcherMenu } from './src/components/WatchLive';
import { SelectPopover } from './src/components/BrowserPopups';
import { SandboxViewer } from './src/components/SandboxViewer';
import { TeamPreviewSheet } from './src/components/TeamPreviewSheet';
import { Chart } from './src/components/results/Chart';
import { FIXTURES } from './src/components/results/fixtures';
import { TEMPLATES_FIXTURE } from './src/teams/templateFixtures';
import { ReadyTeamsProvider } from './src/components/ReadyTeams';
import { TeamNeedBox } from './src/components/TeamNeedBox';
import { ChangesSection } from './src/components/dev/LineNotes';
import { parseChanges } from './src/dev/lineNotes';
import { NotNowMenu } from './src/components/life/PrepSheets';
import { StepReview } from './src/components/ShowOnce';
import { showOnceStore } from './src/showOnce';
import { rec, STEPS } from './tests/fixtures/showOnce.mjs';
import { DevStatusLine } from './src/components/DevStatusLine';
import { parseDevMode } from './src/devMode';
import { SpaceSettings } from './src/components/SpaceSettings';
import { SettingsModal, TelegramSetting } from './src/components/SettingsModal';
import { GoalDescribe, GoalForm, GoalPanel } from './src/components/GoalsStrip';
import { ParallelPage } from './src/components/ParallelUniverseView';
import { APP_TILES } from './src/appsAccounts';
import { ConnectSheet } from './src/components/AppsAccounts';
import { BotBudgetSection } from './src/components/BotBudget';
import { ChannelInstructionsModal } from './src/components/ChannelInstructionsModal';
import { ImportDialog } from './src/components/ImportDialog';
import { NewChannelModal } from './src/components/NewChannelModal';
import { SetupSheet } from './src/components/TelegramCard';
import { telegramApi } from './src/telegram';
import { GetStarted } from './src/components/GetStarted';
import { loginApi, storeChoice } from './src/gettingStarted';
import { DeskReplyComposer, useDeskThread } from './src/components/DeskReplyComposer';
import { McpSuggestionCard } from './src/components/McpSuggestionCard';
import * as suggesting from './src/mcpSuggestions';
import { parseSuggestionMeta, suggestionsApi } from './src/mcpSuggestions';
import { IdeaQuickAdd } from './src/components/ideas/IdeaQuickAdd';
import { ComposioTile } from './src/components/ComposioTile';
import { DevModeSettings } from './src/components/DevModeSettings';
import { DevModeSetup } from './src/components/DevModeSetup';
import { devStore } from './src/devMode';
import { LimitEditor } from './src/components/MissionBoardView';
import { SplitCard } from './src/components/results/PocketSplit';
import { splitBlock } from './src/components/results/splitFixtures';
import { WorktreesPanel } from './src/components/dev/WorktreesTab';
import { parseList } from './src/dev/worktrees';
import * as trees from './src/dev/worktreeFixtures';
import { TokenForm } from './src/components/AuthGate';
import { IdeaJarRow } from './src/components/IdeaJarRow';
import { FieldRow, ListField } from './src/components/LetterView';
import MoveSpaceDialog from './src/components/MoveSpaceDialog';
import { LifeSettings } from './src/components/life/LifeSettings';
import { LifeApiError, lifeSettingsSource } from './src/life/settings';
import { NoteEditor } from './src/components/ToolNotesSection';
import { ProdFloorCard } from './src/components/dev/ProdFloorCard';
import { FLOOR_NO_COMMAND } from './src/dev/fixtures';
import { TagListInput } from './src/components/TagListInput';
import { JiraSetupHost, openJiraSetup } from './src/components/JiraSetup';
import { HomeAssistantSheet } from './src/components/HomeAssistantSheet';
import { FindTool } from './src/components/FindTool';
import { applyAppearance } from './src/appearance';
const q = new URLSearchParams(location.search), noop = () => {};
localStorage.setItem('kwant_theme', q.get('theme'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
window.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
const pages = [{ id: 'a1', name: 'water-bill.pdf', mime: 'application/pdf', url: '/bill.pdf' }, { id: 'a2', name: 'page-2.png', mime: 'image/png', url: '/page-2.png' }];
const Loose = () => { const [tab, setTab] = useState('open'); return <LooseEndsView cases={[]} loading={false} running={false} error={null} tab={tab} sources={null} onTab={setTab} onRefresh={noop} onScan={noop} onAction={noop} />; };
const Split = () => { const [x, set] = useState({ kit: 'split', a: { title: 'Lisbon', people: ['Ben'], currency: 'EUR' } }); return <div className="mx-auto max-w-lg p-4"><Questions x={x} set={set} now={new Date(2026, 11, 28)} lang="en" /></div>; };
const CHANGES = parseChanges({ card_id: 'c1', repo: 'ann/shop', pr: 7, head_sha: 'c3d9a18f', pr_url: null, pr_state: 'open', author_bot: { id: 'k1', name: 'Ann' }, files: [{ path: 'orders.js', status: 'modified', additions: 1, deletions: 0, hunks: [{ header: '@@ -1 +1,2 @@', lines: [{ kind: 'ctx', old: 1, new: 1, text: 'const paid = [];' }, { kind: 'add', new: 2, text: 'let total = 0;' }] }] }] });
const Steps = () => { useState(() => showOnceStore.set({ kwantId: 'k_rook', botName: 'Rook', stage: 'k_rook', rec: rec({ state: 'stopped', stop_reason: 'stop' }), steps: STEPS.slice(0, 5), phase: 'review', pending: null, handBackAfter: false, syncedAt: 0, error: null })); return <StepReview />; };
// The Dev desk stands on the main sheet, as App.tsx draws it: white in light, not the canvas.
const Desk = ({ children }) => <main className="relative flex h-full kw-main-sheet flex-col overflow-hidden kw-blueprint"><div>{children}</div></main>;
const Watched = ({ repos }) => <Desk><DevStatusLine spaceId="spc" remove={() => Promise.reject(new Error('Couldn’t remove the repo.'))}
  state={parseDevMode({ on: true, repo: 'ann/' + repos[0], status: 'watching', sources: [], repos: repos.map((name) => ({ key: 'github.com/ann/' + name, repo: 'ann/' + name, host: 'github.com', team: null, team_id: null, from: 'hand', branch: 'main', status: 'watching', added_by: 'hand' })) })} /></Desk>;
// fields-with-a-mistake-look-the-same: Settings as the app shows it, on "Find a setting" (every page of it at once).
const HOME = { id: 'spc', name: 'Home', icon: '', color: null, is_default: true, approvals: 'on', archived: false };
const Settings = ({ scope }) => <div className="flex h-full"><SpaceSettings space={HOME} spaces={[HOME]} scope={scope} onScope={noop} tab="general" onTab={noop} onClose={noop} onOpenPlugins={noop} pluginCounts={null} kwants={[]} channels={[]} teams={[]} isPhone={innerWidth < 640}
  appSettings={() => <SettingsModal embedded isOpen onClose={noop} page={null} />} onOpenArchived={noop} onSpaceSaved={noop} onArchived={noop} onNewBot={noop} onEditBot={noop} onOpenSkills={noop} onNewTeam={noop} onManageTeam={noop} onOpenTools={noop} /></div>;
const BOTS = [{ id: 'k1', name: 'Ann' }];
const LIFE = { on: true, quiet_max: 3, quiet_from: '22:00', quiet_to: '07:00', geo_on: true, prep_bot: null, kinds: { trip: true, birthday_mine: true, birthday_theirs: true, appointment: true, renewal: true, return_by: true, parked: true }, my_birthday: null, hosted: false, forward_address: null };
const PAGES = {
  space: () => <NewSpaceModal spaces={[]} onClose={noop} onCreated={noop} />,
  tools: () => <McpServersModal isOpen onClose={noop} kwants={[{ id: 'k1', name: 'Ann' }]} />,
  picker: () => <NewAgentModal isOpen onClose={noop} onSubmit={noop} onManageServers={noop} />,
  folder: () => <FolderBrowserModal isOpen initialPath="/home/ann/shop" onClose={noop} onSelectPath={noop} />,
  loose: () => <Loose />,
  letter: () => <div className="p-4"><LetterPages extraction={{ pages, text: '' }} /></div>,
  computer: () => <VirtualMachinePane isOpen onClose={noop} isRunning={false} />,
  review: () => <div className="p-4"><ReviewCard card={parseReview(REVIEW_294)} onFinding={noop} sample forge="github" /></div>,
  // focus-shows-where-its-switched-off: controls that switch their outline off.
  search: () => <SearchModal isOpen onClose={noop} kwants={[{ id: 'k1', name: 'Ann' }]} onJump={noop} />,
  names: () => <Split />,
  // In a flex row, as in the message box. In a plain box Chrome 159 measures the menu from the other edge of "+".
  plus: () => <div className="absolute flex" style={{ bottom: 24, right: 24 }}><ComposerPlusMenu phone={innerWidth < 768} toolClass="h-11 w-11" attachDisabled={false} attachTitle="Attach files" onAttach={noop} onNewPocketApp={noop} teaser="Quiz, Secret Santa, Split costs" /></div>,
  switcher: () => <div className="p-6"><BrowserSwitcherMenu title="@Ann" current="k1" onPick={noop} entries={[['k1', 'Ann', 'example.com'], ['k2', 'Ben', 'example.org']].map(([owner, label, host]) => ({ kind: 'bot', owner, label, host, url: '', at: 0, needsYou: false, sprite: 'cat' }))} /></div>,
  rename: () => <TeamPreviewSheet open space="spc" mode={{ kind: 'template', templateId: TEMPLATES_FIXTURE[0].id }} templates={TEMPLATES_FIXTURE} takenNames={[]} takenHandles={[]} onClose={noop} onCreated={noop} />,
  charts: () => <div className="p-4 max-w-2xl"><Chart block={FIXTURES.chartBar.results.blocks[0]} /><Chart block={FIXTURES.chartLine.results.blocks[0]} /></div>,
  popup: () => <div className="relative h-screen"><SelectPopover request={{ multiple: false, rect: null, options: ['Small', 'Medium', 'Large'].map((label, i) => ({ label, value: label, disabled: false, selected: i === 1 })) }} anchor={{ left: 40, top: 40, width: 200, height: 30 }} stage={{ width: innerWidth, height: innerHeight }} onPick={noop} onClose={noop} /></div>,
  sandbox: () => <SandboxViewer teamId="t1" />,
  need: () => <ReadyTeamsProvider space="spc" bots={[]} teams={[]} onChanged={noop} onOpenTeam={noop} onUndone={noop} readyAccounts={1} onOpenAccounts={noop}><TeamNeedBox className="p-6" label="What should your bots do?" /></ReadyTeamsProvider>,
  note: () => <div className="p-4"><ChangesSection cardId="c1" defaultOpen phone stat={{ files: 1, additions: 1, deletions: 0 }} api={{ changes: async () => CHANGES, notes: async () => ({ notes: [], summary: null }) }} /></div>,
  later: () => <div className="absolute" style={{ bottom: 24, right: 24 }}><NotNowMenu card={{ kind: 'birthday_theirs' }} onPick={noop} /></div>,
  steps: () => <Steps />,
  repo: () => <Desk><DevStatusLine spaceId="spc" state={parseDevMode({ on: true, repo: null, status: 'no_repo', sources: [] })} /></Desk>,
  // repo-error-reads-in-light: a repo that can't be removed, on the single line and in the list.
  'repo-kept': () => <Watched repos={['docs']} />,
  'repos-kept': () => <Watched repos={['docs', 'shop']} />,
  'space-settings': () => <Settings scope="space" />,
  'app-settings': () => <Settings scope="app" />,
  goal: () => <GoalPanel title="New goal" onClose={noop}><GoalForm goal={null} bots={BOTS} onSave={noop} onCancel={noop} /></GoalPanel>,
  describe: () => <GoalPanel title="New goal" onClose={noop}><GoalDescribe bots={BOTS} drafts={0} onDraft={noop} onManual={noop} onCancel={noop} /></GoalPanel>,
  parallel: () => <ParallelPage onBack={noop} />,
  connect: () => <ConnectSheet app={APP_TILES[0]} composio={{ id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: false, connection_id: null, enabled: false, logins_stored: 'composio', warning: '', add: '' }} kwants={[{ id: 'k1', name: 'Ann', color: 'sky', avatar: '' }]} spaceName="Home" spaceMode="ask" onClose={noop} onDone={noop} phone={innerWidth < 640} initial={{ key: 'ck_bad', error: 'Composio didn’t accept this key. Copy it again.' }} />,
  budget: () => <div className="p-4"><BotBudgetSection kwantId="k1" kwantName="Ann" /></div>,
  instructions: () => <ChannelInstructionsModal channelLabel="#orders" initial="" onClose={noop} onSave={async () => {}} />,
  import: () => <ImportDialog spaceName="Home" onClose={noop} onChanged={noop} localSources={[{ kind: 'off' }, async () => null]} />,
  channel: () => <NewChannelModal isOpen onClose={noop} kwants={[{ id: 'k1', name: 'Ann' }]} channels={[]} onCreate={noop} />,
  telegram: () => <SetupSheet status={{ state: 'off', bot: null, paired: null, kinds: {}, allow_approvals: false, allow_since: null, status: 'off', queued: 0, last_message_at: null, pair_expires_at: null, pair_locked: false, undo_until: null, error: null, app_url: null, strangers: 0 }} api={{}} start="token" onStatus={noop} onClose={noop} initialToken="123" initialStep={{ kind: 'token', error: { text: 'Telegram didn’t accept this token.', net: false, wrong: 'token' }, checking: false }} />,
  idea: () => <div className="p-4"><IdeaQuickAdd spaceId="spc" variant={innerWidth < 640 ? 'phone' : 'hero'} /></div>,
  // wrong-value-has-a-red-border: saving never works here, so a good value can fail too.
  'repo-team': () => <Desk><DevStatusLine spaceId="spc" teams={[{ id: 't1', name: 'Shop' }, { id: 't2', name: 'Site' }]}
    state={parseDevMode({ on: true, repo: 'ann/docs', status: 'watching', sources: [], repos: [{ key: 'github.com/ann/docs', repo: 'ann/docs', host: 'github.com', team: null, team_id: null, from: 'hand', branch: 'main', status: 'watching', added_by: 'hand' }] })} /></Desk>,
  'composio-link': () => <ul className="p-4 max-w-xl"><ComposioTile entry={{ id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: false, connection_id: null, enabled: false, logins_stored: 'composio', warning: '', add: '' }} usedBy={[]} initialOpen="add" onAddLink={async () => 'Something went wrong.'} /></ul>,
  'dev-repo': () => { useState(() => devStore.set('spc', parseDevMode({ on: true, repo: null, status: 'no_repo', sources: [] }))); return <div className="p-4 max-w-xl"><DevModeSettings spaceId="spc" spaceName="Home" /></div>; },
  'dev-setup': () => <DevModeSetup space={{ id: 'spc', name: 'Home' }} onCancel={noop} onDone={noop} check={async () => ({ state: 'not_found' })} />,
  limit: () => <div className="p-4 max-w-xl"><LimitEditor budget={0} spent={0} scope="task" startOpen onSet={noop} /></div>,
  trip: () => <div className="p-4 max-w-xl"><SplitCard block={splitBlock('on')} /></div>,
  branch: () => <Trees />,
  branches: () => <Trees />,
  token: () => <div className="p-6 max-w-md"><TokenForm notice={null} onSignedIn={noop} signinHint="Your token is in the app's settings." /></div>,
  jar: () => <div className="p-4 w-[280px]"><IdeaJarRow active={false} count={0} onOpen={noop} onDrop={async () => { throw new Error('Couldn’t drop it in the jar. Try again.'); }} className="w-full flex items-center gap-2 px-2 h-9" /></div>,
  'letter-date': () => <div className="p-4 max-w-md"><FieldRow fkey="deadline" label="Deadline" hint="2026-11-14" field={null} disabled={false} initialEditing onSave={async () => 'Couldn’t save it.'} /></div>,
  'letter-amounts': () => <div className="p-4 max-w-md"><ListField fkey="amounts" label="Amounts" hint="GBP 142.60" empty="None" items={['GBP 142.60', '99'].map((value) => ({ value, confirmed: false }))} disabled={false} initialEditing onSave={async () => 'Couldn’t save it.'} /></div>,
  // more-wrong-values-are-red: the link in "Move" and the calendar link, on their real screens.
  move: () => <MoveSpaceDialog space={HOME} kwants={[{ id: 'k1', name: 'Ann' }]} onClose={noop} onMoved={noop} />,
  calendar: () => { useState(() => Object.assign(lifeSettingsSource, { get: async () => LIFE, sources: async () => [], addSource: async (_, { url }) => { throw url.includes('private') ? new LifeApiError('That link points at a private address.', 422, 'url_refused') : new LifeApiError("That's already one of your Life sources.", 409, 'already_added'); } })); return <div className="p-4"><LifeSettings spaceId="spc" phone={innerWidth < 640} /></div>; },
  'letter-request': () => <div className="p-4 max-w-md"><FieldRow fkey="request" label="What they ask" hint="Pay the bill" field={null} disabled={false} initialEditing onSave={async () => 'Couldn’t save it.'} /></div>,
  'tool-note': () => <div className="p-4 max-w-xl"><NoteEditor phone={innerWidth < 640} onCancel={noop} onSave={async () => 'Couldn’t save the note. Try again.'} /></div>,
  floor: () => <div className="p-4"><ProdFloorCard id="ap_6" floor={FLOOR_NO_COMMAND.details.prod_floor} bot="Lin" command="psql" cwd={null} onResolve={noop} onSetCommand={async () => { throw new Error('Couldn’t save the command.'); }} onLoadBackup={async () => null} /></div>,
  tags: () => <div className="p-4 max-w-md"><TagListInput label="Good for" hint="what to send this bot" placeholder="e.g. taxes" value={['invoices']} onChange={noop} /></div>,
  jira: () => <div className="p-4"><button type="button" onClick={(e) => openJiraSetup({ space: 'spc', anchor: e.currentTarget })}>Connect Jira</button><JiraSetupHost /></div>,
  house: () => <HomeAssistantSheet req={{ door: 'tools' }} onClose={noop} />,
  'find-key': () => <div className="p-4 max-w-2xl"><FindTool browseWhenEmpty={false} initialQuery="gmail" onAddPreset={noop} onChooseBots={noop} phone={innerWidth < 640} /></div>,
  // a-failure-is-no-mistake: the same fields before anything went wrong, sending for real.
  'connect-key': () => <ConnectSheet app={APP_TILES[0]} composio={COMPOSIO} kwants={[{ id: 'k1', name: 'Ann', color: 'sky', avatar: '' }]} spaceName="Home" spaceMode="ask" onClose={noop} onDone={noop} phone={innerWidth < 640} />,
  'telegram-check': () => <SetupSheet status={TG_OFF} api={telegramApi} start="token" onStatus={noop} onClose={noop} />,
  'claude-code': () => { useState(() => storeChoice('spc', 'claude')); return <div className="p-4 max-w-2xl"><GetStarted space="spc" bots={[]} engines={[{ id: 'claude', name: 'Claude Code', installed: true, ready: false, status: 'signed_out', auth: 'none', detail: null, models: [] }]} reloadEngines={noop} loginApiOverride={{ ...loginApi, start: async () => CLAUDE, get: async () => CLAUDE }} hostOverride={null} /></div>; },
  'own-bot': () => <div className="p-4 max-w-xl"><TelegramSetting value="on" bot="off" publicUrl={null} /></div>,
  'desk-reply': () => <GuestReply />,
  tool: () => <Suggested />,
  // The shared button (a ring of its own) and a dialog's own panel, which takes focus and shows none.
  kit: () => <div className="p-6 space-y-6"><Button id="own">Save</Button><button id="own-near" type="button" className="block rounded-lg px-3 py-2 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500">Near</button>
    <input id="own-field" aria-label="Name" className="block border border-zinc-700 focus:border-sky-500 focus:outline-none" /><div id="panel" tabIndex={-1} data-escape-focus="">Panel</div></div>,
};
const COMPOSIO = { id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: false, connection_id: null, enabled: false, logins_stored: 'composio', warning: '', add: '' };
const TG_OFF = { state: 'off', bot: null, paired: null, kinds: {}, allow_approvals: false, allow_since: null, status: 'offline', queued: 0, last_message_at: null, pair_expires_at: null, pair_locked: false, undo_until: null, error: null, app_url: null, strangers: 0 };
const CLAUDE = { session_id: 'L1', engine: 'claude', kind: 'paste_code', state: 'waiting_for_code', detail: null, url: 'https://claude.ai/oauth/authorize?code=true', user_code: null, expires_at: null };
const TOOL = { kind: 'mcp_suggestion', suggestion_id: 's1', registry_name: 'com.example/shop', title: 'Shop', description: 'Reads orders.', version: '1.0.0', reason: null, transport: 'http', url: 'https://mcp.example.com', runs_on_your_computer: false, repository_url: null, fixed_env: [], fixed_headers: [], status: 'pending', last_error: null, server_id: null,
  inputs: [{ name: 'X-Shop', kind: 'header', description: '', required: true, secret: false, template: null, placeholder: null }, { name: 'X-Key', kind: 'header', description: '', required: true, secret: true, template: null, placeholder: null }] };
// As App does it: what the server answers goes to the card.
const Suggested = () => {
  const [live, setLive] = useState(null);
  const send = suggesting.sendSuggestion ?? ((sent) => sent.then((res) => ({ res }), (e) => ({ error: e.message })));
  return <div className="p-4"><McpSuggestionCard messageId="m1" kwantName="Ann" kwantId="k1" meta={parseSuggestionMeta(TOOL)} live={live} onSignIn={async () => {}}
    onDismiss={(id) => suggesting.sayNotNow ? suggesting.sayNotNow(id, setLive) : suggestionsApi.dismiss(id).then(setLive, (e) => "Couldn't dismiss it: " + e.message)}
    onInstall={async (id, body) => { const { res, ...failed } = await send(suggestionsApi.install(id, body), setLive); return res ? {} : failed; }} /></div>;
};
const GuestReply = () => { const guest = { code: 'seaview', guestId: 'pl_tom', guestName: 'Tom' }, desk = useDeskThread(guest, 1); return <div className="p-4"><DeskReplyComposer guest={guest} bot="Ann" desk={desk} phone={innerWidth < 640} /></div>; };
const Trees = () => <div className="p-4"><WorktreesPanel space="sp1" data={{ list: parseList(trees.LIST), loading: false, error: null, missing: false }} bots={trees.BOTS} now={trees.NOW} home="/home/ann" phone={innerWidth < 640} /></div>;
const View = PAGES[q.get('view')];
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-screen w-screen text-zinc-100 overflow-y-auto font-sans"><View /></div>);
`;

/** The page's script and stylesheet. */
export const buildRings = () => buildPage(ENTRY);

const mcp = (id, name, over = {}) => ({ id, name, transport: 'stdio', command: 'npx', args: ['-y', `${id}-mcp`], url: null, env: {}, headers: {}, enabled: true, timeout_secs: 60, created_at: null, disabled_for_kwants: [], ...over });
const API = {
  '/api/team-templates': { templates: [] }, '/api/settings': {}, '/api/skills': [], '/api/mcp/servers': [mcp('files', 'Files'), mcp('shop', 'Shop'), mcp('calendar', 'Calendar', { enabled: false })],
  '/api/sandbox/t1/screenshot': { image_base64: 'R0lGODlhAQABAIAAAMLCwgAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==', url: 'https://example.com', title: 'Example' },
  '/api/system/directories': { current_path: '/home/ann/shop', parent_path: '/home/ann', directories: ['orders', 'prices'], quick_paths: [{ name: 'Home', path: '/home/ann' }] },
};
const VIEW_API = { 'desk-reply': { '/api/pockets/seaview': { pocket: { code: 'seaview', state: 'live', ended_at: null }, summary: null, removed: 0 } }, move: { '/api/move/servers': { servers: [] }, '/api/spaces/spc/move/status': { state: 'none', move_id: null, server: null, started_at: null, waiting_for: [], rows_sent: false, files_done_bytes: 0, files_total_bytes: 0, counts: null, server_space_id: null, error: null } },
  branches: { '/api/spaces/sp1/dev/worktrees/branches': { branches: ['main', 'lin/worktree-routes'].map((name) => ({ name, remote: false, checked_out_at: null })) } },
   'app-settings': { '/api/settings': { notify_webhook_url: '', notify_on: ['approval'], max_turns_per_agent: 2, max_turns_global: 6, delegation_follow_up_minutes: 10, agent_tools: true, timezone: 'UTC', chain_token_budget: 300000, daily_spend_stop_tokens: 0, daily_spend_stop_usd: 0, work_ahead: true, work_ahead_daily_cap: 3, idea_jar_daily_cap: 0, mission_board: true, auditor_model: 'sonnet' }, '/api/agent-connections': { connections: [], max: 20 } },
  budget: { '/api/kwants/k1/budget': { kwant_id: 'k1', kwant_name: 'Ann', budget_tokens: null, budget_usd: null, used_tokens: 0, used_usd: 0, month: '2026-12', state: 'off', percent: null, resets_at: '2027-01-01T00:00:00Z', timezone: 'UTC' } }, parallel: { '/api/parallel/scenarios': { scenarios: [] }, '/api/parallel/prices': { prices: [], stale_after_days: 30 } } };
const READY = { 'space-settings': '#space-rename', 'app-settings': '#notify-webhook', goal: '[data-goal-form]', describe: '[data-goal-describe]', parallel: 'button', connect: 'input[aria-invalid="true"]', budget: 'button', instructions: 'textarea', import: '[role="dialog"] button', channel: '[role="dialog"] input', telegram: '[data-tg-token]', idea: 'input',
  'connect-key': '[data-sheet-step="1"] input', 'telegram-check': '[data-tg-token]', 'claude-code': '[data-open-claude]', 'own-bot': 'summary', 'desk-reply': '[data-desk-composer="open"] textarea', tool: 'form input',
  'repo-team': '[data-dv-norepo-action]', 'composio-link': '[data-composio-link-toggle]', 'dev-repo': '#dv-set-repo', 'dev-setup': '#dv-repo', limit: '[data-limit-custom]', trip: 'button:text-is("People")', branch: '[data-wt-new]', branches: '[data-wt-new]', token: '#kwnt-token', jar: '[data-jar-add]', 'letter-date': 'input', 'letter-request': 'textarea', 'letter-amounts': 'input', move: '#move-link', calendar: '[data-life-row="calendar"] input', 'tool-note': 'textarea', floor: '[data-floor-main]', tags: 'input', jira: 'button', house: '[data-ha-address]', 'find-key': '[data-find-input]',
  space: '#space-name', tools: '[data-server-card="calendar"]', picker: '#agent-more-options li [role="switch"]', folder: '[title="/home/ann/shop"]', loose: '[role="tablist"]', letter: 'a[href="/bill.pdf"]', computer: 'button', review: 'figure pre', kit: '#own',
  search: '[role="combobox"]', names: '[aria-label="Add a name"]', plus: '[aria-label="Add"]', switcher: '[data-browser-switcher]', rename: '[data-bot]', charts: 'svg rect[tabindex]', popup: '[role="listbox"]', sandbox: 'main [tabindex]',
  need: 'textarea', note: '[data-ln-point] button', later: '[aria-haspopup="menu"]', steps: '.so-rv', repo: 'button', 'repo-kept': '[aria-label^="Stop watching"]', 'repos-kept': '[aria-label^="Stop watching"]' };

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
    const known = VIEW_API[view]?.[path] ?? API[path];
    if (known) return route.fulfill({ contentType: 'application/json', body: JSON.stringify(known) });
    return route.fulfill({ status: 404, contentType: 'application/json', body: '{"error":"not found"}' });
  });
  await page.goto(`http://localhost/?${new URLSearchParams({ theme, view })}`, { waitUntil: 'commit' });
  if (view === 'picker') await page.locator('[aria-controls="agent-more-options"][aria-expanded]').click();
  await page.locator(READY[view]).first().waitFor();
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** Waits until the first `at` has the focus. The app often moves it a frame after what the test waited for, so one look can come too early. */
export async function hasFocus(page, at, what = at, timeout = 5000) {
  await page.waitForFunction((at) => { const e = document.querySelector(at); return !!e && document.activeElement === e; }, at, { timeout }).catch(async (error) => {
    if (error.name !== 'TimeoutError') throw error;
    const now = await page.evaluate(() => document.activeElement?.cloneNode(false).outerHTML.slice(0, 200));
    throw new Error(`${what} has the focus: waited ${timeout / 1000} s, it is on ${now}`);
  });
}

/** In the page: the control with focus, or `at` (the box around it), its ring, and what cuts the ring off. Null when nothing has focus. */
export function readRing(at) {
  const e = at ? document.querySelector(at) : document.activeElement;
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

/** How many pixels clearly change when the control with focus loses it: at least 1.5:1 between the two, or plainly another
 *  colour. A faint fill (1.1:1) counts as nothing. The control has the focus again afterwards. */
export async function clearChange(page, room = 24) {
  const clip = await page.evaluate(async (room) => {
    const frame = () => new Promise((r) => requestAnimationFrame(r)), e = document.activeElement;
    let was = '', b;
    for (let same = 0; same < 3; ) { await frame(); b = e.getBoundingClientRect(); const now = `${b.x} ${b.y}`; same = now === was ? same + 1 : 0; was = now; } // Tab may still be scrolling
    const x = Math.max(0, b.x - room), y = Math.max(0, b.y - room);
    globalThis.focusWas = e;
    return { x, y, width: Math.max(1, Math.min(innerWidth, b.right + room) - x), height: Math.max(1, Math.min(innerHeight, b.bottom + room) - y) };
  }, room);
  const shot = async (focus) => {
    await page.evaluate(async (focus) => { if (focus) focusWas.focus({ preventScroll: true }); else focusWas.blur(); for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r)); }, focus);
    return (await page.screenshot({ clip })).toString('base64');
  };
  const shots = [await shot(true), await shot(false), await shot(true)];
  return page.evaluate(countClear, shots);
}

/** In the page: the pixels that clearly differ between two PNGs. With a third, taken like the first, whatever moves on its
 *  own (a blinking avatar) is left out. */
export async function countClear([one, two, again = one]) {
  const pixels = async (png) => {
    const img = new Image(); img.src = `data:image/png;base64,${png}`; await img.decode();
    const c = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }).getContext('2d'); c.drawImage(img, 0, 0);
    return c.getImageData(0, 0, img.width, img.height).data;
  };
  const [a, b, c] = [await pixels(one), await pixels(two), await pixels(again)], lin = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const light = (d, i) => 0.2126 * lin(d[i]) + 0.7152 * lin(d[i + 1]) + 0.0722 * lin(d[i + 2]) + 0.05;
  let n = 0;
  for (let i = 0; i < a.length; i += 4) {
    const apart = Math.abs(a[i] - b[i]) + Math.abs(a[i + 1] - b[i + 1]) + Math.abs(a[i + 2] - b[i + 2]);
    if (apart < 12 || a[i] !== c[i] || a[i + 1] !== c[i + 1] || a[i + 2] !== c[i + 2]) continue;
    const [x, y] = [light(a, i), light(b, i)];
    if (apart >= 90 || Math.max(x, y) / Math.min(x, y) >= 1.5) n++;
  }
  return n;
}
