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
  /** The share picker's path for a join link, or undefined when bot or link isn't valid. The shared @kwantAppsBot gets a
   * k1 start param (host + code), a box's own bot the bare code. */
  invite: (bot: string, joinUrl: string, title: string) => string | undefined;
  /** pocket-telegram: the button for this page's own invite (`/info.telegram.link`), sending `text`, then TG_TAIL (bridge.ts), with the link.
   * Until /info has answered it is an empty, hidden slot that fills itself; without a link it stays empty. */
  send: (text: string, opts?: SendOpts) => HTMLElement;
}

/** How the invite button looks: `label` (default "Send in Telegram"), and `quiet` (a ghost button) on a page whose own
 * action is already the filled one (Mira's design check, pocket-telegram/design/design.md, fixes 1 and 2). */
export interface SendOpts {
  quiet?: boolean;
  label?: string;
}

/** The last line of every invite text. Telegram puts the link and the text in one message in an order we don't
 * control, so no text says "below" or "here" (design check, fix 4). "No sign-up" is true: a PIN is not an account. */

/** What main.ts hands the bridge from the page's public `/info` (Lin's `telegram: {bot, link}`), when it answers. */
export type TgInfo = Promise<unknown>;
