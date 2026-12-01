// Text rules ported from src/pocket/words.rs: names (clean_name), free text with links stripped (clean_text), and the
// same blocked-word lists. Only the limits differ: names here are up to 40 characters (kwant's own pocket uses 20).

export const NAME_MAX = 40;
export const WISH_MAX = 500;

const ANYWHERE = ['fuck', 'shit', 'nigg', 'fagg', 'retard', 'whore', 'hitler', 'rapist', 'wanker', 'bastard', 'asshole'];
const WHOLE = new Set([
  'fag', 'cunt', 'cunts', 'dick', 'cock', 'rape', 'nazi', 'twat', 'slut', 'spic', 'kike', 'chink', 'pussy', 'wank', 'bitch', 'porn', 'sex', 'penis',
  'anus', 'tits', 'boobs', 'dildo', 'nazis', 'kkk',
]);
const TLDS = new Set([
  'com', 'net', 'org', 'io', 'ly', 'co', 'uk', 'de', 'si', 'me', 'app', 'shop', 'info', 'biz', 'ru', 'fr', 'es', 'it', 'nl', 'eu', 'us', 'ca',
  'au', 'gg', 'tv', 'xyz', 'link', 'be', 'ch', 'at', 'pl', 'ua', 'in', 'jp', 'cn', 'br', 'to', 'dev', 'ai', 'gl', 'page', 'site', 'store',
]);
const LEET = { 0: 'o', 1: 'i', '!': 'i', '|': 'i', 3: 'e', 4: 'a', '@': 'a', 5: 's', $: 's', 7: 't', 8: 'b' };

const CONTROL = /\p{Cc}/u;
const ALNUM = /[\p{Alphabetic}\p{N}]/u;
/** Zero-width and direction marks (words.rs is_format). */
const isFormat = (c) => {
  const n = c.codePointAt(0);
  return (n >= 0x200b && n <= 0x200f) || (n >= 0x202a && n <= 0x202e) || (n >= 0x2060 && n <= 0x2064) || n === 0xfeff || n === 0xad;
};
const words = (s) => s.split(/\s+/u).filter(Boolean);
const chars = (s) => [...s].length;
const unleet = (s) => [...s].map((c) => LEET[c] ?? c).join('');
const squash = (s) => [...s].filter((c) => ALNUM.test(c)).join('');
const parts = (s) => s.split(/[^\p{Alphabetic}\p{N}]/u);

export class TextError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

/** Whole-string filter for a name (words.rs blocked). */
export function blocked(text) {
  const lower = text.normalize('NFKC').toLowerCase();
  if (lower.includes('://') || lower.includes('www.') || lower.includes('http')) return true;
  const plain = unleet(lower);
  const sq = squash(plain);
  if (ANYWHERE.some((w) => sq.includes(w))) return true;
  return parts(plain).some((w) => WHOLE.has(w)) || WHOLE.has(sq);
}

/** Word-by-word filter for sentences (words.rs blocked_text). */
export function blockedText(text) {
  const lower = text.normalize('NFKC').toLowerCase();
  return words(lower).some((word) => {
    const plain = unleet(word);
    const sq = squash(plain);
    return ANYWHERE.some((w) => sq.includes(w)) || WHOLE.has(sq) || parts(plain).some((p) => WHOLE.has(p));
  });
}

/** The name as shown and its key (NFKC, lower case), unique in a group. Throws TextError. */
export function cleanName(raw, max = NAME_MAX) {
  if (typeof raw !== 'string') throw new TextError('name_empty', 'Type a name.');
  const shown = words([...raw.normalize('NFC')].filter((c) => !CONTROL.test(c) && !isFormat(c)).join('')).join(' ');
  if (!shown) throw new TextError('name_empty', 'Type a name.');
  if (chars(shown) > max) throw new TextError('name_too_long', `Names are at most ${max} characters.`);
  const key = shown.normalize('NFKC').toLowerCase();
  if (blocked(key)) throw new TextError('name_not_allowed', 'Pick another name.');
  return { shown, key };
}

/** NFC, control characters made spaces, invisible characters dropped, spaces collapsed. */
export function flatten(raw) {
  return words([...String(raw).normalize('NFC')].map((c) => (CONTROL.test(c) ? ' ' : c)).filter((c) => !isFormat(c)).join('')).join(' ');
}

/** A word that reads as a link (words.rs is_link). */
export function isLink(word) {
  const t = word.replace(/^[()[\]{}<>"'.,!?;:*]+|[()[\]{}<>"'.,!?;:*]+$/g, '').toLowerCase();
  if (t.includes('://') || t.startsWith('www.') || t.startsWith('mailto:') || t.startsWith('tel:')) return true;
  const i = t.search(/[/?#]/);
  const host = i >= 0 ? t.slice(0, i) : t;
  const hasPath = i >= 0;
  const labels = host.split('.');
  const tld = labels[labels.length - 1];
  return (
    labels.length >= 2 &&
    labels.every((l) => l.length > 0 && [...l].every((c) => ALNUM.test(c) || c === '-')) &&
    tld.length >= 2 &&
    /^[a-z]+$/.test(tld) &&
    (hasPath || TLDS.has(tld))
  );
}

/** Free text: at most `max` characters (counted before links go), links dropped, word filter. Throws TextError. */
export function cleanText(raw, max) {
  const flat = flatten(raw ?? '');
  if (chars(flat) > max) throw new TextError('too_long', `That's too long: at most ${max} characters.`);
  const kept = flat
    .split(' ')
    .filter((w) => !isLink(w))
    .join(' ')
    .trim()
    .replace(/ +/g, ' ');
  if (!kept) throw new TextError('empty', 'Type something first.');
  if (blockedText(kept)) throw new TextError('not_allowed', 'Please use other words.');
  return kept;
}
