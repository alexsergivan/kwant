/**
 * The longest name a bot, a team or a channel may have, in characters: the server's MAX_NAME_CHARS
 * (src/db/models.rs). A longer name saved before the limit keeps working until it is changed.
 */
export const MAX_NAME_CHARS = 40;

/** Characters as a person counts them (an emoji is one), the way the server counts. */
export const nameLength = (name: string) => Array.from(name.trim()).length;

/**
 * A new bot's title, from the first line of its job: its first phrase (up to the first . ! ? ; : or a comma), at
 * most 40 characters cut after a whole word, first letter capitalised. Empty when there's no job: a bot is
 * better untitled than "AI Specialist".
 */
export function jobTitle(job: string): string {
  const line = job
    .split('\n')
    .map((l) => l.trim().replace(/^([-*•>#]+|\d+[.)])\s*/, '').trim())
    .find(Boolean);
  if (!line) return '';
  let phrase = line.split(/[.!?;:,]\s|[.!?;:,]$/)[0].trim();
  if (Array.from(phrase).length > MAX_NAME_CHARS) {
    const words = phrase.split(/\s+/);
    phrase = '';
    for (const w of words) {
      const next = phrase ? `${phrase} ${w}` : w;
      if (Array.from(next).length > MAX_NAME_CHARS) break;
      phrase = next;
    }
    if (!phrase) phrase = Array.from(words[0]).slice(0, MAX_NAME_CHARS).join('');
  }
  const chars = Array.from(phrase);
  return chars.length ? chars[0].toUpperCase() + chars.slice(1).join('') : '';
}
