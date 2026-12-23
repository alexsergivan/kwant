// archived-channel-quiet (brief: autonomy/archived-channel-quiet/brief.md, Oleks: "Archived channel should not have
// activity!"): a deleted team's chat leaves the channel list, is read-only with a Restore, is no choice in a picker,
// and Delete Team says so first. An older server sends no archived_at: everything stays as it was.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
g.ResizeObserver = dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.CSS ??= { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
/** path -> JSON body; anything else is an empty list. */
let routes = {};
g.fetch = dom.window.fetch = async (url) => {
  const path = new URL(String(url), 'http://localhost').pathname;
  return new Response(JSON.stringify(routes[path] ?? []), { status: 200, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  export { Sidebar } from './src/components/Sidebar';
  export { ChatView } from './src/components/ChatView';
  export { ArchivedAsk, ArchivedBar } from './src/components/ArchivedChannel';
  export { ManageTeamModal } from './src/components/ManageTeamModal';
  export { RoutineForm } from './src/components/RoutinesPanel';
  export { COMPOSE_PREFILL_EVENT } from './src/components/results/SmartResult';
  export * as ch from './src/channels';
  export { pickInitialChat } from './src/spaces';
  export { chatAfterBotDelete } from './src/botDelete';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const open = new Set();
afterEach(() => { for (const u of open) u(); open.clear(); routes = {}; localStorage.clear(); });
const settle = () => new Promise((r) => setTimeout(r, 0));
const act = async (fn) => { m.flushSync(fn); await settle(); };
/** Waits for a state to show up; fails loudly instead of hanging. */
const until = async (what, fn) => {
  for (let i = 0; i < 300; i++) { if (fn()) return; await new Promise((r) => setTimeout(r, 10)); }
  assert.fail(`never happened: ${what}`);
};
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  open.add(() => { root.unmount(); host.remove(); });
  await act(() => root.render(el));
  return { host, render: (next) => act(() => root.render(next)) };
};

const AT = '2026-12-15T08:00:00Z';
const chan = (id, name, more = {}) => ({ id, name, description: '', member_kwants: ['k1'], archived_at: null, paused_routines: 0, ...more });
const GENERAL = chan('c-gen', 'general');
const LAUNCH = chan('c-launch', 'launch', { unread: 2 });
const OLD = chan('c-old', 'archived-team-tiktok-2', { archived_at: AT, paused_routines: 2, unread: 5 });
/** The same channel as an older server sends it. */
const legacy = ({ archived_at, paused_routines, ...c }) => c;

// ------------------------------------------------------------------------------------- 1. the list

const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'c-gen', counts: { bots: 1, ready_accounts: 0, unread: 0 } };
const sidebar = (channels, more = {}) => h(m.Sidebar, {
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants: [], channels, teams: [], selectedId: 'c-gen', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenRoutines: noop, ...more,
});
const rowsWith = (host, text) => [...host.querySelectorAll('button')].filter((b) => b.textContent.includes(text));

for (const phone of [false, true]) {
  test(`${phone ? 'phone' : 'desktop'}: an archived channel sits in one closed Archived row at the end, with no count`, async () => {
    const picked = [];
    const { host } = await mount(sidebar([OLD, GENERAL, LAUNCH], { onSelectChannel: (c) => picked.push(c.id), ...(phone ? { phone: true, section: 'chats' } : {}) }));
    assert.equal(rowsWith(host, OLD.name).length, 0, 'not in the list while the row is closed');
    const toggles = host.querySelectorAll('[data-archived-toggle]');
    assert.equal(toggles.length, 1);
    const [toggle] = toggles;
    assert.equal(toggle.getAttribute('aria-expanded'), 'false');
    assert.equal(toggle.textContent, 'Archived', 'no unread count on the closed row');
    const launch = rowsWith(host, 'launch')[0];
    assert.ok(launch.compareDocumentPosition(toggle) & Node.DOCUMENT_POSITION_FOLLOWING, 'after the live channels');

    await act(() => toggle.click());
    assert.equal(toggle.getAttribute('aria-expanded'), 'true');
    const box = document.getElementById(toggle.getAttribute('aria-controls'));
    assert.ok(box && !box.hidden);
    const [row] = rowsWith(box, OLD.name);
    assert.equal(row.textContent, OLD.name, 'no unread count on the channel either (the server says 5)');
    await act(() => row.click());
    assert.deepEqual(picked, ['c-old'], 'it still opens, to read');
  });
}

test('no Archived row without archived channels, nor from an older server', async () => {
  const none = await mount(sidebar([GENERAL, LAUNCH]));
  assert.ok(!none.host.querySelector('[data-archived-channels]'));
  const older = await mount(sidebar([GENERAL, legacy(OLD)].map(legacy)));
  assert.ok(!older.host.querySelector('[data-archived-channels]'));
  assert.equal(rowsWith(older.host, OLD.name).length, 1, 'an older server keeps it in the list, as today');
});

test('the open archived channel shows its row, and the Archived row can still be closed', async () => {
  const { host } = await mount(sidebar([GENERAL, OLD], { selectedId: 'c-old' }));
  const toggle = host.querySelector('[data-archived-toggle]');
  // The row opens in a passive effect (Sidebar: setArchivedOpen when the open channel is archived), whose render
  // React schedules for later; on a busy runner it can land after mount()'s one tick, so wait for it.
  await until('Archived row open', () => toggle.getAttribute('aria-expanded') === 'true');
  assert.equal(rowsWith(host, OLD.name)[0].getAttribute('aria-current'), 'page');
  await act(() => toggle.click());
  assert.equal(toggle.getAttribute('aria-expanded'), 'false');
});

test('no archived channel is opened on its own; a link to one still opens it', () => {
  assert.equal(m.pickInitialChat(null, [], [OLD, LAUNCH], null).channel.id, 'c-launch');
  assert.equal(m.pickInitialChat(null, [{ id: 'k1' }], [OLD], null).kind, 'bot');
  assert.equal(m.pickInitialChat({ channelId: 'c-old' }, [], [OLD, LAUNCH], null).channel.id, 'c-old');
  const after = { deletedId: 'k1', selectedId: 'k1', isChannel: false, botsLeft: [] };
  assert.equal(m.chatAfterBotDelete({ ...after, channels: [OLD, LAUNCH] }).channel.id, 'c-launch');
  assert.equal(m.chatAfterBotDelete({ ...after, channels: [OLD] }).kind, 'none');
});

// ------------------------------------------------------------------------------------- 2. the open channel

const messages = [
  { id: 'u1', sender_role: 'user', sender_id: 'me', text: 'Plan the launch', created_at: '2026-12-14T14:00:00Z', tokens_used: 0 },
  { id: 'a1', sender_role: 'kwant', sender_id: 'Mia', text: 'Here is the plan. Shall I post it?', created_at: '2026-12-14T14:00:05Z', tokens_used: 0 },
];
const chat = (more) => h(m.ChatView, {
  title: OLD.name, subtitle: '', messages, streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
  onSendMessage: noop, onResolveApproval: noop, kwants: [], teams: [], onHighlightDone: noop, suggestions: [{ text: 'Write a post', botName: 'Mia' }], ...more,
});
const bar = (more = {}) => h(m.ArchivedBar, { paused: 2, onRestore: async () => {}, ...more });

test('an archived channel has the line and Restore instead of a composer, no Reply, and keeps Copy', async () => {
  const live = await mount(chat({}));
  // The same chat, not archived, has all of it: the checks below can tell the difference.
  assert.ok(live.host.querySelector('textarea'));
  assert.ok(live.host.querySelector('[aria-label^="Reply"]'));

  const { host } = await mount(chat({ archivedBar: bar() }));
  assert.ok(!host.querySelector('textarea'), 'no composer');
  assert.ok(!host.querySelector('form'));
  assert.ok(!host.querySelector('[aria-label^="Reply"]'), 'no Reply');
  assert.ok(host.querySelector('[aria-label="Copy reply"]'), 'Copy stays');
  assert.ok(!host.textContent.includes('Write a post'), 'no suggested prompts');
  const b = host.querySelector('[data-archived-bar]');
  assert.ok(b.textContent.includes('This channel is archived. Nothing new is posted here.'));
  assert.ok(b.textContent.includes('Restore turns 2 routines back on.'));
  assert.equal(b.querySelectorAll('button').length, 1);
});

test('Restored in place: the composer and Reply come back without reopening the chat', async () => {
  const { host, render } = await mount(chat({ archivedBar: bar() }));
  await render(chat({}));
  assert.ok(!host.querySelector('[data-archived-bar]'));
  assert.ok(host.querySelector('textarea'));
  assert.ok(host.querySelector('[aria-label^="Reply"]'));
});

test('"Ask about this" in an archived channel says why nothing was filled in', async () => {
  const said = [];
  await mount(chat({ archivedBar: bar(), onToast: (...a) => said.push(a) }));
  await act(() => window.dispatchEvent(new dom.window.CustomEvent(m.COMPOSE_PREFILL_EVENT, { detail: { text: 'About row 2' } })));
  assert.deepEqual(said, [['This channel is archived', 'Restore it to ask here.']]);
});

test('Restore: one request per press, focus kept, and a failure stays on screen with the button ready again', async () => {
  let calls = 0;
  let finish;
  const { host } = await mount(bar({ onRestore: () => { calls += 1; return new Promise((r) => { finish = r; }); } }));
  const button = host.querySelector('[data-archived-restore]');
  button.focus();
  await act(() => button.click());
  await act(() => button.click());
  assert.equal(calls, 1, 'a second press while it works asks nothing');
  assert.equal(button.textContent, 'Restoring…');
  assert.equal(button.getAttribute('aria-disabled'), 'true');
  assert.equal(document.activeElement, button);
  finish('Couldn’t restore it: the server is busy');
  await until('the failure shows', () => host.querySelector('[role="alert"]'));
  assert.equal(host.querySelector('[role="alert"]').textContent, 'Couldn’t restore it: the server is busy');
  assert.equal(button.textContent, 'Restore');
  assert.equal(button.getAttribute('aria-disabled'), null);
  await act(() => button.click());
  assert.equal(calls, 2);
  assert.ok(!host.querySelector('[role="alert"]'), 'the old failure is gone while it tries again');
});

test('an unanswered ask reads as closed, with nothing to press', async () => {
  const { host } = await mount(h(m.ArchivedAsk, { messageId: 'q1', from: 'Mia', text: 'Post it at 9?', flash: false }));
  assert.ok(host.textContent.includes('Mia · Closed when the channel was archived'));
  assert.ok(host.textContent.includes('Post it at 9?'));
  assert.equal(host.querySelectorAll('button, input, textarea, a').length, 0);
});

// App.tsx is too big to mount here; the rig's browser run covers it. This pins the wiring.
test('App: every ask kind is closed in an archived channel, and the read-only props win', () => {
  const app = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  for (const fn of ['renderQuestion', 'renderHumanStep', 'renderMcpSuggestion', 'renderConnectionSuggestion', 'renderBotAction', 'renderBotPlan', 'renderHire', 'renderRouteChoice']) {
    const at = app.indexOf(`const ${fn} = (`);
    assert.ok(at > 0, fn);
    assert.match(app.slice(at, at + 520), /readOnlyChat[\s\S]{0,360}?closedAsk\(/, fn);
  }
  const off = app.slice(app.indexOf('const readOnlyProps'), app.indexOf('const chat = (\n'));
  for (const p of ['pendingApprovals: []', 'onReact: undefined', 'suggestions: []', 'needsYouStrip: undefined', 'home: undefined']) assert.ok(off.includes(p), p);
  assert.match(app, /\{\.\.\.readOnlyProps\}\s*\/>/, 'spread last');
  assert.match(app, /\/api\/channels\/\$\{encodeURIComponent\(channel\.id\)\}\/restore`, \{ method: 'POST' \}/);
});

test('D1: a question the archive cancelled reads as closed by it; one skipped before, or on a live channel, does not', () => {
  const chan = { archived_at: '2026-12-15T09:00:00Z' };
  assert.equal(m.ch.closedByArchive(chan, 'cancelled', '2026-12-15T09:00:00.400Z'), true);
  assert.equal(m.ch.closedByArchive(chan, 'cancelled', '2026-12-15T08:59:59.000Z'), true, 'same second, other clock');
  assert.equal(m.ch.closedByArchive(chan, 'cancelled', '2026-12-14T10:00:00Z'), false, 'skipped the day before');
  assert.equal(m.ch.closedByArchive(chan, 'answered', '2026-12-15T09:00:01Z'), false);
  assert.equal(m.ch.closedByArchive({ archived_at: null }, 'cancelled', '2026-12-15T09:00:01Z'), false);
  assert.equal(m.ch.closedByArchive(undefined, 'cancelled', '2026-12-15T09:00:01Z'), false, 'older server');
  assert.equal(m.ch.closedByArchive(chan, 'cancelled', null), false);
  const app = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const at = app.indexOf('const renderQuestion = (');
  assert.match(app, /questionsApi\.listCancelledIn\(archivedOpenId\)\.then\(\(list\) => \{\s*if \(live\) setQuestions\(\(prev\) => list\.reduce\(applyQuestion, prev\)\)/, 'a reload reads them');
  const qs = fs.readFileSync(new URL('../src/questions.ts', import.meta.url), 'utf8');
  assert.match(qs, /\/api\/questions\?status=cancelled&context_id=\$\{enc\(contextId\)\}/);
  assert.match(app.slice(at, at + 520), /closedByArchive\(openChannel, q\.status, questions\[meta\.question_id\]\?\.answered_at\)\) return closedAsk\(/);
});

// archived-restore-reason: App.tsx's own renderQuestion, cut out and run in a live (restored) channel, so this tests
// which card it picks and not a copy of the rule.
const appCards = async () => {
  const app = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const from = app.indexOf('const closedAsk = (');
  const to = app.indexOf('/** Done or Skip on a browser step', from);
  assert.ok(from > 0 && to > from, 'renderQuestion is where this test looks for it');
  return loadBundled(`
    import { renderToStaticMarkup } from 'react-dom/server.browser';
    import { QuestionCard } from './src/components/QuestionCard';
    import { ArchivedAsk } from './src/components/ArchivedChannel';
    import { closedByArchive, isArchivedChannel } from './src/channels';
    import { applyQuestion, parseQuestionMeta, questionView } from './src/questions';
    export { applyQuestion };
    export const card = (rawMeta, questions, openChannel) => {
      const readOnlyChat = isArchivedChannel(openChannel);
      const kwantName = (id) => (id === 'k1' ? 'Mia' : undefined);
      const [turns, chatTitle, handleAnswerQuestion, handleDismissQuestion] = [{}, 'launch', async () => {}, async () => {}];
      ${app.slice(from, to)}
      return renderToStaticMarkup(renderQuestion({ id: 'm1', sender_id: 'k1' }, parseQuestionMeta(rawMeta), false));
    };
  `);
};
const askMeta = (more = {}) => JSON.stringify({ kind: 'ask_user', question_id: 'q1', question: 'Post it at 9?', choices: ['Yes', 'No'], status: 'open', answer: null, ...more });
const askLive = (more = {}) => ({
  id: 'q1', kwant_id: 'k1', channel_id: 'c-launch', direct_kwant_id: null, thread_id: null, turn_id: null, question: 'Post it at 9?', choices: ['Yes', 'No'],
  status: 'open', answer: null, message_id: 'm1', created_at: '2026-12-15T07:00:00Z', answered_at: null, ...more,
});
const BY_ARCHIVE = { status: 'cancelled', closed_reason: 'channel_archived' };

test('restored channel: a question the archive closed still says so, in the open tab and after a reload', async () => {
  const a = await appCards();
  const open = a.applyQuestion({ q1: askLive() }, askLive({ ...BY_ARCHIVE, answered_at: AT }));
  for (const [when, html] of [['after a reload', a.card(askMeta(BY_ARCHIVE), {}, LAUNCH)], ['in the open tab', a.card(askMeta(), open, LAUNCH)]]) {
    assert.ok(html.includes('Closed when the channel was archived'), `${when}: ${html}`);
    assert.ok(html.includes('Post it at 9?'), when);
    assert.ok(!html.includes('skipped'), when);
  }
});

test('restored channel: a question without the reason (a real skip, an older server) still says Dismissed', async () => {
  const a = await appCards();
  const skipped = { q1: askLive({ status: 'cancelled', closed_reason: null, answered_at: AT }) };
  for (const html of [a.card(askMeta({ status: 'cancelled' }), {}, LAUNCH), a.card(askMeta({ status: 'cancelled', closed_reason: null }), skipped, LAUNCH)]) {
    assert.match(html, /Dismissed: \w+ was told you skipped it/);
    assert.ok(!html.includes('Closed when'), html);
  }
  // Closed before the reason was kept: while the channel is archived, the time still tells
  assert.ok(a.card(askMeta({ status: 'cancelled' }), { q1: askLive({ status: 'cancelled', answered_at: AT }) }, OLD).includes('Closed when the channel was archived'));
});

test('a reason that comes after the close is kept, and one already known is not lost', async () => {
  const { applyQuestion } = await appCards();
  const [bare, told] = [askLive({ status: 'cancelled' }), askLive(BY_ARCHIVE)];
  assert.equal(applyQuestion({ q1: bare }, told).q1.closed_reason, 'channel_archived');
  const known = { q1: told };
  assert.equal(applyQuestion(known, askLive(BY_ARCHIVE)), known, 'the same again changes nothing');
  assert.equal(applyQuestion(known, bare), known);
});

test('D2: a team deleted elsewhere turns its open chat read-only (list catch-up, refused send, back to the tab)', () => {
  assert.equal(m.ch.sendFoundChannelArchived({ status: 409, code: 'channel_archived' }), true);
  assert.equal(m.ch.sendFoundChannelArchived({ status: 409, code: 'space_archived' }), false);
  assert.equal(m.ch.sendFoundChannelArchived({ status: 404, code: 'channel_archived' }), false);
  assert.equal(m.ch.sendFoundChannelArchived(new Error('HTTP 409')), false);
  assert.equal(m.ch.sendFoundChannelArchived(null), false);
  const app = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const fresh = app.slice(app.indexOf('const applyFreshChannels = ('), app.indexOf('applyFreshChannelsRef.current = applyFreshChannels'));
  assert.match(fresh, /nowArchived = channelsRef\.current\.filter\(\(c\) => !isArchivedChannel\(c\) && isArchivedChannel\(/);
  assert.match(fresh, /setTeams\(\(prev\) => prev\.filter\(\(t\) => !nowArchived\.some\(\(c\) => isTeamChannel\(c, t\)\)\)\)/);
  assert.match(fresh, /nowArchived\.some\(\(c\) => c\.id === selectedIdRef\.current\)\) setSelectedTeamId\(null\)/);
  assert.match(app, /isTargetChannel && sendFoundChannelArchived\(err\)\) liveListsRef\.current\?\.channels\.schedule\(\)/);
  const back = app.slice(app.indexOf('const onBack = () => {'), app.indexOf("window.addEventListener('focus', onBack)"));
  assert.match(back, /liveListsRef\.current\?\.channels\.schedule\(\)/);
  // the read-only view hangs on the open channel only, never on a team still being selected
  assert.match(app, /const readOnlyChat = isArchivedChannel\(openChannel\);/);
});

// ------------------------------------------------------------------------------------- 3. the picker

const form = (more) => h(m.RoutineForm, { kwants: [{ id: 'k1', name: 'Mia', title: '', avatar_sprite: 'architect' }], channels: [GENERAL, OLD, LAUNCH], onCancel: noop, onSaved: noop, ...more });
const openPlace = async (host) => act(() => host.querySelector('[data-routine-who-change]').click());
const places = (host) => [...host.querySelectorAll('select[id$="channel"] option')].map((o) => o.textContent);

test('a new routine can’t be pointed at an archived channel; a saved one keeps its place, marked', async () => {
  const fresh = await mount(form({}));
  await openPlace(fresh.host);
  assert.deepEqual(places(fresh.host), ['Direct chat with the bot', '#general', '#launch']);
  const seed = { kwant_id: 'k1', channel_id: 'c-old', name: 'Daily idea', instructions: 'One idea', schedule: { kind: 'daily', time: '09:00', tz: 'UTC' } };
  const saved = await mount(form({ seed }));
  await openPlace(saved.host);
  assert.deepEqual(places(saved.host), ['Direct chat with the bot', '#general', `#${OLD.name} (archived)`, '#launch']);
  assert.equal(saved.host.querySelector('select[id$="channel"]').value, 'c-old', 'opening the form moves nothing');
  const older = await mount(form({ channels: [GENERAL, OLD].map(legacy) }));
  await openPlace(older.host);
  assert.ok(places(older.host).includes(`#${OLD.name}`));
});

// ------------------------------------------------------------------------------------- 4. Delete Team

const routine = (id, more = {}) => ({ id, kwant_id: 'k1', channel_id: 'c-team', name: id, enabled: true, ...more });
const team = { id: 't1', name: 'tiktok', description: '', lead_kwant_id: 'k1', member_kwants: ['k1'] };
const modal = (archivedChatId, onDeleteTeam = async () => {}) => h(m.ManageTeamModal, {
  isOpen: true, team, kwants: [{ id: 'k1', name: 'Mia' }], onClose: noop, onUpdateTeam: async () => {}, onDeleteTeam, archivedChatId,
});
const deleteButton = (host) => [...host.querySelectorAll('button')].find((b) => /delete/i.test(b.textContent));
const effect = (host) => host.querySelector('[data-team-delete-effect]')?.textContent ?? null;

test('Delete Team says what happens before the second click, counting only the routines that post there', async () => {
  routes['/api/routines'] = [routine('a'), routine('b'), routine('off', { enabled: false }), routine('else', { channel_id: 'c-gen' })];
  const deleted = [];
  const { host } = await mount(modal('c-team', async (id) => deleted.push(id)));
  assert.equal(effect(host), null, 'nothing before the first click');
  await act(() => deleteButton(host).click());
  await until('the count loads', () => /2 routines/.test(effect(host) ?? ''));
  assert.equal(effect(host), 'The chat moves to Archived and 2 routines that post there are paused. The bots stay.');
  assert.deepEqual(deleted, [], 'said before anything is deleted');
  assert.equal(deleteButton(host).getAttribute('aria-describedby'), host.querySelector('[data-team-delete-effect]').id);
  await act(() => deleteButton(host).click());
  assert.deepEqual(deleted, ['t1']);
});

test('Delete Team leaves the routine part out when there are none, and says nothing new on an older server', async () => {
  const none = await mount(modal('c-team'));
  await act(() => deleteButton(none.host).click());
  await until('the count loads', () => effect(none.host) === 'The chat moves to Archived. The bots stay.');
  const older = await mount(modal(null));
  await act(() => deleteButton(older.host).click());
  assert.equal(effect(older.host), null);
});

test('the words: one routine, a count that never loaded, and which servers archive', () => {
  assert.equal(m.ch.deleteTeamLine(1), 'The chat moves to Archived and 1 routine that posts there is paused. The bots stay.');
  assert.equal(m.ch.deleteTeamLine(null), 'The chat moves to Archived, and any routines that post there are paused. The bots stay.');
  assert.equal(m.ch.restoreNote(1), 'Restore turns 1 routine back on.');
  assert.equal(m.ch.restoreNote(0), null);
  assert.equal(m.ch.restoreNote(undefined), null);
  assert.equal(m.ch.archivedSubtitle(1), 'Archived · 1 bot');
  assert.equal(m.ch.archivesChats([GENERAL]), true, 'null counts: the server knows about archiving');
  assert.equal(m.ch.archivesChats([legacy(GENERAL)]), false);
});
