// santa-public: "Made with kwant" on every guest and organizer screen (plan.md decision 8). A thin strip; after the
// reveal and on the ended screen a slightly bigger card. Links to kwant.si with ?ref=santa, opened in a new tab so the
// Secret Santa page stays where it is. Copy from the plan until Mira's design.md lands; the classes are hers to restyle.
import { h } from '../dom';

export const KWANT_URL = 'https://kwant.si/?ref=santa';

export function madeStrip(big = false): HTMLElement {
  const link = h('a', { href: KWANT_URL, rel: 'noopener', target: '_blank', class: 'mk-link', 'data-made': '' }, 'Made with kwant');
  if (!big) return h('footer', { class: 'mk-strip', role: 'contentinfo' }, link, h('span', { class: 'mk-rest' }, ' · run your own Secret Santa and more on your own computer'));
  return h(
    'footer',
    { class: 'mk-strip mk-card', role: 'contentinfo' },
    h('b', null, link),
    h('p', null, 'This Secret Santa ran on kwant.si. kwant runs Secret Santas, quizzes and a whole team of helpers on your own computer, free.'),
    h('a', { href: KWANT_URL, rel: 'noopener', target: '_blank', class: 'mk-go' }, 'See what kwant does'),
  );
}
