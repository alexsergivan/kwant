// santa-public v2: the end card after the reveal and on the ended page (Mira D7, `.mwk-card`). Only the Santa page
// draws it, so it lives in that page's own chunk. Without `made_with` the page keeps its plain footer.
import { creature, h } from '../dom';
import { kwLogo, plainMadeWith, refUrl, type MadeWith } from '../madewith';

export function madeCard(m: MadeWith | undefined): HTMLElement {
  if (!m) return plainMadeWith();
  return h(
    'footer',
    { class: 'mkcard', 'data-made-card': '' },
    h('div', { class: 'mk-h' }, kwLogo(), h('div', null, h('p', { class: 'mk-k' }, 'Made with kwant'), h('h3', null, 'Santa set this up from one message'))),
    h('p', null, 'Santa is a kwant bot. kwant is a free, open-source app that gives you your own team of AI bots on your computer. They ask before anything risky.'),
    h('div', { class: 'mk-crew', 'aria-hidden': 'true' }, ['antenna', 'ears', 'visor', 'beret', 'bulb'].map((a) => creature(a, 'xs'))),
    h('a', { href: refUrl(m, 'santa-end'), rel: 'noopener noreferrer', target: '_blank', class: 'gbtn mk-go' }, 'Get your own team of bots →'),
    h('a', { href: new URL('/santa', m.url).href, rel: 'noopener noreferrer', target: '_blank', class: 'gbtn ghost mk-again' }, 'Start another Secret Santa'),
    h('p', { class: 'mk-s' }, 'Free · Mac, Windows, Linux or your server'),
  );
}
