// sign-in-ends-soon: a Claude sign-in stops working on a day the server knows (`sign_in_ends`). One rule with no
// side effects, `signInEnds`, says what the account's row in Settings shows and whether Needs you asks for a new
// sign-in, so the two can't disagree. Days are whole calendar days in this device's own time zone. An account
// without a date, or with one that can't be read, says nothing: nothing here guesses.

import { listNames } from './appsAccounts';
import { dateText, timeText } from './clock';
import { parsePick, type EngineInfo } from './engines';
import { accountGroups, failoverOrder } from './failover';
import { cardOf, type Profile } from './profiles';

/** The row in Settings says it from here. */
const ROW_DAYS = 7;
/** The row turns amber and Needs you asks from here. */
const ASK_DAYS = 3;
/** Still signed in this long after its date: the date is clearly wrong, so it counts as none. */
const WRONG_AFTER_DAYS = 7;

export interface SignInEnd {
  at: Date;
  /** False for a plain date: it ends some time that day. */
  timed: boolean;
}

/** The server's date: a UTC time, or a plain `YYYY-MM-DD`, which is a day here and never midnight in London. */
export function parseSignInEnd(text: unknown): SignInEnd | null {
  if (typeof text !== 'string') return null;
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (day) {
    const [y, m, d] = [Number(day[1]), Number(day[2]) - 1, Number(day[3])];
    const at = new Date(y, m, d);
    return at.getFullYear() === y && at.getMonth() === m && at.getDate() === d ? { at, timed: false } : null;
  }
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:\d{2})$/.test(text)) return null;
  const at = new Date(text);
  return Number.isNaN(at.getTime()) ? null : { at, timed: true };
}

/** Midnights between two days as the calendar counts them: a day the clocks change is still one day. */
const daysBetween = (from: Date, to: Date) =>
  Math.round((Date.UTC(to.getFullYear(), to.getMonth(), to.getDate()) - Date.UTC(from.getFullYear(), from.getMonth(), from.getDate())) / 86_400_000);

type EndBot = { profile_id?: string | null; profile_failover?: boolean; preferred_model?: string | null };

/** What "Not now" put away, by account: for that end date only, before it or once it passed. */
export type PutAway = Readonly<Record<string, { end: string; stage: 'before' | 'passed' }>>;

export interface SignInHint {
  text: string;
  /** Amber with the main button; calm grey before that. */
  urgent: boolean;
}

export interface SignInEndsItem {
  /** The account "Sign in again" opens: the first one named. */
  accountId: string;
  status: string;
  text: string;
  sub: string;
  /** What "Not now" remembers, and the line it leaves; null on the last two days, when it can't be put away. */
  notNow: { put: PutAway; line: string } | null;
}

export interface SignInEnds {
  hints: Readonly<Record<string, SignInHint>>;
  item: SignInEndsItem | null;
}

/** For the cards in "Sign-ins and settings": which offer "Sign in again" as their main button, and what follows a new sign-in. */
export interface SignInAgain {
  hints: Readonly<Record<string, SignInHint>>;
  onDone: (profileId: string) => void;
}

export const NO_SIGN_IN_ENDS: SignInEnds = { hints: {}, item: null };

interface Ending {
  p: Profile;
  end: SignInEnd;
  days: number;
  passed: boolean;
}

/** "Mon, Dec 28" and "2:00 AM" that never split over two lines. */
const dayWords = (at: Date) => (dateText(at, { weekday: true }) ?? '').replace(/ /g, '\u00a0');
const timeWords = (at: Date) => (timeText(at) ?? '').replace(/ /g, '\u00a0');

/** "ends by Mon, Dec 28", "ends by 2:00 AM tomorrow", "ends today", "was due to end on Thu, Dec 24". */
function endWords({ end, days, passed }: Ending): string {
  if (passed) return days === 0 ? `was due to end by ${timeWords(end.at)} today` : `was due to end on ${dayWords(end.at)}`;
  if (days > 1) return `ends by ${dayWords(end.at)}`;
  const day = days === 1 ? 'tomorrow' : 'today';
  return end.timed ? `ends by ${timeWords(end.at)} ${day}` : `ends ${day}`;
}

const hintOf = (e: Ending): SignInHint => ({
  text: `This sign-in ${endWords(e)}. ${e.passed ? 'It still works, but it can stop at any time.' : 'After that, bots can’t use it.'}`,
  urgent: e.passed || e.days <= ASK_DAYS,
});

function itemOf(group: Ending[]): SignInEndsItem {
  const [first] = group;
  const n = group.length;
  const { passed, days } = first;
  const names = listNames(group.map(({ p }) => (p.kind === 'system' ? 'this computer' : `“${p.name}”`)));
  let text: string;
  if (n === 1) {
    text = `${first.p.kind === 'system' ? 'The Claude sign-in on this computer' : `The sign-in for the Claude account “${first.p.name}”`} ${endWords(first)}.`;
  } else if (passed) {
    text = `${n} Claude sign-ins are past their end date: ${names}.`;
  } else if (days > 1) {
    text = `${n} Claude sign-ins end by ${dayWords(first.end.at)}: ${names}.`;
  } else {
    const by = group.every((e) => e.end.timed) ? `, the first by ${timeWords(first.end.at)}` : '';
    text = `${n} Claude sign-ins end ${days === 1 ? 'tomorrow' : 'today'}${by}: ${names}.`;
  }
  const one = n === 1;
  const put = (stage: 'before' | 'passed'): PutAway => Object.fromEntries(group.map(({ p }) => [p.id, { end: p.sign_in_ends!, stage }]));
  const dayBefore = new Date(first.end.at.getFullYear(), first.end.at.getMonth(), first.end.at.getDate() - 1);
  return {
    accountId: first.p.id,
    status: passed ? 'Can stop any time' : days > 1 ? 'Ends soon' : days === 1 ? 'Ends tomorrow' : 'Ends today',
    text,
    sub: passed
      ? `${one ? 'It still works, but it' : 'They still work, but they'} can stop at any time.`
      : `After that, bots that use ${one ? 'it' : 'them'} stop until you sign in again.`,
    notNow: passed ? { put: put('passed'), line: 'Put away.' } : days > 1 ? { put: put('before'), line: `Put away until ${dayWords(dayBefore)}.` } : null,
  };
}

/**
 * The hint for each account's row, and the one Needs you item or none.
 *
 * The item is only there when a bot would stop: no other account the space uses lasts longer, or a bot is set to
 * stay on the ending one. Accounts past their date come first, together; then the soonest day, with every account
 * that ends that day.
 */
export function signInEnds(a: { accounts: readonly Profile[]; engines: readonly EngineInfo[] | null; bots: readonly EndBot[]; now: number; putAway?: PutAway }): SignInEnds {
  // Without the AIs' own state an account that's off or signed out can't be told from one in use.
  if (!a.engines) return NO_SIGN_IN_ENDS;
  const engines = a.engines;
  const now = new Date(a.now);
  const order = failoverOrder([...a.accounts]);
  const used = accountGroups(order, (p) => engines.find((e) => e.id === cardOf(p)), a.now).used;

  const endings = new Map<string, Ending>();
  for (const p of used) {
    if (p.engine !== 'claude' || (p.kind !== 'system' && p.kind !== 'cli_home') || p.signed_in === false) continue;
    const end = parseSignInEnd(p.sign_in_ends);
    if (!end) continue;
    const days = daysBetween(now, end.at);
    if (days < -WRONG_AFTER_DAYS) continue;
    endings.set(p.id, { p, end, days, passed: days < 0 || (end.timed && end.at.getTime() <= a.now) });
  }
  const hints: Record<string, SignInHint> = {};
  for (const [id, e] of endings) if (e.passed || e.days <= ROW_DAYS) hints[id] = hintOf(e);

  // A bot on Ollama runs without an account, so no sign-in stops it.
  const bots = a.bots.map((b) => ({ ...b, family: parsePick(b.preferred_model).family })).filter((b) => b.family !== 'ollama');
  /** The one account a bot that doesn't switch runs on: its own, else the first of its AI's (`global_order` on the server). */
  const staysOn = (b: (typeof bots)[number]) => {
    const mine = order.filter((p) => p.enabled && (b.family === 'auto' || b.family === null || p.engine === b.family));
    return (mine.find((p) => p.id === b.profile_id) ?? mine[0])?.id;
  };
  const stuck = new Set(bots.filter((b) => b.profile_failover === false).map(staysOn));
  const mayMove = bots.some((b) => b.profile_failover !== false);
  const outlasts = (other: Profile, e: Ending) => {
    const o = endings.get(other.id);
    return other.id !== e.p.id && (!o || (!o.passed && (e.passed || o.days > e.days)));
  };
  const asks = [...endings.values()].filter(
    (e) =>
      (e.passed || e.days <= ASK_DAYS) &&
      (stuck.has(e.p.id) || (mayMove && !used.some((other) => outlasts(other, e)))) &&
      !isPutAway(e, a.putAway),
  );
  const passed = asks.filter((e) => e.passed);
  const day = Math.min(...asks.map((e) => e.days));
  const group = passed.length ? passed : asks.filter((e) => e.days === day);
  if (!group.length) return { hints, item: null };
  // The first to end is named first; one without a time after those with one. A tie keeps the list's own order.
  const at = (e: Ending) => (e.end.timed ? e.end.at.getTime() : e.end.at.getTime() + 86_400_000);
  group.sort((x, y) => at(x) - at(y));
  return { hints, item: itemOf(group) };
}

function isPutAway({ p, days, passed }: Ending, putAway: PutAway = {}): boolean {
  const put = Object.prototype.hasOwnProperty.call(putAway, p.id) ? putAway[p.id] : undefined;
  if (!put || put.end !== p.sign_in_ends) return false;
  return put.stage === 'passed' ? passed : !passed && days > 1;
}

// ---- When to look again ----

/** The next moment the answer can change by itself: midnight here, or a sign-in's own time if that is sooner. */
export function nextSignInChange(accounts: readonly Profile[], now: number): number {
  const d = new Date(now);
  let next = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1).getTime();
  for (const p of accounts) {
    const end = parseSignInEnd(p.sign_in_ends);
    if (end?.timed && end.at.getTime() > now) next = Math.min(next, end.at.getTime());
  }
  return next;
}

// ---- "Not now", kept on this device ----

const PUT_AWAY_KEY = 'kwnt.sign-in-ends.put-away';

/** What this device put away; anything unreadable counts as nothing. */
export function readPutAway(): PutAway {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(PUT_AWAY_KEY) ?? '{}');
    if (!saved || typeof saved !== 'object' || Array.isArray(saved)) return {};
    return Object.fromEntries(
      Object.entries(saved).filter(([, v]) => !!v && typeof v === 'object' && typeof v.end === 'string' && (v.stage === 'before' || v.stage === 'passed')),
    ) as PutAway;
  } catch {
    return {};
  }
}

/** One entry an account, so a new end date replaces the old. When it can't be saved, it holds until the page is reloaded. */
export function savePutAway(putAway: PutAway): void {
  try {
    localStorage.setItem(PUT_AWAY_KEY, JSON.stringify(putAway));
  } catch {
    /* private mode, or storage is full */
  }
}
