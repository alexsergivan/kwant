// kwant Life "Get to know you" (onboarding spec §1.2, §2, §3, §5.5–5.6, §9; slice G1j).
// The client for steps 0–4 and the Today entry. Shapes are the spec's; G1a's onboarding route is real, the about,
// people, Composio and Notion routes land with G1b–G1g. Until then the screens call the spec's routes anyway: Life is
// hidden on main (`lifeApi.ready` is false), and the browser check answers every route from fixtures.

import { personFetch } from '../auth';
import { LifeApiError, type LifeSettings, type LifeSettingsPatch } from './settings';

export const STEPS = ['hello', 'you', 'people', 'apps', 'nudge', 'found', 'done'] as const;
export type Step = (typeof STEPS)[number];

/** The six steps the progress shows (done is the end, not a step). */
export const STEP_LABELS: Record<Exclude<Step, 'done'>, string> = {
  hello: 'Hello',
  you: 'You',
  people: 'Your people',
  apps: 'Your apps',
  nudge: 'Nudges',
  found: 'What I found',
};
export const SHOWN_STEPS = ['hello', 'you', 'people', 'apps', 'nudge', 'found'] as const;
export type ShownStep = (typeof SHOWN_STEPS)[number];

export type TileState = 'not_connected' | 'needs_key' | 'needs_project_key' | 'cloud_off' | 'connected' | 'reconnect_to_send' | 'error' | 'skipped';
export type TileRoute = 'quick' | 'link' | 'imap' | 'upload' | 'token';

export interface Tile {
  id: string;
  group: 'calendar' | 'email' | 'notes' | 'people' | 'tasks' | string;
  kind: string;
  name: string;
  /** Ada's line, "A · B · C": the client shows each part on its own row. */
  meta: string;
  reads: string;
  sends: boolean;
  kept: 'kwant' | 'composio';
  route: TileRoute;
  state: TileState;
  source_id?: string;
  seen?: { events?: number; trips?: number; birthdays?: number };
}

/** "My bots may use it too" as the server has it (#2574): on is a saved grant, waiting is a sign-in not finished yet. */
export interface BotsAnswer {
  state: 'on' | 'waiting' | 'off';
  on: boolean;
  /** Waiting only: where the person signs in for their bots. */
  url: string | null;
  /** A sentence for the person, when the server has one. */
  message: string | null;
}
/** One source's grant from `GET /api/life/sources`; `offered` is false where bots can't have it (kwant Cloud). */
export interface BotsSeen {
  offered: boolean;
  on: boolean;
}

export interface Onboarding {
  step: Step;
  skipped: Step[];
  later_at: string | null;
  done_at: string | null;
  started_at: string | null;
  first_read_at: string | null;
  life_on: boolean;
  can_quick_connect: { mode: string; reason: 'needs_key' | 'needs_project_key' | 'cloud_off' | null };
  tiles: Tile[];
}

export interface OnboardingChange {
  step?: Step;
  skip?: boolean;
  skip_tile?: string;
  back?: boolean;
  later?: boolean;
}

export const FOCUS = [
  { key: 'trips', label: 'Trips' },
  { key: 'birthdays', label: 'Birthdays' },
  { key: 'appointments', label: 'Appointments' },
  { key: 'bills', label: 'Bills' },
] as const;
export type Focus = (typeof FOCUS)[number]['key'] | 'everything';

export interface AboutFact {
  key: string;
  value: unknown;
  statement?: string;
  source?: string;
  updated_at?: string;
}

/** Day keys in the server's order (G1b `about.rs` DAYS). */
export const DAY_KEYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
export type DayKey = (typeof DAY_KEYS)[number];
export const WEEKDAYS: DayKey[] = ['mon', 'tue', 'wed', 'thu', 'fri'];

/** G1b's `work_hours`, both ways: PUT sends this object (`deny_unknown_fields`). */
export interface WorkHours {
  from: string;
  to: string;
  days: DayKey[];
}
export const WORK_DEFAULT: WorkHours = { from: '09:00', to: '18:00', days: WEEKDAYS };

const HHMM = /^([01]\d|2[0-3]):[0-5]\d$/;

/** Days kept in the server's order, unknown ones dropped, no repeats. */
const orderDays = (days: readonly string[]): DayKey[] => DAY_KEYS.filter((d) => days.includes(d));

/**
 * A saved `work_hours` fact's value as GET /api/life/about hands it back: `"09:00-18:00 mon,tue,wed,thu,fri"`
 * (G1b `about.rs` work_hours). Anything else reads as not told, so the step falls back to the 9–18 pre-fill.
 */
export function parseWorkHours(v: unknown): WorkHours | null {
  if (typeof v !== 'string') return null;
  const m = /^(\d{2}:\d{2})-(\d{2}:\d{2}) ([a-z,]+)$/.exec(v.trim());
  if (!m || !HHMM.test(m[1]) || !HHMM.test(m[2]) || m[1] === m[2]) return null;
  const days = orderDays(m[3].split(','));
  return days.length ? { from: m[1], to: m[2], days } : null;
}

/** The PUT body's `work_hours`, exactly `{from, to, days}`. */
export const workHoursBody = (w: WorkHours): WorkHours => ({ from: w.from, to: w.to, days: orderDays(w.days) });

const DAY_NAMES: Record<DayKey, string> = { mon: 'Monday', tue: 'Tuesday', wed: 'Wednesday', thu: 'Thursday', fri: 'Friday', sat: 'Saturday', sun: 'Sunday' };

/** "Monday to Friday" for the usual week, else "Monday, Wednesday and Friday". */
export function workDaysText(days: readonly string[]): string {
  const d = orderDays(days);
  if (d.join() === WEEKDAYS.join()) return 'Monday to Friday';
  if (d.length === 7) return 'every day';
  const names = d.map((k) => DAY_NAMES[k]);
  return names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}` : names[0] ?? 'Monday to Friday';
}

export const sameWorkHours = (a: WorkHours | null, b: WorkHours | null): boolean =>
  !!a && !!b && a.from === b.from && a.to === b.to && orderDays(a.days).join() === orderDays(b.days).join();

export interface AboutPatch {
  name?: string | null;
  home?: string | null;
  apply_everywhere?: boolean;
  focus?: Focus | null;
  /** G1b's shape, `{from:"09:00", to:"18:00", days:["mon",…]}`; sent only after the person confirms it. */
  work_hours?: WorkHours | null;
}

export interface Person {
  id: string;
  name: string;
  relation?: string | null;
  birthday?: string | null;
  email?: string | null;
  /** G1d: `person` (typed here) or `contacts` (a contacts file or Gmail's people). */
  origin?: 'person' | 'contacts' | string;
}

/** `PATCH /api/life/people/:id`: only what changed; `email: null` clears it. */
export type PersonPatch = Partial<Pick<Person, 'name' | 'relation' | 'birthday' | 'email'>>;

export const RELATIONS = ['Partner', 'Family', 'Friend', 'Kid', 'Other'] as const;
export const MAX_PEOPLE = 200;
export const NAME_MAX = 60;
export const HOME_MAX = 80;
export const RELATION_MAX = 40;

/** What a contacts file brought: `overCap` is only who was left out because the list is full. */
export interface Imported {
  imported: number;
  overCap: number;
}

/** What the contacts tile says after a file. */
export function contactsSaid(r: Imported, next: Pick<Person, 'name' | 'birthday'> | null): string {
  const full = r.overCap ? `Your list is full at ${MAX_PEOPLE}, so I left ${r.overCap} out.` : '';
  if (!r.imported) return full || 'No birthdays in that file. Add them one by one above.';
  const found = `Found ${r.imported} ${r.imported === 1 ? 'birthday' : 'birthdays'}.${next ? ` Next up: ${next.name}, ${birthdayText(next.birthday)}.` : ''}`;
  return full ? `${found} ${full}` : found;
}

export interface NotionPage {
  id: string;
  title: string;
}

const enc = encodeURIComponent;
const q = (space: string) => `space=${enc(space)}`;

export interface SendOptions {
  /** The page is hiding or closing: let the request outlive it (a held forget sent on the way out). */
  keepalive?: boolean;
}

async function call<T>(url: string, method = 'GET', body?: unknown, raw?: { type: string; text: string }, opts: SendOptions = {}): Promise<T> {
  const init: RequestInit = raw
    ? { method, headers: { 'content-type': raw.type }, body: raw.text }
    : body === undefined
      ? { method }
      : { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) };
  const res = await personFetch(url, opts.keepalive ? { ...init, keepalive: true } : init);
  if (res.status === 204) return undefined as T;
  const data = (await res.json().catch(() => null)) as Record<string, unknown> | null;
  if (!res.ok) {
    const reason = typeof data?.code === 'string' ? data.code : typeof data?.reason === 'string' ? data.reason : null;
    // The key and link routes send the sentence in `message` and only a code in `error`.
    const said = [data?.message, data?.error].find((m) => typeof m === 'string' && m && m !== reason);
    const msg = typeof said === 'string' ? said : TRY_AGAIN;
    throw new LifeApiError(msg, res.status, reason);
  }
  return data as T;
}

/** Fills what an older or partial answer leaves out, so the screens read one shape. */
/** The toolkit names Composio still holds (`["gmail"]`), from any answer; anything else reads as none. */
export const leftOf = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string' && /^[a-z0-9_]{1,40}$/.test(x)) : []);

export function parseOnboarding(raw: unknown): Onboarding | null {
  if (!raw || typeof raw !== 'object') return null;
  const d = raw as Record<string, unknown>;
  if (typeof d.step !== 'string' || !(STEPS as readonly string[]).includes(d.step)) return null;
  const str = (v: unknown) => (typeof v === 'string' && v ? v : null);
  const cq = (d.can_quick_connect && typeof d.can_quick_connect === 'object' ? d.can_quick_connect : {}) as Record<string, unknown>;
  return {
    step: d.step as Step,
    skipped: Array.isArray(d.skipped) ? (d.skipped.filter((s) => (STEPS as readonly unknown[]).includes(s)) as Step[]) : [],
    later_at: str(d.later_at),
    done_at: str(d.done_at),
    started_at: str(d.started_at),
    first_read_at: str(d.first_read_at),
    life_on: d.life_on === true,
    can_quick_connect: { mode: typeof cq.mode === 'string' ? cq.mode : 'none', reason: (str(cq.reason) as Onboarding['can_quick_connect']['reason']) ?? null },
    tiles: Array.isArray(d.tiles) ? (d.tiles.filter((t) => t && typeof t === 'object' && typeof (t as Tile).id === 'string') as Tile[]) : [],
  };
}

export const onboardingSource = {
  async get(space: string): Promise<Onboarding> {
    const o = parseOnboarding(await call<unknown>(`/api/life/onboarding?${q(space)}`));
    if (!o) throw new LifeApiError('The server sent Get to know you in a shape this app doesn’t know.', 500);
    return o;
  },
  async put(space: string, change: OnboardingChange): Promise<Onboarding> {
    const o = parseOnboarding(await call<unknown>(`/api/life/onboarding?${q(space)}`, 'PUT', change));
    if (!o) throw new LifeApiError('The server sent Get to know you in a shape this app doesn’t know.', 500);
    return o;
  },
  async about(space: string): Promise<AboutFact[]> {
    const r = await call<{ facts?: AboutFact[] }>(`/api/life/about?${q(space)}`);
    return Array.isArray(r?.facts) ? r.facts : [];
  },
  /** `{location_differs: "<old>"}` asks "Use <new> everywhere?" before resending with `apply_everywhere`. */
  async putAbout(space: string, patch: AboutPatch): Promise<{ location_differs?: string }> {
    return (await call<{ location_differs?: string } | undefined>(`/api/life/about?${q(space)}`, 'PUT', patch)) ?? {};
  },
  async people(space: string): Promise<Person[]> {
    const r = await call<{ people?: Person[] }>(`/api/life/people?${q(space)}`);
    return Array.isArray(r?.people) ? r.people : [];
  },
  async addPerson(space: string, p: Omit<Person, 'id'>): Promise<Person> {
    return call<Person>(`/api/life/people?${q(space)}`, 'POST', p);
  },
  async removePerson(space: string, id: string, opts?: SendOptions): Promise<void> {
    await call<void>(`/api/life/people/${enc(id)}?${q(space)}`, 'DELETE', undefined, undefined, opts);
  },
  async patchPerson(space: string, id: string, patch: PersonPatch): Promise<Person> {
    return call<Person>(`/api/life/people/${enc(id)}?${q(space)}`, 'PATCH', patch);
  },
  /** G1b: forgets one About key (`name`, `home`, … or `note:<id>`) and answers the facts that are left. */
  async forgetAbout(space: string, key: string, opts?: SendOptions): Promise<AboutFact[]> {
    const r = await call<{ facts?: AboutFact[] } | undefined>(`/api/life/about/${enc(key)}?${q(space)}`, 'DELETE', undefined, undefined, opts);
    return Array.isArray(r?.facts) ? r.facts : [];
  },
  /** G1h: reads every connected source now (bounded, about 20 s) and answers what it found (spec §6). */
  async firstRead(space: string): Promise<unknown> {
    return call<unknown>(`/api/life/onboarding/first-read?${q(space)}`, 'POST', {});
  },
  /**
   * A .vcf once (≤ 2 MB): the server keeps names and birthdays only. `over_cap` is who didn't fit under MAX_PEOPLE; its
   * `skipped` also counts contacts with no birthday and repeats, so nothing is said from it.
   */
  async importContacts(space: string, text: string): Promise<Imported> {
    const r = await call<{ imported?: unknown; over_cap?: unknown } | undefined>(`/api/life/people/import?${q(space)}`, 'POST', undefined, { type: 'text/vcard', text });
    const n = (v: unknown) => (typeof v === 'number' && v > 0 ? v : 0);
    return { imported: n(r?.imported), overCap: n(r?.over_cap) };
  },
  async saveKey(space: string, key: string): Promise<void> {
    await call<unknown>(`/api/life/composio/key?${q(space)}`, 'PUT', { key: key.trim() });
  },
  async link(space: string, toolkit: string): Promise<{ url: string }> {
    return call<{ url: string }>(`/api/life/composio/${enc(toolkit)}/link?${q(space)}`, 'POST', {});
  },
  async status(space: string, toolkit: string): Promise<{ connected: boolean }> {
    return call<{ connected: boolean }>(`/api/life/composio/${enc(toolkit)}/status?${q(space)}`);
  },
  /** Quick connect's pages; with `source`, a Notion token's (spec §5.5: `GET /api/life/notion/pages?source=&q=`). */
  async notionPages(space: string, query = '', source?: string): Promise<NotionPage[]> {
    const url = source
      ? `/api/life/notion/pages?${q(space)}&source=${enc(source)}&q=${enc(query)}`
      : `/api/life/composio/notion/pages?${q(space)}&q=${enc(query)}`;
    const r = await call<{ pages?: NotionPage[] }>(url);
    return Array.isArray(r?.pages) ? r.pages.filter((p) => p && typeof p.id === 'string' && typeof p.title === 'string') : [];
  },
  /** `PATCH /api/life/sources/:id {pages?, people?}` (spec §5.6). */
  async patchSource(space: string, id: string, body: { pages?: string[]; people?: boolean }): Promise<void> {
    await call<unknown>(`/api/life/sources/${enc(id)}?${q(space)}`, 'PATCH', body);
  },
  async addSource(space: string, body: Record<string, unknown>): Promise<{ id: string }> {
    return call<{ id: string }>(`/api/life/sources?${q(space)}`, 'POST', body);
  },
  /** Spec §8.3: when Composio can't be reached the row still goes, and `composio_left` names the apps left there. */
  async removeSource(space: string, id: string, forget: boolean): Promise<{ composio_left: string[] }> {
    const r = await call<{ composio_left?: unknown } | undefined>(`/api/life/sources/${enc(id)}?${q(space)}${forget ? '&forget=true' : ''}`, 'DELETE');
    return { composio_left: leftOf(r?.composio_left) };
  },
  /**
   * "My bots may use it too". Turning it on may need a second sign-in in the bots' own Composio: the answer is then
   * `waiting` with its `url`, and `done` asks again until the server says `on`. Only `on` is a saved grant.
   */
  async bots(space: string, id: string, on: boolean, done = false): Promise<BotsAnswer> {
    return parseBots(await call<unknown>(`/api/life/sources/${enc(id)}/bots?${q(space)}`, 'PUT', done ? { on, done } : { on }));
  },
  /** Which connected apps the bots may use, by source id (the onboarding tiles don't carry it). */
  async botsSeen(space: string): Promise<Record<string, BotsSeen>> {
    const r = await call<{ sources?: unknown } | undefined>(`/api/life/sources?${q(space)}`);
    const out: Record<string, BotsSeen> = {};
    for (const s of Array.isArray(r?.sources) ? (r.sources as Array<Record<string, unknown> | null>) : []) {
      const b = s?.bots as Record<string, unknown> | undefined;
      if (typeof s?.id === 'string' && b && typeof b === 'object') out[s.id] = { offered: b.offered !== false, on: b.on === true };
    }
    return out;
  },
};

/** Reads the bots answer strictly: anything that doesn't say `on: true` is not on. */
export function parseBots(raw: unknown): BotsAnswer {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>;
  const url = typeof r.url === 'string' && /^https:\/\//.test(r.url) ? r.url : null;
  const message = typeof r.message === 'string' && r.message ? r.message : null;
  if (r.on === true) return { state: 'on', on: true, url: null, message };
  return { state: r.state === 'waiting' || url ? 'waiting' : 'off', on: false, url, message };
}

/** Mira's sentence when the bots can't have it; the tick is back to off. */
export const BOTS_FAILED = 'That didn’t save. Your bots can’t use it yet.';
export const BOTS_STILL_ON = 'That didn’t save. Your bots can still use it.';
export const BOTS_NEED = 'Your bots need their own Composio first. Add it in Plugins & MCPs with a key from a different Composio project.';
/** Refusals that trying again won't fix: the server's own reason is said after Mira's sentence. */
const BOTS_WHY = new Set(['replace_key', 'switch', 'same_as_life']);

/** What to say when turning the bots on or off failed. */
export function botsFailed(on: boolean, e: unknown): string {
  if (!on) return BOTS_STILL_ON;
  if (!(e instanceof LifeApiError)) return BOTS_FAILED;
  if (e.reason === 'bots_need_composio') return BOTS_NEED;
  return e.reason && BOTS_WHY.has(e.reason) ? `${BOTS_FAILED} ${e.message}` : BOTS_FAILED;
}

/** While waiting for the bots' sign-in: a blip or Composio being slow isn't an answer yet, anything else is. */
export const botsKeepWaiting = (e: unknown): boolean => !(e instanceof LifeApiError) || e.reason === 'try_again';

/** Why a Composio key wasn't saved. `refused` marks the field; `down` offers Try again. */
export function keyProblem(e: unknown): { s: 'refused' | 'down'; text: string } {
  const down = { s: 'down' as const, text: 'I couldn’t reach Composio to check the key.' };
  if (!(e instanceof LifeApiError)) return down;
  if (e.reason === 'same_as_bots') return { s: 'refused', text: 'That key is your bots’ project. Life uses its own Composio project, so your bots can’t reach these apps.' };
  if (e.reason === 'needs_project_key') return { s: 'refused', text: 'That doesn’t look like a Composio key. It starts with ak_. Copy it again from Settings, then API keys.' };
  if (e.locked) return { s: 'down', text: e.message };
  if (e.status === 404) return { s: 'down', text: 'Quick connect isn’t on kwant Cloud yet. Use a calendar link or a mailbox below.' };
  if (e.reason === 'key_refused' || e.status === 401 || e.status === 422) return { s: 'refused', text: 'Composio didn’t accept that key. Copy it again from Settings, then API keys.' };
  return down;
}

/**
 * Composio turned down the saved key during a sign-in, and the person can replace it here. Not on kwant Cloud
 * (`env`): the key is kwant's own there, so the tile says whose side it's on and trying again is right.
 */
export const keyRefused = (e: unknown, ob: Pick<Onboarding, 'can_quick_connect'>): boolean =>
  e instanceof LifeApiError && e.reason === 'key_refused' && ob.can_quick_connect.mode !== 'env';

export const TRY_AGAIN = 'That didn’t work. Try again in a moment.';
/** The line under "I can’t connect {App} right now". A refused key gets here only on kwant Cloud (see `keyRefused`). */
export function cantConnectWhy(e: unknown): string {
  const reason = e instanceof LifeApiError ? e.reason : null;
  if (reason === 'key_refused') return 'The problem is on kwant Cloud’s side. Nothing was saved. Try again in a little while.';
  if (reason === 'unreachable') return 'I couldn’t reach Composio. Nothing was saved. Try again in a minute.';
  return e instanceof Error ? e.message : '';
}

/** Where nudges go. `today` means no pings: everything waits in Today. */
export type NudgeWhere = 'phone' | 'telegram' | 'today';
export const PINGS_OFF = 'Daily nudges are off, and everything is in Today. If something can’t wait, like “Leave now”, I can still ping a phone or Telegram you’ve set up.';
export interface NudgeChoice {
  where: NudgeWhere;
  /** Nudges a day, kept while pings are off so picking My phone again brings the number back. */
  max: number;
}
/** What the step shows. `null`: nothing is picked, because this browser can't ping and the saved nudges are still on. */
export interface NudgeShown {
  where: NudgeWhere | null;
  max: number;
}
const NUDGE_KEY = 'kwnt.life.nudges';

/** The saved choice. The server only knows the number (0 is no pings), so where they go is kept in this browser. */
export function readNudgeChoice(spaceId: string): NudgeChoice | null {
  try {
    const d = JSON.parse(localStorage.getItem(`${NUDGE_KEY}.${spaceId}`) ?? 'null') as Partial<NudgeChoice> | null;
    if (!d || !['phone', 'telegram', 'today'].includes(d.where as string)) return null;
    return { where: d.where as NudgeWhere, max: typeof d.max === 'number' && d.max >= 0 && d.max <= 10 ? Math.round(d.max) : 3 };
  } catch {
    return null;
  }
}
export function keepNudgeChoice(spaceId: string, c: NudgeChoice): void {
  try {
    localStorage.setItem(`${NUDGE_KEY}.${spaceId}`, JSON.stringify(c));
  } catch {
    /* private mode: the server still has the number */
  }
}

/** What the step opens on: the server's number decides whether nudges are on; `granted` is this browser's permission. */
export function nudgeChoice(serverMax: number, kept: NudgeChoice | null, granted: boolean): NudgeShown {
  if (serverMax <= 0) return kept?.where === 'telegram' && kept.max === 0 ? kept : { where: 'today', max: kept?.max || 3 };
  if (kept?.where === 'telegram') return { where: 'telegram', max: serverMax };
  return { where: granted ? 'phone' : null, max: serverMax };
}

export type PingPermission = NotificationPermission | 'unsupported';
/**
 * The line while nothing is picked. `max` is the saved number, null when it isn't known. It never says other devices
 * exist: this browser can't tell. `noted`: the note above already said why, so only what happens without a pick is left.
 */
export function nothingPicked(permission: PingPermission, max: number | null, noted = false): string {
  const why = {
    default: 'Nudges aren’t on in this browser yet. Pick My phone and it’ll ask if that’s OK. ',
    denied: 'This browser doesn’t allow notifications. ',
    unsupported: 'This browser can’t show notifications. ',
    granted: '',
  }[permission];
  const stays = max === null ? '' : `: up to ${max} ${max === 1 ? 'nudge' : 'nudges'} a day, wherever you’ve already set them up`;
  return `${noted ? '' : why}If you don’t pick, nothing changes${stays}.`;
}
/** The note after My phone was tapped and this browser didn't say yes. `kept` is the earlier pick, which stays. */
export function phoneRefused(permission: PingPermission, kept: NudgeWhere | null): string {
  const so = kept === 'today' ? ', so I’ve kept Only in Today' : kept === 'telegram' ? ', so I’ve kept Telegram' : '';
  if (permission === 'denied') return `This browser doesn’t allow notifications${so}. To use My phone, allow them in the browser’s site settings, then pick it again.`;
  if (permission === 'unsupported') return `This browser can’t show notifications${so}. To use My phone, add kwant to your home screen and open it from there.`;
  return `My phone isn’t on yet${so}. Tap ${so ? 'My phone' : 'it'} again when you’re ready, and choose Allow when the browser asks.`;
}
/** The number the server gets: no pings is 0. */
export const nudgeMax = (c: NudgeShown): number => (c.where === 'today' ? 0 : c.max);

/** What the person changed on the Nudges step, on this device. */
export interface NudgeTouched {
  where?: boolean;
  max?: boolean;
  from?: boolean;
  to?: boolean;
}
export type NudgeSaved = Pick<LifeSettings, 'quiet_max' | 'quiet_from' | 'quiet_to'>;

/**
 * What Next saves: only what the person changed here, and only when it differs. Nothing picked, or a choice this step
 * made by itself, never changes the number for the other devices. `saved` is null when the
 * server's settings couldn't be read: the number on screen is then a guess, so it goes only when it was picked.
 */
export function nudgePatch(saved: NudgeSaved | null, touched: NudgeTouched, shown: NudgeShown & { from: string; to: string }): LifeSettingsPatch {
  const p: LifeSettingsPatch = {};
  const max = nudgeMax(shown);
  const picked = shown.where === 'today' ? touched.where : shown.where && (touched.max || (touched.where && saved));
  if (picked && saved?.quiet_max !== max) p.quiet_max = max;
  if (touched.from && saved?.quiet_from !== shown.from) p.quiet_from = shown.from;
  if (touched.to && saved?.quiet_to !== shown.to) p.quiet_to = shown.to;
  return p;
}

/** Whose birthday is next, counting from `today` (a birthday today is next); after Dec 31 it starts over. */
export function nextBirthday<T extends Pick<Person, 'birthday'>>(people: readonly T[], today = new Date()): T | null {
  const now = `${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
  const at = (p: T) => `${p.birthday! >= now ? 0 : 1}${p.birthday}`;
  return people.filter((p) => birthdayText(p.birthday)).sort((a, b) => (at(a) < at(b) ? -1 : at(a) > at(b) ? 1 : 0))[0] ?? null;
}

/** The toolkit a quick tile signs in to (`/api/life/composio/:toolkit/…`). */
export const toolkitOf = (t: Pick<Tile, 'kind'>): string => t.kind.replace(/^composio_/, '').replace(/^calendar$/, 'googlecalendar');

/**
 * Ada's meta line, one row per part, first letter up: "Reads to learn", "Sign-in kept by Composio", … The step's bubble
 * says "Nothing goes out until you tap Send" once for every app, so a tile doesn't say it again (Mira, "One voice").
 */
export function metaParts(meta: string): string[] {
  return meta
    .split('·')
    .map((s) => s.trim())
    .filter((s) => s && !/when you tap send/i.test(s))
    .map((s) => s.charAt(0).toUpperCase() + s.slice(1));
}

/** The 40 px lettermark (no brand logos): Google Calendar "31", Gmail "M", Notion "N", Todoist "T". */
export function lettermark(t: Pick<Tile, 'id'>): string | null {
  return ({ google_calendar: '31', gmail: 'M', notion: 'N', notion_token: 'N', todoist: 'T' } as Record<string, string>)[t.id] ?? null;
}

/** Where the six-segment progress sits: 1-based, "n of 6". */
export const stepNumber = (s: Step): number => Math.min(SHOWN_STEPS.length, Math.max(1, STEPS.indexOf(s) + 1));

/** Steps still to do, for the resume chip ("Finish setting up, 2 steps left"). */
export const stepsLeft = (s: Step): number => (s === 'done' ? 0 : SHOWN_STEPS.length - STEPS.indexOf(s));

/** The resume chip shows when the person started or said Later, and isn't done (spec §9). */
export const showResume = (o: Onboarding | null): boolean => !!o && o.step !== 'done' && !!(o.started_at || o.later_at);

/** The start card shows on an empty Today when Get to know you never started. */
export const showStart = (o: Onboarding | null): boolean => !!o && o.step !== 'done' && !o.started_at && !o.later_at;

export const nextStep = (s: Step): Step => STEPS[Math.min(STEPS.length - 1, STEPS.indexOf(s) + 1)];
export const prevStep = (s: Step): Step | null => (STEPS.indexOf(s) > 0 ? STEPS[STEPS.indexOf(s) - 1] : null);

/** A typed name or city: trimmed, no control characters, capped. Empty is "not told". */
export function cleanText(v: string, max: number): string {
  // eslint-disable-next-line no-control-regex
  return v.replace(/[\u0000-\u001f\u007f]/g, '').trim().slice(0, max);
}

/** "Berlin" from "Europe/Berlin" (the time zone line on You). */
export function tzCity(tz: string): string {
  const last = tz.split('/').pop() ?? tz;
  return last.replace(/_/g, ' ');
}

export function deviceTz(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    return 'UTC';
  }
}

/** "9:00 to 18:00" (design.md's sunken line drops the leading zero). */
export const hoursText = (from: string, to: string): string => `${from.replace(/^0(\d)/, '$1')} to ${to.replace(/^0(\d)/, '$1')}`;

/** The initial on a person's bubble. */
export const initialOf = (name: string): string => (name.trim().charAt(0) || '?').toUpperCase();

/** Copy the step screens share. */
export const PRIVACY_LINE = 'What I learn stays in your kwant. You can see, change or delete all of it.';
export const GMAIL_NOTE = 'Google’s screen will say “Composio” and ask for full access. I never delete anything.';
export const KEY_FIRST = 'Quick connect needs a free Composio key first. Get one, about a minute, or use a calendar link or any mailbox with no account.';

/** The most pages a Notion source reads (spec §5.6: 1–10 ids). */
export const MAX_PAGES = 10;

/** An IMAP mailbox as `POST /api/life/sources` takes it (`NewSource.mailbox`, TLS on 993). The password goes once. */
export function mailboxSource(email: string, host: string, password: string): Record<string, unknown> | { error: string } {
  const user = email.trim();
  const h = host.trim().toLowerCase();
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(user)) return { error: 'Enter the email address of the mailbox.' };
  if (!/^[a-z0-9.-]+\.[a-z]{2,}$/.test(h)) return { error: 'Enter the mail server, like imap.gmail.com.' };
  if (!password) return { error: 'Enter the password. For Gmail or iCloud, use an app password.' };
  return { kind: 'mailbox', label: user, mailbox: { host: h, port: 993, security: 'tls', username: user }, password };
}

/** The usual IMAP server for an address: imap.<domain>, with the big providers' real names. */
export function guessImapHost(email: string): string {
  const d = (email.split('@')[1] ?? '').trim().toLowerCase();
  if (!d) return '';
  const known: Record<string, string> = {
    'gmail.com': 'imap.gmail.com',
    'googlemail.com': 'imap.gmail.com',
    'icloud.com': 'imap.mail.me.com',
    'me.com': 'imap.mail.me.com',
    'outlook.com': 'outlook.office365.com',
    'hotmail.com': 'outlook.office365.com',
    'live.com': 'outlook.office365.com',
    'yahoo.com': 'imap.mail.yahoo.com',
  };
  return known[d] ?? `imap.${d}`;
}

/** A person's birthday as the API keeps it (`MM-DD`), or null when not given or not a real day (02-29 is kept). */
export function birthdayOf(month: string, day: string): string | null {
  const m = Number(month);
  const d = Number(day);
  if (!m || !d) return null;
  const dt = new Date(Date.UTC(2000, m - 1, d));
  if (dt.getUTCMonth() !== m - 1 || dt.getUTCDate() !== d) return null;
  return `${String(m).padStart(2, '0')}-${String(d).padStart(2, '0')}`;
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
export const MONTH_NAMES = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** "Jan 3" from "01-03"; null for anything else. */
export function birthdayText(b: string | null | undefined): string | null {
  const m = /^(\d{2})-(\d{2})$/.exec(b ?? '');
  if (!m) return null;
  const mo = MONTHS[Number(m[1]) - 1];
  return mo ? `${mo} ${Number(m[2])}` : null;
}

/** What the Apps step shows for a tile: the server's state, or what this screen is doing with it. */
export type TileView = TileState | 'connecting' | 'key_refused' | 'sign_in_stopped' | 'link_open' | 'imap_open' | 'disconnect';

/** The tile shows a red message with its own button, so the usual button goes. */
export const failedView = (v: TileView): boolean => v === 'error' || v === 'key_refused' || v === 'sign_in_stopped';

/** The quick tiles whose sign-in is a Google screen (the error says "Google stopped the sign-in"). */
export const signInBy = (t: Pick<Tile, 'kind'>): string => (/gmail|calendar/.test(t.kind) ? 'Google' : /notion/.test(t.kind) ? 'Notion' : 'The app');

/** The Apps step's groups in order; contacts live on Your people. */
export const APP_GROUPS: Array<{ key: string; label: string }> = [
  { key: 'calendar', label: 'Calendar' },
  { key: 'email', label: 'Email' },
  { key: 'notes', label: 'Notes and to-dos' },
];
/** Under "More apps" (design.md: any mailbox, Todoist). */
export const MORE_TILES = new Set(['mailbox', 'todoist']);

/**
 * "Send me these steps" (design state 8): the steps as plain text for the device share sheet, or the clipboard where
 * there's no share sheet. Nothing goes through the server and nothing is mailed. Google's own label is quoted as is.
 */
export function linkStepsText(app: 'google' | 'todoist'): string {
  const steps =
    app === 'todoist'
      ? ['Open Todoist on a computer.', 'Go to Settings, then Integrations, then Calendar feed.', 'Copy the link it shows.', 'Paste it on the Apps step of Get to know you, under Todoist.']
      : [
          'Open calendar.google.com on a computer.',
          'On the left, point at your calendar, click the three dots, then Settings and sharing.',
          'Scroll down to Integrate calendar.',
          'Copy "Secret address in iCal format" (not "Public address").',
          'Paste it on the Apps step of Get to know you, under Any calendar, by its link.',
        ];
  return `${app === 'todoist' ? 'How to find your Todoist feed link' : 'How to find your calendar’s private link'}\n${steps.map((t, i) => `${i + 1}. ${t}`).join('\n')}`;
}
