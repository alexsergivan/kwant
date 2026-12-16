// santa-public v2: the ready card under Santa's message on a `make: "santa"` desk (Lin's `card: {kind: "santa_ready",
// ...}`; Mira's design D4/D5). Step 1, only for the guest who made it: the organizer link, shown masked (`#host=` and 12
// dots: the key is never in the page's text or attributes; Copy and Open use the real link), and "I've saved it", which
// folds the step for this Santa on this phone. Step 2: the join QR (drawn here; no request leaves the page), the link,
// Copy invite, Share, Join yourself. Every value is shown as given: the page counts nothing and parses no HTML.
import { h } from '../dom';
import { clock, day } from '../app';
import type { DeskIcon } from './look';
import type { SantaCard } from './view';
import type { Store } from './outbox';
import type { Tg } from '../tg/launch';

export interface CardEnv {
  /** navigator.share and navigator.clipboard, when the browser has them. */
  nav?: { share?: (d: { title?: string; url?: string }) => Promise<void>; clipboard?: { writeText(t: string): Promise<void> } };
  store?: Store | null;
  /** Opens a link in a new tab without leaving it in the page (window.open). */
  open?: (url: string) => void;
  /** The desk's icons and Santa's 28 px face, handed in so this chunk shares no module with the desk (look.ts). */
  icon: (name: DeskIcon) => SVGSVGElement;
  face: () => HTMLElement;
  /** tg-mini-app: the Telegram bridge (only when Telegram launched the page) and `/info.telegram.bot`. */
  tg?: Tg;
  bot?: string;
}

const NS = 'http://www.w3.org/2000/svg';
const SAVED = 'kw-santa-saved:';
let dIcon: CardEnv['icon'];

/** The join QR as one SVG path; filled in once the small `qr` chunk is here. */
function qrBox(url: string, title: string): HTMLElement {
  const box = h('div', { class: 'sc-qr', role: 'img', 'aria-label': `QR code to join ${title}` });
  void import('../screen/qr')
    .then(({ qrPath }) => {
      const { size, d } = qrPath(url);
      const s = document.createElementNS(NS, 'svg');
      s.setAttribute('viewBox', `0 0 ${size} ${size}`);
      s.setAttribute('shape-rendering', 'crispEdges');
      const p = document.createElementNS(NS, 'path');
      p.setAttribute('d', d);
      s.append(p);
      box.append(s);
    })
    .catch(() => box.append(h('span', { class: 'sc-qrno' }, 'Use the link below')));
  return box;
}

const btn = (cls: string, label: string, go: (b: HTMLElement) => void): HTMLElement => {
  const b = h('button', { type: 'button', class: `sc-b ${cls}` }, label);
  b.addEventListener('click', () => go(b));
  return b;
};

/** Copies `text`, then says so on the button and in a polite live region for 2 s; without a clipboard it says so. */
function copy(env: CardEnv, said: HTMLElement, b: HTMLElement, text: string, label: string): void {
  const fail = () => void (said.textContent = "Copy didn't work in this browser.");
  const cb = env.nav?.clipboard;
  if (!cb) return fail();
  cb.writeText(text).then(() => {
    said.textContent = b.textContent = 'Copied';
    setTimeout(() => {
      b.textContent = label;
      said.textContent = '';
    }, 2000);
  }, fail);
}

const lab = (n: string, text: string, small: string): HTMLElement =>
  h('p', { class: 'sc-lab' }, h('span', { class: 'sc-n', 'aria-hidden': 'true' }, n), text, h('small', null, small));

const bare = (u: string): string => u.replace(/^https?:\/\//, '');

function orgStep(c: SantaCard, org: string, env: CardEnv, said: HTMLElement): HTMLElement {
  const key = SAVED + c.code;
  const open = () => (env.open ? env.open(org) : undefined);
  const wrap = h('div', { class: 'sc-org', role: 'group', 'aria-label': 'Your organizer link' });
  const draw = (saved: boolean) => {
    if (saved) {
      const o = btn('quiet sc-link', 'Open', open);
      o.setAttribute('aria-label', 'Open your organizer page');
      wrap.replaceChildren(h('div', { class: 'sc-fold' }, h('span', { class: 'sc-n ok', 'aria-hidden': 'true' }, dIcon('tick')), 'Organizer link saved', o));
      return;
    }
    const box = h('input', { type: 'checkbox', class: 'sc-cbx' }) as HTMLInputElement;
    box.addEventListener('change', () => {
      if (!box.checked) return;
      try {
        env.store?.setItem(key, '1');
      } catch {
        /* private mode: it folds for now */
      }
      draw(true);
      (wrap.querySelector('button') as HTMLElement | null)?.focus();
    });
    const page = org.split('#')[0];
    wrap.replaceChildren(
      lab('1', 'Save your organizer link', "you'll need it"),
      h(
        'div',
        { class: 'sc-save' },
        h('p', null, h('b', null, 'Your organizer page:'), " who joined, Draw names, PIN reset codes. Santa can't email it to you, and it isn't in the chat text. Bookmark it or keep it in your notes."),
        h('p', { class: 'sc-key', role: 'img', 'aria-label': 'Organizer link, private' }, bare(page), '#host=', h('b', null, '•'.repeat(12))),
        h('div', { class: 'sc-row' }, btn('', 'Copy link', (b) => copy(env, said, b, org, 'Copy link')), btn('', 'Open page', open)),
        h('label', { class: 'sc-check' }, box, h('span', { class: 'sc-box', 'aria-hidden': 'true' }, dIcon('tick')), "I've saved it"),
      ),
    );
  };
  draw(env.store?.getItem(key) === '1');
  return wrap;
}

/** "Deleted on Sat, Dec 26." (the box's delete day, as given). */
const keepLine = (c: SantaCard): HTMLElement | null => (c.delete_on ? h('p', { class: 'keep' }, dIcon('clock'), `Deleted on ${day(c.delete_on)}.`) : null);

export function santaCard(c: SantaCard, env: CardEnv): HTMLElement {
  dIcon = env.icon;
  const title = c.title || 'Secret Santa';
  const said = h('p', { class: 'vh', role: 'status', 'aria-live': 'polite' });
  const pill = (...k: (Node | string)[]) => h('li', null, ...k);
  const share = env.nav?.share;
  // tg-mini-app: inside Telegram, with a bot on the box, Telegram's own chat picker is the first way to invite. Its link
  // is t.me/<bot>?startapp=<join code>, built from join_url only: the organizer link never goes near it.
  const tgPath = env.tg && env.bot ? env.tg.invite(env.bot, c.join_url, title) : undefined;
  const tgSend = tgPath
    ? btn('pri sc-tg', 'Send in Telegram', () => env.tg?.open(tgPath))
    : null;
  return h(
    'section',
    { class: 'scard', 'data-santa-card': c.code, 'aria-label': `Your Secret Santa is ready: ${title}` },
    h('div', { class: 'sc-h' }, env.face(), h('div', null, h('p', { class: 'sc-k' }, 'Secret Santa · ready'), h('h3', { class: 'sc-t' }, title))),
    h(
      'ul',
      { class: 'sc-f' },
      c.budget ? pill(`${c.budget} each`) : null,
      c.gift_on ? pill(dIcon('cal'), day(c.gift_on)) : null,
      c.reveal_at ? pill(`Reveal ${clock(c.reveal_at)}`) : c.reveal ? null : pill('No reveal'),
      c.keep_apart.map(([a, b]) => pill(`${a} & ${b} apart`)),
    ),
    c.organizer_url ? [orgStep(c, c.organizer_url, env, said), h('hr')] : null,
    lab(c.organizer_url ? '2' : '•', 'Invite your group', 'one QR for everyone'),
    qrBox(c.join_url, title),
    h('p', { class: 'sc-url' }, bare(c.join_url), h('small', null, 'Friends scan it or open the link. No app, no sign-up.')),
    tgSend,
    h(
      'div',
      { class: 'sc-row' },
      btn(tgSend ? '' : 'pri', 'Copy invite', (b) => copy(env, said, b, c.join_url, 'Copy invite')),
      // Inside Telegram (Ada, #1912) Share goes: next to Send in Telegram it is a second share that does nearly the same,
      // and Telegram's Android WebView mostly has no navigator.share. Outside Telegram it stays as it was.
      env.tg ? null : btn('', 'Share', (b) => (share ? void share({ title, url: c.join_url }).catch(() => undefined) : copy(env, said, b, c.join_url, 'Share'))),
    ),
    h('a', { class: 'sc-b quiet', href: c.join_url, target: '_blank', rel: 'noopener noreferrer' }, 'Join yourself'),
    keepLine(c),
    said,
  );
}
