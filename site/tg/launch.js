// pocket-telegram (/home/maus/shared/ship-software-safely/pocket-telegram/spec.md): kwant.si/tg/ is the Main Mini App
// of @kwantAppsBot, the one Telegram bot every kwant shares. A pocket's link is t.me/kwantAppsBot?startapp=k1<param>,
// where <param> is base64url(host[:port] + "/" + join code) without padding. This page reads that start param, checks
// it, and sends the tab to https://<host>/p/<code> with Telegram's launch hash, so the pocket's own bridge
// (frontend/guest/src/tg/bridge.ts) sees a normal launch. Nothing is fetched, stored or logged here, and the Telegram
// launch data only ever rides along in the hash to the pocket it names. Anything off shows a calm page instead.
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

/** Where this launch goes: https://<host>/p/<code> + the launch hash, or null for the calm page. */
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

// Telegram's own bridge, only for ready, expand and the colours on the calm page (the pocket does its own).
function post(type, data) {
  const msg = JSON.stringify({ eventType: type, eventData: data ?? '' });
  try {
    if (window.TelegramWebviewProxy?.postEvent) window.TelegramWebviewProxy.postEvent(type, JSON.stringify(data ?? ''));
    else if (window.external && 'notify' in window.external) window.external.notify(msg);
    else if (window.parent !== window) window.parent.postMessage(msg, 'https://web.telegram.org');
  } catch {
    // Outside Telegram: nothing to tell.
  }
}

function theme(hash) {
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

if (typeof document !== 'undefined') {
  const to = target(location.search, location.hash);
  if (to) location.replace(to);
  else {
    const t = theme(location.hash);
    if (t) document.documentElement.setAttribute('data-tg', t);
    document.documentElement.setAttribute('data-state', 'broken');
    const bg = getComputedStyle(document.body).backgroundColor.match(/\d+/g);
    if (bg) {
      const hex = '#' + bg.slice(0, 3).map((x) => Number(x).toString(16).padStart(2, '0')).join('');
      post('web_app_set_background_color', { color: hex });
      post('web_app_set_header_color', { color: hex });
    }
    post('web_app_ready');
    post('web_app_expand');
    document.getElementById('close')?.addEventListener('click', () => post('web_app_close'));
  }
}
