// santa-public v2: "Your Secret Santa is ready", the card under Santa's message on a `make: "santa"` desk (Lin's
// `card: {kind: "santa_ready", ...}`). Join QR drawn here from join_url (the `qr` chunk, loaded only when a card shows;
// no request leaves the page). Share, copy, and, for the guest who made it, the organizer link to keep.
// Every value is shown as given: the page counts nothing and parses no HTML.
import { h } from '../dom';
import { day } from '../app';
import type { SantaCard } from './view';

export interface CardEnv {
  /** navigator.share and navigator.clipboard, when the browser has them. */
  nav?: { share?: (d: { title?: string; text?: string; url?: string }) => Promise<void>; clipboard?: { writeText(t: string): Promise<void> } };
}

const NS = 'http://www.w3.org/2000/svg';

/** The join QR as one SVG path; filled in once the small `qr` chunk is here. */
function qrBox(url: string, title: string): HTMLElement {
  const box = h('div', { class: 'sc-qr', role: 'img', 'aria-label': `QR code to join ${title || 'the Secret Santa'}` });
  void import('../screen/qr')
    .then(({ qrPath }) => {
      const { size, d } = qrPath(url);
      const s = document.createElementNS(NS, 'svg');
      s.setAttribute('viewBox', `0 0 ${size} ${size}`);
      s.setAttribute('aria-hidden', 'true');
      s.setAttribute('focusable', 'false');
      s.setAttribute('shape-rendering', 'crispEdges');
      const p = document.createElementNS(NS, 'path');
      p.setAttribute('d', d);
      s.append(p);
      box.append(s);
    })
    .catch(() => box.append(h('span', { class: 'sc-qrno' }, 'Use the link below')));
  return box;
}

/** A button that copies `text` and says so in a polite live region for 2 s. */
function copyBtn(env: CardEnv, label: string, text: string, done: string, cls = 'gbtn ghost'): HTMLElement {
  const said = h('span', { class: 'vh sc-said', role: 'status', 'aria-live': 'polite' });
  const b = h('button', { type: 'button', class: `${cls} sc-copy` }, label) as HTMLButtonElement;
  b.addEventListener('click', () => {
    const cb = env.nav?.clipboard;
    const ok = () => {
      said.textContent = done;
      b.textContent = done;
      setTimeout(() => {
        b.textContent = label;
        said.textContent = '';
      }, 2000);
    };
    if (!cb) {
      said.textContent = `Copy this link: ${text}`;
      return;
    }
    cb.writeText(text).then(ok, () => (said.textContent = `Copy this link: ${text}`));
  });
  return h('span', { class: 'sc-cb' }, b, said);
}

export function santaCard(c: SantaCard, env: CardEnv): HTMLElement {
  const title = c.title || 'Secret Santa';
  const facts = [c.gift_on ? `Gifts on ${day(c.gift_on)}` : null, c.budget ? `Budget ${c.budget}` : null, c.reveal ? 'Reveal at the end' : 'Stays a secret'].filter(Boolean) as string[];
  const shareFn = env.nav?.share;
  const share = shareFn
    ? (() => {
        const b = h('button', { type: 'button', class: 'gbtn sc-share' }, 'Share invite');
        b.addEventListener('click', () => void shareFn({ title, text: `Join "${title}", our Secret Santa`, url: c.join_url }).catch(() => undefined));
        return b;
      })()
    : null;
  const org = c.organizer_url
    ? h(
        'div',
        { class: 'sc-org', role: 'group', 'aria-label': 'Your organizer link' },
        h('p', { class: 'sc-oh' }, h('b', null, 'Save your organizer link'), h('span', null, ' It opens the organizer page: who joined, couples to keep apart, the draw. Anyone with it can run this Secret Santa, so keep it to yourself.')),
        h('div', { class: 'sc-row' }, copyBtn(env, 'Copy organizer link', c.organizer_url, 'Copied'), h('a', { class: 'gbtn ghost sc-open', href: c.organizer_url, target: '_blank', rel: 'noopener noreferrer' }, 'Open organizer page')),
      )
    : null;
  return h(
    'section',
    { class: 'scard', 'data-santa-card': c.code, 'aria-label': `Your Secret Santa is ready: ${title}` },
    h('p', { class: 'sc-k' }, 'Your Secret Santa is ready'),
    h('h3', { class: 'sc-t' }, title),
    h('ul', { class: 'sc-f' }, facts.map((f) => h('li', null, f))),
    h(
      'div',
      { class: 'sc-join' },
      qrBox(c.join_url, title),
      h('div', { class: 'sc-jt' }, h('p', null, 'Friends scan this or open the link to join.'), h('a', { class: 'sc-url', href: c.join_url, target: '_blank', rel: 'noopener noreferrer' }, c.join_url.replace(/^https:\/\//, ''))),
    ),
    h('div', { class: 'sc-row' }, share, copyBtn(env, 'Copy invite link', c.join_url, 'Copied', share ? 'gbtn ghost' : 'gbtn')),
    org,
  );
}
