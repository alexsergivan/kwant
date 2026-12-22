// screen-control-s4a: "Let bots see and use this Mac's screen" (Settings › General › Computer) and "This Mac's
// screen" in a bot's tools. The states, their words and the server calls live here, apart from the components, so
// each state can be tested without a browser. Copy: Mira's autonomy/screen-control/design.md, parts 1 to 3,
// as changed in autonomy/screen-control-s4/design-check.md.
import { plainError } from './plainWords';

export type Grant = 'missing' | 'granted' | 'denied';
export type Pane = 'accessibility' | 'screen_recording';
export type HelperError = 'checksum' | 'network' | 'disk';

/** GET /api/screen, read strictly. */
export interface ScreenView {
  available: boolean;
  /** Why it can't be used here; null when it can. */
  reason: 'vm' | 'not_mac' | null;
  os: 'linux' | 'windows' | null;
  enabled: boolean;
  helper: { state: 'none' | 'downloading' | 'ready' | 'failed'; gotMb: number; totalMb: number | null; error: HelperError | null };
  permissions: Record<Pane, Grant>;
  /** Ids of the bots with the screen on, in every space. */
  botsOn: string[];
}

export const SCREEN_LABEL = 'Let bots see and use this Mac’s screen';
export const SCREEN_HINT = 'Bots you choose can see everything on your screen, and click and type in your apps. What they see goes to their AI model. They ask before clicking or typing, unless you pick Always allow.';
export const TOOL_NAME = 'This Mac’s screen';
/** How long an "Open System Settings" press keeps asking macOS again, and how often. */
export const WATCH_MS = 60_000;
export const WATCH_EVERY_MS = 2_000;
/** How often the download's size is read while it runs. */
export const DOWNLOAD_EVERY_MS = 1_000;

const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const oneOf = <T extends string>(v: unknown, all: readonly T[]): v is T => typeof v === 'string' && (all as readonly string[]).includes(v);
const size = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0;
const GRANTS = ['missing', 'granted', 'denied'] as const;

/** The answer, or null when it isn't one: a server without screen control answers with the app's page or a 404. */
export function parseScreen(data: unknown): ScreenView | null {
  const d = obj(data);
  const helper = obj(d?.helper);
  const permissions = obj(d?.permissions);
  if (!d || !helper || !permissions) return null;
  if (typeof d.available !== 'boolean' || typeof d.enabled !== 'boolean') return null;
  if (!oneOf(helper.state, ['none', 'downloading', 'ready', 'failed'] as const)) return null;
  if (!oneOf(permissions.accessibility, GRANTS) || !oneOf(permissions.screen_recording, GRANTS)) return null;
  if (!Array.isArray(d.bots_on) || !d.bots_on.every((id) => typeof id === 'string')) return null;
  return {
    available: d.available,
    reason: d.available ? null : d.reason === 'vm' ? 'vm' : 'not_mac',
    os: oneOf(d.os, ['linux', 'windows'] as const) ? d.os : null,
    enabled: d.enabled,
    helper: {
      state: helper.state,
      gotMb: size(helper.got_mb) ? helper.got_mb : 0,
      totalMb: size(helper.total_mb) && helper.total_mb > 0 ? helper.total_mb : null,
      error: oneOf(helper.error, ['checksum', 'network', 'disk'] as const) ? helper.error : null,
    },
    permissions: { accessibility: permissions.accessibility, screen_recording: permissions.screen_recording },
    botsOn: d.bots_on as string[],
  };
}

export type ScreenAnswer = { ok: true; view: ScreenView } | { ok: false; error: string };

const readJson = (res: Response) => res.json().catch(() => null) as Promise<unknown>;

/** What went wrong, in one plain line. */
async function why(res: Response | null, what: string, err?: unknown): Promise<string> {
  const said = res ? obj(await readJson(res))?.error : undefined;
  const p = plainError(res ? { message: typeof said === 'string' ? said : '', status: res.status } : err, { what, surface: 'toast' });
  return p.why ? `${p.head} ${p.why}` : p.head;
}

async function askScreen(path: string, body: unknown, what: string): Promise<ScreenAnswer> {
  let res: Response;
  try {
    res = await fetch(path, {
      method: 'POST',
      ...(body === undefined ? {} : { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }),
    });
  } catch (err) {
    return { ok: false, error: await why(null, what, err) };
  }
  if (!res.ok) return { ok: false, error: await why(res, what) };
  const view = parseScreen(await readJson(res));
  return view ? { ok: true, view } : { ok: false, error: await why(null, what, '') };
}

/** The state as the server knows it; null (draw nothing) on any other answer. */
export async function fetchScreen(): Promise<ScreenView | null> {
  try {
    const res = await fetch('/api/screen', { cache: 'no-store' });
    return res.ok ? parseScreen(await readJson(res)) : null;
  } catch {
    return null;
  }
}
export const saveScreen = (enabled: boolean) => askScreen('/api/screen', { enabled }, enabled ? 'turn this on' : 'turn this off');
/** Asks macOS again, and restarts a download that failed. */
export const checkScreen = () => askScreen('/api/screen/check', undefined, 'check again');

/** Opens that exact list in System Settings; null when it opened, else why not. */
export async function openPane(pane: Pane): Promise<string | null> {
  const byHand = 'Open it yourself and choose Privacy & Security.';
  try {
    const res = await fetch('/api/screen/open-settings', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ pane }),
    });
    return res.ok && obj(await readJson(res))?.ok === true ? null : `System Settings didn’t open. ${byHand}`;
  } catch (err) {
    return why(null, 'open System Settings', err);
  }
}

/** Whether this one bot may use the screen; null when the server doesn't say. */
export async function fetchBotScreen(botId: string): Promise<boolean | null> {
  try {
    const res = await fetch(`/api/kwants/${encodeURIComponent(botId)}/screen`, { cache: 'no-store' });
    const on = res.ok ? obj(await readJson(res))?.screen_enabled : null;
    return typeof on === 'boolean' ? on : null;
  } catch {
    return null;
  }
}

/** The bot dialog's Save: nothing to do while the switch is unchanged; true once the server says it holds. */
export async function saveBotScreen(botId: string, on: boolean | undefined): Promise<boolean> {
  if (on === undefined) return true;
  try {
    const res = await fetch(`/api/kwants/${encodeURIComponent(botId)}/screen`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ enabled: on }),
    });
    return res.ok && obj(await readJson(res))?.screen_enabled === on;
  } catch {
    return false;
  }
}
export const BOT_SCREEN_UNSAVED = 'Saved, but the switch for this Mac’s screen couldn’t be changed. Save again to retry.';
export const BOT_TOOLS_UNSAVED = 'Saved, but the tool servers and the switch for this Mac’s screen couldn’t be changed. Save again to retry.';

// ---------------------------------------------------------------------------------------------- the Settings row

export type RowKind = 'off' | 'checking' | 'getting' | 'failed' | 'gone' | 'needs' | 'ready' | 'vm' | 'not_mac';
export interface RowChip {
  tone: 'neutral' | 'preparing' | 'stopped' | 'isolated';
  label: string;
}
export interface RowView {
  kind: RowKind;
  chip: RowChip | null;
  /** The line under the hint; the panel and the bots line are drawn from the view itself. */
  line: string | null;
  checked: boolean;
  disabled: boolean;
}

const PANES: Pane[] = ['accessibility', 'screen_recording'];
export const allowedCount = (v: ScreenView) => PANES.filter((p) => v.permissions[p] === 'granted').length;
export const bothAllowed = (v: ScreenView) => allowedCount(v) === PANES.length;
/** The switch is on, the helper is there and macOS allows both. */
export const screenReady = (v: ScreenView) => v.available && v.enabled && v.helper.state === 'ready' && bothAllowed(v);

export const FAILED_HEAD = 'Couldn’t get the screen helper.';
const FAILED_WHY: Record<HelperError, string> = {
  checksum: 'The download didn’t match its check, so nothing was installed.',
  network: 'kwant couldn’t reach the download. Check your connection.',
  disk: 'kwant couldn’t save it on this Mac. Check that there’s free space.',
};
export const GONE_HEAD = 'The screen helper isn’t on this Mac.';
export const READY_LINE = 'Accessibility and Screen Recording are allowed.';
export const NO_BOT_LINE = 'No bot can use it yet. Turn it on in a bot’s tools.';

function unavailable(v: ScreenView): Pick<RowView, 'kind' | 'line'> {
  if (v.reason === 'vm') return { kind: 'vm', line: 'Unavailable in VM mode. Choose Local computer above to turn it on.' };
  const where = v.os === 'linux' ? 'Linux' : v.os === 'windows' ? 'Windows' : null;
  return { kind: 'not_mac', line: where ? `Unavailable: kwant is running on ${where} here, and this needs kwant on a Mac.` : 'Unavailable: this needs kwant on a Mac.' };
}

/** What the row shows. `pending` is the value being saved, shown until the server answers. */
export function rowView(v: ScreenView, pending: boolean | null = null): RowView {
  if (!v.available) return { ...unavailable(v), chip: null, checked: false, disabled: true };
  const on = pending ?? v.enabled;
  const row = { checked: on, disabled: false, line: null };
  if (!on) return { ...row, kind: 'off', chip: null };
  if (pending) return { ...row, kind: 'checking', chip: { tone: 'neutral', label: 'Checking…' } };
  switch (v.helper.state) {
    case 'downloading':
      return { ...row, kind: 'getting', chip: { tone: 'preparing', label: 'Getting ready' } };
    case 'failed':
      return { ...row, kind: 'failed', chip: null, line: FAILED_WHY[v.helper.error ?? 'network'] };
    case 'none':
      return { ...row, kind: 'gone', chip: null, line: 'Bots can’t use the screen until kwant gets it again.' };
  }
  const missing = PANES.length - allowedCount(v);
  if (missing) return { ...row, kind: 'needs', chip: { tone: 'stopped', label: needs(missing) } };
  return { ...row, kind: 'ready', chip: { tone: 'isolated', label: 'Ready' }, line: READY_LINE };
}
const needs = (n: number, of = 'permission') => `Needs ${n} ${of}${n === 1 ? '' : 's'}`;

const mb = (n: number) => String(Math.round(n * 10) / 10);
/** "4.1 of 12 MB"; null while the full size isn't known. */
export const downloadFigure = (h: ScreenView['helper']) => (h.totalMb === null ? null : `${mb(Math.min(h.gotMb, h.totalMb))} of ${mb(h.totalMb)} MB`);

export interface PermissionRow {
  pane: Pane;
  name: string;
  about: string;
  state: Grant;
  word: string;
}
const PANE_COPY: Record<Pane, { name: string; about: string }> = {
  accessibility: { name: 'Accessibility', about: 'Lets bots click and type in apps.' },
  screen_recording: { name: 'Screen Recording', about: 'Lets bots see everything on your screen.' },
};
const WORD: Record<Grant, string> = { missing: 'Not allowed yet', granted: 'Allowed', denied: 'Turned off in System Settings' };
export const permissionRows = (v: ScreenView): PermissionRow[] =>
  PANES.map((pane) => ({ pane, ...PANE_COPY[pane], state: v.permissions[pane], word: WORD[v.permissions[pane]] }));

const NAMES_SHOWN = 3;
/** Who can use it: the bots of this space by name, the rest (other spaces) as a count. Null with no bot. */
export function botsLine<B extends { id: string; name: string }>(botsOn: string[], bots: B[]): { shown: B[]; text: string } | null {
  const n = botsOn.length;
  if (n === 0) return null;
  const head = `On for ${n} ${n === 1 ? 'bot' : 'bots'}`;
  const here = botsOn.flatMap((id) => bots.find((b) => b.id === id) ?? []);
  if (here.length === 0) return { shown: [], text: n === 1 ? `${head} in another space.` : `${head} in other spaces.` };
  const shown = here.slice(0, NAMES_SHOWN);
  const parts = shown.map((b) => b.name);
  if (n > shown.length) parts.push(`${n - shown.length} more`);
  const list = parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
  return { shown, text: `${head}: ${list}.` };
}

/** What the live region says when the state changes; never per download step, and nothing on the first look. */
export function screenNews(prev: ScreenView | null, next: ScreenView | null): string | null {
  if (!prev || !next) return null;
  const was = rowView(prev).kind;
  const now = rowView(next).kind;
  if (now === 'needs' && (was !== now || allowedCount(prev) !== allowedCount(next))) return `macOS permissions: ${allowedCount(next)} of 2 allowed.`;
  if (was === now) return null;
  if (now === 'getting') return 'Getting the screen helper.';
  if (now === 'ready') return `Ready. ${READY_LINE}`;
  return null;
}

// ------------------------------------------------------------------------------------------------ the tools row

export interface ToolsRowView {
  sub: string;
  warn: boolean;
  /** Shows "Open Settings" after the line. */
  link: boolean;
  /** Off for every bot in Settings: the bot's own choice shows, but can't be changed here. */
  disabled: boolean;
}
const IN_SETTINGS = 'in Settings › General › Computer.';

/** A bot's "This Mac's screen" row; null (no row) where the screen can't be used at all. */
export function toolsRowView(v: ScreenView | null, on: boolean, approvalsOff: boolean): ToolsRowView | null {
  if (!v?.available) return null;
  if (!v.enabled) return { sub: `Off for every bot ${IN_SETTINGS}`, warn: false, link: true, disabled: true };
  if (on && !screenReady(v)) {
    const sub =
      v.helper.state === 'downloading'
        ? `Getting ready ${IN_SETTINGS}`
        : v.helper.state !== 'ready'
          ? `Needs the screen helper. Get it ${IN_SETTINGS}`
          : `${needs(2 - allowedCount(v), 'macOS permission')} ${IN_SETTINGS}`;
    return { sub, warn: v.helper.state !== 'downloading', link: true, disabled: false };
  }
  return {
    sub: approvalsOff
      ? 'Sees everything on your screen without asking (approvals off). Clicks and typing still ask you.'
      : 'Sees everything on your screen. Clicks and types after you allow.',
    warn: false,
    link: false,
    disabled: false,
  };
}
