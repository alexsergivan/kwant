// santa-public v2: the "made with" strip. A box with the `made_with` setting on puts `made_with: {text, url}` at the
// top level of every v1 envelope (/info, the page boot, state, join, rejoin, ws frames, the host's signin, state and
// action; Lin, santa-public/server-impl.md). When it is there, the desk, join, match and host remote pages show it as a
// strip, and after the reveal as a bigger end card; when it is not, every page keeps its usual small "made with kwant".
// The text goes in as text; only an https link is followed, opened in a new tab without a referrer.
import { h } from './dom';

export interface MadeWith {
  text: string;
  url: string;
}

const MAX_TEXT = 140;

/** The envelope's `made_with`, or undefined when it is missing, malformed or not an https link. */
export function madeWithFrom(json: unknown): MadeWith | undefined {
  const j = json && typeof json === 'object' ? (json as { made_with?: unknown }).made_with : undefined;
  if (!j || typeof j !== 'object') return undefined;
  const { text, url } = j as { text?: unknown; url?: unknown };
  if (typeof text !== 'string' || typeof url !== 'string') return undefined;
  const t = text.replace(/\s+/g, ' ').trim();
  if (!t || [...t].length > MAX_TEXT) return undefined;
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return undefined;
  }
  if (u.protocol !== 'https:' || u.username || u.password) return undefined;
  return { text: t, url: u.href };
}

/** The usual small footer every guest page had before (kept when the box has no `made_with`). */
export function plainMadeWith(): HTMLElement {
  return h('footer', { class: 'madewith' }, 'made with ', h('a', { href: 'https://kwant.si', rel: 'noopener noreferrer', target: '_blank' }, 'kwant'));
}

/** The strip, or the plain footer without `made_with`. */
export function madeStrip(m: MadeWith | undefined): HTMLElement {
  if (!m) return plainMadeWith();
  return h(
    'footer',
    { class: 'mkstrip', 'data-made-with': '' },
    h('a', { href: m.url, rel: 'noopener noreferrer', target: '_blank', class: 'mk-a' }, h('span', { class: 'mk-k' }, 'kwant'), h('span', { class: 'mk-t' }, m.text)),
  );
}

/** The end card after the reveal (and on the ended screen): the same words, bigger, with one button. */
export function madeCard(m: MadeWith | undefined): HTMLElement {
  if (!m) return plainMadeWith();
  return h(
    'footer',
    { class: 'mkcard', 'data-made-card': '' },
    h('p', { class: 'mk-t' }, m.text),
    h('a', { href: m.url, rel: 'noopener noreferrer', target: '_blank', class: 'gbtn mk-go' }, 'See what kwant does'),
  );
}
