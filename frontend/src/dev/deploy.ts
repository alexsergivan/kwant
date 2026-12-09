// kd3a ship-step-card: one Kwant Deploy as the card needs it, and the pure functions that turn it into the card.
// Design: shared/ship-software-safely/kwant-deploy/kd1-design/design.md ("Copy", "Tier wording", "kd2 data model").
// RFC §4 (data model) and §5 (state machine). The state strings are the RFC's, so kd2 (Lin) can send them as they are.
// Nothing here fetches: kd3b wires the card to kd2's routes.

import { dateText, secondsText, timeText, type ClockOpts } from '../clock';

// ---------- types ----------

/** RFC §5, in order. kd2's `deployments.state` must use exactly these strings. */
export const DEPLOY_STATES = [
  'planned',
  'awaiting_approval',
  'approved',
  'declined',
  'superseded',
  'cancelled',
  'locked',
  'building',
  'uploading',
  'uploaded',
  'activating',
  'activated',
  'verifying',
  'succeeded',
  'drift_detected',
  'failed_before_activation',
  'failed_after_activation',
  'rolling_back',
  'rolled_back',
  'rollback_failed',
] as const;
export type DeployState = (typeof DEPLOY_STATES)[number];

export const TARGET_KINDS = ['command', 'mcp', 'ssh', 'sftp', 'ftps', 'ftp'] as const;
export type TargetKind = (typeof TARGET_KINDS)[number];
export type Tier = 'A' | 'B' | 'C' | 'D';
export type SiteKind = 'static' | 'wordpress' | 'other';
export const ERROR_KINDS = ['credential', 'host_key_changed', 'network', 'disk_full', 'build'] as const;
export type ErrorKind = (typeof ERROR_KINDS)[number];
export type StartedBy = 'person' | 'bot' | 'routine';

export interface DeployTarget {
  name: string;
  environment: 'staging' | 'production';
  kind: TargetKind;
  /** Null for command and MCP targets (design.md "Tier wording": none). */
  tier: Tier | null;
  /** e.g. `cloudflare_pages`; words a command target's switch. */
  platform: string | null;
  site_kind: SiteKind | null;
  /** The muted words after the production chip, e.g. "SSH, deploy@booktun.ing, /srv/booktuning". */
  transport: string | null;
  /** The site's address, for "Open {target}". */
  url: string | null;
  allow_plain_ftp_by: string | null;
  allow_plain_ftp_at: string | null;
}

export interface DeployCommit {
  sha: string;
  title: string;
}

export interface DeployDrift {
  files: string[];
  /** `plan`: found while planning (a row in the approval). `activation`: found at the switch (drift_detected). */
  found: 'plan' | 'activation';
  at: string | null;
  /** Where the server's copies were kept; null means kwant can't keep them. */
  kept_release_id: string | null;
}

export interface DeployPlan {
  /** The bot's one-line title; the headline falls back to "Ship {n} commits to {target}". */
  title: string | null;
  added: number;
  changed: number;
  removed: number;
  bytes: number | null;
  commits: DeployCommit[];
  files: string[];
  /** Tier D: about how long files change one at a time. */
  non_atomic_seconds: number | null;
}

export interface DeployRelease {
  sha: string;
  /** When it went live (the "live since" / "(Dec 6)" date). */
  live_since: string | null;
}

export interface StagingEvidence {
  name: string;
  live_since: string | null;
  /** In words: "answered 200 and shows “Ship step”". */
  result: string;
  screenshot_id: string | null;
  screenshot_by: string | null;
  screenshot_at: string | null;
}

export interface HealthCheck {
  url: string;
  status: number;
  /** The text the page must show, if any. */
  shows: string | null;
  within_s: number;
}

export interface VerifyAttempt {
  at: string | null;
  status: number | null;
  latency_ms: number | null;
  body_match: boolean | null;
}

export interface Verification {
  attempts: VerifyAttempt[];
  passed_at: string | null;
  /** When the live site started failing (failed_after_activation). */
  failing_since: string | null;
  screenshot_id: string | null;
  screenshot_by: string | null;
  screenshot_at: string | null;
}

/** Where a running deploy (or rollback) is. Each step records when it finished (RFC §5 rule 4). */
export interface DeployProgress {
  build_label: string | null;
  built_at: string | null;
  files_done: number | null;
  files_total: number | null;
  bytes_done: number | null;
  uploaded_at: string | null;
  activating_at: string | null;
  activated_at: string | null;
  check_try: number | null;
  check_tries: number | null;
  check_elapsed_s: number | null;
}

/** The rollback of a failed deploy (the person pressed Roll back, or a kept release was picked). */
export interface DeployRollback {
  to: DeployRelease;
  approved_by: string | null;
  approved_at: string | null;
  found_at: string | null;
  /** 0..1 while switching. */
  switch_fraction: number | null;
  switched_at: string | null;
  passed_at: string | null;
  duration_s: number | null;
  estimate_s: number | null;
}

export interface Deployment {
  id: string;
  state: DeployState;
  kind: 'deploy' | 'rollback';
  /** The bot that planned it. */
  bot: string;
  created_at: string | null;
  target: DeployTarget;
  plan: DeployPlan;
  /** The live release this plan starts from. */
  based_on: DeployRelease;
  commit_sha: string;
  approved_by: string | null;
  approved_at: string | null;
  declined_by: string | null;
  declined_at: string | null;
  cancelled_by: string | null;
  cancelled_at: string | null;
  superseded_by: string | null;
  superseded_at: string | null;
  rollback_of: string | null;
  started_by_kind: StartedBy | null;
  staging: StagingEvidence | null;
  health: HealthCheck | null;
  drift: DeployDrift | null;
  verification: Verification | null;
  progress: DeployProgress | null;
  rollback: DeployRollback | null;
  error_kind: ErrorKind | null;
  /** The raw log or error, behind Show details. */
  error_detail: string | null;
  release_pruned_at: string | null;
  backup_bytes: number | null;
  backup_files: number | null;
  finished_at: string | null;
  duration_s: number | null;
}

// ---------- parse ----------

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown, max = 400): string | null => (typeof v === 'string' && v.trim() !== '' ? v.slice(0, max) : null);
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const count = (v: unknown): number => {
  const n = num(v);
  return n !== null && n >= 0 ? Math.floor(n) : 0;
};
const bool = (v: unknown): boolean | null => (typeof v === 'boolean' ? v : null);
const oneOf = <T extends string>(v: unknown, all: readonly T[]): T | null => (typeof v === 'string' && (all as readonly string[]).includes(v) ? (v as T) : null);
const list = <T>(v: unknown, f: (x: unknown) => T | null, max = 500): T[] =>
  Array.isArray(v) ? v.slice(0, max).map(f).filter((x): x is T => x !== null) : [];
const obj = (v: unknown): Record<string, unknown> => (isObj(v) ? v : {});

function parseRelease(v: unknown): DeployRelease | null {
  if (!isObj(v)) return null;
  const sha = str(v.sha, 64);
  return sha ? { sha, live_since: str(v.live_since, 64) } : null;
}

function parseTarget(v: unknown): DeployTarget | null {
  if (!isObj(v)) return null;
  const name = str(v.name, 200);
  const kind = oneOf(v.kind, TARGET_KINDS);
  if (!name || !kind) return null;
  return {
    name,
    environment: v.environment === 'staging' ? 'staging' : 'production',
    kind,
    tier: oneOf(v.tier, ['A', 'B', 'C', 'D'] as const),
    platform: str(v.platform, 64),
    site_kind: oneOf(v.site_kind, ['static', 'wordpress', 'other'] as const),
    transport: str(v.transport, 300),
    url: str(v.url, 500),
    allow_plain_ftp_by: str(v.allow_plain_ftp_by, 120),
    allow_plain_ftp_at: str(v.allow_plain_ftp_at, 64),
  };
}

function parsePlan(v: unknown): DeployPlan {
  const p = obj(v);
  const counts = obj(p.counts);
  return {
    title: str(p.title, 300),
    added: count(counts.added ?? p.added),
    changed: count(counts.changed ?? p.changed),
    removed: count(counts.removed ?? p.removed),
    bytes: num(p.bytes),
    commits: list(p.commits, (c) => {
      const o = obj(c);
      const sha = str(o.sha, 64);
      return sha ? { sha, title: str(o.title, 300) ?? '' } : null;
    }),
    files: list(p.files, (f) => str(f, 500), 5000),
    non_atomic_seconds: num(p.non_atomic_seconds),
  };
}

function parseDrift(v: unknown): DeployDrift | null {
  if (!isObj(v)) return null;
  const files = list(v.files, (f) => str(f, 500), 5000);
  if (!files.length) return null;
  return { files, found: v.found === 'activation' ? 'activation' : 'plan', at: str(v.at, 64), kept_release_id: str(v.kept_release_id, 80) };
}

function parseStaging(v: unknown): StagingEvidence | null {
  if (!isObj(v)) return null;
  const name = str(v.name, 200);
  if (!name) return null;
  return {
    name,
    live_since: str(v.live_since, 64),
    result: str(v.result, 300) ?? '',
    screenshot_id: str(v.screenshot_id, 120),
    screenshot_by: str(v.screenshot_by, 120),
    screenshot_at: str(v.screenshot_at, 64),
  };
}

function parseHealth(v: unknown): HealthCheck | null {
  if (!isObj(v)) return null;
  const url = str(v.url, 500);
  if (!url) return null;
  return { url, status: num(v.status) ?? 200, shows: str(v.shows, 200), within_s: num(v.within_s) ?? 120 };
}

function parseVerification(v: unknown): Verification | null {
  if (!isObj(v)) return null;
  return {
    attempts: list(v.attempts, (a) => {
      const o = obj(a);
      return { at: str(o.at, 64), status: num(o.status), latency_ms: num(o.latency_ms), body_match: bool(o.body_match) };
    }, 50),
    passed_at: str(v.passed_at, 64),
    failing_since: str(v.failing_since, 64),
    screenshot_id: str(v.screenshot_id, 120),
    screenshot_by: str(v.screenshot_by, 120),
    screenshot_at: str(v.screenshot_at, 64),
  };
}

function parseProgress(v: unknown): DeployProgress | null {
  if (!isObj(v)) return null;
  return {
    build_label: str(v.build_label, 200),
    built_at: str(v.built_at, 64),
    files_done: num(v.files_done),
    files_total: num(v.files_total),
    bytes_done: num(v.bytes_done),
    uploaded_at: str(v.uploaded_at, 64),
    activating_at: str(v.activating_at, 64),
    activated_at: str(v.activated_at, 64),
    check_try: num(v.check_try),
    check_tries: num(v.check_tries),
    check_elapsed_s: num(v.check_elapsed_s),
  };
}

function parseRollback(v: unknown): DeployRollback | null {
  if (!isObj(v)) return null;
  const to = parseRelease(v.to);
  if (!to) return null;
  const f = num(v.switch_fraction);
  return {
    to,
    approved_by: str(v.approved_by, 120),
    approved_at: str(v.approved_at, 64),
    found_at: str(v.found_at, 64),
    switch_fraction: f === null ? null : Math.max(0, Math.min(1, f)),
    switched_at: str(v.switched_at, 64),
    passed_at: str(v.passed_at, 64),
    duration_s: num(v.duration_s),
    estimate_s: num(v.estimate_s),
  };
}

/** A deployment as kd2 sends it, or null on a shape the card doesn't know (like `parseBackupState`). */
export function parseDeployment(v: unknown): Deployment | null {
  const d = isObj(v) && isObj(v.deployment) ? v.deployment : v;
  if (!isObj(d)) return null;
  const id = str(d.id, 80);
  const state = oneOf(d.state, DEPLOY_STATES);
  const target = parseTarget(d.target);
  const based_on = parseRelease(d.based_on);
  const commit_sha = str(d.commit_sha, 64);
  if (!id || !state || !target || !based_on || !commit_sha) return null;
  return {
    id,
    state,
    kind: d.kind === 'rollback' ? 'rollback' : 'deploy',
    bot: str(d.bot, 120) ?? 'A bot',
    created_at: str(d.created_at, 64),
    target,
    plan: parsePlan(d.plan ?? d.plan_json),
    based_on,
    commit_sha,
    approved_by: str(d.approved_by, 120),
    approved_at: str(d.approved_at, 64),
    declined_by: str(d.declined_by, 120),
    declined_at: str(d.declined_at, 64),
    cancelled_by: str(d.cancelled_by, 120),
    cancelled_at: str(d.cancelled_at, 64),
    superseded_by: str(d.superseded_by, 80),
    superseded_at: str(d.superseded_at, 64),
    rollback_of: str(d.rollback_of, 80),
    started_by_kind: oneOf(d.started_by_kind, ['person', 'bot', 'routine'] as const),
    staging: parseStaging(d.staging),
    health: parseHealth(d.health),
    drift: parseDrift(d.drift ?? d.drift_json),
    verification: parseVerification(d.verification ?? d.verification_json),
    progress: parseProgress(d.progress),
    rollback: parseRollback(d.rollback),
    error_kind: oneOf(d.error_kind, ERROR_KINDS),
    error_detail: str(d.error_detail, 8000),
    release_pruned_at: str(d.release_pruned_at, 64),
    backup_bytes: num(d.backup_bytes),
    backup_files: num(d.backup_files),
    finished_at: str(d.finished_at, 64),
    duration_s: num(d.duration_s),
  };
}

// ---------- words ----------

/** "1.4 MB", "640 KB", "512 bytes" (1000-based, as macOS Finder counts). */
export function bytesText(n: number | null): string | null {
  if (n === null || !Number.isFinite(n) || n < 0) return null;
  if (n < 1000) return `${Math.round(n)} bytes`;
  if (n < 1e6) return `${Math.round(n / 1000)} KB`;
  if (n < 1e9) return `${(n / 1e6).toFixed(1).replace(/\.0$/, '')} MB`;
  return `${(n / 1e9).toFixed(1).replace(/\.0$/, '')} GB`;
}

/** "38 s", "1 min 52 s", "2 min". */
export function durationText(s: number | null): string | null {
  if (s === null || !Number.isFinite(s) || s < 0) return null;
  const t = Math.round(s);
  if (t < 60) return `${t} s`;
  const m = Math.floor(t / 60);
  const r = t % 60;
  return r ? `${m} min ${r} s` : `${m} min`;
}

/** "20 seconds", "2 minutes", "1 min 30 s": durations inside a sentence. */
export function spokenDuration(s: number | null): string | null {
  if (s === null || !Number.isFinite(s) || s < 0) return null;
  const t = Math.round(s);
  if (t < 60) return `${t} ${t === 1 ? 'second' : 'seconds'}`;
  if (t % 60 === 0) return `${t / 60} ${t === 60 ? 'minute' : 'minutes'}`;
  return durationText(t);
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const shortSha = (sha: string) => sha.slice(0, 7);
const PLATFORMS: Record<string, string> = { cloudflare_pages: 'Cloudflare Pages' };
export const platformName = (p: string | null): string | null => (p ? (PLATFORMS[p] ?? null) : null);

export interface TierWords {
  /** The bold words ("At once."). */
  bold: string;
  /** The sentence after them. */
  text: string;
}

/**
 * design.md "Tier wording": what the card says about how the site switches. The letter never appears on the card
 * (decision 4), so Tier C's settings-only line ("If the host can’t rename folders, this target is Tier D.") is left
 * out here: by the time a card exists, the test connection has already settled the tier.
 */
export function tierWords(target: DeployTarget, plan?: Pick<DeployPlan, 'non_atomic_seconds'> | null): TierWords {
  if (target.kind === 'command' || target.kind === 'mcp' || target.tier === null) {
    const name = platformName(target.platform);
    if (name) return { bold: 'At once.', text: `${name} swaps the whole site in one step. That is their promise, and kwant checks the result.` };
    return { bold: 'As the command does it.', text: 'The command decides how the site switches. kwant runs it, then checks the result.' };
  }
  switch (target.tier) {
    case 'A':
      return { bold: 'At once.', text: 'kwant uploads the new release beside the old one and flips one link. Visitors see the old site or the new one, never a mix.' };
    case 'B':
      return { bold: 'In under a second.', text: 'kwant swaps two folder names. For under a second a page load can fail. Old and new never mix.' };
    case 'C':
      return { bold: 'In one step.', text: 'kwant uploads into a new folder and renames it into place.' };
    case 'D': {
      const n = plan?.non_atomic_seconds;
      const about = n !== null && n !== undefined && n > 0 ? `Files change one at a time, about ${Math.round(n)} seconds for this site.` : 'Files change one at a time.';
      return { bold: 'Not atomic.', text: `${about} New files go first and index.php last, and the old files are kept. Most FTP deploy tools work this way.` };
    }
  }
}

/** The Switch live step's small line, before and after the switch. */
export function switchStepWords(target: DeployTarget, plan: DeployPlan): { ahead: string; done: string } {
  const name = platformName(target.platform);
  if (target.kind === 'command' || target.kind === 'mcp' || target.tier === null) {
    return name
      ? { ahead: `${target.name} changes in one step`, done: `${name} took it in one step` }
      : { ahead: 'kwant runs the deploy command', done: 'The deploy command finished' };
  }
  switch (target.tier) {
    case 'A':
      return { ahead: `${target.name} changes in one step`, done: 'One link flipped' };
    case 'B':
      return { ahead: 'Two folder names swap', done: 'Two folder names swapped' };
    case 'C':
      return { ahead: 'One folder is renamed into place', done: 'Renamed into place' };
    case 'D': {
      const n = plan.non_atomic_seconds;
      return { ahead: n ? `Files change one at a time, about ${Math.round(n)} s` : 'Files change one at a time', done: 'Files changed one at a time' };
    }
  }
}

/** The health predicate in words: "answers 200 and shows “Free core”". */
export function healthWords(h: HealthCheck | null): string {
  if (!h) return 'answers';
  return h.shows ? `answers ${h.status} and shows “${h.shows}”` : `answers ${h.status}`;
}

export type RollbackFixKey = 'fix_credential' | 'review_host_key' | 'retry_rollback';

/** design.md rollback_failed: the one action, chosen by the cause. */
export function rollbackFailedAction(kind: ErrorKind | null): { key: RollbackFixKey; label: string } {
  if (kind === 'credential') return { key: 'fix_credential', label: 'Update the credential' };
  if (kind === 'host_key_changed') return { key: 'review_host_key', label: 'Review the host key' };
  return { key: 'retry_rollback', label: 'Try the rollback again' };
}

const NUM_WORDS = ['no times', 'once', 'twice', 'three times', 'four times', 'five times'];
const timesWord = (n: number) => NUM_WORDS[n] ?? `${n} times`;

// ---------- the card view ----------

/** Rich text without markup: plain strings, sha chips, bold words, the production chip, muted words. */
export type Seg = string | { sha: string } | { strong: string } | { chip: 'production' } | { muted: string };
export const plainText = (segs: Seg[]): string =>
  segs
    .map((s) => (typeof s === 'string' ? s : 'sha' in s ? s.sha : 'strong' in s ? s.strong : 'chip' in s ? s.chip : s.muted))
    .join('');

export type ActionKey =
  | 'allow'
  | 'deny'
  | 'overwrite'
  | 'cancel'
  | 'rollback'
  | 'keep'
  | 'fix_credential'
  | 'review_host_key'
  | 'retry_rollback'
  | 'open_new_plan';

export interface CardAction {
  key: ActionKey;
  label: string;
  /** Amber is the one primary on the card; plain is everything else. */
  tone: 'amber' | 'plain';
  icon: 'check' | 'x' | 'undo' | 'key' | 'shield' | 'retry' | null;
}

export type Led = 'ok' | 'run' | 'warn' | 'bad' | 'off';

export interface BlastRowView {
  key: string;
  label: string;
  value: Seg[];
  warn: boolean;
  /** "Show all {n}" behind a disclosure. */
  more: { label: string; items: string[] } | null;
  /** The staging screenshot thumbnail (132 px inside the approval card). */
  thumb: { screenshot_id: string; caption: string } | null;
}

export interface StepView {
  key: string;
  label: string;
  sub: string | null;
  status: 'done' | 'run' | 'todo';
  /** The right-hand time or size. */
  aside: string | null;
  /** 0..1 for a progress bar on this step. */
  progress: { value: number; label: string } | null;
}

export interface NoReturnView {
  /** Index in `steps` this row sits before. */
  before: number;
  passed: boolean;
  text: string;
}

export interface MessageView {
  tone: 'warn' | 'bad' | 'info';
  /** design.md "Live regions": red rollback messages alert, build-stopped and superseded status. */
  role: 'alert' | 'status';
  title: string;
  body: Seg[];
  details: string | null;
  action: CardAction | null;
  link: CardAction | null;
}

export interface ProofView {
  title: string;
  observed: Seg[];
  after: Seg[];
  screenshot: { screenshot_id: string; caption: string } | null;
}

export interface ChangesView {
  added: number;
  changed: number;
  removed: number;
  size: string | null;
  commits: DeployCommit[];
  files: string[];
}

export interface DeployCardView {
  state: DeployState;
  /** `floor`: the production floor look (hazard tape, amber edge). `plain`: a calm card. */
  frame: 'floor' | 'plain';
  led: Led;
  label: string;
  who: string;
  at: string | null;
  headline: string | null;
  sub: Seg[] | null;
  /** "Show all {n}" under the sub line (drift found at the switch). */
  subMore: { label: string; items: string[] } | null;
  dim: boolean;
  skeleton: boolean;
  changes: ChangesView | null;
  blast: BlastRowView[] | null;
  /** Tier D's "Old files kept just now" row. */
  backup: Seg[] | null;
  steps: StepView[] | null;
  noReturn: NoReturnView | null;
  message: MessageView | null;
  proof: ProofView | null;
  chip: string | null;
  meta: string[] | null;
  links: Array<'history' | 'open'>;
  /** A line under the card body (rollback_failed's "After you update it…"). */
  after: string | null;
  /** The quiet line beside the buttons; segments when it names a release (SHA chip). */
  note: string | Seg[] | null;
  primary: CardAction | null;
  secondary: CardAction | null;
  sticker: 'verified_live' | null;
}

export interface ViewOpts {
  clock?: ClockOpts;
}

const BLANK: Omit<DeployCardView, 'state' | 'frame' | 'led' | 'label' | 'who'> = {
  at: null,
  headline: null,
  sub: null,
  subMore: null,
  dim: false,
  skeleton: false,
  changes: null,
  blast: null,
  backup: null,
  steps: null,
  noReturn: null,
  message: null,
  proof: null,
  chip: null,
  meta: null,
  links: [],
  after: null,
  note: null,
  primary: null,
  secondary: null,
  sticker: null,
};

const PRE_SWITCH: DeployState[] = ['approved', 'locked', 'building', 'uploading', 'uploaded'];
const POST_SWITCH: DeployState[] = ['activating', 'activated', 'verifying'];

/** "deploy", "allowed by", the live states: which group of the design a state belongs to. */
export type CardKind =
  | 'planning'
  | 'approval'
  | 'superseded'
  | 'declined'
  | 'cancelled'
  | 'shipping'
  | 'past_no_return'
  | 'succeeded'
  | 'drift'
  | 'failed_before'
  | 'roll_back_now'
  | 'rolling_back'
  | 'rolled_back'
  | 'rollback_failed';

export function cardKind(state: DeployState): CardKind {
  if (state === 'planned') return 'planning';
  if (state === 'awaiting_approval') return 'approval';
  if (state === 'superseded') return 'superseded';
  if (state === 'declined') return 'declined';
  if (state === 'cancelled') return 'cancelled';
  if (PRE_SWITCH.includes(state)) return 'shipping';
  if (POST_SWITCH.includes(state)) return 'past_no_return';
  if (state === 'succeeded') return 'succeeded';
  if (state === 'drift_detected') return 'drift';
  if (state === 'failed_before_activation') return 'failed_before';
  if (state === 'failed_after_activation') return 'roll_back_now';
  if (state === 'rolling_back') return 'rolling_back';
  if (state === 'rolled_back') return 'rolled_back';
  return 'rollback_failed';
}

/** Cancel is offered only before the switch (RFC §5: any state before `activating`). */
export const canCancel = (state: DeployState): boolean => PRE_SWITCH.includes(state);

/** The card's one primary and its secondary, by state; the component maps them to callbacks. */
export function deployCardView(d: Deployment, opts: ViewOpts = {}): DeployCardView {
  const c = opts.clock ?? {};
  const t = (at: string | null) => timeText(at, c);
  const day = (at: string | null) => dateText(at, c);
  const target = d.target.name;
  const prod = d.target.environment === 'production';
  const live = shortSha(d.based_on.sha);
  const next = shortSha(d.commit_sha);
  const n = d.plan.commits.length;
  const headline = d.plan.title ?? `Ship ${plural(n, 'commit')} to ${target}`;
  const kind = cardKind(d.state);
  const wp = d.target.site_kind === 'wordpress';
  const allowedBy = d.approved_by ? `, allowed by ${d.approved_by}${d.approved_at ? ` at ${t(d.approved_at)}` : ''}` : '';
  const db: Seg[] = wp ? ['Files go back, the database stays as it is.'] : ['None. This site is files only.'];
  const putBack = (sha: string, at: string | null): Seg[] => [{ sha: shortSha(sha) }, at ? ` from ${day(at)}` : ''];

  switch (kind) {
    case 'planning':
      return {
        ...BLANK,
        state: d.state,
        frame: prod ? 'floor' : 'plain',
        led: 'run',
        label: prod ? 'Production floor' : 'Planning',
        who: `${d.bot} wants to ship to ${target}`,
        at: t(d.created_at),
        headline: `${d.bot} is making the plan`,
        skeleton: true,
      };

    case 'approval':
      return approvalView(d, c);

    case 'superseded':
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'off',
        label: prod ? 'Production floor' : 'Planned',
        who: `${d.bot} wanted to ship to ${target}`,
        at: t(d.created_at),
        dim: true,
        message: {
          tone: 'info',
          role: 'status',
          title: 'Replaced by a newer plan',
          body: [`${d.bot} added a commit${d.superseded_at ? ` at ${t(d.superseded_at)}` : ''}, so this card no longer allows anything.`],
          details: null,
          action: null,
          link: d.superseded_by ? { key: 'open_new_plan', label: 'Go to the new plan', tone: 'plain', icon: null } : null,
        },
      };

    case 'declined':
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'off',
        label: 'Not shipped',
        who: target,
        at: t(d.declined_at),
        headline,
        dim: true,
        message: {
          tone: 'info',
          role: 'status',
          title: `Denied${d.declined_by ? ` by ${d.declined_by}` : ''}. Nothing was shipped.`,
          body: [`${target} stays on `, { sha: live }, '.'],
          details: null,
          action: null,
          link: null,
        },
      };

    case 'cancelled':
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'off',
        label: 'Not shipped',
        who: target,
        at: t(d.cancelled_at),
        headline,
        dim: true,
        message: {
          tone: 'info',
          role: 'status',
          title: `Cancelled${d.cancelled_by ? ` by ${d.cancelled_by}` : ''}. ${target} is untouched.`,
          body: [
            uploadStarted(d) ? 'The partial upload was removed, so the live site is still on ' : 'Nothing was uploaded, so the live site is still on ',
            { sha: live },
            '.',
          ],
          details: null,
          action: null,
          link: null,
        },
      };

    case 'shipping':
    case 'past_no_return': {
      const steps = shipSteps(d, c);
      const passed = kind === 'past_no_return';
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'run',
        label: 'Shipping',
        who: `${target}${allowedBy}`,
        at: t(lastStepAt(d)),
        headline: `Shipping ${plural(n, 'commit')} to ${target}`,
        steps,
        noReturn: {
          before: 2,
          passed,
          text: passed
            ? `Passed at ${secondsOrTime(d.progress?.activating_at ?? null, c)}. ${target} is on the new release.`
            : 'From the switch on, Cancel is gone. Rollback stays.',
        },
        note: passed ? 'If the check fails, kwant asks you before anything goes back.' : [`Until the switch, ${target} stays on `, { sha: live }, '.'],
        secondary: passed ? null : { key: 'cancel', label: 'Cancel the deploy', tone: 'plain', icon: 'x' },
      };
    }

    case 'succeeded': {
      const v = d.verification;
      const passedCheck = !!v?.passed_at;
      const seen = v?.attempts.filter((a) => a.status !== null) ?? [];
      const last = seen[seen.length - 1] ?? null;
      const shot = v?.screenshot_id ? { screenshot_id: v.screenshot_id, caption: `Screenshot by ${v.screenshot_by ?? d.bot}${v.screenshot_at ? `, ${t(v.screenshot_at)}` : ''}` } : null;
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'ok',
        label: 'Live',
        who: target,
        at: t(d.finished_at),
        headline: `Live on ${target}`,
        proof: {
          title: passedCheck ? `Check passed at ${t(v!.passed_at)}` : 'Check passed',
          observed: observedWords(d.health, last, 'page'),
          after: [{ sha: next }, ' replaced ', { sha: live }, '. The old release stays kept for rollback.'],
          screenshot: shot,
        },
        meta: [
          plural(n, 'commit'),
          plural(d.plan.added + d.plan.changed + d.plan.removed, 'file'),
          durationText(d.duration_s),
          `Planned by ${d.bot}`,
          d.approved_by ? `Allowed by ${d.approved_by}` : null,
        ].filter((x): x is string => !!x),
        links: d.target.url ? ['history', 'open'] : ['history'],
        sticker: passedCheck ? 'verified_live' : null,
      };
    }

    case 'drift': {
      const files = d.drift?.files ?? [];
      const nf = files.length;
      const named = namedFiles(files);
      const kept = !!d.drift?.kept_release_id;
      return {
        ...BLANK,
        state: d.state,
        frame: 'floor',
        led: 'warn',
        label: 'Production floor',
        who: 'kwant stopped before the switch',
        at: t(d.drift?.at ?? null),
        headline: `${plural(nf, 'file')} changed on the server since the last deploy`,
        sub: [`${named || 'Files'} changed${d.drift?.at ? ` at ${t(d.drift.at)}` : ''}, after you allowed this deploy.`],
        blast: [
          row('live', 'Live site', [`${target} is untouched and still on `, { sha: live }, '.']),
          row('release', 'New release', [{ sha: next }, ' is uploaded and waiting beside it.']),
          row('overwrite', 'If you overwrite', [kept ? `kwant keeps the server’s ${plural(nf, 'file')} in the release history, then switches.` : 'kwant can’t keep the server’s copies, then switches.']),
          row('cancel', 'If you cancel', ['The upload is removed. Nothing on the live site changes.']),
        ],
        subMore: { label: `Show all ${nf}`, items: files },
        note: 'A new decision needs a new OK.',
        primary: { key: 'overwrite', label: 'Overwrite them and ship', tone: 'amber', icon: 'check' },
        secondary: { key: 'cancel', label: 'Cancel the deploy', tone: 'plain', icon: 'x' },
      };
    }

    case 'failed_before': {
      const uploaded = uploadStarted(d) && d.error_kind !== 'build';
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'off',
        label: 'Not shipped',
        who: target,
        at: t(d.finished_at),
        message: {
          tone: 'warn',
          role: 'status',
          title: uploaded ? `The upload stopped. ${target} is untouched.` : `The build stopped. ${target} is untouched.`,
          body: [
            uploaded ? 'The partial upload was removed, so the live site is still on ' : 'Nothing was uploaded, so the live site is still on ',
            { sha: live },
            `. ${d.bot} is reading the log and will plan again.`,
          ],
          details: d.error_detail,
          action: null,
          link: null,
        },
      };
    }

    case 'roll_back_now': {
      const to = d.rollback?.to ?? d.based_on;
      const v = d.verification;
      return {
        ...BLANK,
        state: d.state,
        frame: 'floor',
        led: 'bad',
        label: 'Production floor',
        who: 'kwant asks before rolling back',
        at: t(v?.failing_since ?? d.finished_at),
        headline: `Roll back ${target} now?`,
        message: {
          tone: 'bad',
          role: 'alert',
          title: `${target} fails its check${v?.failing_since ? ` since ${t(v.failing_since)}` : ''}`,
          body: [failingWords(d), ` ${shortSha(to.sha)} passed this same check${to.live_since ? ` on ${day(to.live_since)}` : ''}.`],
          details: d.error_detail,
          action: { key: 'rollback', label: `Roll back to ${shortSha(to.sha)}`, tone: 'amber', icon: 'undo' },
          link: null,
        },
        blast: [
          row('puts_back', 'Puts back', [...putBack(to.sha, to.live_since), `, the release kwant kept ${keptWhere(d.target)}.`]),
          row('takes', 'Takes', [`About ${spokenDuration(d.rollback?.estimate_s ?? 20)}, then the same check runs.`]),
          row('database', 'Database', db),
        ],
        note: 'Nothing goes back until you choose.',
        secondary: { key: 'keep', label: `Keep ${next} live`, tone: 'plain', icon: null },
      };
    }

    case 'rolling_back': {
      const r = d.rollback;
      const to = r?.to ?? d.based_on;
      const switching = r?.switched_at ? 'done' : r?.found_at ? 'run' : 'todo';
      const checking = r?.switched_at ? (r.passed_at ? 'done' : 'run') : 'todo';
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'run',
        label: 'Rolling back',
        who: `${target}${r?.approved_by ? `, allowed by ${r.approved_by}${r.approved_at ? ` at ${t(r.approved_at)}` : ''}` : ''}`,
        at: t(r?.switched_at ?? r?.found_at ?? r?.approved_at ?? null),
        headline: `Putting back ${shortSha(to.sha)} on ${target}`,
        steps: [
          {
            key: 'found',
            label: r?.found_at ? 'Found the kept release' : 'Finding the kept release',
            sub: `${shortSha(to.sha)}${to.live_since ? ` from ${day(to.live_since)}` : ''}`,
            status: r?.found_at ? 'done' : 'run',
            aside: t(r?.found_at ?? null),
            progress: null,
          },
          {
            key: 'switch',
            label: switching === 'done' ? 'Switched' : 'Switching',
            sub: null,
            status: switching,
            aside: t(r?.switched_at ?? null),
            progress: switching === 'run' ? { value: r?.switch_fraction ?? 0, label: 'Switching' } : null,
          },
          {
            key: 'check',
            label: checking === 'run' ? checkingLabel(d.progress) : 'Check',
            sub: healthWords(d.health),
            status: checking,
            aside: null,
            progress: null,
          },
        ],
      };
    }

    case 'rolled_back': {
      const r = d.rollback;
      const to = r?.to ?? d.based_on;
      const failing = lastFailingStatus(d.verification);
      return {
        ...BLANK,
        state: d.state,
        frame: 'plain',
        led: 'ok',
        label: 'Rolled back',
        who: target,
        at: t(r?.passed_at ?? d.finished_at),
        headline: `${target} is back on ${shortSha(to.sha)}`,
        proof: {
          title: r?.passed_at ? `Check passed at ${t(r.passed_at)}` : 'Check passed',
          observed: observedWords(d.health, null, 'short'),
          after: [`${next} stays in history. ${d.bot} is looking into ${failing ? `the ${failing}` : 'it'} before planning again.`],
          screenshot: null,
        },
        chip: 'Rolled back',
        meta: [r?.duration_s !== null && r?.duration_s !== undefined ? `Took ${durationText(r.duration_s)}` : null, r?.approved_by ? `Allowed by ${r.approved_by}` : null].filter(
          (x): x is string => !!x,
        ),
        links: ['history'],
      };
    }

    case 'rollback_failed': {
      const to = d.rollback?.to ?? d.based_on;
      const act = rollbackFailedAction(d.error_kind);
      return {
        ...BLANK,
        state: d.state,
        frame: 'floor',
        led: 'bad',
        label: 'Production floor',
        who: target,
        at: t(d.finished_at),
        message: {
          tone: 'bad',
          role: 'alert',
          title: `Rollback stopped. ${target} still runs ${next} and fails its check.`,
          body: [rollbackFailedWhy(d.error_kind, d.target, shortSha(to.sha))],
          details: d.error_detail,
          action: { ...act, tone: 'amber', icon: act.key === 'fix_credential' ? 'key' : act.key === 'review_host_key' ? 'shield' : 'retry' },
          link: null,
        },
        after:
          act.key === 'fix_credential'
            ? 'After you update it, this card offers the rollback again.'
            : act.key === 'review_host_key'
              ? 'After you confirm it, this card offers the rollback again.'
              : d.error_kind === 'disk_full'
                ? 'Free some space on the server, then try the rollback again.'
                : null,
      };
    }
  }
}

function approvalView(d: Deployment, c: ClockOpts): DeployCardView {
  const t = (at: string | null) => timeText(at, c);
  const day = (at: string | null) => dateText(at, c);
  const target = d.target.name;
  const prod = d.target.environment === 'production';
  const live = shortSha(d.based_on.sha);
  const next = shortSha(d.commit_sha);
  const n = d.plan.commits.length;
  const wp = d.target.site_kind === 'wordpress';
  const ftp = d.target.kind === 'ftp';
  const drift = d.drift && d.drift.found === 'plan' ? d.drift : null;
  const tw = tierWords(d.target, d.plan);
  const rows: BlastRowView[] = [];

  if (drift) {
    const nf = drift.files.length;
    const named = namedFiles(drift.files);
    rows.push({
      ...row(
        'drift',
        'Server changes',
        [
          `${plural(nf, 'file')} changed on the server since the last deploy${named ? `, among them ${named}` : ''}. Shipping overwrites them. ${
            drift.kept_release_id ? 'kwant keeps the server’s copies in the release history.' : 'kwant can’t keep the server’s copies.'
          }`,
        ],
        true,
      ),
      more: { label: `Show all ${nf}`, items: drift.files },
    });
  }
  rows.push(row('where', 'Where', [target, ' ', { chip: 'production' }, ...(d.target.transport ? [' ', { muted: d.target.transport }] : [])]));
  rows.push(row('switch', 'How it switches', [{ strong: tw.bold }, ` ${tw.text}`]));
  if (ftp)
    rows.push(
      row(
        'ftp',
        'Unencrypted FTP',
        [
          `The password and the files travel unencrypted.${d.target.allow_plain_ftp_by ? ` Allowed by ${d.target.allow_plain_ftp_by}${d.target.allow_plain_ftp_at ? ` on ${day(d.target.allow_plain_ftp_at)}` : ''}, because this host has no FTPS.` : ''}`,
        ],
        true,
      ),
    );
  if (wp)
    rows.push(row('database', 'Database', ['WordPress site. kwant ships files only. If a theme or plugin update changes the database, a rollback does not undo that.'], true));
  if (d.staging) {
    const s = d.staging;
    rows.push({
      ...row('staging', 'Staging', [
        `Live on ${s.name}${s.live_since ? ` since ${t(s.live_since)}` : ''}. Check passed: ${s.result}.${s.screenshot_by ? ` Screenshot by ${s.screenshot_by}.` : ''}`,
      ]),
      thumb: s.screenshot_id ? { screenshot_id: s.screenshot_id, caption: `${target}${s.screenshot_at ? `, ${t(s.screenshot_at)}` : ''}` } : null,
    });
  } else {
    rows.push(row('staging', 'Staging', ['No staging target. The check runs on the live site only.']));
  }
  if (d.health) rows.push(row('check', 'Live check', [`${d.health.url} ${healthWords(d.health)}, within ${spokenDuration(d.health.within_s)}.`]));
  rows.push(
    row('if_fails', 'If the check fails', [
      'kwant asks you before putting back ',
      { sha: live },
      d.based_on.live_since ? ` (${day(d.based_on.live_since)}).` : '.',
      wp ? ' Files go back, the database stays as it is.' : ' Nothing goes back on its own.',
    ]),
  );
  if (!wp && d.target.site_kind === 'static') rows.push(row('database', 'Database', ['None. This site is files only.']));

  const backup: Seg[] | null =
    d.backup_bytes !== null
      ? [
          { strong: 'Old files kept just now' },
          ` ${bytesText(d.backup_bytes)}${d.backup_files !== null ? `, the ${d.backup_files} files this deploy touches.` : '.'}`,
          ...(wp ? [' ', { muted: 'The database is not in this copy.' } as Seg] : []),
        ]
      : null;

  return {
    ...BLANK,
    state: d.state,
    frame: prod ? 'floor' : 'plain',
    led: 'warn',
    label: prod ? 'Production floor' : 'Staging',
    who: `${d.bot} wants to ship to ${target}`,
    at: t(d.created_at),
    headline: d.plan.title ?? `Ship ${plural(n, 'commit')} to ${target}`,
    sub: [
      'From ',
      { sha: live },
      d.based_on.live_since ? `, live since ${day(d.based_on.live_since)}, to ` : ', to ',
      { sha: next },
      '. You approve this exact plan. If it changes, a new card replaces this one.',
    ],
    changes: {
      added: d.plan.added,
      changed: d.plan.changed,
      removed: d.plan.removed,
      size: bytesText(d.plan.bytes),
      commits: d.plan.commits.slice(0, 3).map((x) => ({ sha: shortSha(x.sha), title: x.title })),
      files: d.plan.files,
    },
    blast: rows,
    backup,
    note: 'No “always allow” on the production floor.',
    primary: drift
      ? { key: 'allow', label: `Overwrite ${plural(drift.files.length, 'file')} and ship`, tone: 'amber', icon: 'check' }
      : { key: 'allow', label: 'Allow this deploy', tone: 'amber', icon: 'check' },
    secondary: { key: 'deny', label: 'Deny', tone: 'plain', icon: 'x' },
  };
}

function row(key: string, label: string, value: Seg[], warn = false): BlastRowView {
  return { key, label, value, warn, more: null, thumb: null };
}

/** ".htaccess and robots.txt": up to two base names. */
function namedFiles(files: string[]): string {
  const names = files.slice(0, 2).map((f) => f.split('/').pop() || f);
  return names.length === 2 ? `${names[0]} and ${names[1]}` : (names[0] ?? '');
}

function keptWhere(t: DeployTarget): string {
  const name = platformName(t.platform);
  return name ? `on ${name}` : 'on the server';
}

function secondsOrTime(at: string | null, c: ClockOpts): string {
  return secondsText(at, c) ?? 'the switch';
}

function lastStepAt(d: Deployment): string | null {
  const p = d.progress;
  return p?.activated_at ?? p?.activating_at ?? p?.uploaded_at ?? p?.built_at ?? d.approved_at;
}

function checkingLabel(p: DeployProgress | null): string {
  return p?.check_try && p.check_tries ? `Checking, try ${p.check_try} of ${p.check_tries}` : 'Checking';
}

function shipSteps(d: Deployment, c: ClockOpts): StepView[] {
  const t = (at: string | null) => timeText(at, c);
  const p = d.progress;
  const s = d.state;
  const order: DeployState[] = ['approved', 'locked', 'building', 'uploading', 'uploaded', 'activating', 'activated', 'verifying'];
  const at = order.indexOf(s);
  const past = (st: DeployState) => at > order.indexOf(st);
  const total = p?.files_total ?? d.plan.added + d.plan.changed + d.plan.removed;
  const done = Math.min(p?.files_done ?? 0, total);
  const sw = switchStepWords(d.target, d.plan);

  const built: StepView = past('building')
    ? { key: 'build', label: 'Built', sub: p?.build_label ?? null, status: 'done', aside: t(p?.built_at ?? null), progress: null }
    : { key: 'build', label: s === 'building' ? 'Building' : 'Starting', sub: p?.build_label ?? null, status: 'run', aside: null, progress: null };

  let upload: StepView;
  if (past('uploading')) {
    upload = { key: 'upload', label: `Uploaded ${plural(total, 'file')}`, sub: bytesText(d.plan.bytes), status: 'done', aside: t(p?.uploaded_at ?? null), progress: null };
  } else if (s === 'uploading') {
    const frac = total > 0 ? done / total : 0;
    const bytes = p?.bytes_done !== null && p?.bytes_done !== undefined && d.plan.bytes ? `${(p.bytes_done / 1e6).toFixed(1)} of ${bytesText(d.plan.bytes)}` : null;
    upload = { key: 'upload', label: `Uploading ${done} of ${plural(total, 'file')}`, sub: null, status: 'run', aside: bytes, progress: { value: frac, label: `Uploading ${done} of ${total} files` } };
  } else {
    upload = { key: 'upload', label: `Upload ${plural(total, 'file')}`, sub: bytesText(d.plan.bytes), status: 'todo', aside: null, progress: null };
  }

  const switched: StepView = past('activating')
    ? { key: 'switch', label: 'Switched live', sub: sw.done, status: 'done', aside: t(p?.activated_at ?? null), progress: null }
    : s === 'activating'
      ? { key: 'switch', label: 'Switching live', sub: sw.ahead, status: 'run', aside: null, progress: null }
      : { key: 'switch', label: 'Switch live', sub: sw.ahead, status: 'todo', aside: null, progress: null };

  const check: StepView =
    s === 'verifying'
      ? { key: 'check', label: checkingLabel(p), sub: healthWords(d.health), status: 'run', aside: p?.check_elapsed_s !== null && p?.check_elapsed_s !== undefined ? `${Math.round(p.check_elapsed_s)} s` : null, progress: null }
      : { key: 'check', label: 'Check', sub: healthWords(d.health), status: 'todo', aside: null, progress: null };

  return [built, upload, switched, check];
}

/** "https://kwant.si/ answered 200 in 180 ms and the page shows “Free core”." */
function observedWords(h: HealthCheck | null, last: VerifyAttempt | null, form: 'page' | 'short'): Seg[] {
  if (!h) return ['The check passed.'];
  const status = last?.status ?? h.status;
  const ms = last?.latency_ms;
  const shows = h.shows ? (form === 'page' ? ` and the page shows “${h.shows}”` : ` and shows “${h.shows}”`) : '';
  return [`${h.url} answered ${status}${ms !== null && ms !== undefined && form === 'page' ? ` in ${Math.round(ms)} ms` : ''}${shows}.`];
}

function lastFailingStatus(v: Verification | null): number | null {
  const bad = v?.attempts.filter((a) => a.status !== null && (a.status >= 400 || a.body_match === false)) ?? [];
  return bad[bad.length - 1]?.status ?? null;
}

/** "It answered 502 three times in 2 minutes." from the failing attempts. */
function failingWords(d: Deployment): string {
  const bad = d.verification?.attempts.filter((a) => a.status === null || a.status >= 400 || a.body_match === false) ?? [];
  if (!bad.length) return 'The check didn’t pass.';
  const statuses = new Set(bad.map((a) => a.status));
  const within = d.health ? spokenDuration(d.health.within_s) : null;
  const span = within ? ` in ${within}` : '';
  if (statuses.size === 1) {
    const s = bad[0].status;
    if (s === null) return `It didn’t answer ${timesWord(bad.length)}${span}.`;
    if (s < 400) return `It answered ${s} but the page didn’t show “${d.health?.shows ?? ''}”, ${timesWord(bad.length)}${span}.`;
    return `It answered ${s} ${timesWord(bad.length)}${span}.`;
  }
  return `It failed ${timesWord(bad.length)}${span}.`;
}

/** Did any file go up? Cancel and the build/upload-stopped card word the live site by it. */
function uploadStarted(d: Deployment): boolean {
  return Boolean(d.progress?.uploaded_at) || (d.progress?.files_done ?? 0) > 0;
}

function rollbackFailedWhy(kind: ErrorKind | null, t: DeployTarget, sha: string): string {
  const who = platformName(t.platform) ? (platformName(t.platform) as string).split(' ')[0] : 'The server';
  switch (kind) {
    case 'credential':
      return `${who} turned down the deploy credential, so nothing was switched. ${sha} is still kept and ready.`;
    case 'host_key_changed':
      return `The server’s host key changed since you confirmed it, so kwant didn’t connect. ${sha} is still kept and ready.`;
    case 'network':
      return `kwant couldn’t reach ${t.name}’s server, so nothing was switched. ${sha} is still kept and ready.`;
    case 'disk_full':
      return `The server ran out of disk space, so nothing was switched. ${sha} is still kept and ready.`;
    default:
      return `The rollback stopped before the switch. ${sha} is still kept and ready.`;
  }
}
