// kwant Life G1k (onboarding spec §2, §3, §6, §8.3; design.md "Step 6 states" and "What I know about you (10)"):
// step 6's first read and the About you tab. Pure and tested: the shape the first read answers, the words each state
// says, the source chips and the line that names what stays at Composio. Nothing here counts or ranks anything new:
// every number shown is one the server sent or the length of the list it is shown beside.
import type { PrepCard } from './prepTypes';
import type { AboutFact, Person, Tile } from './onboarding';

export type ReadStatus = 'ok' | 'waiting' | 'error' | 'timeout' | 'reconnect';

export interface ReadSource {
  id: string;
  kind: string;
  label: string;
  status: ReadStatus;
  signals: number;
  line: string;
}

export interface FirstRead {
  state: 'done' | 'partial' | 'empty';
  sources: ReadSource[];
  /** ≤ 3 Moments exactly as Today draws them (today::card). */
  moments: PrepCard[];
  about: Array<{ key: string; statement: string; source: string }>;
  people: { count: number; next_birthday: { name: string; date: string } | null };
  line: string | null;
}

const STATUSES: ReadStatus[] = ['ok', 'waiting', 'error', 'timeout', 'reconnect'];
const str = (v: unknown): string => (typeof v === 'string' ? v : '');

/** G1h's answer, read defensively: anything not in the shape is left out, never guessed. */
export function parseFirstRead(raw: unknown): FirstRead | null {
  if (!raw || typeof raw !== 'object') return null;
  const d = raw as Record<string, unknown>;
  if (d.state !== 'done' && d.state !== 'partial' && d.state !== 'empty') return null;
  const sources = (Array.isArray(d.sources) ? d.sources : [])
    .filter((s): s is Record<string, unknown> => !!s && typeof s === 'object' && typeof (s as ReadSource).id === 'string')
    .map((s) => ({
      id: str(s.id),
      kind: str(s.kind),
      label: str(s.label) || 'An app',
      status: (STATUSES as unknown[]).includes(s.status) ? (s.status as ReadStatus) : 'error',
      signals: typeof s.signals === 'number' && s.signals >= 0 ? s.signals : 0,
      line: str(s.line),
    }));
  const moments = (Array.isArray(d.moments) ? d.moments : [])
    .filter((m): m is PrepCard => !!m && typeof m === 'object' && typeof (m as PrepCard).moment_id === 'string' && typeof (m as PrepCard).title === 'string')
    .slice(0, 3);
  const about = (Array.isArray(d.about) ? d.about : [])
    .filter((a): a is Record<string, unknown> => !!a && typeof a === 'object' && typeof (a as { key?: unknown }).key === 'string' && typeof (a as { statement?: unknown }).statement === 'string')
    .map((a) => ({ key: str(a.key), statement: str(a.statement), source: str(a.source) || 'you told me' }));
  const p = (d.people && typeof d.people === 'object' ? d.people : {}) as Record<string, unknown>;
  const nb = p.next_birthday && typeof p.next_birthday === 'object' ? (p.next_birthday as Record<string, unknown>) : null;
  return {
    state: d.state,
    sources,
    moments,
    about,
    people: {
      count: typeof p.count === 'number' && p.count >= 0 ? p.count : 0,
      next_birthday: nb && typeof nb.name === 'string' && typeof nb.date === 'string' ? { name: nb.name, date: nb.date } : null,
    },
    line: typeof d.line === 'string' && d.line ? d.line : null,
  };
}

// ---------------------------------------------------------------------------
// Step 6 words (design.md "6 What I found" and "Step 6 states")

export const READING_HEAD = 'Having a look';
export const READING_SUB = 'Reading what you connected. Only you see what I find.';
export const READING_TIME = 'Usually under 20 seconds. You can leave; I’ll finish in the background.';
export const FOUND_HEAD = 'Here’s what I found';
export const EMPTY_HEAD = 'Nothing coming up yet';
export const EMPTY_SUB_CALENDAR = 'Your calendar is clear for the next 3 months and I found no bookings. I’ll keep watching and tell you when something comes in.';
export const EMPTY_SUB = 'I found nothing coming up yet. I’ll keep watching and tell you when something comes in.';
export const TELL_ONE = 'Or tell me one thing';
export const TRY_CHIPS = ['I fly to Lisbon May 3', 'Dentist Thursday 15:30'] as const;
export const KNOW_HEAD = 'What I know about you';
export const KNOW_SIDE = 'Change or forget anything';
export const SEE_ALL = 'See all in About you';
export const READ_FAILED = 'I couldn’t read your apps just now';
export const READ_FAILED_WHY = 'Nothing is lost. I’ll keep reading in the background, and what I find shows up in Today.';
export const READ_RUNNING = 'I’m already reading your apps. What I find shows up in Today.';

/** "3 things coming up. I'll start getting them ready." The number is the length of the list shown under it. */
export function foundSub(n: number): string {
  if (n <= 0) return EMPTY_SUB;
  return n === 1 ? '1 thing coming up. I’ll start getting it ready.' : `${n} things coming up. I’ll start getting them ready.`;
}

/** Empty says the calendar is clear only when a calendar really was read. */
export const emptySub = (r: Pick<FirstRead, 'sources'>): string =>
  r.sources.some((s) => s.status === 'ok' && /calendar|ics/i.test(s.kind)) ? EMPTY_SUB_CALENDAR : EMPTY_SUB;

/** One calm warn line per source that didn't finish (kw-msg--warn, role=status, no button). */
export function partialLines(r: Pick<FirstRead, 'sources'>): Array<{ id: string; head: string; why: string }> {
  return r.sources
    .filter((s) => s.status !== 'ok')
    .map((s) => ({
      id: s.id,
      head: s.status === 'reconnect' ? `${s.label} needs you to sign in again` : `${s.label} didn’t answer yet`,
      why: s.line || 'I’ll read it again in 10 minutes. Everything else is below.',
    }));
}

/** The host's moment on step 6 (Lumi): sparkle and the done ring only when at least one real thing came in. */
export const foundMoment = (r: FirstRead | null): 'found' | 'calm' => (r && r.moments.length > 0 ? 'found' : 'calm');

// ---------------------------------------------------------------------------
// Source chips

/** "you told me" → "You told me". The server's words, only the first letter raised. */
export const chipText = (source: string | null | undefined): string => {
  const s = String(source ?? '').trim();
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : 'You told me';
};

/** A Moment's chip is its fact source (life_signals.source_label), exactly as the card has it. */
export const momentChip = (card: Pick<PrepCard, 'why'>): string => chipText(card.why?.source);

/** "Why do I know this? From your calendar" for the chip's screen-reader name. */
export const chipLabel = (chip: string): string => `Why do I know this? ${chip}`;

// ---------------------------------------------------------------------------
// About you (10)

export const ABOUT_HEAD = 'About you';
export const ABOUT_SUB = 'Everything kwant knows about you, and where it came from. Your bots read this too.';
export const GROUP_YOU = 'You';
export const GROUP_PEOPLE = 'Your people';
export const GROUP_APPS = 'From your apps';
export const GROUP_START_OVER = 'Start over';
export const FORGET_ALL_HEAD = 'Forget everything about me';
export const FORGET_ALL_SUB = 'Clears this page. Your apps stay connected.';
export const FORGET_ALL_BUTTON = 'Forget all';
export const FORGET_ALL_CONFIRM = 'Forget everything on this page? kwant and your bots stop knowing it. Your apps stay connected.';
export const FORGET_ALL_DONE = 'Done. This page is clear, and your apps are still connected.';
/** On a failed first read the subtitle drops "Reading what you connected." (Mira's design-check fix 7). */
export const ERROR_SUB = 'Only you see what I find.';
export const NOTHING_YET = 'Nothing yet. What you tell me in Get to know you shows up here.';
export const NO_PEOPLE = 'Nobody yet. Add the people who matter in Get to know you.';
export const NO_APPS = 'No apps connected yet.';
export const CHANGE_IN_ABOUT = 'Change it in About you';
export const UNDO_MS = 6000;

/** The toast after a forget: Forgot “Flies TAP”. */
export const forgotToast = (what: string): string => `Forgot “${what}”`;

/** Spec §8.3, word for word: "Remove kwant Life's Gmail at composio.dev too". */
const TOOLKIT_NAMES: Record<string, string> = {
  gmail: 'Gmail',
  googlecalendar: 'Google Calendar',
  calendar: 'Google Calendar',
  notion: 'Notion',
  outlook: 'Outlook',
  todoist: 'Todoist',
};
export const toolkitName = (tk: string): string => TOOLKIT_NAMES[tk] ?? tk.charAt(0).toUpperCase() + tk.slice(1);
/** The kit message's second line under composioLeftLine (Mira's design-check fix 10). */
export const COMPOSIO_LEFT_WHY = 'Composio didn’t answer, so I couldn’t remove it for you.';
/** A fact an app told kwant (any source but "you told me") belongs in "From your apps", not "You" (design-check fix 3). */
export const fromAnApp = (f: { source?: string }): boolean => !!f.source && f.source.trim().toLowerCase() !== 'you told me';
export const composioLeftLine = (tk: string): string => `Remove kwant Life’s ${toolkitName(tk)} at composio.dev too`;

/** The fixed keys first, in G1b's order, then notes. */
const KEY_ORDER = ['name', 'home', 'travel', 'birthday', 'work_hours', 'focus'];
export function sortAbout(facts: AboutFact[]): AboutFact[] {
  const rank = (k: string) => {
    const i = KEY_ORDER.indexOf(k);
    return i < 0 ? KEY_ORDER.length : i;
  };
  return [...facts].sort((a, b) => rank(a.key) - rank(b.key));
}

/** What a row says: the server's statement ("Call me Oleks"); a key with no statement shows its value as sent. */
export function aboutText(f: AboutFact): string {
  if (typeof f.statement === 'string' && f.statement.trim()) return f.statement.trim();
  if (typeof f.value === 'string') return f.value;
  return f.key;
}

/** Which About keys this tab can change in place. Travel and notes are forget-only: no G1 screen asks them, so
 *  there is no editor the person has seen before. */
export type EditKind = 'text' | 'focus' | 'birthday' | 'work_hours' | null;
export function editKind(key: string): EditKind {
  if (key === 'name' || key === 'home') return 'text';
  if (key === 'focus') return 'focus';
  if (key === 'birthday') return 'birthday';
  if (key === 'work_hours') return 'work_hours';
  return null;
}

/** "Mum, Jan 3", or the relation when no birthday is known ("Anna, partner"), or just the name. */
export function personLine(p: Person, birthday: string | null): string {
  if (birthday) return `${p.name}, ${birthday}`;
  if (p.relation) return `${p.name}, ${p.relation.toLowerCase()}`;
  return p.name;
}

export const isFromContacts = (p: Person): boolean => p.origin === 'contacts';

/** A connected app's row in "From your apps": the tile's own name and what it reads, as step 4 says them. */
export function appRow(t: Tile): { id: string; name: string; reads: string; kind: string } | null {
  if (t.state !== 'connected' && t.state !== 'reconnect_to_send') return null;
  if (!t.source_id) return null;
  return { id: t.source_id, name: t.name, reads: t.reads ?? '', kind: t.kind };
}

/** Facts UI (spec §2.5): a fact mirrored from About you. GLOB 'life_about:*' is case-sensitive, so this is too. */
export const isAboutFact = (f: { source_ref?: string | null } | null | undefined): boolean => typeof f?.source_ref === 'string' && f.source_ref.startsWith('life_about:');

/** The Settings tab to open on arrival, handed over by "See all in About you" (one read, then cleared). */
export const ABOUT_TAB_KEY = 'kwnt.life.settings.tab';

/** "See all in About you": Settings › Life opens on the About you tab once. */
export function openAboutYouNext(): void {
  try {
    window.sessionStorage.setItem(ABOUT_TAB_KEY, 'about');
  } catch {
    /* private mode: Settings opens on Overview */
  }
}

/** Settings › Life reads (and clears) the one-time tab ask. */
export function takeAboutYouAsk(): boolean {
  try {
    const v = window.sessionStorage.getItem(ABOUT_TAB_KEY);
    window.sessionStorage.removeItem(ABOUT_TAB_KEY);
    return v === 'about';
  } catch {
    return false;
  }
}
