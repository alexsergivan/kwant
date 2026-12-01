// santa-public O1-O3: the organizer's screens, mounted in Pixel's kwant.si/santa frame (<div id="santa-app">).
//   O1 Create  kwant.si/santa             group name, your name, budget, gift day, reveal on the gift day
//   O2 Share   kwant.si/santa/#host=...    QR (drawn here, no outside request) + link + copy/share + the organizer link
//   O3 Organizer view, same page           who joined, couples apart, remove before the draw, Draw, PIN reset codes,
//                                           gifts ready N of M, reveal now / keep it secret
// Counts and names only: the organizer never sees a match or a wish list (the Worker never sends them). Every number
// shown comes from the server. Plain DOM, text only (../dom.ts h), no style attributes (CSP has no 'unsafe-inline').
import { creature, h, Kid } from '../dom';
import { qrPath } from '../screen/qr';
import { santa } from '../santa/look';
import { createGroup, dropHosting, HostApi, HostFetch, hostHash, hostLinkFrom, HostReply, HostState, readHosting, saveHosting, Store } from './host-api';

export const HOST_POLL_MS = 60_000;
const NS = 'http://www.w3.org/2000/svg';

export interface HostEnv {
  fetch: HostFetch;
  setTimeout: (f: () => void, ms: number) => number;
  clearTimeout: (id: number) => void;
  /** The page's own address: origin for the join link, hash for the organizer key. */
  location: { origin: string; pathname: string; hash: string };
  setHash: (hash: string) => void;
  store: Store | null;
  visible: () => boolean;
  /** Today on this device as YYYY-MM-DD (the date picker's lower bound only). */
  today: () => string;
  copy?: (text: string) => Promise<void>;
  share?: (d: { title: string; text: string; url: string }) => Promise<void>;
}

type Draft = { title: string; host: string; budget: string; gift: string; reveal: boolean };

/** "Dec 18" in the phone's locale, for a YYYY-MM-DD or an RFC 3339 time (a calendar day read in UTC for dates). */
export function dayOf(iso?: string): string {
  if (!iso) return '';
  const dateOnly = /^\d{4}-\d{2}-\d{2}$/.test(iso);
  const d = new Date(dateOnly ? `${iso}T12:00:00Z` : iso);
  if (Number.isNaN(d.getTime())) return '';
  return d.toLocaleDateString(undefined, dateOnly ? { month: 'short', day: 'numeric', timeZone: 'UTC' } : { month: 'short', day: 'numeric' });
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export class HostApp {
  private api: HostApi | null = null;
  private st: HostState | null = null;
  private mode: 'create' | 'host' | 'badkey' | 'ended' = 'create';
  private fresh = false;
  private busy = '';
  private err = '';
  private away = false;
  private timer = 0;
  private confirm = '';
  private resetCodes = new Map<string, { code: string; until?: string }>();
  private pairA = '';
  private pairB = '';
  private copied = '';
  private d: Draft = { title: '', host: '', budget: '', gift: '', reveal: true };
  private status = '';

  constructor(
    private root: HTMLElement,
    private env: HostEnv,
  ) {}

  /** Reads the fragment: an organizer link opens O2/O3, anything else O1. */
  async start(): Promise<void> {
    const link = hostLinkFrom(this.env.location.hash);
    if (!link) {
      this.mode = 'create';
      this.api = null;
      this.st = null;
      return this.paint();
    }
    this.api = new HostApi(this.env.fetch, link.code, link.key);
    this.mode = 'host';
    this.st = null;
    this.paint();
    await this.load(false);
  }

  /** The address bar's fragment changed (Back, a link from "Your Secret Santas"). */
  hashChanged(): void {
    const link = hostLinkFrom(this.env.location.hash);
    if (link && this.api?.code === link.code) return;
    this.fresh = false;
    this.err = '';
    this.env.clearTimeout(this.timer);
    void this.start();
  }

  /** Focus, visibility, online: one look right away while the organizer page is open. */
  wake(): void {
    if (this.mode !== 'host' || !this.api || this.busy) return;
    this.env.clearTimeout(this.timer);
    void this.load(true);
  }

  stop(): void {
    this.env.clearTimeout(this.timer);
  }

  // ---------- server ----------

  private async load(changed: boolean): Promise<void> {
    if (!this.api) return;
    const r = await this.api.state(changed && !this.away && !!this.st);
    this.take(r);
  }

  /** Every host reply carries the state (or an error): one place decides what the page shows next. */
  private take(r: HostReply<HostState>, keepErr = false): void {
    if (r.ok) {
      this.away = false;
      if (!keepErr) this.err = '';
      if (r.value) {
        this.st = r.value;
        if (this.api) saveHosting(this.env.store, { code: this.api.code, key: this.keyOf(), title: r.value.title });
      }
    } else if (r.status === 0 || r.status >= 500) this.away = true;
    else if (r.status === 401) {
      this.mode = 'badkey';
      this.env.clearTimeout(this.timer);
    } else if (r.status === 404 || r.status === 410) {
      this.mode = 'ended';
      if (this.api) dropHosting(this.env.store, this.api.code);
      this.env.clearTimeout(this.timer);
    } else this.err = r.message ?? 'That did not work. Try again.';
    this.paint();
    this.schedule();
  }

  private keyOf(): string {
    return hostLinkFrom(this.env.location.hash)?.key ?? '';
  }

  /** A timed look only while people are still joining (or kwant.si didn't answer), and only on a visible page. */
  private schedule(): void {
    this.env.clearTimeout(this.timer);
    if (this.mode !== 'host') return;
    if (!this.away && this.st?.view.facts.phase !== 'collecting') return;
    this.timer = this.env.setTimeout(() => {
      if (this.env.visible()) void this.load(true);
    }, HOST_POLL_MS);
  }

  private async act(tag: string, run: () => Promise<HostReply<HostState>>, after?: () => void): Promise<void> {
    if (this.busy) return;
    this.busy = tag;
    this.err = '';
    this.paint();
    const r = await run();
    this.busy = '';
    if (r.ok) after?.();
    this.take(r);
    if (!r.ok && (r.status === 0 || r.status >= 500)) {
      this.err = "Can't reach kwant.si right now. Nothing changed; try again.";
      this.paint();
    }
  }

  async submitCreate(): Promise<void> {
    const d = this.d;
    if (this.busy) return;
    const title = d.title.trim();
    const host = d.host.trim();
    if (!title) return this.fail('Give the group a name first.', 'o-title');
    if (!host) return this.fail('Type your name first.', 'o-host');
    if (!/^\d{4}-\d{2}-\d{2}$/.test(d.gift)) return this.fail('Pick the day you give the gifts.', 'o-gift');
    this.busy = 'create';
    this.err = '';
    this.paint();
    const r = await createGroup(this.env.fetch, { title, host_name: host, budget: d.budget.trim() || undefined, gift_on: d.gift, reveal: d.reveal });
    this.busy = '';
    if (!r.ok || !r.value) {
      const msg =
        r.ok || r.status === 0 || r.status >= 500
          ? "Can't reach kwant.si right now. Your group isn't made yet; try again."
          : r.status === 429
            ? r.message ?? 'Too many groups made from here today. Try again tomorrow.'
            : r.message ?? 'Check the form and try again.';
      return this.fail(msg);
    }
    const { code, host_key } = r.value;
    saveHosting(this.env.store, { code, key: host_key, title });
    this.d = { title: '', host: '', budget: '', gift: '', reveal: true };
    this.fresh = true;
    this.api = new HostApi(this.env.fetch, code, host_key);
    this.mode = 'host';
    this.st = null;
    this.env.setHash(hostHash(code, host_key));
    this.status = 'Your Secret Santa is ready. Share the QR code or the link.';
    this.paint();
    await this.load(false);
    this.root.querySelector<HTMLElement>('#o-share-h')?.focus();
  }

  private fail(msg: string, field?: string): void {
    this.err = msg;
    this.paint();
    if (field) this.root.querySelector<HTMLElement>(`#${field}`)?.focus();
  }

  private async copy(what: string, text: string): Promise<void> {
    try {
      await this.env.copy?.(text);
      this.copied = what;
      this.status = what === 'link' ? 'Link copied.' : 'Organizer link copied. Keep it somewhere safe.';
    } catch {
      this.copied = '';
      this.status = 'Copy did not work here. Select the text and copy it yourself.';
    }
    this.paint();
  }

  // ---------- drawing ----------

  paint(): void {
    const active = document.activeElement as HTMLElement | null;
    const k = active?.id;
    const sel = active instanceof HTMLInputElement && typeof active.selectionStart === 'number' ? [active.selectionStart, active.selectionEnd ?? active.selectionStart] : null;
    const page = h(
      'div',
      { class: `ow o-${this.mode}`, 'data-o': this.mode },
      this.mode === 'create' ? this.create() : this.mode === 'badkey' ? this.badKey() : this.mode === 'ended' ? this.ended() : this.host(),
      h('p', { class: 'o-sr', role: 'status', 'aria-live': 'polite' }, this.status),
    );
    this.root.replaceChildren(page);
    if (k) {
      const el = this.root.querySelector<HTMLElement>(`#${CSS.escape(k)}`);
      if (el) {
        el.focus({ preventScroll: true });
        if (sel && el instanceof HTMLInputElement && el.type === 'text') el.setSelectionRange(sel[0], sel[1]);
      }
    }
  }

  private errLine(): Kid {
    return this.err ? h('p', { class: 'o-err', role: 'alert' }, this.err) : null;
  }

  private field(id: string, label: string, input: HTMLElement, hint?: string): HTMLElement {
    return h('div', { class: 'o-field' }, h('label', { for: id, class: 'o-lbl' }, label), input, hint ? h('p', { class: 'o-hint', id: `${id}-hint` }, hint) : null);
  }

  private text(id: string, key: 'title' | 'host' | 'budget', max: number, extra: Record<string, string> = {}): HTMLInputElement {
    const i = h('input', { id, class: 'o-input', type: 'text', maxlength: max, value: this.d[key], autocomplete: 'off', ...extra }) as HTMLInputElement;
    i.value = this.d[key];
    i.addEventListener('input', () => (this.d[key] = i.value));
    return i;
  }

  /** O1 Create. */
  private create(): HTMLElement {
    const gift = h('input', { id: 'o-gift', class: 'o-input', type: 'date', min: this.env.today(), required: true }) as HTMLInputElement;
    gift.value = this.d.gift;
    gift.addEventListener('input', () => (this.d.gift = gift.value));
    const reveal = h('input', { id: 'o-reveal', type: 'checkbox', class: 'o-check' }) as HTMLInputElement;
    reveal.checked = this.d.reveal;
    reveal.addEventListener('change', () => (this.d.reveal = reveal.checked));
    const form = h(
      'form',
      { class: 'o-card o-form', novalidate: true, 'aria-labelledby': 'o-create-h' },
      h('div', { class: 'o-head' }, santa(64), h('div', null, h('h2', { id: 'o-create-h' }, 'Start a Secret Santa'), h('p', { class: 'o-lead' }, 'Free, no sign-up. Friends join from one link or QR code.'))),
      this.field('o-title', 'Group name', this.text('o-title', 'title', 60, { placeholder: 'Office Santa', required: 'true' })),
      this.field('o-host', 'Your name', this.text('o-host', 'host', 40, { placeholder: 'Maja', required: 'true', autocomplete: 'given-name' }), 'Friends see it on their page. Join the draw too from the next screen.'),
      h('div', { class: 'o-row' }, this.field('o-budget', 'Budget (optional)', this.text('o-budget', 'budget', 20, { placeholder: '20 EUR' })), this.field('o-gift', 'Gift day', gift)),
      h('label', { class: 'o-checkrow', for: 'o-reveal' }, reveal, h('span', null, h('b', null, 'Show who gave to whom on the gift day'), h('span', { class: 'o-hint' }, 'Turn off to keep it secret for good.'))),
      this.errLine(),
      h('button', { type: 'submit', class: 'o-btn', 'aria-busy': this.busy === 'create' ? 'true' : null, disabled: this.busy === 'create' }, this.busy === 'create' ? 'Making it...' : 'Make the group'),
      h('p', { class: 'o-small' }, '3 to 30 people. Everything is deleted a week after the gift day.'),
    );
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      void this.submitCreate();
    });
    const mine = readHosting(this.env.store);
    return h(
      'div',
      { class: 'o-stack' },
      form,
      mine.length
        ? h(
            'section',
            { class: 'o-card', 'aria-labelledby': 'o-mine-h' },
            h('h3', { id: 'o-mine-h' }, 'Your Secret Santas on this device'),
            h('ul', { class: 'o-list' }, ...mine.map((m) => h('li', null, h('a', { href: hostHash(m.code, m.key), class: 'o-linkrow' }, m.title || 'Secret Santa')))),
          )
        : null,
    );
  }

  private qr(url: string): SVGSVGElement {
    const { size, d } = qrPath(url);
    const s = document.createElementNS(NS, 'svg');
    s.setAttribute('viewBox', `0 0 ${size} ${size}`);
    s.setAttribute('class', 'o-qr');
    s.setAttribute('role', 'img');
    s.setAttribute('aria-label', `QR code for the join link ${url}`);
    s.setAttribute('shape-rendering', 'crispEdges');
    const bg = document.createElementNS(NS, 'rect');
    bg.setAttribute('width', String(size));
    bg.setAttribute('height', String(size));
    bg.setAttribute('class', 'o-qr-bg');
    const p = document.createElementNS(NS, 'path');
    p.setAttribute('d', d);
    p.setAttribute('class', 'o-qr-fg');
    s.append(bg, p);
    return s;
  }

  private copyBtn(what: 'link' | 'organizer', text: string, label: string): HTMLElement {
    const b = h('button', { type: 'button', class: 'o-btn ghost', 'data-copy': what }, this.copied === what ? 'Copied' : label);
    b.addEventListener('click', () => void this.copy(what, text));
    return b;
  }

  /** O2 Share: the join QR and link, then the organizer link to keep. */
  private share(code: string, title: string, collecting: boolean): HTMLElement {
    const url = `${this.env.location.origin}/p/${encodeURIComponent(code)}`;
    const organizer = `${this.env.location.origin}${this.env.location.pathname}${hostHash(code, this.keyOf())}`;
    const shareBtn = this.env.share ? h('button', { type: 'button', class: 'o-btn ghost', 'data-share': '' }, 'Share') : null;
    shareBtn?.addEventListener('click', () => {
      void this.env.share?.({ title, text: `Join our Secret Santa: ${title}`, url }).catch(() => undefined);
    });
    const orgInput = h('input', { id: 'o-orglink', class: 'o-input mono', type: 'text', readonly: true, 'aria-describedby': 'o-org-why' }) as HTMLInputElement;
    orgInput.value = organizer;
    orgInput.addEventListener('focus', () => orgInput.select());
    return h(
      'section',
      { class: `o-card o-share${collecting ? '' : ' small'}`, 'aria-labelledby': 'o-share-h' },
      h('h2', { id: 'o-share-h', tabindex: '-1' }, collecting ? 'Invite your friends' : 'Join link'),
      collecting ? h('p', { class: 'o-lead' }, 'Everyone scans this or opens the link, then picks a name, a creature and a PIN.') : null,
      collecting ? h('div', { class: 'o-qrwrap' }, this.qr(url)) : null,
      h('p', { class: 'o-url mono', 'data-url': '' }, url),
      h('div', { class: 'o-btns' }, this.copyBtn('link', url, 'Copy link'), shareBtn, h('a', { class: 'o-btn ghost', href: url, target: '_blank', rel: 'noopener', 'data-join-self': '' }, 'Join yourself')),
      h(
        'div',
        { class: `o-keep${this.fresh ? ' fresh' : ''}` },
        h('h3', null, 'Save your organizer link'),
        h('p', { id: 'o-org-why', class: 'o-hint' }, 'It opens this page. Anyone with it can run your group, so keep it to yourself. This device remembers it too.'),
        this.field('o-orglink', 'Organizer link', orgInput),
        this.copyBtn('organizer', organizer, 'Copy organizer link'),
      ),
    );
  }

  private host(): HTMLElement {
    const st = this.st;
    const code = this.api?.code ?? '';
    if (!st) {
      return h(
        'div',
        { class: 'o-card o-mid', 'aria-busy': this.away ? null : 'true' },
        santa(64, 'thinking'),
        this.away ? this.awayLine() : h('p', { class: 'o-lead' }, 'Opening your Secret Santa...'),
      );
    }
    const v = st.view;
    const f = v.facts;
    const collecting = f.phase === 'collecting';
    const facts: string[] = [];
    if (f.gift_on) facts.push(`Gifts on ${dayOf(f.gift_on)}`);
    if (f.budget) facts.push(`Budget ${f.budget}`);
    return h(
      'div',
      { class: 'o-stack' },
      h('header', { class: 'o-card o-head' }, santa(48, f.phase === 'revealed' ? 'finished' : undefined), h('div', null, h('p', { class: 'o-kicker' }, 'Organizer view'), h('h1', { class: 'o-title' }, st.title || 'Secret Santa'), facts.length ? h('p', { class: 'o-hint' }, facts.join(' · ')) : null)),
      this.away ? h('div', { class: 'o-card' }, this.awayLine()) : null,
      this.errLine(),
      this.share(code, st.title, collecting),
      this.people(st),
      collecting ? this.pairs(st) : null,
      collecting ? this.drawCard(st) : this.after(st),
    );
  }

  private awayLine(): HTMLElement {
    const b = h('button', { type: 'button', class: 'o-btn ghost', 'data-try': '' }, 'Try now');
    b.addEventListener('click', () => this.wake());
    return h('div', { class: 'o-away', role: 'status' }, h('p', null, h('b', null, "Can't reach kwant.si right now."), ' Check your connection, then try again.'), b);
  }

  /** Who joined: names and creatures. Remove before the draw; a PIN reset code any time. */
  private people(st: HostState): HTMLElement {
    const v = st.view;
    const collecting = v.facts.phase === 'collecting';
    const joined = v.counts.joined;
    const head = v.facts.expected ? `${joined} of ${v.facts.expected} joined` : plural(joined, 'person joined', 'people joined');
    return h(
      'section',
      { class: 'o-card', 'aria-labelledby': 'o-people-h' },
      h('h2', { id: 'o-people-h' }, head),
      v.people.length
        ? h('ul', { class: 'o-people' }, ...v.people.map((p) => this.personRow(p.id, p.name, p.avatar, collecting)))
        : h('div', { class: 'o-empty' }, santa(48, 'thinking'), h('p', null, 'No one yet. Share the link and names show up here.')),
      h('p', { class: 'o-hint' }, collecting ? 'Forgot a PIN? Make a reset code and tell it to them yourself.' : 'You only see names and how many gifts are ready, never who has whom.'),
    );
  }

  private personRow(id: string, name: string, avatar: string, collecting: boolean): HTMLElement {
    const reset = this.resetCodes.get(id);
    const btns: HTMLElement[] = [];
    if (this.confirm === `remove:${id}`) {
      const yes = h('button', { type: 'button', class: 'o-btn bad sm', 'data-remove-yes': id }, `Remove ${name}`);
      yes.addEventListener('click', () => void this.act(`remove:${id}`, () => this.api!.remove(id), () => (this.confirm = '')));
      const no = h('button', { type: 'button', class: 'o-btn ghost sm' }, 'Keep');
      no.addEventListener('click', () => {
        this.confirm = '';
        this.paint();
      });
      btns.push(yes, no);
    } else {
      const rp = h('button', { type: 'button', class: 'o-btn ghost sm', 'data-reset': id, 'aria-label': `Reset PIN for ${name}` }, 'Reset PIN');
      rp.addEventListener('click', () => void this.resetPin(id, name));
      btns.push(rp);
      if (collecting) {
        const rm = h('button', { type: 'button', class: 'o-btn ghost sm', 'data-remove': id, 'aria-label': `Remove ${name}` }, 'Remove');
        rm.addEventListener('click', () => {
          this.confirm = `remove:${id}`;
          this.paint();
          this.root.querySelector<HTMLElement>(`[data-remove-yes="${CSS.escape(id)}"]`)?.focus();
        });
        btns.push(rm);
      }
    }
    return h(
      'li',
      { class: 'o-person', 'data-person': name },
      creature(avatar, 'o-av'),
      h('span', { class: 'o-name' }, name),
      h('span', { class: 'o-acts' }, ...btns),
      reset ? h('p', { class: 'o-code', role: 'status' }, `Reset code for ${name}: `, h('b', { class: 'mono', 'data-code': '' }, reset.code), reset.until ? ` (works until ${dayOf(reset.until)})` : '', '. Tell it to them; they pick a new PIN with it.') : null,
    );
  }

  private async resetPin(id: string, name: string): Promise<void> {
    if (this.busy || !this.api) return;
    this.busy = `reset:${id}`;
    this.paint();
    const r = await this.api.resetPin(id);
    this.busy = '';
    if (r.ok && r.value) {
      this.resetCodes.set(id, { code: r.value.reset_code, until: r.value.expires_at });
      this.status = `Reset code for ${name} is ready.`;
      this.err = '';
      this.paint();
    } else if (!r.ok) this.take(r);
  }

  /** Couples apart: two names that never draw each other. */
  private pairs(st: HostState): HTMLElement {
    const names = st.view.people.map((p) => p.name);
    const sel = (id: string, which: 'pairA' | 'pairB', label: string) => {
      const s = h('select', { id, class: 'o-input' }, h('option', { value: '' }, label), ...names.map((n) => h('option', { value: n }, n))) as HTMLSelectElement;
      s.value = names.includes(this[which]) ? this[which] : '';
      s.addEventListener('change', () => (this[which] = s.value));
      return s;
    };
    const add = h('button', { type: 'button', class: 'o-btn ghost', 'data-pair-add': '', disabled: names.length < 2 || !!this.busy }, 'Keep apart');
    add.addEventListener('click', () => {
      const a = this.pairA;
      const b = this.pairB;
      if (!a || !b || a === b) return this.fail('Pick two different people.', 'o-pa');
      void this.act('pair', () => this.api!.action('add_pair', { a, b }), () => {
        this.pairA = '';
        this.pairB = '';
        this.status = `${a} and ${b} won't draw each other.`;
      });
    });
    return h(
      'section',
      { class: 'o-card', 'aria-labelledby': 'o-pairs-h' },
      h('h2', { id: 'o-pairs-h' }, 'Couples apart'),
      h('p', { class: 'o-hint' }, 'People in a pair never draw each other. Handy for couples and housemates.'),
      st.view.keep_apart.length
        ? h(
            'ul',
            { class: 'o-list' },
            ...st.view.keep_apart.map(([a, b]) => {
              const x = h('button', { type: 'button', class: 'o-btn ghost sm', 'aria-label': `Stop keeping ${a} and ${b} apart`, 'data-pair-remove': `${a}|${b}` }, 'Remove');
              x.addEventListener('click', () => void this.act('pair', () => this.api!.action('remove_pair', { a, b })));
              return h('li', { class: 'o-pair' }, h('span', null, `${a} and ${b}`), x);
            }),
          )
        : null,
      names.length >= 2
        ? h('div', { class: 'o-row o-pairadd' }, h('label', { class: 'o-sr', for: 'o-pa' }, 'First person'), sel('o-pa', 'pairA', 'Pick someone'), h('label', { class: 'o-sr', for: 'o-pb' }, 'Second person'), sel('o-pb', 'pairB', 'Pick someone'), add)
        : h('p', { class: 'o-small' }, 'Pairs can be set once two people have joined.'),
    );
  }

  /** Draw: the server says whether it can (3+ people and the pairs leave a way); confirm, since nobody joins after. */
  private drawCard(st: HostState): HTMLElement {
    const d = st.view.draw;
    const body: Kid[] = [h('h2', { id: 'o-draw-h' }, 'Draw names')];
    if (this.confirm === 'draw') {
      const yes = h('button', { type: 'button', class: 'o-btn', 'data-draw-yes': '', disabled: !!this.busy }, this.busy === 'draw' ? 'Drawing...' : 'Draw now');
      yes.addEventListener('click', () => void this.act('draw', () => this.api!.action('draw_now'), () => {
        this.confirm = '';
        this.status = 'Names are drawn. Everyone can open their match now.';
      }));
      const no = h('button', { type: 'button', class: 'o-btn ghost' }, 'Not yet');
      no.addEventListener('click', () => {
        this.confirm = '';
        this.paint();
      });
      body.push(h('p', { class: 'o-lead' }, `Draw names for ${plural(st.view.counts.joined, 'person', 'people')}? Nobody can join after the draw.`), h('div', { class: 'o-btns' }, yes, no));
    } else {
      const go = h('button', { type: 'button', class: 'o-btn', 'data-draw': '', disabled: !d.can_draw || !!this.busy, 'aria-describedby': d.blocked ? 'o-draw-why' : null }, 'Draw names');
      go.addEventListener('click', () => {
        this.confirm = 'draw';
        this.paint();
        this.root.querySelector<HTMLElement>('[data-draw-yes]')?.focus();
      });
      body.push(
        h('p', { class: 'o-lead' }, 'When everyone is in, draw. Each person then sees only their own match on their own phone.'),
        d.blocked ? h('p', { id: 'o-draw-why', class: 'o-note' }, d.blocked.message) : null,
        go,
      );
    }
    return h('section', { class: 'o-card', 'aria-labelledby': 'o-draw-h' }, ...body);
  }

  /** After the draw: gifts ready N of M, and the reveal. */
  private after(st: HostState): HTMLElement {
    const v = st.view;
    const f = v.facts;
    const kids: Kid[] = [
      h('h2', { id: 'o-after-h' }, f.phase === 'revealed' ? 'Revealed' : 'Names are drawn'),
      v.drawn_at ? h('p', { class: 'o-hint' }, `Drawn on ${dayOf(v.drawn_at)}.`) : null,
      h(
        'div',
        { class: 'o-meter', role: 'group', 'aria-label': `${v.counts.gifts_ready} of ${v.counts.joined} gifts ready` },
        h('b', { class: 'o-big', 'data-ready': '' }, String(v.counts.gifts_ready)),
        h('span', null, ` of ${v.counts.joined} gifts ready`),
      ),
    ];
    if (f.phase === 'revealed') kids.push(h('p', { class: 'o-lead' }, 'Everyone can see who gave to whom on their page.'));
    else if (f.reveal === 'scheduled') {
      const now = h('button', { type: 'button', class: 'o-btn', 'data-reveal': '', disabled: !!this.busy }, 'Reveal now');
      now.addEventListener('click', () => void this.act('reveal', () => this.api!.action('reveal_now'), () => (this.status = 'Revealed. Everyone sees who gave to whom.')));
      const keep = h('button', { type: 'button', class: 'o-btn ghost', 'data-skip': '', disabled: !!this.busy }, 'Keep it secret');
      keep.addEventListener('click', () => void this.act('skip', () => this.api!.action('skip_reveal'), () => (this.status = 'It stays secret.')));
      kids.push(h('p', { class: 'o-lead' }, f.reveal_at ? `Who gave to whom shows on ${dayOf(f.reveal_at)}.` : 'Who gave to whom shows on the gift day.'), h('div', { class: 'o-btns' }, now, keep));
    } else kids.push(h('p', { class: 'o-lead' }, 'This Secret Santa stays secret: nobody sees who gave to whom.'));
    return h('section', { class: 'o-card', 'aria-labelledby': 'o-after-h' }, ...kids);
  }

  private badKey(): HTMLElement {
    return h(
      'div',
      { class: 'o-card o-mid' },
      santa(64, 'thinking'),
      h('h2', null, "This organizer link doesn't work"),
      h('p', { class: 'o-lead' }, 'Check you copied all of it. Friends join from the other link, the one with /p/ in it.'),
      h('a', { class: 'o-btn ghost', href: this.env.location.pathname }, 'Start a new Secret Santa'),
    );
  }

  private ended(): HTMLElement {
    return h(
      'div',
      { class: 'o-card o-mid' },
      santa(64, 'finished'),
      h('h2', null, 'This Secret Santa has ended'),
      h('p', { class: 'o-lead' }, 'It was deleted, as promised. Thanks for running it.'),
      h('a', { class: 'o-btn', href: this.env.location.pathname }, 'Start a new one'),
    );
  }
}
