// santa-public v2: the "made with" strip. A box with the `made_with` setting on puts `made_with: {text, url}` in its
// public /info (Lin, santa-public/server-impl.md §4; only there): the desk, Santa and organizer pages read /info once at
// start (any other envelope that carries it works too). When it is there, those pages show it as a strip, and after the
// reveal as a bigger end card; when it is not, every page keeps its usual small "made with kwant".
// The text goes in as text; only an https link is followed, opened in a new tab without a referrer.
import { h, svg } from './dom';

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

/** The kwant logo tile (Mira's 16x17 pixel mark; its palette is the logo's own). */
export const kwLogo = (): HTMLElement =>
  h(
    'span',
    { class: 'mk-logo', 'aria-hidden': 'true' },
    svg(
      '0 0 16 17',
      [[4,5,8,1,2],[3,6,10,1,2],[2,7,12,7,2],[3,14,10,1,2],[10,4,1,1,0],[5,8,2,3,0],[9,8,2,3,0],[6,12,1,1,0],[9,12,1,1,0],[7,13,2,1,0],[10,1,2,2,1],[4,15,8,1,1],[13,7,1,7,1],[4,16,2,1,1],[10,16,2,1,1],[3,11,2,1,3],[11,11,2,1,3]],
      'px',
      undefined,
      ['#1d1147', '#ddd5ff', '#fff', '#b8a9fb'],
    ),
  );

/** made_with's link with a `ref` for kwant.si's counts. */
export function refUrl(m: MadeWith, ref: string): string {
  const u = new URL(m.url);
  u.searchParams.set('ref', ref);
  return u.href;
}

/**
 * The strip (Mira D6): logo, `line` (the box's text unless the page says its own), and "Get your own team of bots".
 * Without `made_with`, the plain footer.
 */
export function madeStrip(m: MadeWith | undefined, line = m?.text): HTMLElement {
  if (!m) return plainMadeWith();
  return h(
    'footer',
    { class: 'mkstrip', 'data-made-with': '' },
    h(
      'a',
      { href: refUrl(m, 'santa'), rel: 'noopener noreferrer', target: '_blank', class: 'mk-a' },
      kwLogo(),
      h('span', { class: 'mk-t' }, h('b', null, line), h('span', null, h('u', null, 'Get your own team of bots'), ' \u2192 kwant.si')),
    ),
  );
}
