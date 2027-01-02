// a-bots-website-can-be-looked-at: a web page a bot shared, looked at inside kwant. The rule that keeps such a page
// harmless (no scripts, nothing from outside, no way to reach kwant) comes with the server's answer, so the app asks
// for that answer first and shows the page only when the rule is on it.
import { type AttachmentRef, isInlineImage, isVideo } from './attachments';
import { UNKNOWN_BOT_LABEL } from './sharedFiles';
import { routeMissing } from './spaceDocs';

/** By its name: the server stores these files as plain text. A picture or a video stays one, whatever it is called. */
export const isWebPage = (file: Pick<AttachmentRef, 'name' | 'mime'>): boolean => /\.html?$/i.test(file.name) && !isInlineImage(file.mime) && !isVideo(file.mime);

/** The page with its rule. Only for the window's frame: everything else uses `attachmentUrl`. */
export const pageUrl = (id: string) => `/api/attachments/${encodeURIComponent(id)}/page`;

/** The bot that shared a page, with what its creature is drawn from. */
export interface PageSharer {
  name: string;
  role?: string;
  kwantId?: string;
}

/**
 * ready: it may go in the frame. gone: the file isn't there. older: this server can't show pages yet. no-frame: the
 * server can't tell a frame from a tab here, so it gives the page to neither.
 */
export type PageLook = 'ready' | 'gone' | 'older' | 'no-frame';

/** Whether the rule begins with a `sandbox` that allows nothing. One that allows something (`allow-scripts`) doesn't count. */
export const lockedDown = (rule: string | null): boolean => /^\s*sandbox\s*(;|$)/i.test(rule ?? '');

/**
 * Asks what the server would answer for the page, without loading it. An older server answers a route it doesn't know
 * with a 404 of no words or with kwant's own page: neither may go in the frame. Any other answer throws.
 */
export async function lookAtPage(id: string, send: typeof fetch = fetch): Promise<PageLook> {
  // No redirect: the rule has to be on this very address, the one the frame will load.
  const ask = (method: 'HEAD' | 'GET') => send(pageUrl(id), { method, cache: 'no-store', redirect: 'error' });
  const r = await ask('HEAD');
  if (r.status === 200) return lockedDown(r.headers.get('content-security-policy')) ? 'ready' : 'older';
  // The browser didn't say what it wants the page for (`Sec-Fetch-Dest`): none does over plain http from another machine.
  if (r.status === 409) return 'no-frame';
  // The answer to HEAD has no text, and the text is what tells a missing file from a missing route.
  const missing = r.status === 404 ? await ask('GET') : r;
  if (await routeMissing(missing)) return 'older';
  if (missing.status === 404) return 'gone';
  throw new Error(`The page answered ${missing.status}`);
}

const unknown = (bot: string) => bot === UNKNOWN_BOT_LABEL;
export const PAGE_COPY = {
  title: (bot: string) => `${bot} shared this page`,
  notKwant: 'It isn’t part of kwant, even if it looks like it.',
  frame: (bot: string) => `Page shared by ${unknown(bot) ? 'a bot' : bot}, not part of kwant`,
  off: 'Buttons, outside links and online pictures are off here. If it looks empty or broken, download it and open it in a browser.',
  linkOut: 'That link leads out of this page, so it didn’t open.',
  opening: 'Opening the page…',
  gone: 'This page isn’t on the server any more',
  askAgain: (bot: string) => `Ask ${unknown(bot) ? 'the bot' : bot} to share it again.`,
  failed: 'Couldn’t open this page',
  older: 'Pages open here after the next update',
  olderLine: 'Until then, download it and open it in a browser.',
  // On a safe address it is the browser that is too old to say it (Safari before 16.4), and the address is fine.
  noFrame: (safeAddress: boolean) => (safeAddress ? 'This browser can’t open pages here' : 'Pages can’t open at this address'),
  noFrameLine: (safeAddress: boolean) => (safeAddress ? 'Download the page, then open the file.' : 'That needs an https address, or the computer kwant runs on. You can still download the page and open it in a browser.'),
};
