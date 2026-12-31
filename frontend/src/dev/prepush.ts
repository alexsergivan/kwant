// 0.8.0 B3: the pre-push card (Mira's design b3-fresh-eyes.md §2, Juno's contract
// fresh-eyes-audit.md §4). The server decides every state and every number; this module only
// reads the card, maps it to Mira's P0–P7, and calls the four routes.

import { personFetch } from '../auth';
import { DevModeError } from '../devMode';
import { parseFreshEyes, type FreshEyes } from './freshEyes';
import { atClock, localClock, timeText } from '../clock';

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown, max = 2000): string | null => (typeof v === 'string' && v.trim() !== '' ? v.slice(0, max) : null);
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const oneOf = <T extends string>(v: unknown, all: readonly T[], fallback: T): T => (all.includes(v as T) ? (v as T) : fallback);
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

/** The event the app re-dispatches when the stream sends `dev_prepush`. */
export const PREPUSH_EVENT = 'kwant:dev-prepush';
export const MIN_REASON = 10;
export const MAX_REASON = 2000;
/**
 * prepush-bots-fix (Oleks, Dec 14): every blocker is the bots' job. kwant runs up to this many checks per branch run
 * before it hands the push to the person (was 2 before). A card that sends `max_tries` wins.
 */
export const NEEDS_YOU_TRIES = 5;

export const PREPUSH_STATUSES = ['checking', 'clear', 'blocked', 'failed', 'overridden', 'pushed', 'retried', 'superseded'] as const;
/** `unknown`: a status this build can't read yet. Shown as a read-only grey line,
 * never dropped, so a card doesn't vanish from the thread when the server learns a new state. */
export type PrepushStatus = (typeof PREPUSH_STATUSES)[number] | 'unknown';
export const CHECK_KEYS = ['secrets', 'pkgs', 'tests', 'risk', 'review', 'semgrep', 'design', 'structure'] as const;
export type CheckKey = (typeof CHECK_KEYS)[number];
/** Rows that never count as required, whatever the server sends (prepush.rs `OPTIONAL_CHECKS`). */
export const OPTIONAL_CHECKS: readonly CheckKey[] = ['semgrep', 'design', 'structure'];
export const CHECK_STATES = ['running', 'pass', 'hit', 'error', 'not_installed'] as const;
export type CheckState = (typeof CHECK_STATES)[number];
/** `design`: 0.11 prepush-design-check, AI-design tells on the changed lines (Hallmark sloplint). Never holds a push.
 * `structure`: prepush-structure-check, new import cycles, folder loops, hubs and tangled functions the push
 * introduces (Archify's Code Analysis, and tree-sitter's parsers for Rust, Go, C#, C/C++, PHP and Ruby). Never holds a push. */
export type FindingSource = 'review' | 'gitleaks' | 'packages' | 'tamper' | 'semgrep' | 'design' | 'structure' | 'kwant';

export interface PrepushCheck {
  key: CheckKey;
  state: CheckState;
  text: string;
  required: boolean;
}

export interface PrepushFinding {
  id: string | null;
  source: FindingSource;
  severity: 'critical' | 'high' | 'medium' | 'low';
  title: string;
  file: string | null;
  line: number | null;
  detail: string | null;
  open: boolean;
}

/**
 * 0.9.7 prepush-grant: the person's press is the approval. "Ask {bot} to try again" (retry) covers the
 * bot's next push of the branch once its card comes back clear; "Push anyway" (override) covers the one
 * push of that commit. Both the card the person pressed and the card the covered push makes carry it.
 */
export interface PrepushGrant {
  kind: 'retry' | 'override';
  at: number | null;
  expires_at: number | null;
  /** When the push it covered went; null while it's still waiting. */
  used_at: number | null;
  /** The card the person pressed, when the server names it. */
  card_id: string | null;
  /** The newest card a push of the branch made while the grant waited, then the card of the push it let go. */
  next_card_id: string | null;
}

/** review-runs-elsewhere: one reviewer kwant tried for the fresh-eyes review, in order. */
export interface ReviewTry {
  name: string;
  engine: string | null;
  /** This one ran the review. */
  ran: boolean;
  /** Short plain reason it couldn't, from the server (never driver text). */
  why: string | null;
}

/**
 * prepush-bots-fix: the author's `Prepush-Answer: <finding>: <why>` trailer for a finding it says is wrong or doesn't
 * apply, with the next check's reviewer verdict (another bot, never the author). `verdict` null: not reviewed yet.
 */
export interface PrepushAnswer {
  finding: string;
  answer: string;
  /** `fix_only`: PR B's `not_answerable`, a possible secret or a package that doesn't exist: only a fix clears it. */
  verdict: 'cleared' | 'open' | 'fix_only' | null;
  /** The reviewer's one line why, when it sent one. */
  why: string | null;
  /** Who reviewed it, when the server names them. */
  by: string | null;
}

export interface PrepushCard {
  id: string;
  space_id: string | null;
  kwant_id: string;
  /** The folder the push runs in, when the server sends it (Needs you is one item per bot, folder, branch). */
  folder: string | null;
  branch: string;
  head_sha: string | null;
  status: PrepushStatus;
  tries: number;
  needs_you: boolean;
  /**
   * prepush-bots-fix: the bot owns the push (it is fixing, or kwant is re-running a check). Null on a card from before
   * the server sent it; then needs_you alone decides.
   */
  fixing: boolean | null;
  /** This check's number in the branch run, and how many kwant runs before it hands off. Null when not sent. */
  try_no: number | null;
  max_tries: number | null;
  /** The author's answers to findings and the reviewer's verdicts, oldest first. */
  answers: PrepushAnswer[];
  no_change: boolean;
  diffstat: { files: number; add: number; del: number } | null;
  /**
   * prepush-card-says-how-compared: how kwant compared the push with its base (`merge_base`, `base_tip` or `all_files`)
   * and the server's plain sentence when it couldn't use the merge base. Absent on an older server or a card without it.
   */
  compared_with?: { how?: string; note?: string };
  /**
   * What the review didn't read, when the push was too long to show the reviewer whole: how many of its files it read,
   * the first one it didn't, and whether all of those are data, lock, picture or generated files. Absent when it read
   * them all, and on an older card.
   */
  unread?: { files: number; read: number; first: string; onlyData: boolean };
  checks: PrepushCheck[];
  blockers: PrepushFinding[];
  override: { by: string | null; reason: string; at: number | null } | null;
  findings: PrepushFinding[];
  reviewer: { name: string; engine: string | null; model: string | null } | null;
  /** No reviewer here could run the fresh-eyes review (the server's `review_failed`). */
  review_failed: boolean;
  /**
   * prepush-no-history: kwant couldn't check this push at all (its git or diff unreadable), and nothing runs it again
   * on its own. The server's `couldnt_check`; false on an older server.
   */
  couldnt_check: boolean;
  /**
   * held-push-card-stays-current: the bot stopped without pushing a fix, though kwant resumed it, so the push waits for
   * the person. Absent when it didn't, or on an older server.
   */
  stopped_without_push?: boolean;
  /** The checks ran past their time limit (the inner card's `timed_out`): that commit is never checked again. */
  timed_out: boolean;
  /** Every reviewer kwant tried, when the server sends them (review-runs-elsewhere A2). */
  review_tried: ReviewTry[];
  /** Short plain reason the review couldn't run (A3), when the server sends one. */
  review_reason: string | null;
  /** no-tools-unblocks: the review ran on another engine, or with every tool blocked; `line` is the server's one Details line. */
  review_ran_on: ReviewRanOn | null;
  fresh_eyes: FreshEyes | null;
  error: string | null;
  grant: PrepushGrant | null;
  /**
   * push-anyway-says-why: why kwant's own push on the person's Push anyway didn't go, while the override still stands.
   * `retry`: the bot's push of the same commit can still go. Null when it went, never ran, or on an older server.
   */
  push_failed: PushFailed | null;
  /** On a superseded card: the newer card that replaced it. */
  superseded_by: string | null;
  created_at: number | null;
  updated_at: number | null;
}

/** push-anyway-says-why: GitHub was asked and said no (or didn't answer). */
const GITHUB_SAID = ['rejected', 'no_write', 'timeout', 'unreachable', 'other'] as const;
/** push-anyway-says-why: kwant couldn't send it at all, so the bot's own push goes on the override. */
const NOT_SENT = ['no_connection', 'no_repo', 'not_github', 'server_login'] as const;
export type PushFailedKind = (typeof GITHUB_SAID)[number] | (typeof NOT_SENT)[number];
export interface PushFailed {
  kind: PushFailedKind;
  /** kwant's plain line for the bot. */
  text: string;
  retry: boolean;
}

function pushFailed(v: unknown): PushFailed | null {
  if (!isObj(v)) return null;
  const kinds: readonly string[] = [...GITHUB_SAID, ...NOT_SENT];
  const kind = typeof v.kind === 'string' && kinds.includes(v.kind) ? (v.kind as PushFailedKind) : 'other';
  const text = str(v.text, 600);
  if (!text) return null;
  return { kind, text, retry: v.retry === true };
}

/** Whether GitHub was asked (and said no), rather than kwant not sending it at all. */
export const githubSaidNo = (f: PushFailed): boolean => (GITHUB_SAID as readonly string[]).includes(f.kind);

const SOURCES = ['review', 'gitleaks', 'packages', 'tamper', 'semgrep', 'design', 'structure', 'kwant'] as const;

function pfinding(v: unknown): PrepushFinding | null {
  if (!isObj(v)) return null;
  const title = str(v.title, 300);
  if (!title) return null;
  const line = num(v.line);
  return {
    id: str(v.id, 80),
    source: oneOf(v.source, SOURCES, 'kwant'),
    severity: oneOf(v.severity, ['critical', 'high', 'medium', 'low'] as const, 'high'),
    title,
    file: str(v.file, 400),
    line: line !== null && line > 0 ? Math.floor(line) : null,
    detail: str(v.detail, 1200),
    open: (str(v.state, 20) ?? 'open') === 'open',
  };
}

/** Where a review ran when its bot's own engine couldn't run it with tools off (no-tools-unblocks). */
export interface ReviewRanOn {
  engine: string | null;
  /** It ran on the bot's own engine with every tool blocked, not on another engine. */
  held: boolean;
  line: string;
}

function reviewRanOn(v: unknown): ReviewRanOn | null {
  if (!isObj(v)) return null;
  const line = str(v.line, 160);
  if (!line || RAW.test(line)) return null;
  return { engine: str(v.engine, 40), held: v.held === true, line };
}

function reviewTry(v: unknown): ReviewTry | null {
  if (!isObj(v)) return null;
  const name = str(v.name, 80);
  if (!name) return null;
  return { name, engine: str(v.engine, 40), ran: v.ran === true, why: str(v.why, 160) };
}

function check(v: unknown): PrepushCheck | null {
  if (!isObj(v)) return null;
  const key = CHECK_KEYS.find((k) => k === v.key);
  const state = CHECK_STATES.find((s) => s === v.state);
  const text = str(v.text, 400);
  if (!key || !state || !text) return null;
  return { key, state, text, required: v.required !== false && !OPTIONAL_CHECKS.includes(key) };
}

function diffstat(v: unknown): PrepushCard['diffstat'] {
  if (!isObj(v)) return null;
  const files = num(v.files);
  const add = num(v.add);
  const del = num(v.del);
  if (files === null || add === null || del === null || files < 0 || add < 0 || del < 0) return null;
  return { files, add, del };
}

function comparedWith(v: unknown): PrepushCard['compared_with'] {
  if (!isObj(v)) return undefined;
  const how = str(v.how, 40) ?? undefined;
  const note = str(v.note, 400) ?? undefined;
  return how || note ? { ...(how ? { how } : {}), ...(note ? { note } : {}) } : undefined;
}

/** The server's note on how the push was compared, only when it wasn't against the merge base: the normal card says nothing. */
export function comparedNote(c: PrepushCard): { how: string; note: string } | null {
  const cw = c.compared_with;
  return cw?.how && cw.how !== 'merge_base' && cw.note ? { how: cw.how, note: cw.note } : null;
}

function unreadFiles(v: unknown): PrepushCard['unread'] {
  if (!isObj(v)) return undefined;
  const files = num(v.files);
  const read = num(v.read);
  const first = str(arr(v.names)[0], 300);
  if (files === null || read === null || read < 0 || read >= files || !first) return undefined;
  return { files, read, first, onlyData: ['code', 'tests', 'docs'].every((k) => v[k] === 0) };
}

/**
 * The card's one line on files the review didn't read. `file` is drawn as code between `before` and `after`; `calm` when
 * nobody needs to read what was left out. Null when the review read everything, or didn't run.
 */
export function unreadNote(c: PrepushCard): { before: string; file: string | null; after: string; calm: boolean } | null {
  const u = c.unread;
  if (!u || c.review_failed) return null;
  const left = u.files - u.read;
  const lead = `The review read ${u.read} of ${plural(u.files, 'file')}.`;
  if (u.onlyData) return { before: `${lead} The other ${left === 1 ? 'one is a data, lock, picture or generated file' : `${left} are data, lock, picture or generated files`}.`, file: null, after: '', calm: true };
  return { before: `${lead} Not read: `, file: u.first, after: left > 1 ? ` and ${left - 1} more.` : '.', calm: false };
}

function grant(v: unknown): PrepushGrant | null {
  if (!isObj(v)) return null;
  const kind = v.kind === 'retry' || v.kind === 'override' ? v.kind : null;
  if (!kind) return null;
  return { kind, at: num(v.at), expires_at: num(v.expires_at), used_at: num(v.used_at), card_id: str(v.card_id, 120), next_card_id: str(v.next_card_id, 120) };
}

function answer(v: unknown): PrepushAnswer | null {
  if (!isObj(v)) return null;
  const finding = str(v.finding, 300) ?? str(v.title, 300);
  const text = str(v.answer, 1200);
  if (!finding || !text) return null;
  const raw = str(v.verdict, 20)?.toLowerCase() ?? null;
  const verdict = raw === 'cleared' || raw === 'clear' || raw === 'accepted' ? 'cleared' : raw === 'open' || raw === 'still_open' || raw === 'rejected' ? 'open' : raw === 'not_answerable' ? 'fix_only' : null;
  const by = isObj(v.reviewer) ? str(v.reviewer.name, 80) : str(v.reviewer, 80) ?? str(v.by, 80);
  return { finding, answer: text, verdict, why: str(v.why, 400) ?? str(v.reason, 400), by };
}

const posInt = (v: unknown): number | null => {
  const n = num(v);
  return n !== null && n >= 1 ? Math.floor(n) : null;
};

/** One card from the server, or null when it isn't one we can show honestly. */
export function parsePrepush(raw: unknown): PrepushCard | null {
  if (!isObj(raw)) return null;
  const id = str(raw.id, 120);
  const kwant = str(raw.kwant_id, 120);
  const branch = str(raw.branch, 200);
  const known = PREPUSH_STATUSES.find((s) => s === raw.status);
  // A status string we don't know yet still names a real card: keep it, read-only (Ada Later 2).
  const status: PrepushStatus | null = known ?? (str(raw.status, 40) ? 'unknown' : null);
  if (!id || !kwant || !branch || !status) return null;
  const rawChecks = arr(raw.checks);
  const checks = rawChecks.map(check).filter((c): c is PrepushCheck => !!c);
  // A row we can't read would be a check we'd silently drop: refuse the card instead.
  if (checks.length !== rawChecks.length) return null;
  const inner = isObj(raw.card) ? raw.card : null;
  const ov = isObj(raw.override) ? raw.override : null;
  const rv = inner && isObj(inner.reviewer) ? inner.reviewer : null;
  const tries = num(raw.tries);
  // prepush-bots-fix: Kit's PR B fields, on the card or inside its card_json; an old card has none of them.
  const pick = (k: string): unknown => (k in raw ? raw[k] : inner ? inner[k] : undefined);
  const fixing = typeof pick('fixing') === 'boolean' ? (pick('fixing') as boolean) : null;
  const held = status === 'blocked' || status === 'failed';
  const compared = comparedWith(pick('compared_with'));
  const unread = unreadFiles(pick('unread'));
  return {
    id,
    space_id: str(raw.space_id, 120),
    kwant_id: kwant,
    folder: str(raw.folder, 400),
    branch,
    head_sha: str(raw.head_sha, 64),
    status,
    tries: tries !== null && tries >= 1 ? Math.floor(tries) : 1,
    // While the bot owns the push it never needs the person (no Needs you, no Inbox), whatever else the card says.
    needs_you: raw.needs_you === true && held && fixing !== true,
    fixing: held ? fixing : fixing === null ? null : false,
    try_no: posInt(pick('try')),
    max_tries: posInt(pick('max_tries')),
    answers: arr(pick('answers')).map(answer).filter((a): a is PrepushAnswer => !!a).slice(0, 20),
    no_change: raw.no_change === true,
    diffstat: diffstat(raw.diffstat),
    ...(compared ? { compared_with: compared } : {}),
    ...(unread ? { unread } : {}),
    checks,
    blockers: arr(raw.blockers).map(pfinding).filter((f): f is PrepushFinding => !!f),
    override: ov ? { by: str(ov.by, 80), reason: str(ov.reason, MAX_REASON) ?? '', at: num(ov.at) } : null,
    findings: inner ? arr(inner.findings).map(pfinding).filter((f): f is PrepushFinding => !!f) : [],
    reviewer: rv && str(rv.name, 80) ? { name: str(rv.name, 80)!, engine: str(rv.engine, 40), model: str(rv.model, 80) } : null,
    review_failed: inner?.review_failed === true,
    couldnt_check: raw.couldnt_check === true,
    ...(raw.stopped_without_push === true && held ? { stopped_without_push: true } : {}),
    timed_out: inner?.timed_out === true,
    review_tried: inner ? arr(inner.review_tried).map(reviewTry).filter((t): t is ReviewTry => !!t) : [],
    review_reason: inner ? noRerunAsk(str(inner.review_reason, 160)) : null,
    review_ran_on: inner ? reviewRanOn(inner.review_ran_on) : null,
    fresh_eyes: inner ? parseFreshEyes(inner.fresh_eyes) : null,
    error: inner ? str(inner.error, 400) : null,
    grant: grant(raw.grant),
    push_failed: status === 'overridden' ? pushFailed(raw.push_failed) : null,
    superseded_by: status === 'superseded' ? str(raw.superseded_by, 120) : null,
    created_at: num(raw.created_at),
    updated_at: num(raw.updated_at),
  };
}

export function parsePrepushList(raw: unknown): PrepushCard[] {
  const list = isObj(raw) ? arr(raw.cards) : arr(raw);
  return list.map(parsePrepush).filter((c): c is PrepushCard => !!c);
}

// ---------------------------------------------------------------------------------------------
// Mira's phases

export type Phase =
  | 'P0' // nothing to push
  | 'P1' // running
  | 'P2' // all clear
  | 'P3' // blocked on findings, the bot is fixing them (prepush-bots-fix: always, until kwant hands off)
  | 'P4' // needs you: only after kwant handed the push off
  | 'P6' // let go anyway (overridden: the push hasn't gone yet; pushed: its one push went)
  | 'P7' // a check couldn't run (failed, or blocked with nothing to fix), before needs_you: kwant re-runs it itself
  | 'RT' // the person asked for a re-check (retried)
  | 'SS' // superseded: a newer push of the branch replaced it
  | 'UN'; // a status this build can't read yet: a read-only line

export function phaseOf(c: PrepushCard): Phase {
  switch (c.status) {
    case 'checking':
      return 'P1';
    case 'clear':
      return c.no_change ? 'P0' : 'P2';
    case 'blocked':
      // review-runs-elsewhere B1: a card held only by a check that couldn't run (an old card's failed
      // review, before the server says `failed`) has nothing for the bot to fix, so it is P7, never P3.
      return c.needs_you ? 'P4' : nothingToFix(c) ? 'P7' : 'P3';
    case 'failed':
      return c.needs_you ? 'P4' : 'P7';
    case 'overridden':
    case 'pushed':
      return 'P6';
    case 'retried':
      return 'RT';
    case 'superseded':
      return 'SS';
    case 'unknown':
      return 'UN';
  }
}

/**
 * Phases where "Push anyway…" is offered: the server only takes an override on blocked or failed. It is the person's
 * quiet override, never what the card asks for (prepush-bots-fix). There is no "try again": kwant does that itself.
 */
export const canOverride = (c: PrepushCard): boolean => c.status === 'blocked' || c.status === 'failed';

/**
 * The fresh-eyes review couldn't run (no reviewer here could take it). The server's `review_failed`;
 * a card without it counts the review row's "error" with a reviewer named and a review blocker.
 */
export const reviewCouldntRun = (c: PrepushCard): boolean =>
  // A strip HoldCard (askHere's holdChoices) carries only id, branch and status: no reviewer, rows or blockers.
  !!c.review_failed || (!!c.reviewer && (c.checks ?? []).some((k) => k.key === 'review' && k.state === 'error') && (c.blockers ?? []).some((b) => b.source === 'review'));

/** Open findings that hold the push. The server's `blockers` list; counted, never computed further. */
export const openCount = (c: PrepushCard): number => {
  // "kwant couldn't check" and "the review didn't finish" hold the push too, but they aren't findings.
  const reviewFailed = reviewCouldntRun(c) || (c.checks ?? []).some((k) => k.key === 'review' && k.state === 'error');
  return (c.blockers ?? []).filter((b) => b.source !== 'kwant' && !(reviewFailed && b.source === 'review')).length;
};

/** The findings that hold the push, as `openCount` counts them: one line each on the card. */
export const openFindings = (c: PrepushCard): PrepushFinding[] => {
  const reviewFailed = reviewCouldntRun(c) || (c.checks ?? []).some((k) => k.key === 'review' && k.state === 'error');
  return (c.blockers ?? []).filter((b) => b.source !== 'kwant' && !(reviewFailed && b.source === 'review'));
};

const norm = (s: string) => s.trim().toLowerCase().replace(/\s+/g, ' ');
/** The newest answer the author gave to this finding (matched by title), or null. */
export const answerFor = (c: PrepushCard, f: PrepushFinding): PrepushAnswer | null => {
  for (let i = c.answers.length - 1; i >= 0; i--) if (norm(c.answers[i].finding) === norm(f.title)) return c.answers[i];
  return null;
};
/** Answers to findings that no longer hold the push (the reviewer cleared them, or the fix did): shown once, below. */
export const settledAnswers = (c: PrepushCard): PrepushAnswer[] => {
  const open = new Set(openFindings(c).map((f) => norm(f.title)));
  const seen = new Set<string>();
  const out: PrepushAnswer[] = [];
  for (let i = c.answers.length - 1; i >= 0; i--) {
    const k = norm(c.answers[i].finding);
    if (open.has(k) || seen.has(k)) continue;
    seen.add(k);
    out.unshift(c.answers[i]);
  }
  return out;
};

/** The bot owns the push: it is fixing, or kwant is re-running a check that couldn't run (P3, P7). */
export const botOwns = (c: PrepushCard): boolean => {
  const p = phaseOf(c);
  return p === 'P3' || p === 'P7';
};

/**
 * prepush-bots-fix: older servers end the review's reason with "…, then run the checks again." kwant re-runs it by
 * itself now and the card has no such button, so that clause is dropped; the rest (a sign-in to fix) stays.
 */
export function noRerunAsk(r: string | null): string | null {
  if (!r) return r;
  const out = r.replace(/,?\s*(and |then )*run the checks again\.?\s*$/i, '.').replace(/\.\.$/, '.');
  return out === '.' ? null : out;
}

/** "check 2 of 5": this check's number in the branch run. Without the server's limit (an old card), only the number. */
export function checkOf(c: PrepushCard): string {
  const n = c.try_no ?? c.tries;
  const max = c.max_tries ?? (c.fixing === null ? null : NEEDS_YOU_TRIES);
  return max !== null && max >= n ? `check ${n} of ${max}` : `check ${n}`;
}

/** P3's lead: "<bot> is fixing it · check 2 of 5". */
export const fixingLine = (c: PrepushCard, bot: string): string => `${bot} is fixing it · ${checkOf(c)}`;

/** The reviewer's why, named once: PR B's `why` already opens with the reviewer ("Rex didn't raise it again."). */
export function whyLine(a: PrepushAnswer): string {
  if (!a.why) return '';
  if (!a.by || a.why.toLowerCase().startsWith(a.by.toLowerCase())) return a.why;
  return `${a.by}: ${a.why}`;
}

/** What a reviewer verdict on an answer reads as. */
export function verdictWords(a: PrepushAnswer): { tone: 'ok' | 'bad' | 'plain'; text: string } {
  if (a.verdict === 'cleared') return { tone: 'ok', text: 'Cleared' };
  if (a.verdict === 'open') return { tone: 'bad', text: 'Still open' };
  if (a.verdict === 'fix_only') return { tone: 'bad', text: 'Only a fix clears this' };
  return { tone: 'plain', text: 'Next check reviews it' };
}

/** Held, but not by anything the bot could fix: only a check kwant couldn't run holds it. */
// A HoldCard without its blockers list isn't known to have nothing to fix (a blocked one stays P3 for the strip).
export const nothingToFix = (c: PrepushCard): boolean => Array.isArray(c.blockers) && openCount(c) === 0;

export type ChipTone = 'plain' | 'ok' | 'bad' | 'warn';
export interface StatusChip {
  tone: ChipTone;
  text: string;
  led: 'run' | null;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/**
 * chip-says-pushed-only-when-pushed: `overridden` means the person let the push go, not that it went, so the chip
 * follows the card's own story step and says "Pushed" only for `pushed`. Without a story the card reads its own step
 * (it can't see an approval then), and any step it doesn't know reads as not pushed yet.
 */
function letGoChip(c: PrepushCard, story: Story | null): StatusChip {
  const plain = (text: string): StatusChip => ({ tone: 'plain', text, led: null });
  if (c.status === 'pushed') return plain('Pushed');
  // The step doesn't depend on the bot's name
  const step = (story ?? storyOf(c, [c], ''))?.step;
  if (step === 'asks') return { tone: 'warn', text: 'Needs you', led: null };
  // A push GitHub didn't answer in time may have gone, also after the 2 hours ran out: claim neither
  if (c.push_failed?.kind === 'timeout') return plain('Maybe pushed');
  return plain(step === 'not_pushed' || step === 'expired' ? 'Not pushed' : 'Not pushed yet');
}

export function statusChip(c: PrepushCard, story: Story | null = null): StatusChip | null {
  switch (phaseOf(c)) {
    case 'P0':
      return null;
    case 'P1':
      // The server marks every row running until the check settles, so there's no partial count.
      return { tone: 'plain', text: 'Checking', led: 'run' };
    case 'P2':
      return { tone: 'ok', text: 'Clear', led: null };
    case 'P3':
      // prepush-bots-fix: the bot's job, so calm: no red, no amber.
      return { tone: 'plain', text: 'Fixing', led: 'run' };
    case 'P4':
      return { tone: 'warn', text: 'Needs you', led: null };
    case 'P6':
      return letGoChip(c, story);
    case 'P7':
      return c.fixing === true ? { tone: 'plain', text: 'Checking again', led: 'run' } : { tone: 'plain', text: "Couldn't check", led: null };
    case 'RT':
      return { tone: 'plain', text: 'Checking again', led: null };
    case 'SS':
    case 'UN':
      return null;
  }
}

// ---------------------------------------------------------------------------------------------
// Rows

export const CHECK_NAME: Record<CheckKey, string> = {
  secrets: 'Secrets',
  pkgs: 'New packages',
  tests: 'Tests',
  risk: 'Risk rules',
  review: 'Fresh-eyes review',
  semgrep: 'Code patterns',
  design: 'Screen design',
  structure: 'Code structure',
};

/** Mira's tool line. The review row names the reviewer when the card has one. */
export function toolLine(key: CheckKey, c: PrepushCard): string {
  switch (key) {
    case 'secrets':
      return 'gitleaks';
    case 'pkgs':
      return 'package registry';
    case 'tests':
      return 'tamper check';
    case 'risk':
      return 'built-in rules';
    case 'review':
      return c.reviewer ? (c.reviewer.engine ? `${c.reviewer.name} on ${c.reviewer.engine}` : c.reviewer.name) : 'another bot';
    case 'semgrep':
      return 'semgrep · optional';
    case 'design':
      return 'Hallmark sloplint · optional';
    case 'structure':
      return 'Archify, tree-sitter · optional';
  }
}

/** Short tool names for the folded "N checks passed · …" row on phone. */
export const FOLD_TOOL: Record<CheckKey, string> = {
  secrets: 'gitleaks',
  pkgs: 'registry',
  tests: 'tamper',
  risk: 'rules',
  review: 'review',
  semgrep: 'semgrep',
  design: 'design',
  structure: 'structure',
};

/** The visually hidden word next to each LED (colour is never the only signal). */
export const STATE_WORD: Record<CheckState, string> = {
  pass: 'passed',
  hit: 'found a problem',
  running: 'running',
  error: 'could not run',
  not_installed: 'not installed',
};

export const STATE_LED: Record<CheckState, 'ok' | 'bad' | 'run' | 'off'> = {
  pass: 'ok',
  hit: 'bad',
  running: 'run',
  error: 'off',
  not_installed: 'off',
};

const ROW_SOURCES: Record<CheckKey, FindingSource[]> = {
  secrets: ['gitleaks'],
  pkgs: ['packages'],
  tests: ['tamper'],
  risk: [],
  review: ['review'],
  semgrep: ['semgrep'],
  design: ['design'],
  structure: ['structure'],
};

/**
 * Whether a row that found something holds the push. The server's `blockers` list decides (contract
 * §4.3 "blocks?"): risk never blocks on its own, and a tamper or review hit blocks only when a finding
 * behind it is in `blockers`. Semgrep, design and structure are optional and never are, so their rows stay soft.
 */
export function rowBlocks(c: PrepushCard, key: CheckKey): boolean {
  const src = ROW_SOURCES[key];
  if (src.length === 0) return false;
  return c.blockers.some((b) => src.includes(b.source));
}

/** What "Show" opens on a row that found something: the open findings behind it, from the card. */
export function rowFindings(c: PrepushCard, key: CheckKey): PrepushFinding[] {
  const src = ROW_SOURCES[key];
  if (src.length === 0) return [];
  const fromFindings = c.findings.filter((f) => f.open && src.includes(f.source));
  if (fromFindings.length > 0) return fromFindings;
  return c.blockers.filter((f) => src.includes(f.source));
}

const sameFinding = (a: PrepushFinding, b: PrepushFinding): boolean =>
  a.source === b.source && a.title === b.title && a.file === b.file && a.line === b.line;

/**
 * prepush-last-try F: whether one finding behind a row holds the push. It does when the server lists it
 * in `blockers` (same source, title, file and line), or when it is open and critical or high, which is
 * what the review row's "N findings to fix" counts (prepush.rs). Risk never holds a push, and neither does
 * an optional check: a semgrep finding (even an ERROR, sent as high), a design tell or a structure finding is only ever noted.
 */
export function findingHolds(c: PrepushCard, key: CheckKey, f: PrepushFinding): boolean {
  // Risk never holds a push, and an optional check's finding is only ever noted (prepush.rs `blockers`)
  if (key === 'risk' || OPTIONAL_CHECKS.includes(key)) return false;
  return c.blockers.some((b) => sameFinding(b, f)) || (f.open && (f.severity === 'critical' || f.severity === 'high'));
}

/** What Show lists, split: the findings that hold the push first, then the ones only noted. Order kept. */
export function rowFindingGroups(c: PrepushCard, key: CheckKey): { holds: PrepushFinding[]; noted: PrepushFinding[] } {
  const all = rowFindings(c, key);
  const holds = all.filter((f) => findingHolds(c, key, f));
  return { holds, noted: all.filter((f) => !holds.includes(f)) };
}

/** Rows folded into one on phone (P3–P6): passing rows only; findings always show. */
export function foldable(c: PrepushCard): boolean {
  const p = phaseOf(c);
  return p === 'P3' || p === 'P4' || p === 'P6' || p === 'P7';
}

export function passedRows(c: PrepushCard): PrepushCheck[] {
  return c.checks.filter((k) => k.state === 'pass');
}

export function foldLine(c: PrepushCard): string {
  const passed = passedRows(c);
  return [`${plural(passed.length, 'check')} passed`, ...passed.map((k) => FOLD_TOOL[k.key])].join(' · ');
}

/** Required rows that passed: what P2b's "after N checks passed" counts. Server states only. */
export const requiredPassed = (c: PrepushCard): number => c.checks.filter((k) => k.required && k.state === 'pass').length;

// ---------------------------------------------------------------------------------------------
// Copy

export function hhmm(ms: number | null): string | null {
  if (ms === null) return null;
  return timeText(ms);
}

/**
 * prepush-no-history M1/M2 (Mira's copy.md): the footer of a push kwant couldn't check. Nothing checks it again on its
 * own; the bot's same push 10 minutes or more after the card does, unless the checks ran past their time limit.
 * No "push it anyway": the "Push anyway…" button is beside it.
 */
function couldntCheckLine(c: PrepushCard, bot: string): string {
  return c.timed_out
    ? `The checks ran past their time limit, so kwant couldn’t check this push, and it won’t check this commit again. There’s nothing for ${bot} to fix.`
    : `kwant couldn’t check this push, and nothing checks it again on its own. There’s nothing for ${bot} to fix; the lines above say what held it. Ask ${bot} to run the same push again (10 minutes or more after this card) and kwant checks it again.`;
}

export function footer(c: PrepushCard, bot: string): string {
  switch (phaseOf(c)) {
    case 'P0':
      return `Nothing to check: ${c.branch} has no new commits. Nothing was pushed.`;
    case 'P1':
      return 'The push waits until these finish. Usually under a minute; the review takes longest.';
    case 'P2':
      return `All clear. ${bot} can push now.`;
    case 'P3':
      return `The push waits. When ${bot} pushes the fix, every check runs again. Nothing for you to do.`;
    case 'P4':
      // prepush-no-history M1 (Mira's copy.md): no bot tried anything on a push kwant couldn't check, so it says who
      // starts the re-check instead of "the bots stopped trying".
      if (c.couldnt_check) return couldntCheckLine(c, bot);
      // held-push-card-stays-current: nobody is on it, so it says how to get it going again. It never asks for the override.
      if (c.stopped_without_push) return `The push waits for you: tell ${bot} here to fix it and push again. It’s also in your Inbox.`;
      // prepush-bots-fix: only after kwant handed it off. No "try again": the lines above say what is stuck.
      return `The bots stopped trying, so the push is waiting for you. It’s also in your Inbox.`;
    case 'P6':
      return '';
    case 'P7':
      // B1: say what holds it, and that it isn't the bot's to fix (Oleks, Dec 7).
      // prepush-bots-fix: kwant runs it again by itself (PR B step 4); the person has nothing to press.
      // prepush-no-history (Oleks, Dec 17: "seems like nothing happens"): a push kwant couldn't check at all is never
      // re-run on its own, so it never promises that. The server sends it as needs_you (P4); M2: same words here.
      if (c.couldnt_check) return couldntCheckLine(c, bot);
      return reviewCouldntRun(c)
        ? `The fresh-eyes review couldn't run yet. There's nothing for ${bot} to fix. kwant runs it again by itself. Nothing for you to do.`
        : "A check couldn't run yet. kwant runs it again by itself. Nothing for you to do.";
    case 'RT':
      return nothingToFix(c) ? 'You asked for the checks to run again.' : `You asked ${bot} to fix this and push again.`;
    case 'SS':
      return `Replaced by a newer push of ${c.branch}.`;
    case 'UN':
      return `This version of the app can't show where the check of ${c.branch} is yet. Update the app to see it.`;
  }
}

export function needsYouLead(c: PrepushCard, bot: string): string {
  if (c.stopped_without_push) return `${bot} stopped without pushing a fix.`;
  const n = openCount(c);
  const t = c.try_no ?? c.tries;
  if (n === 0)
    return `${bot}'s push couldn't be checked after ${plural(t, 'check')}.`;
  return `${bot} couldn’t clear ${plural(Math.max(n, 1), 'finding')} after ${plural(t, 'check')}.`;
}

/** P2b's line around the branch, which the card renders as code (Mira Later 6). */
export function clearedParts(c: PrepushCard, now: number = Date.now()): { before: string; branch: string; after: string } {
  const at = c.updated_at === null ? null : localClock(c.updated_at, now);
  return { before: 'Cleared to push ', branch: c.branch, after: ` after ${plural(requiredPassed(c), 'check')} passed${at ? ` · ${at}` : ''}` };
}

export function clearedLine(c: PrepushCard): string {
  const p = clearedParts(c);
  return `${p.before}${p.branch}${p.after}`;
}

// The override's first sentence on its own: what the person did, with no promise about the next push.
export function overriddenHead(c: PrepushCard, now: number = Date.now()): string {
  const at = atClock(c.override?.at ?? null, now);
  return `You let this push go${at ? ` ${at}` : ''} with ${plural(openCount(c), 'finding')} open.`;
}

export function overriddenLine(c: PrepushCard, bot: string): string {
  const head = overriddenHead(c);
  // Mira FIX 2: with a grant, the press was the OK, and the card says so.
  if (c.grant) return `${head} That was your OK: ${bot}'s push of this commit goes without asking you.`;
  return `${head} It covers this commit only.`;
}

export function inboxLine(c: PrepushCard, bot: string): string {
  const n = openCount(c);
  if (n === 0) return `${bot}'s push is waiting for you: the checks couldn't run`;
  return `${bot}'s push is waiting for you: ${plural(n, 'finding')} open`;
}

/**
 * push-anyway-says-why: what the person reads on the card when kwant's own push didn't go (Mira words it).
 * GitHub said no: what it said, and whose job the next step is. Not sent: why, and that the bot can push it itself.
 */
export function pushFailedLine(f: PushFailed, c: PrepushCard, bot: string): string {
  switch (f.kind) {
    case 'rejected':
      return `GitHub turned the push down: ${c.branch} on GitHub has commits this one doesn't. ${bot} needs to rebase onto them or push to a new branch, and that push is checked again.`;
    case 'no_write':
      return `The push didn't go: the GitHub connection can't write to this repo. Give its token Contents: write in GitHub, then tell ${bot} to push it again.`;
    case 'timeout':
      return `GitHub didn't answer the push in time, so it may or may not have gone. ${bot} checks GitHub first and pushes again only if it's needed.`;
    case 'unreachable':
      return `The push didn't go: GitHub couldn't be reached. ${bot} can push it again in a few minutes.`;
    case 'other':
      return `The push didn't go: GitHub didn't take it and gave no clear reason. ${bot} looks into it before it pushes again.`;
    case 'no_connection':
      return `It couldn't be pushed for you: ${bot} has no GitHub connection. ${bot} can push it itself now.`;
    case 'no_repo':
      return `It couldn't be pushed for you: the repo's git couldn't be read. ${bot} can push it itself now.`;
    case 'not_github':
      return `It couldn't be pushed for you: the repo's push address isn't an https github.com one. ${bot} can push it itself now.`;
    case 'server_login':
      return `${bot} can push it now, with this server's own GitHub sign-in.`;
  }
}

/**
 * prepush-friction d: `c` is the card the override answered with; `pushed` means kwant sent it already.
 * push-anyway-says-why: when kwant's push didn't go, the bot hears why and what to do instead, and is never told to run
 * a push again that can't go.
 */
export function overrideMessage(c: PrepushCard): string {
  const head = `I let your push of ${c.branch} go anyway, for this commit only`;
  if (c.status === 'pushed') return `${head}, and it was pushed for you. Don't push it again; carry on from there.`;
  const f = c.push_failed;
  if (!f) return `${head}. That was my OK, so run the same push again without asking me.`;
  if (!githubSaidNo(f)) return `${head}. ${f.text} That was my OK, so run the same push again yourself without asking me.`;
  if (f.kind === 'rejected')
    return `${head}, but GitHub turned that push down: ${c.branch} on GitHub has commits yours doesn't have, so the same push can't go. Fetch and rebase onto ${c.branch}, or push to a new branch; the new commit is checked again before it goes.`;
  // Mira F4: one line per kind; the server's text for the bot stays on the card JSON, not quoted here
  if (f.kind === 'no_write')
    return `${head}, but nothing was pushed: the GitHub connection can't write to this repo. Its token needs Contents: write in GitHub first, so don't push it again until I say that's done.`;
  if (f.kind === 'unreachable')
    return `${head}, but nothing was pushed: GitHub couldn't be reached. My OK still stands for this commit, so try the same push again in a few minutes without asking me.`;
  if (f.kind === 'timeout')
    return `${head}, but GitHub took too long to answer, so it isn't clear whether ${c.branch} got there. Fetch and check first; if it isn't there, my OK still stands, so push the same commit again without asking me.`;
  return `${head}, but nothing was pushed: GitHub didn't take it and gave no clear reason. Don't run the same push again; find out why first and tell me.`;
}

/** Characters as the server counts them (code points, not UTF-16 units: Ada Later 6). */
export const reasonLength = (s: string): number => [...s.trim()].length;
export const reasonOk = (s: string): boolean => reasonLength(s) >= MIN_REASON && reasonLength(s) <= MAX_REASON;

/** The card changed but the chat message to the bot didn't go (Ada Later 7). */
export const messageNotSent = (bot: string): string => `Done, but the message to ${bot} didn't send. Tell ${bot} in the chat.`;
/** errors-once IR-03: the same, when the card has its own "Send again" (the button is the way, not a sentence). */
export const notSentLine = (bot: string): string => `Done, but the message to ${bot} didn’t send.`;

// ---------------------------------------------------------------------------------------------
// After the press (0.9.7 prepush-grant): one story from the person's press to the push

/** The cards of one push target: the same bot, folder (when the server sends it) and branch. */
export const branchKey = (c: PrepushCard): string => JSON.stringify([c.space_id ?? '', c.kwant_id, c.folder ?? '', c.branch]);

/** Whether the person pressed this card (retry, override) and the press still tells a story. */
export const pressed = (c: PrepushCard): boolean => c.status === 'retried' || c.status === 'overridden' || c.status === 'pushed';

/**
 * The card the bot's next push made after the person pressed `c`: named by the grant's `card_id` when
 * the server sends it, otherwise the newest later card of the same push target. Null while the bot is
 * still fixing. An override's push goes on the same card, so it has none.
 */
export function followUp(c: PrepushCard, cards: PrepushCard[]): PrepushCard | null {
  if (c.status !== 'retried') return null;
  const named = c.grant?.next_card_id ? cards.find((x) => x.id === c.grant!.next_card_id && x.id !== c.id) : undefined;
  if (named) return named;
  const key = branchKey(c);
  const after = c.grant?.at ?? c.updated_at ?? c.created_at ?? 0;
  const later = cards
    .filter((x) => x.id !== c.id && branchKey(x) === key)
    .filter((x) => (x.grant?.card_id ? x.grant.card_id === c.id : (x.created_at ?? 0) >= after))
    .sort((a, b) => (b.created_at ?? 0) - (a.created_at ?? 0));
  return later[0] ?? null;
}

/** The card a follow-up card came from, for its "after your retry" line. */
export function pressedBefore(c: PrepushCard, cards: PrepushCard[]): PrepushCard | null {
  if (pressed(c)) return null;
  return cards.find((x) => x.status === 'retried' && followUp(x, cards)?.id === c.id) ?? null;
}

/** An approval still waiting for this push (production floor, payment): the card links to it. */
export interface PushApproval {
  id: string;
  /** Why this push asks (the floor's why, or the payment reason); null when neither says. */
  reason: string | null;
  /** The floor card offers Always allow for this kind of push, so "always ask" isn't true of it. Left out when it doesn't. */
  always?: true;
}

export type StoryStep =
  | 'fixing' // retry: the bot hasn't pushed again yet
  | 'checking' // its new push is being checked
  | 'pushing' // clear (or overridden): the push goes now, no card asks
  | 'asks' // a floor or payment approval still has to be answered
  | 'pushed' // the push went
  | 'blocked' // the new push was blocked again
  | 'not_pushed' // push-anyway-says-why: kwant pushed it on the override and GitHub said no
  | 'expired' // the grant's window ran out before the push it covered
  | 'replaced'; // a newer push replaced this one before it went

export interface Story {
  step: StoryStep;
  /** The first line: what the person did, and what it lets happen. */
  lead: string;
  /** Where it is now. */
  now: string;
  /** The new card, to link to (retry only). */
  next: PrepushCard | null;
  /** When `step` is 'pushed'. */
  at: number | null;
  approval: PushApproval | null;
}

const usedAt = (...cs: (PrepushCard | null)[]): number | null => {
  for (const c of cs) if (c?.grant?.used_at) return c.grant.used_at;
  return null;
};

/**
 * What the card says after the person pressed it, and how it follows the bot's new push live.
 * Retry: fixing → checking the new push → Pushed · HH:MM, or blocked again. Override: pushing → Pushed.
 * `now` is the clock (ms), so a retry window that ran out says so instead of "fixing" for ever.
 */
export function storyOf(c: PrepushCard, cards: PrepushCard[], bot: string, approval: PushApproval | null = null, now = Date.now()): Story | null {
  if (!pressed(c)) return null;
  const covered = !!c.grant;
  if (c.status === 'overridden' || c.status === 'pushed') {
    const at = c.status === 'pushed' ? (usedAt(c) ?? c.updated_at) : null;
    // One source for the override's first line: the card renders it as the lead (Mira FIX 2).
    const lead = overriddenLine(c, bot);
    if (at !== null || c.status === 'pushed') return { step: 'pushed', lead, now: pushedLine(at, now), next: null, at, approval: null };
    const exp = c.grant?.expires_at ?? null;
    if (c.grant && c.grant.used_at === null && exp !== null && now >= exp)
      // Ada (Nov 13), Mira's FIX 7 rule: in an expired step the lead drops its promise.
      return { step: 'expired', lead: overriddenHead(c), now: `${bot} didn't push within 2 hours, so your OK ran out. Its push asks you as usual.`, next: null, at: null, approval: null };
    // Round 3: while a floor or payment approval waits, the lead promises nothing (same rule as expired).
    if (approval) return { step: 'asks', lead: overriddenHead(c), now: asksLine(bot, approval), next: null, at: null, approval };
    // push-anyway-says-why: kwant's own push didn't go; the card says why. When the same push can't go, the lead drops
    // its promise (Mira FIX 7 rule).
    const f = c.push_failed;
    // Mira F1: a timeout may have gone, so it stays on the calm step
    if (f && githubSaidNo(f) && f.kind !== 'timeout')
      return { step: 'not_pushed', lead: f.retry ? lead : overriddenHead(c), now: pushFailedLine(f, c, bot), next: null, at: null, approval: null };
    if (f) return { step: 'pushing', lead, now: pushFailedLine(f, c, bot), next: null, at: null, approval: null };
    return { step: 'pushing', lead, now: `${bot} can push it now.`, next: null, at: null, approval: null };
  }
  // retried
  // B1: a retry of a card nothing had to be fixed on is "run the checks again", never "fix this".
  const again = nothingToFix(c);
  const asked = again ? 'You asked for the checks to run again.' : `You asked ${bot} to fix this and push again.`;
  // Mira design check (Dec 7) FIX 1: say why the checks wait on the bot.
  const lead = again
    ? covered
      ? `${asked} They run when ${bot} pushes ${c.branch} again, and once they pass the push goes without asking you.`
      : `${asked} They run from try 1 when ${bot} pushes ${c.branch} again.`
    : covered
      ? `${asked} That was your OK: once the checks pass, its next push of ${c.branch} goes without asking you.`
      : `${asked} Its next push of ${c.branch} is checked from try 1.`;
  const next = followUp(c, cards);
  const at = usedAt(next, c);
  const base = { lead, next, approval: null, at: null };
  if (at !== null) return { ...base, step: 'pushed', now: pushedLine(at, now), at };
  // The lead says only what the person did once its promise no longer holds (Mira FIX 7, Ada round 3).
  const plain = asked;
  const exp = c.grant?.expires_at ?? null;
  const blockedNext = next !== null && (next.status === 'blocked' || next.status === 'failed');
  // Round 3 (Rigel QA 5): an unused grant past its window has run out, even when a later push made a card
  // (that push asked as usual). A blocked follow-up still says "Blocked again": that card needs the person anyway.
  if (covered && c.grant!.used_at === null && exp !== null && now >= exp && !blockedNext)
    return {
      ...base,
      lead: plain,
      step: 'expired',
      now: `No fixed push came within 2 hours, so your OK ran out. ${bot}'s next push asks you as usual.`,
      approval,
    };
  // Round 3 (Rigel QA 4): a production-floor push makes no pre-push card, so the floor's own approval is
  // the only sign of it. Show it while the card would otherwise still say "fixing" or "checking".
  if (approval && (!next || next.status === 'checking' || next.status === 'clear'))
    return { ...base, lead: plain, step: 'asks', now: asksLine(bot, approval), approval };
  if (!next) return { ...base, step: 'fixing', now: nothingToFix(c) ? `Waiting for ${bot} to push again…` : `${bot} is fixing it…` };
  switch (next.status) {
    case 'checking':
      return { ...base, step: 'checking', now: `Checking ${bot}'s new push…` };
    case 'clear':
      return { ...base, step: 'pushing', now: `The checks passed. ${bot} is pushing…` };
    case 'blocked':
    case 'failed': {
      const n = openCount(next);
      const what = n === 0 ? "a check couldn't run" : plural(n, 'finding');
      return { ...base, step: 'blocked', now: `Blocked again: ${what}. Nothing was pushed.` };
    }
    case 'superseded':
      // Round 3: link the live end of the chain, not a card that is itself "Replaced".
      return { ...base, next: liveCard(next, cards), step: 'replaced', now: `${bot} pushed again, so a newer check replaced this one.` };
    default:
      return { ...base, step: 'checking', now: `Checking ${bot}'s new push…` };
  }
}

/**
 * The live card at the end of a superseded chain: follows `superseded_by` at most 10 hops and stops on a
 * cycle or a card the list doesn't have, returning the last card it reached.
 */
export function liveCard(c: PrepushCard, cards: PrepushCard[]): PrepushCard {
  const seen = new Set<string>([c.id]);
  let cur = c;
  for (let i = 0; i < 10 && cur.superseded_by; i++) {
    const nx = cards.find((x) => x.id === cur.superseded_by);
    if (!nx || seen.has(nx.id)) break;
    seen.add(nx.id);
    cur = nx;
  }
  return cur;
}

/** "Pushed · 8:15 PM" today, "Pushed · Nov 10, 8:15 PM" on another day (roadmap 19d). */
export const pushedLine = (at: number | null, now: number = Date.now()): string => {
  const t = at === null ? null : localClock(at, now);
  return t ? `Pushed · ${t}` : 'Pushed';
};
/**
 * Mira FIX 3: "still" and "always ask" say the press covered the usual OK, not this kind. "Always ask" only where it's
 * true (a payment, a strict or customer turn, an older server): an approval with Always allow leaves that sentence out.
 */
export const asksLine = (bot: string, a: PushApproval): string =>
  [
    `${bot}'s push still needs your OK.`,
    a.reason && `${a.reason.charAt(0).toUpperCase()}${a.reason.slice(1)}.`,
    !a.always && 'Pushes like this always ask, every time.',
  ].filter(Boolean).join(' ');

/** A follow-up card's own lead line, so the two cards read as one story. */
export const afterRetryLine = (c: PrepushCard, now: number = Date.now(), from: PrepushCard | null = null): string => {
  const at = atClock(c.grant?.at ?? null, now);
  // B1: after "Run the checks again" on a card with nothing to fix, it wasn't a fix that was asked for.
  return `${from && nothingToFix(from) ? 'After you asked to run the checks again' : 'After you asked for a fix'}${at ? ` ${at}` : ''}.`;
};

// ---------------------------------------------------------------------------------------------
// review-runs-elsewhere B2: the review row in one plain line, never the reviewer engine's own error

const names = (list: string[]): string => (list.length <= 1 ? (list[0] ?? '') : `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`);
const possessive = (list: string[]): string =>
  list.length === 1 ? `${list[0]}'s engine` : `${names(list.map((n) => `${n}'s`))} engines`;

/** The reviewers kwant tried, in order, once each; the card's reviewer when the server lists none. */
export function reviewersTried(c: PrepushCard): string[] {
  const out: string[] = [];
  for (const t of c.review_tried) if (!out.includes(t.name)) out.push(t.name);
  if (out.length === 0 && c.reviewer) out.push(c.reviewer.name);
  return out;
}

/** Reviewers whose engine couldn't take the review, other than the one that ran it. */
const couldntReview = (c: PrepushCard): string[] => {
  const ran = c.reviewer?.name ?? null;
  const out: string[] = [];
  for (const t of c.review_tried) if (!t.ran && t.name !== ran && !out.includes(t.name)) out.push(t.name);
  return out;
};

/** Driver output a check's own text may carry: never shown (errors-said-once rule 3). */
const RAW = /execution failed|driver failed|stderr|exit (?:code|status)|panicked|traceback|\bpp_[0-9a-f]{6,}/i;

/**
 * A row's words when it couldn't run: the plain part only. A parenthesised tail or anything that reads
 * like engine output is dropped, so a cut-off log line never reaches the screen.
 */
export function plainRowText(text: string): string {
  if (!RAW.test(text)) return text;
  const i = text.indexOf(' (');
  const head = (i > 0 ? text.slice(0, i) : text).trim();
  if (head && !RAW.test(head)) return /[.!?]$/.test(head) ? head : `${head}.`;
  return "Didn't run.";
}

/** The review row's main line and its quiet note, from the server's fields only. */
export function rowWords(k: PrepushCheck, c: PrepushCard): { text: string; quiet: string | null } {
  if (k.key === 'review') {
    if (k.state !== 'running' && reviewCouldntRun(c)) {
      const tried = reviewersTried(c);
      return { text: tried.length > 0 ? `Couldn't run here. Tried ${names(tried)}.` : "Couldn't run here.", quiet: null };
    }
    const off = couldntReview(c);
    if (off.length > 0 && c.reviewer) {
      if (k.state === 'running') return { text: k.text, quiet: `${possessive(off)} couldn't, trying ${c.reviewer.name}` };
      return { text: k.text, quiet: `Reviewed by ${c.reviewer.name} (${possessive(off)} couldn't)` };
    }
    // no-tools-unblocks: a normal result, and the server's one line on where it ran
    if (c.review_ran_on && k.state !== 'running' && k.state !== 'error') return { text: k.text, quiet: c.review_ran_on.line.replace(/\.$/, '') };
  }
  return { text: k.state === 'error' ? plainRowText(k.text) : k.text, quiet: null };
}

/** What Show opens on a review that couldn't run: each reviewer's short reason, never the raw error. */
export function reviewDetails(c: PrepushCard): string[] {
  if (!reviewCouldntRun(c)) return [];
  const why = c.review_tried.filter((t) => !t.ran && t.why && !RAW.test(t.why)).map((t) => `${t.name}: ${t.why}`);
  if (why.length > 0) return why;
  return c.review_reason && !RAW.test(c.review_reason) ? [c.review_reason] : [];
};

// errors-once IR-01 (design.md mockups 01 and 02): the one in-card message for a review that couldn't run here, or
// that kwant moved to another engine. The client only picks the words; every fact is the server's.

/** Mockup 01: the review couldn't run and nothing holds the push but that. Red: only the person can move it on. */
export const showsCouldntRun = (c: PrepushCard): boolean => {
  const p = phaseOf(c);
  return (p === 'P7' || p === 'P4') && reviewCouldntRun(c) && nothingToFix(c);
};
export const COULDNT_RUN_HEAD = 'The fresh-eyes review couldn’t run, so this push isn’t checked yet.';
/** prepush-bots-fix: the same block while kwant still re-runs it: calm news, no button. */
export const COULDNT_RUN_AGAIN = 'kwant runs it again by itself, with another reviewer when there is one.';
/** The why line: the server's plain reason when it sent one, then that the bot's code is fine. */
export function couldntRunWhy(c: PrepushCard, bot: string): string {
  const r = c.review_reason && !RAW.test(c.review_reason) ? c.review_reason.trim() : '';
  const lead = r ? `${/[.!?]$/.test(r) ? r : `${r}.`} ` : '';
  return `${lead}Nothing was found in ${bot}’s code.`;
}

/** Mockup 02: still checking, and a reviewer's engine couldn't take the review, so kwant moved it. Calm: nothing to do. */
export const ELSEWHERE_HEAD = 'The review is running on another engine.';
export function elsewhereWhy(c: PrepushCard): string | null {
  if (c.status !== 'checking' || !c.reviewer) return null;
  const off = couldntReview(c);
  if (off.length === 0) return null;
  const whose = off.length === 1 ? `${off[0]}’s engine` : `${names(off.map((n) => `${n}’s`))} engines`;
  return `${whose} couldn’t take the review, so kwant moved it to ${c.reviewer.name}. Nothing to do here.`;
}
/** Mockup 02's Show details: each reviewer that couldn't, with its short reason (never raw driver text). */
export const elsewhereDetails = (c: PrepushCard): string[] =>
  c.review_tried.filter((t) => !t.ran && t.why && !RAW.test(t.why) && t.name !== c.reviewer?.name).map((t) => `${t.name}: ${t.why}`);

/**
 * The approval a push the person already let go still has to get (floor or payment), from the chat's
 * pending approvals: the same bot, asked after the press, and one the floor raised for a call with a
 * push in it (`details.has_push`), not for the bot's next deploy or payment. Never the ordinary
 * approval: the grant replaces that one, so if one shows up it isn't this push's.
 */
export function pushApproval(
  c: PrepushCard,
  approvals: readonly { id: string; tool_name: string; details: Record<string, unknown>; asked_at?: string; kwant_id?: string | null }[],
): PushApproval | null {
  if (!pressed(c) || (c.status === 'pushed')) return null;
  const after = c.grant?.at ?? c.updated_at ?? 0;
  for (const a of approvals) {
    const kw = a.kwant_id ?? (typeof a.details.kwant_id === 'string' ? a.details.kwant_id : null);
    if (kw !== c.kwant_id) continue;
    const asked = a.asked_at ? Date.parse(a.asked_at) : NaN;
    if (Number.isFinite(asked) && asked + 5_000 < after) continue;
    // The server says whether the call has a push in it; an approval from before it did says nothing
    if (a.details.has_push === false) continue;
    const floor = isObj(a.details.prod_floor) ? a.details.prod_floor : null;
    const pay = str(a.details.payment_reason, 300);
    if (!floor && !pay) continue;
    const reason = ((floor && str(floor.why, 300)) || pay || '').replace(/[.\s]+$/, '');
    // The floor card's own test for its Always allow (ModernApprovalCard's grantOf; read here so this file stays free
    // of components, and a test keeps the two the same). A payment never has one.
    const g = isObj(a.details.grant) ? a.details.grant : null;
    const always = !!floor && !pay && g?.kind === 'prod_floor' && !!(str(g.target) ?? str(g.value));
    return { id: a.id, reason: reason || null, ...(always ? { always: true as const } : {}) };
  }
  return null;
}

// ---------------------------------------------------------------------------------------------
// Needs you (Inbox)

/**
 * The Inbox's pushes waiting for the person, newest first: at most one per push target (bot, folder,
 * branch), and only when the newest card there is the one waiting. An older blocked card on a branch the
 * bot has pushed again since (or that the server marked superseded) never shows. `hidden`: cards the
 * person just retried or overrode, which leave at once, before the server answers. A superseded card never
 * counts as the newest: the server can revive an older commit the bot pushes again and supersede the newer
 * card instead (impl.md, server deviation 5), and the revived one is then the one waiting.
 */
export function needsYou(cards: PrepushCard[], hidden: ReadonlySet<string> = new Set()): PrepushCard[] {
  const newest = new Map<string, PrepushCard>();
  for (const c of cards) {
    if (c.status === 'superseded') continue;
    const k = branchKey(c);
    const h = newest.get(k);
    if (!h || (c.created_at ?? 0) > (h.created_at ?? 0) || ((c.created_at ?? 0) === (h.created_at ?? 0) && (c.updated_at ?? 0) > (h.updated_at ?? 0))) newest.set(k, c);
  }
  return [...newest.values()].filter((c) => c.needs_you && !hidden.has(c.id)).sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0));
}

/**
 * Merge a list response into what the page already holds (Ada Later 5): a card an event refreshed
 * after the list was read keeps its newer copy, by the server's `updated_at`.
 */
export function mergeList(current: PrepushCard[], list: PrepushCard[]): PrepushCard[] {
  const have = new Map(current.map((c) => [c.id, c]));
  const merged = list.map((c) => {
    const h = have.get(c.id);
    return h && (h.updated_at ?? 0) > (c.updated_at ?? 0) ? h : c;
  });
  const ids = new Set(merged.map((c) => c.id));
  // A card an event brought in that the (older) list didn't have yet stays too.
  for (const c of current) if (!ids.has(c.id)) merged.push(c);
  return merged.sort((a, b) => (b.created_at ?? 0) - (a.created_at ?? 0));
}

/** Merge a fetched card into a list (newest first), replacing the same id. */
export function upsert(list: PrepushCard[], c: PrepushCard): PrepushCard[] {
  const rest = list.filter((x) => x.id !== c.id);
  return [c, ...rest].sort((a, b) => (b.created_at ?? 0) - (a.created_at ?? 0));
}

// ---------------------------------------------------------------------------------------------
// API

async function call(url: string, method = 'GET', body?: unknown): Promise<unknown> {
  let res: Response;
  try {
    res = await personFetch(url, {
      method,
      cache: 'no-store',
      headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new DevModeError('Couldn’t reach the server. Check your connection and try again.', 0);
  }
  const data: unknown = await res.json().catch(() => null);
  if (res.ok) return data;
  const o = isObj(data) ? data : {};
  const code = typeof o.code === 'string' ? o.code : null;
  const msg =
    code === 'reason_needed'
      ? `Give a reason of at least ${MIN_REASON} characters.`
      : res.status === 409
        ? 'This card moved on in the meantime. It shows where it is now.'
        : `Something went wrong (HTTP ${res.status}).`;
  throw new DevModeError(msg, res.status, code);
}

function one(data: unknown): PrepushCard {
  const c = parsePrepush(data);
  if (!c) throw new DevModeError('The server sent a card this page can’t read.', 200, 'bad_card');
  return c;
}

export const prepushApi = {
  list: async (spaceId: string): Promise<PrepushCard[]> => parsePrepushList(await call(`/api/spaces/${encodeURIComponent(spaceId)}/dev/prepush`)),
  get: async (id: string): Promise<PrepushCard> => one(await call(`/api/dev/prepush/${encodeURIComponent(id)}`)),
  override: async (id: string, reason: string): Promise<PrepushCard> =>
    one(await call(`/api/dev/prepush/${encodeURIComponent(id)}/override`, 'POST', { reason: reason.trim() })),
};
