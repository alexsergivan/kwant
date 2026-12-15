// pocket-telegram (/home/maus/shared/ship-software-safely/pocket-telegram/spec.md): kwant.si/tg/ is the Main Mini App
// of @kwantAppsBot, the one Telegram bot every kwant shares. A pocket's link is t.me/kwantAppsBot?startapp=k1<param>,
// where <param> is base64url(host[:port] + "/" + join code) without padding. This page reads that start param, checks
// it, and shows https://<host>/p/<code> with Telegram's launch hash in a full-screen frame. It stays the page Telegram
// talks to, because Telegram's web clients only take bridge events from the Mini App URL's origin (Ada's spike, spec
// "UPDATE Dec 10 10:5x"): it relays an allowlist of the pocket's events up to Telegram and Telegram's theme, viewport
// and safe-area events down to the pocket, nothing else. Nothing is fetched, stored or logged here, and the Telegram
// launch data only rides along in the frame's hash to the pocket it names. A bad link or no link shows a calm page.
// Plain module, no build: the site CSP is default-src 'self'. The host rule is the same as bridge.ts plainHost, and
// frontend/tests/tgLauncher.test.mjs runs both on the same cases.

const CODE = /^[abcdefghjkmnpqrstuvwxyz23456789]{6}$/;

/** Two or more DNS labels (punycode only), a top label with a letter (no IP address), at most 253 chars, port 1-65535. */
export function plainHost(h) {
  const m = /^([^:]+)(?::([1-9][0-9]{0,4}))?$/.exec(h);
  if (!m || (m[2] && Number(m[2]) > 65535) || m[1].length > 253) return false;
  const labels = m[1].split('.');
  return labels.length >= 2 && labels.every((l) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(l)) && /[a-z]/.test(labels[labels.length - 1]);
}

/** A k1 start param back to its host and join code, or null. */
export function k1Decode(s) {
  if (typeof s !== 'string' || !/^k1[A-Za-z0-9_-]{4,510}$/.test(s)) return null;
  let raw;
  try {
    const b = s.slice(2).replace(/-/g, '+').replace(/_/g, '/');
    raw = atob(b + '='.repeat((4 - (b.length % 4)) % 4));
  } catch {
    return null;
  }
  const i = raw.lastIndexOf('/');
  if (i < 1) return null;
  const host = raw.slice(0, i).toLowerCase().replace(/:443$/, '');
  const code = raw.slice(i + 1);
  return plainHost(host) && CODE.test(code) ? { host, code } : null;
}

/** The start param: tgWebAppStartParam in the query, else start_param inside tgWebAppData in the hash. */
export function startParam(search, hash) {
  const q = new URLSearchParams(search).get('tgWebAppStartParam');
  if (q) return q;
  const h = hash.replace(/^#/, '');
  const data = new URLSearchParams(h.includes('?') ? h.slice(h.indexOf('?') + 1) : h).get('tgWebAppData');
  return data ? new URLSearchParams(data).get('start_param') : null;
}

/** The pocket to frame: https://<host>/p/<code> + the launch hash, or null for the calm page. */
export function target(search, hash) {
  const k = k1Decode(startParam(search, hash) || '');
  if (!k) return null;
  let u;
  try {
    u = new URL(`https://${k.host}/p/${k.code}`);
  } catch {
    return null;
  }
  if (u.protocol !== 'https:' || u.host !== k.host || u.pathname !== `/p/${k.code}` || u.search || u.username || u.password) return null;
  return u.href + (hash || '');
}

/** What this page shows: the pocket in a frame, a broken link, or (opened from the bot's own chat) no link at all. */
export function state(search, hash) {
  const p = startParam(search, hash);
  if (!p) return { kind: 'empty' };
  const src = target(search, hash);
  if (!src) return { kind: 'broken' };
  const u = new URL(src);
  return { kind: 'frame', src, host: u.host, origin: u.origin };
}

export const TG_ORIGIN = 'https://web.telegram.org';
/** Pocket -> Telegram: only these, each with only the data it needs. */
export const UP = ['web_app_ready', 'web_app_expand', 'web_app_set_header_color', 'web_app_set_background_color', 'web_app_open_tg_link', 'web_app_close', 'web_app_request_theme', 'web_app_request_viewport'];
/** Telegram -> pocket. */
export const DOWN = ['theme_changed', 'viewport_changed', 'safe_area_changed'];

const COLOR = /^#[0-9a-fA-F]{6}$/;

/** A pocket's message, checked and rebuilt, or null to drop it. */
export function upEvent(raw) {
  let m;
  try {
    m = typeof raw === 'string' ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
  if (!m || typeof m !== 'object' || typeof m.eventType !== 'string' || !UP.includes(m.eventType)) return null;
  const t = m.eventType;
  const d = m.eventData && typeof m.eventData === 'object' ? m.eventData : {};
  if (t === 'web_app_open_tg_link') {
    return typeof d.path_full === 'string' && d.path_full.startsWith('/share/url?') && d.path_full.length <= 4096 ? { type: t, data: { path_full: d.path_full } } : null;
  }
  if (t === 'web_app_set_header_color' || t === 'web_app_set_background_color') {
    return typeof d.color === 'string' && COLOR.test(d.color) ? { type: t, data: { color: d.color } } : null;
  }
  return { type: t, data: '' };
}

/** Telegram's message from web.telegram.org's frame, or null. */
function downEvent(raw) {
  let m;
  try {
    m = typeof raw === 'string' ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
  return m && typeof m === 'object' && typeof m.eventType === 'string' && DOWN.includes(m.eventType) ? { type: m.eventType, data: m.eventData ?? null } : null;
}

/** One event to Telegram: the app's proxy, else web.telegram.org's parent frame. True when it went somewhere. */
export function post(w, type, data) {
  try {
    if (w.TelegramWebviewProxy && typeof w.TelegramWebviewProxy.postEvent === 'function') w.TelegramWebviewProxy.postEvent(type, JSON.stringify(data ?? ''));
    else if (w.external && typeof w.external.notify === 'function') w.external.notify(JSON.stringify({ eventType: type, eventData: data ?? '' }));
    else if (w.parent && w.parent !== w) w.parent.postMessage(JSON.stringify({ eventType: type, eventData: data ?? '' }), TG_ORIGIN);
    else return false;
    return true;
  } catch {
    // Outside Telegram: nothing to tell.
    return false;
  }
}

/**
 * The relay between Telegram and the framed pocket. `frame()` gives the pocket's window, `origin` its https origin.
 * `answered()` runs on every allowlisted event the pocket sends (its first one is its ready).
 * Returns the message listener and the app-side receiveEvent, so the page (and the tests) wire them up.
 */
export function relay(w, frame, origin, answered = () => {}) {
  const down = (type, data) => {
    if (!DOWN.includes(type)) return;
    const f = frame();
    if (f) f.postMessage(JSON.stringify({ eventType: type, eventData: data ?? null }), origin);
  };
  const onMessage = (e) => {
    const f = frame();
    if (f && e.source === f) {
      if (e.origin !== origin) return;
      const m = upEvent(e.data);
      if (m) {
        answered();
        post(w, m.type, m.data);
      }
      return;
    }
    if (w.parent && w.parent !== w && e.source === w.parent && e.origin === TG_ORIGIN) {
      const m = downEvent(e.data);
      if (m) down(m.type, m.data);
    }
  };
  return { onMessage, down };
}

/** Light or dark from Telegram's bg_color, or null. */
export function theme(hash) {
  try {
    const h = hash.replace(/^#/, '');
    const raw = new URLSearchParams(h.includes('?') ? h.slice(h.indexOf('?') + 1) : h).get('tgWebAppThemeParams');
    const bg = raw ? JSON.parse(raw).bg_color : null;
    const m = typeof bg === 'string' ? /^#([0-9a-f]{6})$/i.exec(bg) : null;
    if (!m) return null;
    const n = parseInt(m[1], 16);
    const lum = (0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255)) / 255;
    return lum > 0.5 ? 'light' : 'dark';
  } catch {
    return null;
  }
}

/** How long the pocket has to say anything before the quiet "isn't answering" screen (spec DECISIONS Dec 10 12:3x). */
export const QUIET_MS = 15000;

/** Tell Telegram the launcher is up, in its own colours, so Telegram drops its spinner for kwant's "Opening…". */
function hello(w, doc) {
  const bg = w.getComputedStyle(doc.body).backgroundColor.match(/\d+/g);
  if (bg) {
    const hex = '#' + bg.slice(0, 3).map((x) => Number(x).toString(16).padStart(2, '0')).join('');
    post(w, 'web_app_set_background_color', { color: hex });
    post(w, 'web_app_set_header_color', { color: hex });
  }
  post(w, 'web_app_ready');
  post(w, 'web_app_expand');
}

/**
 * Run the launcher on this page. The state is on <html data-state>: opening, quiet (no word from the pocket in
 * QUIET_MS), open (the pocket answered: its frame shows), broken or empty. The words for every state are in
 * index.html, so Mira can change them in one place. Every state says ready on first paint; the frame state also passes
 * the pocket's own ready on (a duplicate is harmless). The frame stays through quiet, and a late answer still opens it.
 * Try again (quiet) puts a new frame in place of the old one and goes back to opening with a fresh 15 s: setting the
 * same src again would only be a fragment move (the URL has a hash), and a cross-origin error page can't be reloaded
 * from outside. The relay reads the current frame, so the old window's messages no longer count.
 */
export function start(w, doc) {
  const root = doc.documentElement;
  const s = state(w.location.search, w.location.hash);
  const t = theme(w.location.hash);
  if (t) root.setAttribute('data-tg', t);
  root.setAttribute('data-state', s.kind === 'frame' ? 'opening' : s.kind);
  if (s.kind === 'empty') {
    // Inside Telegram the kwant.si link opens in the browser, not in this webview; outside, the href does it.
    const own = doc.getElementById('own');
    if (own) own.addEventListener('click', (e) => {
      if (post(w, 'web_app_open_link', { url: own.href })) e.preventDefault();
    });
  }
  if (s.kind !== 'frame') {
    hello(w, doc);
    return;
  }
  doc.getElementById('host').textContent = s.host;
  const make = () => {
    const f = doc.createElement('iframe');
    f.className = 'frame';
    f.title = 'kwant pocket app';
    f.allow = 'clipboard-write';
    f.referrerPolicy = 'no-referrer';
    f.src = s.src;
    return f;
  };
  let f = make();
  let open = false;
  let quiet = 0;
  const wait = () => {
    w.clearTimeout(quiet);
    quiet = w.setTimeout(() => {
      if (!open) root.setAttribute('data-state', 'quiet');
    }, QUIET_MS);
  };
  const answered = () => {
    if (open) return;
    open = true;
    w.clearTimeout(quiet);
    root.setAttribute('data-state', 'open');
    f.focus();
  };
  const r = relay(w, () => f.contentWindow, s.origin, answered);
  w.addEventListener('message', r.onMessage);
  // The apps call these on the page Telegram opened; pass Telegram's own events down.
  const on = (type, data) => r.down(type, data);
  w.Telegram = w.Telegram || {};
  w.Telegram.WebView = w.Telegram.WebView || {};
  w.Telegram.WebView.receiveEvent = on;
  w.TelegramGameProxy = { receiveEvent: on };
  const again = doc.getElementById('again');
  if (again) again.addEventListener('click', () => {
    if (open) return;
    const next = make();
    f.replaceWith(next);
    f = next;
    root.setAttribute('data-state', 'opening');
    wait();
  });
  doc.body.appendChild(f);
  wait();
  hello(w, doc);
}

if (typeof document !== 'undefined' && typeof window !== 'undefined' && document.getElementById('host')) start(window, document);
