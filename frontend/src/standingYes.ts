// yes-once-for-the-same-update: the person's standing yes to updates of one public address. After two yeses for it a
// bot's question card offers "Yes, and don't ask again"; from then on kwant answers and the chat gets one line. The
// server decides all of it (src/server/standing_yes.rs) and an older one sends none of this. kwant only has the bots'
// word for the address and the tests, so no sentence here may sound as if it checked them.
import { parseMetaObject } from './questions';

/** `offer` on an open card: kwant's own extra choice, never one of the bot's `choices`. */
export interface StandingOffer {
  name: string;
  address: string;
  /** Which of the bot's choices the tap answers with. */
  choice: number;
  /** Yeses in a row so far. */
  yeses: number;
  scope: 'team' | 'bot';
  /** The team's name, or the bot's. */
  covers: string;
  /** How far one yes goes: days it lasts, updates in 24 hours. */
  days: number;
  a_day: number;
}

/** A standing yes, on the closed card it came from and on every line where a bot used it. */
export interface StandingYes {
  /** The row's id in "Allowed without asking", and the bot to take it back with. */
  id: string;
  kwant_id: string;
  name: string;
  scope: 'team' | 'bot';
  covers: string;
  since: string;
  until: string;
  taken_back: boolean;
}

/** `meta` of the line where kwant answered for the person. */
export interface StandingYesUsed {
  kind: 'standing_yes_used';
  bot: string;
  /** The question kwant answered; null when the line doesn't say. */
  question_id: string | null;
  standing: StandingYes;
}

const words = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');
const count = (v: unknown): number => (typeof v === 'number' && Number.isInteger(v) && v > 0 ? v : 0);

/** The card's `offer`; null when any part it shows or sends is missing. `choices`: how many the bot gave. */
export function parseOffer(raw: unknown, choices: number): StandingOffer | null {
  const o = parseMetaObject(raw);
  if (!o) return null;
  const offer: StandingOffer = {
    name: words(o.name), address: words(o.address), choice: typeof o.choice === 'number' ? o.choice : -1, yeses: count(o.yeses),
    scope: o.scope === 'team' ? 'team' : 'bot', covers: words(o.covers), days: count(o.days), a_day: count(o.a_day),
  };
  const whole = offer.name && offer.address && offer.covers && offer.yeses && offer.days && offer.a_day;
  return whole && Number.isInteger(offer.choice) && offer.choice >= 0 && offer.choice < choices ? offer : null;
}

/** `standing`; null when it can't be named or taken back. */
export function parseStanding(raw: unknown): StandingYes | null {
  const s = parseMetaObject(raw);
  if (!s) return null;
  const yes: StandingYes = {
    id: words(s.id), kwant_id: words(s.kwant_id), name: words(s.name), scope: s.scope === 'team' ? 'team' : 'bot', covers: words(s.covers),
    since: words(s.since), until: words(s.until), taken_back: s.taken_back === true,
  };
  const dated = !Number.isNaN(Date.parse(yes.since)) && !Number.isNaN(Date.parse(yes.until));
  return yes.id && yes.kwant_id && yes.name && yes.covers && dated ? yes : null;
}

export function parseStandingYesUsed(raw: unknown): StandingYesUsed | null {
  const m = parseMetaObject(raw);
  const standing = m?.kind === 'standing_yes_used' ? parseStanding(m.standing) : null;
  return standing ? { kind: 'standing_yes_used', bot: words(m?.bot), question_id: words(m?.question_id) || null, standing } : null;
}

/** Past its 30 days: it covers nothing any more, so there is nothing to take back. */
export const hasEnded = (yes: Pick<StandingYes, 'until'>, now: number): boolean => now >= Date.parse(yes.until);

const everyone = (y: Pick<StandingYes, 'scope' | 'covers'>, sentenceStart = false) =>
  y.scope === 'team' ? `${sentenceStart ? 'Every' : 'every'} bot in ${y.covers}` : y.covers;

/** The offer's two paragraphs. The first goes around the address, which is shown brighter. */
export function offerText(o: StandingOffer): { before: string; after: string; limits: string } {
  const team = o.scope === 'team';
  return {
    before: `You’ve said yes to this ${o.yeses === 2 ? 'twice' : `${o.yeses} times`}. You can also say yes to the next updates of `,
    after: ` by ${everyone(o)}, for ${o.days} days and at most ${o.a_day} a day.`,
    limits: `${team ? 'They still ask' : `${o.covers} still asks`} if a test failed, it costs money or it can’t be undone. kwant can’t check that, or the address: it goes by what ${team ? 'the bots say' : `${o.covers} says`}.`,
  };
}

export const offerButton = (o: Pick<StandingOffer, 'name'>): string => `Yes, and don’t ask again before updating ${o.name}`;

/** "Dec 31", or "Dec 31, 2026" with `year`. */
export const day = (at: number, year = false) => new Date(at).toLocaleDateString('en-US', { month: 'short', day: 'numeric', ...(year ? { year: 'numeric' } : {}) });

/** "until Jan 27": when a standing yes ends by itself. */
export const untilText = (until: string): string => `until ${day(Date.parse(until))}`;

/** The closed card's line while it holds. */
export const givenText = (y: StandingYes): string => `${everyone(y, true)} won’t ask again before updating ${y.name}, ${untilText(y.until)}.`;
/** The same line after its last day. */
export const endedText = (y: StandingYes): string => `“Don’t ask again” for updating ${y.name} ended on ${day(Date.parse(y.until))}.`;
export const takenBackText = (y: StandingYes): string => `Taken back. ${everyone(y, true)} asks again before updating ${y.name}.`;
/** What the Take back button is for, to a screen reader. */
export const takeBackLabel = (y: StandingYes): string => `Take back: updating ${y.name}, for ${everyone(y)}`;

/** "today", "yesterday" or "on Dec 28", by this device's calendar: the server's `day_words`. */
export function dayWords(since: string, now: number): string {
  const midnight = (t: number) => new Date(t).setHours(0, 0, 0, 0);
  const at = Date.parse(since);
  // Rounded: a day that changes the clock has 23 or 25 hours
  const days = Math.round((midnight(now) - midnight(at)) / 86_400_000);
  return days <= 0 ? 'today' : days === 1 ? 'yesterday' : `on ${day(at, days >= 300)}`;
}

/** The server's line as it is, with its last word made true again: it says "today" on the day it was written. */
export const usedText = (text: string, yes: Pick<StandingYes, 'since'>, now: number): string =>
  text.replace(/(You allowed that )(?:today|yesterday|on [^.]+)\.$/, (_, lead: string) => `${lead}${dayWords(yes.since, now)}.`);

/** Under the line: whose words the question is. The bot wrote it and its choices, so nothing here says kwant checked them. */
export const askedText = (bot: string): string => `${bot || 'The bot'} asked:`;
/** What the "See the question" button is for, to a screen reader: a chat can have several of these lines. */
export const seeQuestionLabel = (bot: string, y: Pick<StandingYes, 'name'>): string => `See the question: ${bot || 'the bot'}, updating ${y.name}`;
