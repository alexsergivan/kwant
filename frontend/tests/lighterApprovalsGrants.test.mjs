// Lighter approvals, parts 2 and 3 (Oleks, 2026-12-05; plan: autonomy/lighter-approvals/plan.md; API: juno-impl.md
// "## API for Pixel"). Part 2: a card that names its risk (`details.grant`) offers "Always allow for <bot>", saved
// bot-wide for that one kind of step, and the bot's settings list it by what it allows. Part 3: a card the bot carried
// on past (`waiting` plus `expires_at`, or the live ApprovalWaiting event) becomes a compact "Waiting for your OK" row
// with Allow / Don't. Every new path sits behind "field present": an older server keeps today's cards.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModernApprovalCard } from './src/components/ModernApprovalCard';
  import { AlwaysAllowedList } from './src/components/ApprovalsSetting';
  export { grantOf, shortGrantLabel } from './src/components/ModernApprovalCard';
  export { untilClock } from './src/clock';
  export * from './src/alwaysAllowed';
  export { approvalFromAway, upsertApproval, markApprovalWaiting, lateAnswerText } from './src/approvals';
  export { affectsAway } from './src/away';
  export const card = (approval, p = {}) => renderToStaticMarkup(React.createElement(ModernApprovalCard, { approval, onResolve: () => {}, phone: false, ...p }));
  export const list = (rows) => renderToStaticMarkup(React.createElement(AlwaysAllowedList, { kwantId: 'k1', kwantName: 'Mia', initial: rows, now: Date.parse('2026-12-05T12:00:00Z') }));
`);

const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();

const host = { kind: 'host', target: 'api.brightsky.dev', label: 'going online to api.brightsky.dev' };
const bashCard = (extra = {}) => ({
  id: 'ap1',
  tool_name: 'Bash',
  details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'Mia', input: { command: 'curl https://api.brightsky.dev/weather' }, ...extra },
});

// ---- Part 2: the card ---------------------------------------------------------------------------

test('grantOf reads the card’s grant and ignores anything it can’t name', () => {
  assert.deepEqual(m.grantOf(bashCard({ grant: host })), host);
  for (const kind of ['program', 'app_tool', 'path']) assert.equal(m.grantOf(bashCard({ grant: { ...host, kind } }))?.kind, kind);
  for (const bad of [null, 'x', { ...host, kind: 'tool' }, { ...host, label: '' }, { ...host, target: 3 }, { kind: 'host', target: 'a' }])
    assert.equal(m.grantOf(bashCard({ grant: bad })), null, JSON.stringify(bad));
  assert.equal(m.grantOf(bashCard()), null);
});

test('a card with a grant offers "Always allow for <bot>" and says what it lets the bot do, in words a phone can see', () => {
  const html = m.card(bashCard({ grant: host }));
  const t = text(html);
  assert.match(t, /Always allow for Mia/);
  assert.doesNotMatch(t, /Always this session/);
  assert.match(html, /data-approval-always-bot=""/);
  assert.match(html, /title="Mia won’t ask again before going online to api\.brightsky\.dev, in any chat or routine\."/);
  assert.match(html, /data-approval-always-line=""/);
  assert.match(t, /Always allow: Mia won’t ask again before going online to api\.brightsky\.dev\./);
});

test('a grant brings "Always allow for <bot>" to a command on your computer too (the server saves it now)', () => {
  const shell = { id: 'ap2', tool_name: 'execute_shell', details: { source: 'local_shell', kwant_name: 'Mia', arguments: { command: 'ffmpeg -i a.mp4 b.gif' }, grant: { kind: 'program', target: 'ffmpeg', label: 'running ffmpeg' } } };
  assert.match(text(m.card(shell)), /Always allow for Mia/);
  const old = { ...shell, details: { ...shell.details, grant: undefined } };
  assert.doesNotMatch(text(m.card(old)), /Always allow/, 'no grant: never remembered, as today');
});

test('no grant keeps today’s buttons; a payment or an always-ask card never gets one', () => {
  assert.match(text(m.card(bashCard())), /Always this session/);
  assert.doesNotMatch(text(m.card(bashCard({ grant: host, payment_reason: 'pays $5 on stripe.com' }))), /Always allow/);
  assert.doesNotMatch(text(m.card(bashCard({ grant: host, always_ask: true }))), /Always allow/);
});

test('a long bot name never breaks the button label, and never pushes the button past the card (Rigel B1)', () => {
  const name = 'Low content book trending and low competetive idea finder';
  const html = m.card(bashCard({ grant: host, kwant_name: name }));
  // One line that shortens with an ellipsis; the button may be no wider than its row but keeps its label's width
  // while that fits, so a short name still sits beside Deny and a long one drops to its own line.
  assert.match(html, new RegExp(`<span class="[^"]*\\btruncate\\b[^"]*\\bmin-w-0\\b[^"]*">Always allow for ${name}</span>`));
  const btn = html.match(/<button[^>]*data-approval-always-bot=""[^>]*>/)?.[0] ?? '';
  assert.match(btn, /\bmax-w-full\b/);
  assert.doesNotMatch(btn, /\bmin-w-(0|fit)\b/, 'the automatic minimum (label width, capped at the row) keeps the wrap');
  assert.match(btn, new RegExp(`aria-label="Always allow for ${name}"`), 'a screen reader hears the whole name');
});

test('after Always allow, the reply’s grant_saved is said in words', () => {
  const saved = { grant_saved: { id: 'bot:1', scope: 'bot', kind: 'host', target: 'api.brightsky.dev', label: 'going online to api.brightsky.dev' } };
  assert.equal(m.lateAnswerText(saved, 'Mia'), 'Mia won’t ask again before going online to api.brightsky.dev, in any chat or routine. You can take it back in Mia’s settings.');
  assert.equal(m.lateAnswerText({ ...saved, resumed: 'new_turn' }, 'Mia'), 'Allowed. Mia is picking the work back up and won’t ask again before going online to api.brightsky.dev.');
  assert.equal(m.lateAnswerText({ ok: true }, 'Mia'), null, 'a plain answer says nothing');
});

// ---- Part 2: the settings list ------------------------------------------------------------------

const botRow = { id: 'bot:1', scope: 'bot', kind: 'host', target: 'api.brightsky.dev', label: 'going online to api.brightsky.dev', tool_name: 'Bash',
  conversation: null, conversation_kind: 'bot', conversation_label: 'every chat', created_at: '2026-12-05T11:00:00Z' };
const convRow = { id: 'conv:t1:mcp__github__create_issue', scope: 'conversation', kind: 'tool', target: 'mcp__github__create_issue', label: null,
  tool_name: 'mcp__github__create_issue', conversation: 't1', conversation_kind: 'thread', conversation_label: 'Weekly report', created_at: '2026-12-05T10:00:00Z' };

test('parseAlwaysAllowed keeps bot-wide rows (no conversation) and the new fields', () => {
  const rows = m.parseAlwaysAllowed([botRow, convRow]);
  assert.equal(rows.length, 2);
  assert.equal(rows[0].scope, 'bot');
  assert.equal(rows[0].label, 'going online to api.brightsky.dev');
  assert.equal(rows[0].id, 'bot:1');
  assert.equal(rows[1].scope, 'conversation');
  // An older server's row (no id, no scope) still reads as a per-conversation one.
  const old = m.parseAlwaysAllowed([{ tool_name: 'Bash', conversation: 't1', conversation_kind: 'thread', conversation_label: 'X', created_at: '' }]);
  assert.equal(old[0].scope, 'conversation');
  assert.equal(old[0].id, undefined);
});

test('the list names a bot-wide grant by what it allows, "in every chat and routine", not by its tool', () => {
  const html = m.list(m.parseAlwaysAllowed([botRow, convRow]));
  const t = text(html);
  assert.match(t, /Going online to api\.brightsky\.dev in every chat and routine/);
  assert.doesNotMatch(t, /\bBash\b/);
  assert.match(t, /in Weekly report/, 'an old row reads as today');
  assert.match(html, /aria-label="Take back: Going online to api\.brightsky\.dev in every chat and routine"/);
});

test('Take back sends the row’s id when it has one, else the old conversation and tool', async () => {
  const sent = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (_u, init) => { sent.push(JSON.parse(init.body)); return new Response(JSON.stringify({ revoked: 1, always_allowed: [] }), { status: 200 }); };
  try {
    await m.alwaysAllowedApi.revoke('k1', m.parseAlwaysAllowed([botRow])[0]);
    await m.alwaysAllowedApi.revoke('k1', { conversation: 't1', tool_name: 'Bash' });
    await m.alwaysAllowedApi.revoke('k1');
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.deepEqual(sent, [{ id: 'bot:1' }, { conversation: 't1', tool_name: 'Bash' }, {}]);
});

// ---- Part 3: the waiting row --------------------------------------------------------------------

const asked = '2026-12-05T11:00:00Z';
const expires = '2026-12-06T11:00:00Z';

test('an away row carries expires_at; the live ApprovalWaiting event marks a card waiting', () => {
  const item = { kind: 'approval', id: 'ap1', kwant_id: 'k1', kwant_name: 'Mia', title: 'Use Bash', summary: '', status: 'waiting', timestamp: asked,
    link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' }, tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', input: { command: 'ls' } }, expires_at: expires };
  const a = m.approvalFromAway(item);
  assert.equal(a.waiting, true);
  assert.equal(a.expires_at, expires);
  const live = { ...bashCard(), kwant_id: 'k1', link: null };
  const [w] = m.markApprovalWaiting([live], { id: 'ap1', kwant_id: 'k1', expires_at: expires });
  assert.equal(w.waiting, true);
  assert.equal(w.expires_at, expires);
  assert.deepEqual(m.markApprovalWaiting([live], { id: 'other', expires_at: expires }), [live], 'another card: unchanged');
  // A refresh that comes without expires_at keeps the one the event gave.
  const [kept] = m.upsertApproval([w], { ...live, waiting: true });
  assert.equal(kept.expires_at, expires);
  assert.equal(m.affectsAway('ApprovalWaiting'), true);
});

test('a card the bot carried on past is a compact "Waiting for your OK" row with Allow and Skip', () => {
  const html = m.card({ ...bashCard({ grant: host }), waiting: true, asked_at: asked, expires_at: expires });
  const t = text(html);
  assert.match(html, /data-approval-waiting-row=""/);
  assert.match(t, /Waiting for your OK/);
  assert.match(t, /Mia carried on without this step/);
  assert.match(t, /Mia wants to run a command/);
  assert.match(t, /You can answer until /);
  assert.match(html, /data-approval-allow=""[^>]*>[^]*?Allow</);
  assert.match(t, /Skip/);
  assert.match(html, /aria-label="Skip this step"/);
  assert.doesNotMatch(t, /Don’t/);
  assert.match(html, /data-approval-waiting-command=""[^>]*>curl https:\/\/api\.brightsky\.dev\/weather</);
  assert.doesNotMatch(t, /Always allow|Say why|Still open/, 'two answers only');
  assert.doesNotMatch(html, /#[0-9a-f]{6}/i);
});

test('a waiting card from an older server (no expires_at) keeps today’s "Still open" card', () => {
  const t = text(m.card({ ...bashCard(), waiting: true, asked_at: asked }));
  assert.match(t, /Still open: you can still allow/);
  assert.doesNotMatch(t, /Waiting for your OK/);
});

// ---- Mira's copy check (Dec 5) -------------------------------------------------------------------

test('no grant, a payment or an always-ask card: no Always allow line', () => {
  assert.doesNotMatch(m.card(bashCard()), /data-approval-always-line/);
  assert.doesNotMatch(m.card(bashCard({ grant: host, payment_reason: 'pays $5 on stripe.com' })), /data-approval-always-line/);
  assert.doesNotMatch(m.card(bashCard({ grant: host, always_ask: true })), /data-approval-always-line/);
});

test('a long path in the line is cut in the middle; the title keeps it whole', () => {
  const path = { kind: 'path', target: '/Users/oleks/Documents/Projects/weekly-weather/Desktop', label: 'changing files in /Users/oleks/Documents/Projects/weekly-weather/Desktop' };
  assert.equal(m.shortGrantLabel(path), 'changing files in /Users/oleks/Do…weather/Desktop');
  assert.equal(m.shortGrantLabel(host), host.label, 'short enough: as written');
  const html = m.card(bashCard({ grant: path }));
  assert.match(text(html), /Always allow: Mia won’t ask again before changing files in \/Users\/oleks\/Do…weather\/Desktop\./);
  assert.match(html, /title="Mia won’t ask again before changing files in \/Users\/oleks\/Documents\/Projects\/weekly-weather\/Desktop, in any chat or routine\."/);
});

test('the answer-until time says "tomorrow" on the next local day', () => {
  const now = new Date(2026, 11, 5, 19, 22).getTime();
  assert.equal(m.untilClock(new Date(2026, 11, 6, 19, 22), now, 'en-GB'), 'tomorrow, 19:22');
  assert.equal(m.untilClock(new Date(2026, 11, 5, 21, 0), now, 'en-GB'), '21:00');
  assert.equal(m.untilClock(new Date(2026, 11, 7, 9, 5), now, 'en-GB'), '7 Dec, 09:05');
  assert.equal(m.untilClock(null, now), null);
});
