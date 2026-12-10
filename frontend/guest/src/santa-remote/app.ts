// santa-public v2: the Secret Santa organizer page (Lin's `organizer_url` on the desk's "ready" card). Opens for the
// existing host remote link /p/<code>#remote=<token> (pa4b, host/signin {token}) on a santa pocket, and for a lasting
// /p/<code>#host=<host_key> (host/signin {key}) if Lin's santa_create mints that. Signs in once (the box sets the
// host cookie), then reads host/state and
// ws?view=host and writes with host/action, host/remove and host/reset-pin. Names and counts only: the box never sends a
// match or a wish list here, and every number shown is the box's. Plain DOM, text only, no inline style (pocket CSP).
import { Api, Env, Live, backoff } from '../api';
import type { Tg } from '../tg/launch';
import { creature, h, Kid } from '../dom';
import { day } from '../app';
import { madeStrip } from '../madewith';
import { santa } from '../santa/look';
import { SantaHostView, santaHostFrom } from './view';

type Screen = 'loading' | 'live' | 'badkey' | 'slow' | 'gone';
const NS = 'http://www.w3.org/2000/svg';
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export class SantaHost {
  private api: Api<SantaHostView>;
  private live: Live<SantaHostView>;
  private v: SantaHostView | undefined;
  private screen: Screen = 'loading';
  private away = false;
  private busy = '';
  private err = '';
  private confirm = '';
  private codes = new Map<string, { code: string; until?: string }>();
  private pa = '';
  private pb = '';
  private page: HTMLElement;
  private said: HTMLElement;
  private qrD: { size: number; d: string } | null = null;

  constructor(root: HTMLElement, private env: Env & { tg?: Tg }, readonly code: string, private key?: string, private as: 'key' | 'token' = 'key') {
    this.api = new Api<SantaHostView>(env, code, santaHostFrom);
    this.api.statePath = 'host/state';
    this.api.wsPath = 'ws?view=host';
    this.live = new Live<SantaHostView>(env, this.api, {
      view: (v) => this.show(v),
      away: () => {
        this.away = true;
        this.paint();
      },
      back: () => {
        this.away = false;
        this.paint();
      },
      gone: (status, error) => this.gone(status, error),
    });
    this.page = h('div', { class: 'g sh' });
    this.said = h('p', { class: 'vh', role: 'status', 'aria-live': 'polite' });
    root.replaceChildren(this.page, this.said);
    void import('../screen/qr').then(({ qrPath }) => {
      this.qrD = qrPath(this.joinUrl());
      this.paint();
    }, () => undefined);
  }

  private joinUrl(): string {
    return `${this.env.location.protocol}//${this.env.location.host}/p/${encodeURIComponent(this.code)}`;
  }

  /** Signs in with the link's key once (retrying while the box is away), then goes live on the cookie. */
  async start(_boot?: unknown): Promise<void> {
    // santa-public v2: `made_with` is only on `info` (Lin, server-impl.md §4): read it once, then draw the strip.
    void this.api.info().then(() => this.paint());
    this.paint();
    let tries = 0;
    for (;;) {
      const r = this.key ? await this.api.call('host/signin', { [this.as]: this.key }) : await this.api.state();
      if (r.ok) {
        this.key = undefined;
        this.away = false;
        this.screen = 'live';
        if (r.view) this.v = r.view;
        else {
          const s = await this.api.state();
          if (s.ok && s.view) this.v = s.view;
        }
        this.paint();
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
    if ((status === 410 || error === 'ended') && this.v) this.v = { ...this.v, ended: true };
    else this.screen = error === 'slow_down' || status === 429 ? 'slow' : status === 404 || status === 410 ? 'gone' : 'badkey';
    this.paint();
  }

  private show(v: SantaHostView): void {
    this.v = v;
    this.screen = 'live';
    this.paint();
  }

  private say(t: string): void {
    this.said.textContent = t;
  }

  /** One write: the box answers with the new host state (or a refusal in its own words). */
  private async act(tag: string, path: string, body: unknown, done?: string): Promise<void> {
    if (this.busy) return;
    this.busy = tag;
    this.err = '';
    this.paint();
    const r = await this.api.call(path, body);
    this.busy = '';
    if (r.ok) {
      this.confirm = '';
      if (r.view) this.v = r.view;
      if (done) this.say(done);
    } else if (r.status === 401 || r.status === 404 || r.status === 410) return this.gone(r.status, r.error);
    else this.err = r.status === 0 || r.status >= 500 ? "Can't reach kwant right now. Nothing changed; try again." : r.status === 429 ? 'Slow down a little, then try again.' : r.message ?? 'That did not work. Try again.';
    this.paint();
    if (this.err) this.page.querySelector<HTMLElement>('[data-err]')?.focus();
  }

  private async resetPin(id: string, name: string): Promise<void> {
    if (this.busy) return;
    this.busy = `reset:${id}`;
    this.paint();
    let out: { code?: unknown; expires_at?: unknown; message?: unknown } = {};
    let ok = false;
    try {
      const res = await this.env.fetch(`${this.api.base}/host/reset-pin`, { method: 'POST', credentials: 'same-origin', cache: 'no-store', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ player_id: id }) });
      ok = res.ok;
      out = await res.json().catch(() => ({}));
    } catch {
      out = {};
    }
    this.busy = '';
    if (ok && typeof out.code === 'string') {
      this.codes.set(id, { code: out.code, until: typeof out.expires_at === 'string' ? out.expires_at : undefined });
      this.err = '';
      this.say(`Reset code for ${name} is ready.`);
    } else this.err = typeof out.message === 'string' ? out.message : 'No reset code this time. Try again.';
    this.paint();
  }

  // ---------- drawing ----------

  paint(): void {
    const k = (document.activeElement as HTMLElement | null)?.getAttribute('data-k');
    if (this.v?.title) document.title = `Organizer · ${this.v.title}`;
    this.page.replaceChildren(...this.body(), madeStrip(this.api.madeWith));
    if (k) this.page.querySelector<HTMLElement>(`[data-k="${CSS.escape(k)}"]`)?.focus({ preventScroll: true });
  }

  private btn(label: string, k: string, on: () => void, cls = 'gbtn', extra: Record<string, string | boolean | null> = {}): HTMLElement {
    const b = h('button', { type: 'button', class: cls, 'data-k': k, disabled: !!this.busy, ...extra }, label);
    b.addEventListener('click', on);
    return b;
  }

  private mid(mood: 'thinking' | 'finished' | undefined, title: string, line: string): HTMLElement[] {
    return [h('main', { class: 'sh-mid' }, santa(64, mood), h('h1', null, title), h('p', null, line))];
  }

  private body(): HTMLElement[] {
    if (this.screen === 'badkey') return this.mid('thinking', "This organizer link doesn't work", 'Check you copied all of it, or open it again from the chat with Santa. Friends join from the other link, the one without #host.');
    if (this.screen === 'slow') return this.mid('thinking', 'Too many tries', 'Wait a minute, then open the organizer link again.');
    if (this.screen === 'gone') return this.mid('finished', 'This Secret Santa has ended', 'It was deleted, as promised. Thanks for running it.');
    const v = this.v;
    if (!v) return [h('main', { class: 'sh-mid', 'aria-busy': this.away ? null : 'true' }, santa(64, 'thinking'), h('p', null, this.away ? "Can't reach kwant right now. Trying again..." : 'Opening your Secret Santa...'))];
    // Live box: say when the reveal is off, so a host knows before the draw (the box has no action to turn it on).
    const facts = [v.gift_on ? `Gifts on ${day(v.gift_on)}` : null, v.budget ? `Budget ${v.budget}` : null, v.reveal === 'never' ? 'No reveal' : null].filter(Boolean).join(' · ');
    const collecting = v.phase === 'collecting' && !v.ended;
    return [
      h(
        'header',
        { class: 'sh-head' },
        santa(48, v.phase === 'revealed' || v.ended ? 'finished' : undefined),
        h('div', null, h('p', { class: 'sh-k' }, 'Organizer page'), h('h1', null, v.title || 'Secret Santa'), facts ? h('p', { class: 'sh-hint' }, facts) : null),
      ),
      h(
        'main',
        { class: 'sh-main' },
        this.away ? h('p', { class: 'sh-note', role: 'status' }, "Can't reach kwant right now. Your page catches up when it's back.") : null,
        this.err ? h('p', { class: 'sh-err', role: 'alert', tabindex: '-1', 'data-err': '' }, this.err) : null,
        v.ended ? h('section', { class: 'sh-card' }, h('h2', null, 'This Secret Santa has ended'), h('p', { class: 'sh-hint' }, 'Nothing more to do here.')) : null,
        collecting ? this.invite(v) : null,
        this.people(v, collecting),
        collecting ? this.pairs(v) : null,
        collecting ? this.draw(v) : v.ended ? null : this.after(v),
        v.ended ? null : this.end(),
      ),
    ];
  }

  private invite(v: SantaHostView): HTMLElement {
    const url = this.joinUrl();
    let qr: Kid = null;
    if (this.qrD) {
      const s = document.createElementNS(NS, 'svg');
      s.setAttribute('viewBox', `0 0 ${this.qrD.size} ${this.qrD.size}`);
      s.setAttribute('aria-hidden', 'true');
      s.setAttribute('shape-rendering', 'crispEdges');
      const p = document.createElementNS(NS, 'path');
      p.setAttribute('d', this.qrD.d);
      s.append(p);
      qr = s;
    }
    const nav = navigator as Navigator & { share?: (d: ShareData) => Promise<void> };
    // pocket-telegram: inside Telegram, Send in Telegram leads (the Santa card pattern) and the system share sheet steps aside.
    const tgSend = this.env.tg ? this.env.tg.send(v.title ? `Join our Secret Santa: ${v.title}` : 'Join our Secret Santa') : null;
    const share = !this.env.tg && typeof nav.share === 'function' ? this.btn('Share invite', 'share', () => void nav.share!({ title: v.title, text: `Join "${v.title}", our Secret Santa`, url }).catch(() => undefined)) : null;
    const copy = this.btn('Copy invite link', 'copy', () => {
      const done = () => this.say('Invite link copied.');
      if (nav.clipboard) nav.clipboard.writeText(url).then(done, () => this.say(`Copy this link: ${url}`));
      else this.say(`Copy this link: ${url}`);
    }, share || tgSend ? 'gbtn ghost' : 'gbtn');
    return h(
      'section',
      { class: 'sh-card sh-invite', 'aria-labelledby': 'sh-inv' },
      h('h2', { id: 'sh-inv' }, 'Invite your friends'),
      h('div', { class: 'sh-join' }, h('div', { class: 'sh-qr', role: 'img', 'aria-label': `QR code to join ${v.title || 'the Secret Santa'}` }, qr), h('div', { class: 'sh-jt' }, h('p', null, 'They scan this or open the link, then pick a name, a creature and a PIN.'), h('a', { class: 'sh-url', href: url, target: '_blank', rel: 'noopener noreferrer' }, url.replace(/^https?:\/\//, '')))),
      tgSend,
      h('div', { class: 'sh-row' }, share, copy),
    );
  }

  private people(v: SantaHostView, collecting: boolean): HTMLElement {
    const head = v.expected ? `${v.counts.joined} of ${v.expected} joined` : plural(v.counts.joined, 'person joined', 'people joined');
    return h(
      'section',
      { class: 'sh-card', 'aria-labelledby': 'sh-ppl' },
      h('h2', { id: 'sh-ppl' }, head),
      v.people.length
        ? h('ul', { class: 'sh-people' }, v.people.map((p) => this.person(p, collecting, v.phase)))
        : h('div', { class: 'sh-empty' }, santa(48, 'thinking'), h('p', null, 'No one yet. Share the link and names show up here.')),
      v.waiting_for.length ? h('p', { class: 'sh-hint' }, `Not in yet: ${v.waiting_for.join(', ')}`) : null,
      h('p', { class: 'sh-hint' }, collecting ? 'Forgot a PIN? Make a reset code and tell it to them yourself.' : 'You see names and ticks, never who has whom.'),
    );
  }

  private person(p: SantaHostView['people'][number], collecting: boolean, phase: string): HTMLElement {
    const reset = this.codes.get(p.id);
    const acts: HTMLElement[] = [];
    if (this.confirm === `rm:${p.id}`) {
      acts.push(this.btn(`Remove ${p.name}`, `rmy-${p.id}`, () => void this.act(`rm:${p.id}`, 'host/remove', { player_id: p.id }, `${p.name} is removed.`), 'gbtn bad sm'));
      acts.push(this.btn('Keep', `rmn-${p.id}`, () => ((this.confirm = ''), this.paint()), 'gbtn ghost sm'));
    } else {
      acts.push(this.btn('Reset PIN', `rp-${p.id}`, () => void this.resetPin(p.id, p.name), 'gbtn ghost sm', { 'aria-label': `Reset PIN for ${p.name}` }));
      if (collecting)
        acts.push(
          this.btn('Remove', `rm-${p.id}`, () => {
            this.confirm = `rm:${p.id}`;
            this.paint();
            this.page.querySelector<HTMLElement>(`[data-k="rmy-${CSS.escape(p.id)}"]`)?.focus();
          }, 'gbtn ghost sm', { 'aria-label': `Remove ${p.name}` }),
        );
    }
    const ticks = phase === 'collecting' ? [] : [p.looked ? 'Opened their match' : 'Not opened yet', p.gift_ready ? 'Gift ready' : null];
    return h(
      'li',
      { class: 'sh-p', 'data-person': p.id },
      creature(p.avatar, 'sh-av'),
      h('div', { class: 'sh-pn' }, h('b', null, p.name), h('span', { class: 'sh-ticks' }, ticks.filter(Boolean).join(' · ')), p.locked ? h('span', { class: 'sh-lock' }, 'Locked out: too many PIN tries') : null),
      h('div', { class: 'sh-acts' }, acts),
      reset ? h('p', { class: 'sh-code', role: 'status' }, `Reset code for ${p.name}: `, h('b', { 'data-code': '' }, reset.code), reset.until ? ` (works until ${day(reset.until)})` : null, '. Tell it to them; they pick a new PIN with it.') : null,
    );
  }

  private pairs(v: SantaHostView): HTMLElement {
    const names = v.people.map((p) => p.name);
    const sel = (id: string, which: 'pa' | 'pb', label: string) => {
      const s = h('select', { id, class: 'sh-in', 'data-k': id }, h('option', { value: '' }, 'Pick someone'), names.map((n) => h('option', { value: n }, n))) as HTMLSelectElement;
      s.value = names.includes(this[which]) ? this[which] : '';
      s.addEventListener('change', () => (this[which] = s.value));
      return [h('label', { class: 'vh', for: id }, label), s];
    };
    return h(
      'section',
      { class: 'sh-card', 'aria-labelledby': 'sh-pairs' },
      h('h2', { id: 'sh-pairs' }, 'Couples apart'),
      h('p', { class: 'sh-hint' }, 'People in a pair never draw each other. Handy for couples and housemates.'),
      v.keep_apart.length
        ? h(
            'ul',
            { class: 'sh-list' },
            v.keep_apart.map(([a, b]) => h('li', null, h('span', null, `${a} and ${b}`), this.btn('Remove', `pr-${a}-${b}`, () => void this.act('pair', 'host/action', { name: 'remove_pair', body: { a, b } }, `${a} and ${b} can draw each other again.`), 'gbtn ghost sm', { 'aria-label': `Stop keeping ${a} and ${b} apart` }))),
          )
        : null,
      names.length >= 2
        ? h(
            'div',
            { class: 'sh-pairadd' },
            sel('sh-pa', 'pa', 'First person'),
            sel('sh-pb', 'pb', 'Second person'),
            this.btn('Keep apart', 'pair-add', () => {
              const [a, b] = [this.pa, this.pb];
              if (!a || !b || a === b) {
                this.err = 'Pick two different people.';
                return this.paint();
              }
              this.pa = this.pb = '';
              void this.act('pair', 'host/action', { name: 'add_pair', body: { a, b } }, `${a} and ${b} won't draw each other.`);
            }, 'gbtn ghost'),
          )
        : h('p', { class: 'sh-hint' }, 'Pairs can be set once two people have joined.'),
    );
  }

  private draw(v: SantaHostView): HTMLElement {
    const d = v.draw;
    const kids: Kid[] = [h('h2', { id: 'sh-draw' }, 'Draw names')];
    if (this.confirm === 'draw') {
      kids.push(
        h('p', null, `Draw names for ${plural(v.counts.joined, 'person', 'people')}? Nobody can join after the draw.`),
        h('div', { class: 'sh-row' }, this.btn(this.busy === 'draw' ? 'Drawing...' : 'Draw now', 'draw-yes', () => void this.act('draw', 'host/action', { name: 'draw_now' }, 'Names are drawn. Everyone can open their match now.')), this.btn('Not yet', 'draw-no', () => ((this.confirm = ''), this.paint()), 'gbtn ghost')),
      );
    } else {
      kids.push(
        h('p', null, 'When everyone is in, draw. Each person then sees only their own match on their own phone.'),
        d.blocked ? h('p', { id: 'sh-why', class: `sh-note${v.needs_you ? ' warn' : ''}` }, d.blocked.message) : null,
        d.overdue && !d.blocked ? h('p', { class: 'sh-note warn' }, 'The draw day has passed. Draw when you are ready.') : null,
        this.btn('Draw names', 'draw', () => {
          this.confirm = 'draw';
          this.paint();
          this.page.querySelector<HTMLElement>('[data-k="draw-yes"]')?.focus();
        }, 'gbtn', { disabled: !d.can_draw || !!this.busy, 'aria-describedby': d.blocked ? 'sh-why' : null }),
      );
    }
    return h('section', { class: 'sh-card', 'aria-labelledby': 'sh-draw' }, kids);
  }

  /** Live box: a quiet way to end it (POST host/end), behind a confirm. */
  private end(): HTMLElement {
    if (this.confirm !== 'end') return h('div', { class: 'sh-end' }, this.btn('End this Secret Santa', 'end', () => {
      this.confirm = 'end';
      this.paint();
      this.page.querySelector<HTMLElement>('[data-k="end-no"]')?.focus();
    }, 'gbtn ghost sm'));
    return h(
      'section',
      { class: 'sh-card', 'aria-labelledby': 'sh-endq' },
      h('h2', { id: 'sh-endq' }, 'End this Secret Santa?'),
      h('p', null, "Nobody can join, draw or open a match after this, and you can't undo it."),
      h('div', { class: 'sh-row' }, this.btn(this.busy === 'end' ? 'Ending...' : 'End it', 'end-yes', () => void this.act('end', 'host/end', {}, 'This Secret Santa has ended.'), 'gbtn bad'), this.btn('Keep it going', 'end-no', () => ((this.confirm = ''), this.paint()), 'gbtn ghost')),
    );
  }

  private after(v: SantaHostView): HTMLElement {
    const revealed = v.phase === 'revealed';
    const kids: Kid[] = [
      h('h2', { id: 'sh-after' }, revealed ? 'Revealed' : 'Names are drawn'),
      v.drawn_at ? h('p', { class: 'sh-hint' }, `Drawn on ${day(v.drawn_at)}.`) : null,
      h('p', { class: 'sh-meter', role: 'group', 'aria-label': `${v.counts.gifts_ready} of ${v.counts.joined} gifts ready` }, h('b', { 'data-ready': '' }, String(v.counts.gifts_ready)), ` of ${v.counts.joined} gifts ready`),
      h('p', { class: 'sh-hint' }, `${v.counts.looked} of ${v.counts.joined} opened their match`),
    ];
    if (revealed) kids.push(h('p', null, 'Everyone can see who gave to whom on their page.'));
    else if (v.reveal === 'scheduled')
      kids.push(
        h('p', null, v.reveal_at ? `Who gave to whom shows on ${day(v.reveal_at)}.` : 'Who gave to whom shows on the gift day.'),
        h('div', { class: 'sh-row' }, this.btn('Reveal now', 'reveal', () => void this.act('reveal', 'host/action', { name: 'reveal_now' }, 'Revealed. Everyone sees who gave to whom.')), this.btn('Keep it secret', 'skip', () => void this.act('skip', 'host/action', { name: 'skip_reveal' }, 'It stays secret.'), 'gbtn ghost')),
      );
    else kids.push(h('p', null, 'This Secret Santa stays secret: nobody sees who gave to whom.'));
    return h('section', { class: 'sh-card', 'aria-labelledby': 'sh-after' }, kids);
  }
}
