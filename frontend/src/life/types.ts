// kwant Life (L1 F1): the Today API's read shape, from autonomy/kwant-life/spec.md §5.1, with §13.2 (parking can be
// missing) and §13.3 (7 kinds). The Prep card's own shape is in prepTypes.ts.
// Fields marked "F1 addition" are not in §5.1 yet: they are what the Today mockups show (design.md 01-03) and are all
// optional, so S9 can add them later without breaking anything. Vega has the list (see the F1 PR).

import type { LifeKind, PrepCard, PrepState } from './prepTypes';

// Today and the Prep card share one shape: the card's own (prepTypes.ts). `todayFrom` (today.ts) reads the server's
// cards into it once, as they arrive.
export type { LinePart, PrepCard, PrepFact, PrepLine, PrepQuote, PrepReceipt, StepState } from './prepTypes';

/** The 7 Moment kinds (spec §13.3): the 3 examples in L1a, then renewal, return_by and parked in L1b. */
export type MomentKind = LifeKind;

/** The Moment state machine (spec §1.3), as the server names it: `needs_you` is a ready card with a step that failed. */
export type MomentState = PrepState | 'needs_you';

/** Google and Apple Maps links. Go always hands off to Maps, which has the live traffic (spec §12.2). */
export interface MapsLinks {
  google: string;
  apple: string;
}

/**
 * Parking for a live appointment (spec §13.2). Three outcomes: found (built only from OSM tags), none (Overpass
 * answered with nothing) and failed (the map service didn't answer). §5.1's `{name, walk_min, source}` is the found
 * case; a found car park with no `status` still reads as found.
 */
export type LiveParking =
  | { status?: 'found'; name: string; walk_min: number; source: string; /** Tag words only: "covered", "open 24 h", "paid", "free". */ tags?: string[] }
  | { status: 'none' | 'failed'; find?: MapsLinks };

/** The Live strip: something that starts within 2 hours (spec §5.1 `live`, design.md "Live strip"). */
export interface LiveItem {
  moment_id: string;
  /** "Dentist at 15:30". */
  title: string;
  /** Local "HH:MM" in the Today `tz`. */
  leave_by: string;
  /** Minutes by car; an estimate, never live traffic (spec §12.2). Null when kwant has no estimate. */
  drive_min: number | null;
  parking: LiveParking | null;
  /** "rain at 15:00", or null. Shown with the credit "Data from MET Norway" (spec §13.5b). */
  weather: string | null;
  go: MapsLinks;
  /** F1 addition: ISO start, so the strip can show from 2 h before until 15 min after. */
  starts_at?: string;
  /** F1 addition: one calm line when the plan changed (rain moved leave-by), turning the strip amber. */
  changed?: string | null;
}

/** One row in Coming up: the next 90 days, at most 50 rows. */
export interface ComingItem {
  moment_id: string;
  /** "YYYY-MM-DD". */
  date: string;
  kind: MomentKind;
  title: string;
  state: 'ready' | 'preparing' | 'later';
  /** First letters, one per person; the row shows the first with a +N badge. */
  people: string[];
  /** F1 addition: the muted line under the title ("3 gift ideas, order by Dec 19"). */
  note?: string | null;
  /** F1 addition: "YYYY-MM-DD" when a later row will be ready; said only when the server `prepares`. */
  ready_on?: string | null;
}

/** One thing kwant did today without asking (Done quietly). */
export interface DoneQuietly {
  receipt_id: string;
  summary: string;
  undo: 'undoable' | 'undone' | 'not_undoable';
  /** F1 addition: the muted second line ("Documents, 2026, Taxes"). */
  detail?: string | null;
}

/** GET /api/life/today when Life is on in this space. */
export interface LifeToday {
  on?: true;
  /** ISO time of the server's now. */
  now: string;
  /** IANA zone the times are in ("Europe/Berlin"). */
  tz: string;
  hello: {
    ready: number;
    handled_today: number;
    /** F1 addition: the person's first name for the greeting; without it the greeting has no name. */
    name?: string | null;
    /** F1 addition: the one brag line (design open call 3), or null. Never a counter. */
    brag?: string | null;
    /** F1 addition: for the caught-up card, the next thing and when it will be ready. */
    next?: { title: string; ready_on: string } | null;
    /** F1 addition: true for a new person (no sources, nothing told): the empty state. */
    first_time?: boolean;
  };
  /** This server gets cards ready by itself. Without it Today shows only an event's day and promises nothing. */
  prepares?: boolean;
  live: LiveItem[];
  /** The cards that wait for the person. */
  ready: PrepCard[];
  /** Said yes to, and the email or invite hasn't gone out yet: Undo is running, it failed, or it was undone. */
  sending?: PrepCard[];
  coming: ComingItem[];
  done_quietly: DoneQuietly[];
  budget: { used: number; max: number };
}

/** GET /api/life/today when the switch is off. */
export interface LifeOff {
  on: false;
}

export type LifeTodayResponse = LifeToday | LifeOff;

/** `RuntimeEvent::Life` on the space's event stream (spec §5.3). `on` is set when the switch itself flipped (S2). */
export interface LifeEvent {
  space_id: string;
  moment_id?: string | null;
  state?: MomentState | null;
  on?: boolean;
}
