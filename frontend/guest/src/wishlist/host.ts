// F4: the wishlist owner's page. Opens from the owner's link /p/<code>#host=<key> (or a one-time #remote=<token>),
// signs in once (the box sets the host cookie), then reads host/state and ws?view=host and edits with host/action.
//
// No claim signal (Rigel's s11/qa.md rule): this page draws only what wishHostFrom keeps, which carries nothing about
// claims unless the list was made with show_claimed_to_owner. The box hides `version` from the host and dedupes its
// socket by the `seen` tag, so a claim pushes nothing here; without a socket the page asks `host/state?seen=<tag>`
// every 10 s, which answers 204 while the owner's view is unchanged. No counter, timer, animation or "updated" line
// moves when a guest claims. "Opened by" counts the guests who opened the link (they join on open, never at a claim).
import { Api, backoff, Env, Live } from '../api';
import type { Tg } from '../tg/launch';
import { h, Kid } from '../dom';
import { day } from '../app';
import { madeStrip } from '../madewith';
import { linkEl } from './app';
import { gift, wIcon, wishBot } from './look';
import { HostItem, wishHostFrom, WishHostView } from './view';

/** Without a socket the owner's page asks this often; nothing a guest does changes what it sees anyway. */
export const POLL_HOST_MS = 10_000;

/** The kit's limits (wishlist.rs). */
const MAX = { title: 120, note: 300, url: 500, price: 40 };
const MAX_ITEMS = 50;

type Screen = 'loading' | 'live' | 'badkey' | 'slow' | 'gone';
type Draft = { id: string | null; title: string; price: string; url: string; note: string; err: string };

const blank = (): Draft => ({ id: null, title: '', price: '', url: '', note: '', err: '' });

export class WishlistHost {
  readonly api: Api<WishHostView>;
  private live: Live<WishHostView>;
  view: WishHostView | undefined;
  private screen: Screen = 'loading';
  private away = false;
  private busy = '';
  private err = '';
  private confirm = '';
  private draft: Draft | null = null;
  private page: HTMLElement;
  private said: HTMLElement;

  constructor(root: HTMLElement, private env: Env & { tg?: Tg }, readonly code: string, private key?: string, private as: 'key' | 'token' = 'key') {
    this.api = new Api<WishHostView>(env, code, wishHostFrom);
    this.api.statePath = 'host/state';
    this.api.wsPath = 'ws?view=host';
    // The host never gets a `version`, so the shared Api's poll would download the whole state each time. Ask with
    // the `seen` tag alone instead: 204 while nothing the owner sees changed (the S11 kit's cheap path).
    const full = this.api.state;
    this.api.state = (changed = false) => (changed && this.api.seen ? this.api.call(`host/state?seen=${encodeURIComponent(this.api.seen)}`) : full(changed));
    this.live = new Live<WishHostView>(env, this.api, {
      view: (v) => this.show(v),
      away: () => ((this.away = true), this.paint()),
      back: () => ((this.away = false), this.paint()),
      gone: (status, error) => this.gone(status, error),
    });
    this.live.pollMs = POLL_HOST_MS;
    this.page = h('div', { class: 'g wsh wl-host' });
    this.said = h('p', { class: 'vh', role: 'status', 'aria-live': 'polite' });
    document.body.classList.add('kw-wish');
    root.replaceChildren(this.page, this.said);
  }

  private joinUrl(): string {
    return `${this.env.location.protocol}//${this.env.location.host}/p/${encodeURIComponent(this.code)}`;
  }

  async start(_boot?: unknown): Promise<void> {
    this.paint();
    let tries = 0;
    for (;;) {
      const r = this.key ? await this.api.call('host/signin', { [this.as]: this.key }) : await this.api.state();
      if (r.ok) {
        this.key = undefined;
        this.away = false;
        if (r.view) this.show(r.view);
        else {
          const s = await this.api.state();
          if (s.ok && s.view) this.show(s.view);
        }
        this.live.start();
        return;
      }
      if (r.status !== 0 && r.status < 500) return this.gone(r.status, r.error);
      this.away = true;
      this.paint();
      await new Promise<void>((res) => this.env.setTimeout(res, backoff(tries++) * 1000));
    }
  }

  wake(): void {
    if (this.screen === 'live') this.live.now();
  }

  private gone(status: number, error?: string): void {
    this.live.stop();
    this.away = false;
    if ((status === 410 || error === 'ended') && this.view) this.view = { ...this.view, closed: true };
    else this.screen = error === 'slow_down' || status === 429 ? 'slow' : status === 404 || status === 410 ? 'gone' : 'badkey';
    this.paint();
  }

  private show(v: WishHostView): void {
    this.view = v;
    this.screen = 'live';
    this.paint();
  }

  private say(t: string): void {
    this.said.textContent = t;
  }

  /** One write; the box answers with the owner's new view, or refuses in its own words. */
  private async act(tag: string, name: string, body: unknown, done: string, after?: () => void): Promise<boolean> {
    if (this.busy) return false;
    this.busy = tag;
    this.err = '';
    this.paint();
    const r = await this.api.call(name === 'end' ? 'host/end' : 'host/action', name === 'end' ? {} : { name, body });
    this.busy = '';
    if (r.ok) {
      this.confirm = '';
      after?.();
      if (r.view) this.view = r.view;
      this.say(done);
      this.paint();
      return true;
    }
    if (r.status === 401 || r.status === 404 || r.status === 410) {
      this.gone(r.status, r.error);
      return false;
    }
    const msg = r.status === 0 || r.status >= 500 ? "Can't reach kwant right now. Nothing changed; try again." : r.status === 429 ? 'Slow down a little, then try again.' : r.message ?? 'That did not work. Try again.';
    if (this.draft && (tag === 'add' || tag === 'edit')) this.draft.err = msg;
    else this.err = msg;
    this.paint();
    this.page.querySelector<HTMLElement>('[data-err]')?.focus();
    return false;
  }

  private save(): void {
    const d = this.draft;
    if (!d) return;
    const title = d.title.trim();
    const url = d.url.trim();
    if (!title) {
      d.err = 'Give the wish a name.';
      this.paint();
      return void this.page.querySelector<HTMLElement>('[data-k="f-title"]')?.focus();
    }
    if (url && !/^https:\/\//i.test(url)) {
      d.err = 'Links must start with https://';
      this.paint();
      return void this.page.querySelector<HTMLElement>('[data-k="f-url"]')?.focus();
    }
    const body: Record<string, string> = { title };
    if (d.price.trim()) body.price_hint = d.price.trim();
    if (url) body.url = url;
    if (d.note.trim()) body.note = d.note.trim();
    const id = d.id;
    if (id) body.item = id;
    void this.act(id ? 'edit' : 'add', id ? 'edit_item' : 'add_item', body, id ? `${title} is saved.` : `${title} is on the list.`, () => (this.draft = null)).then((ok) => {
      if (ok) this.page.querySelector<HTMLElement>(`[data-k="${id ? `edit-${CSS.escape(id)}` : 'add'}"]`)?.focus();
    });
  }

  // ---------- drawing ----------

  paint(): void {
    const k = (document.activeElement as HTMLElement | null)?.getAttribute('data-k');
    if (this.view?.title) document.title = `Your wishlist · ${this.view.title}`;
    this.page.replaceChildren(...this.body(), madeStrip(this.api.madeWith));
    if (k) this.page.querySelector<HTMLElement>(`[data-k="${CSS.escape(k)}"]`)?.focus({ preventScroll: true });
  }

  private btn(label: string, k: string, on: () => void, cls = 'wl-btn', extra: Record<string, string | boolean | null> = {}): HTMLElement {
    const b = h('button', { type: 'button', class: cls, 'data-k': k, disabled: !!this.busy, ...extra }, label);
    b.addEventListener('click', on);
    return b;
  }

  private mid(mood: 'thinking' | 'finished' | undefined, title: string, line: string): HTMLElement[] {
    return [h('main', { class: 'body mid wl-mid' }, wishBot(64, mood), h('h1', null, title), h('p', { class: 'lead' }, line))];
  }

  private body(): HTMLElement[] {
    if (this.screen === 'badkey') return this.mid('thinking', "This owner link doesn't work", 'Check you copied all of it, or open it again from kwant. Friends use the other link, the one without #host.');
    if (this.screen === 'slow') return this.mid('thinking', 'Too many tries', 'Wait a minute, then open your link again.');
    if (this.screen === 'gone') return this.mid('finished', 'This wishlist has ended', 'It was deleted, as promised.');
    const v = this.view;
    if (!v) return [h('main', { class: 'body mid wl-mid', 'aria-busy': this.away ? null : 'true' }, wishBot(64, 'thinking'), h('p', { class: 'lead' }, this.away ? "Can't reach kwant right now. Trying again..." : 'Opening your wishlist...'))];
    return [
      h(
        'header',
        { class: 'wl-hhead' },
        wishBot(48, v.closed ? 'finished' : undefined),
        h('div', null, h('p', { class: 'wl-k' }, 'Your wishlist'), h('h1', null, v.title || 'Wishlist'), v.closes_at ? h('p', { class: 'small' }, v.closed ? `Closed ${day(v.closes_at)}` : `Open until ${day(v.closes_at)}`) : null),
      ),
      h(
        'main',
        { class: 'body wl-body' },
        this.away ? h('p', { class: 'wl-note', role: 'status' }, "Can't reach kwant right now. Your page catches up when it's back.") : null,
        this.err ? h('p', { class: 'wl-err', role: 'alert', tabindex: '-1', 'data-err': '' }, this.err) : null,
        v.closed ? h('section', { class: 'wl-card' }, h('h2', null, 'This wishlist has closed'), h('p', { class: 'soft' }, 'Friends can still look, but nobody can claim now.')) : this.share(v),
        h('section', { class: 'wl-secret', 'aria-label': 'What you see' }, wIcon('info', 'pi wl-eye'), h('p', null, v.show_claimed ? 'You see which wishes are taken, never by whom.' : "You won't see who claimed what, or what's taken. That keeps it a surprise.")),
        this.list(v),
        v.closed ? null : this.end(),
      ),
    ];
  }

  private share(v: WishHostView): HTMLElement {
    const url = this.joinUrl();
    const nav = navigator as Navigator & { share?: (d: ShareData) => Promise<void> };
    const tgSend = this.env.tg ? this.env.tg.send(v.title || 'My wishlist') : null;
    const share = !this.env.tg && typeof nav.share === 'function' ? this.btn('Share', 'share', () => void nav.share!({ title: v.title, text: v.title, url }).catch(() => undefined), 'gbtn wl-share') : null;
    const copy = this.btn('Copy link', 'copy', () => {
      const done = () => this.say('Link copied.');
      if (nav.clipboard) nav.clipboard.writeText(url).then(done, () => this.say(`Copy this link: ${url}`));
      else this.say(`Copy this link: ${url}`);
    }, share || tgSend ? 'gbtn ghost' : 'gbtn');
    const n = v.guests;
    return h(
      'section',
      { class: 'wl-card', 'aria-labelledby': 'wl-share' },
      h('h2', { id: 'wl-share' }, 'Your wishlist is live'),
      h('p', { class: 'soft' }, 'Send this link to friends. They claim a wish in secret, no account needed.'),
      h('p', { class: 'wl-url' }, url.replace(/^https?:\/\//, '')),
      tgSend,
      h('div', { class: 'wl-row' }, share, copy),
      h('p', { class: 'small wl-opened' }, n === 0 ? 'Nobody has opened it yet.' : `Opened by ${n} ${n === 1 ? 'friend' : 'friends'}`),
    );
  }

  private list(v: WishHostView): HTMLElement {
    const adding = this.draft && !this.draft.id;
    return h(
      'section',
      { class: 'wl-card', 'aria-labelledby': 'wl-wishes' },
      h('h2', { id: 'wl-wishes' }, v.items.length === 1 ? '1 wish' : `${v.items.length} wishes`),
      v.items.length
        ? h('ul', { class: 'wl-items' }, v.items.map((it) => (this.draft?.id === it.id ? h('li', { class: 'wl-item edit' }, this.form(this.draft)) : this.item(it, v))))
        : h('div', { class: 'wl-empty' }, gift('pi big'), h('p', null, 'No wishes yet. Add the first one.')),
      v.closed
        ? null
        : adding
          ? this.form(this.draft!)
          : v.items.length >= MAX_ITEMS
            ? h('p', { class: 'small' }, `A wishlist holds at most ${MAX_ITEMS} wishes.`)
            : this.btn('Add a wish', 'add', () => {
                this.draft = blank();
                this.paint();
                this.page.querySelector<HTMLElement>('[data-k="f-title"]')?.focus();
              }, 'gbtn ghost wl-add'),
    );
  }

  private item(it: HostItem, v: WishHostView): HTMLElement {
    const acts: Kid[] = [];
    if (!v.closed) {
      if (this.confirm === `rm:${it.id}`) {
        acts.push(
          this.btn(this.busy ? 'Removing...' : `Remove ${it.title}`, `rmy-${it.id}`, () => void this.act('rm', 'remove_item', { item: it.id }, `${it.title} is off the list.`), 'wl-btn bad'),
          this.btn('Keep it', `rmn-${it.id}`, () => ((this.confirm = ''), this.paint()), 'wl-btn ghost'),
        );
      } else {
        acts.push(
          this.btn('Edit', `edit-${it.id}`, () => {
            this.draft = { id: it.id, title: it.title, price: it.price, url: it.link?.href ?? it.link?.label ?? '', note: it.note, err: '' };
            this.confirm = '';
            this.paint();
            this.page.querySelector<HTMLElement>('[data-k="f-title"]')?.focus();
          }, 'wl-btn ghost', { 'aria-label': `Edit ${it.title}` }),
          this.btn('Remove', `rm-${it.id}`, () => {
            this.confirm = `rm:${it.id}`;
            this.paint();
            this.page.querySelector<HTMLElement>(`[data-k="rmn-${CSS.escape(it.id)}"]`)?.focus();
          }, 'wl-btn ghost', { 'aria-label': `Remove ${it.title}` }),
        );
        if (v.show_claimed && it.claimed)
          acts.push(this.btn('Free it up', `reset-${it.id}`, () => void this.act('reset', 'reset_claims', { item: it.id }, `${it.title} is free again.`), 'wl-btn ghost', { 'aria-label': `Free up ${it.title} for others to claim` }));
      }
    }
    return h(
      'li',
      { class: 'wl-item', 'data-item': it.id },
      h('div', { class: 'wl-tile', 'aria-hidden': 'true' }, gift('pi wl-gift')),
      h(
        'div',
        { class: 'wl-text' },
        h('h3', { class: 'wl-title' }, it.title),
        it.price ? h('p', { class: 'wl-price' }, it.price) : null,
        it.note ? h('p', { class: 'wl-sub2' }, it.note) : null,
        linkEl(it.link, it.title),
        v.show_claimed ? h('p', { class: `wl-flag${it.claimed ? ' on' : ''}` }, it.claimed ? 'Taken' : 'Not taken yet') : null,
        this.confirm === `rm:${it.id}` ? h('p', { class: 'small' }, 'If a friend claimed it, they will see it was taken off the list.') : null,
      ),
      acts.length ? h('div', { class: 'wl-acts' }, acts) : null,
    );
  }

  private form(d: Draft): HTMLElement {
    const field = (k: keyof typeof MAX, label: string, hint: string | null, type = 'text') => {
      const id = `wl-f-${k}`;
      const el = h(k === 'note' ? 'textarea' : 'input', { id, class: 'input', 'data-k': `f-${k}`, type: k === 'note' ? null : type, maxlength: String(MAX[k]), autocomplete: 'off', 'aria-describedby': hint ? `${id}-h` : null, rows: k === 'note' ? '2' : null }) as HTMLInputElement;
      const key = k === 'price' ? 'price' : k;
      el.value = d[key];
      el.addEventListener('input', () => (d[key] = el.value));
      return h('div', { class: 'wl-field' }, h('label', { class: 'lbl', for: id }, label), el, hint ? h('p', { id: `${id}-h`, class: 'small' }, hint) : null);
    };
    const f = h(
      'form',
      { class: 'wl-form', 'aria-label': d.id ? 'Edit wish' : 'New wish', novalidate: true },
      d.id ? null : h('h3', { class: 'wl-fh' }, 'Add a wish'),
      field('title', 'What is it?', null),
      field('price', 'About how much (optional)', 'For example "About €60"'),
      field('url', 'Link (optional)', 'An https link to the shop page', 'url'),
      field('note', 'Note (optional)', 'Size, colour, any brand'),
      d.err ? h('p', { class: 'wl-err', role: 'alert', tabindex: '-1', 'data-err': '' }, d.err) : null,
      h('div', { class: 'wl-row' }, h('button', { type: 'submit', class: 'gbtn', 'data-k': 'f-save', disabled: !!this.busy }, this.busy ? 'Saving...' : d.id ? 'Save' : 'Add it'), this.btn('Cancel', 'f-cancel', () => {
        const id = d.id;
        this.draft = null;
        this.paint();
        this.page.querySelector<HTMLElement>(`[data-k="${id ? `edit-${CSS.escape(id)}` : 'add'}"]`)?.focus();
      }, 'gbtn ghost')),
    );
    f.addEventListener('submit', (e) => {
      e.preventDefault();
      this.save();
    });
    return f;
  }

  private end(): HTMLElement {
    if (this.confirm !== 'end')
      return h('div', { class: 'wl-end' }, this.btn('Close this wishlist', 'end', () => {
        this.confirm = 'end';
        this.paint();
        this.page.querySelector<HTMLElement>('[data-k="end-no"]')?.focus();
      }, 'wl-btn ghost'));
    return h(
      'section',
      { class: 'wl-card', 'aria-labelledby': 'wl-endq' },
      h('h2', { id: 'wl-endq' }, 'Close this wishlist?'),
      h('p', { class: 'soft' }, "Nobody can claim after this, and you can't undo it."),
      h('div', { class: 'wl-row' }, this.btn(this.busy === 'end' ? 'Closing...' : 'Close it', 'end-yes', () => void this.act('end', 'end', {}, 'Your wishlist is closed.'), 'gbtn wl-bad'), this.btn('Keep it open', 'end-no', () => ((this.confirm = ''), this.paint()), 'gbtn ghost')),
    );
  }
}
