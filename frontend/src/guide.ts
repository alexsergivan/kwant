// kg5 pip-home: Pip, the space's kwant guide, in its own home (design: autonomy/kwant-guide/design.md A.1-A.3, A.5,
// A.10). The server makes Pip once (kg4, GET /api/guide); everything here is the app's side: which of the 5 states
// the rail "?" and the perch show, the per-device choices from Pip's menu, when the peek may show, and the Show me spotlight store
// that Pip's answers (Iris's kg6b) call with showMe(screen_id, control_id).

import { useSyncExternalStore } from 'react';
import type { Mood } from './kwantMood';
import { compareVersions } from './whatsNewSheet';

// ---------- the guide bot (GET /api/guide) ----------

export interface GuideInfo {
  /** Pip's bot id; null while the space has no guide yet. */
  id: string | null;
  name: string | null;
  /** The person deleted Pip; it is never made again. */
  removed: boolean;
}

export const NO_GUIDE: GuideInfo = { id: null, name: null, removed: false };

/** The server's answer as GuideInfo; anything else (an older server, junk) is no guide. */
export function parseGuide(raw: unknown): GuideInfo {
  if (!raw || typeof raw !== 'object') return NO_GUIDE;
  const r = raw as Record<string, unknown>;
  const id = typeof r.id === 'string' && r.id ? r.id : null;
  const removed = r.removed === true;
  return { id: removed ? null : id, name: !removed && id && typeof r.name === 'string' ? r.name : null, removed };
}

/** Pip for this space, or NO_GUIDE when the server has none (404 on servers before kg4, or offline). */
export async function fetchGuide(spaceId: string, f: typeof fetch = fetch): Promise<GuideInfo> {
  try {
    const res = await f(`/api/guide?space=${encodeURIComponent(spaceId)}`);
    return res.ok ? parseGuide(await res.json()) : NO_GUIDE;
  } catch {
    return NO_GUIDE;
  }
}

/** The bots list without Pip: BOTS counts only the person's own bots. A person's own bot called Pip stays (ids differ). */
export function withoutGuide<T extends { id: string }>(bots: T[], guideId: string | null | undefined): T[] {
  return guideId ? bots.filter((b) => b.id !== guideId) : bots;
}

/** A bot count without Pip, for the space sub-line and #general ("4 bots" when BOTS shows 3 would contradict it). */
export function countsWithoutGuide<T extends { bots: number }>(counts: T | undefined, guideId: string | null | undefined, spaceBotIds: string[]): T | undefined {
  if (!counts || !guideId || !spaceBotIds.includes(guideId)) return counts;
  return { ...counts, bots: Math.max(0, counts.bots - 1) };
}

// ---------- the 5 states (A.10) ----------

export type PipState = 'idle' | 'listening' | 'thinking' | 'working' | 'done' | 'needs_you';

export interface PipStateInputs {
  /** Pip's avatar mood (kwantMood): needs_you, thinking/working while a turn runs. */
  mood: Mood;
  /** Its panel or sheet is open. */
  open: boolean;
  /** A plan is applying (Iris's kg6 mood hook); until then never set. */
  applying?: boolean;
  /** A plan finished within the last 4 s (kg6). Never for answers. */
  planDone?: boolean;
}

/** One state. Needs you beats everything; a running answer is "thinking", a running plan "working"; done is for plans only. */
export function pipState({ mood, open, applying = false, planDone = false }: PipStateInputs): PipState {
  if (mood === 'needs_you') return 'needs_you';
  if (applying) return 'working';
  if (mood === 'thinking' || mood === 'working') return 'thinking';
  if (planDone) return 'done';
  return open ? 'listening' : 'idle';
}

/** The AvatarMood frame each state draws: listening has no art of its own (a ring), working uses the real bob. */
export function pipMood(state: PipState): Mood {
  switch (state) {
    case 'needs_you': return 'needs_you';
    case 'thinking': return 'thinking';
    case 'working': return 'working';
    case 'done': return 'finished';
    default: return 'idle';
  }
}

export interface PlanProgress { done: number; total: number }

/** What Pip is doing, in words: the rail "?"'s name and tooltip carry it on a computer, the perch's on the phone. */
export function pipLabel(state: PipState, progress?: PlanProgress | null, waiting = 1): string {
  switch (state) {
    case 'listening': return 'Listening…';
    case 'thinking': return 'Reading the manual…';
    case 'working': return progress ? `Setting up ${progress.done} of ${progress.total}…` : 'Setting up…';
    case 'done': return progress ? `Done · ${progress.total} of ${progress.total} set up` : 'Done';
    case 'needs_you': return waiting === 1 ? '1 thing needs you' : `${waiting} things need you`;
    default: return 'Ask me about kwant';
  }
}

/** The perch's accessible name, and the state words in the rail "?"'s; the state is in the words, never colour only. */
export function pipName(name: string, state: PipState, progress?: PlanProgress | null): string {
  const what = state === 'idle' ? '' : ` ${pipLabel(state, progress).replace(/…$/, '')}.`;
  return `${name}, your kwant guide.${what} Open`;
}

// ---------- per-device choices from Pip's menu ----------

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> | null;
const defaultStore = (): Store => {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
};
const read = (k: string, s: Store) => {
  try {
    return s?.getItem(k) ?? null;
  } catch {
    return null;
  }
};
const write = (k: string, v: string | null, s: Store) => {
  try {
    if (v === null) s?.removeItem(k);
    else s?.setItem(k, v);
  } catch {
    /* private mode: it holds for this visit */
  }
};

export const HIDDEN_KEY = 'kw.guide.hidden';
export const NO_PEEK_KEY = 'kw.guide.nopeek';
export const PEEK_VERSION_KEY = 'kw.guide.peek.version';
const peekSeenKey = (version: string, where: string) => `kw.guide.peek.${version}.${where}`;
const tourKey = (screen: string) => `kw.guide.tour.${screen}`;

const prefListeners = new Set<() => void>();
let prefRev = 0;
const bump = () => {
  prefRev++;
  prefListeners.forEach((l) => l());
};
export const subscribePrefs = (l: () => void) => {
  prefListeners.add(l);
  return () => void prefListeners.delete(l);
};
export const prefsRev = () => prefRev;

/** Hide Pip from here (the phone): no perch on this device. Pip stays in Settings › Bots and behind every "?". A computer
 * ignores it: Pip is the rail "?" there, which always shows (#2282). */
export const isPipHidden = (s: Store = defaultStore()) => read(HIDDEN_KEY, s) === '1';
export function setPipHidden(hidden: boolean, s: Store = defaultStore()): void {
  write(HIDDEN_KEY, hidden ? '1' : null, s);
  bump();
}

/** Stop peeking after updates: the once-per-version and the empty-state peeks both stop. What's new is unchanged. */
export const peeksOff = (s: Store = defaultStore()) => read(NO_PEEK_KEY, s) === '1';
export function setPeeksOff(off: boolean, s: Store = defaultStore()): void {
  write(NO_PEEK_KEY, off ? '1' : null, s);
  bump();
}

// ---------- the peek (A.1 item 6, A.10) ----------

export type PeekKind = 'update' | 'empty';

export interface PeekInputs {
  /** The newest What's new version in this app. */
  latest: string | null;
  /** Pip's home shows (a guide exists; on the phone, also not hidden). */
  home: boolean;
  /** A chat is running in the open chat, or a sheet or dialog is open: never over those. */
  busy: boolean;
  /** The screen the person opened is empty (a space with no bots of their own). */
  emptyScreen?: string | null;
}

/**
 * Which peek may show now, or null. Once per version, only after an update (a device that never had a version
 * recorded records this one quietly: a first run gets Pip's welcome instead). The empty-state peek is once per
 * screen per version. Dismissed is gone for that version; Stop peeking turns both off.
 */
export function peekNow(i: PeekInputs, s: Store = defaultStore()): { kind: PeekKind; where: string } | null {
  if (!i.home || i.busy || !i.latest || peeksOff(s)) return null;
  const before = read(PEEK_VERSION_KEY, s);
  if (before === null) {
    write(PEEK_VERSION_KEY, i.latest, s);
  } else if (compareVersions(i.latest, before) > 0 && read(peekSeenKey(i.latest, 'update'), s) === null) {
    return { kind: 'update', where: 'update' };
  }
  if (i.emptyScreen && read(peekSeenKey(i.latest, i.emptyScreen), s) === null) return { kind: 'empty', where: i.emptyScreen };
  return null;
}

/** The peek was shown and closed (or acted on): never again for this version and place. */
export function peekDone(latest: string, where: string, s: Store = defaultStore()): void {
  write(peekSeenKey(latest, where), '1', s);
  if (where === 'update') write(PEEK_VERSION_KEY, latest, s);
  bump();
}

// ---------- the screen Pip is asked about ----------

export interface GuideScreen {
  /** The manual's screen_id (docs/manual/features.json), or a chat kind. */
  id: string;
  /** Real UI labels, e.g. ["Settings", "All spaces", "Bots"]. */
  path: string[];
}

/** The screen as /api/chat/send's `guide_screen` (pip-smarter P2 contract: ≤ 6 labels, each 1–40 characters). A long
 * channel, team or bot name is cut to 40 with "…" so the server keeps the screen instead of dropping it. */
export function guideScreenBody(screen: GuideScreen): GuideScreen {
  const path = screen.path
    .map((l) => l.trim())
    .filter(Boolean)
    .slice(0, 6)
    .map((l) => ([...l].length > 40 ? `${[...l].slice(0, 39).join('').trimEnd()}…` : l));
  return { id: screen.id, path };
}

/** Up to 3 question chips about a screen (A.3, A.9 empty). Plain words; Pip answers them from the manual.
 * `hosted`: on kwant Cloud nobody has AI accounts or picks a model, so those questions make way for ones about what the
 * screen does show there. Every question has its line in tests/kwant_help_eval.tsv. */
export function questionsFor(screen: GuideScreen, hosted = false): string[] {
  const id = screen.id;
  if (hosted && id === 'settings/apps') return ['How do I connect an app like Gmail?', 'How do I add an MCP server?', 'How do I connect Telegram?'];
  if (hosted && id === 'chat/bot') return ['What can this bot do?', 'How do I add a skill?', 'How do I give it a document?'];
  if (id === 'settings/app/bots') return ['What does Pocket apps do?', 'Is it safe to turn on?', 'What do “Bots on their own” do?'];
  if (id === 'settings/apps') return ['How do I add an AI account?', 'Which account goes first?', 'What does dictation use?'];
  if (id === 'plugins') return ['How do I connect an app?', 'How do I add an MCP server?', 'How do I connect Telegram?'];
  if (id === 'settings/routines') return ['How do I schedule work?', 'Can a routine run while I’m away?', 'How do I pause a routine?'];
  if (id.startsWith('settings')) return ['What can I change here?', 'What does this setting do?', 'How do I undo a change?'];
  if (id === 'chat/general') return ['Who answers in #general?', 'How do I make a channel?', 'How do I ask one bot only?'];
  if (id === 'chat/channel') return ['Who answers here?', 'How do I add a bot to this channel?', 'How do I pin instructions?'];
  if (id === 'chat/team') return ['How does a team work together?', 'How do I add a member?', 'Who is the lead?'];
  if (id === 'chat/bot') return ['What can this bot do?', 'How do I change its model?', 'How do I give it a document?'];
  if (id === 'inbox') return ['What lands in Inbox?', 'What does “needs you” mean?', 'How do I clear it?'];
  if (id === 'board') return ['What is the Mission board?', 'When is a task Verified?', 'How do I add a task?'];
  if (id === 'jar') return ['What is the Idea jar?', 'Who reads my ideas?', 'How do I turn a take into work?'];
  return ['What can kwant do?', 'How do I make a bot?', 'How do I make a pocket app?'];
}

const sameQuestion = (q: string) => q.trim().replace(/\s+/g, ' ').toLowerCase();
/** The chips still worth offering: never a question already asked in the panel, or the one sitting in its box. */
export function chipsLeft(questions: string[], asked: string[]): string[] {
  const seen = new Set(asked.map(sameQuestion));
  return questions.filter((q) => !seen.has(sameQuestion(q)));
}

// ---------- Show me (A.5) ----------

export interface ShowMeStep {
  screen_id: string;
  control_id: string;
  /** One sentence. */
  tip: string;
  /**
   * The control's place as real UI labels, e.g. ['Settings', 'All spaces', 'Bots on their own', 'Pocket apps'] (kwant_help's
   * array as it comes; joined with " › "). Without it the not-found line is just "I couldn't find it on this screen."
   */
  path?: string[];
}

export interface ShowMeRequest {
  steps: ShowMeStep[];
  seq: number;
}

export const SHOW_ME_MAX_STEPS = 3;

let showMeRequest: ShowMeRequest | null = null;
let showMeSeq = 0;
const showMeListeners = new Set<() => void>();
export const subscribeShowMe = (l: () => void) => {
  showMeListeners.add(l);
  return () => void showMeListeners.delete(l);
};
export const currentShowMe = () => showMeRequest;

/** A tour already seen for that screen is never shown again on its own (R#2). */
export const tourSeen = (screen: string, s: Store = defaultStore()) => read(tourKey(screen), s) === '1';
export const markTourSeen = (screen: string, s: Store = defaultStore()) => write(tourKey(screen), '1', s);

/**
 * The one entry Pip's answers call (Iris, kg6b): ring a real control, navigating to its screen first.
 * `showMe('settings/app/bots', 'pocket-apps')`, or up to 3 steps. Never auto-launched by the app itself; a missing
 * target shows "I couldn't find it on this screen." and never rings the wrong thing.
 */
export function showMe(screenId: string | ShowMeStep[], controlId?: string, tip?: string, opts: { once?: boolean } = {}): boolean {
  const steps = (Array.isArray(screenId) ? screenId : [{ screen_id: screenId, control_id: controlId ?? '', tip: tip ?? '' }])
    .filter((s) => s && typeof s.screen_id === 'string' && s.screen_id)
    // A path sent as one joined string still reads right in the not-found line.
    .map((s) => (typeof (s.path as unknown) === 'string' ? { ...s, path: [s.path as unknown as string] } : s))
    .slice(0, SHOW_ME_MAX_STEPS);
  // `once`: a tour offered by the app (not a tap on Show me) plays only the first time for its screen.
  if (!steps.length || (opts.once && steps.every((s) => tourSeen(s.screen_id)))) return false;
  showMeRequest = { steps, seq: ++showMeSeq };
  showMeListeners.forEach((l) => l());
  return true;
}

/**
 * Whether a Show me layer is mounted to play a request (kg6b hides its Show me button until it is). The app mounts
 * one for the whole session wherever chat and the plan card render, so in the app this is true from the first paint.
 */
let showMeLayers = 0;
const readyListeners = new Set<() => void>();
export const showMeReady = () => showMeLayers > 0;
export const subscribeShowMeReady = (l: () => void) => {
  readyListeners.add(l);
  return () => void readyListeners.delete(l);
};
/** Called by the Show me layer on mount; the returned function unregisters it. */
export function registerShowMeLayer(): () => void {
  showMeLayers++;
  readyListeners.forEach((l) => l());
  let done = false;
  return () => {
    if (done) return;
    done = true;
    showMeLayers--;
    readyListeners.forEach((l) => l());
  };
}

/** React form of showMeReady(). */
export const useShowMeReady = () => useSyncExternalStore(subscribeShowMeReady, showMeReady, showMeReady);

/**
 * Gives focus to the first of `first`, then Pip's menu button, the perch, the rail "?", the header "?" and the page heading that
 * takes it, and returns that element (null when none does). A hidden one refuses focus, so the next is tried. For a
 * closed layer whose opener went with it (the panel Show me navigated away from, a removed menu).
 */
export function focusGuideFallback(...first: Array<HTMLElement | null | undefined>): HTMLElement | null {
  if (typeof document === 'undefined') return null;
  const rest = ['[data-pip-menu-button]', '[data-pip-open]', '[data-rail-help]', '[data-guide-help]', '#space-settings-title', '[data-composer-form] textarea', '#main-pane'].map((q) =>
    document.querySelector<HTMLElement>(q),
  );
  for (const el of [...first, ...rest]) {
    if (!el || !el.isConnected || el.closest('[inert]')) continue;
    el.focus({ preventScroll: true });
    if (document.activeElement === el) return el;
  }
  return null;
}

export function endShowMe(): void {
  if (!showMeRequest) return;
  for (const s of showMeRequest.steps) markTourSeen(s.screen_id);
  showMeRequest = null;
  showMeListeners.forEach((l) => l());
}

/** Where a manual screen_id lives: Settings › All spaces pages, Settings › This space tabs, or a page. */
export type ScreenTarget =
  | { kind: 'app-settings'; page: 'general' | 'appearance' | 'bots' | 'usage' | 'notifications' }
  | { kind: 'space-settings'; tab: 'general' | 'apps' | 'bots' | 'teams' | 'docs' | 'skills' | 'routines' | 'import' }
  | { kind: 'page'; page: 'inbox' | 'board' | 'jar' | 'plugins' }
  | null;

export function screenTarget(screenId: string): ScreenTarget {
  const app = /^settings\/app(?:\/(appearance|bots|usage|notifications))?$/.exec(screenId);
  if (app) return { kind: 'app-settings', page: (app[1] as 'appearance' | 'bots' | 'usage' | 'notifications' | undefined) ?? 'general' };
  const space = /^settings\/(general|apps|bots|teams|docs|skills|routines|import)$/.exec(screenId);
  if (space) return { kind: 'space-settings', tab: space[1] as 'general' };
  if (screenId === 'inbox' || screenId === 'board' || screenId === 'jar' || screenId === 'plugins') return { kind: 'page', page: screenId };
  return null;
}

/** The real control for a Show me step: `data-control-id` on the element (SettingsModal's rows carry their ids). */
export const controlSelector = (controlId: string) => `[data-control-id="${controlId.replace(/["\\]/g, '')}"]`;

/** A step with a screen and no control (Take me there, A.5 screen only): no ring, no wait, never "I couldn't find it". */
export const isScreenOnly = (step: Pick<ShowMeStep, 'control_id'>) => !String(step.control_id ?? '').trim();

/** The screen-only tip: "You're in <last label>." (a joined "A › B" path counts by its last label). */
export function screenOnlyTip(path: string[] | undefined): string {
  const last = (path ?? []).flatMap((p) => String(p).split('›')).map((p) => p.trim()).filter(Boolean).pop();
  return last ? `You're in ${last}.` : "You're here.";
}

/** The tip's line when the control can't be found: points to its place in words, never at the wrong thing. */
export function notFoundTip(path: string[]): string {
  return path.length ? `I couldn't find it on this screen. It's in ${path.join(' › ')}.` : "I couldn't find it on this screen.";
}
