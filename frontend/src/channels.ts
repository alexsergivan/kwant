// Channels people make themselves: the name rules, what "New channel" sends, and when Laya picks
// who answers. No imports, so the node tests can load it on its own.

const unique = (ids: string[]) => ids.filter((id, i) => ids.indexOf(id) === i);

type ChannelLike = { name: string; lead_kwant_id?: string | null; member_kwants?: string[] | string | null; routing_mode?: string | null };

/** What a typed name becomes: no leading #, lower case, spaces and other characters as dashes. */
export function channelSlug(typed: string): string {
  return typed
    .trim()
    .replace(/^#+/, '')
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/-{2,}/g, '-')
    .replace(/^-|-$/g, '');
}

/** The longest channel name: MAX_NAME_CHARS in names.ts (and the server's); repeated here to keep this file import-free. */
export const MAX_CHANNEL_NAME = 40;

/**
 * Why the saved name differs from what was typed, for "Saved as #slug (…)": symbols and emoji go, spaces become
 * dashes, letters go lower case. Null when nothing changed.
 */
export function slugWhy(typed: string): string | null {
  const t = typed.trim().replace(/^#+/, '');
  if (!t || channelSlug(t) === t) return null;
  if (/[^A-Za-z0-9_\s-]/.test(t)) return 'emoji and symbols are left out';
  if (/\s/.test(t)) return 'spaces become dashes';
  return t !== t.toLowerCase() ? 'channel names are lower case' : null;
}

/** Why `slug` can't be a new channel here, or null when it can. */
export function channelNameError(slug: string, existing: { name: string }[]): string | null {
  if (!slug) return 'Give the channel a name.';
  if (slug.length > MAX_CHANNEL_NAME) return `Use ${MAX_CHANNEL_NAME} characters or fewer.`;
  if (slug.startsWith('team-')) return 'Names starting with "team-" are kept for team chats.';
  if (existing.some((c) => c.name.toLowerCase() === slug)) return `#${slug} already exists in this space.`;
  return null;
}

export interface NewChannelBody {
  name: string;
  description?: string;
  lead_kwant_id: string;
  member_kwants: string[];
  routing_mode: 'auto';
}

/** The `POST /api/channels` body: the first bot picked leads, and the lead is always a member. */
export function newChannelBody(name: string, description: string, members: string[]): NewChannelBody {
  const ids = unique(members);
  const body: NewChannelBody = { name, lead_kwant_id: ids[0] ?? '', member_kwants: ids, routing_mode: 'auto' };
  const d = description.trim();
  if (d) body.description = d;
  return body;
}

/** A channel's member list: the server sends it as a JSON string, older code as an array. */
function memberList(raw: ChannelLike['member_kwants']): string[] {
  if (Array.isArray(raw)) return raw;
  if (typeof raw !== 'string') return [];
  try {
    const v = JSON.parse(raw);
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

/** The channel's bots: its members, plus its lead where an older row leaves it out. */
export function channelBotIds(c: ChannelLike): string[] {
  const ids = memberList(c.member_kwants);
  return unique(c.lead_kwant_id ? [c.lead_kwant_id, ...ids] : ids);
}

/** Whether Laya picks who answers in `c`: #general once the space has 2+ bots, any other channel
 * on auto routing with 2+ bots of its own. */
export function layaRoutes(c: ChannelLike, botsInSpace: number): boolean {
  if ((c.routing_mode ?? 'auto') !== 'auto') return false;
  if (c.name === 'general') return botsInSpace >= 2;
  return channelBotIds(c).length >= 2;
}

/** The line under the bot picker, for `picked` bots. */
export function routingHint(picked: number): string {
  if (picked === 0) return 'Pick at least one bot.';
  if (picked === 1) return 'With one bot, it answers every message. Add another and kwant picks who answers.';
  return 'kwant picks which of these bots answers each message.';
}

// ---------- sidebar-and-channels-tidy (#1805, Mira D2): the New channel picker and the channel home ----------

type PickBot = { id: string; name: string; title?: string | null };
type PickTeam = { id: string; name: string; lead_kwant_id?: string | null; member_kwants?: string[] | string | null };

/** Who the picker starts with: only the space's lead (#general's lead), else the first bot. Never everyone (#1805). */
export function pickerDefault(bots: PickBot[], spaceLeadId?: string | null): string[] {
  if (spaceLeadId && bots.some((b) => b.id === spaceLeadId)) return [spaceLeadId];
  return bots.length > 0 ? [bots[0].id] : [];
}

/** A team's bots for its "Add a team" chip: lead first, then members, each once. */
export function teamBotIds(team: PickTeam): string[] {
  return channelBotIds({ name: team.name, lead_kwant_id: team.lead_kwant_id, member_kwants: team.member_kwants });
}

/** The bots a search keeps: name, title or a team's name contains what was typed (any case). Blank keeps all. */
export function searchBots<B extends PickBot>(bots: B[], teams: PickTeam[], typed: string): B[] {
  const q = typed.trim().replace(/^@/, '').toLowerCase();
  if (!q) return bots;
  const teamHit = new Set(teams.filter((t) => t.name.toLowerCase().includes(q)).flatMap(teamBotIds));
  return bots.filter((b) => b.name.toLowerCase().includes(q) || (b.title ?? '').toLowerCase().includes(q) || teamHit.has(b.id));
}

/** The edit picker's row order, fixed when it opens: the channel's bots first (its lead, then the rest
 * in sidebar order), then everyone else in sidebar order. Never re-sorted while toggling. */
export function pickerOrder<B extends { id: string }>(bots: B[], channelIds: string[], leadId?: string | null): string[] {
  const at = (id: string) => bots.findIndex((b) => b.id === id);
  const inChannel = bots.filter((b) => channelIds.includes(b.id)).map((b) => b.id).sort((a, b) => (a === leadId ? -1 : b === leadId ? 1 : at(a) - at(b)));
  return [...inChannel, ...bots.map((b) => b.id).filter((id) => !inChannel.includes(id))];
}

/** A team chip: pressed only when every bot of the team is picked; its count reads "2 of 3" while partly picked. */
export function teamChip(team: PickTeam, picked: string[], botIds: string[]): { pressed: boolean; count: string } {
  const ids = teamBotIds(team).filter((id) => botIds.includes(id));
  const on = ids.filter((id) => picked.includes(id)).length;
  const pressed = ids.length > 0 && on === ids.length;
  return { pressed, count: on > 0 && !pressed ? `${on} of ${ids.length}` : String(ids.length) };
}

/** Pressing a team chip: a pressed chip takes the whole team out, any other adds the whole team. Order is kept. */
export function toggleTeam(picked: string[], team: PickTeam, botIds: string[]): string[] {
  const ids = teamBotIds(team).filter((id) => botIds.includes(id));
  if (ids.length > 0 && ids.every((id) => picked.includes(id))) return picked.filter((id) => !ids.includes(id));
  return unique([...picked, ...ids]);
}

/** "4 of 7 picked". */
export const pickedLine = (picked: number, total: number) => `${picked} of ${total} picked`;

/** The channel header's subtitle: always "Channel · N bots"; what it's for lives in the home (D2). */
export const channelSubtitle = (bots: number) => `Channel · ${bots} ${bots === 1 ? 'bot' : 'bots'}`;

/** The channel home's two starters, built from its members (D2). Picking one fills the composer, never sends.
 * With one bot the second one asks "you", not "each of you" (the rule suggestedPrompts.ts uses). */
export function channelStarters(leadHandle?: string | null, bots = 2): string[] {
  // The caller passes the lead's @handle (mentionHandle), so this file keeps no imports
  const lead = (leadHandle ?? '').trim();
  return [lead ? `@${lead} what should we tackle first?` : 'What should we tackle first?', bots > 1 ? 'What can each of you help me with?' : 'What can you help me with?'];
}

/** The channel home's last line: kwant picks only when there is more than one bot to pick from. */
export function channelHomeHint(bots: number, onlyBot?: string | null): string {
  if (bots >= 2) return 'kwant picks who answers. Type @ and a name to ask one bot.';
  return `${onlyBot?.trim() || 'Its bot'} answers every message here. Add a bot and kwant picks who answers.`;
}

// ---------- archived-channel-quiet: a deleted team's chat is read-only and out of the way ----------

type Archivable = { archived_at?: string | null };

/** Whether `c` is archived. An older server sends no `archived_at`, so there nothing is. */
export const isArchivedChannel = (c: Archivable | null | undefined): boolean => !!c?.archived_at;

/** The channels a list or a picker offers: never an archived one. */
export const liveChannels = <C extends Archivable>(channels: C[]): C[] => channels.filter((c) => !isArchivedChannel(c));

/** A picker's channels, plus the archived one already saved there, so opening a form never changes where it posts. */
export const pickableChannels = <C extends Archivable & { id: string }>(channels: C[], savedId?: string | null): C[] =>
  channels.filter((c) => !isArchivedChannel(c) || c.id === savedId);

/**
 * D1: whether a question closed at `closedAt` was closed by the archive of `channel`, not skipped by the person.
 * The archive cancels the channel's open questions as it happens, so the close lands at (or just after) `archived_at`.
 */
export const closedByArchive = (channel: Archivable | null | undefined, status: string, closedAt: string | null | undefined): boolean => {
  if (status !== 'cancelled' || !closedAt || !channel?.archived_at) return false;
  const closed = Date.parse(closedAt);
  const archived = Date.parse(channel.archived_at);
  return Number.isFinite(closed) && Number.isFinite(archived) && closed >= archived - 2000;
};

/** D2: a send the server refused because the channel was archived meanwhile (another tab or device deleted its team). */
export const sendFoundChannelArchived = (err: unknown): boolean => {
  const e = err && typeof err === 'object' ? (err as { status?: unknown; code?: unknown }) : null;
  return e?.status === 409 && e?.code === 'channel_archived';
};

/** The archived channel's header subtitle. */
export const archivedSubtitle = (bots: number) => `Archived · ${bots} ${bots === 1 ? 'bot' : 'bots'}`;

const routinesWord = (n: number) => `${n} ${n === 1 ? 'routine' : 'routines'}`;

export const ARCHIVED_LINE = 'This channel is archived. Nothing new is posted here.';

/** What Restore also does, said before it's pressed; null when the archive paused nothing. */
export const restoreNote = (paused: number | null | undefined): string | null =>
  paused && paused > 0 ? `Restore turns ${routinesWord(paused)} back on.` : null;

/** Whether the server archives a deleted team's chat (it sends `archived_at` on channels, null included). */
export const archivesChats = (channels: Archivable[]): boolean => channels.some((c) => c.archived_at !== undefined);

/**
 * What Delete Team does, said before the second click. `routines`: the enabled ones that post in the team's chat;
 * null while they load or when they can't be read, which says "any" instead of a number.
 */
export function deleteTeamLine(routines: number | null): string {
  if (routines === null) return 'The chat moves to Archived, and any routines that post there are paused. The bots stay.';
  if (routines === 0) return 'The chat moves to Archived. The bots stay.';
  return `The chat moves to Archived and ${routinesWord(routines)} that ${routines === 1 ? 'posts there is' : 'post there are'} paused. The bots stay.`;
}
