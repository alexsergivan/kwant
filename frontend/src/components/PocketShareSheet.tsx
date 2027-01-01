// kg1b pocket-share-sheet (autonomy/kwant-guide/design.md §B.4, shots b08 and b07; autonomy/pocket-share-sheet/brief.md).
// The Share sheet: the QR, the link with Copy link, an editable invite message (300 characters, with a counter),
// Share… where Web Share is there and Copy invite message. Try as a guest: the guest page's first screen as a
// read-only render in a phone frame (desktop) or full screen (phone). Nothing in it can be submitted: the real guest
// page can't be framed (the guest port answers frame-ancestors 'none' and X-Frame-Options DENY), and the box has no
// preview session that doesn't count, so this draws the page here, every control disabled, inside an inert layer.

import React, { useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { AlertCircle, AlertTriangle, Check, Copy, ExternalLink, Eye, Forward, Globe, Loader2, LoaderCircle, MessageCircle, Send, Share2, X } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { useEscapeLayer } from '../escape';
import { usePhoneLayout } from '../usePhoneLayout';
import { PocketApiError, pocketApi } from '../pocketApi';
import { galleryKit } from '../pocketGallery';
import { LinkField, NoLinkYet, Qr } from './results/pocketParts';
import {
  COPIED_MS,
  GUEST_BAR_LINE,
  GUEST_BAR_TITLE,
  INVITE_MAX,
  canWebShare,
  clampInvite,
  guestFirstScreen,
  inviteCount,
  inviteMessage,
  inviteWhen,
  markTimerShown,
  noLinkMode,
  shareUrl,
  stepLine,
  type ShareJoin,
  TELEGRAM_FAILED,
  TELEGRAM_STARTING,
  TELEGRAM_STAYS_WHY,
  TELEGRAM_STAYS_WHY_CARD,
  TELEGRAM_WIFI_WHY,
  telegramLink,
  telegramOpenLine,
  telegramOwnBot,
  telegramPlace,
  telegramRowLine,
  telegramSettingOn,
  telegramInvite,
  telegramShareHref,
  telegramText,
  timerShown,
  WHATSAPP_ROW_LINE,
  whatsappHref,
  whatsappText,
  whatsappUrl,
} from '../pocketShare';
import { copyText } from '../copyText';
import { useSheetSlide } from '../useSheetSlide';
import { SheetHandle } from './SheetHandle';

/** What both layers need to know about a pocket. `join` when the caller has it (the chat card's live read). */
export interface SharePocket {
  code: string;
  title: string;
  kit: string;
  opens_at?: string | null;
  /** The card's own "Fri 7:30 PM", when it has one; else it's worked out from `opens_at`. */
  when?: string | null;
  join?: ShareJoin | null;
  /**
   * false when the caller knows there's no box yet (quiz-share-reads-draft: a Ready quiz before pocket_open, whose
   * code is the draft's own `qd_…` id, see the card's hasBox): nothing is read and the sheet says when the link comes.
   */
  box?: boolean;
}

const reduceMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

const btnBase =
  'inline-flex items-center justify-center gap-1.5 rounded-xl font-semibold transition-colors active:translate-y-px motion-reduce:active:translate-y-0 kw-focus disabled:cursor-not-allowed disabled:opacity-50';
const btnPrimary = `${btnBase} bg-sky-600 text-white hover:bg-sky-700 disabled:hover:bg-sky-600`;
const btnQuiet = `${btnBase} border border-sky-700/70 bg-surface-raised text-zinc-100 hover:bg-surface-overlay`;

const KitFace: React.FC<{ kit: string; size: number }> = ({ kit, size }) => {
  const k = galleryKit(kit);
  return (
    <span className="grid shrink-0 place-items-center rounded-xl bg-surface-main ring-1 ring-inset ring-hairline-strong" style={{ width: size + 8, height: size + 8 }} aria-hidden="true">
      <ModernAvatar role={k.creature} name={k.name} size={size} modelBadge={false} face="plain" />
    </span>
  );
};

/** quiz-share-reads-draft: the sheet's words when there's no box yet. */
export const NO_BOX_LINE = (kit: string): string => `The link is made when you open ${kit === 'quiz' ? 'the quiz' : 'it'}.`;
export const NO_BOX_HINT = 'Ask in your chat when you want guests to join. The QR code and link show here then.';

/** How often the sheet re-reads the pocket while its quick tunnel starts (the card's TUNNEL_POLL_MS). */
const TUNNEL_POLL_MS = 1500;

/** The join as the box says it now: the caller's when given, else one read of the pocket. */
function useJoin(p: SharePocket) {
  const given = p.join !== undefined;
  // No box: no read (it would 404 and say "Couldn't read the link"), the same as the card's own reads.
  const noBox = p.box === false;
  const [read, setRead] = useState<{ join: SharePocket['join']; failed: boolean; loading: boolean }>(() => ({ join: p.join ?? null, failed: false, loading: !given && !noBox }));
  const [again, setAgain] = useState(0);
  useEffect(() => {
    if (given || noBox) {
      setRead({ join: p.join ?? null, failed: false, loading: false });
      return;
    }
    let on = true;
    setRead((r) => ({ ...r, loading: true, failed: false }));
    pocketApi.read(p.code).then(
      (r) => on && setRead({ join: r.join ?? null, failed: false, loading: false }),
      () => on && setRead({ join: null, failed: true, loading: false }),
    );
    return () => {
      on = false;
    };
  }, [p.code, given, noBox, p.join?.anywhere_url, p.join?.wifi_url, again]);

  // pocket-telegram: "Turn on join from anywhere" in the sheet. The tunnel's own answer (and the re-reads while it
  // starts) win over the caller's join until the sheet closes, so the QR, link and row switch at once.
  const [live, setLive] = useState<ShareJoin | null>(null);
  const [tunnelError, setTunnelError] = useState<string | null>(null);
  const liveState = live?.tunnel?.state;
  useEffect(() => {
    if (liveState !== 'starting') return;
    let on = true;
    const t = setTimeout(() => {
      pocketApi.read(p.code).then(
        (r) => on && r.join && setLive(r.join),
        () => on && setLive((j) => (j ? { ...j } : j)), // a missed read tries again on the next tick
      );
    }, TUNNEL_POLL_MS);
    return () => {
      on = false;
      clearTimeout(t);
    };
  }, [p.code, live, liveState]);
  const turnOn = async () => {
    setTunnelError(null);
    setLive((j) => ({ ...(j ?? read.join ?? { anywhere_url: null, wifi_url: null }), tunnel: { state: 'starting', note: null } }));
    try {
      const r = await pocketApi.tunnel(p.code, true);
      setLive(r.join ?? null);
    } catch (e) {
      setLive((j) => (j ? { ...j, tunnel: { state: 'failed', note: null } } : j));
      setTunnelError(e instanceof PocketApiError ? e.message : null);
    }
  };
  return { ...read, noBox, join: live ?? read.join, retry: () => setAgain((n) => n + 1), turnOn, tunnelError };
}

/** `pocket_telegram` from /api/settings, read once per page: true (on, the default), false (off), null (not known yet). */
let telegramOnCache: Promise<boolean> | null = null;
export const forgetTelegramSetting = (): void => {
  telegramOnCache = null;
};
export function useTelegramOn(needed: boolean): boolean | null {
  const [on, setOn] = useState<boolean | null>(null);
  useEffect(() => {
    if (!needed) return;
    let live = true;
    telegramOnCache ??= fetch('/api/settings')
      .then((r) => (r.ok ? r.json() : null))
      .then((s) => telegramSettingOn(s && typeof s.pocket_telegram === 'string' ? s.pocket_telegram : null))
      .catch(() => {
        telegramOnCache = null;
        return true;
      });
    telegramOnCache.then((v) => live && setOn(v));
    return () => {
      live = false;
    };
  }, [needed]);
  return on;
}

/** The modal frame both layers share: a bottom sheet on phone, a dialog on desktop; focus trap, Esc, static under reduced motion. */
const Frame: React.FC<{
  phone: boolean;
  titleId: string;
  onClose: () => void;
  data: Record<string, string>;
  className?: string;
  /** On a phone it slides the sheet down (useSheetSlide). */
  header: React.ReactNode;
  children: React.ReactNode;
}> = ({ phone, titleId, onClose, data, className = '', header, children }) => {
  const root = useRef<HTMLDivElement>(null);
  useEscapeLayer(root, true, onClose, { modal: true });
  const slide = useSheetSlide(root, phone, onClose);
  return createPortal(
    <div className={`fixed inset-0 z-[80] ${phone ? '' : 'grid place-items-center p-6'} bg-scrim`} onClick={onClose} data-share-scrim>
      <div
        ref={root}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        {...data}
        className={`[--kw-avatar-cut:var(--kw-surface-side)] flex flex-col bg-surface-side outline-none ${reduceMotion() ? '' : phone ? 'animate-[t-sheet_200ms_ease-out]' : 'animate-[t-rise_180ms_ease-out]'} motion-reduce:animate-none ${
          phone ? 'absolute inset-x-0 bottom-0 max-h-[94%] rounded-t-2xl border-t border-hairline-strong' : 'max-h-[calc(100vh-48px)] w-[480px] max-w-[calc(100vw-32px)] rounded-2xl border border-hairline-strong shadow-raised'
        } ${className}`}
      >
        {phone && <SheetHandle slide={slide} />}
        <div {...slide} className="flex shrink-0 items-start gap-3 border-b border-hairline px-4 pb-3 pt-3 sm:px-5 sm:pt-4">
          {header}
        </div>
        {children}
      </div>
    </div>,
    document.body,
  );
};

const CloseX: React.FC<{ onClose: () => void; label?: string }> = ({ onClose, label = 'Close' }) => (
  <button type="button" aria-label={label} onClick={onClose} className="-mr-1 grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus sm:h-10 sm:w-10">
    <X size={20} aria-hidden="true" />
  </button>
);

// ---------------------------------------------------------------------------------------------------------------
// pocket-telegram (design.md item 1, mocks 01-06): the Telegram actions sit under Copy link (not more buttons: Copy
// invite message stays the one primary). telegram-open-direct (design.md "Layout"): one bordered Telegram group, Open
// in Telegram first in the violet accent (the app in your own Telegram), then Send in Telegram in the quiet tone (the
// chat picker with the invite). Violet accent and lucide icons, never Telegram's blue or logo.

/** Set when the person turned on join from anywhere from the box, so Open in Telegram takes the focus. */
let focusRowNext = false;

// The ring sits inside the row: the group's overflow-hidden would clip an outside one.
const rowBase =
  'group flex w-full items-center gap-3 py-2 pl-2 pr-3 text-ink no-underline transition-colors duration-[120ms] hover:bg-surface-overlay active:translate-y-px motion-reduce:transition-none motion-reduce:active:translate-y-0 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-focus';

const RowText: React.FC<{ title: string; line: string; phone: boolean }> = ({ title, line, phone }) => (
  <span className="min-w-0 flex-1">
    <span className={`block font-semibold ${phone ? 'text-body leading-[22px]' : 'text-ui leading-5'}`}>{title}</span>
    <span className={`block text-zinc-300 ${phone ? 'text-ui leading-[18px]' : 'text-meta leading-4'}`}>{line}</span>
  </span>
);

/**
 * Both Telegram actions for one Telegram link, in one group. Open in Telegram goes to the t.me Mini App link itself, so
 * the app opens inside the person's own Telegram. Send in Telegram opens the chat picker with `text` (the invite
 * sentence, no link) first and the Telegram link last.
 */
export const TelegramActions: React.FC<{ link: string; text: string; phone: boolean }> = ({ link, text, phone }) => {
  const ownBot = telegramOwnBot(link);
  const ref = useRef<HTMLAnchorElement>(null);
  useEffect(() => {
    if (!focusRowNext) return;
    focusRowNext = false;
    const a = document.activeElement;
    if (!a || a === document.body) ref.current?.focus();
  }, []);
  const h = phone ? 'min-h-[60px]' : 'min-h-[52px]';
  const tile = `grid shrink-0 place-items-center rounded-[10px] ${phone ? 'h-10 w-10' : 'h-9 w-9'}`;
  return (
    <div className="flex flex-col overflow-hidden rounded-[14px] border border-sky-700" data-telegram-group>
      <a ref={ref} href={link} target="_blank" rel="noopener noreferrer" data-telegram-open={ownBot ? 'own' : 'shared'} className={`${rowBase} bg-accent-soft hover:bg-none ${h}`}>
        <span className={`${tile} bg-sky-600`} aria-hidden="true">
          <Send size={20} className="text-white" />
        </span>
        <RowText title="Open in Telegram" line={telegramOpenLine(ownBot)} phone={phone} />
        <ExternalLink size={16} className="shrink-0 text-sky-300" aria-hidden="true" />
        <span className="sr-only">(opens Telegram)</span>
      </a>
      <a
        href={telegramShareHref(link, text)}
        target="_blank"
        rel="noopener noreferrer"
        data-telegram-row={ownBot ? 'own' : 'shared'}
        className={`${rowBase} border-t border-hairline-strong bg-transparent ${h}`}
      >
        <span className={`${tile} bg-surface-overlay`} aria-hidden="true">
          <Forward size={20} className="text-sky-200" />
        </span>
        <RowText title="Send in Telegram" line={telegramRowLine(ownBot)} phone={phone} />
        <ExternalLink size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
        <span className="sr-only">(opens Telegram)</span>
      </a>
    </div>
  );
};

/**
 * pocket-whatsapp: Send in WhatsApp, the Telegram row's pattern in the quiet tone (hairline border, no accent), so
 * Copy invite stays the one primary and two rows never read as two big buttons. Only with a from-anywhere https link.
 * A plain https target=_blank link: browsers and phones hand wa.me to WhatsApp, and the Mac app sends it to the
 * default browser (apps/mac/src/links.rs new_window), never into the kwant window.
 */
export const WhatsAppRow: React.FC<{ href: string; phone: boolean }> = ({ href, phone }) => (
  <a
    href={href}
    target="_blank"
    rel="noopener noreferrer"
    data-whatsapp-row
    className={`group flex w-full items-center gap-3 rounded-[14px] border border-hairline-strong bg-transparent py-2 pl-2 pr-3 text-ink no-underline transition-colors duration-[120ms] hover:border-sky-700 hover:bg-surface-overlay active:translate-y-px motion-reduce:transition-none motion-reduce:active:translate-y-0 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus ${
      phone ? 'min-h-[60px]' : 'min-h-[52px]'
    }`}
  >
    <span className={`grid shrink-0 place-items-center rounded-[10px] bg-surface-overlay ${phone ? 'h-10 w-10' : 'h-9 w-9'}`} aria-hidden="true">
      <MessageCircle size={20} className="text-sky-200" />
    </span>
    <span className="min-w-0 flex-1">
      <span className={`block font-semibold ${phone ? 'text-body leading-[22px]' : 'text-ui leading-5'}`}>Send in WhatsApp</span>
      <span className={`block text-zinc-300 ${phone ? 'text-ui leading-[18px]' : 'text-meta leading-4'}`}>{WHATSAPP_ROW_LINE}</span>
    </span>
    <ExternalLink size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
    <span className="sr-only">(opens WhatsApp)</span>
  </a>
);

/** Wi-Fi only: the one fix in place (Turn on join from anywhere), or for kits that need an address that stays, the sentence alone. */
const TelegramBox: React.FC<{ stays: boolean; join: ShareJoin | null; error: string | null; onTurnOn: () => void; phone: boolean; why?: string }> = ({ stays, join, error, onTurnOn, phone, why }) => {
  const state = join?.tunnel?.state;
  const starting = state === 'starting';
  const failed = !stays && state === 'failed';
  const note = join?.tunnel?.note ?? error;
  useEffect(() => {
    if (failed) focusRowNext = false;
  }, [failed]);
  return (
    <div className="flex items-start gap-3 rounded-[14px] border border-dashed border-hairline-strong p-3" data-telegram-box={stays ? 'stays' : failed ? 'failed' : starting ? 'starting' : 'wifi'}>
      <span className="grid h-10 w-10 shrink-0 place-items-center rounded-[10px] border border-hairline-strong bg-surface-raised" aria-hidden="true">
        <Send size={20} className="text-zinc-400" />
      </span>
      <div className="min-w-0 flex-1 space-y-2">
        <div>
          <p className={`font-semibold text-zinc-200 ${phone ? 'text-body leading-[22px]' : 'text-ui leading-5'}`}>Open in Telegram</p>
          {starting ? (
            <p role="status" className={`text-zinc-300 ${phone ? 'text-ui leading-5' : 'text-meta leading-4'}`} data-telegram-status>
              {TELEGRAM_STARTING}
            </p>
          ) : (
            <p className={`text-zinc-300 ${phone ? 'text-ui leading-5' : 'text-meta leading-4'}`}>{why ?? (stays ? TELEGRAM_STAYS_WHY : TELEGRAM_WIFI_WHY)}</p>
          )}
        </div>
        {failed ? (
          <div role="alert" className="space-y-2 rounded-xl border border-bad/40 bg-bad-soft p-3" data-telegram-failed>
            <p className={`flex items-start gap-2 font-semibold text-zinc-100 ${phone ? 'text-ui leading-5' : 'text-meta leading-4'}`}>
              <AlertCircle size={16} className="mt-0.5 shrink-0 text-bad" aria-hidden="true" />
              {TELEGRAM_FAILED}
            </p>
            {note && (
              <details className="pl-6 text-meta text-zinc-300">
                <summary className="cursor-pointer text-sky-300 hover:underline kw-focus rounded">Show details</summary>
                <p className="mt-1 break-words" data-telegram-note>
                  {note}
                </p>
              </details>
            )}
            <button type="button" onClick={onTurnOn} className={`${btnQuiet} w-full px-3.5 ${phone ? 'min-h-11 text-body' : 'min-h-9 text-ui'}`} data-action="telegram-retry">
              Try again
            </button>
          </div>
        ) : (
          !stays && (
            <button
              type="button"
              disabled={starting}
              onClick={() => {
                focusRowNext = true;
                onTurnOn();
              }}
              className={`${btnQuiet} px-3.5 ${phone ? 'min-h-11 w-full text-body' : 'min-h-9 text-ui'}`}
              data-action="turn-on-anywhere"
            >
              {starting ? <LoaderCircle size={16} className="motion-safe:animate-spin" aria-hidden="true" /> : <Globe size={16} aria-hidden="true" />}
              {starting ? 'Turning on…' : 'Turn on join from anywhere'}
            </button>
          )
        )}
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------------------
// The Share sheet (b08)

export interface PocketShareSheetProps {
  pocket: SharePocket;
  onClose: () => void;
  /** When the gallery's Make it was tapped (ms). Only the first run shows the timer line; without it the line is dropped. */
  startedAt?: number | null;
  /** Tests: the phone layout without a media query. */
  phone?: boolean;
  now?: () => number;
}

/**
 * pocket-telegram on the kit cards (trip split, Santa, Gather; spec.md "Any pocket app (kits and bot-made apps)"):
 * the same row as the Share sheet when the box sends a Telegram link, the stays sentence when the pocket is Wi-Fi
 * only (these kits never take a quick tunnel, so there is no button), and nothing when Open in Telegram is off or
 * the box is older than 0.12.5 (no `telegram_url` field). `invite` is the card's own invite text for a link (WhatsApp);
 * `kit` picks the Telegram invite (telegram-open-direct: Telegram words, its own link last).
 * pocket-whatsapp: Send in WhatsApp sits under it whenever there is a from-anywhere https link (`title` and `when`
 * make the default invite when the card's own text doesn't carry the link, as Gather's doesn't).
 */
export const KitSend: React.FC<{ join: ShareJoin | null | undefined; title: string; when?: string | null; invite: (url: string) => string; kit: string }> = ({
  join,
  title,
  when,
  invite,
  kit,
}) => {
  const phone = usePhoneLayout();
  const link = telegramLink(join);
  const on = useTelegramOn(!link && !!join && 'telegram_url' in join);
  const place = telegramPlace(join, on === true);
  const wa = whatsappUrl(join);
  const tg =
    place === 'row' && link ? (
      <TelegramActions link={link} text={telegramInvite(kit, title, when, link)} phone={phone} />
    ) : place === 'stays' ? (
      <TelegramBox stays join={join ?? null} error={null} onTurnOn={() => undefined} phone={phone} why={TELEGRAM_STAYS_WHY_CARD} />
    ) : null;
  const whatsapp = wa ? <WhatsAppRow href={whatsappHref(whatsappText(invite(wa), wa, title, when))} phone={phone} /> : null;
  if (!tg && !whatsapp) return null;
  return (
    <div className="flex flex-col gap-2" data-kit-send>
      {tg}
      {whatsapp}
    </div>
  );
};

export const PocketShareSheet: React.FC<PocketShareSheetProps> = ({ pocket, onClose, startedAt, phone: phoneProp, now = Date.now }) => {
  const phoneMq = usePhoneLayout();
  const phone = phoneProp ?? phoneMq;
  const titleId = useId();
  const { join, loading, failed, noBox, retry, turnOn, tunnelError } = useJoin(pocket);
  const url = shareUrl(join);
  // pocket-telegram: the row, the Wi-Fi box or nothing. The setting is read only when the box could show (no link yet).
  const tgLink = telegramLink(join);
  const tgOn = useTelegramOn(!tgLink && !!join && 'telegram_url' in join);
  const tgPlace = telegramPlace(join, tgOn === true);
  // pocket-whatsapp: the row only with a from-anywhere https link (a Wi-Fi link won't open for friends away).
  const waUrl = whatsappUrl(join);
  // The timer line: worked out once when the sheet opens, and only on the first run.
  const [step] = useState(() => (startedAt != null && !timerShown() ? stepLine(startedAt, now()) : null));
  useEffect(() => {
    if (step) markTimerShown();
  }, [step]);
  const [text, setText] = useState<string | null>(null);
  // A new link (join from anywhere just turned on) replaces the old one in an edited message too.
  const lastUrl = useRef(url);
  useEffect(() => {
    const was = lastUrl.current;
    lastUrl.current = url;
    if (was && url && was !== url) setText((t) => (t === null ? t : t.split(was).join(url)));
  }, [url]);
  const when = pocket.when ?? inviteWhen(pocket.opens_at);
  const defaultMessage = url ? inviteMessage(pocket.title, url, when) : '';
  const message = text ?? defaultMessage;
  // telegram-open-direct: the kit's Telegram words while the invite is the default; the person's own words once edited.
  const tgText = tgLink ? (message !== defaultMessage && telegramText(message, url)) || telegramInvite(pocket.kit, pocket.title, when, tgLink) : '';
  const [copied, setCopied] = useState<'yes' | 'failed' | null>(null);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(null), COPIED_MS);
    return () => clearTimeout(t);
  }, [copied]);
  const share = canWebShare();

  const copyInvite = async () => {
    setCopied((await copyText(message)) ? 'yes' : 'failed');
  };
  const webShare = async () => {
    if (!url) return;
    try {
      await navigator.share({ title: pocket.title, text: message, url });
    } catch {
      /* the person closed the share menu: nothing to say */
    }
  };

  return (
    <Frame
      phone={phone} titleId={titleId} onClose={onClose}
      data={{ 'data-share-sheet': url ? 'link' : loading ? 'loading' : noBox ? 'no-box' : failed ? 'failed' : 'no-link' }}
      header={
        <>
          <KitFace kit={pocket.kit} size={phone ? 40 : 32} />
          <div className="min-w-0 flex-1">
            <h2 id={titleId} className="break-words text-title font-bold leading-7 text-zinc-50 sm:text-body sm:leading-6">
              Share {pocket.title}
            </h2>
            {step && (
              <p className="text-ui leading-5 text-sky-200 sm:text-meta" data-share-step>
                {step}
              </p>
            )}
          </div>
          <CloseX onClose={onClose} />
        </>
      }
    >
      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-4 sm:px-5">
        {url ? (
          <>
            <div className="flex flex-col items-center gap-2.5">
              <Qr url={url} size="share" name={pocket.title} />
              <p className="text-center text-ui text-zinc-300 sm:text-meta">Point a phone camera at it. No app or account needed.</p>
            </div>
            <LinkField url={url} />
            {tgPlace === 'row' && tgLink ? (
              <TelegramActions link={tgLink} text={tgText} phone={phone} />
            ) : tgPlace === 'wifi' || tgPlace === 'stays' ? (
              <TelegramBox stays={tgPlace === 'stays'} join={join ?? null} error={tunnelError} onTurnOn={() => void turnOn()} phone={phone} />
            ) : null}
            {waUrl && <WhatsAppRow href={whatsappHref(whatsappText(message, waUrl, pocket.title, pocket.when ?? inviteWhen(pocket.opens_at)))} phone={phone} />}
            <div className="space-y-1.5">
              <div className="flex items-baseline justify-between gap-3">
                <label htmlFor={`${titleId}-msg`} className="text-ui font-semibold text-zinc-100 sm:text-ui">
                  Invite message
                </label>
                <span className={`text-ui sm:text-meta ${message.length >= INVITE_MAX ? 'text-warn' : 'text-zinc-400'}`} data-invite-count aria-live="polite">
                  {inviteCount(message)}
                </span>
              </div>
              <textarea
                id={`${titleId}-msg`}
                value={message}
                maxLength={INVITE_MAX}
                rows={phone ? 4 : 3}
                onChange={(e) => setText(clampInvite(e.currentTarget.value))}
                className="block w-full resize-none rounded-xl border border-hairline-strong bg-surface-rail px-3.5 py-2.5 text-body leading-[22px] text-zinc-100 kw-focus sm:text-ui sm:leading-5"
                data-invite
                /* The invite is a disposable template (Copy and Share… are how it leaves), so editing it never holds Esc. */
                data-editor
              />
            </div>
          </>
        ) : loading ? (
          <div className="flex flex-col items-center gap-2.5" data-share-loading>
            <div className="grid h-[240px] w-[240px] place-items-center rounded-[10px] bg-surface-rail sm:h-[280px] sm:w-[280px]" aria-hidden="true">
              <Loader2 size={22} className="text-zinc-400 motion-safe:animate-spin" />
            </div>
            <p role="status" className="text-ui text-zinc-400 sm:text-meta">
              Getting the link…
            </p>
          </div>
        ) : noBox ? (
          // quiz-share-reads-draft: nothing is wrong, the quiz just hasn't opened, so a plain line and no alert.
          <div className="flex items-start gap-3 rounded-2xl border border-dashed border-hairline-strong px-4 py-4" data-share-no-box>
            <ModernAvatar role={galleryKit(pocket.kit).creature} name={pocket.kit} size={28} modelBadge={false} face="plain" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <p className="text-body leading-[22px] text-zinc-100 sm:text-ui sm:leading-5">{NO_BOX_LINE(pocket.kit)}</p>
              <p className="text-ui leading-5 text-zinc-400 sm:text-meta">{NO_BOX_HINT}</p>
            </div>
          </div>
        ) : failed ? (
          <div role="alert" className="flex flex-col items-start gap-2.5" data-share-failed>
            <p className="flex items-start gap-2 text-body text-zinc-200 sm:text-ui">
              <AlertTriangle size={15} className="mt-0.5 shrink-0 text-warn" aria-hidden="true" />
              Couldn't read the link from your box.
            </p>
            <button type="button" onClick={retry} className={`${btnQuiet} min-h-11 px-3.5 text-ui sm:min-h-9 sm:text-ui`}>
              Try again
            </button>
          </div>
        ) : (
          <div className="flex items-start gap-3 rounded-2xl border border-dashed border-hairline-strong px-4 py-4" data-share-no-link>
            <ModernAvatar role={galleryKit(pocket.kit).creature} name={pocket.kit} size={28} modelBadge={false} face="plain" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <NoLinkYet mode={noLinkMode(join)} note={join?.wifi_note} />
              <p className="text-ui leading-5 text-zinc-400 sm:text-meta" data-no-link-hint>
                You pick how phones join on the app's card in your chat.
              </p>
            </div>
          </div>
        )}
      </div>

      <div className="relative flex shrink-0 flex-wrap items-center gap-2 border-t border-hairline bg-surface-side px-4 pb-[max(12px,env(safe-area-inset-bottom))] pt-3 sm:rounded-b-2xl sm:px-5">
        {/* Phone: the Copy slot itself turns into the chip (same box), so nothing covers the message and the sheet keeps its height. */}
        <p aria-live="polite" className={phone ? 'sr-only' : 'min-h-[1px] min-w-0 flex-1'} data-copied={copied ?? ''}>
          {copied &&
            (phone ? (
              copied === 'yes' ? 'Copied' : "Couldn't copy"
            ) : copied === 'yes' ? (
              <span className="kw-chip kw-chip-ok">
                <Check size={12} aria-hidden="true" />
                Copied
              </span>
            ) : (
              <span className="kw-chip">Couldn't copy</span>
            ))}
        </p>
        {url ? (
          <div className={`flex gap-2 ${phone ? 'w-full' : ''}`}>
            {share && (
              <button type="button" onClick={() => void webShare()} className={`${btnQuiet} min-h-[52px] px-4 text-body sm:min-h-10 sm:text-ui ${phone ? 'flex-1' : ''}`} data-action="web-share">
                <Share2 size={16} aria-hidden="true" />
                Share…
              </button>
            )}
            {phone && copied ? (
              // The chip in the button's own box: still a button, so a second tap copies again.
              <button
                type="button"
                onClick={() => void copyInvite()}
                className={`${copied === 'yes' ? 'kw-chip kw-chip-ok' : 'kw-chip'} justify-center text-body min-h-[52px] rounded-xl px-4 kw-focus ${share ? 'flex-[2]' : 'flex-1'}`}
                data-action="copy-invite"
                data-copied-chip={copied}
              >
                {copied === 'yes' ? (
                  <>
                    <Check size={16} aria-hidden="true" />
                    Copied
                  </>
                ) : (
                  "Couldn't copy"
                )}
              </button>
            ) : (
              <button type="button" onClick={() => void copyInvite()} className={`${btnPrimary} min-h-[52px] px-4 text-body sm:min-h-10 sm:text-ui ${phone ? (share ? 'flex-[2]' : 'flex-1') : ''}`} data-action="copy-invite">
                <Copy size={16} aria-hidden="true" />
                Copy invite message
              </button>
            )}
          </div>
        ) : (
          <button type="button" onClick={onClose} className={`${btnQuiet} min-h-11 px-4 text-body sm:min-h-10 sm:text-ui ${phone ? 'w-full' : ''}`}>
            Close
          </button>
        )}
      </div>
    </Frame>
  );
};

// ---------------------------------------------------------------------------------------------------------------
// Try as a guest (b07): the read-only fallback (design.md:428). No guest key, no row, no count: nothing reaches the box.

const PREVIEW_CREATURES = ['sun', 'ember', 'sky', 'moss', 'pear', 'plum', 'tide', 'berry'];

/** The guest page's first screen, every control disabled. */
const GuestScreen: React.FC<{ pocket: SharePocket; phone: boolean }> = ({ pocket, phone }) => {
  const first = guestFirstScreen(pocket.kit);
  const when = pocket.when ?? inviteWhen(pocket.opens_at);
  const nameId = useId();
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
      <div className="flex items-center gap-2.5 border-b border-hairline px-4 py-3">
        <KitFace kit={pocket.kit} size={20} />
        <span className="min-w-0 flex-1 truncate text-body font-semibold text-zinc-100 sm:text-ui">{pocket.title}</span>
        {when && <span className="shrink-0 text-ui text-zinc-400 sm:text-meta">{when}</span>}
      </div>
      {/* inert + a disabled fieldset + a form that never submits: three locks, so nothing here can reach the box. */}
      <form
        className="flex flex-col gap-4 px-4 py-5"
        onSubmit={(e) => e.preventDefault()}
        aria-label={`${pocket.title}, guest page preview`}
        {...{ inert: true }}
        data-guest-form
      >
        <fieldset disabled className="m-0 flex min-w-0 flex-col gap-4 border-0 p-0">
          <h3 className={`font-bold leading-tight text-zinc-50 ${phone ? 'text-display' : 'text-display'}`}>{first.pick ?? pocket.title}</h3>
          {first.pick && (
            <div className="grid grid-cols-4 gap-2.5" role="radiogroup" aria-label={first.pick}>
              {PREVIEW_CREATURES.map((c, i) => (
                <label
                  key={c}
                  className={`grid aspect-square place-items-center rounded-2xl border bg-surface-raised ${i === 1 ? 'border-sky-300 ring-2 ring-sky-400/40' : 'border-hairline-strong'}`}
                >
                  <input type="radio" name="preview-creature" className="sr-only" defaultChecked={i === 1} aria-label={`Creature ${i + 1}`} />
                  <ModernAvatar role={c} name={c} size={phone ? 40 : 36} modelBadge={false} face="plain" />
                </label>
              ))}
            </div>
          )}
          {first.name && (
            <div className="flex flex-col gap-1.5">
              <label htmlFor={nameId} className="text-body font-semibold text-zinc-200 sm:text-ui">
                Your name
              </label>
              <input id={nameId} type="text" placeholder="Mo" className="min-h-[52px] rounded-xl border-2 border-sky-400/70 bg-surface-rail px-4 text-body text-zinc-100 placeholder:text-zinc-300 disabled:cursor-not-allowed" />
            </div>
          )}
          <button type="submit" className="min-h-[52px] rounded-xl bg-sky-600 px-4 text-body font-bold text-white disabled:cursor-not-allowed" data-guest-submit>
            {first.button}
          </button>
        </fieldset>
      </form>
    </div>
  );
};

export interface PocketGuestPreviewProps {
  pocket: SharePocket;
  onClose: () => void;
  phone?: boolean;
}

export const PocketGuestPreview: React.FC<PocketGuestPreviewProps> = ({ pocket, onClose, phone: phoneProp }) => {
  const phoneMq = usePhoneLayout();
  const phone = phoneProp ?? phoneMq;
  const titleId = useId();
  const root = useRef<HTMLDivElement>(null);
  useEscapeLayer(root, true, onClose, { modal: true });
  const bar = (
    <div className="flex shrink-0 items-center gap-3 border-b border-sky-700/60 bg-sky-900/70 px-4 py-2.5" data-guest-bar>
      <Eye size={18} className="shrink-0 text-sky-100" aria-hidden="true" />
      <div className="min-w-0 flex-1">
        <p id={titleId} className="text-body font-bold leading-5 text-zinc-50 sm:text-ui">
          {GUEST_BAR_TITLE}
        </p>
        <p className="text-ui leading-[18px] text-sky-100 sm:text-meta">{GUEST_BAR_LINE}</p>
      </div>
      <button type="button" onClick={onClose} className={`${btnQuiet} min-h-11 shrink-0 px-3 text-ui sm:min-h-8 sm:text-meta`} data-action="back-to-card">
        Back to my card
      </button>
    </div>
  );
  return createPortal(
    <div className={`fixed inset-0 z-[80] ${phone ? '' : 'flex justify-end'} bg-scrim`} onClick={onClose} data-guest-scrim>
      <div
        ref={root}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        data-guest-preview={phone ? 'full' : 'framed'}
        className={`[--kw-avatar-cut:var(--kw-surface-main)] flex flex-col bg-surface-side outline-none ${reduceMotion() ? '' : 'animate-[t-rise_180ms_ease-out]'} motion-reduce:animate-none ${
          phone ? 'absolute inset-0' : 'h-full w-[440px] max-w-full border-l border-hairline-strong'
        }`}
      >
        {phone ? (
          <div className="flex min-h-0 flex-1 flex-col bg-surface-main pt-[env(safe-area-inset-top)]">
            {bar}
            <GuestScreen pocket={pocket} phone />
          </div>
        ) : (
          <>
            <div className="flex shrink-0 items-center gap-2 px-4 py-3">
              <Eye size={16} className="text-zinc-300" aria-hidden="true" />
              <span className="flex-1 text-ui font-semibold text-zinc-100">{GUEST_BAR_TITLE}</span>
              <CloseX onClose={onClose} label="Close the guest preview" />
            </div>
            <div className="min-h-0 flex-1 px-7 pb-6">
              <div className="flex h-full max-h-[720px] flex-col overflow-hidden rounded-[36px] border-[10px] border-surface-raised bg-surface-main shadow-raised" data-phone-frame>
                {bar}
                <GuestScreen pocket={pocket} phone={false} />
              </div>
            </div>
          </>
        )}
      </div>
    </div>,
    document.body,
  );
};

// ---------------------------------------------------------------------------------------------------------------
// The two entry buttons, for the cards (Iris owns their look: these use the cards' own button classes).

/** [Share] and [Try as a guest], each opening its layer. `className` is the card's own button class. */
export const ShareButtons: React.FC<{ pocket: SharePocket; className: string; startedAt?: number | null; primary?: string }> = ({ pocket, className, startedAt, primary }) => {
  const [open, setOpen] = useState<'share' | 'guest' | null>(null);
  return (
    <>
      <button type="button" className={primary ?? className} onClick={() => setOpen('share')} data-action="share">
        <Share2 size={14} aria-hidden="true" />
        Share
      </button>
      <button type="button" className={className} onClick={() => setOpen('guest')} data-action="try-as-guest">
        <Eye size={14} aria-hidden="true" />
        Try as a guest
      </button>
      {open === 'share' && <PocketShareSheet pocket={pocket} startedAt={startedAt} onClose={() => setOpen(null)} />}
      {open === 'guest' && <PocketGuestPreview pocket={pocket} onClose={() => setOpen(null)} />}
    </>
  );
};
