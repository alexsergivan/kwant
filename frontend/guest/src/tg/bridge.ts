// tg-mini-app: our own small Telegram Mini App bridge (no telegram.org script, no npm package; the CSP stays 'self').
// main.ts loads this chunk only when ./launch.ts says Telegram launched the page.
//
// Checked against Telegram's own telegram.org/js/telegram-web-app.js (Dec 9 2026, sha256 baa788a6...a267) and
// core.telegram.org/bots/webapps:
// - launch params: `tgWebAppData`, `tgWebAppVersion`, `tgWebAppPlatform`, `tgWebAppThemeParams` in location.hash
//   (`#a=1&b=2`, or `#path?a=1`), values URL-encoded with '+' for spaces; `tgWebAppStartParam` in the query, and
//   `start_param` inside tgWebAppData. tgWebAppData is itself a query string whose `user` is JSON.
// - sending: in any frame, `window.parent.postMessage(JSON.stringify({eventType, eventData}), origin)` (web.telegram.org's
//   iframe, or the launcher's); only in the top frame `window.TelegramWebviewProxy.postEvent(type, JSON.stringify(data))`
//   (Telegram's apps; Android injects the proxy into every frame, so a frame must not use it). Telegram's
//   script posts to '*'; we name the origins: web.telegram.org, and kwant.si for the shared bot's launcher, which frames
//   the pocket and relays (pocket-telegram spec, "UPDATE Dec 10 10:5x").
// - receiving: the apps call `window.Telegram.WebView.receiveEvent(type, data)` (older ones
//   `window.TelegramGameProxy.receiveEvent`); the iframe gets a `message` from the parent. We listen for
//   `theme_changed` only.
// - events: web_app_ready, web_app_expand, web_app_set_background_color {color} (6.1+), web_app_set_header_color
//   {color} (a free #RRGGBB from 6.9; before that only Telegram's own colours, so we skip it), web_app_open_tg_link
//   {path_full} (6.1+ or the iframe; otherwise Telegram's script goes to t.me + path_full, and so do we).
// - colour scheme: dark when bg_color's HSP brightness is under 120, as Telegram's isColorDark.
//
// Privacy (spec point 3): only the first name, the start param, the version, the platform and the scheme are kept, in
// this tab's sessionStorage. The Telegram user id, username, photo and the raw tgWebAppData are never sent, stored or
// logged: nothing here calls fetch, and nothing writes to the console.
import './tg.css';
import { TG_KEY, Tg, TgInfo, SendOpts } from './launch';

export const TG_ORIGIN = 'https://web.telegram.org';
/** pocket-telegram: kwant.si/tg/, @kwantAppsBot's Main Mini App, frames the pocket and relays to Telegram (site/tg/launch.js). */
export const LAUNCHER_ORIGIN = 'https://kwant.si';
/** The parents we talk to: web.telegram.org's frame, or the launcher's. postMessage drops a mismatched targetOrigin silently. */
export const PARENTS = [TG_ORIGIN, LAUNCHER_ORIGIN];
export const TME = 'https://t.me';
/** A box's join code (src/pocket/keys.rs CODE_ALPHABET, CODE_LEN 6). */
const CODE = /^[abcdefghjkmnpqrstuvwxyz23456789]{6}$/;
/** Telegram's own bot username rule, as Lin's `pocket_telegram_bot` checks it. */
export const BOT = /^[A-Za-z][A-Za-z0-9_]{1,28}[Bb]ot$/;
const NAME_MAX = 20;
/** pocket-telegram: the one public bot every kwant shares; its Main Mini App is the launcher at kwant.si/tg/. */
export const SHARED_BOT = 'kwantAppsBot';
/** A t.me Mini App link as Lin's `/info.telegram.link` gives it: t.me/<bot>?startapp=<param> (Telegram's 512 limit). */
const LINK = /^https:\/\/t\.me\/([A-Za-z][A-Za-z0-9_]{1,28}[Bb]ot)\?startapp=([A-Za-z0-9_-]{1,512})$/;

/**
 * A plain hostname with an optional port, as the k1 format carries it: two or more DNS labels (letters, digits, inner
 * hyphens; IDN only as punycode), a top label with a letter (so no IP address), at most 253 characters, port 1-65535.
 * The same rule as site/tg/launch.js; tests/telegramGuest.test.mjs runs both on the same cases.
 */
export function plainHost(h: string): boolean {
  const m = /^([^:]+)(?::([1-9][0-9]{0,4}))?$/.exec(h);
  if (!m || (m[2] && Number(m[2]) > 65535) || m[1].length > 253) return false;
  const labels = m[1].split('.');
  return labels.length >= 2 && labels.every((l) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(l)) && /[a-z]/.test(labels[labels.length - 1]);
}

/** pocket-telegram's start param: `k1` + base64url(host[:port] + "/" + code), no padding. */
export function k1Encode(host: string, code: string): string {
  return 'k1' + btoa(`${host}/${code}`).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

/** A k1 start param back to its host and join code, or undefined when any part is off (then it is ignored). */
export function k1Decode(s: string): { host: string; code: string } | undefined {
  if (!/^k1[A-Za-z0-9_-]{4,510}$/.test(s)) return undefined;
  let raw: string;
  try {
    const b = s.slice(2).replace(/-/g, '+').replace(/_/g, '/');
    raw = atob(b + '='.repeat((4 - (b.length % 4)) % 4));
  } catch {
    return undefined;
  }
  const i = raw.lastIndexOf('/');
  if (i < 1) return undefined;
  const host = raw.slice(0, i).toLowerCase().replace(/:443$/, '');
  const code = raw.slice(i + 1);
  return plainHost(host) && CODE.test(code) ? { host, code } : undefined;
}

export interface Launch {
  /** tgWebAppVersion, e.g. "8.0". */
  v: string;
  /** tgWebAppPlatform. */
  p: string;
  /** The start param, until it has been used once. */
  s?: string;
  /** user.first_name. */
  n?: string;
  /** 'light' | 'dark' from the theme's bg_color; missing: keep the page's own dark. */
  c?: 'light' | 'dark';
}

type Fn = (type: string, data: unknown) => void;
export interface TgWindow {
  location: { hash: string; search: string; pathname: string; host: string; replace(url: string): void; href: string };
  history: { replaceState(data: unknown, unused: string, url: string): void };
  sessionStorage?: Storage | null;
  parent: unknown;
  TelegramWebviewProxy?: { postEvent(type: string, data: string): void };
  Telegram?: { WebView?: { receiveEvent?: Fn } };
  TelegramGameProxy?: { receiveEvent?: Fn };
  addEventListener(type: 'message', f: (e: MessageEvent) => void): void;
  document: Document;
  getComputedStyle(el: Element): CSSStyleDeclaration;
}

const decode = (s: string): string => {
  try {
    return decodeURIComponent(s.replace(/\+/g, '%20'));
  } catch {
    return s;
  }
};

/** `a=1&b=2` as a map, decoded the way telegram-web-app.js does (urlParseQueryString). */
export function query(s: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const part of s.split('&')) {
    if (!part) continue;
    const i = part.indexOf('=');
    out.set(decode(i < 0 ? part : part.slice(0, i)), i < 0 ? '' : decode(part.slice(i + 1)));
  }
  return out;
}

/** The hash's params (urlParseHashParams: `#a=1` or `#path?a=1`). */
const hashParams = (hash: string): Map<string, string> => {
  const h = hash.replace(/^#/, '');
  const q = h.indexOf('?');
  return query(q >= 0 ? h.slice(q + 1) : h.includes('=') ? h : '');
};

/** Telegram's isColorDark: HSP brightness under 120. */
export function isDark(hex: string): boolean | undefined {
  let c = hex.replace(/[\s#]/g, '');
  if (c.length === 3) c = c[0] + c[0] + c[1] + c[1] + c[2] + c[2];
  if (!/^[0-9a-fA-F]{6}$/.test(c)) return undefined;
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(c.slice(i, i + 2), 16));
  return Math.sqrt(0.299 * r * r + 0.587 * g * g + 0.114 * b * b) < 120;
}

const schemeOf = (theme: unknown): Launch['c'] => {
  const bg = theme && typeof theme === 'object' ? (theme as { bg_color?: unknown }).bg_color : undefined;
  const d = typeof bg === 'string' ? isDark(bg) : undefined;
  return d === undefined ? undefined : d ? 'dark' : 'light';
};

const json = (s: string | undefined): unknown => {
  if (!s) return undefined;
  try {
    return JSON.parse(s);
  } catch {
    return undefined;
  }
};

/** First name only, trimmed, at most 20 characters (the join form's own limit). */
const firstName = (user: unknown): string | undefined => {
  const n = user && typeof user === 'object' ? (user as { first_name?: unknown }).first_name : undefined;
  if (typeof n !== 'string') return undefined;
  const t = [...n.replace(/\s+/g, ' ').trim()].slice(0, NAME_MAX).join('').trim();
  return t || undefined;
};

function readStored(w: TgWindow): Partial<Launch> {
  try {
    const j = json(w.sessionStorage?.getItem(TG_KEY) ?? undefined);
    return j && typeof j === 'object' ? (j as Partial<Launch>) : {};
  } catch {
    return {};
  }
}

function store(w: TgWindow, l: Launch): void {
  try {
    w.sessionStorage?.setItem(TG_KEY, JSON.stringify(l));
  } catch {
    /* private mode: this page still works, a later page in the tab is plain */
  }
}

/**
 * Reads this launch (the hash and query when Telegram just opened the page, else what an earlier page in this tab kept),
 * keeps the small part we need, and takes the Telegram params out of the address bar.
 */
export function readLaunch(w: TgWindow): Launch {
  const kept = readStored(w);
  const hp = hashParams(w.location.hash);
  const search = new URLSearchParams(w.location.search);
  const fresh = [...hp.keys()].some((k) => k.startsWith('tgWebApp'));
  let l: Launch = { v: kept.v ?? '', p: kept.p ?? '', s: kept.s, n: kept.n, c: kept.c };
  if (fresh) {
    const data = query(hp.get('tgWebAppData') ?? '');
    l = {
      v: hp.get('tgWebAppVersion') ?? l.v,
      p: hp.get('tgWebAppPlatform') ?? l.p,
      s: data.get('start_param') || undefined,
      n: firstName(json(data.get('user'))) ?? l.n,
      c: schemeOf(json(hp.get('tgWebAppThemeParams'))) ?? l.c,
    };
  }
  const sp = search.get('tgWebAppStartParam');
  if (sp) l.s = sp;
  store(w, l);
  if (fresh || search.has('tgWebAppStartParam')) {
    search.delete('tgWebAppStartParam');
    const qs = search.toString();
    // The raw tgWebAppData leaves the address bar, so it can't be copied, bookmarked or read by a later script.
    w.history.replaceState(null, '', w.location.pathname + (qs ? `?${qs}` : ''));
  }
  return l;
}

/** "8.0" >= "6.1", like telegram-web-app.js versionAtLeast. */
export function atLeast(v: string, want: string): boolean {
  const a = v.split('.').map((x) => parseInt(x, 10) || 0);
  const b = want.split('.').map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if ((a[i] ?? 0) !== (b[i] ?? 0)) return (a[i] ?? 0) > (b[i] ?? 0);
  }
  return true;
}

export class Bridge {
  readonly iframe: boolean;
  constructor(private w: TgWindow, private l: Launch) {
    this.iframe = w.parent != null && w.parent !== w;
  }

  /**
   * One event to Telegram. In a frame (web.telegram.org's, or the kwant.si/tg/ launcher's) always the parent, never the
   * proxy: Android WebView injects addJavascriptInterface objects such as TelegramWebviewProxy into every frame, so a
   * pocket framed by the launcher would otherwise skip the launcher (it would never hear the pocket's ready, and the
   * relay's allowlist would be bypassed). Only the top frame (a box's own bot in Telegram's apps) uses the proxy.
   */
  post(type: string, data?: unknown): boolean {
    if (this.iframe) {
      try {
        const msg = JSON.stringify({ eventType: type, eventData: data ?? '' });
        for (const o of PARENTS) (this.w.parent as Window).postMessage(msg, o);
        return true;
      } catch {
        return false;
      }
    }
    const proxy = this.w.TelegramWebviewProxy;
    if (proxy && typeof proxy.postEvent === 'function') {
      proxy.postEvent(type, JSON.stringify(data ?? ''));
      return true;
    }
    return false;
  }

  /** Light or dark, from Telegram's theme; the kwant tokens do the rest (tg.css). */
  scheme(c: Launch['c']): void {
    if (!c) return;
    this.l.c = c;
    this.w.document.documentElement.setAttribute('data-tg', c);
    this.colors();
  }

  /** Telegram's header and background take the page's own background token. */
  colors(): void {
    const bg = this.w.getComputedStyle(this.w.document.documentElement).getPropertyValue('--kw-surface-rail').trim();
    if (!/^#[0-9a-fA-F]{6}$/.test(bg)) return;
    if (this.iframe || atLeast(this.l.v, '6.1')) this.post('web_app_set_background_color', { color: bg });
    if (this.iframe || atLeast(this.l.v, '6.9')) this.post('web_app_set_header_color', { color: bg });
  }

  /** A t.me link inside Telegram (its own chat picker for /share/url). */
  open(pathFull: string): void {
    if (!pathFull.startsWith('/')) return;
    if (this.iframe || atLeast(this.l.v, '6.1')) {
      if (this.post('web_app_open_tg_link', { path_full: pathFull })) return;
    }
    this.w.location.href = TME + pathFull;
  }

  /** Listens for theme_changed from the app and from web.telegram.org's frame. */
  listen(): void {
    const on: Fn = (type, data) => {
      if (type !== 'theme_changed') return;
      const t = data && typeof data === 'object' ? (data as { theme_params?: unknown }).theme_params : undefined;
      this.scheme(schemeOf(t));
      store(this.w, this.l);
    };
    const w = this.w;
    w.Telegram = w.Telegram ?? {};
    w.Telegram.WebView = w.Telegram.WebView ?? {};
    w.Telegram.WebView.receiveEvent ??= on;
    w.TelegramGameProxy = w.TelegramGameProxy ?? {};
    w.TelegramGameProxy.receiveEvent ??= on;
    if (this.iframe) {
      w.addEventListener('message', (e) => {
        if (e.source !== w.parent || !PARENTS.includes(e.origin) || typeof e.data !== 'string') return;
        const m = json(e.data) as { eventType?: unknown; eventData?: unknown } | undefined;
        if (m && typeof m.eventType === 'string') on(m.eventType, m.eventData);
      });
    }
  }
}

/** Every Send in Telegram text ends with this one line (Mira's design check, item 4); the callers give the first sentence.
 * Telegram puts the link and the text in one message in an order we don't control, so no text says "below" or "here";
 * "no sign-up" is true, a PIN is not an account. Kept here, in the lazy Telegram chunk, so the phone's first load does not carry it. */
export const TG_TAIL = 'It opens right in Telegram, no sign-up.';
/** Telegram's share picker for a link and a line of text. */
const sharePicker = (link: string, text: string): string => `/share/url?url=${encodeURIComponent(link)}&text=${encodeURIComponent(text)}`;

/**
 * Telegram's share picker for a Secret Santa's join link: t.me/<bot>?startapp=<code> on a box's own bot, or the shared
 * bot's k1 link (the join link's own https host + code). Never the organizer link.
 */
export function sharePath(bot: string, joinUrl: string, title: string): string | undefined {
  if (!BOT.test(bot)) return undefined;
  // Only the host and the code of /p/<code> travel; anything after it (a #host= organizer key above all) is dropped.
  const m = /^(?:([a-z][a-z0-9+.-]*):\/\/([^/?#@]*))?\/p\/([^/?#]+)/i.exec(joinUrl);
  const code = m?.[3] ?? '';
  if (!CODE.test(code)) return undefined;
  let param = code;
  if (bot.toLowerCase() === SHARED_BOT.toLowerCase()) {
    const host = (m?.[2] ?? '').toLowerCase().replace(/:443$/, '');
    if (m?.[1]?.toLowerCase() !== 'https' || !plainHost(host)) return undefined;
    param = k1Encode(host, code);
  }
  const link = `${TME}/${bot}?startapp=${param}`;
  // Mira's design re-check: the same one sentence plus TG_TAIL as every other app.
  const text = `Join ${title && title !== 'Secret Santa' ? title : 'our Secret Santa'}! ${TG_TAIL}`;
  return sharePicker(link, text);
}

/** `/info.telegram.link` when it is a well-formed t.me Mini App link, else undefined. */
export function linkFrom(info: unknown): string | undefined {
  const t = info && typeof info === 'object' ? (info as { telegram?: unknown }).telegram : undefined;
  const l = t && typeof t === 'object' ? (t as { link?: unknown }).link : undefined;
  return typeof l === 'string' && LINK.test(l) ? l : undefined;
}

/**
 * pocket-telegram: the page's own Send in Telegram. The link comes from `/info` (main.ts asks once, only inside
 * Telegram); a slot drawn before it answers stays hidden and empty and fills itself when it does. No link: nothing.
 */
export class Sender {
  private link: string | undefined;
  private known = false;
  private waiting = new Set<{ slot: HTMLElement; text: string; opts: SendOpts }>();
  constructor(private doc: Document, private open: (p: string) => void, info?: TgInfo) {
    void info?.then(
      (j) => this.settle(linkFrom(j)),
      () => this.settle(undefined),
    );
  }
  private settle(link: string | undefined): void {
    this.link = link;
    this.known = true;
    for (const w of this.waiting) if (w.slot.isConnected) this.fill(w.slot, w.text, w.opts);
    this.waiting.clear();
  }
  private fill(slot: HTMLElement, text: string, opts: SendOpts): void {
    const link = this.link;
    if (!link) return;
    const b = this.doc.createElement('button');
    b.type = 'button';
    b.className = opts.quiet ? 'tg-send quiet' : 'tg-send';
    b.setAttribute('data-tg-send', '');
    b.textContent = opts.label || 'Send in Telegram';
    b.addEventListener('click', () => this.open(sharePicker(link, `${text} ${TG_TAIL}`)));
    slot.replaceChildren(b);
    slot.hidden = false;
  }
  send(text: string, opts: SendOpts = {}): HTMLElement {
    const slot = this.doc.createElement('div');
    slot.className = 'tg-send-slot';
    slot.hidden = true;
    if (this.known) this.fill(slot, text, opts);
    else this.waiting.add({ slot, text, opts });
    return slot;
  }
}

/**
 * Starts the bridge for this page. A start param that is a join code other than this page's moves the tab there
 * (`routed`; the Telegram params ride along in sessionStorage). Anything else is ignored. The start param is used once.
 */
export function startTelegram(w: TgWindow, code: string, info?: TgInfo): Tg & { routed: boolean } {
  const l = readLaunch(w);
  const b = new Bridge(w, l);
  const s = l.s;
  if (s !== undefined) {
    delete l.s;
    store(w, l);
  }
  // pocket-telegram: a k1 param names a host too; only one for this very host moves the tab (another host: ignored, the
  // launcher at kwant.si/tg/ already sent Telegram to the right one).
  const k = s?.startsWith('k1') ? k1Decode(s) : undefined;
  const to = s && CODE.test(s) ? s : k && k.host === w.location.host.toLowerCase() ? k.code : undefined;
  if (to && to !== code) {
    w.location.replace(`/p/${to}`);
    return { routed: true, open: () => undefined, invite: () => undefined, send: () => w.document.createElement('div') };
  }
  b.listen();
  if (l.c) b.scheme(l.c);
  else b.colors();
  b.post('web_app_ready');
  b.post('web_app_expand');
  const open = (p: string) => b.open(p);
  const sender = new Sender(w.document, open, info);
  return { routed: false, name: l.n, open, invite: sharePath, send: (t, o) => sender.send(t, o) };
}
