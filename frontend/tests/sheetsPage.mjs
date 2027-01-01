// Every phone sheet with a handle, one at a time, over one button as large as the window. For everySheetSlidesDown.test.mjs.
/** What each one renders. `close` takes the sheet away, unless the page's `keep` is set. */
export const SHEETS = {
  'What’s new': `<WhatsNewSheetView entry={{ version: '9.9.9', date: '2026-12-26', highlights: [{ id: 'a', title: 'A new thing', text: 'What it does.', image: null, open: null }], fixes: ['One.', 'Two.'] }} changelog="- One." phone updatedFrom="9.9.8" onClose={close} onOpen={noop} />`,
  'Watch a mission': `<WatchSetup mission={{ id: 'm1', title: 'Launch' }} watch={null} candidates={[{ kwant_id: 'art', name: 'GameArt', can_run: true, suggested: true }]} phone onWatch={noop} onStop={noop} onCheckNow={noop} onClose={close} />`,
  'Framework of a team': `<FrameworkSheet team={{ id: 'studio', name: 'Studio' }} frameworks={[{ id: 'none', name: 'No framework', available: true, builtin: true, description: 'As it is.', roles: [], steps: [] }, { id: 'steps', name: 'Steps', available: true, builtin: true, description: 'One after the other.', roles: [], steps: [] }]} bots={[]} onClose={close} save={never} />`,
  'A team member': `<MemberSheet kwant={bot} isLead={false} confirmRemove={false} onClose={close} onChat={noop} onEdit={noop} />`,
  'Spaces': `<SpaceSwitcher sheet spaces={[space, { ...space, id: 's2', name: 'Work', is_default: false }]} currentId={space.id} onSwitch={noop} onCreate={noop} onOpenSpaceSettings={noop} onOpenArchived={noop} onClose={close} />`,
  'Connect GitHub': `<Asked host={GitHubConnectHost} ask={openGitHubConnect} close={close} />`,
  'Connect Jira': `<Asked host={JiraSetupHost} ask={() => openJiraSetup({ space: 'spc_default' })} close={close} />`,
  'Conversations with a bot': `<Pressed what="[data-thread-picker]" close={close}><ThreadPicker kwantName="GameArt" threads={[]} error={null} openThreadId={null} turns={{}} directBadge={null} showArchived={false} onToggleArchived={noop} onOpenDirect={noop} onOpenThread={noop} onNewThread={never} onRetry={noop} /></Pressed>`,
  'New bot, team or channel': `<Pressed what="[data-new-menu-opener]" close={close}><NewMenu section="All" phone sheet onBot={noop} onTeam={noop} onChannel={noop} /></Pressed>`,
  'Connect an app': `<ConnectSheet app={null} composio={{ id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: false, connection_id: null, enabled: false, logins_stored: '', warning: '', add: '' }} kwants={[bot]} spaceName="Home" onClose={close} onDone={noop} phone />`,
  'Which bots get an app': `<ServerBotsSheet serverId="x" name="Notes" kwants={[bot]} onClose={close} onDone={noop} api={{ botsWith: async () => [], give: never }} phone />`,
  'New pocket app': `<PocketGallerySheet botName="GameArt" phone startDescribe send={never} onClose={close} />`,
  'Share a pocket app': `<PocketShareSheet pocket={{ code: 'c1', title: 'Quiz night', kit: 'quiz', box: false }} phone onClose={close} />`,
  'Send back a result': `<Modal title="Send it back" phone onClose={close}><p>Say what to change.</p></Modal>`,
  'Pip': `<Guide close={close} />`,
  'Work': `<WorkSheet open onClose={close}><p>Nothing yet.</p></WorkSheet>`,
  'Who fixes this': `<RecipientPicker r={{ default: null, nobody: null, bots: [{ id: 'art', name: 'GameArt' }, { id: 'eco', name: 'GameEconomy' }] }} pick={null} anchor={null} phone repo={null} onPick={noop} onClose={close} />`,
  'Calendar help': `<CalendarHelpSheet phone onClose={close} />`,
  'Why am I seeing this': `<WhySheet card={{ title: 'A trip', kind: 'trip', why: { source: 'An email', quote: 'See you Friday', rule: 'It is this week.' } }} phone onClose={close} onNever={noop} />`,
  'A document': `<DocViewerSheet open={{ space: 'spc_default', file: 'rules.md', page: 1 }} onClose={close} />`,
  'A tool note': `<NoteSheet n={{ id: 'n1', tool: 'shell', kind: 'broken', state: 'open', text: 'It failed.' }} onClose={close} onFix={noop} onEdit={noop} onDelete={noop} />`,
  'A note on a line': `<LineNote close={close} />`,
  'A list on a web page': `<SelectPopover request={{ options: ['One', 'Two', 'Three', 'Four'].map((label) => ({ label })), multiple: false, rect: { x: 0, y: 0, width: 10, height: 10 }, label: 'Size' }} anchor={null} stage={{ width: 390, height: 600 }} onPick={noop} onClose={close} />`,
  'A bot’s browser': `<VirtualMachinePane isOpen onClose={close} teamId="art" teamName="GameArt" />`,
  'A team before it is made': `<TeamPreviewSheet open space="spc_default" mode={{ kind: 'template', templateId: 'none' }} templates={null} takenNames={[]} takenHandles={[]} onClose={close} onCreated={noop} />`,
  'A part of the map': `<MapSheet onClose={close}>{(slide) => <h3 {...slide}>The app</h3>}</MapSheet>`,
  'Add a folder to the map': `<AddDialog link={{ id: 'l1', name: 'docs', kind: 'local_folder', path: '/docs', used_by: [], declared_in: [] }} project="Shop" team={[]} phone onCancel={close} onAdd={never} />`,
};

export const ENTRY = `
import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { applyAppearance } from './src/appearance';
import { WhatsNewSheetView } from './src/components/WhatsNewSheet';
import { WatchSetup } from './src/components/MissionWatch';
import { FrameworkSheet } from './src/components/FrameworkSettings';
import { MemberSheet } from './src/components/Sidebar';
import { SpaceSwitcher } from './src/components/Spaces';
import { GitHubConnectHost, openGitHubConnect } from './src/components/GitHubConnect';
import { JiraSetupHost, openJiraSetup } from './src/components/JiraSetup';
import { ThreadPicker } from './src/components/ThreadBar';
import { NewMenu } from './src/components/NewMenu';
import { ConnectSheet } from './src/components/AppsAccounts';
import { ServerBotsSheet } from './src/components/ServerBotsSheet';
import { PocketGallerySheet } from './src/components/PocketGallery';
import { PocketShareSheet } from './src/components/PocketShareSheet';
import { Modal } from './src/components/ReviewItemView';
import { GuideLayer, openGuidePanel, guidePanelOpen, useGuideUi } from './src/components/PipHome';
import { WorkSheet } from './src/components/work/WorkSheet';
import { RecipientPicker } from './src/components/dev/RecipientPicker';
import { CalendarHelpSheet } from './src/components/life/CalendarHelpSheet';
import { WhySheet } from './src/components/life/PrepSheets';
import { DocViewerSheet } from './src/components/DocViewerSheet';
import { NoteSheet } from './src/components/ToolNotesSection';
import { NoteSheet as LineNoteSheet } from './src/components/dev/LineNotes';
import { SelectPopover } from './src/components/BrowserPopups';
import { VirtualMachinePane } from './src/components/VirtualMachinePane';
import { TeamPreviewSheet } from './src/components/TeamPreviewSheet';
import { Sheet as MapSheet, AddDialog } from './src/components/dev/MapTab';
window.EventSource = class { constructor() { this.readyState = 0; } addEventListener() {} removeEventListener() {} close() {} };
window.WebSocket = class { constructor() { this.readyState = 0; } addEventListener() {} removeEventListener() {} send() {} close() {} };
applyAppearance();
const noop = () => {}, never = () => new Promise(noop);
const bot = { id: 'art', name: 'GameArt', title: 'Artist', avatar_sprite: 'fox' };
const space = { id: 'spc_default', name: 'Home', icon: '', color: '', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 5, ready_accounts: 1, unread: 0 } };
/** Sheets that keep their own open state: opened as the app does, and gone from the page is closed. */
const Asked = ({ host: Host, ask, close }) => { useEffect(() => { ask(); return gone(close); }, []); return <Host />; };
const Pressed = ({ what, close, children }) => { useEffect(() => { document.querySelector(what).click(); return gone(close); }, []); return children; };
const gone = (close) => {
  let seen = false;
  const watch = new MutationObserver(() => { const is = !!document.querySelector('[data-new-menu], [data-thread-sheet], [data-github-connect-sheet], [data-jira-setup-sheet]'); if (seen && !is) close(); seen = is; });
  watch.observe(document.body, { subtree: true, childList: true });
  return () => watch.disconnect();
};
const Guide = ({ close }) => {
  const ui = useGuideUi(), [was, setWas] = useState(false);
  useEffect(() => { openGuidePanel('help'); setWas(true); }, []);
  useEffect(() => { if (was && !guidePanelOpen()) close(); }, [ui, was]);
  return <GuideLayer guide={{ id: 'pip', name: 'Pip', removed: false }} phone screen={{ key: 'chats', id: 'chats', path: ['Chats'] }} version="9.9.9" onOpenChat={noop} onRemove={never} />;
};
const LineNote = ({ close }) => {
  const [writing, setWriting] = useState({ path: 'a.ts', start: { side: 'new', line: 1 }, end: { side: 'new', line: 1 }, code: [], text: '', editing: null, asking: false, busy: false, error: null });
  return <LineNoteSheet writing={writing} setWriting={setWriting} bot="GameArt" onCancel={close} onSubmit={noop} onExtend={null} />;
};
const SHEETS = { ${Object.entries(SHEETS).map(([k, v]) => `${JSON.stringify(k)}: (close) => ${v}`).join(',\n')} };
window.presses = 0;
const Page = () => {
  const [name, setName] = useState(null);
  window.show = setName;
  window.shown = name;
  return <><button data-chat-header className="fixed inset-0" onClick={() => window.presses++}>Behind</button>{name && SHEETS[name](() => window.keep || setName(null))}</>;
};
createRoot(document.getElementById('root')).render(<Page />);
`;
