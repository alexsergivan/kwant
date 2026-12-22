// <StatusLine> (new look D, tokens.json > statusLine): one plain line per bot, the coloured word first, then the detail
// in muted ink. This file is the pure part: the five kinds, their words, and the sidebar row's mapping from the lines
// the row already has (busyLines, the attention ranks, the done line). No new numbers, no new facts: only words move.
import { isLimitLine, isQuietLine } from './h4Status';

// BR-03: `resting` is a bot whose run waits for its browser to answer again (kwant brings it back; nothing to do).
export type StatusKind = 'working' | 'waiting' | 'standing' | 'done' | 'stuck' | 'resting';

export const STATUS_WORD: Record<StatusKind, string> = {
  working: 'Working',
  waiting: 'Waiting for you',
  standing: 'Standing by',
  done: 'Done',
  stuck: 'Stuck',
  resting: 'Waiting for the browser',
};

export interface StatusLineValue {
  kind: StatusKind;
  /** The coloured word; always the kind's own word (Working, Waiting for you, Standing by, Done, Stuck) unless a caller overrides it. */
  word?: string;
  /** The muted detail after " · "; none for a plain "Standing by". */
  detail?: string;
}

/** The whole line as one string, for aria-labels and tooltips: "Working · on Launch plan". */
export const statusLineText = (v: StatusLineValue): string => [v.word ?? STATUS_WORD[v.kind], v.detail].filter(Boolean).join(' · ');

/** Rigel S4: a sidebar row's button name. The status part is the row's own StatusLine in the five words, so a screen
 *  reader hears what the screen shows ("Lin, Waiting for you · asked a question"), never "Asked you a question". */
export const rowLabelText = (name: string, sl: StatusLineValue, extras: (string | undefined)[] = []): string =>
  [name, ...extras, statusLineText(sl)].filter(Boolean).join(', ');

const strip = (line: string, re: RegExp): string | undefined => {
  const rest = line.replace(re, '').trim();
  return rest || undefined;
};

/** "Done: x" / "Finished: x" / "Failed: x" / "Stuck: x" lose the lead word, which the coloured word already says. */
const unprefix = (d?: string): string | undefined => d?.replace(/^(Done|Finished|Failed|Stuck):\s*/, '') || undefined;

/** A busy line from busyLines() as kind, word and detail. */
export function busyStatus(line: string): StatusLineValue {
  if (/^Needs you /.test(line)) return { kind: 'waiting', detail: strip(line, /^Needs you /) };
  if (/^Asked you /.test(line)) return { kind: 'waiting', detail: `asked ${strip(line, /^Asked you /) ?? ''}`.trim() };
  if (/^Waiting to work\b/.test(line)) return { kind: 'standing', detail: `queued ${strip(line, /^Waiting to work\b/) ?? ''}`.trim() };
  // sidebar-parked-bot-standing-by: a bot parked on a usage limit has no turn running, so it stands by, as its chat
  // header says. The limit line stays its detail: "Standing by · Back 16:42 · usage limit".
  if (isLimitLine(line)) return { kind: 'standing', detail: line };
  if (/^Working\b/.test(line)) return { kind: 'working', detail: strip(line, /^Working\b/) };
  // An audit's line ("Double-checking …") and anything else a running turn says.
  return { kind: 'working', detail: line };
}

/** Oleks, Dec 6: a list row whose bot is working says Working, like its chat header, even while a result waits for
 *  review, a failure is unread or a finished item is unseen (ranks 2–4). Those stay in the Inbox and in the team
 *  header's "N to review" (teamCounts reads the attention ranks, not this), so nothing is lost. An open ask (rank 1: a
 *  question, an approval, a review that needs the person) still wins, because the bot really waits on them. Phone
 *  Chats rows keep their line: their section heading says why. */
export function listRowAttention<A extends { rank: number }>(att: A | undefined, liveLine: string | undefined): A | undefined {
  return att && liveLineHides(liveLine, att.rank) ? undefined : att;
}

/** Whether a bot's live line hides its attention rank; the sidebar row and the chat header (App's headAttention) both ask
 *  here. A bot parked on a usage limit has no turn running, so nothing is hidden. A bot whose model went silent may still
 *  be thinking: only its failure (rank 2) shows. Any other working line hides ranks 2 and up. */
export function liveLineHides(liveLine: string | undefined, rank: number): boolean {
  if (!liveLine || rank === 1 || isLimitLine(liveLine)) return false;
  if (isQuietLine(liveLine)) return rank !== 2;
  return busyStatus(liveLine).kind === 'working';
}

export interface RowStatusInput {
  /** The row's busy line (an ask, an attention line, a browser step, a busy line), as Sidebar computes it. */
  busyLine?: string;
  /** The row needs the person: an open step, a question, a review that needs them, a paused budget. */
  warn: boolean;
  /** An open ask (a question or an approval) for this row. */
  asked: boolean;
  /** The row's attention rank when its line is an attention line: 2 stuck, 3 to review, 4 finished. */
  attRank?: number;
  /** Whether busyLine is the attention line. */
  attLine: boolean;
  /** Mira D2 (#1846): the rank-2 item is a run the browser outage stopped: amber "Stopped", never rose Stuck. */
  attStopped?: boolean;
  status: 'needs_you' | 'working' | 'queued' | 'cant_run' | 'available';
  doneLine?: string;
  /** The bot's title: an idle row's detail ("Standing by · Researcher"), so the row still says who the bot is. */
  title?: string;
  /** Round 2 (Mira, #1829): the whole space can't run, so the sidebar footer already says it once for every
   *  row. A cant_run row then shows plain "Standing by", not its own cut-off "needs a…" repeat. A single
   *  pinned bot that can't run while the rest of the space can (pinnedTip) still gets its own "needs an account". */
  spaceCantRun?: boolean;
}

/** The sidebar row's status line. Waiting for you replaces the old "!" on the avatar and the amber line. */
export function rowStatus(r: RowStatusInput): StatusLineValue {
  if (r.busyLine) {
    // Mira F3: an ask reads the same everywhere ("asked a question"), in the Needs you box and on the team row.
    if (r.asked) {
      const b = busyStatus(r.busyLine);
      return b.kind === 'waiting' ? b : { kind: 'waiting', detail: r.busyLine };
    }
    if (r.attLine && r.attRank === 2 && r.attStopped) return { kind: 'waiting', word: 'Stopped', detail: r.busyLine.replace(/^Stopped:\s*/, '') || undefined };
    if (r.attLine && r.attRank === 2) return { kind: 'stuck', detail: unprefix(r.busyLine) };
    if (r.attLine && r.attRank === 4) return { kind: 'done', detail: unprefix(r.busyLine) };
    // bot-row-opens-chat (Oleks, Dec 16: "there is nothing waiting for you from StudioLead"): rank 3 is a result to
    // review (Worked ahead, a picked task in review), not an ask. A calm word, no amber and no hand. Only rank 1 waits.
    if (r.attLine && r.attRank === 3) return { kind: 'standing', word: 'To review', detail: r.busyLine.replace(/^To review:\s*/, '') || undefined };
    if (r.attLine) return { kind: 'waiting', detail: r.busyLine };
    if (r.warn) {
      const b = busyStatus(r.busyLine);
      return b.kind === 'waiting' ? b : { kind: 'waiting', detail: r.busyLine };
    }
    return busyStatus(r.busyLine);
  }
  if (r.doneLine) return { kind: 'done', detail: unprefix(r.doneLine) };
  if (r.warn || r.status === 'needs_you') return { kind: 'waiting' };
  if (r.status === 'working') return { kind: 'working' };
  if (r.status === 'queued') return { kind: 'standing', detail: 'queued' };
  if (r.status === 'cant_run') return r.spaceCantRun ? { kind: 'standing' } : { kind: 'standing', detail: 'needs an account' };
  return { kind: 'standing', detail: r.title || undefined };
}

/** bot-row-followups (Oleks, Dec 16: PublishPrep's chat header said "Standing by" while its row said "Waiting for you"):
 *  what a bot's attention row hands to rowStatus. The sidebar row and the chat header both read it, so they can't drift.
 *  `asked` is an open ask (rank 1, not a review); `attLine` is the attention line for ranks 2–4 and a review that needs you. */
export function attentionRowInput<A extends { rank: number; line?: string; review?: unknown; needs?: { line: string } }>(
  att: A | undefined,
): { asked?: A['needs']; attLine?: string } {
  const asked = att?.rank === 1 ? att.needs : undefined;
  const attLine = att && (att.rank === 2 || att.rank === 3 || att.rank === 4 || (att.rank === 1 && att.review)) ? att.line : undefined;
  return { asked, attLine };
}

/** A bot's status from its attention row alone (ranks 1–4), in the sidebar row's words; none for ranks 5 and up. A working
 *  bot's line is Working for ranks 2–4, as listRowAttention has it for the row. `working`: what liveLineHides says.
 *  `stopped`: the rank-2 run stopped on the browser outage (amber "Stopped"). */
export function attentionStatus<A extends { rank: number; line?: string; review?: unknown; needs?: { line: string } }>(
  att: A | undefined,
  opts: { working?: boolean; stopped?: boolean } = {},
): StatusLineValue | undefined {
  if (!att || att.rank > 4 || (opts.working && att.rank !== 1)) return undefined;
  const { asked, attLine } = attentionRowInput(att);
  const busyLine = asked ? asked.line : attLine;
  if (!busyLine) return att.rank === 1 ? { kind: 'waiting' } : undefined;
  return rowStatus({ busyLine, warn: att.rank === 1, asked: !!asked, attRank: att.rank, attLine: !asked, attStopped: opts.stopped, status: att.rank === 1 ? 'needs_you' : 'available' });
}

/** The bot chat's header line. A live turn that waits on an answer or a browser step says so first; then what waits on
 *  the person (attentionStatus, the row's own words); then Working or Standing by with the bot's subtitle. */
export function headStatusLine(h: {
  waits?: false | 'question' | 'browser' | 'tools';
  working?: boolean;
  subtitle?: string;
  attention?: StatusLineValue;
}): StatusLineValue {
  if (h.waits) return { kind: 'waiting', detail: h.waits === 'tools' ? 'in Tools' : h.waits === 'browser' ? 'in the browser' : 'answer the question below' };
  if (h.attention) return h.attention;
  return h.working ? { kind: 'working', detail: h.subtitle || undefined } : { kind: 'standing', detail: h.subtitle || undefined };
}

/** A bot's line from its status alone (chat header, team cards), with an optional detail. */
export function botStatusLine(status: RowStatusInput['status'] | undefined, opts: { working?: boolean; busyLine?: string; done?: boolean } = {}): StatusLineValue {
  if (opts.busyLine) return rowStatus({ busyLine: opts.busyLine, warn: status === 'needs_you', asked: false, attLine: false, status: status ?? 'available' });
  if (status === 'needs_you') return { kind: 'waiting' };
  if (opts.working || status === 'working') return { kind: 'working' };
  if (opts.done) return { kind: 'done' };
  if (status === 'queued') return { kind: 'standing', detail: 'queued' };
  if (status === 'cant_run') return { kind: 'standing', detail: 'needs an account' };
  return { kind: 'standing' };
}

/**
 * A teammate's line on a team card, from its live mood (useKwantMoods) and its title. `detail` is that bot's own
 * attention line (cardDetail): Stuck and Done then say why, in the sidebar row's words (same unprefix).
 */
export function moodStatus(mood: string | undefined, title?: string, detail?: string): StatusLineValue {
  if (mood === 'needs_you') return { kind: 'waiting' };
  if (mood === 'working' || mood === 'thinking') return { kind: 'working' };
  const why = unprefix(detail);
  if (mood === 'finished') return why ? { kind: 'done', detail: why } : { kind: 'done' };
  if (mood === 'failed') return why ? { kind: 'stuck', detail: why } : { kind: 'stuck' };
  return { kind: 'standing', detail: title || undefined };
}

/** A bot's attention line for its team card: rank 2 (what broke) or rank 4 (what finished), as the sidebar row has it. */
export interface CardLine {
  rank: 2 | 4;
  line: string;
}

/** team-card-says-why: the attention rows (chatsTab attentionRows) cut to what a team card can say, by bot id. */
export function cardLines(rows: ReadonlyArray<{ kwant: { id: string }; rank: number; line?: string }> | undefined): Record<string, CardLine> | undefined {
  if (!rows) return undefined;
  const out: Record<string, CardLine> = {};
  for (const r of rows) if ((r.rank === 2 || r.rank === 4) && r.line) out[r.kwant.id] = { rank: r.rank, line: r.line };
  return out;
}

/** The card's detail only when it agrees with the card's word and ring: rank 2 for a failed mood, rank 4 for finished. */
export function cardDetail(mood: string | undefined, att: CardLine | undefined): string | undefined {
  if (!att) return undefined;
  if (mood === 'failed' && att.rank === 2) return att.line;
  if (mood === 'finished' && att.rank === 4) return att.line;
  return undefined;
}
