// Entry for /p/<code>. Reads the optional v1 state the server put in the page, picks the screens by the pocket's kit
// (Secret Santa, gather, the Wall, the front desk, the queue and Split costs load their own chunks; everything else is the quiz, exactly as before), then joins the live pocket.
import './guest.css';
import { codeFrom, Env } from './api';
import { GuestApp } from './app';
import { isGone, renderGone } from './gone';
import { hostKey, remoteToken } from './remote/link';
import { screenToken } from './screen/link';
import { tgLaunched, Tg } from './tg/launch';

function boot(): unknown {
  const el = document.getElementById('pocket-boot');
  if (!el?.textContent) return null;
  try {
    return JSON.parse(el.textContent);
  } catch {
    return null;
  }
}

const kitOf = (json: unknown): string => {
  const p = json && typeof json === 'object' ? (json as { pocket?: { kit?: unknown } }).pocket : undefined;
  return typeof p?.kit === 'string' ? p.kit : '';
};

const root = document.getElementById('app')!;
const w = window;
const env: Env & { now: () => number; setInterval: (f: () => void, ms: number) => number; clearInterval: (id: number) => void } = {
  fetch: w.fetch.bind(w),
  WebSocket: w.WebSocket,
  setTimeout: (f, ms) => w.setTimeout(f, ms),
  clearTimeout: (id) => w.clearTimeout(id),
  setInterval: (f, ms) => w.setInterval(f, ms),
  clearInterval: (id) => w.clearInterval(id),
  now: () => Date.now(),
  location: w.location,
};
const code = codeFrom(w.location.pathname);

// Before anything else (pa5b): a #screen=<token> link is read and wiped from the address bar here.
const screen = screenToken(w, code);
// The same for the host remote (pa4b): #remote=<token>, read and wiped before any request.
const remote = screen === undefined ? remoteToken(w, code) : undefined;
// santa-public v2: the Secret Santa organizer link (#host=<key>), read and wiped the same way.
const host = screen === undefined && remote === undefined ? hostKey(w, code) : undefined;

/** The boot JSON names the kit. Without one (an old box), the public `info` does; if that fails too, the quiz. */
async function kit(b: unknown): Promise<string> {
  if (b) return kitOf(b);
  try {
    const r = await w.fetch(`/api/pocket/${encodeURIComponent(code)}/info`, { credentials: 'same-origin', cache: 'no-store' });
    return r.ok ? kitOf(await r.json()) : '';
  } catch {
    return '';
  }
}

function store() {
  try {
    return w.localStorage;
  } catch {
    return null;
  }
}

async function main(): Promise<void> {
  const b = boot();
  // santa-gone-page: the pocket was deleted, expired or never existed. One static screen; nothing to ask or listen for.
  if (isGone(b)) return renderGone(root);
  // tg-mini-app: only when Telegram launched this page does its bridge chunk load (tg/bridge.ts); a start param for
  // another pocket on this box (a code, or pocket-telegram's k1) moves the tab there first. Outside Telegram `tg` stays undefined and nothing else changes.
  let tg: Tg | undefined;
  if (tgLaunched(w)) {
    try {
      // pocket-telegram: the page's own Telegram invite link is on the public `info` (Lin: `telegram: {bot, link}`). Asked
      // once here, only inside Telegram, in parallel with the app; the bridge fills Send in Telegram when it answers.
      const info = w
        .fetch(`/api/pocket/${encodeURIComponent(code)}/info`, { credentials: 'same-origin', cache: 'no-store' })
        .then((r) => (r.ok ? r.json() : null));
      info.catch(() => undefined);
      const t = (await import('./tg/bridge')).startTelegram(w as never, code, info);
      if (t.routed) return;
      tg = t;
    } catch {
      tg = undefined;
    }
  }
  // pocket-telegram relay: framed (kwant.si/tg/ or Telegram Web), the box's cookie may be blocked as third-party, so
  // join's `session` key is kept and sent instead (tg/key.ts). A top-level page keeps its first-party cookie and loads nothing.
  let XHR: typeof XMLHttpRequest = w.XMLHttpRequest;
  if (w.parent !== w) {
    try {
      const k = (await import('./tg/key')).keyed(code, store(), env.fetch as never, w.WebSocket, w.XMLHttpRequest, (b) => URL.createObjectURL(b));
      env.fetch = k.fetch as typeof fetch;
      env.WebSocket = k.WebSocket;
      env.img = k.img;
      XHR = k.XHR ?? XHR;
    } catch {
      /* the chunk failed: the cookie alone, as before */
    }
  }
  let app: { start(boot: unknown): Promise<void>; wake(): void };
  if (screen !== undefined) {
    const still = w.matchMedia?.('(prefers-reduced-motion: reduce)');
    const tvEnv = { ...env, origin: w.location.origin, still: () => !!still?.matches };
    // pa14: a Wall's big screen is the photo slideshow, its own chunk; every other kit keeps the quiz screen.
    const tk = await kit(b);
    const tv =
      tk === 'made'
        ? new (await import('./made/made')).MadeApp(root, env, code, 'screen', screen || undefined)
        : tk === 'wall'
        ? new (await import('./wall/screen-wall')).WallTV(root, tvEnv, code, screen || undefined)
        : tk === 'queue'
          ? new (await import('./queue/screen-queue')).QueueTV(root, tvEnv, code, screen || undefined)
          : new (await import('./screen/screen')).ScreenApp(root, tvEnv, code, screen || undefined);
    const fit = () => tv.fit(w.innerWidth, w.innerHeight);
    fit();
    w.addEventListener('resize', fit);
    app = tv;
  } else if (remote !== undefined && kitOf(b) === 'made') {
    // pa12 P2: a made pocket's remote draws the spec's blocks with the host's buttons (the boot names the kit; no extra fetch).
    app = new (await import('./made/made')).MadeApp(root, { ...env, tg }, code, 'remote', remote || undefined);
  } else {
    // F4: the kit is asked once (with no boot, one `info` fetch), then the remote links and the kit pages follow from it.
    const k = await kit(b);
    if (remote !== undefined && k === 'santa') {
      // santa-public v2: a Secret Santa's host remote link is the organizer page, not the quiz remote.
      const { SantaHost } = await import('./santa-remote/remote');
      app = new SantaHost(root, { ...env, tg }, code, remote || undefined, 'token');
    } else if (k === 'wishlist') {
      // F4: the wishlist's guest page, or with #host= (or a one-time #remote=) the owner's page; claim tokens live in this phone's storage.
      app = (await import('./wishlist/wishlist')).wishlist(root, { ...env, store: store(), tg }, code, host, remote);
    } else if (remote !== undefined) {
      const { RemoteApp } = await import('./remote/remote');
      app = new RemoteApp(root, { ...env, tg }, code, remote || undefined);
    } else if (k === 'santa' && host !== undefined) {
      const { SantaHost } = await import('./santa-remote/remote');
      app = new SantaHost(root, { ...env, tg }, code, host || undefined);
    } else if (k === 'santa') {
      const { SantaApp } = await import('./santa/santa');
      app = new SantaApp(root, { ...env, store: store(), tg }, code);
    } else if (k === 'wall') {
      const { WallApp } = await import('./wall/wall');
      const blobs = { create: (f: Blob) => URL.createObjectURL(f), revoke: (u: string) => URL.revokeObjectURL(u) };
      app = new WallApp(root, { ...env, XHR, blobs, tg }, code);
    } else if (k === 'gather') {
      const { GatherApp } = await import('./gather/app');
      app = new GatherApp(root, { ...env, store: store(), random: (b: Uint8Array<ArrayBuffer>) => w.crypto.getRandomValues(b), tg }, code);
    } else if (k === 'desk') {
      const { DeskApp } = await import('./desk/desk');
      app = new DeskApp(root, { ...env, store: store(), card: () => import('./desk/card'), tg }, code);
    } else if (k === 'queue') {
      // pa11b: the Queue ticket's own chunk; the buzz panel reads this window (vibrate, sound, wake lock).
      const { QueueApp } = await import('./queue/queue');
      const still = w.matchMedia?.('(prefers-reduced-motion: reduce)');
      app = new QueueApp(root, { ...env, still: () => !!still?.matches, buzz: w as never, tg }, code);
    } else if (k === 'split') {
      // Split costs: the trip's own chunk; the kept cost and the seen notices live in this phone's storage.
      const { SplitApp } = await import('./split/split');
      app = new SplitApp(root, { ...env, store: store(), tg }, code);
    } else if (k === 'made') {
      // pa12 P2: "Make your own" apps drawn from ready-made blocks; only a box with pocket_make on serves this kit.
      app = new (await import('./made/made')).MadeApp(root, { ...env, tg }, code, 'phone');
    } else app = new GuestApp(root, { ...env, tg }, code);
  }
  void app.start(b);
  // A socket can die quietly while the phone sleeps or switches network: ask the box again on wake, online and restore.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') app.wake();
  });
  w.addEventListener('online', () => app.wake());
  w.addEventListener('pageshow', (e) => {
    if (e.persisted) app.wake();
  });
}

void main();
