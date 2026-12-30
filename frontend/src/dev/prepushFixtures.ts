// 0.8.0 B3 demo data: pre-push cards shaped exactly like Juno's `card_json` (ba2157a5,
// src/server/dev/prepush.rs) and fresh-eyes labels from fresh-eyes-audit.md §3. Demo names only
// (bot Pixel, reviewer Iris, branch pixel/inbox-empty-state, a fake key in a fixture file).

export const PP_T0 = Date.UTC(2026, 10, 9, 14, 0);
const min = 60_000;

const reviewer = { name: 'Iris', engine: 'claude', model: 'Claude Opus' };
const fe = { checked: true, saw: ['diff'], spec_source: 'pr', reviewer_kwant_id: 'k_iris' };
const diffstat = { files: 4, add: 86, del: 21 };

const KEY_FINDING = {
  id: 'g1', source: 'gitleaks', severity: 'critical', title: 'A key-shaped string in a test fixture',
  file: 'frontend/tests/fixtures/inbox.json', line: 14, detail: 'Looks like an API key (sk-demo…). Use a placeholder.', state: 'open',
};
const NIT = { id: 'r1', source: 'review', severity: 'low', title: 'The empty state copy says "No items" twice', file: 'frontend/src/components/InboxPage.tsx', line: 88, detail: null, state: 'open' };

const optional = (key: string) => key === 'semgrep' || key === 'design' || key === 'structure';
const pass = (key: string, text: string) => ({ key, state: 'pass', text, required: !optional(key) });
const row = (key: string, state: string, text: string) => ({ key, state, text, required: !optional(key) });

const ALL_PASS = [
  pass('secrets', 'No keys or tokens in the diff'),
  pass('pkgs', "No new package that doesn't exist"),
  pass('tests', 'No tests removed, skipped or weakened'),
  pass('risk', 'Low risk'),
  pass('review', 'Nothing to fix, 1 note'),
  row('semgrep', 'not_installed', 'Not installed. Optional, never blocks a push.'),
  row('design', 'not_installed', 'No screen files in this push.'),
  row('structure', 'not_installed', 'Not checked: this card is older than the structure check.'),
];

const KEY_HIT = [row('secrets', 'hit', '1 possible secret in the diff'), ...ALL_PASS.slice(1)];

const inner = (findings: unknown[], extra: Record<string, unknown> = {}) => ({
  kind: 'prepush',
  reviewer,
  fresh_eyes: fe,
  findings,
  diffstat,
  security: { secrets: { state: 'pass', count: 0 }, packages: { state: 'pass', count: 0 }, semgrep: { state: 'not_run', count: 0, reason: "semgrep isn't installed on the server" } },
  error: null,
  ...extra,
});

const base = {
  space_id: 's_demo',
  kwant_id: 'k_pixel',
  branch: 'pixel/inbox-empty-state',
  head_sha: '3f9c2a1b7e5d4c3b2a1908f7e6d5c4b3a2918070',
  base_sha: '1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d',
  tries: 1,
  needs_you: false,
  no_change: false,
  diffstat,
  blockers: [] as unknown[],
  override: null as unknown,
  overridden_by: null as string | null,
  overridden_at: null as number | null,
  created_at: PP_T0,
  updated_at: PP_T0 + 2 * min,
};

export const PP_CHECKING = {
  ...base, id: 'pp_check', status: 'checking', diffstat: null, card: null, updated_at: PP_T0,
  checks: ['secrets', 'pkgs', 'tests', 'risk', 'review', 'semgrep', 'design', 'structure'].map((k) => row(k, 'running', 'Checking…')),
};

export const PP_NO_CHANGE = {
  ...base, id: 'pp_none', status: 'clear', no_change: true, diffstat: { files: 0, add: 0, del: 0 }, checks: [],
  card: { kind: 'prepush', no_change: true, diffstat: { files: 0, add: 0, del: 0 }, blockers: [] },
};

export const PP_CLEAR = { ...base, id: 'pp_clear', status: 'clear', checks: ALL_PASS, card: inner([NIT]) };

const keyBlocker = { source: 'gitleaks', severity: 'critical', title: KEY_FINDING.title, file: KEY_FINDING.file, line: KEY_FINDING.line };

export const PP_BLOCKED = {
  ...base, id: 'pp_blocked', status: 'blocked', checks: KEY_HIT, blockers: [keyBlocker],
  card: inner([KEY_FINDING, NIT], { security: { secrets: { state: 'hit', count: 1 }, packages: { state: 'pass', count: 0 }, semgrep: { state: 'not_run', count: 0, reason: "semgrep isn't installed on the server" } } }),
};

export const PP_NEEDS_YOU = { ...PP_BLOCKED, id: 'pp_needs', tries: 2, needs_you: true, created_at: PP_T0 + 6 * min, updated_at: PP_T0 + 8 * min };

/** Several rows hit: the tests row and the review row, plus semgrep with the repo's own rules. */
export const PP_MANY = {
  ...base, id: 'pp_many', status: 'blocked',
  checks: [
    pass('secrets', 'No keys or tokens in the diff'),
    pass('pkgs', "No new package that doesn't exist"),
    row('tests', 'hit', '1 test removed, skipped or weakened'),
    row('risk', 'hit', 'High risk: touches sign-in'),
    row('review', 'hit', '1 finding to fix'),
    row('semgrep', 'hit', '1 match'),
  ],
  blockers: [
    { source: 'review', severity: 'high', title: 'Sign-in redirect drops the return path', file: 'frontend/src/auth.ts', line: 42 },
  ],
  card: inner([
    { id: 't1', source: 'tamper', severity: 'medium', title: 'A test now skips the empty inbox case', file: 'frontend/tests/inbox.test.mjs', line: 31, state: 'open' },
    { id: 'r2', source: 'review', severity: 'high', title: 'Sign-in redirect drops the return path', file: 'frontend/src/auth.ts', line: 42, detail: 'After sign-in the person lands on Home, not the Inbox they opened.', state: 'open' },
    { id: 's1', source: 'semgrep', severity: 'low', title: 'innerHTML set from a variable', file: 'frontend/src/components/InboxPage.tsx', line: 120, state: 'open' },
  ]),
};

/**
 * prepush-last-try F (Oleks, Dec 3): the review holds the push on 2 findings (high and critical, both in
 * `blockers`, as the server sends them) and notes 2 more (medium, low). The row says "2 findings to fix"; Show tags those 2 and lists the rest after.
 */
export const PP_NEEDS_YOU_REVIEW = {
  ...base, id: 'pp_needs_review', status: 'blocked', tries: 2, needs_you: true, created_at: PP_T0 + 6 * min, updated_at: PP_T0 + 8 * min,
  checks: [...ALL_PASS.slice(0, 4), row('review', 'hit', '2 findings to fix'), ALL_PASS[5]],
  blockers: [
    { source: 'review', severity: 'high', title: 'Live config changed before the review', file: 'docs/deploy-notes.md', line: 9 },
    { source: 'review', severity: 'critical', title: 'Two flags now fail closed and can stop the engine', file: 'docker-compose.yml', line: 61 },
  ],
  card: inner([
    { id: 'r10', source: 'review', severity: 'medium', title: 'The stop is wider than the configured 15%', file: 'docs/deploy-notes.md', line: 41, detail: 'The record says the extra loss is small; nothing in this branch checks it.', state: 'open' },
    { id: 'r11', source: 'review', severity: 'high', title: 'Live config changed before the review', file: 'docs/deploy-notes.md', line: 9, detail: 'The restart happened before anyone reviewed the change. That is a decision for the person, not a commit.', state: 'open' },
    { id: 'r12', source: 'review', severity: 'low', title: 'The deploy note repeats the version twice', file: 'docs/deploy-notes.md', line: 3, detail: null, state: 'open' },
    { id: 'r13', source: 'review', severity: 'critical', title: 'Two flags now fail closed and can stop the engine', file: 'docker-compose.yml', line: 61, detail: 'Both flags used to default; now compose refuses to start if either is unset.', state: 'open' },
  ]),
};

/**
 * prepush-semgrep-never-blocks (Ada, Dec 5; Rigel, prepush-last-try qa.md finding 1): semgrep is optional, so
 * an ERROR from the repo's own .semgrep.yml (the server maps it to high) is noted and never in `blockers`. A
 * card whose only high finding is semgrep stays clear and the push goes. A WARNING (medium) is noted too.
 */
const SG_ERROR = {
  id: 's1', source: 'semgrep', severity: 'high', title: 'Semgrep rule no-inner-html', file: 'frontend/src/components/InboxPage.tsx', line: 120,
  detail: 'innerHTML is set from a variable. Use text content or a sanitised node instead.', state: 'open',
};
export const PP_SEMGREP_ERROR = {
  ...base, id: 'pp_semgrep_error', status: 'clear',
  checks: [...ALL_PASS.slice(0, 5), row('semgrep', 'hit', '2 matches')],
  card: inner(
    [
      SG_ERROR,
      { id: 's2', source: 'semgrep', severity: 'medium', title: 'Semgrep rule no-console-log', file: 'frontend/src/inbox.ts', line: 18, detail: 'A console.log is left in.', state: 'open' },
      NIT,
    ],
    { security: { secrets: { state: 'pass', count: 0 }, packages: { state: 'pass', count: 0 }, semgrep: { state: 'hit', count: 2 } } },
  ),
};

/**
 * prepush-last-try F (Ada, Dec 3): P4 with a gitleaks blocker and a review blocker, plus a tamper row that
 * only notes (medium, not in `blockers`). Both holding rows start open; the tests row stays closed.
 */
export const PP_NEEDS_YOU_SECRETS = {
  ...base, id: 'pp_needs_secrets', status: 'blocked', tries: 2, needs_you: true, created_at: PP_T0 + 6 * min, updated_at: PP_T0 + 8 * min,
  checks: [
    row('secrets', 'hit', '1 possible secret in the diff'),
    pass('pkgs', "No new package that doesn't exist"),
    row('tests', 'hit', '1 test removed, skipped or weakened'),
    pass('risk', 'Low risk'),
    row('review', 'hit', '1 finding to fix'),
    ALL_PASS[5],
  ],
  blockers: [keyBlocker, { source: 'review', severity: 'high', title: 'Sign-in redirect drops the return path', file: 'frontend/src/auth.ts', line: 42 }],
  card: inner(
    [
      KEY_FINDING,
      { id: 't1', source: 'tamper', severity: 'medium', title: 'A test now skips the empty inbox case', file: 'frontend/tests/inbox.test.mjs', line: 31, state: 'open' },
      { id: 'r2', source: 'review', severity: 'high', title: 'Sign-in redirect drops the return path', file: 'frontend/src/auth.ts', line: 42, detail: 'After sign-in the person lands on Home, not the Inbox they opened.', state: 'open' },
      NIT,
    ],
    { security: { secrets: { state: 'hit', count: 1 }, packages: { state: 'pass', count: 0 }, semgrep: { state: 'not_run', count: 0, reason: "semgrep isn't installed on the server" } } },
  ),
};

const why = 'Didn\'t run: the checks took longer than 12 minutes';
export const PP_FAILED = {
  ...base, id: 'pp_failed', status: 'failed', diffstat: null,
  checks: ['secrets', 'pkgs', 'tests', 'risk', 'review', 'semgrep', 'design', 'structure'].map((k) => row(k, 'error', why)),
  blockers: [{ source: 'kwant', severity: 'high', title: "kwant couldn’t check this push: the checks took longer than 12 minutes", file: null, line: null }],
  card: { kind: 'prepush', error: 'the checks took longer than 12 minutes', blockers: [{ source: 'kwant', severity: 'high', title: "kwant couldn’t check this push: the checks took longer than 12 minutes", file: null, line: null }] },
};

/** The reviewer's turn didn't finish: one error row, the rest passed (a check that couldn't run never passes). */
export const PP_REVIEW_ERROR = {
  ...base, id: 'pp_rerr', status: 'failed',
  checks: [...ALL_PASS.slice(0, 4), row('review', 'error', "Didn't finish: the reviewer's turn didn't answer"), ALL_PASS[5]],
  blockers: [{ source: 'review', severity: 'high', title: "The fresh-eyes review didn't finish: the reviewer's turn didn't answer", file: null, line: null }],
  card: inner([], { error: "the reviewer's turn didn't answer", fresh_eyes: { checked: false, saw: [], spec_source: 'pr', reviewer_kwant_id: 'k_iris' } }),
};

export const PP_FAILED_NEEDS_YOU = { ...PP_FAILED, id: 'pp_failed2', tries: 2, needs_you: true };

const REASON = 'The key is a revoked test key from the fixture generator.';
export const PP_OVERRIDDEN = {
  ...PP_NEEDS_YOU, id: 'pp_over', status: 'overridden', needs_you: false,
  override: { by: 'person', reason: REASON, at: PP_T0 + 9 * min },
  overridden_by: 'person', overridden_at: PP_T0 + 9 * min, updated_at: PP_T0 + 9 * min,
};

export const PP_RETRIED = { ...PP_NEEDS_YOU, id: 'pp_retried', status: 'retried', needs_you: false };

// 0.9.7 prepush-grant: the person's press is the approval (autonomy/prepush-retry/brief.md).
const GRANT_AT = PP_T0 + 10 * min;
const grant = (kind: 'retry' | 'override', card_id: string, used_at: number | null = null) => ({ kind, at: GRANT_AT, expires_at: GRANT_AT + 120 * min, used_at, card_id });
const NEXT_SHA = '9d8c7b6a5f4e3d2c1b0a99887766554433221100';

/** The person pressed "Ask Pixel to try again" on PP_NEEDS_YOU. */
export const PP_RETRIED_GRANT = { ...PP_NEEDS_YOU, id: 'pp_rg', status: 'retried', needs_you: false, updated_at: GRANT_AT, grant: grant('retry', 'pp_rg') };
const nextBase = { head_sha: NEXT_SHA, tries: 1, created_at: GRANT_AT + 4 * min, updated_at: GRANT_AT + 4 * min, grant: grant('retry', 'pp_rg') };
export const PP_NEXT_CHECKING = { ...PP_CHECKING, ...nextBase, id: 'pp_next', updated_at: GRANT_AT + 4 * min };
export const PP_NEXT_CLEAR = { ...PP_CLEAR, ...nextBase, id: 'pp_next', updated_at: GRANT_AT + 5 * min };
export const PP_NEXT_PUSHED = { ...PP_NEXT_CLEAR, grant: grant('retry', 'pp_rg', GRANT_AT + 5 * min + 20_000) };
export const PP_NEXT_BLOCKED = { ...PP_BLOCKED, ...nextBase, id: 'pp_next', updated_at: GRANT_AT + 5 * min };
/** An older blocked card on the branch, replaced by a newer push. */
export const PP_SUPERSEDED = { ...PP_BLOCKED, id: 'pp_super', status: 'superseded', needs_you: false };
/** "Push anyway" on PP_NEEDS_YOU, before and after its one push went. */
export const PP_OVERRIDDEN_GRANT = { ...PP_OVERRIDDEN, id: 'pp_og', grant: { ...grant('override', 'pp_og'), at: PP_T0 + 9 * min } };
export const PP_PUSHED = { ...PP_OVERRIDDEN_GRANT, status: 'pushed', updated_at: PP_T0 + 9 * min + 30_000, grant: { ...PP_OVERRIDDEN_GRANT.grant, used_at: PP_T0 + 9 * min + 30_000 } };

/**
 * 0.11 prepush-design-check: a clear push of a screen file with two AI-design tells on its changed lines.
 * The design row found something, says it never blocks, and the card stays clear.
 */
const DESIGN_TELLS = [
  {
    id: 'd1', source: 'design', severity: 'low', title: 'An eyebrow label over a heading', file: 'frontend/src/components/InboxEmpty.tsx', line: 14,
    detail: 'Open the section another way: the heading alone is enough. (Hallmark gate 54)', state: 'open',
  },
  {
    id: 'd2', source: 'design', severity: 'low', title: 'A transition on all properties, or an animated width, height, top or left', file: 'frontend/src/components/InboxEmpty.tsx', line: 22,
    detail: 'Name the properties you animate, and move things with transform and opacity. (Hallmark gate 10a)', state: 'open',
  },
];
export const PP_DESIGN = {
  ...base, id: 'pp_design', status: 'clear',
  checks: [...ALL_PASS.slice(0, 6), row('design', 'hit', '2 AI-design tells to look at'), ALL_PASS[7]],
  card: inner([NIT, ...DESIGN_TELLS], {
    security: {
      secrets: { state: 'pass', count: 0 }, packages: { state: 'pass', count: 0 },
      semgrep: { state: 'not_run', count: 0, reason: "semgrep isn't installed on the server" }, design: { state: 'hit', count: 2 },
    },
  }),
};

/**
 * prepush-structure-check: a clear push that adds an import cycle between two files. The structure row found
 * it, says it never blocks, and the card stays clear. Copy as structure.rs `RULES` and `findings` write it.
 */
const STRUCTURE_FINDINGS = [
  {
    id: 'st1', source: 'structure', severity: 'low', title: 'A new import cycle between files', file: 'frontend/src/inbox/store.ts', line: null,
    detail: 'Imports: frontend/src/inbox/store.ts → frontend/src/inbox/filters.ts → frontend/src/inbox/store.ts. Move what both sides need into a new file that both import, or pass it in as a parameter. (Archify coupling/import-cycle)',
    fix: 'Move what both sides need into a new file that both import, or pass it in as a parameter.',
    names: ['frontend/src/inbox/store.ts', 'frontend/src/inbox/filters.ts'], state: 'open',
  },
];
export const PP_STRUCTURE = {
  ...base, id: 'pp_structure', status: 'clear',
  checks: [...ALL_PASS.slice(0, 7), row('structure', 'hit', '1 new structure problem to look at')],
  card: inner([NIT, ...STRUCTURE_FINDINGS], {
    security: {
      secrets: { state: 'pass', count: 0 }, packages: { state: 'pass', count: 0 },
      semgrep: { state: 'not_run', count: 0, reason: "semgrep isn't installed on the server" }, design: { state: 'not_run', count: 0 }, structure: { state: 'hit', count: 1 },
    },
  }),
};

/** The structure check couldn't run (no node 22 here): dim, optional, the card still clears. */
export const PP_STRUCTURE_NO_NODE = {
  ...PP_CLEAR, id: 'pp_structure_off',
  checks: [...ALL_PASS.slice(0, 7), row('structure', 'not_installed', 'Needs Node 22 or newer on the server. Optional, never blocks a push.')],
};

export const PP_ALL = { PP_CHECKING, PP_NO_CHANGE, PP_CLEAR, PP_DESIGN, PP_STRUCTURE, PP_BLOCKED, PP_NEEDS_YOU, PP_MANY, PP_FAILED, PP_REVIEW_ERROR, PP_FAILED_NEEDS_YOU, PP_OVERRIDDEN, PP_RETRIED };

// Fresh-eyes labels (contract §3.2)
export const FE_TICKET = { checked: true, saw: ['spec', 'diff'], spec_source: 'ticket', reviewer_kwant_id: 'k_iris' };
export const FE_TASK = { checked: true, saw: ['brief', 'diff'], spec_source: 'brief', reviewer_kwant_id: 'k_iris' };
export const FE_PR = fe;
export const FE_AUDIT_WRITTEN = { checked: true, saw: ['spec', 'result'], spec_source: 'written', reviewer_kwant_id: 'k_iris' };
export const FE_SAW_CHAT = { checked: false, saw: ['brief', 'diff'], spec_source: 'brief', reviewer_kwant_id: 'k_iris' };
export const FE_FAILED = { checked: false, saw: [], spec_source: 'none', reviewer_kwant_id: 'k_iris' };

// ---------------------------------------------------------------------------------------------
// review-runs-elsewhere (Oleks, Dec 7: "also this situation is very confusing!"). The fresh-eyes
// reviewer's engine couldn't run; nothing in the bot's branch is wrong.

/** The raw text the server put on the review row and its blocker before Part A (cut off, as on his screen). */
export const RAW_REVIEW_ERROR =
  "Builder's engine can't run a card turn with no tools, so it wasn't run (Execution failed: claude driver failed … grok CLI offered tools … so kwnt st";
const REVIEW_ERROR_ROWS = [...ALL_PASS.slice(0, 4), row('review', 'error', `Didn't finish: ${RAW_REVIEW_ERROR}`), ...ALL_PASS.slice(5)];
const reviewBlocker = { source: 'review', severity: 'high', title: `The fresh-eyes review didn't finish: ${RAW_REVIEW_ERROR}`, file: null, line: null };

/** An old card (before Part A): BLOCKED with only the failed review holding it, try 1, the bot isn't asked. */
export const PP_REVIEW_FAILED_OLD = {
  ...base, id: 'pp_f6d31ab98b194e1da481dee7aef6b2ba', status: 'blocked', checks: REVIEW_ERROR_ROWS, blockers: [reviewBlocker],
  card: inner([], { reviewer: { name: 'Builder', engine: 'grok', model: null }, error: RAW_REVIEW_ERROR, review_failed: true }),
};

/** After Part A: no reviewer here could run it. FAILED, the reviewers tried listed with short reasons. */
export const PP_REVIEW_COULDNT_RUN = {
  ...base, id: 'pp_review_none', status: 'failed', checks: REVIEW_ERROR_ROWS, blockers: [],
  card: inner([], {
    reviewer: { name: 'Builder', engine: 'grok', model: null },
    error: RAW_REVIEW_ERROR,
    review_failed: true,
    review_reason: 'Nothing here could run the review with tools off. Sign in to Claude or Codex in Settings › This space › Apps & accounts, then run the checks again.',
    review_tried: [
      { name: 'Iris', engine: 'claude', ran: false, why: 'its engine was busy past the time limit' },
      { name: 'Builder', engine: 'grok', ran: false, why: "its engine can't review with tools off" },
    ],
  }),
};

/** After Part A: Builder couldn't, Iris reviewed it instead. Clear. */
export const PP_REVIEW_ELSEWHERE = {
  ...base, id: 'pp_review_else', status: 'clear', checks: ALL_PASS,
  card: inner([NIT], {
    review_tried: [
      { name: 'Builder', engine: 'grok', ran: false, why: "its engine can't review with tools off" },
      { name: 'Iris', engine: 'claude', ran: true, why: null },
    ],
  }),
};

/** no-tools-unblocks: Builder's own engine couldn't turn tools off, so its review ran on Codex. Clear, one quiet line. */
export const PP_REVIEW_RAN_ON = {
  ...base, id: 'pp_review_ran_on', status: 'clear', checks: ALL_PASS,
  card: inner([NIT], {
    review_tried: [{ name: 'Builder', engine: 'grok', ran: true, why: null }],
    review_ran_on: { engine: 'Codex', held: false, line: "Builder's review ran on Codex (its own engine can't turn tools off)." },
  }),
};

/** While checking: Builder couldn't, kwant is trying Iris. Calm. */
export const PP_REVIEW_TRYING = {
  ...PP_CHECKING, id: 'pp_review_trying',
  card: { kind: 'prepush', reviewer, review_tried: [{ name: 'Builder', engine: 'grok', ran: false, why: "its engine can't review with tools off" }] },
};

/** The same old card after the person's "Run the checks again" (retried, the bot hasn't pushed yet). */
export const PP_REVIEW_FAILED_RETRIED = {
  ...PP_REVIEW_FAILED_OLD, id: 'pp_review_retried', status: 'retried', updated_at: PP_T0 + 4 * min,
  grant: { kind: 'retry', at: PP_T0 + 4 * min, expires_at: PP_T0 + 124 * min, used_at: null, card_id: 'pp_review_retried', next_card_id: null },
};

// ---------------------------------------------------------------------------------------------
// prepush-bots-fix (Oleks, Dec 14): the bot fixes every blocker itself. Kit's PR B fields: `fixing`, `try`,
// `max_tries`, `answers` (finding, answer, verdict, why, reviewer). The two findings are the ones on his screenshot.

const PKG_FINDING = {
  id: 'p1', source: 'packages', severity: 'high', title: 'New npm package `@types/react` is one letter off the popular preact',
  file: 'web/package.json', line: 18, detail: null, state: 'open',
};
const AUTH_FINDING = {
  id: 'r9', source: 'review', severity: 'high', title: 'Band DELETE has no auth', file: 'web/src/app/api/bands/[id]/route.ts', line: 14,
  detail: 'Anyone with a band id can delete it.', state: 'open',
};
const pkgBlocker = { source: 'packages', severity: 'high', title: PKG_FINDING.title, file: PKG_FINDING.file, line: PKG_FINDING.line };
const authBlocker = { source: 'review', severity: 'high', title: AUTH_FINDING.title, file: AUTH_FINDING.file, line: AUTH_FINDING.line };
const FIX_ROWS = [
  pass('secrets', 'No keys or tokens in the diff'),
  row('pkgs', 'hit', '1 new package to look at'),
  pass('tests', 'No tests removed, skipped or weakened'),
  pass('risk', 'Low risk'),
  row('review', 'hit', '1 finding to fix'),
  row('semgrep', 'not_installed', 'Not installed. Optional, never blocks a push.'),
];
const PKG_ANSWER = '@types/react is the type package for react itself, not a copy of preact.';

/** Check 1 of 5: two findings, the bot is fixing them. No answers yet. */
export const PP_FIXING = {
  ...base, id: 'pp_fixing', status: 'blocked', checks: FIX_ROWS, blockers: [pkgBlocker, authBlocker],
  fixing: true, try: 1, max_tries: 5, answers: [],
  card: inner([PKG_FINDING, AUTH_FINDING]),
};

/** Check 2 of 5: the auth finding is still open after a fix; the package finding was answered and the next check reviews it. */
export const PP_FIXING_ANSWERED = {
  ...PP_FIXING, id: 'pp_fixing2', tries: 2, try: 2, created_at: PP_T0 + 4 * min, updated_at: PP_T0 + 6 * min,
  answers: [{ finding: PKG_FINDING.title, answer: PKG_ANSWER, verdict: null, why: null }],
};

/** Check 3 of 5: the reviewer cleared the answer, so only the auth finding still holds the push. */
export const PP_FIXING_CLEARED = {
  ...PP_FIXING, id: 'pp_fixing3', tries: 3, try: 3, created_at: PP_T0 + 8 * min, updated_at: PP_T0 + 10 * min,
  checks: [FIX_ROWS[0], pass('pkgs', "No new package that doesn't exist"), ...FIX_ROWS.slice(2)],
  blockers: [authBlocker],
  card: inner([AUTH_FINDING]),
  answers: [{ finding: PKG_FINDING.title, answer: PKG_ANSWER, verdict: 'cleared', why: 'It is the official react types package.', reviewer: { name: 'Iris' } }],
};

/** kwant handed it off: the same finding open two checks in a row. One line per stuck finding, no try-again. */
export const PP_HANDED_OFF = {
  ...PP_FIXING_CLEARED, id: 'pp_handed', status: 'blocked', tries: 4, try: 4, needs_you: true, fixing: false,
  created_at: PP_T0 + 12 * min, updated_at: PP_T0 + 14 * min,
  answers: [
    ...PP_FIXING_CLEARED.answers,
    { finding: AUTH_FINDING.title, answer: 'The route sits behind the admin middleware.', verdict: 'open', why: 'The middleware matcher skips /api/bands, so the route is public.', reviewer: { name: 'Iris' } },
  ],
};

/** held-push-card-stays-current: the bot ended its turns without pushing a fix, so the push waits for the person at check 1. */
export const PP_STOPPED = { ...PP_FIXING, id: 'pp_stopped', needs_you: true, fixing: false, stopped_without_push: true };

/** A check couldn't run and kwant runs it again by itself (PR B step 4): calm, nothing to press. */
export const PP_RECHECKING = { ...PP_FAILED, id: 'pp_recheck', fixing: true, try: 1, max_tries: 5 };
/** The review couldn't run and kwant re-runs it with another reviewer. */
export const PP_REVIEW_RECHECKING = { ...PP_REVIEW_COULDNT_RUN, id: 'pp_review_recheck', fixing: true, try: 1, max_tries: 5 };
/** A server that says fixing but also needs_you: the bot still owns it, so no Needs you. */
export const PP_FIXING_SAYS_NEEDS = { ...PP_FIXING, id: 'pp_fixing_needs', needs_you: true };
