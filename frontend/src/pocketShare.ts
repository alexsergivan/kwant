// kg1b pocket-share-sheet (autonomy/kwant-guide/design.md §B.4, b07/b08): the pure parts of the Share sheet and the
// guest preview. Which link the sheet shows, the invite message and its 300-character cap, the first-run timer line,
// and the guest page's join wording per kit. No server change: everything here is read from what the app has.

import type { PocketJoin } from './pocketApi';
import type { PocketJoinInfo } from './smartResults';

/** R#10: an invite message is at most 300 characters. */
export const INVITE_MAX = 300;
/** The Copied / Couldn't copy chip stays this long (design.md §B.4). */
export const COPIED_MS = 1500;

/** The join facts the sheet reads: the box's own (PocketJoin) or the chat card's (PocketJoinInfo). */
export type ShareJoin = Pick<PocketJoin, 'anywhere_url' | 'wifi_url'> & {
  mode?: PocketJoin['mode'] | PocketJoinInfo['mode'];
  wifi_note?: string | null;
  /** pocket-telegram: the guest link that opens in Telegram (a t.me Mini App link). Absent from boxes before 0.12.5. */
  telegram_url?: string | null;
  /** False: this pocket can't use a quick tunnel (Santa, Queue need an address that stays). */
  quick_tunnel?: boolean;
  tunnel?: { state: 'off' | 'starting' | 'on' | 'failed'; note: string | null; url?: string | null };
};

/**
 * The link an invite carries: the from-anywhere address first (it opens on any phone), then the Wi-Fi one. Null
 * when the box has neither (a 127.0.0.1 box with no tunnel): the sheet shows NoLinkYet, never a link phones can't open.
 */
export function shareUrl(join: ShareJoin | null | undefined): string | null {
  if (!join) return null;
  const ok = (u: string | null | undefined) => (typeof u === 'string' && /^https?:\/\//i.test(u) ? u : null);
  return ok(join.anywhere_url) ?? ok(join.wifi_url);
}

/** NoLinkYet's mode for a join with no link: the box's own mode ("none" reads as Wi-Fi, the first one it tries). */
export const noLinkMode = (join: ShareJoin | null | undefined): 'wifi' | 'anywhere' => (join?.mode === 'anywhere' ? 'anywhere' : 'wifi');

/** "Fri 6 PM" for an opening time in the next week, "Dec 24, 6 PM" further out; null for no or a bad time. */
export function inviteWhen(iso: string | null | undefined, now: Date = new Date(), lang?: string): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime()) || d.getTime() < now.getTime()) return null;
  const soon = d.getTime() - now.getTime() < 6 * 24 * 3600 * 1000;
  const time = new Intl.DateTimeFormat(lang || 'en-US', { hour: 'numeric', minute: d.getMinutes() ? '2-digit' : undefined }).format(d);
  const day = new Intl.DateTimeFormat(lang || 'en-US', soon ? { weekday: 'short' } : { month: 'short', day: 'numeric' }).format(d);
  return soon ? `${day} ${time}` : `${day}, ${time}`;
}

/** The day and time from a chat card's "Fri, Nov 27 · 8:00 PM · 4 rounds · …" line; null when it doesn't start so. */
export function cardWhen(line: string | null | undefined): string | null {
  if (!line) return null;
  const [day, time] = line.split(' · ');
  if (!day || day.length > 24) return null;
  return time && /^\d{1,2}(:\d{2})?\s?(AM|PM)$/i.test(time.trim()) ? `${day.trim()}, ${time.trim()}` : null;
}

/**
 * The first `n` UTF-16 units of `s`, never ending on half of an emoji (a lone high surrogate), so the result always
 * goes through encodeURIComponent. Counts stay in UTF-16 units, as the 300 cap and the textarea count them.
 */
export function cutUnits(s: string, n: number): string {
  if (n <= 0) return '';
  if (s.length <= n) return s;
  const c = s.charCodeAt(n - 1);
  return s.slice(0, c >= 0xd800 && c <= 0xdbff ? n - 1 : n);
}

/** encodeURIComponent that never throws: a lone half of an emoji becomes U+FFFD instead of a URIError mid-render. */
export const encodeSafe = (s: string): string =>
  encodeURIComponent(s.replace(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g, '\uFFFD'));

/**
 * The prefilled invite: one plain line and the link (b08). The link is never cut: a long name is shortened instead,
 * so the whole message fits in 300 characters.
 */
export function inviteMessage(title: string, url: string, when?: string | null): string {
  const tail = `\nScan the QR or open:\n${url}`;
  const whenPart = when ? `, ${when}` : '';
  const room = INVITE_MAX - tail.length - 'Join !'.length - whenPart.length;
  let name = title.trim() || 'my pocket app';
  if (room <= 1) return clampInvite(`Join!${tail}`);
  if (name.length > room) name = `${cutUnits(name, Math.max(1, room - 1)).trimEnd()}…`;
  return clampInvite(`Join ${name}${whenPart}!${tail}`);
}

/** The cap, counted the way the counter shows it (UTF-16 units, as the textarea's maxLength counts). */
export const clampInvite = (text: string): string => (text.length > INVITE_MAX ? cutUnits(text, INVITE_MAX) : text);

/** "123 / 300 characters" */
export const inviteCount = (text: string): string => `${text.length} / ${INVITE_MAX} characters`;

/** Web Share is there (same check as PocketGather's nudges). */
export const canWebShare = (): boolean => typeof navigator !== 'undefined' && typeof navigator.share === 'function';

// ---------------------------------------------------------------------------------------------------------------
// The first-run timer: "Step 3 of 3 · 41 seconds so far", timed from the gallery's Make it tap. Shown once, as a
// goal check, never a nag; with no known start time the line is dropped, never guessed.

const TIMED_KEY = 'kw.pocketShare.timed';

function store(): Storage | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

/** Whether the timer line was shown before on this browser. */
export const timerShown = (): boolean => store()?.getItem(TIMED_KEY) === '1';
/** Remember that it was shown, so later shares don't count. */
export const markTimerShown = (): void => {
  try {
    store()?.setItem(TIMED_KEY, '1');
  } catch {
    /* private mode: it may show again, which is harmless */
  }
};

/** "Step 3 of 3 · 41 seconds so far", or null with no start time (or a start time in the future: a clock change). */
export function stepLine(startedAt: number | null | undefined, now: number = Date.now()): string | null {
  if (typeof startedAt !== 'number' || !Number.isFinite(startedAt) || startedAt > now) return null;
  const s = Math.max(1, Math.round((now - startedAt) / 1000));
  return `Step 3 of 3 · ${s} ${s === 1 ? 'second' : 'seconds'} so far`;
}

// ---------------------------------------------------------------------------------------------------------------
// Try as a guest (b07): the guest page's first screen, words as the guest page says them (frontend/guest/src).

export interface GuestFirstScreen {
  /** "Join the quiz" (the guest page's own submit label for the kit). */
  button: string;
  /** "Pick your creature" / "Pick your look"; null when the kit's first screen has no creature grid. */
  pick: string | null;
  /** Whether the first screen asks for a name. */
  name: boolean;
}

const FIRST: Record<string, GuestFirstScreen> = {
  quiz: { button: 'Join the quiz', pick: 'Pick your creature', name: true }, // app.ts join()
  santa: { button: 'Join the draw', pick: 'Pick your creature', name: true }, // santa/app.ts G1
  split: { button: 'Join the trip', pick: 'Pick your look', name: true }, // split/app.ts
  wall: { button: 'Just look at the wall', pick: null, name: true }, // wall/app.ts
  gather: { button: 'Send', pick: null, name: true }, // gather/app.ts
  desk: { button: 'Start chatting', pick: null, name: true }, // desk/app.ts G1
  queue: { button: 'Take a ticket', pick: null, name: false }, // queue/app.ts
  made: { button: 'Join', pick: null, name: true }, // made/app.ts
};

/** The first screen for a kit; an unknown kit gets the plain one (a name and Join). */
export const guestFirstScreen = (kit: string): GuestFirstScreen => FIRST[kit] ?? { button: 'Join', pick: null, name: true };

/** The preview bar's words (brief: "Guest preview · nothing you do here counts"). */
export const GUEST_BAR_TITLE = 'Guest preview';
export const GUEST_BAR_LINE = 'Only you see this. Nothing you do here counts.';

// ---------------------------------------------------------------------------------------------------------------
// pocket-telegram (spec.md "Pixel"; design.md item 1): Open in Telegram and Send in Telegram in the Share sheet and
// on kit cards. The box gives `join.telegram_url` (its own bot, or kwant's shared @kwantAppsBot); Open goes to it
// directly, Send opens Telegram's chat picker with the invite and it.

/** kwant's one shared bot (src/pocket/address.rs SHARED_TELEGRAM_BOT). */
export const SHARED_TELEGRAM_BOT = 'kwantAppsBot';

const TME = /^https:\/\/t\.me\/([A-Za-z][A-Za-z0-9_]{3,31})\?startapp=[A-Za-z0-9_-]{1,512}$/;

/** The join's Telegram link when it's a plain t.me Mini App link (never a #host= organizer link), else null. */
export function telegramLink(join: ShareJoin | null | undefined): string | null {
  const u = join?.telegram_url;
  return typeof u === 'string' && TME.test(u) ? u : null;
}

/** The box's own bot named in a Telegram link; null for kwant's shared bot or no link. */
export function telegramOwnBot(link: string | null | undefined): string | null {
  const m = typeof link === 'string' ? TME.exec(link) : null;
  return m && m[1].toLowerCase() !== SHARED_TELEGRAM_BOT.toLowerCase() ? m[1] : null;
}

/**
 * telegram-open-direct: Open in Telegram, the first Telegram action. It opens the join's own t.me Mini App link, so
 * the app opens inside the person's own Telegram (no chat picker, no draft).
 */
export const telegramOpenLine = (ownBot: string | null): string =>
  ownBot ? `Opens in @${ownBot} in your Telegram.` : 'Opens in your Telegram, the way friends see it.';

/** Send in Telegram's sub-line (telegram-open-direct design.md Copy). */
export const telegramRowLine = (ownBot: string | null): string =>
  ownBot ? `Pick a chat. Friends join in @${ownBot}, name filled in.` : 'Pick a chat. Friends join right in Telegram, name filled in.';

/**
 * The Telegram invite sentence per kit (telegram-open-direct design.md "Telegram invite"). Telegram words: no "on your
 * phone", no QR, no web link; Telegram's own link follows on its own line. `{when}` only when there is one.
 */
const TG_INVITE: Record<string, (name: string | null, when: string | null) => string> = {
  split: (n) => `You're invited to split costs${n ? ` for ${n}` : ''}. Tap the link to open it right in Telegram, pick your name and a 4-digit PIN, then add what you paid:`,
  santa: (n, w) => `You're invited to ${n ?? 'my pocket app'}${w ? ` (${w})` : ''}. Tap the link to open it right in Telegram, then pick a creature and a 4-digit PIN:`,
  gather: (n) => `${n ?? 'my pocket app'}: tap the link to answer right in Telegram. No sign-up.`,
  quiz: (n, w) => `Join ${n ?? 'my pocket app'}${w ? `, ${w}` : ''}! Tap the link to play right in Telegram, no sign-up.`,
  wall: (n, w) => `Join ${n ?? 'my pocket app'}${w ? `, ${w}` : ''}! Tap the link to add your photos right in Telegram, no sign-up.`,
  queue: (n, w) => `Join ${n ?? 'my pocket app'}${w ? `, ${w}` : ''}! Tap the link to take a number right in Telegram, no sign-up.`,
  desk: (n) => `Questions about ${n ?? 'my pocket app'}? Tap the link to ask right in Telegram, no sign-up.`,
  made: (n, w) => `Join ${n ?? 'my pocket app'}${w ? `, ${w}` : ''}! Tap the link to open it right in Telegram, no sign-up.`,
};

/**
 * The kit's Telegram sentence for `link`, so that sentence, a new line and the link stay within INVITE_MAX. A long
 * name is shortened with "…" (as inviteMessage does); the link is never cut, and with no room at all it goes alone ("").
 */
export function telegramInvite(kit: string, title: string, when: string | null | undefined, link: string): string {
  const make = TG_INVITE[kit] ?? TG_INVITE.made;
  const w = when?.trim() || null;
  const name = title.trim() || null;
  const room = INVITE_MAX - link.length - 1;
  const full = make(name, w);
  if (full.length <= room) return full;
  const bare = make('\u0000', w).length - 1; // everything but the name (a stand-in, so Split keeps its " for ")
  const left = room - bare;
  if (!name || left < 2) return '';
  return make(`${cutUnits(name, left - 1).trimEnd()}…`, w);
}

/**
 * The invite for Telegram's picker: the sheet's message with its own link taken out, because Telegram gets its own
 * Telegram link at the end. The default "Scan the QR or open:" line goes with it (it would point at nothing).
 */
export function telegramText(message: string, url: string | null): string {
  let t = url ? message.split(url).join('') : message;
  t = t.replace(/[ \t]+$/gm, '').replace(/\n*Scan the QR or open:\s*$/, '');
  // A card invite that ended "…add what you paid: <link>" keeps no dangling colon once the link is out.
  return t.trim().replace(/\s*:$/, '').trim();
}

/**
 * The whole Telegram draft: the sentence first, the Telegram link last on its own line. A sentence that ends in a
 * colon ("…add what you paid:") keeps it, since the link follows.
 */
export const telegramMessage = (link: string, text: string): string => (text.trim() ? `${text.trim()}\n${link}` : link);

/**
 * https://t.me/share/url?url=<whole draft>. Telegram builds the draft as `url`, a new line, then `text` (Android
 * LaunchActivity, Web K processShareLink, Web A formatShareText, Desktop MainWidget::shareUrl), and none of them
 * checks that `url` is a link. So the whole message goes in `url` with no `text`, and the link really comes last.
 */
export const telegramShareHref = (link: string, text: string): string =>
  `https://t.me/share/url?url=${encodeSafe(telegramMessage(link, text))}`;

/**
 * What the sheet shows for Telegram (design.md item 1, "When it shows"):
 * - `row`: there is a Telegram link.
 * - `wifi`: Wi-Fi only, and a quick tunnel would fix it (one button: Turn on join from anywhere).
 * - `stays`: Wi-Fi only, and the kit needs an address that stays (a sentence, no button).
 * - null: nothing (a box that doesn't know Telegram yet, Open in Telegram off, a from-anywhere link with no
 *   Telegram link, or no link at all).
 */
export type TelegramPlace = 'row' | 'wifi' | 'stays' | null;
export function telegramPlace(join: ShareJoin | null | undefined, telegramOn: boolean): TelegramPlace {
  if (!join) return null;
  if (telegramLink(join)) return 'row';
  // Only a box that sends the field knows Telegram (0.12.5+); before that the sheet stays as it was.
  if (!('telegram_url' in join) || !telegramOn) return null;
  const http = (u: string | null | undefined) => typeof u === 'string' && /^https?:\/\//i.test(u);
  if (http(join.anywhere_url) || !http(join.wifi_url)) return null;
  return join.quick_tunnel === false ? 'stays' : 'wifi';
}

export const TELEGRAM_WIFI_WHY = 'Telegram needs a link that works away from your Wi-Fi.';
export const TELEGRAM_STAYS_WHY =
  'Telegram needs an address that stays: your own https address or Tailscale Funnel. Set it on the app’s card in your chat.';
/**
 * The stays sentence on a kit's own card: the same words without "Set it on the app's card in your chat", because
 * the reader is on that card and the Tailscale Funnel steps sit right above it.
 */
export const TELEGRAM_STAYS_WHY_CARD = TELEGRAM_STAYS_WHY.replace(/\s*Set it on the app’s card in your chat\.$/, '');
export const TELEGRAM_STARTING = 'Making a link that works from anywhere. This takes a few seconds.';
export const TELEGRAM_FAILED = 'Couldn’t turn on join from anywhere.';

// ---------------------------------------------------------------------------------------------------------------
// pocket-whatsapp (pocket-whatsapp/research.md option A): Send in WhatsApp. WhatsApp has no Mini Apps, so the row
// opens WhatsApp's chat picker with the invite; the pocket then opens in the friend's browser.

/** The link a WhatsApp invite carries: the from-anywhere https address only. Null for Wi-Fi only (friends away can't open it). */
export function whatsappUrl(join: ShareJoin | null | undefined): string | null {
  const u = join?.anywhere_url;
  return typeof u === 'string' && /^https:\/\/\S+$/i.test(u) ? u : null;
}

/**
 * The WhatsApp invite: the sheet's or card's own message (minus the default "Scan the QR or open:" line) when it
 * already carries the whole link within 300 characters, else the default invite (a long name is shortened, never the link). The link is never cut: if even
 * "Join!" plus the link won't fit, the message is the link alone.
 */
export function whatsappText(message: string, url: string, title: string, when?: string | null): string {
  const m = dropQrLine(message.trim());
  if (m.includes(url) && m.length <= INVITE_MAX) return m;
  const t = dropQrLine(inviteMessage(title, url, when));
  return t.includes(url) ? t : url;
}

/** A chat has no QR to scan: the default "Scan the QR or open:" line goes, the link stays on its own line (Mira). */
const dropQrLine = (text: string): string => text.replace(/\n*[ \t]*Scan the QR or open:[ \t]*\n/, '\n');

/** https://wa.me/?text=<invite>: WhatsApp's own share link (phone, WhatsApp Web and Desktop); the person picks the chat. */
export const whatsappHref = (text: string): string => `https://wa.me/?text=${encodeSafe(text)}`;

export const WHATSAPP_ROW_LINE = 'Pick a chat. Friends open it in their phone’s browser.';

// ---------------------------------------------------------------------------------------------------------------
// Settings › Pocket apps › Open in Telegram (design.md item 2).

/** `pocket_telegram` as the switch shows it: anything but "off" is on (the server's default is on). */
export const telegramSettingOn = (stored: string | null | undefined): boolean => (stored ?? '').trim().toLowerCase() !== 'off';

/** The saved own bot from `pocket_telegram_bot` ("off" or empty means none). */
export const savedOwnBot = (stored: string | null | undefined): string | null => {
  const v = (stored ?? '').trim();
  return v && v.toLowerCase() !== 'off' ? v.replace(/^@/, '') : null;
};

/** The typed username, cleaned: a leading "@" or "t.me/" (with or without https://) goes. Null when it isn't a bot name. */
export function cleanBotName(raw: string): string | null {
  const v = raw
    .trim()
    .replace(/^(https?:\/\/)?t\.me\//i, '')
    .replace(/^@/, '')
    .replace(/\/+$/, '');
  // The server's own rule (src/pocket/mod.rs telegram_bot_name): 5-32 characters, a letter first, ends in bot or Bot.
  return /^[A-Za-z][A-Za-z0-9_]{1,28}(bot|Bot)$/.test(v) ? v : null;
}

export const TELEGRAM_HINT_ON =
  'Pocket apps with a from-anywhere link get Open in Telegram. Friends open them inside Telegram with their name filled in, no sign-up.';
export const TELEGRAM_HINT_OFF = 'Off: no Telegram links. Pocket apps still open in any browser.';
export const OWN_BOT_HELP =
  'For a business that wants its own name in Telegram. Make a bot with @BotFather and set its Main Mini App to the address below. Leave it empty to use kwant’s shared bot, @kwantAppsBot.';
export const OWN_BOT_BAD = 'That isn’t a bot username. Use 5–32 letters, digits or _, ending in “bot”, like yourshop_bot.';
export const OWN_BOT_NO_ADDRESS = 'Needs your own https address or Tailscale Funnel.';
export const ownBotSaved = (bot: string): string => `Saved. New Telegram links open in @${bot}.`;

/** The Main Mini App address for an own bot: the box's stable https address + /tg/; null without one. */
export const miniAppAddress = (publicUrl: string | null | undefined): string | null => {
  const v = (publicUrl ?? '').trim().replace(/\/+$/, '');
  return /^https:\/\/[^/\s]+$/i.test(v) ? `${v}/tg/` : null;
};
