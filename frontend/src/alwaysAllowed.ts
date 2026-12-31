// A bot's "Always allow" answers (25e): which tool runs without a card in which conversation,
// kept across restarts, and taking one or all of them back. Lin's person-only routes:
// GET and DELETE /api/kwants/:id/always-allowed.
// Lighter approvals part 2 (juno-impl.md "## Grant API (sent to Pixel)", draft #1712): a newer server adds bot-wide
// rows (`scope: "bot"`, no conversation, no id) keyed by what they allow (`kind` + `value`), taken back by {kind, value}.
// team-always-allow: a newer server also lists `scope: "team"` rows, an Always allow pressed on a card in a team's chat
// for every bot in that team (`team_name`), taken back for the whole team by their `id`.
import { toolAction, toolLabel } from './toolLabel';

/** What a bot-wide "Always allow" is keyed to (risk_key.rs): a site, a program (with its subcommand), an app's tool,
 * or (0.12.14) one production floor kind in one space (`prod_floor`, target `<space_id>:<kind>`, named by its label).
 * `update` allows no tool: it is a standing yes to a bot's question (standingYes.ts), listed here to be taken back. */
export type GrantKind = 'host' | 'program' | 'app_tool' | 'prod_floor' | 'update';
export const GRANT_KINDS: readonly GrantKind[] = ['host', 'program', 'app_tool', 'prod_floor', 'update'];

/** A grant in words, in parts so a command can be set in mono. */
export interface GrantPart {
  text: string;
  mono?: boolean;
}

/** A long host or command cut in the middle: "eu-west-3.stora…rts.example.com". */
const middle = (t: string, max: number) => {
  if (t.length <= max) return t;
  const keep = Math.floor((max - 1) / 2);
  return `${t.slice(0, keep)}…${t.slice(t.length - keep)}`;
};

/** An app tool that runs other app actions (app_actions.rs), alone or with the one it was allowed for
 * (`…COMPOSIO_MULTI_EXECUTE_TOOL#GMAIL_FETCH_EMAILS`): its own name says nothing, the server's label says what is covered. */
export const RUNS_ACTIONS = /MULTI_EXECUTE|EXECUTE_TOOL/i;

/**
 * What a grant lets the bot do, in words that fit after "won’t ask again before": "going online to api.example.com",
 * "running `docker ps`", "creating an issue on GitHub". Built from kind and value, so the server's label ("… in every
 * chat") never doubles our "in any chat or routine"; a kind we can't name falls back to that label without its scope,
 * its backticks as mono. Null when there is nothing to say.
 */
export function grantParts(kind: string | null | undefined, value: string | null | undefined, label?: string | null, max = Infinity): GrantPart[] | null {
  const v = typeof value === 'string' ? value.trim() : '';
  if (v) {
    if (kind === 'host') return [{ text: 'going online to ' }, { text: middle(v, max) }];
    if (kind === 'program') return [{ text: 'running ' }, { text: middle(v, max), mono: true }];
    if (kind === 'app_tool' && !(RUNS_ACTIONS.test(v) && label?.trim())) return [{ text: toolLabel(v) }];
    // Named by the person's word for it ("updating Sky Harbor"), taken whole: the name can hold anything
    if (kind === 'update') return [{ text: label?.trim() || `updating ${v}` }];
  }
  // A production floor grant's target is ids ("spc_1:destructive"): only the server's label names it.
  const l = typeof label === 'string' ? label.trim().replace(/\s+in every chat$/, '') : '';
  if (!l) return null;
  return l.split('`').map((text, i) => (i % 2 ? { text, mono: true } : { text })).filter((p) => p.text);
}

/** The same words as plain text (a title, an aria-label, a toast). */
export const grantText = (parts: GrantPart[] | null): string => (parts ?? []).map((p) => p.text).join('');

export type ConversationKind = 'thread' | 'channel' | 'direct' | 'unknown';

export type GrantScope = 'bot' | 'team' | 'conversation';

export interface AlwaysAllowed {
  tool_name: string;
  /** Null on a bot-wide row. */
  conversation: string | null;
  conversation_kind: ConversationKind;
  conversation_label: string;
  created_at: string;
  /** "bot": every chat and routine of this bot; "team": every bot in `team_name`; "conversation" (also every row of an
   * older server): that conversation only. */
  scope: GrantScope;
  /** Team rows: the server's row id, which Take back sends, and the team's name. */
  id?: string;
  team_name?: string;
  /** Bot and team rows: what the grant is keyed to; Take back sends both for a bot row. */
  kind?: GrantKind;
  value?: string;
  /** The server's own words, used when the kind or the tool's name can't say it ("deleting data in song-studio",
   * "using Gmail: fetch emails"). A per-chat row has them only for an app tool that runs other actions. */
  label?: string | null;
  /** `update` rows: when it ends by itself. The only kind that does. */
  until?: string;
}

const KINDS: ConversationKind[] = ['thread', 'channel', 'direct', 'unknown'];

/** The server's rows, skipping anything it can't name; null when it isn't a list. */
export function parseAlwaysAllowed(body: unknown): AlwaysAllowed[] | null {
  if (!Array.isArray(body)) return null;
  const out: AlwaysAllowed[] = [];
  for (const r of body) {
    if (!r || typeof r !== 'object') continue;
    const x = r as Record<string, unknown>;
    const scope: GrantScope = x.scope === 'bot' ? 'bot' : x.scope === 'team' ? 'team' : 'conversation';
    if (typeof x.tool_name !== 'string' || (scope === 'conversation' && typeof x.conversation !== 'string')) continue;
    // A bot row is taken back by {kind, value}: one without them can't be, so it isn't shown.
    const grantKind = GRANT_KINDS.includes(x.kind as GrantKind) ? (x.kind as GrantKind) : undefined;
    // #1712 rows say `target` (contract.md item 6); `value` is the earlier name.
    const value = typeof x.target === 'string' && x.target.trim() ? x.target.trim() : typeof x.value === 'string' ? x.value.trim() : '';
    if (scope === 'bot' && (!grantKind || !value)) continue;
    // A team row is taken back by its id and named by its team: one without them can't be, so it isn't shown.
    const id = typeof x.id === 'string' ? x.id.trim() : '';
    const teamName = typeof x.team_name === 'string' ? x.team_name.trim() : '';
    if (scope === 'team' && (!grantKind || !value || !id || !teamName)) continue;
    const keyed = scope === 'bot' || scope === 'team';
    const kind = KINDS.includes(x.conversation_kind as ConversationKind) ? (x.conversation_kind as ConversationKind) : 'unknown';
    out.push({
      tool_name: x.tool_name,
      conversation: typeof x.conversation === 'string' ? x.conversation : null,
      conversation_kind: kind,
      conversation_label: typeof x.conversation_label === 'string' ? x.conversation_label : '',
      created_at: typeof x.created_at === 'string' ? x.created_at : '',
      scope,
      ...(keyed ? { kind: grantKind, value } : {}),
      ...(scope === 'team' ? { id, team_name: teamName } : {}),
      ...(grantKind === 'update' && typeof x.until === 'string' && !Number.isNaN(Date.parse(x.until)) ? { until: x.until } : {}),
      ...(typeof x.label === 'string' && x.label.trim() ? { label: x.label.trim() } : {}),
    });
  }
  return out;
}

const cap = (t: string) => (t ? t.charAt(0).toUpperCase() + t.slice(1) : t);

/** Built-in file tools, written the way the card says them. */
const BUILTIN: Record<string, string> = {
  write: 'write a file',
  edit: 'change a file',
  multiedit: 'change a file',
  notebookedit: 'change a notebook',
};

/** The tool as the card names it: "Open a pull request on GitHub", "Run a command". */
export const grantTool = (name: string): string => cap(BUILTIN[name.toLowerCase()] ?? toolAction(name));

/** A row by what it allows, in parts ("going online to api.brightsky.dev"); null for a per-chat row the app names by its tool. */
export const grantRowParts = (g: Pick<AlwaysAllowed, 'scope' | 'kind' | 'value' | 'label'>): GrantPart[] | null =>
  g.scope === 'bot' || g.scope === 'team' ? grantParts(g.kind, g.value, g.label) : g.label ? [{ text: g.label }] : null;

/** A row by what it allows: "Going online to api.brightsky.dev"; a per-chat row by its tool, as the card names it. */
export const grantName = (g: Pick<AlwaysAllowed, 'tool_name' | 'scope' | 'kind' | 'value' | 'label'>): string => {
  const words = grantText(grantRowParts(g));
  return words ? cap(words) : grantTool(g.tool_name);
};

/** Where it applies: "in every chat and routine", "for every bot in song-studio", "in Weekly report", "in #general", "in your chat".
 * A standing yes to updates starts with its address: "only skyharbor.example, for every bot in Game Studio". */
export function grantWhere(g: Pick<AlwaysAllowed, 'conversation_kind' | 'conversation_label'> & { scope?: GrantScope; team_name?: string; kind?: GrantKind; value?: string }): string {
  if (g.kind === 'update' && g.value) return `only ${g.value}, ${grantWhere({ ...g, kind: undefined })}`;
  if (g.scope === 'bot') return 'in every chat and routine';
  if (g.scope === 'team') return `for every bot in ${g.team_name?.trim() || 'its team'}`;
  switch (g.conversation_kind) {
    case 'direct':
      return 'in your chat';
    case 'channel':
      return `in ${g.conversation_label.startsWith('#') ? g.conversation_label : `#${g.conversation_label}`}`;
    case 'thread':
      return g.conversation_label.trim() ? `in ${g.conversation_label.trim()}` : 'in a thread';
    default:
      return 'in a conversation that’s gone';
  }
}

/** Team grants in a bot's list, one entry per team in list order: what Take back all ends beyond this bot. */
export function teamGrantCounts(rows: Pick<AlwaysAllowed, 'scope' | 'team_name'>[]): { team: string; n: number }[] {
  const out: { team: string; n: number }[] = [];
  for (const r of rows) {
    if (r.scope !== 'team') continue;
    const team = r.team_name?.trim() || 'its team';
    const hit = out.find((x) => x.team === team);
    if (hit) hit.n += 1;
    else out.push({ team, n: 1 });
  }
  return out;
}

export const andList = (xs: string[]): string => (xs.length <= 1 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);

/**
 * team-always-allow (Ada, Dec 16): Take back all also ends the team grants that cover this bot, so its teammates ask
 * again too. Said beside the button before the press: "Also ends 1 grant that covers every bot in Song Studio." Null
 * when the list has no team grant.
 */
export function takeBackAllTeamNote(rows: Pick<AlwaysAllowed, 'scope' | 'team_name'>[]): string | null {
  const teams = teamGrantCounts(rows);
  if (!teams.length) return null;
  const parts = teams.map(({ team, n }, i) =>
    i === 0
      ? `${n} grant${n === 1 ? ' that covers' : 's that cover'} every bot in ${team}`
      : `${n} that cover${n === 1 ? 's' : ''} every bot in ${team}`,
  );
  return `Also ends ${andList(parts)}.`;
}

const url = (kwantId: string) => `/api/kwants/${encodeURIComponent(kwantId)}/always-allowed`;

async function errorText(res: Response, fallback: string): Promise<string> {
  try {
    const b = (await res.json()) as { error?: unknown };
    if (typeof b?.error === 'string' && b.error) return cap(b.error.endsWith('.') ? b.error : `${b.error}.`);
  } catch {
    /* not JSON */
  }
  return fallback;
}

/** The grant to take back, as its row names it. */
type OneGrant = Pick<AlwaysAllowed, 'conversation' | 'tool_name'> & Partial<Pick<AlwaysAllowed, 'scope' | 'kind' | 'value' | 'id'>>;

/** What is left after a take back, and whether another answer still covers something the one taken back did (an older
 * server doesn't say). */
async function takeBackRows(kwantId: string, which: Record<string, unknown>): Promise<{ left: AlwaysAllowed[]; stillAllowed: boolean }> {
  let res: Response;
  try {
    res = await fetch(url(kwantId), { method: 'DELETE', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(which) });
  } catch {
    throw new Error('Couldn’t reach the server, so nothing was taken back. Try again.');
  }
  if (!res.ok) throw new Error(await errorText(res, 'Couldn’t take that back. Try again.'));
  const body = (await res.json().catch(() => null)) as { always_allowed?: unknown; still_allowed?: unknown } | null;
  return { left: parseAlwaysAllowed(body?.always_allowed) ?? [], stillAllowed: body?.still_allowed === true };
}

export const alwaysAllowedApi = {
  /** null when this server has no list (an older kwnt): show nothing. Throws when it can't be read. */
  list: async (kwantId: string): Promise<AlwaysAllowed[] | null> => {
    let res: Response;
    try {
      res = await fetch(url(kwantId), { cache: 'no-store' });
    } catch {
      throw new Error('Couldn’t reach the server. Check your connection and try again.');
    }
    if (res.status === 404 || res.status === 405) return null;
    if (!res.ok) throw new Error(await errorText(res, 'Couldn’t load what this bot does without asking.'));
    const rows = parseAlwaysAllowed(await res.json().catch(() => null));
    if (!rows) throw new Error('The server sent an answer the app can’t read. Reload and try again.');
    return rows;
  },
  /** Takes back one grant (a team row by its id, for every bot in the team; a bot row by {kind, value}; a per-chat one by
   * conversation and tool), or all of them without one; resolves to what is left, and whether another answer still covers
   * something the one taken back did (an older server doesn't say). */
  revoke: (kwantId: string, one?: OneGrant): Promise<{ left: AlwaysAllowed[]; stillAllowed: boolean }> =>
    takeBackRows(
      kwantId,
      !one
        ? {}
        : one.scope === 'team' && one.id
          ? { id: one.id }
          : one.scope === 'bot' && one.kind && one.value
            ? { kind: one.kind, value: one.value }
            : { conversation: one.conversation, tool_name: one.tool_name },
    ),
  /** Takes back the row with this id, a team's or the bot's own: what a standing yes in the chat knows of it. */
  takeBack: async (kwantId: string, id: string): Promise<AlwaysAllowed[]> => (await takeBackRows(kwantId, { id })).left,
};
