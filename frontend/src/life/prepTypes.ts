// kwant Life, F2 (Prep card): the PrepCard shape from spec.md §5.1, plus the few display fields the card needs
// that §5.1 leaves as "...". life/types.ts (F1) re-exports these, so Today and the card share one shape. `cardFrom`
// (prepCard.ts) reads the server's card into it.

export type LifeKind = 'trip' | 'birthday_mine' | 'birthday_theirs' | 'appointment' | 'renewal' | 'return_by' | 'parked';

/** spec §1.3 states, as the card sees them. `never` = "Never for this kind"; `gone` = it isn't coming up anymore. */
export type PrepState = 'noticed' | 'preparing' | 'ready' | 'accepted' | 'doing' | 'done' | 'snoozed' | 'never' | 'gone';

/** One fact on a line. A fact without `signal_id` has no source and is never drawn (plan §9, spec S9). */
export interface PrepFact {
  key: string;
  value: string;
  signal_id?: string | null;
  uncertain?: boolean;
}

/**
 * How a line reads. A plain string is kwant's own words; `{fact}` draws that fact's value (bold when
 * `strong`); `{ok}` is a small green tick word ("booked", "fine"); `{pill}` a plain text chip;
 * `{link}` an outside link (Find parking: Google Maps). Without `parts` the line is its facts' values joined.
 */
export type LinePart =
  | string
  | { fact: string; strong?: boolean; /** F5: an uncertain value gets a muted "not sure" after it. */ say_unsure?: boolean }
  | { ok: string }
  | { pill: string; tone?: PillTone }
  | { link: string; href: string }
  /** F5: the fact `url` names is an outside address (sub.cancel_url). A link to its host only when the fact is sure
   *  and http(s); otherwise plain text plus "check this link yourself" (spec §13.3, the phishing cancel link). */
  | { url: string };

export type PillTone = 'draft' | 'ask' | 'auto' | 'need' | 'work' | 'later' | 'ready';

export type StepState = 'todo' | 'now' | 'ready' | 'done' | 'failed';

export interface PrepLine {
  step: string;
  state: StepState;
  /** A lucide icon name from LINE_ICONS (prepCard.ts); unknown names fall back to a dot. Never an emoji. */
  icon?: string;
  parts?: LinePart[];
  facts: PrepFact[];
  /** A muted second line ("from OpenStreetMap"). */
  note?: string;
  /** The smart-result block this step wrote (spec §4: facts, steps or pocket). Shown in See every step. */
  block?: unknown;
  draft?: boolean;
  mode: 'auto' | 'ask';
  /** Title for the preparing/doing step list ("Packing list"); defaults to the line's text. */
  label?: string;
  /** G1o: the newest draft this step wrote (`/api/life/sends/:id`), also while the card is accepted or doing. */
  send_id?: string | null;
}

export interface PrepQuote {
  text: string;
  /** The words inside `text` to highlight (the unsure date). */
  mark?: string;
  /** "Your TAP email, Dec 12". */
  source: string;
  signal_id?: string | null;
}

export interface PrepUncertain {
  key: string;
  question?: string;
  options: string[];
  quotes?: PrepQuote[];
  /** "The return trip waits until you pick. The rest is ready." */
  held?: string;
  /** F5: the answer is a day ("When did it arrive?"), picked in a date field instead of from options. */
  input?: 'date';
}

export interface PrepReceipt {
  receipt_id: string;
  icon?: string;
  summary: string;
  action?: { label: 'Open' | 'See' | 'Share' | 'Copy'; href?: string; text?: string };
  undo: 'undoable' | 'not_undoable' | 'undone';
}

export interface PrepHelper {
  name: string;
  /** Avatar role ("research", "designer", "tech_lead"). */
  role?: string;
  kwant_id?: string;
}

export interface PrepStepRow {
  /** The line's step id, so a line left out in Change drops out of See every step too. */
  step?: string;
  title: string;
  reason?: string;
  mode: 'auto' | 'ask';
}

export interface PrepCard {
  moment_id: string;
  version: number;
  kind: LifeKind;
  state: PrepState;
  /** spec §5.1 sends an emoji here; the card ignores it and draws the kind's own icon. */
  icon?: string;
  title: string;
  /** One sentence under the title (noticed, needs you, snoozed, never). */
  summary?: string;
  why: {
    source: string;
    quote: string;
    rule: string;
    quotes?: PrepQuote[];
    /** "Why now" lines: "It read these 2 emails only." */
    notes?: string[];
    /** F5: more than one short source chip ("Delivery email, Dec 10"); `quote` is the full text for the chip's label. */
    chips?: { label: string; quote: string }[];
  };
  /** F5: a plain tag chip under the title ("Free trial"). Never holo. */
  tag?: string;
  lines: PrepLine[];
  uncertain: PrepUncertain[];
  /** Set when kwant changed a ready plan on its own (rain): one calm line with Undo. */
  changed: { text: string; receipt_id?: string } | null;
  after_yes: { calendar: number; reminders: number; pockets: number; sends: number; spends: number };
  act_by: string;
  helper?: PrepHelper;
  /** Preparing/doing: real steps done of total. */
  progress?: { done: number; total: number };
  /** "Ready in about 2 minutes." */
  eta?: string;
  /** Snoozed: "tomorrow at 9:00". */
  snooze_until?: string;
  /** Snoozed or never: the one calm sub line. */
  sub?: string;
  /** Needs you: what's missing, and the one way forward plus one alternative. */
  needs?: { primary: string; secondary?: string };
  receipts?: PrepReceipt[];
  /** "Done 14:02". */
  done_at?: string;
  /** "every step checked" earns the one holo sticker. */
  checked?: boolean;
  /** The done card's sign-off, in the helper's voice: "Packed by Nomad. Have a lovely trip." */
  signoff?: string;
  /** See every step (GET /api/life/moments/:id), when the card already has it. */
  steps?: PrepStepRow[];
  steps_sub?: string;
}

/** POST /api/life/parked, spec §13.3: person-only; note at most 200 characters. */
export interface ParkedBody {
  lat?: number;
  lon?: number;
  accuracy_m?: number;
  note?: string;
  ticket_until?: string;
}

/** POST bodies, spec §5.2. */
export type NotNowUntil = 'tomorrow' | 'next_week' | 'never_kind';
