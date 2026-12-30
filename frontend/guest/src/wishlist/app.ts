// F4: the wishlist guest page (kwant Life spec §8, Mira's design/08-guest-*, Lin's S11 kit). A friend opens the link,
// sees the wishes, and claims one in secret: other guests see "Someone's got this", the owner never sees who (and, by
// default, not even what's taken). The page joins with no name as it opens (the kit is nameless_join), so the owner's
// "opened by" count never moves when someone claims. A claim carries this phone's token (claims.ts); only that token
// can undo it. Plain DOM, text only, no inline style (pocket CSP).
import { Api, backoff, Env, Fail, Live } from '../api';
import type { Tg } from '../tg/launch';
import { h, Kid, leaveToIme } from '../dom';
import { day } from '../app';
import { madeStrip } from '../madewith';
import { Claims, Store } from './claims';
import { gift, wIcon, wishBot } from './look';
import { GuestItem, Link, wishFrom, WishGuestView } from './view';

export type WishEnv = Env & {
  store?: Store | null;
  random: (b: Uint8Array<ArrayBuffer>) => Uint8Array;
  tg?: Tg;
};

/** The kit's limit on a claim's note (wishlist.rs GUEST_NOTE_MAX). */
export const NOTE_MAX = 120;

type Screen = 'loading' | 'live' | 'gone' | 'slow' | 'cant';

export function linkEl(l: Link, title: string, cls = 'wl-link'): HTMLElement | null {
  if (!l) return null;
  if (!l.href) return h('span', { class: `${cls} plain` }, l.label);
  return h('a', { class: cls, href: l.href, target: '_blank', rel: 'noopener noreferrer nofollow', 'aria-label': `${title} on ${l.label} (opens a new tab)` }, `See it on ${l.label}`);
}

export class WishlistApp {
  readonly api: Api<WishGuestView>;
  readonly claims: Claims;
  private live: Live<WishGuestView>;
  view: WishGuestView | null = null;
  private screen: Screen = 'loading';
  private away = false;
  private busy = '';
  /** The item whose claim sheet is open. */
  private sheet: string | null = null;
  private note = '';
  private err: { id: string | null; text: string } | null = null;
  private page: HTMLElement;
  private said: HTMLElement;
  private rejoined = false;

  constructor(root: HTMLElement, private env: WishEnv, readonly code: string) {
    this.api = new Api<WishGuestView>(env, code, wishFrom);
    this.claims = new Claims(code, env.store, env.random);
    this.live = new Live<WishGuestView>(env, this.api, {
      view: (v) => this.show(v),
      away: () => ((this.away = true), this.paint()),
      back: () => ((this.away = false), this.paint()),
      gone: (status, error) => void this.gone(status, error),
    });
    this.page = h('div', { class: 'g wsh' });
    this.said = h('p', { class: 'vh', role: 'status', 'aria-live': 'polite' });
    document.body.classList.add('kw-wish');
    root.replaceChildren(this.page, this.said);
  }

  /** Join with no name (the same seat again if this phone already has one), then go live. */
  async start(_boot?: unknown): Promise<void> {
    this.paint();
    let tries = 0;
    for (;;) {
      const r = await this.api.call('join', {});
      if (r.ok) {
        this.away = false;
        if (r.view) this.show(r.view);
        else {
          const s = await this.api.state();
          if (s.ok && s.view) this.show(s.view);
        }
        this.live.start();
        return;
      }
      if (r.status !== 0 && r.status < 500) return void this.gone(r.status, r.error, r.message);
      this.away = true;
      this.paint();
      await new Promise<void>((res) => this.env.setTimeout(res, backoff(tries++) * 1000));
    }
  }

  wake(): void {
    if (this.screen === 'live') this.live.now();
  }

  /** The server's own words for a refusal ("It's full."), shown as text on the "can't open" screen. */
  private why = '';

  private async gone(status: number, error?: string, message?: string): Promise<void> {
    this.live.stop();
    // The seat cookie went (cleared, or a new browser profile): take a nameless seat again, once.
    if ((status === 401 || error === 'signed_out') && !this.rejoined) {
      this.rejoined = true;
      return this.start();
    }
    if (status === 429 || error === 'slow_down') this.screen = 'slow';
    else if ((status === 410 || error === 'ended') && this.view) this.view = { ...this.view, closed: true };
    else if (status === 404 || status === 410 || error === 'ended' || error === 'not_found') this.screen = 'gone';
    // Any other refusal (409 full, 409 not_open_yet, 403...) is not the list ending: say what the server said.
    else ((this.screen = 'cant'), (this.why = message || ''));
    this.paint();
  }

  private show(v: WishGuestView): void {
    // An item this phone claimed that is free again (the owner reset it, or it went) is no longer this phone's.
    for (const it of v.items) if (!it.claimed) this.claims.drop(it.id);
    const ids = new Set(v.items.map((i) => i.id));
    if (this.sheet && (!ids.has(this.sheet) || v.items.find((i) => i.id === this.sheet)?.claimed || v.closed)) this.sheet = null;
    this.view = v;
    this.screen = 'live';
    this.paint();
  }

  private say(t: string): void {
    this.said.textContent = t;
  }

  // ---------- actions ----------

  private open(id: string): void {
    this.sheet = id;
    this.note = '';
    this.err = null;
    this.paint();
    this.page.querySelector<HTMLElement>('[data-k="note"]')?.focus();
  }

  private close(focus?: string): void {
    const id = this.sheet;
    this.sheet = null;
    this.paint();
    this.page.querySelector<HTMLElement>(`[data-k="${CSS.escape(focus ?? `claim-${id}`)}"]`)?.focus();
  }

  private async claim(it: GuestItem): Promise<void> {
    if (this.busy) return;
    this.busy = `claim-${it.id}`;
    this.err = null;
    this.paint();
    const note = this.note.trim().slice(0, NOTE_MAX);
    const r = await this.api.act('claim', note ? { item: it.id, token: this.claims.token, note } : { item: it.id, token: this.claims.token });
    this.busy = '';
    if (r.ok) {
      this.claims.add(it.id);
      this.sheet = null;
      if (r.view) this.show(r.view);
      else this.paint();
      this.say(`You're getting this: ${it.title}. Nobody sees it's you.`);
      this.page.querySelector<HTMLElement>(`[data-k="undo-${CSS.escape(it.id)}"]`)?.focus();
      return;
    }
    this.refused(r, it.id);
  }

  /** Only this phone's own claim has an Undo; the box checks the token too (403 not_yours). */
  private async unclaim(it: GuestItem): Promise<void> {
    if (this.busy || !this.claims.mine(it.id)) return;
    this.busy = `undo-${it.id}`;
    this.err = null;
    this.paint();
    const r = await this.api.act('unclaim', { item: it.id, token: this.claims.token });
    this.busy = '';
    if (r.ok) {
      this.claims.drop(it.id);
      if (r.view) this.show(r.view);
      else this.paint();
      this.say(`${it.title} is free again.`);
      this.page.querySelector<HTMLElement>(`[data-k="claim-${CSS.escape(it.id)}"]`)?.focus();
      return;
    }
    if (r.error === 'not_yours') this.claims.drop(it.id);
    this.refused(r, it.id);
    // "Nobody has claimed this." (the owner reset it): the next state shows it free and drops it from this phone.
    if (r.status > 0 && r.status < 500) this.live.now();
  }

  private refused(r: Fail, id: string): void {
    if (r.status === 401) return void this.gone(401, r.error);
    if (r.status === 404 && r.error !== 'no_item') return void this.gone(404, r.error);
    if (r.status === 410 || r.error === 'ended') return void this.gone(410, 'ended');
    const text =
      r.status === 0 || r.status >= 500
        ? "Can't reach kwant right now. Nothing changed; try again."
        : r.status === 429
          ? 'Slow down a little, then try again.'
          : r.error === 'taken'
            ? 'Someone just claimed this one. Pick another?'
            : r.message ?? 'That did not work. Try again.';
    this.err = { id, text };
    if (r.error === 'taken' || r.error === 'no_item') {
      this.sheet = null;
      this.live.now();
    }
    this.paint();
    this.page.querySelector<HTMLElement>('[data-err]')?.focus();
  }

  // ---------- drawing ----------

  paint(): void {
    const k = (document.activeElement as HTMLElement | null)?.getAttribute('data-k');
    const v = this.view;
    if (v?.title) document.title = v.title;
    this.page.replaceChildren(...this.body(), madeStrip(this.api.madeWith));
    if (k && !this.sheet) this.page.querySelector<HTMLElement>(`[data-k="${CSS.escape(k)}"]`)?.focus({ preventScroll: true });
    else if (k && this.sheet) this.page.querySelector<HTMLElement>(`.wl-sheet [data-k="${CSS.escape(k)}"]`)?.focus({ preventScroll: true });
  }

  private mid(mood: 'thinking' | 'finished' | undefined, title: string, line: string): HTMLElement[] {
    return [h('main', { class: 'body mid wl-mid' }, wishBot(64, mood), h('h1', null, title), h('p', { class: 'lead' }, line))];
  }

  private btn(label: string, k: string, on: () => void, cls: string, extra: Record<string, string | boolean | null> = {}): HTMLElement {
    const b = h('button', { type: 'button', class: cls, 'data-k': k, disabled: !!this.busy, ...extra }, label);
    b.addEventListener('click', on);
    return b;
  }

  private body(): HTMLElement[] {
    if (this.screen === 'gone') return this.mid('finished', 'This wishlist is gone', 'It ended and was deleted, as promised. Thanks for looking.');
    if (this.screen === 'cant') return this.mid('thinking', "Can't open this wishlist right now", `${this.why ? `${this.why} ` : ''}Try the link again later.`);
    if (this.screen === 'slow') return this.mid('thinking', 'Too many tries', 'Wait a minute, then open the link again.');
    const v = this.view;
    if (!v) return [h('main', { class: 'body mid wl-mid', 'aria-busy': this.away ? null : 'true' }, wishBot(64, 'thinking'), h('p', { class: 'lead' }, this.away ? "Can't reach kwant right now. Trying again..." : 'Opening the wishlist...'))];
    const who = v.owner || 'The owner';
    const left = v.claims_left;
    const full = left === 0;
    const gone = v.removed.filter((r) => this.claims.mine(r.id));
    const kids: HTMLElement[] = [
      h(
        'header',
        { class: 'wl-head', inert: !!this.sheet },
        h('p', { class: 'wl-from' }, wIcon('lock', 'pi wl-lock'), v.owner ? `Private link from ${v.owner}` : 'Private link'),
        wishBot(64, v.closed ? 'finished' : undefined),
        h('h1', null, v.title || `${who}'s wishlist`),
        h('p', { class: 'lead wl-sub' }, v.closed ? 'This wishlist has closed. Claims stay as they are.' : 'Claim one and it\'s hidden for everyone else.'),
        v.closes_at && !v.closed ? h('p', { class: 'small wl-until' }, `Open until ${day(v.closes_at)}`) : null,
      ),
      h('main', { class: 'body wl-body', inert: !!this.sheet }, [
        this.away ? h('p', { class: 'wl-note', role: 'status' }, "Can't reach kwant right now. The list catches up when it's back.") : null,
        h('section', { class: 'wl-secret', 'aria-label': 'How claiming works' }, wIcon('info', 'pi wl-eye'), h('p', null, `It's a secret claim. ${who} never sees who picked what. No account, no sign-up.`)),
        this.err && !this.err.id ? h('p', { class: 'wl-err', role: 'alert', tabindex: '-1', 'data-err': '' }, this.err.text) : null,
        gone.length ? h('ul', { class: 'wl-gone' }, gone.map((r) => h('li', null, `${r.title} was taken off the list${r.by ? ` by ${r.by}` : ''}. Your claim on it is gone.`))) : null,
        full && !v.closed ? h('p', { class: 'wl-note' }, 'You have claimed as many as one phone can. Undo one to pick another.') : null,
        v.items.length
          ? h('ul', { class: 'wl-items', 'aria-label': 'Wishes' }, v.items.map((it) => this.item(it, v, full)))
          : h('div', { class: 'wl-empty' }, gift('pi big'), h('p', null, 'Nothing on the list yet. Check back soon.')),
      ]),
    ];
    const open = this.sheet ? v.items.find((i) => i.id === this.sheet) : undefined;
    if (open) kids.push(this.claimSheet(open, v));
    return kids;
  }

  private item(it: GuestItem, v: WishGuestView, full: boolean): HTMLElement {
    const mine = it.claimed && this.claims.mine(it.id);
    const taken = it.claimed && !mine;
    const tid = `wl-t-${it.id}`;
    let act: Kid;
    if (mine)
      act = h(
        'div',
        { class: 'wl-act' },
        h('p', { class: 'wl-mine' }, wIcon('check', 'pi'), "You're getting this"),
        v.closed ? null : this.btn('Undo', `undo-${it.id}`, () => void this.unclaim(it), 'wl-btn ghost', { 'aria-label': `Undo your claim on ${it.title}` }),
      );
    else if (taken) act = h('p', { class: 'wl-taken' }, gift('pi'), "Someone's got this");
    else if (v.closed) act = null;
    else
      act = this.btn(this.busy === `claim-${it.id}` ? 'Claiming...' : "I'll get this", `claim-${it.id}`, () => this.open(it.id), 'wl-btn', {
        'aria-describedby': tid,
        disabled: full || !!this.busy,
        'aria-haspopup': 'dialog',
      });
    const err = this.err?.id === it.id ? h('p', { class: 'wl-err', role: 'alert', tabindex: '-1', 'data-err': '' }, this.err.text) : null;
    return h(
      'li',
      { class: `wl-item${mine ? ' mine' : ''}${taken ? ' taken' : ''}`, 'data-item': it.id },
      h('div', { class: 'wl-tile', 'aria-hidden': 'true' }, gift('pi wl-gift')),
      h(
        'div',
        { class: 'wl-text' },
        h('h2', { id: tid, class: 'wl-title' }, it.title),
        it.price ? h('p', { class: 'wl-price' }, it.price) : null,
        it.note ? h('p', { class: 'wl-sub2' }, it.note) : null,
        linkEl(it.link, it.title),
        it.guest_note ? h('p', { class: 'wl-gnote' }, `A guest's note: ${it.guest_note}`) : null,
      ),
      act,
      err,
    );
  }

  private claimSheet(it: GuestItem, v: WishGuestView): HTMLElement {
    const who = v.owner || 'The owner';
    const input = h('input', { id: 'wl-note', class: 'input', 'data-k': 'note', type: 'text', maxlength: String(NOTE_MAX), autocomplete: 'off', 'aria-describedby': 'wl-note-h', placeholder: "e.g. we're 3 chipping in" }) as HTMLInputElement;
    input.value = this.note;
    input.addEventListener('input', () => (this.note = input.value));
    input.addEventListener('keydown', (e) => {
      if (leaveToIme(e)) return;
      if (e.key === 'Enter') void this.claim(it);
    });
    const sheet = h(
      'div',
      { class: 'wl-sheet', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'wl-sh-k wl-sh-t', 'aria-describedby': 'wl-sh-d' },
      h('div', { class: 'wl-grab', 'aria-hidden': 'true' }),
      h('p', { id: 'wl-sh-k', class: 'wl-kick' }, "You're getting"),
      h('h2', { id: 'wl-sh-t' }, it.title),
      h('p', { id: 'wl-sh-d', class: 'soft' }, `Others will see "Someone's got this". ${who} won't see it's you.`),
      h('label', { class: 'lbl', for: 'wl-note' }, 'Note for other guests (optional)'),
      input,
      h('p', { id: 'wl-note-h', class: 'small' }, `Only other guests see it, never ${who}.`),
      this.err?.id === it.id ? h('p', { class: 'wl-err', role: 'alert', tabindex: '-1', 'data-err': '' }, this.err.text) : null,
      this.btn(this.busy ? 'Claiming...' : 'Claim it', 'claim-yes', () => void this.claim(it), 'gbtn wl-yes'),
      this.btn('Cancel', 'claim-no', () => this.close(), 'gbtn ghost wl-no'),
    );
    // Escape closes; Tab stays inside the sheet while it is open.
    sheet.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        this.close();
      } else if (e.key === 'Tab') {
        const f = [...sheet.querySelectorAll<HTMLElement>('input, button:not([disabled])')];
        const first = f[0];
        const last = f[f.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last?.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first?.focus();
        }
      }
    });
    const scrim = h('div', { class: 'wl-scrim', 'aria-hidden': 'true' });
    scrim.addEventListener('click', () => this.close());
    return h('div', { class: 'wl-layer' }, scrim, sheet);
  }
}
