// Lighter approvals, parts 2 and 3 (Oleks, 2026-12-05; plan: autonomy/lighter-approvals/plan.md; API: juno-impl.md
// "## Grant API (sent to Pixel)", draft #1712). Part 2: a card that names its risk (`details.always_allow`) offers "Always allow for <bot>", saved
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
  export { grantOf, grantWho, shortGrantLabel, approvalAction, asksEveryTimeNote } from './src/components/ModernApprovalCard';
  export { untilClock } from './src/clock';
  export * from './src/alwaysAllowed';
  export { approvalFromAway, upsertApproval, markApprovalWaiting, lateAnswerText } from './src/approvals';
  export { affectsAway } from './src/away';
  export const card = (approval, p = {}) => renderToStaticMarkup(React.createElement(ModernApprovalCard, { approval, onResolve: () => {}, phone: false, ...p }));
  export const list = (rows) => renderToStaticMarkup(React.createElement(AlwaysAllowedList, { kwantId: 'k1', kwantName: 'Mia', initial: rows, now: Date.parse('2026-12-05T12:00:00Z') }));
`);

const text = (html) => html.replace(/<\/?code[^>]*>/g, '').replace(/<[^>]+>/g, ' ').replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();

// Juno's final shape (risk_key.rs): {kind, value, label}; the label already says "in every chat".
const host = { kind: 'host', value: 'api.brightsky.dev', label: 'api.brightsky.dev in every chat' };
const prog = { kind: 'program', value: 'docker ps', label: '`docker ps` in every chat' };
const app = { kind: 'app_tool', value: 'mcp__github__create_issue', label: 'mcp__github__create_issue in every chat' };
const bashCard = (extra = {}) => ({
  id: 'ap1',
  tool_name: 'Bash',
  details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'Mia', input: { command: 'curl https://api.brightsky.dev/weather' }, ...extra },
});

// ---- Part 2: the card ---------------------------------------------------------------------------

test('grantOf reads the card’s always_allow and ignores anything it can’t name', () => {
  assert.deepEqual(m.grantOf(bashCard({ always_allow: host })), host);
  for (const g of [prog, app]) assert.deepEqual(m.grantOf(bashCard({ always_allow: g })), g);
  assert.deepEqual(m.grantOf(bashCard({ always_allow: { kind: 'host', value: 'a.dev' } })), { kind: 'host', value: 'a.dev', label: 'a.dev in every chat' }, 'no label: ours');
  for (const bad of [null, 'x', { ...host, kind: 'tool' }, { ...host, kind: 'path' }, { ...host, value: '' }, { ...host, value: 3 }, { kind: 'host', target: '', label: 'x' }])
    assert.equal(m.grantOf(bashCard({ always_allow: bad })), null, JSON.stringify(bad));
  assert.equal(m.grantOf(bashCard()), null);
});

// Rigel B2: contract.md and #1712 send `details.grant {kind, target, label}` and `grant_saved {kind, target, label}`, never always_allow.
const g1712 = { kind: 'host', target: 'api.brightsky.dev', label: 'going online to api.brightsky.dev' };
test('the #1712 shape: details.grant {kind, target} gives the card its Always allow line and button, and grant_saved.target its toast (Rigel B2)', () => {
  assert.deepEqual(m.grantOf(bashCard({ grant: g1712 })), { kind: 'host', value: 'api.brightsky.dev', label: 'going online to api.brightsky.dev' });
  assert.deepEqual(m.grantOf(bashCard({ grant: { kind: 'program', target: 'docker ps', label: 'running `docker ps`' } }))?.value, 'docker ps');
  assert.equal(m.grantOf(bashCard({ grant: { kind: 'host', value: 'a.dev' } }))?.value, 'a.dev', 'value still read as a fallback');
  assert.equal(m.grantOf(bashCard({ grant: { kind: 'nope', target: 'a.dev' } })), null);
  assert.equal(m.grantOf(bashCard({ grant: g1712, always_allow: prog }))?.kind, 'host', 'details.grant wins');
  const html = m.card(bashCard({ grant: g1712 }), { botName: 'Mia' });
  const t = text(html);
  assert.match(t, /Always allow: Mia won’t ask again before going online to api\.brightsky\.dev\./);
  assert.match(html, /data-approval-always-bot=""/);
  assert.match(html, /aria-label="Always allow for Mia"/);
  assert.doesNotMatch(t, /Always allow any|in this chat/);
  const said = 'Mia won’t ask again before going online to api.brightsky.dev, in any chat or routine. You can take it back in Mia’s settings.';
  assert.equal(m.lateAnswerText({ ok: true, grant_saved: g1712 }, 'Mia'), said);
  assert.equal(m.lateAnswerText({ ok: true, grant_saved: { kind: 'program', target: 'docker ps', label: 'running `docker ps`' } }, 'Mia'), 'Mia won’t ask again before running docker ps, in any chat or routine. You can take it back in Mia’s settings.');
  assert.equal(m.lateAnswerText({ ok: true }, 'Mia', m.grantOf(bashCard({ grant: g1712 }))), said, 'no grant_saved: the card-built toast');
  // List rows (contract item 6): {id, kind, target, label}.
  const rows = m.parseAlwaysAllowed([{ id: 'bot:host:api.brightsky.dev', scope: 'bot', kind: 'host', target: 'api.brightsky.dev', label: 'going online to api.brightsky.dev', tool_name: 'WebFetch', conversation: null, conversation_kind: 'bot', conversation_label: 'every chat', created_at: '2026-12-05T11:00:00Z' }]);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].value, 'api.brightsky.dev');
});

test('the card says what a grant allows in words, never the server’s "in every chat" twice, and a command in mono', () => {
  const t = (g) => text(m.card(bashCard({ always_allow: g })));
  assert.match(t(prog), /Always allow: Mia won’t ask again before running docker ps\./);
  assert.match(t(app), /Always allow: Mia won’t ask again before opening an issue on GitHub\./);
  for (const g of [host, prog, app]) {
    assert.doesNotMatch(t(g), /in every chat/, 'the label’s scope is ours: "in any chat or routine"');
    assert.doesNotMatch(t(g), /`/, 'no literal backticks');
  }
  const html = m.card(bashCard({ always_allow: prog }));
  assert.match(html, /<code class="[^"]*\bfont-mono\b[^"]*">docker ps<\/code>/);
  assert.match(html, /title="Mia won’t ask again before running docker ps, in any chat or routine\."/);
});

test('the period sits right after the mono chip: no space, no text node, no right padding between (Mira, 5abed499 fix 1)', () => {
  const line = (g) => m.card(bashCard({ always_allow: g })).match(/<p[^>]*data-approval-always-line[^>]*>([\s\S]*?)<\/p>/)[1];
  const p = line(prog);
  assert.match(p, /<span class="whitespace-nowrap" data-grant-end=""><code class="[^"]*">docker ps<\/code>\.<\/span>$/, 'chip and period are one unbreakable unit, period last');
  const chip = p.match(/<code class="([^"]*)">docker ps/)[1].split(' ');
  assert.ok(!chip.includes('px-1') && !chip.includes('pr-1'), `no full right padding before the period: ${chip}`);
  assert.doesNotMatch(p, /<\/code>\s+\./);
  // Words end with the period in the same text: "on GitHub." and the host.
  assert.match(line(app), /opening an issue on GitHub\.$/);
  assert.match(line(host), /going online to api\.brightsky\.dev\.$/);
});

test('a card with a grant offers "Always allow for <bot>" and says what it lets the bot do, in words a phone can see', () => {
  const html = m.card(bashCard({ always_allow: host }));
  const t = text(html);
  assert.match(t, /Always allow for Mia/);
  assert.doesNotMatch(t, /Always allow any|in this chat/);
  assert.match(html, /data-approval-always-bot=""/);
  assert.match(html, /title="Mia won’t ask again before going online to api\.brightsky\.dev, in any chat or routine\."/);
  assert.match(html, /data-approval-always-line=""/);
  assert.match(t, /Always allow: Mia won’t ask again before going online to api\.brightsky\.dev\./);
});

test('a grant brings "Always allow for <bot>" to a command on your computer too (the server saves it now)', () => {
  const shell = { id: 'ap2', tool_name: 'execute_shell', details: { source: 'local_shell', kwant_name: 'Mia', arguments: { command: 'ffmpeg -i a.mp4 b.gif' }, always_allow: { kind: 'program', value: 'ffmpeg', label: '`ffmpeg` in every chat' } } };
  assert.match(text(m.card(shell)), /Always allow for Mia/);
  const old = { ...shell, details: { ...shell.details, always_allow: undefined } };
  assert.doesNotMatch(text(m.card(old)), /Always allow/, 'no grant: never remembered, as today');
});

test('team-always-allow: a card in a team’s chat offers "Always allow for the team", names the team on its line, title and aria-label', () => {
  const html = m.card(bashCard({ always_allow: host, grant_team: { id: 't1', name: 'Song Studio' } }));
  const t = text(html);
  assert.match(t, /Always allow for the team/);
  assert.doesNotMatch(t, /Always allow for Mia/);
  assert.match(t, /Always allow: every bot in Song Studio won’t ask again before going online to api\.brightsky\.dev\./);
  assert.match(html, /title="Every bot in Song Studio won’t ask again before going online to api\.brightsky\.dev, in any chat or routine\."/);
  // WCAG 2.5.3 Label in Name: the accessible name starts with the visible label, then names the team
  assert.match(html, /aria-label="Always allow for the team \(every bot in Song Studio\)"/);
  // Mira (Dec 16): the visible label is short enough for 320 px whatever the team is called; it still truncates
  assert.match(html, /<span class="[^"]*\btruncate\b[^"]*\bmin-w-0\b[^"]*">Always allow for the team<\/span>/);
  // The line under the card gets a third line on phones so what is allowed is never cut off; two on desktop
  assert.match(html, /<p[^>]*class="[^"]*\bline-clamp-3 sm:line-clamp-2\b[^"]*"[^>]*data-approval-always-line=""/);
  // A direct chat keeps the bot's name on the button
  assert.match(m.card(bashCard({ always_allow: host })), /">Always allow for Mia<\/span>/);
  // No grant: a team never widens the one for this chat
  assert.match(text(m.card(bashCard({ grant_team: { id: 't1', name: 'Song Studio' } }))), /Always allow any command/);
  assert.equal(m.grantWho('Mia', null), 'Mia');
  assert.equal(m.grantWho(null, null, true), 'This bot');
  assert.equal(m.grantWho('Mia', 'Song Studio', true), 'Every bot in Song Studio');
});

test('team-always-allow: the toast after Always allow names the team when the server saved it for every bot in it', () => {
  const saved = { kind: 'host', target: 'api.brightsky.dev', label: 'api.brightsky.dev in every chat', team: { id: 't1', name: 'Song Studio' } };
  assert.equal(
    m.lateAnswerText({ ok: true, grant_saved: saved }, 'Mia'),
    'Every bot in Song Studio won’t ask again before going online to api.brightsky.dev, in any chat or routine. You can take it back in the settings of any bot in the team.',
  );
  assert.equal(
    m.lateAnswerText({ ok: true, resumed: 'new_turn', grant_saved: saved }, 'Mia'),
    'Allowed. Mia is picking the work back up, and every bot in Song Studio won’t ask again before going online to api.brightsky.dev.',
  );
  assert.equal(m.lateAnswerText({ ok: true, grant_saved: { ...saved, team: null } }, 'Mia'), 'Mia won’t ask again before going online to api.brightsky.dev, in any chat or routine. You can take it back in Mia’s settings.');
});

test('team-always-allow: the list keeps team rows, says they are for every bot in the team, and Take back sends their id', async () => {
  const teamRow = {
    id: 'team:t1:prod_floor:spc_default:push_main', scope: 'team', team_id: 't1', team_name: 'Song Studio', kind: 'prod_floor',
    target: 'spc_default:push_main', value: 'spc_default:push_main', label: 'pushing to main in Default', tool_name: 'mcp__github__merge_pull_request',
    conversation: null, conversation_kind: 'team', conversation_label: 'every bot in Song Studio', created_at: '2026-12-05T11:00:00Z',
  };
  const [row] = m.parseAlwaysAllowed([teamRow]);
  assert.equal(row.scope, 'team');
  assert.equal(row.id, teamRow.id);
  assert.equal(row.team_name, 'Song Studio');
  assert.equal(m.grantWhere(row), 'for every bot in Song Studio');
  assert.deepEqual(m.parseAlwaysAllowed([{ ...teamRow, id: '' }, { ...teamRow, team_name: undefined }, { ...teamRow, kind: 'nope' }]), [], 'a row that can’t be named or taken back is skipped');
  assert.match(text(m.list([row])), /for every bot in Song Studio/);
  const sent = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (_u, init) => { sent.push(JSON.parse(init.body)); return new Response(JSON.stringify({ revoked: 1, always_allowed: [] }), { status: 200 }); };
  try {
    assert.deepEqual((await m.alwaysAllowedApi.revoke('k1', row)).left, []);
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.deepEqual(sent, [{ id: teamRow.id }]);
});

test('no grant keeps today’s buttons; a payment or an always-ask card never gets one', () => {
  assert.match(text(m.card(bashCard())), /Always allow any command/);
  assert.doesNotMatch(text(m.card(bashCard({ always_allow: host, payment_reason: 'pays $5 on stripe.com' }))), /Always allow/);
  assert.doesNotMatch(text(m.card(bashCard({ always_allow: host, always_ask: true }))), /Always allow/);
});

test('a long bot name never breaks the button label, and never pushes the button past the card (Rigel B1)', () => {
  const name = 'Low content book trending and low competetive idea finder';
  const html = m.card(bashCard({ always_allow: host, kwant_name: name }));
  // One line that shortens with an ellipsis; the button may be no wider than its row but keeps its label's width
  // while that fits, so a short name still sits beside Deny and a long one drops to its own line.
  assert.match(html, new RegExp(`<span class="[^"]*\\btruncate\\b[^"]*\\bmin-w-0\\b[^"]*">Always allow for ${name}</span>`));
  const btn = html.match(/<button[^>]*data-approval-always-bot=""[^>]*>/)?.[0] ?? '';
  assert.match(btn, /\bmax-w-full\b/);
  assert.doesNotMatch(btn, /\bmin-w-(0|fit)\b/, 'the automatic minimum (label width, capped at the row) keeps the wrap');
  assert.match(btn, new RegExp(`aria-label="Always allow for ${name}"`), 'a screen reader hears the whole name');
});

test('after Always allow, the toast says what the card’s always_allow lets the bot do (the reply has no grant_saved)', () => {
  const said = 'Mia won’t ask again before going online to api.brightsky.dev, in any chat or routine. You can take it back in Mia’s settings.';
  assert.equal(m.lateAnswerText({ ok: true }, 'Mia', host), said);
  assert.equal(m.lateAnswerText({ ok: true, resumed: 'new_turn' }, 'Mia', host), 'Allowed. Mia is picking the work back up and won’t ask again before going online to api.brightsky.dev.');
  assert.equal(m.lateAnswerText({ ok: true }, 'Mia', prog), 'Mia won’t ask again before running docker ps, in any chat or routine. You can take it back in Mia’s settings.');
  // A server that does send grant_saved still counts, in either shape.
  assert.equal(m.lateAnswerText({ grant_saved: host }, 'Mia'), said);
  assert.equal(m.lateAnswerText({ grant_saved: { label: 'going online to api.brightsky.dev' } }, 'Mia'), said);
  assert.equal(m.lateAnswerText({ ok: true }, 'Mia'), null, 'a plain answer says nothing');
  assert.equal(m.lateAnswerText({ ok: true }, 'Mia', null), null);
});

// ---- Part 2: the settings list ------------------------------------------------------------------

// GET /api/kwants/:id/always-allowed (#1712): bot rows have no id; Take back names them by {kind, value}.
const botRow = { scope: 'bot', kind: 'host', value: 'api.brightsky.dev', label: 'api.brightsky.dev in every chat', tool_name: 'WebFetch',
  conversation: null, conversation_kind: 'bot', conversation_label: 'every chat', created_at: '2026-12-05T11:00:00Z' };
const progRow = { ...botRow, kind: 'program', value: 'docker ps', label: '`docker ps` in every chat', tool_name: 'Bash', created_at: '2026-12-05T10:30:00Z' };
const convRow = { scope: 'conversation', tool_name: 'mcp__github__create_issue', conversation: 't1', conversation_kind: 'thread', conversation_label: 'Weekly report', created_at: '2026-12-05T10:00:00Z' };

test('a per-chat row for an app tool reads in the card’s words, not the raw name (Mira, 5abed499 fix 3)', () => {
  assert.equal(m.grantName({ tool_name: 'mcp__notion__create_page' }), 'Create a page on Notion');
  assert.equal(m.grantName({ tool_name: 'mcp__github__create_issue' }), 'Open an issue on GitHub');
});

test('parseAlwaysAllowed keeps bot-wide rows (no conversation, no id) with their kind and value', () => {
  const rows = m.parseAlwaysAllowed([botRow, progRow, convRow]);
  assert.equal(rows.length, 3);
  assert.equal(rows[0].scope, 'bot');
  assert.equal(rows[0].kind, 'host');
  assert.equal(rows[0].value, 'api.brightsky.dev');
  assert.equal(rows[1].value, 'docker ps');
  assert.equal(rows[2].scope, 'conversation');
  // A bot row it can't name is skipped rather than shown as a bare tool.
  assert.equal(m.parseAlwaysAllowed([{ ...botRow, value: '' }]).length, 0);
  // An older server's row (no scope) still reads as a per-conversation one.
  const old = m.parseAlwaysAllowed([{ tool_name: 'Bash', conversation: 't1', conversation_kind: 'thread', conversation_label: 'X', created_at: '' }]);
  assert.equal(old[0].scope, 'conversation');
});

test('the list names a bot-wide grant by what it allows, "in every chat and routine", never the server’s "in every chat" too', () => {
  const html = m.list(m.parseAlwaysAllowed([botRow, progRow, convRow]));
  const t = text(html);
  assert.match(t, /Going online to api\.brightsky\.dev in every chat and routine/);
  assert.match(t, /Running docker ps in every chat and routine/);
  assert.match(html, /<code class="[^"]*\bfont-mono\b[^"]*">docker ps<\/code>/);
  assert.doesNotMatch(t, /in every chat in every|in every chat ·|`/);
  assert.doesNotMatch(t, /\b(Bash|WebFetch)\b/);
  assert.match(t, /in Weekly report/, 'an old row reads as today');
  assert.match(html, /aria-label="Take back: Going online to api\.brightsky\.dev in every chat and routine"/);
  assert.match(html, /aria-label="Take back: Running docker ps in every chat and routine"/);
  assert.equal((html.match(/data-always-allowed-row/g) || []).length, 3, 'two bot rows with no id are still two rows');
});

test('Take back sends {kind, value} for a bot row, the conversation and tool for a per-chat one, {} for all; uses the returned list', async () => {
  const sent = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (_u, init) => { sent.push(JSON.parse(init.body)); return new Response(JSON.stringify({ revoked: 1, always_allowed: [convRow] }), { status: 200 }); };
  try {
    const { left } = await m.alwaysAllowedApi.revoke('k1', m.parseAlwaysAllowed([botRow])[0]);
    assert.deepEqual(left.map((r) => r.tool_name), ['mcp__github__create_issue']);
    await m.alwaysAllowedApi.revoke('k1', m.parseAlwaysAllowed([convRow])[0]);
    await m.alwaysAllowedApi.revoke('k1');
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.deepEqual(sent, [{ kind: 'host', value: 'api.brightsky.dev' }, { conversation: 't1', tool_name: 'mcp__github__create_issue' }, {}]);
});

test('a 400 from Take back is said in the server’s words', async () => {
  const realFetch = globalThis.fetch;
  globalThis.fetch = async () => new Response(JSON.stringify({ error: 'unknown kind' }), { status: 400 });
  try {
    await assert.rejects(m.alwaysAllowedApi.revoke('k1', m.parseAlwaysAllowed([botRow])[0]), { message: 'Unknown kind.' });
  } finally {
    globalThis.fetch = realFetch;
  }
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
  const html = m.card({ ...bashCard({ always_allow: host }), waiting: true, asked_at: asked, expires_at: expires });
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

test('no grant: the line for this chat, never the grant’s; a payment or an always-ask card: no line', () => {
  assert.match(text(m.card(bashCard())), /Always allow: in this chat, Mia won’t ask again before running any command, until you take it back\./);
  assert.doesNotMatch(m.card(bashCard({ always_allow: host, payment_reason: 'pays $5 on stripe.com' })), /data-approval-always-line/);
  assert.doesNotMatch(m.card(bashCard({ always_allow: host, always_ask: true })), /data-approval-always-line/);
});

test('a long host or command in the line is cut in the middle; the title keeps it whole', () => {
  const long = { kind: 'host', value: 'eu-west-3.storage.weekly-weather-reports.example.com', label: 'eu-west-3.storage.weekly-weather-reports.example.com in every chat' };
  assert.equal(m.shortGrantLabel(long), 'going online to eu-west-3.stora…rts.example.com');
  assert.equal(m.shortGrantLabel(host), 'going online to api.brightsky.dev', 'short enough: as written');
  const html = m.card(bashCard({ always_allow: long }));
  assert.match(text(html), /Always allow: Mia won’t ask again before going online to eu-west-3\.stora…rts\.example\.com\./);
  assert.match(html, /title="Mia won’t ask again before going online to eu-west-3\.storage\.weekly-weather-reports\.example\.com, in any chat or routine\."/);
});

test('the answer-until time says "tomorrow" on the next local day', () => {
  const now = new Date(2026, 11, 5, 19, 22).getTime();
  assert.equal(m.untilClock(new Date(2026, 11, 6, 19, 22), now, 'en-GB'), 'tomorrow, 19:22');
  assert.equal(m.untilClock(new Date(2026, 11, 5, 21, 0), now, 'en-GB'), '21:00');
  assert.equal(m.untilClock(new Date(2026, 11, 7, 9, 5), now, 'en-GB'), '7 Dec, 09:05');
  assert.equal(m.untilClock(null, now), null);
});

// 0.12.14: a production floor card's Always allow is a bot-wide row of kind prod_floor (target `<space_id>:<kind>`),
// named only by the server's label, listed and taken back with the other grants.
test('0.12.14: a prod_floor grant is listed by the server’s words and taken back by {kind, value}', async () => {
  const floorRow = { id: 'bot:prod_floor:spc_1:destructive', scope: 'bot', kind: 'prod_floor', target: 'spc_1:destructive', value: 'spc_1:destructive', label: 'deleting data in song-studio', tool_name: 'execute_shell', conversation: null, conversation_kind: 'bot', conversation_label: 'every chat and routine', created_at: '2026-12-14T20:00:00Z' };
  const rows = m.parseAlwaysAllowed([floorRow]);
  assert.equal(rows.length, 1, 'kept, not dropped as an unknown kind');
  assert.equal(rows[0].kind, 'prod_floor');
  assert.equal(rows[0].value, 'spc_1:destructive');
  assert.equal(m.grantName(rows[0]), 'Deleting data in song-studio', 'never the ids in the target');
  const t = text(m.list(rows));
  assert.match(t, /Deleting data in song-studio/);
  assert.doesNotMatch(t, /spc_1/);
  const sent = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (_u, init) => { sent.push(JSON.parse(init.body)); return new Response(JSON.stringify({ revoked: 1, always_allowed: [] }), { status: 200 }); };
  try {
    assert.deepEqual((await m.alwaysAllowedApi.revoke('k1', rows[0])).left, []);
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.deepEqual(sent, [{ kind: 'prod_floor', value: 'spc_1:destructive' }]);
  const g = m.grantOf({ id: 'a', tool_name: 'execute_shell', details: { grant: { kind: 'prod_floor', target: 'spc_1:destructive', label: 'deleting data' } } });
  assert.deepEqual(g, { kind: 'prod_floor', value: 'spc_1:destructive', label: 'deleting data' });
});

test('team-always-allow (Ada): Take back all says beforehand that it also ends the team grants that cover this bot', () => {
  const team = (team_name, value) => ({
    id: `team:t:prod_floor:${value}`, scope: 'team', team_id: 't', team_name, kind: 'prod_floor', target: value, value,
    label: 'pushing to main in Default', tool_name: 'mcp__github__merge_pull_request', conversation: null,
    conversation_kind: 'team', conversation_label: `every bot in ${team_name}`, created_at: '2026-12-05T11:00:00Z',
  });
  const bot = { scope: 'bot', kind: 'host', value: 'api.brightsky.dev', target: 'api.brightsky.dev', label: 'api.brightsky.dev in every chat', tool_name: 'Bash', conversation: null, conversation_kind: 'unknown', conversation_label: '', created_at: '2026-12-05T11:00:00Z' };
  assert.equal(m.takeBackAllTeamNote([bot]), null);
  assert.equal(m.takeBackAllTeamNote([bot, team('Song Studio', 'a')]), 'Also ends 1 grant that covers every bot in Song Studio.');
  assert.equal(m.takeBackAllTeamNote([team('Song Studio', 'a'), team('Song Studio', 'b')]), 'Also ends 2 grants that cover every bot in Song Studio.');
  assert.equal(
    m.takeBackAllTeamNote([team('Song Studio', 'a'), team('Mix', 'b'), team('Mix', 'c')]),
    'Also ends 1 grant that covers every bot in Song Studio and 2 that cover every bot in Mix.',
  );
  const rows = m.parseAlwaysAllowed([bot, team('Song Studio', 'a')]);
  const html = m.list(rows);
  assert.match(text(html), /Take back all also ends 1 grant that covers every bot in Song Studio\./);
  // renderToStaticMarkup writes a bare data-* prop as ="true" (Rigel, Dec 16)
  const btn = html.match(/<button[^>]*data-take-back-all="true"[^>]*>/)?.[0] ?? '';
  assert.ok(btn, 'the button is there');
  const line = html.match(/<p id="([^"]+)"[^>]*data-take-back-all-team="true"/);
  assert.ok(line, 'the line is there');
  assert.match(btn, new RegExp(`aria-describedby="${line[1]}"`), 'a screen reader hears it on the button');
  // Bot grants only: no line, nothing described
  const plain = m.list(m.parseAlwaysAllowed([bot, { ...bot, value: 'x.dev', target: 'x.dev', label: 'x.dev in every chat' }]));
  assert.doesNotMatch(plain, /data-take-back-all-team/);
  const plainBtn = plain.match(/<button[^>]*data-take-back-all="true"[^>]*>/)?.[0] ?? '';
  assert.ok(plainBtn, 'Take back all is still there with two bot grants');
  assert.doesNotMatch(plainBtn, /aria-describedby/);
  // Two teams read as a list in the done message too (Mira)
  assert.equal(m.andList(['Song Studio', 'Mix']), 'Song Studio and Mix');
  assert.equal(m.andList(['A', 'B', 'C']), 'A, B and C');
});

// ---- An app tool that runs other actions (app_actions.rs) names the action, never the tool -------------------------

const MULTI = 'mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL';
const readGrant = { kind: 'app_tool', target: `${MULTI}#GMAIL_FETCH_EMAILS`, label: 'using Gmail: fetch emails' };
const olderGrant = { kind: 'app_tool', target: MULTI, label: 'reading from your connected apps' };
const appCard = (extra) => ({
  id: 'ap2',
  tool_name: MULTI,
  details: { source: 'mcp', server: 'composio', tool: 'COMPOSIO_MULTI_EXECUTE_TOOL', kwant_name: 'Orders', arguments: { tools: [] }, ...extra },
});

test('a card for one app action says and offers that action', () => {
  const c = appCard({ grant: readGrant, app_actions: ['Gmail: fetch emails'] });
  assert.equal(m.approvalAction(c), 'use Gmail: fetch emails');
  const t = text(m.card(c, { botName: 'Orders' }));
  assert.match(t, /Always allow: Orders won’t ask again before using Gmail: fetch emails\./);
  assert.doesNotMatch(t.replace(/Details.*$/, ''), /multi execute/i);
  assert.equal(m.lateAnswerText({ grant_saved: readGrant }, 'Orders'), 'Orders won’t ask again before using Gmail: fetch emails, in any chat or routine. You can take it back in Orders’s settings.');
});

test('a card whose answer can’t be kept says why and has no Always allow', () => {
  for (const [why, says] of [['any_code', /can run any code, so it asks every time/], ['several_actions', /it covers one action at a time, and this does several\./], ['unclear', /isn’t clear exactly what this will do.*Check the details/], ['later_reason', /isn’t clear exactly what this will do.*Check the details/]]) {
    const html = m.card(appCard({ asks_every_time: why }), { botName: 'Orders' });
    assert.match(text(html), says, why);
    assert.doesNotMatch(html, /data-approval-always-bot|data-approval-always-line|>Always allow(?: any \w+| in this chat)?</, why);
    assert.match(html, /data-approval-allow=""/, 'Allow once stays');
  }
  // Where no card offers it (a payment, a waiting card), the sentence isn't needed
  assert.doesNotMatch(m.card(appCard({ asks_every_time: 'any_code', payment_reason: 'it pays' })), /data-approval-asks-every-time/);
  assert.equal(m.asksEveryTimeNote(appCard({})), null, 'an older server: as before');
});

test('a card with several app actions names them', () => {
  const says = (a) => m.approvalAction(appCard({ app_actions: a, asks_every_time: 'several_actions' }));
  assert.equal(says(['Gmail: fetch emails', 'Gmail: send email']), 'use Gmail: fetch emails and Gmail: send email');
  assert.equal(says(['A: a', 'B: b', 'C: c', 'D: d', 'E: e']), 'use 5 app actions: A: a, B: b, C: c, D: d and E: e', 'none is hidden');
  // The compact card has no details: the sentence is all there is
  const waiting = { ...appCard({ app_actions: ['A: a', 'B: b', 'C: c', 'D: d'], asks_every_time: 'several_actions' }), waiting: true, expires_at: '2026-12-30T08:00:00Z' };
  assert.match(text(m.card(waiting)), /wants to use 4 app actions: A: a, B: b, C: c and D: d/);
});

test('a card for any code, or for a call that can’t be read, says so instead of a raw tool name', () => {
  const says = (tool, why) => m.approvalAction(appCard({ tool, asks_every_time: why }));
  assert.equal(says('COMPOSIO_REMOTE_WORKBENCH', 'any_code'), 'run code through Composio');
  // Its words for a call that names something: appSteps.test.mjs
  assert.equal(says('COMPOSIO_MULTI_EXECUTE_TOOL', 'any_code'), 'run app actions through Composio, without naming them clearly');
  assert.equal(says('COMPOSIO_MULTI_EXECUTE_TOOL', 'unclear'), 'run app actions through Composio, without naming them clearly');
});

test('Settings list an app action by its name, and an older answer by what it still covers', () => {
  const at = '2026-12-05T11:00:00Z';
  const row = (g, scope, more = {}) => ({ id: `${scope}:${g.target}`, scope, ...g, tool_name: MULTI, conversation: null, conversation_kind: scope, conversation_label: 'x', created_at: at, ...more });
  const rows = m.parseAlwaysAllowed([
    row(readGrant, 'bot'),
    row(olderGrant, 'team', { team_name: 'shop' }),
    { tool_name: readGrant.target, scope: 'conversation', conversation: 'k1', conversation_kind: 'direct', conversation_label: 'your chat', label: readGrant.label, created_at: at },
  ]);
  assert.deepEqual(rows.map((r) => `${m.grantName(r)} ${m.grantWhere(r)}`), [
    'Using Gmail: fetch emails in every chat and routine',
    'Reading from your connected apps for every bot in shop',
    'Using Gmail: fetch emails in your chat',
  ]);
  assert.doesNotMatch(text(m.list(rows)), /multi execute/i);
});
