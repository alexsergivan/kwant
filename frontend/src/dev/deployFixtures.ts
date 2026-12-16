// kd3a: one deployment per card state and variant, shaped as kd2 will send it (raw JSON, run through
// parseDeployment). Sample data is invented, as in design.md: the Novak Bakery space, novak-bakery.si, every
// commit id, time and file name. kwant.si (Cloudflare Pages, a command target) and booktun.ing (SSH, Tier A) are
// the dogfood targets from RFC §15. Times are Dec 9 2026, UTC.

import { parseDeployment, type Deployment } from './deploy';

const KWANT = {
  name: 'kwant.si',
  environment: 'production',
  kind: 'command',
  tier: null,
  platform: 'cloudflare_pages',
  site_kind: 'static',
  transport: 'Cloudflare Pages, project kwant-si',
  url: 'https://kwant.si/',
};

const BOOKTUNING = {
  name: 'booktun.ing',
  environment: 'production',
  kind: 'ssh',
  tier: 'A',
  platform: null,
  site_kind: 'static',
  transport: 'SSH, deploy@booktun.ing, /srv/booktuning',
  url: 'https://booktun.ing/',
};

const NOVAK_FTP = {
  name: 'novak-bakery.si',
  environment: 'production',
  kind: 'ftp',
  tier: 'D',
  platform: null,
  site_kind: 'wordpress',
  transport: 'FTP, ftp.novak-bakery.si, the novak theme folder',
  url: 'https://novak-bakery.si/',
  allow_plain_ftp_by: 'Oleks',
  allow_plain_ftp_at: '2026-12-03T10:00:00Z',
};

const NOVAK_SFTP = {
  ...NOVAK_FTP,
  kind: 'sftp',
  tier: 'B',
  transport: 'SFTP, novak@host.example.si, /public_html',
  allow_plain_ftp_by: null,
  allow_plain_ftp_at: null,
};

const MENU_FTP = {
  name: 'menu.novak-bakery.si',
  environment: 'production',
  kind: 'ftp',
  tier: 'D',
  platform: null,
  site_kind: 'static',
  transport: 'FTP, ftp.novak-bakery.si, /menu',
  url: 'https://menu.novak-bakery.si/',
  allow_plain_ftp_by: 'Oleks',
  allow_plain_ftp_at: '2026-12-03T10:00:00Z',
};

const KWANT_PLAN = {
  counts: { added: 4, changed: 17, removed: 1 },
  bytes: 1_400_000,
  commits: [
    { sha: '7f3b2d1a90', title: 'Ship step page in the docs' },
    { sha: 'c2e90b4e11', title: 'Pricing: free core, no Pro marks' },
    { sha: 'a18f6d3c07', title: 'Fix the Nebula header on phones' },
  ],
  files: [
    'docs/ship-step/index.html',
    'docs/ship-step/shot-1.png',
    'docs/ship-step/shot-2.png',
    'pricing/index.html',
    'assets/nebula.css',
    'assets/app.js',
    'index.html',
    'docs/index.html',
    'docs/goals/index.html',
    'docs/lane/index.html',
    'blog/index.html',
    'blog/0-12-2/index.html',
    'assets/fonts.css',
    'assets/header.js',
    'sitemap.xml',
    'robots.txt',
    'feed.xml',
    'docs/deploy/index.html',
    'docs/deploy/targets.png',
    'about/index.html',
    'press/index.html',
    'old/pro.html',
  ],
  non_atomic_seconds: null,
};

const KWANT_BASE = {
  kind: 'deploy',
  bot: 'Ada',
  created_at: '2026-12-09T12:44:00Z',
  target: KWANT,
  plan: KWANT_PLAN,
  based_on: { sha: 'd41c0a7e55', live_since: '2026-12-06T09:30:00Z' },
  commit_sha: '7f3b2d1a90',
  started_by_kind: 'bot',
  health: { url: 'https://kwant.si/', status: 200, shows: 'Free core', within_s: 120 },
  staging: {
    name: 'staging.kwant-si.pages.dev',
    live_since: '2026-12-09T12:41:00Z',
    result: 'answered 200 and shows “Ship step”',
    screenshot_id: 'shot-staging-1',
    screenshot_by: 'Rigel',
    screenshot_at: '2026-12-09T12:41:00Z',
  },
};

const ALLOWED = { approved_by: 'Oleks', approved_at: '2026-12-09T12:45:00Z' };
const BUILT = { build_label: 'npm run build, 38 s', built_at: '2026-12-09T12:45:40Z', files_total: 22 };
const FAILING = {
  attempts: [
    { at: '2026-12-09T12:46:20Z', status: 502, latency_ms: 30, body_match: false },
    { at: '2026-12-09T12:47:00Z', status: 502, latency_ms: 28, body_match: false },
    { at: '2026-12-09T12:48:10Z', status: 502, latency_ms: 31, body_match: false },
  ],
  passed_at: null,
  failing_since: '2026-12-09T12:46:20Z',
};
const ROLLBACK_TO = { to: { sha: 'd41c0a7e55', live_since: '2026-12-06T09:30:00Z' }, approved_by: 'Oleks', approved_at: '2026-12-09T12:50:00Z', estimate_s: 20 };

const BOOKTUNING_BASE = {
  kind: 'deploy',
  bot: 'Ada',
  created_at: '2026-12-09T15:02:00Z',
  target: BOOKTUNING,
  plan: {
    counts: { added: 0, changed: 5, removed: 0 },
    bytes: 210_000,
    commits: [
      { sha: 'b7d41e8f02', title: 'Gift this book: December tag' },
      { sha: '4c11a9e0d3', title: 'Footer disclosure wording' },
    ],
    files: ['index.html', 'playlist/index.html', 'static/js/kofi-ask.js', 'static/css/site.css', 'footer.html'],
  },
  based_on: { sha: '5e0a9c1b44', live_since: '2026-12-08T11:52:00Z' },
  commit_sha: 'b7d41e8f02',
  started_by_kind: 'bot',
  health: { url: 'https://booktun.ing/', status: 200, shows: 'booktun.ing', within_s: 120 },
  staging: null,
};

const NOVAK_PLAN = {
  title: 'Update the theme on novak-bakery.si',
  counts: { added: 2, changed: 9, removed: 0 },
  bytes: 640_000,
  commits: [
    { sha: '9c4d2aa813', title: 'Christmas opening hours' },
    { sha: '51f0b7c2e9', title: 'Bigger menu photos on phones' },
  ],
  files: [
    'wp-content/themes/novak/style.css',
    'wp-content/themes/novak/header.php',
    'wp-content/themes/novak/footer.php',
    'wp-content/themes/novak/hours.php',
    'wp-content/themes/novak/functions.php',
    'wp-content/themes/novak/menu.php',
    'wp-content/themes/novak/img/menu-1.webp',
    'wp-content/themes/novak/img/menu-2.webp',
    'wp-content/themes/novak/js/menu.js',
    'wp-content/themes/novak/index.php',
    'wp-content/themes/novak/page-hours.php',
  ],
  non_atomic_seconds: 20,
};

const NOVAK_BASE = {
  kind: 'deploy',
  bot: 'Ada',
  created_at: '2026-12-09T10:12:00Z',
  plan: NOVAK_PLAN,
  based_on: { sha: '3b81e0f4a2', live_since: '2026-11-28T16:00:00Z' },
  commit_sha: '9c4d2aa813',
  started_by_kind: 'bot',
  health: { url: 'https://novak-bakery.si/', status: 200, shows: 'Novak Bakery', within_s: 120 },
  staging: null,
};

/** Raw shapes, as kd2 sends them, keyed by card state (and variant). */
export const RAW_DEPLOY_FIXTURES: Record<string, Record<string, unknown>> = {
  planning: { ...KWANT_BASE, id: 'dep-planning', state: 'planned', plan: null, staging: null },
  approval: { ...KWANT_BASE, id: 'dep-approval', state: 'awaiting_approval' },
  approval_ftp: {
    ...NOVAK_BASE,
    id: 'dep-approval-ftp',
    state: 'awaiting_approval',
    target: MENU_FTP,
    plan: { ...NOVAK_PLAN, title: 'Christmas hours on menu.novak-bakery.si', counts: { added: 0, changed: 3, removed: 0 }, bytes: 48_000, files: ['index.html', 'hours.html', 'menu.css'], non_atomic_seconds: 4 },
    backup_bytes: 52_000,
    backup_files: 3,
  },
  approval_wordpress: { ...NOVAK_BASE, id: 'dep-approval-wp', state: 'awaiting_approval', target: NOVAK_SFTP },
  approval_wordpress_ftp: { ...NOVAK_BASE, id: 'dep-approval-wp-ftp', state: 'awaiting_approval', target: NOVAK_FTP, backup_bytes: 2_100_000, backup_files: 11 },
  approval_drift: {
    ...BOOKTUNING_BASE,
    id: 'dep-approval-drift',
    state: 'awaiting_approval',
    drift: { files: ['.htaccess', 'robots.txt', 'static/og.png'], found: 'plan', at: '2026-12-09T15:01:00Z', kept_release_id: 'rel-drift-1' },
  },
  superseded: { ...KWANT_BASE, id: 'dep-superseded', state: 'superseded', superseded_by: 'dep-approval', superseded_at: '2026-12-09T12:47:00Z' },
  declined: { ...KWANT_BASE, id: 'dep-declined', state: 'declined', declined_by: 'Oleks', declined_at: '2026-12-09T12:46:00Z' },
  cancelled: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-cancelled',
    state: 'cancelled',
    cancelled_by: 'Oleks',
    cancelled_at: '2026-12-09T12:46:00Z',
    progress: { ...BUILT, files_done: 9, bytes_done: 600_000 },
  },
  cancelled_build: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-cancelled-build',
    state: 'cancelled',
    cancelled_by: 'Oleks',
    cancelled_at: '2026-12-09T12:45:10Z',
    progress: { build_label: 'npm run build' },
  },
  drift_detected: {
    ...BOOKTUNING_BASE,
    ...ALLOWED,
    approved_at: '2026-12-09T15:03:00Z',
    id: 'dep-drift',
    state: 'drift_detected',
    progress: { build_label: 'make site, 12 s', built_at: '2026-12-09T15:03:20Z', files_total: 5, files_done: 5, uploaded_at: '2026-12-09T15:05:40Z' },
    drift: { files: ['.htaccess', 'robots.txt', 'static/og.png'], found: 'activation', at: '2026-12-09T15:04:00Z', kept_release_id: 'rel-drift-2' },
  },
  building: { ...KWANT_BASE, ...ALLOWED, id: 'dep-building', state: 'building', progress: { build_label: 'npm run build' } },
  uploading: { ...KWANT_BASE, ...ALLOWED, id: 'dep-uploading', state: 'uploading', progress: { ...BUILT, files_done: 14, bytes_done: 900_000 } },
  verifying: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-verifying',
    state: 'verifying',
    progress: { ...BUILT, files_done: 22, uploaded_at: '2026-12-09T12:46:05Z', activating_at: '2026-12-09T12:46:10Z', activated_at: '2026-12-09T12:46:14Z', check_try: 1, check_tries: 3, check_elapsed_s: 4 },
  },
  succeeded: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-succeeded',
    state: 'succeeded',
    finished_at: '2026-12-09T12:47:00Z',
    duration_s: 112,
    verification: {
      attempts: [{ at: '2026-12-09T12:47:00Z', status: 200, latency_ms: 180, body_match: true }],
      passed_at: '2026-12-09T12:47:00Z',
      screenshot_id: 'shot-live-1',
      screenshot_by: 'Rigel',
      screenshot_at: '2026-12-09T12:47:00Z',
    },
  },
  failed_before_activation: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-failed-before',
    state: 'failed_before_activation',
    error_kind: 'build',
    finished_at: '2026-12-09T12:45:30Z',
    error_detail: 'npm run build\n> astro build\n[error] docs/ship-step/index.md:14: image ./shot-3.png not found\nexit code 1',
  },
  failed_after_activation: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-failed-after',
    state: 'failed_after_activation',
    finished_at: '2026-12-09T12:49:00Z',
    verification: FAILING,
    rollback: { to: ROLLBACK_TO.to, estimate_s: 20 },
    error_detail: 'GET https://kwant.si/ -> 502 Bad Gateway (30 ms)\nGET https://kwant.si/ -> 502 Bad Gateway (28 ms)\nGET https://kwant.si/ -> 502 Bad Gateway (31 ms)',
  },
  rolling_back: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-rolling-back',
    state: 'rolling_back',
    verification: FAILING,
    rollback: { ...ROLLBACK_TO, found_at: '2026-12-09T12:50:05Z', switch_fraction: 0.4 },
  },
  rolled_back: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-rolled-back',
    state: 'rolled_back',
    verification: FAILING,
    finished_at: '2026-12-09T12:51:00Z',
    rollback: { ...ROLLBACK_TO, found_at: '2026-12-09T12:50:05Z', switched_at: '2026-12-09T12:50:20Z', passed_at: '2026-12-09T12:51:00Z', duration_s: 24 },
  },
  rollback_failed: {
    ...KWANT_BASE,
    ...ALLOWED,
    id: 'dep-rollback-failed',
    state: 'rollback_failed',
    verification: FAILING,
    error_kind: 'credential',
    finished_at: '2026-12-09T12:50:00Z',
    rollback: ROLLBACK_TO,
    error_detail: 'wrangler pages deployment rollback\n✘ [ERROR] Authentication error [code: 10000]',
  },
  rollback_failed_host_key: {
    ...BOOKTUNING_BASE,
    ...ALLOWED,
    id: 'dep-rollback-failed-hk',
    state: 'rollback_failed',
    error_kind: 'host_key_changed',
    finished_at: '2026-12-09T15:20:00Z',
    rollback: { to: { sha: '5e0a9c1b44', live_since: '2026-12-08T11:52:00Z' }, approved_by: 'Oleks', approved_at: '2026-12-09T15:19:00Z' },
    error_detail: 'ssh deploy@booktun.ing\nWARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed.',
  },
  rollback_failed_network: {
    ...BOOKTUNING_BASE,
    ...ALLOWED,
    id: 'dep-rollback-failed-net',
    state: 'rollback_failed',
    error_kind: 'network',
    finished_at: '2026-12-09T15:20:00Z',
    rollback: { to: { sha: '5e0a9c1b44', live_since: '2026-12-08T11:52:00Z' }, approved_by: 'Oleks', approved_at: '2026-12-09T15:19:00Z' },
    error_detail: 'ssh: connect to host booktun.ing port 22: Connection timed out',
  },
  rollback_failed_disk_full: {
    ...BOOKTUNING_BASE,
    ...ALLOWED,
    id: 'dep-rollback-failed-disk',
    state: 'rollback_failed',
    error_kind: 'disk_full',
    finished_at: '2026-12-09T15:20:00Z',
    rollback: { to: { sha: '5e0a9c1b44', live_since: '2026-12-08T11:52:00Z' }, approved_by: 'Oleks', approved_at: '2026-12-09T15:19:00Z' },
    error_detail: 'cp -al releases/5e0a9c1b44 releases/.next\ncp: cannot create directory: No space left on device',
  },
  rollback_failed_unknown: {
    ...BOOKTUNING_BASE,
    ...ALLOWED,
    id: 'dep-rollback-failed-unknown',
    state: 'rollback_failed',
    error_kind: null,
    finished_at: '2026-12-09T15:20:00Z',
    rollback: { to: { sha: '5e0a9c1b44', live_since: '2026-12-08T11:52:00Z' }, approved_by: 'Oleks', approved_at: '2026-12-09T15:19:00Z' },
    error_detail: 'rollback helper exited with code 2',
  },
};

/** Every fixture key, in the order the shots and the design list them. */
export const DEPLOY_FIXTURE_KEYS = Object.keys(RAW_DEPLOY_FIXTURES);

export function deployFixture(key: string): Deployment {
  const d = parseDeployment(RAW_DEPLOY_FIXTURES[key]);
  if (!d) throw new Error(`deploy fixture ${key} does not parse`);
  return d;
}
