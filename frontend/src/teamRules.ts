// a-rule-in-a-team-chat-holds-for-the-team: a lasting rule the person said once in a team's chat and every bot of the
// team follows. The server checks and keeps it (src/server/team_rules.rs); here are its line in the chat with Undo and
// the list in the Memory tab. An older server sends and lists none.
import { parseMetaObject } from './questions';
import { day } from './standingYes';

/** What became of a rule: it holds, Undo on its line, or Remove in the Memory tab. */
export type RuleState = 'saved' | 'undone' | 'removed';

/** `meta` of a rule's line in the chat. */
export interface TeamRuleMeta {
  kind: 'team_rule';
  rule_id: string;
  team_id: string;
  team: string;
  rule: string;
  /** The bot that saved it. */
  kwant_id: string;
  state: RuleState;
  ended_at: string | null;
}

export interface TeamRule {
  id: string;
  rule: string;
  /** The person's own words it rests on. */
  said: string;
  said_at: string;
}

/** One team's rules, the newest first. */
export interface TeamRules {
  team_id: string;
  team: string;
  rules: TeamRule[];
}

const words = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');

/** Null when it can't be named or undone: the message then shows as kwant's plain line. */
export function parseTeamRule(raw: unknown): TeamRuleMeta | null {
  const m = parseMetaObject(raw);
  if (m?.kind !== 'team_rule') return null;
  const state = m.state === 'undone' || m.state === 'removed' ? m.state : 'saved';
  const meta: TeamRuleMeta = {
    kind: 'team_rule', rule_id: words(m.rule_id), team_id: words(m.team_id), team: words(m.team), rule: words(m.rule), kwant_id: words(m.kwant_id), state,
    ended_at: words(m.ended_at) || null,
  };
  return meta.rule_id && meta.rule ? meta : null;
}

/** "on Dec 31", with the year once it isn't clear. */
export function onDay(at: string, now: number): string {
  const t = Date.parse(at);
  return Number.isNaN(t) ? '' : `on ${day(t, Math.abs(now - t) >= 300 * 86_400_000)}`;
}

/** The rule as a whole sentence, for words that follow it. */
export const sentence = (rule: string): string => (/[.!?…。！？]$/.test(rule) ? rule : `${rule}.`);

/** The bot whose Memory tab shows a rule: the one that saved it, or the lead once that one is gone or left the team. */
export function botForRule(meta: Pick<TeamRuleMeta, 'kwant_id' | 'team_id'>, teams: { id: string; lead_kwant_id: string; member_kwants: string[] }[]): string {
  const team = teams.find((t) => t.id === meta.team_id);
  const there = !team || team.lead_kwant_id === meta.kwant_id || team.member_kwants.includes(meta.kwant_id);
  return there ? meta.kwant_id : team.lead_kwant_id;
}

async function read<T>(res: Response): Promise<T> {
  if (!res.ok) throw Object.assign(new Error(`HTTP ${res.status}`), { status: res.status });
  return (await res.json()) as T;
}

export const teamRulesApi = {
  /** The rules of every team the bot is in that has any. */
  list: async (kwantId: string): Promise<TeamRules[]> => {
    const res = await fetch(`/api/kwants/${encodeURIComponent(kwantId)}/team-rules`);
    // An older server doesn't know them
    if (res.status === 404) return [];
    const teams = await read<unknown>(res);
    return Array.isArray(teams) ? (teams as TeamRules[]).filter((t) => t && Array.isArray(t.rules) && t.rules.length > 0) : [];
  },
  /** Undo on the line in the chat, or Remove in the list. What the rule is now, also when it had ended already. */
  end: async (id: string, how: 'undo' | 'remove', leaving = false): Promise<{ state: RuleState; ended_at: string | null }> =>
    read(await fetch(`/api/team-rules/${encodeURIComponent(id)}${how === 'undo' ? '?how=undo' : ''}`, { method: 'DELETE', ...(leaving ? { keepalive: true } : {}) })),
};
