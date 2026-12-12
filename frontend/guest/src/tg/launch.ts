// tg-mini-app (santa.kwant.si as a Telegram Mini App): the only Telegram code in the first load. It answers one
// question, "did Telegram launch this page?", so main.ts can fetch the bridge (./bridge.ts, its own chunk) only then.
// Outside Telegram nothing else runs and nothing else loads. The launch params are the ones Telegram's own
// telegram-web-app.js reads: `tgWebApp*` in location.hash, `tgWebAppStartParam` in the query; after an in-page move the
// hash is gone, so the bridge keeps what it needs in sessionStorage under TG_KEY (never the raw tgWebAppData).
export const TG_KEY = 'kw-tg';

export interface LaunchWindow {
  location: { hash: string; search: string };
  sessionStorage?: { getItem(k: string): string | null } | null;
}

export function tgLaunched(w: LaunchWindow): boolean {
  if (/(?:^#|[&?])tgWebApp/.test(w.location.hash) || /[?&]tgWebAppStartParam=/.test(w.location.search)) return true;
  try {
    return !!w.sessionStorage?.getItem(TG_KEY);
  } catch {
    return false;
  }
}

/** What the bridge hands the pages: the name to prefill, and Telegram's share picker (only inside Telegram). */
export interface Tg {
  /** user.first_name from tgWebAppData, at most 20 characters; the guest can change it. */
  name?: string;
  /** Opens a t.me path (`/share/url?...`) with web_app_open_tg_link. */
  open: (pathFull: string) => void;
  /** The share picker's path for a join link (t.me/<bot>?startapp=<code>), or undefined when bot or code isn't valid. */
  invite: (bot: string, joinUrl: string, title: string) => string | undefined;
}
