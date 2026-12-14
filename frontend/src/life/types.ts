// kwant Life (L1 F1): the Today API's read shape, from autonomy/kwant-life/spec.md §5.1, with §13.2 (parking can be
// missing) and §13.3 (7 kinds). Pixel owns this file; Iris's Prep card (F2) imports PrepCard from here.
// Fields marked "F1 addition" are not in §5.1 yet: they are what the Today mockups show (design.md 01-03) and are all
// optional, so S9 can add them later without breaking anything. Vega has the list (see the F1 PR).

/** The 7 Moment kinds (spec §13.3): the 3 examples in L1a, then renewal, return_by and parked in L1b. */
export type MomentKind = 'trip' | 'birthday_mine' | 'birthday_theirs' | 'appointment' | 'renewal' | 'return_by' | 'parked';

/** A step's mode in a playbook (spec §3): kwant does it alone, or it waits for the person's yes. */
export type StepMode = 'auto' | 'ask';

/** One fact on a card. A fact without a `signal_id` is never shown (spec §11 F2, plan §9). */
export interface PrepFact {
  key: string;
  value: string;
  /** Optional on purpose: the card must drop a fact that arrives without one (F2 test), so the type can't promise it. */
  signal_id?: string | null;
  uncertain: boolean;
}

/** A rendered block on a line (smart-result block renderers). Kept loose until F2/S7 settle the kinds. */
export interface PrepBlock {
  kind: string;
  [k: string]: unknown;
}

/** One line of a Prep card: a playbook step and what it found. */
export interface PrepLine {
  step: string;
  /** life_steps.state (spec §4 CHECK). left_out = the person tapped it away in Change. */
  state: StepState;
  block?: PrepBlock | null;
  facts: PrepFact[];
  /** A draft the person sends themselves (out-of-office, running late). */
  draft: boolean;
  mode: StepMode;
  /** F1 addition: the line's words as the card shows them, until F2 renders blocks ("Leave home 05:05. I'll nudge you at 04:45"). */
  text?: string;
  /** F2 addition: how the line reads; without it the card shows `text`, then the facts' values. */
  parts?: LinePart[];
  /** F2 addition: a pixel-kit icon name; unknown names fall back to a dot. Never an emoji. */
  line_icon?: string;
  /** F2 addition: muted second line ("from OpenStreetMap"). */
  note?: string;
}

/** life_steps.state values (spec §4). */
export type StepState = 'pending' | 'running' | 'ready' | 'failed' | 'left_out' | 'doing' | 'done' | 'undone';

/** F2 addition: one piece of a line. A string is kwant's words; `fact` draws that fact's value by key. */
export type LinePart =
  | string
  | { fact: string; strong?: boolean }
  | { ok: string }
  | { pill: string; tone?: 'draft' | 'ask' | 'auto' | 'need' | 'work' | 'later' | 'ready' }
  | { link: string; href: string };

/** F2 addition: a quote shown in the Why sheet or an uncertain picker. */
export interface PrepQuote {
  text: string;
  /** Words inside `text` to highlight (the unsure date). */
  mark?: string;
  source: string;
  signal_id?: string | null;
}

/** F2 addition: a receipt on a doing/done card (life_receipts, spec §4). */
export interface PrepReceipt {
  receipt_id: string;
  summary: string;
  undo: 'undoable' | 'not_undoable' | 'undone';
  action?: { label: 'Open' | 'See' | 'Share' | 'Copy'; href?: string; text?: string };
}

/** Where a card came from; the source chip opens the Why sheet with the quote. */
export interface PrepWhy {
  source: string;
  quote: string;
  rule: string;
  /** F2 addition: extra quotes and "It read these 2 emails only." lines for the Why sheet. */
  quotes?: PrepQuote[];
  notes?: string[];
}

/** What happens after Looks good. sends and spends are always 0 in v1 (nothing is sent or bought). */
export interface AfterYes {
  calendar: number;
  reminders: number;
  pockets: number;
  sends: number;
  spends: number;
}

/** A Prep card (spec §5.1). Iris renders it (F2); Today only lists it. */
export interface PrepCard {
  moment_id: string;
  version: number;
  kind: MomentKind;
  icon: string;
  title: string;
  why: PrepWhy;
  lines: PrepLine[];
  uncertain: { key: string; options: string[]; /** F2 additions */ question?: string; quotes?: PrepQuote[]; held?: string }[];
  /** What changed since the person last saw it (rain moved leave-by), or null. */
  changed: string | null;
  after_yes: AfterYes;
  /** ISO time; Ready for you is ordered by it, earliest first. */
  act_by: string;
  /** F1 addition: the card's state, so a preparing or snoozed card can share the list. Default 'ready'. */
  state?: MomentState;
  /** F2 addition: receipt to Undo the change in `changed` (spec §5.2 receipts/:id/undo). */
  changed_receipt_id?: string | null;
  /** F2 additions, all optional; the card hides what is missing. */
  summary?: string;
  progress?: { done: number; total: number };
  eta?: string;
  snooze_until?: string;
  needs?: { primary: string; secondary?: string };
  receipts?: PrepReceipt[];
  done_at?: string;
  /** True only when every step's check passed; earns the card's one holo sticker. */
  checked?: boolean;
  /** Bot that prepared it, for ModernAvatar. */
  helper?: { name: string; role?: string; kwant_id?: string };
}

/** The Moment state machine (spec §1.3), as the client sees it. */
export type MomentState = 'noticed' | 'preparing' | 'ready' | 'accepted' | 'doing' | 'done' | 'snoozed' | 'never' | 'gone' | 'needs_you';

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
  /** F1 addition: "YYYY-MM-DD" when a later row will be ready; shown as a muted date. */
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
  live: LiveItem[];
  ready: PrepCard[];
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
