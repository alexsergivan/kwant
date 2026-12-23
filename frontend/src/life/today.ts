// kwant Life F1: the Today screen's words and order, pure so the tests read them without a DOM.
// Copy is design.md "Copy" and spec §12.2/§13.2: no live-traffic claims ("about 18 min by car"; Go hands off to Maps),
// and nothing says Life sends, pays or books by itself.

import { asksArrival, cardFrom, openQuestions } from './prepCard';
import { sendIdOf, showsSend } from './sendCard';
import type { ComingItem, LifeToday, LifeTodayResponse, LiveItem, LiveParking, PrepCard } from './types';

/** The parts of a moment in the person's zone. Falls back to the device zone when `tz` isn't a real zone. */
function zoned(iso: string, tz: string): { y: number; mo: number; d: number; h: number; mi: number } | null {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return null;
  const parts = (zone?: string) =>
    new Intl.DateTimeFormat('en-US', { timeZone: zone, year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', hourCycle: 'h23' }).formatToParts(new Date(t));
  let p: Intl.DateTimeFormatPart[];
  try {
    p = parts(tz || undefined);
  } catch {
    p = parts(undefined);
  }
  const n = (type: string) => Number(p.find((x) => x.type === type)?.value ?? NaN);
  return { y: n('year'), mo: n('month'), d: n('day'), h: n('hour') % 24, mi: n('minute') };
}

/** "Good morning" before 12, "Good afternoon" before 18, then "Good evening", in the person's zone. */
export function greeting(now: string, tz: string, name?: string | null): string {
  const h = zoned(now, tz)?.h ?? 12;
  const part = h < 5 ? 'Good evening' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening';
  const who = (name ?? '').trim();
  return who ? `${part}, ${who}` : part;
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const MONTHS_LONG = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];

/** "Monday, Dec 14" in the person's zone. */
export function dateLine(now: string, tz: string): string {
  const z = zoned(now, tz);
  if (!z) return '';
  const wd = new Date(Date.UTC(z.y, z.mo - 1, z.d)).getUTCDay();
  return `${DAYS[wd]}, ${MONTHS[z.mo - 1]} ${z.d}`;
}

/** The bold part of the second greeting line: "3 things are ready", "1 thing is ready", or "Nothing needs you". */
export function readyLine(n: number): { bold: string; rest: string } {
  if (n <= 0) return { bold: 'Nothing needs you', rest: ' right now' };
  return { bold: n === 1 ? '1 thing is ready' : `${n} things are ready`, rest: ' for you' };
}

/** The server's answer with every card in the Prep card's shape (prepTypes.ts), read once as it arrives. */
export function todayFrom(raw: LifeTodayResponse): LifeTodayResponse {
  if (raw.on === false) return raw;
  return { ...raw, ready: (raw.ready ?? []).map(cardFrom), sending: (raw.sending ?? []).map(cardFrom) };
}

/** Which Today layout: nothing on it at all (02), nothing waiting (03), or the full list (01). */
export function todayMode(t: LifeToday): 'empty' | 'caught_up' | 'full' {
  if (!t.ready.length && !t.sending?.length && !t.coming.length && !t.live.length && !t.done_quietly.length) return 'empty';
  if (!t.ready.length) return 'caught_up';
  return 'full';
}

/** The yes was given, but the message is back with the person: its Send was undone, or it didn't go through. */
const back = (c: PrepCard): boolean => {
  if ((c.state !== 'accepted' && c.state !== 'doing') || !showsSend(c)) return false;
  const id = sendIdOf(c);
  return c.lines.some((l) => l.send_id === id && (l.state === 'ready' || l.state === 'failed'));
};

/** The card waits for the person: this is what "3 things are ready" counts. */
export const waits = (c: PrepCard): boolean => c.state === 'ready' || c.state === 'preparing' || c.state === 'noticed' || back(c);

/** The card asks the person something first ("Which one is right?"), so a yes isn't all it needs. */
export const asksFirst = (c: PrepCard): boolean => openQuestions(c).length > 0 || asksArrival(c);

/** The card has a place on Today: it waits, or its email or invite hasn't gone out yet. */
export const onToday = (c: PrepCard): boolean => waits(c) || ((c.state === 'accepted' || c.state === 'doing') && showsSend(c));

const byActBy = (a: PrepCard, b: PrepCard) => Date.parse(a.act_by) - Date.parse(b.act_by);

/** Ready for you, earliest act_by first (spec §5.1). Snoozed and done cards never show here. */
export const readyCards = (t: LifeToday): PrepCard[] => t.ready.filter(waits).sort(byActBy);

/** Every card Today draws: the ones that wait, and the ones whose send is still under way. */
export const todayCards = (t: LifeToday): PrepCard[] => [...readyCards(t), ...(t.sending ?? []).filter(onToday)].sort(byActBy);

/**
 * The list after new data. A card the person is in the middle of (`busy`) stays, even when the server doesn't list it
 * anymore, and while there is one nothing on screen moves: new cards go to the end. An answer that is older than the
 * card on screen doesn't take it back.
 */
export function mergeCards(before: PrepCard[], fresh: PrepCard[], busy: ReadonlySet<string>): PrepCard[] {
  if (!before.some((c) => busy.has(c.moment_id))) return fresh;
  const now = new Map(fresh.map((c) => [c.moment_id, c]));
  const kept = before.filter((c) => now.has(c.moment_id) || busy.has(c.moment_id)).map((c) => {
    const f = now.get(c.moment_id);
    return f && f.version >= c.version ? f : c;
  });
  const had = new Set(kept.map((c) => c.moment_id));
  return [...kept, ...fresh.filter((c) => !had.has(c.moment_id))];
}

/** A message that went out while Today was open, and what stood around its card then: before it, and after it. */
export interface SentRow {
  card: PrepCard;
  text: string;
  above: string[];
  below: string[];
}
export type TodayItem = { id: string; card: PrepCard; sent?: string };

/** The cards, with a "Sent to" row where each sent card was. A row waits until its card is off the list. */
export function withSent(cards: PrepCard[], rows: SentRow[]): TodayItem[] {
  const items: TodayItem[] = cards.map((card) => ({ id: card.moment_id, card }));
  // The last one first: an earlier row may have stood next to it.
  for (const r of [...rows].reverse()) {
    const id = r.card.moment_id;
    if (items.some((x) => x.id === id)) continue;
    const next = items.findIndex((x) => r.below.includes(x.id));
    const last = items.map((x) => r.above.includes(x.id)).lastIndexOf(true);
    items.splice(next >= 0 ? next : last + 1, 0, { id, card: r.card, sent: r.text });
  }
  return items;
}

/** Minutes from now to the "HH:MM" leave-by in the person's zone; 0 once it has passed. */
export function minutesToLeave(now: string, tz: string, leaveBy: string): number | null {
  const z = zoned(now, tz);
  const m = /^(\d{1,2}):(\d{2})$/.exec(leaveBy.trim());
  if (!z || !m) return null;
  let diff = Number(m[1]) * 60 + Number(m[2]) - (z.h * 60 + z.mi);
  // A leave-by just after midnight, seen late in the evening.
  if (diff < -12 * 60) diff += 24 * 60;
  return Math.max(0, diff);
}

/** The strip shows from 2 hours before the start until 15 minutes after (design.md "Live strip"). Without a start, the server's word holds. */
export function liveShown(item: LiveItem, now: string): boolean {
  if (!item.starts_at) return true;
  const s = Date.parse(item.starts_at);
  const n = Date.parse(now);
  if (Number.isNaN(s) || Number.isNaN(n)) return true;
  return n >= s - 2 * 3600_000 && n <= s + 15 * 60_000;
}

/** "about 18 min by car": an estimate, never a live-traffic claim. Null without a number. */
export function driveText(min: number | null | undefined): string | null {
  if (min == null || !Number.isFinite(min) || min <= 0) return null;
  return `about ${Math.round(min)} min by car`;
}

/** The strip's parking words (spec §13.2, design.md §2 item 10): tag words only, and no car park when there's none. */
export function parkingText(p: LiveParking | null | undefined): { text: string; kind: 'found' | 'none' | 'failed' } | null {
  if (!p) return null;
  if (p.status === 'none') return { text: 'No parking info found nearby', kind: 'none' };
  if (p.status === 'failed') return { text: 'Parking not checked', kind: 'failed' };
  if (!('name' in p)) return null;
  const name = (p.name ?? '').trim() || 'Car park';
  const walk = Number.isFinite(p.walk_min) && p.walk_min > 0 ? `, about ${Math.ceil(p.walk_min)} min walk` : '';
  const src = (p.source ?? '').trim();
  return { text: `${name}${walk}${src ? `, from ${src}` : ''}`, kind: 'found' };
}

/** "Rain at 15:00": the weather sentence with a capital, or null. */
export function weatherText(w: string | null | undefined): string | null {
  const s = (w ?? '').trim();
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : null;
}

/** The weather credit MET Norway's licence asks for (spec §13.5b). */
export const WEATHER_CREDIT = 'Data from MET Norway';

/** Coming up grouped by month, in date order: [{ month: 'December', items }]. */
export function comingByMonth(items: ComingItem[]): { key: string; month: string; items: ComingItem[] }[] {
  const out: { key: string; month: string; items: ComingItem[] }[] = [];
  for (const it of items.slice().sort((a, b) => a.date.localeCompare(b.date))) {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(it.date);
    if (!m) continue;
    const key = `${m[1]}-${m[2]}`;
    let g = out[out.length - 1];
    if (!g || g.key !== key) {
      g = { key, month: MONTHS_LONG[Number(m[2]) - 1], items: [] };
      out.push(g);
    }
    g.items.push(it);
  }
  return out;
}

/** The day of month of a "YYYY-MM-DD" date. */
export const dayOf = (date: string): string => String(Number(date.slice(8, 10)) || '');

/** "Dec 18" for a "YYYY-MM-DD" date. */
export function shortDate(date: string | null | undefined): string | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date ?? '');
  return m ? `${MONTHS[Number(m[2]) - 1]} ${Number(m[3])}` : null;
}

/** "5 today" for Done quietly's summary. */
export const doneCount = (n: number): string => `${n} today`;

/** "I'll have it ready by Dec 18" under a later row: only a server that prepares cards can keep that, and never for the day itself. */
export function readyByLine(it: ComingItem, prepares: boolean | undefined): string | null {
  const when = shortDate(it.ready_on);
  return prepares && when && it.state === 'later' && it.ready_on !== it.date ? `I’ll have it ready by ${when}` : null;
}

/** The caught-up card's line: what's next and, from a server that prepares cards, when it will be ready. */
export function nextLine(next: LifeToday['hello']['next'], prepares: boolean | undefined): string {
  const when = prepares ? shortDate(next?.ready_on) : null;
  const head = next?.title ? `Next up: ${next.title}${when ? `, ready by ${when}` : ''}. ` : '';
  return `${head}I’ll only nudge you if something can’t wait.`;
}

/** The Moments a new person can start with (design 02-empty). "Where I parked" joins with its button (spec §13.3). */
export const LIFE_KINDS: { key: string; name: string; line: string }[] = [
  { key: 'trip', name: 'Trips', line: 'Flights, hotel, leave time, packing list. From a booking email or a sentence.' },
  { key: 'birthday', name: 'Birthdays', line: 'A wishlist friends claim in secret, and gift ideas for theirs.' },
  { key: 'appointment', name: 'Appointments', line: 'When to leave, where to park, what to bring.' },
  { key: 'renewal', name: 'Renewals and trials', line: 'A reminder before you pay, and the cancel page.' },
  { key: 'return_by', name: 'Returns', line: 'The return-by date and the nearest drop‑off.' },
];

/** The 3 example sentences on the empty Today; a tap fills the composer. */
export const LIFE_EXAMPLES = ['I fly to Lisbon May 3', 'My birthday is Jan 2', 'Dentist Thursday 15:30'];

/** The empty state's promise (design.md open call 17). Nothing claims more. */
export const LIFE_PROMISE = 'Everything stays in your kwant. Nothing is sent or bought without you.';
