// kwant Life F3: Settings › Life (spec §9, §2.2, §2.4, §2.6, §6, §7, §13.5a; Lin review R4).
// The shapes below are the S2 contract as the spec writes it (`GET/PUT /api/spaces/:id/life`) plus the S4 source
// routes. Until Vega's S2 is on main, `lifeApi.ready` is false: the Life tab, the General row and the switch read
// make no network call, so a merge shows nothing. Tests and the screenshot harness replace `lifeSettingsSource`.

import { personFetch } from '../auth';
import { needsBitwardenFrom } from '../passwordStore';

/** The seven kinds Settings › Life can turn off (`life_kind_prefs.never`), in the design's order. */
export const LIFE_KINDS = ['trip', 'birthday_mine', 'birthday_theirs', 'appointment', 'renewal', 'return_by', 'parked'] as const;
export type LifeKind = (typeof LIFE_KINDS)[number];

export const LIFE_KIND_LABELS: Record<LifeKind, string> = {
  trip: 'Trips',
  birthday_mine: 'My birthday',
  birthday_theirs: 'Friends’ birthdays',
  appointment: 'Appointments',
  renewal: 'Renewals and trials',
  return_by: 'Returns',
  parked: 'Where I parked',
};

/** `GET/PUT /api/spaces/:id/life`. */
export interface LifeSettings {
  on: boolean;
  /** Non-critical nudges a day, 0–10 (default 3). */
  quiet_max: number;
  quiet_from: string;
  quiet_to: string;
  /** Public map and weather lookups (§7). Off: cards show Maps links only. */
  geo_on: boolean;
  prep_bot: string | null;
  /** true = kwant prepares this kind. The server stores the opposite in `life_kind_prefs.never`. */
  kinds: Record<LifeKind, boolean>;
  /** "MM-DD" (or "YYYY-MM-DD"), `parsed_by='person'` (§2.4). null: not told. */
  my_birthday: string | null;
  /** kwant Cloud (§13.5a): no kwant.si bot email, so no forward-address row. */
  hosted: boolean;
  /** Self-hosted, when a bot has an address: "Forward bookings to kwant" (§2.3a). */
  forward_address: string | null;
}

export type LifeSettingsPatch = Partial<Omit<LifeSettings, 'hosted' | 'forward_address' | 'kinds'>> & { kinds?: Partial<Record<LifeKind, boolean>> };

/** One row of `GET /api/life/sources`. `label` is already redacted by the server ("Google Calendar · …a3f9"). */
export interface LifeSource {
  id: string;
  kind: 'ics' | 'vcard' | 'mailbox' | 'bot_email' | 'letters' | 'chat' | string;
  label: string;
  enabled: boolean;
  last_sync_at: string | null;
  last_status: string | null;
  last_error: string | null;
  /** What the first read found in the next 4 months (optional; hidden when missing). */
  found?: { trips?: number; birthdays?: number; appointments?: number } | null;
}

export class LifeApiError extends Error {
  /** `reason` is S2's `code` (`bad_quiet_max`, `vault_locked`, …); older routes send `reason`. */
  constructor(message: string, readonly status: number, readonly reason: string | null = null, readonly canAccept = false) {
    super(message);
  }
  /** The server wants a choice before it keeps this here; `canAccept`: the person may keep it here anyway. */
  get needsBitwarden() {
    return this.reason === 'needs_bitwarden';
  }
  get locked() {
    return this.status === 423 || this.reason === 'vault_locked';
  }
}

/** Flip to true in the PR that wires S2 (Vega). Until then nothing here touches the network. */
export const lifeApi = { ready: false };

const enc = encodeURIComponent;

async function call<T>(url: string, method = 'GET', body?: unknown): Promise<T> {
  const res = await personFetch(url, body === undefined ? { method } : { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  if (res.status === 204) return undefined as T;
  const data = (await res.json().catch(() => null)) as Record<string, unknown> | null;
  if (!res.ok) {
    const needs = needsBitwardenFrom(res.status, data);
    if (needs) throw new LifeApiError(needs.message, res.status, 'needs_bitwarden', needs.can_accept);
    // S2 errors are {error, code}; S4 may still send {error, reason}.
    const reason = typeof data?.code === 'string' ? data.code : typeof data?.reason === 'string' ? data.reason : null;
    const msg = res.status === 403 ? ONLY_YOU : typeof data?.error === 'string' && data.error ? data.error : res.status === 423 ? VAULT_LOCKED : 'That didn’t work. Try again in a moment.';
    throw new LifeApiError(msg, res.status, reason);
  }
  return data as T;
}

export const ONLY_YOU = 'Only you can change Life, from your own sign-in.';
/** The choice before a calendar link is kept on this server: why, and that the link isn't lost. */
export const CALENDAR_SAVE_WHY =
  'Some bots here run commands without asking, so one of them could read a link saved on this server. With it, anyone can see this calendar, until you reset the link in your calendar.';
export const CALENDAR_STAYS = 'Your link stays in this form until it’s saved. Nothing was saved yet.';
export const CONTACTS_SAVE_WHY = 'Some bots here run commands without asking, so one of them could read a contacts file saved on this server.';
export const CONTACTS_STAY = 'Your file waits here until it’s saved. Nothing was saved yet.';
export const VAULT_LOCKED = 'Unlock the vault first. Nothing was forgotten.';

/** Fills what an older or partial server leaves out, so the screen reads one shape. */
export function parseLifeSettings(raw: unknown): LifeSettings | null {
  if (!raw || typeof raw !== 'object') return null;
  const d = raw as Record<string, unknown>;
  if (typeof d.on !== 'boolean') return null;
  const kindsRaw = (d.kinds && typeof d.kinds === 'object' ? d.kinds : {}) as Record<string, unknown>;
  const kinds = Object.fromEntries(LIFE_KINDS.map((k) => [k, kindsRaw[k] !== false])) as Record<LifeKind, boolean>;
  const hhmm = (v: unknown, dflt: string) => (typeof v === 'string' && /^\d{2}:\d{2}$/.test(v) ? v : dflt);
  return {
    on: d.on,
    quiet_max: clampQuiet(typeof d.quiet_max === 'number' ? d.quiet_max : 3),
    quiet_from: hhmm(d.quiet_from, '22:00'),
    quiet_to: hhmm(d.quiet_to, '07:00'),
    geo_on: d.geo_on !== false,
    prep_bot: typeof d.prep_bot === 'string' ? d.prep_bot : null,
    kinds,
    my_birthday: typeof d.my_birthday === 'string' && parseBirthday(d.my_birthday) ? d.my_birthday : null,
    hosted: d.hosted === true,
    forward_address: typeof d.forward_address === 'string' && d.forward_address ? d.forward_address : null,
  };
}

export const lifeSettingsSource = {
  async get(space: string): Promise<LifeSettings> {
    const s = parseLifeSettings(await call<unknown>(`/api/spaces/${enc(space)}/life`));
    if (!s) throw new LifeApiError('The server sent Life settings in a shape this app doesn’t know.', 500);
    return s;
  },
  async put(space: string, patch: LifeSettingsPatch): Promise<LifeSettings> {
    const s = parseLifeSettings(await call<unknown>(`/api/spaces/${enc(space)}/life`, 'PUT', patch));
    if (!s) throw new LifeApiError('The server sent Life settings in a shape this app doesn’t know.', 500);
    return s;
  },
  async sources(space: string): Promise<LifeSource[]> {
    const r = await call<{ sources?: LifeSource[] }>(`/api/life/sources?space=${enc(space)}`);
    return Array.isArray(r?.sources) ? r.sources : [];
  },
  /** `accept_risk`: the person chose to keep it on this server although some bot runs without asking. */
  async addSource(space: string, body: ({ kind: 'ics'; url: string } | { kind: 'vcard'; text: string; name: string }) & { accept_risk?: true }): Promise<LifeSource> {
    return call<LifeSource>(`/api/life/sources?space=${enc(space)}`, 'POST', body);
  },
  async removeSource(space: string, id: string): Promise<void> {
    await call<void>(`/api/life/sources/${enc(id)}?space=${enc(space)}`, 'DELETE');
  },
  async tell(space: string, text: string): Promise<void> {
    await call<unknown>(`/api/life/tell?space=${enc(space)}`, 'POST', { text });
  },
  /** S2: `{forgot: {…counts}, on: false}`. Afterwards Life is off with default settings; 423 `vault_locked` deletes nothing. */
  async forget(space: string): Promise<{ on: boolean }> {
    const r = await call<{ on?: unknown } | undefined>(`/api/spaces/${enc(space)}/life/data`, 'DELETE');
    return { on: r?.on === true };
  },
};

// ---------------------------------------------------------------------------
// Words and checks (pure, tested)

export const clampQuiet = (n: number) => Math.max(0, Math.min(10, Math.round(Number.isFinite(n) ? n : 3)));

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
export const MONTH_NAMES = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const DAYS_IN = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
export const daysIn = (month: number) => DAYS_IN[month - 1] ?? 31;

/** "01-02" or "1990-01-02" → {month: 1, day: 2}; anything else → null. */
export function parseBirthday(v: string | null | undefined): { month: number; day: number } | null {
  const m = /^(?:\d{4}-)?(\d{2})-(\d{2})$/.exec(v ?? '');
  if (!m) return null;
  const month = Number(m[1]);
  const day = Number(m[2]);
  if (month < 1 || month > 12 || day < 1 || day > daysIn(month)) return null;
  return { month, day };
}

export const birthdayValue = (month: number, day: number) => `${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
export function birthdayText(v: string | null): string | null {
  const b = parseBirthday(v);
  return b ? `${MONTHS[b.month - 1]} ${b.day}` : null;
}

export type CalendarCheck = { ok: true; url: string } | { ok: false; why: 'empty' | 'not_a_link' | 'calendar_page' };

/** Pages people copy by mistake: the calendar app itself, not its feed (design 06, open call 26). */
const CALENDAR_PAGES: Array<[RegExp, RegExp]> = [
  [/^calendar\.google\.com$/, /^\/calendar\/(u\/\d+\/)?r(\/|$)|^\/calendar\/?$|^\/calendar\/u\/\d+\/?$/],
  [/^(outlook\.live\.com|outlook\.office\.com|outlook\.office365\.com)$/, /^\/calendar(\/|$)/],
  [/^(www\.)?icloud\.com$/, /^\/calendar(\/|$)/],
];

/** webcal:// is taken as typed and becomes https:// (open call 26). The server still checks `public_only`. */
export function checkCalendarLink(input: string): CalendarCheck {
  const raw = input.trim();
  if (!raw) return { ok: false, why: 'empty' };
  const swapped = raw.replace(/^webcals?:\/\//i, 'https://');
  let u: URL;
  try {
    u = new URL(swapped);
  } catch {
    return { ok: false, why: 'not_a_link' };
  }
  if (u.protocol !== 'https:' && u.protocol !== 'http:') return { ok: false, why: 'not_a_link' };
  const host = u.hostname.toLowerCase();
  if (!/\.ics$/i.test(u.pathname) && CALENDAR_PAGES.some(([h, p]) => h.test(host) && p.test(u.pathname))) return { ok: false, why: 'calendar_page' };
  return { ok: true, url: u.toString() };
}

export const CALENDAR_WHY: Record<Exclude<CalendarCheck, { ok: true }>['why'], string> = {
  empty: 'Paste your calendar’s secret address first.',
  not_a_link: 'That isn’t a link. The calendar link starts with https:// or webcal://.',
  calendar_page: 'That’s the address of the calendar page, not the calendar link. The link you want ends in .ics, or starts with webcal://.',
};

/** "Found 2 trips, 3 birthdays and 6 appointments in the next 4 months." or null when nothing is known. */
export function foundLine(found: LifeSource['found']): string | null {
  if (!found) return null;
  const parts: string[] = [];
  const one = (n: number | undefined, s: string, p: string) => {
    if (typeof n === 'number' && n > 0) parts.push(`${n} ${n === 1 ? s : p}`);
  };
  one(found.trips, 'trip', 'trips');
  one(found.birthdays, 'birthday', 'birthdays');
  one(found.appointments, 'appointment', 'appointments');
  if (!parts.length) return 'Nothing coming up in the next 4 months yet.';
  const list = parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
  return `Found ${list} in the next 4 months.`;
}

/** The vCard is read on the person's device and sent as text (§13.5a: an upload is data, not a server path). */
export const VCARD_MAX_BYTES = 5 * 1024 * 1024;
export function checkVcard(name: string, size: number, text: string): string | null {
  if (size > VCARD_MAX_BYTES) return 'That file is over 5 MB. Export only your contacts and try again.';
  if (!/BEGIN:VCARD/i.test(text)) return `${name} isn’t a contacts file. Pick a .vcf file.`;
  return null;
}
