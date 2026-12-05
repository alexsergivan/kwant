// kg1b pocket-share-sheet (autonomy/kwant-guide/design.md §B.4, b07/b08): the pure parts of the Share sheet and the
// guest preview. Which link the sheet shows, the invite message and its 300-character cap, the first-run timer line,
// and the guest page's join wording per kit. No server change: everything here is read from what the app has.

import type { PocketJoin } from './pocketApi';
import type { PocketJoinInfo } from './smartResults';

/** R#10: an invite message is at most 300 characters. */
export const INVITE_MAX = 300;
/** The Copied / Couldn't copy chip stays this long (design.md §B.4). */
export const COPIED_MS = 1500;

/** The join facts the sheet reads: the box's own (PocketJoin) or the chat card's (PocketJoinInfo). */
export type ShareJoin = Pick<PocketJoin, 'anywhere_url' | 'wifi_url'> & { mode?: PocketJoin['mode'] | PocketJoinInfo['mode']; wifi_note?: string | null };

/**
 * The link an invite carries: the from-anywhere address first (it opens on any phone), then the Wi-Fi one. Null
 * when the box has neither (a 127.0.0.1 box with no tunnel): the sheet shows NoLinkYet, never a link phones can't open.
 */
export function shareUrl(join: ShareJoin | null | undefined): string | null {
  if (!join) return null;
  const ok = (u: string | null | undefined) => (typeof u === 'string' && /^https?:\/\//i.test(u) ? u : null);
  return ok(join.anywhere_url) ?? ok(join.wifi_url);
}

/** NoLinkYet's mode for a join with no link: the box's own mode ("none" reads as Wi-Fi, the first one it tries). */
export const noLinkMode = (join: ShareJoin | null | undefined): 'wifi' | 'anywhere' => (join?.mode === 'anywhere' ? 'anywhere' : 'wifi');

/** "Fri 6 PM" for an opening time in the next week, "Dec 24, 6 PM" further out; null for no or a bad time. */
export function inviteWhen(iso: string | null | undefined, now: Date = new Date(), lang?: string): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime()) || d.getTime() < now.getTime()) return null;
  const soon = d.getTime() - now.getTime() < 6 * 24 * 3600 * 1000;
  const time = new Intl.DateTimeFormat(lang || 'en-US', { hour: 'numeric', minute: d.getMinutes() ? '2-digit' : undefined }).format(d);
  const day = new Intl.DateTimeFormat(lang || 'en-US', soon ? { weekday: 'short' } : { month: 'short', day: 'numeric' }).format(d);
  return soon ? `${day} ${time}` : `${day}, ${time}`;
}

/** The day and time from a chat card's "Fri, Nov 27 · 8:00 PM · 4 rounds · …" line; null when it doesn't start so. */
export function cardWhen(line: string | null | undefined): string | null {
  if (!line) return null;
  const [day, time] = line.split(' · ');
  if (!day || day.length > 24) return null;
  return time && /^\d{1,2}(:\d{2})?\s?(AM|PM)$/i.test(time.trim()) ? `${day.trim()}, ${time.trim()}` : null;
}

/**
 * The prefilled invite: one plain line and the link (b08). The link is never cut: a long name is shortened instead,
 * so the whole message fits in 300 characters.
 */
export function inviteMessage(title: string, url: string, when?: string | null): string {
  const tail = `\nScan the QR or open:\n${url}`;
  const whenPart = when ? `, ${when}` : '';
  const room = INVITE_MAX - tail.length - 'Join !'.length - whenPart.length;
  let name = title.trim() || 'my pocket app';
  if (room <= 1) return clampInvite(`Join!${tail}`);
  if (name.length > room) name = `${name.slice(0, Math.max(1, room - 1)).trimEnd()}…`;
  return clampInvite(`Join ${name}${whenPart}!${tail}`);
}

/** The cap, counted the way the counter shows it (UTF-16 units, as the textarea's maxLength counts). */
export const clampInvite = (text: string): string => (text.length > INVITE_MAX ? text.slice(0, INVITE_MAX) : text);

/** "123 / 300 characters" */
export const inviteCount = (text: string): string => `${text.length} / ${INVITE_MAX} characters`;

/** Web Share is there (same check as PocketGather's nudges). */
export const canWebShare = (): boolean => typeof navigator !== 'undefined' && typeof navigator.share === 'function';

// ---------------------------------------------------------------------------------------------------------------
// The first-run timer: "Step 3 of 3 · 41 seconds so far", timed from the gallery's Make it tap. Shown once, as a
// goal check, never a nag; with no known start time the line is dropped, never guessed.

const TIMED_KEY = 'kw.pocketShare.timed';

function store(): Storage | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

/** Whether the timer line was shown before on this browser. */
export const timerShown = (): boolean => store()?.getItem(TIMED_KEY) === '1';
/** Remember that it was shown, so later shares don't count. */
export const markTimerShown = (): void => {
  try {
    store()?.setItem(TIMED_KEY, '1');
  } catch {
    /* private mode: it may show again, which is harmless */
  }
};

/** "Step 3 of 3 · 41 seconds so far", or null with no start time (or a start time in the future: a clock change). */
export function stepLine(startedAt: number | null | undefined, now: number = Date.now()): string | null {
  if (typeof startedAt !== 'number' || !Number.isFinite(startedAt) || startedAt > now) return null;
  const s = Math.max(1, Math.round((now - startedAt) / 1000));
  return `Step 3 of 3 · ${s} ${s === 1 ? 'second' : 'seconds'} so far`;
}

// ---------------------------------------------------------------------------------------------------------------
// Try as a guest (b07): the guest page's first screen, words as the guest page says them (frontend/guest/src).

export interface GuestFirstScreen {
  /** "Join the quiz" (the guest page's own submit label for the kit). */
  button: string;
  /** "Pick your creature" / "Pick your look"; null when the kit's first screen has no creature grid. */
  pick: string | null;
  /** Whether the first screen asks for a name. */
  name: boolean;
}

const FIRST: Record<string, GuestFirstScreen> = {
  quiz: { button: 'Join the quiz', pick: 'Pick your creature', name: true }, // app.ts join()
  santa: { button: 'Join the draw', pick: 'Pick your creature', name: true }, // santa/app.ts G1
  split: { button: 'Join the trip', pick: 'Pick your look', name: true }, // split/app.ts
  wall: { button: 'Just look at the wall', pick: null, name: true }, // wall/app.ts
  gather: { button: 'Send', pick: null, name: true }, // gather/app.ts
  desk: { button: 'Start chatting', pick: null, name: true }, // desk/app.ts G1
  queue: { button: 'Take a ticket', pick: null, name: false }, // queue/app.ts
  made: { button: 'Join', pick: null, name: true }, // made/app.ts
};

/** The first screen for a kit; an unknown kit gets the plain one (a name and Join). */
export const guestFirstScreen = (kit: string): GuestFirstScreen => FIRST[kit] ?? { button: 'Join', pick: null, name: true };

/** The preview bar's words (brief: "Guest preview · nothing you do here counts"). */
export const GUEST_BAR_TITLE = 'Guest preview';
export const GUEST_BAR_LINE = 'Only you see this. Nothing you do here counts.';
