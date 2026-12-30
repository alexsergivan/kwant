// accented-names-on-screen: the one rule for which name a typed "@…" says, the same as the server's
// (src/router/tags.rs, is_name_char and is_handle_of). Both are checked against tests/fixtures/typed_names.json.
// A name is letters, digits, _ and -, with Latin letters that carry an accent or are their own (é, ø, ł, ß, ế) and
// accents typed after their letter. Other scripts end it, since Japanese and Chinese put no space after a name.
import { legacyHandle, mentionHandle } from './mentionHandle';

const LETTER = 'A-Za-z0-9_\\-\\u00C0-\\u00D6\\u00D8-\\u00F6\\u00F8-\\u02AF\\u1E00-\\u1EFF';
const ACCENT = '\\u0300-\\u036F';
const NAME = `[${LETTER}][${LETTER}${ACCENT}]*`;
const NAME_CHAR = new RegExp(`[${LETTER}${ACCENT}]`);
/** The name, then what makes it a dotted one ("@josé.pérez"), which is no teammate's. */
const AT_NAME = new RegExp(`@(${NAME})(\\.[A-Za-z0-9_][${LETTER}${ACCENT}.]*)?`, 'g');
const QUERY = new RegExp(`(?:^|\\s)@((?:${NAME})?)$`);
const FIRST_NAME = new RegExp(`^(?:${NAME})?`);
/** What a dead key shows until its letter comes ("´" before é, on a Mac). */
const DEAD_KEY = /[`^~\u00A8\u00AF\u00B0\u00B4\u00B8\u02C6\u02C7\u02D8-\u02DD]$/;

export const hasAccents = (s: string) => /[^\x00-\x7F]/.test(s);

interface Typed {
  /** Null when it only looks like a name: an email address or a dotted name. */
  name: string | null;
  /** Where it is in the text, from its "@". */
  start: number;
  end: number;
}

/**
 * Every "@…" in `text`. One with no accent in or against it reads as it always did here, so "@mr.absurdia" still
 * says "mr" and "ann@acme.io" still says "acme".
 */
function readAts(text: string): Typed[] {
  if (!text.includes('@')) return [];
  return [...text.matchAll(AT_NAME)].map((m) => {
    const before = text[m.index - 1] ?? '';
    const joined = NAME_CHAR.test(before);
    const plain = !hasAccents(joined ? before + m[0] : m[0]);
    return { name: plain || (!joined && !m[2]) ? m[1] : null, start: m.index, end: m.index + 1 + m[1].length };
  });
}

/** The names typed after an "@" in `text`, in order. */
export const typedNames = (text: string) => readAts(text).filter((t): t is Typed & { name: string } => t.name !== null);

/** `text` cut at its @names, like `split` with a group: the odd pieces are the names, with their "@". */
export function splitAtNames(text: string): string[] {
  const out: string[] = [];
  let at = 0;
  for (const { start, end } of typedNames(text)) {
    out.push(text.slice(at, start), text.slice(start, end));
    at = end;
  }
  return [...out, text.slice(at)];
}

/** The name being typed at the end of `text` ("" right after the "@"), or null. `composing`: a letter is half typed. */
export function nameBeingTyped(text: string, composing = false): string | null {
  return QUERY.exec(composing ? text.replace(DEAD_KEY, '') : text)?.[1] ?? null;
}

/** The name `text` starts with, or "". */
export const nameAtStart = (text: string) => FIRST_NAME.exec(text)?.[0] ?? '';

/** Lower case without accents ("JOSÉ" is "jose"). ø, ł, ß and đ are letters of their own and stay. */
function plainLetters(s: string): string {
  let out = '';
  for (const c of s.normalize('NFC')) {
    if (/[\u0300-\u036F]/.test(c)) continue;
    out += (hasAccents(c) && NAME_CHAR.test(c) ? (c.normalize('NFD').match(/[A-Za-z0-9]/)?.[0] ?? c) : c).toLowerCase();
  }
  return out;
}

/** Every way to type the bot called `name`: its handle, the one it had before, and its name with its accents. */
const waysToType = (name: string) => [
  mentionHandle(name),
  legacyHandle(name),
  Array.from(name.normalize('NFC')).filter((c) => NAME_CHAR.test(c) && c !== '_' && c !== '-').join(''),
];

/** Lower case for a-z only, how the server compares whole names. */
const asciiLower = (s: string) => s.replace(/[A-Z]+/g, (c) => c.toLowerCase());

/** Whether `typed`, a name with accents, is the bot called `name` ("@José" and "@JOSÉ" are José, never Jos). */
export const isBotTyped = (name: string, typed: string) =>
  asciiLower(name) === asciiLower(typed) || waysToType(name).some((w) => plainLetters(w) === plainLetters(typed));

/** Whether `typed`, a name with accents, is the team called `name`: its whole name, whatever the case and accents. */
const isTeamTyped = (name: string, typed: string) => plainLetters(name) === plainLetters(typed);

/** Whether `typed` says this bot or team: its handle or a team's name in any case, or with accents, its name. */
export const isTyped = (typed: string, of: { type: 'kwant' | 'team'; name: string; handle?: string }) =>
  !hasAccents(typed)
    ? (of.handle ?? of.name).toLowerCase() === typed.toLowerCase()
    : of.type === 'kwant'
      ? isBotTyped(of.name, typed)
      : isTeamTyped(of.name, typed);

/** Whether the list after "@" shows a bot or team for `query`; `more`: its title and what it is good at. */
export function matchesTyped(query: string, of: { name: string; handle?: string }, more: string[] = []): boolean {
  if (!hasAccents(query)) return [of.name, of.handle ?? '', ...more].some((w) => w.toLowerCase().includes(query.toLowerCase()));
  const q = plainLetters(query);
  return [of.name, ...waysToType(of.name), ...more].some((w) => plainLetters(w).includes(q));
}

/** How far `name` is from what was `typed`: 0 written exactly so, 1 in another case, 2 only its letters are the same. */
function distance(name: string, typed: string): number {
  const [a, b] = [name, typed].map((s) => Array.from(s.normalize('NFC')).filter((c) => NAME_CHAR.test(c)).join(''));
  return a === b ? 0 : a.toLowerCase() === b.toLowerCase() ? 1 : 2;
}

/** The nearest of `names` that `matches` says is `typed`, then the first. */
const closest = (names: string[], typed: string, matches: (name: string, typed: string) => boolean) =>
  names
    .filter((n) => matches(n, typed))
    .reduce<string | undefined>((best, n) => (best === undefined || distance(n, typed) < distance(best, typed) ? n : best), undefined);

/**
 * Which team or bot `typed`, a name with accents, says: the server's pick (`who` in src/server/routes.rs). A team goes
 * first, unless a bot's name is nearer. `name` is its own name, so a team called like a bot's handle is not that bot.
 */
export function whoIsTyped(typed: string, teams: string[], bots: string[]): { type: 'kwant' | 'team'; name: string } | null {
  const team = closest(teams, typed, isTeamTyped);
  const bot = closest(bots, typed, isBotTyped);
  if (team !== undefined && (bot === undefined || asciiLower(team) === asciiLower(typed) || distance(team, typed) <= distance(bot, typed))) {
    return { type: 'team', name: team };
  }
  return bot === undefined ? null : { type: 'kwant', name: bot };
}

/**
 * Where `text` names one of `bots`, in order. `whole` finds an "@" with a bot's whole name (global), and `joined` a
 * character that can't come right before it. They can't see where a name with accents ends, so one cut short ("@Jos" in
 * "@José") doesn't count, and one typed with accents is found by the rule.
 */
export function botsNamed(text: string, bots: string[], whole: RegExp, joined: RegExp): { start: number; end: number }[] {
  const accented = readAts(text).filter((t) => t.name === null || hasAccents(t.name));
  const out = [...text.matchAll(whole)]
    .map((m) => ({ start: m.index, end: m.index + m[0].length }))
    .filter((f) => !joined.test(text[f.start - 1] ?? ''))
    .filter((f) => !accented.some((t) => t.start === f.start && (t.name === null || f.end < t.end)));
  for (const t of accented) {
    if (t.name !== null && !joined.test(text[t.start - 1] ?? '') && !out.some((f) => f.start === t.start) && bots.some((b) => isBotTyped(b, t.name!))) out.push({ start: t.start, end: t.end });
  }
  return out.sort((a, b) => a.start - b.start);
}
