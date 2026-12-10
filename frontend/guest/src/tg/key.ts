// pocket-telegram (relay frame): the seat without the third-party cookie. Lin's box answers join, rejoin and host/signin
// with `"session"` while Telegram is allowed; a webview that blocks the frame's cookie (iOS, Safari) keeps the seat with it.
// The key lives in this page's own storage, one entry per pocket code (guest and host apart), and only ever leaves as
// the `X-Pocket-Key` header (guest routes), `Authorization: Bearer` (host/*) or the socket subprotocol `kwnt-key.<key>`.
// Never in a URL, a log or a postMessage: the bridge sees none of this. Loaded only when the page is framed.

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;
type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

const SLOT = { guest: 'kwnt-pocket-key:', host: 'kwnt-pocket-host:' } as const;
/** Lin: keys are base64url; anything else is not stored (and could not be a subprotocol token). */
const OK = /^[A-Za-z0-9_-]{8,512}$/;

export interface Keyed {
  fetch: Fetch;
  WebSocket?: typeof WebSocket;
  XHR?: typeof XMLHttpRequest;
  /** Wall photos: with a stored key, fetch with the header and show a blob URL; without one, the plain src as before. */
  img(img: HTMLImageElement, url: string): void;
}

export function keyed(code: string, store: Store | null, fetch: Fetch, WS?: typeof WebSocket, XHR?: typeof XMLHttpRequest, blob?: (b: Blob) => string): Keyed {
  const base = `/api/pocket/${encodeURIComponent(code)}/`;
  // Chromium with third-party cookies blocked refuses a framed page's localStorage too: then the key lives in memory
  // and keeps the seat for this visit only (a reload asks for join or rejoin, as without the key).
  const mem = new Map<string, string>();
  const get = (k: keyof typeof SLOT): string | null => {
    let v: string | null = mem.get(k) ?? null;
    try {
      v = store?.getItem(SLOT[k] + code) ?? v;
    } catch {
      /* refused: memory */
    }
    return v && OK.test(v) ? v : null;
  };
  const set = (k: keyof typeof SLOT, v: string | null): void => {
    if (v && OK.test(v)) mem.set(k, v);
    else mem.delete(k);
    try {
      if (v && OK.test(v)) store?.setItem(SLOT[k] + code, v);
      else store?.removeItem(SLOT[k] + code);
    } catch {
      /* refused: memory */
    }
  };
  /** The route under this pocket's API, or null for anything else (another pocket, another origin). */
  const route = (url: string): string | null => {
    const u = url.startsWith('/') && !url.startsWith('//') ? url : null;
    return u && u.startsWith(base) ? u.slice(base.length).split(/[?#]/)[0] : null;
  };
  const host = (r: string) => r === 'host' || r.startsWith('host/');
  const headers = (r: string): Record<string, string> => {
    if (host(r)) {
      const k = get('host');
      return k ? { Authorization: `Bearer ${k}` } : {};
    }
    const k = get('guest');
    return k ? { 'X-Pocket-Key': k } : {};
  };

  const wrapped: Fetch = async (input, init) => {
    const r = route(input);
    if (r === null) return fetch(input, init);
    const h = new Headers(init?.headers);
    for (const [k, v] of Object.entries(headers(r))) if (!h.has(k)) h.set(k, v);
    const res = await fetch(input, { ...init, headers: h });
    const slot = host(r) ? 'host' : 'guest';
    if (r === 'join' || r === 'rejoin' || r === 'host/signin' || res.status === 401) {
      try {
        const j = (await res.clone().json()) as { session?: unknown; error?: unknown } | null;
        if (res.ok && typeof j?.session === 'string') set(r === 'host/signin' ? 'host' : 'guest', j.session);
        else if (res.status === 401 && j?.error === 'signed_out') set(slot, null);
      } catch {
        /* no JSON: nothing to keep */
      }
    }
    return res;
  };

  // The socket: a browser can't set headers here, so the key rides as a second subprotocol beside `kwnt-pocket`.
  // The box answers `kwnt-pocket` only. Without a stored key the socket opens exactly as before.
  const KWS = WS
    ? (class extends WS {
        constructor(url: string | URL, protocols?: string | string[]) {
          const s = String(url);
          const m = /^wss?:\/\/[^/]+(\/[^]*)$/.exec(s);
          const r = m ? route(m[1]) : null;
          const view = r !== null && /[?&]view=(host|screen)\b/.test(s);
          const k = r === null ? null : get(view ? 'host' : 'guest');
          super(url, k && protocols === undefined ? ['kwnt-pocket', `kwnt-key.${k}`] : protocols);
        }
      } as typeof WebSocket)
    : undefined;

  // Wall uploads go through XMLHttpRequest (progress); the header is added once the path is known.
  const KX = XHR
    ? (class extends XHR {
        open(method: string, url: string | URL, ...rest: unknown[]): void {
          (super.open as (...a: unknown[]) => void)(method, url, ...rest);
          const r = route(String(url));
          if (r !== null) for (const [k, v] of Object.entries(headers(r))) this.setRequestHeader(k, v);
        }
      } as typeof XMLHttpRequest)
    : undefined;

  const img = (el: HTMLImageElement, url: string): void => {
    const r = route(url);
    if (r === null || !blob || !Object.keys(headers(r)).length) {
      el.src = url;
      return;
    }
    void wrapped(url, { credentials: 'same-origin' })
      .then((res) => (res.ok ? res.blob() : null))
      .then((b) => {
        el.src = b ? blob(b) : url;
      })
      .catch(() => {
        el.src = url;
      });
  };

  return { fetch: wrapped, WebSocket: KWS, XHR: KX, img };
}
