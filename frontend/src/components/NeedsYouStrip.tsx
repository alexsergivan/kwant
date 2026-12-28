import React, { createContext, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowUp, Check, ChevronLeft, ChevronRight, Globe, Hand, Inbox, Loader2, Play, Plug, Reply, RotateCcw, Square, type LucideIcon } from 'lucide-react';
import type { AwayItem } from '../away';
import { approvalLine } from '../approvals';
import { localClock } from '../clock';
import {
  ACTION_LABEL,
  BUSY_LABEL,
  RESOLVES,
  RUN_AGAIN_SKIPPED,
  actionName,
  replyButtonLabel,
  askAction,
  askHint,
  askKind,
  bandLine,
  canClear,
  checkBeforeRetry,
  retryRoute,
  failPlain,
  MARK_HANDLED,
  markHandledHint,
  markHandledName,
  stripHeading,
  stripIndex,
  type AskAction,
} from '../askHere';
import { useFocusAfterRender } from '../focusAfterRender';
import type { RailStep } from '../waitingState';
import { TurnRail } from './WaitingBanner';
import { ModernAvatar } from './ModernAvatar';
import { useMoreBelow } from './ScrollRow';
import { PlainMessage } from './Message';
import type { PlainError } from '../plainWords';

/** The strip is drawn but hidden: it left its ask to a card on screen (ChatView). If that ask closes, nothing fades. */
export const StripAside = createContext(false);

export interface NeedsYouStripProps {
  /** The open asks in this chat, oldest first (`asksHere`). Nothing shows when empty. */
  asks: AwayItem[];
  /**
   * isolation-notice-once: messages whose card on screen already says an ask and has its Retry. Those asks aren't
   * repeated here; they are still open, so nothing is announced as closed.
   */
  onCards?: string[];
  /** Runs Retry, Continue, Ask again or Open the browser step. A throw shows its message as the reason. */
  onAction: (item: AwayItem, action: AskAction) => Promise<unknown> | void;
  /**
   * "Mark handled": closes the item (the person only). Resolves `{ use }` when the server refused it
   * because the ask has its own answer (#700's 409 `use_*`): the strip switches its button to that one.
   */
  onDismiss: (item: AwayItem) => Promise<{ use: AskAction } | void | unknown>;
  /**
   * Go to the question / approval: scroll to its card and ring it, loading history around it when needed.
   * Resolves false when the card can't be found; the strip then offers Open in Inbox. With `quiet`, only
   * rings a card that is already rendered (stepping between asks) and never loads or scrolls far.
   */
  onShow?: (item: AwayItem, opts?: { quiet?: boolean }) => boolean | Promise<boolean>;
  /** Open in Inbox, when the card is gone from the chat. */
  onOpenInbox?: (item: AwayItem) => void;
  /** Bumped when a row was opened from the keyboard: focus moves to the strip, so its ask is read. */
  focusKey?: number;
  /** The chat on screen; announcements only compare asks within one chat. */
  hereKey?: string;
  phone?: boolean;
  /**
   * thread-waiting-once (0.9.60): the turn waiting on `bot`'s question, while the chat's amber banner yields to
   * this strip. On that bot's question the strip also carries what the banner held: the team rail under the
   * hint, and the ghost Stop / "Stop team" beside "Go to the question" (no onStop in a thread: its header has Stop).
   */
  waitTurn?: { bot: string; rail?: RailStep[]; stopLabel?: string; onStop?: () => void };
  /**
   * team-needs-you-lands: a team chat's member who needs you somewhere else (its thread, its 1:1): one quiet line,
   * "PublishPrep · Sign in to the store · Open", that opens that ask. Gone once the ask closes (null). `text` is cut
   * with "…" when the line is full; `who` (a team chat has several bots) and `more` (others waiting elsewhere) stay.
   * A phone has two rows beside its 44 px Open: `who` and `more`, then `text`.
   */
  elsewhere?: { kwantId: string; name: string; avatar?: string; who?: string; text: string; more?: number; onOpen: () => void; openLabel?: string; calm?: boolean } | null;
  /** Tests: the clock's "now", and how long a sent action waits before its button comes back. */
  now?: number;
  sentWaitMs?: number;
}

const ICON: Record<AskAction, LucideIcon> = {
  retry: RotateCcw,
  continue: Play,
  ask_again: RotateCcw,
  answer: ArrowUp,
  decide: ArrowUp,
  browser: Globe,
  tools: Plug,
  run_again: RotateCcw,
  reply: Reply,
  check: ArrowUp,
};

/** How long a sent Retry / Continue / Ask again waits for the close event before its button comes back. */
export const SENT_WAIT_MS = 5000;
/** At most one spoken update per this many ms (the sidebar's `data-needs-attention-live` pattern). */
const SAY_EVERY_MS = 10_000;

const motionOk = () => typeof window !== 'undefined' && !!window.matchMedia && !window.matchMedia('(prefers-reduced-motion: reduce)').matches;

const focusComposer = () => document.querySelector<HTMLElement>('textarea[data-composer]')?.focus();

/** About two lines of the ask. With less room than this for the text, the whole strip scrolls instead. */
const MIN_TEXT_PX = 44;

/**
 * The ask's text. At the strip's height limit only this scrolls, so the heading and the buttons stay in view. It
 * mounts with the ask on screen (the strip itself is mounted with none), so the scroll listener finds its element.
 */
const StripText: React.FC<{
  itemId: string;
  bot: string;
  error: unknown;
  /** Too little room for the text alone: the whole strip scrolls. */
  whole: boolean;
  onWhole: (whole: boolean) => void;
  className?: string;
  children: React.ReactNode;
}> = ({ itemId, bot, error, whole, onWhole, className = '', children }) => {
  const ref = useRef<HTMLDivElement | null>(null);
  const content = useRef<HTMLDivElement | null>(null);
  const [scrolls, setScrolls] = useState(false);
  // The strip's own box. Read from the page: the parent's ref isn't set yet when this mounts.
  const box = () => ref.current?.parentElement ?? null;
  const measure = () => {
    const el = ref.current;
    const all = box();
    if (!el || !all) return;
    if (whole) {
      const room = all.clientHeight - (all.scrollHeight - el.offsetHeight);
      // Leaving takes a little more room than entering, so a rounded pixel can't flip it back and forth.
      if (all.scrollHeight <= all.clientHeight || room >= MIN_TEXT_PX + 16) onWhole(false);
      return setScrolls(false);
    }
    const over = el.scrollHeight > el.clientHeight + 1;
    if (over && el.clientHeight < MIN_TEXT_PX) onWhole(true);
    setScrolls(over);
  };
  const latest = useRef(measure);
  latest.current = measure;
  useLayoutEffect(measure);
  useEffect(() => {
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => latest.current());
    for (const el of [box(), ref.current, content.current]) if (el) ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useMoreBelow(ref, content);

  // Another ask starts at the top of its text.
  useLayoutEffect(() => {
    for (const el of [box(), ref.current]) if (el) el.scrollTop = 0;
  }, [itemId]);
  // A new error comes into view inside the strip. Not scrollIntoView: that would move the chat too.
  const shownError = useRef<{ error: unknown; itemId: string } | null>(null);
  useLayoutEffect(() => {
    if (!error) return;
    if (shownError.current?.error !== error) shownError.current = { error, itemId };
    if (shownError.current.itemId !== itemId) return;
    const scroller = whole ? box() : ref.current;
    const block = ref.current?.querySelector('[data-strip-error]');
    if (!scroller || !block) return;
    const view = scroller.getBoundingClientRect();
    const at = block.getBoundingClientRect();
    // One taller than the view shows its start.
    if (at.bottom > view.bottom) scroller.scrollTop += Math.min(at.bottom - view.bottom, at.top - view.top);
  }, [error, itemId, whole]);

  return (
    <div
      ref={ref}
      data-strip-text
      tabIndex={scrolls ? 0 : undefined}
      role={scrolls ? 'group' : undefined}
      aria-label={scrolls ? `What ${bot} needs` : undefined}
      // -mx-1 px-1: room for a focus ring inside the scroller, at the same text width.
      className={`-mx-1 px-1 min-w-0 rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-sky-400 ${
        whole ? 'shrink-0' : 'kw-fade-bottom [--kw-fade-b:16px] min-h-0 overflow-y-auto'
      } ${className}`}
    >
      <div ref={content}>{children}</div>
    </div>
  );
};

/**
 * 22i: the "Needs you" strip above the composer (design.md §2). While an open ask sits in the chat on
 * screen it says the whole ask, what kind it is, what its one button does, and "Mark handled", and steps
 * through several. It reads the Needs-you list, not the messages, so it shows even when the ask's message
 * isn't loaded, and it goes in the same render as the sidebar row once the list drops the item.
 */
export const NeedsYouStrip: React.FC<NeedsYouStripProps> = ({ asks: open, onCards, onAction, onDismiss, onShow, onOpenInbox, focusKey, hereKey, phone, waitTurn, elsewhere, now, sentWaitMs = SENT_WAIT_MS }) => {
  const asks = onCards?.length ? open.filter((a) => !(a.kind === 'stopped' && a.message_id && onCards.includes(a.message_id))) : open;
  const [index, setIndex] = useState(0);
  const shownId = useRef<string | null>(null);
  // The action can be sending while "Mark handled" stays pressable; clearing stops both.
  const [acting, setActing] = useState(false);
  const [clearing, setClearing] = useState(false);
  // A second press before the first re-renders: the state isn't set yet, so refs hold the locks.
  const actLock = useRef(false);
  const clearLock = useRef(false);
  const [error, setError] = useState<{ plain: PlainError; problem: string } | null>(null);
  const [sent, setSent] = useState(false);
  // routine-run-again: Run again says "Started." at once and holds its button until the run takes the item away.
  const [started, setStarted] = useState(false);
  // A Run again the server skipped because a run is still going: said in the hint, and the button comes back.
  const [skipped, setSkipped] = useState(false);
  const [gone, setGone] = useState(false);
  // A dismiss the server refused (409 use_*): the ask's own button instead, and no Done.
  const [switched, setSwitched] = useState<AskAction | null>(null);
  const actionRef = useRef<HTMLButtonElement | null>(null);
  const sentTimer = useRef<number | null>(null);
  const sectionRef = useRef<HTMLElement | null>(null);
  const hadFocus = useRef(false);
  const hadKeyFocus = useRef(false);
  const [narrow, setNarrow] = useState(false);
  const [whole, setWhole] = useState(false);

  // Leaving: the last ask fades for 120 ms (none under reduced motion) instead of vanishing mid-read.
  const [ghost, setGhost] = useState<AwayItem[] | null>(null);
  const prevAsks = useRef<AwayItem[]>(asks);
  const aside = useContext(StripAside);
  const wasAside = useRef(aside);
  // chat-gap-scroll: the fade's timer lives in a ref, not in the effect's cleanup. The parent passes a new `asks`
  // array on every render, so a cleanup-owned timer was cancelled by any re-render inside the 120 ms (the stream
  // starting, the inbox refetch) and the ghost stayed mounted, invisible and full height, above the composer.
  const ghostTimer = useRef<number | null>(null);
  const stopGhostTimer = () => {
    if (ghostTimer.current !== null) window.clearTimeout(ghostTimer.current);
    ghostTimer.current = null;
  };
  useEffect(() => stopGhostTimer, []);
  const shown = asks.length ? asks : ghost ?? [];
  const leaving = !asks.length && !!ghost;
  useLayoutEffect(() => {
    const before = prevAsks.current;
    prevAsks.current = asks;
    if (asks.length) {
      stopGhostTimer();
      setGhost(null);
      return;
    }
    if (!before.length) return;
    // The strip is going: focus that was in it goes to the composer, never to the page body.
    // Gone to its card on screen (still open): only keyboard focus does, a tap must not raise the phone's keyboard, and
    // nothing fades, as when the strip steps aside for an approval's card.
    const toCard = open.length > 0;
    if (hadFocus.current) {
      hadFocus.current = false;
      if (!toCard || hadKeyFocus.current) focusComposer();
    }
    // A strip nobody saw doesn't come back to fade: it would take its room above the composer and move the chat.
    if (toCard || wasAside.current || !motionOk()) return;
    setGhost(before);
    stopGhostTimer();
    ghostTimer.current = window.setTimeout(() => {
      ghostTimer.current = null;
      setGhost(null);
    }, 120);
  }, [asks]);
  // After the effect above: it asks how the strip stood before this update.
  useLayoutEffect(() => {
    wasAside.current = aside;
  }, [aside]);

  const i = stripIndex(shown, shownId.current, index);
  const item = shown[i];
  useEffect(() => {
    if (i !== index) setIndex(i);
  }, [i, index]);
  // A new ask on screen starts clean: no leftover error, spinner or "Sent" from the one before.
  const itemId = item?.id ?? null;
  useEffect(() => {
    if (shownId.current !== itemId) {
      setError(null);
      setActing(false);
      setClearing(false);
      setSent(false);
      setStarted(false);
      setSkipped(false);
      setGone(false);
      setSwitched(null);
      actLock.current = false;
      clearLock.current = false;
      if (sentTimer.current) window.clearTimeout(sentTimer.current);
    }
    shownId.current = itemId;
  }, [itemId]);
  useEffect(() => () => {
    if (sentTimer.current) window.clearTimeout(sentTimer.current);
  }, []);

  // A keyboard open lands on the strip, so a screen reader reads the ask and Tab reaches its button.
  useEffect(() => {
    if (!focusKey) return;
    if (sectionRef.current) sectionRef.current.focus();
    else if (open.length) focusComposer(); // its card is on screen, right above
  }, [focusKey]);

  // Under 640 px of composer the buttons drop below the hint (design.md §2).
  useEffect(() => {
    const el = sectionRef.current;
    if (!el || phone || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(([e]) => setNarrow(e.contentRect.width < 640));
    ro.observe(el);
    return () => ro.disconnect();
  }, [phone, !!item]);

  // One polite line: an ask that arrives in the open chat, the last one closing, and a clear.
  const [said, setSaid] = useState('');
  const saidAt = useRef(0);
  const cleared = useRef(false);
  const seen = useRef<{ here?: string; ids: Set<string> }>({ here: hereKey, ids: new Set(open.map((a) => a.id)) });
  useEffect(() => {
    const was = seen.current;
    const ids = new Set(open.map((a) => a.id));
    seen.current = { here: hereKey, ids };
    if (was.here !== hereKey) return;
    const say = (text: string, always = false) => {
      const t = Date.now();
      if (!always && t - saidAt.current < SAY_EVERY_MS) return;
      saidAt.current = t;
      setSaid(text);
    };
    if (cleared.current && ids.size < was.ids.size) {
      cleared.current = false;
      return say('Marked handled.', true);
    }
    if (!ids.size && was.ids.size) return say('Nothing needs you here now.');
    const fresh = open.find((a) => !was.ids.has(a.id));
    if (fresh) {
      const act = askAction(fresh);
      say(`${fresh.kwant_name} needs you: ${act === 'reply' || act === 'check' ? actionName(act, fresh.kwant_name) : act ? ACTION_LABEL[act] : canClear(fresh) ? MARK_HANDLED : `write to ${fresh.kwant_name}`}`);
    }
  }, [open, hereKey]);
  const live = (
    <span className="sr-only" aria-live="polite" data-needs-you-live>
      {said}
    </span>
  );

  const focusAfterRender = useFocusAfterRender();
  // Quiet: no amber box, no hand. The member's face, one line (up to two rows on a phone, where Open is 44 px), and
  // Open. The tooltip has all of it.
  const moreElsewhere = elsewhere?.more ? `, and ${elsewhere.more} more elsewhere` : '';
  const moreShort = moreElsewhere && <span data-elsewhere-more className="shrink-0 whitespace-pre">{`${elsewhere?.who ? ' ' : ''}+${elsewhere?.more} more`}</span>;
  const away = elsewhere ? (
    <div
      data-needs-elsewhere={elsewhere.kwantId}
      data-elsewhere-calm={elsewhere.calm ? '' : undefined}
      className="max-w-chat mx-auto mb-2 flex items-center gap-2 min-w-0 rounded-lg border border-hairline bg-surface-main px-2.5 py-1.5"
    >
      {/* The line or the chat's header names the bot; the face is decoration, so a screen reader reads the name once */}
      <span aria-hidden="true" className="shrink-0 inline-flex">
        <ModernAvatar role={elsewhere.avatar} name={elsewhere.name} kwantId={elsewhere.kwantId} size={20} status={elsewhere.calm ? 'available' : 'needs_you'} modelBadge={false} />
      </span>
      <p data-elsewhere-line title={`${elsewhere.who ? `${elsewhere.who} · ` : ''}${elsewhere.text}${moreElsewhere}`} className={`flex-1 min-w-0 text-meta text-zinc-300 ${phone ? '' : 'flex'}`}>
        {phone ? (
          <>
            {elsewhere.who && (
              <span className="flex">
                <span data-elsewhere-who className="min-w-0 truncate">{elsewhere.who}</span>
                {moreShort}
              </span>
            )}
            <span data-elsewhere-text className={elsewhere.who || moreElsewhere ? 'block truncate' : 'line-clamp-2 [overflow-wrap:anywhere]'}>{elsewhere.text}</span>
            {!elsewhere.who && moreShort && <span className="flex">{moreShort}</span>}
          </>
        ) : (
          <>
            {elsewhere.who && (
              <>
                <span data-elsewhere-who className="shrink-0 max-w-[45%] truncate">{elsewhere.who}</span>
                <span className="shrink-0 whitespace-pre"> · </span>
              </>
            )}
            <span data-elsewhere-text className="min-w-0 truncate">{elsewhere.text}</span>
            {moreElsewhere && <span data-elsewhere-more className="shrink-0 whitespace-pre">{moreElsewhere}</span>}
          </>
        )}
      </p>
      <button
        type="button"
        data-elsewhere-open
        aria-label={elsewhere.openLabel ?? `Open ${elsewhere.name}’s ask`}
        onClick={elsewhere.onOpen}
        className={`kw-btn-ghost ${phone ? 'h-11 text-ui' : 'h-7'} shrink-0 whitespace-nowrap`}
      >
        Open
        <ChevronRight size={13} aria-hidden="true" />
      </button>
    </div>
  ) : null;
  if (!item) return away ? <>{live}{away}</> : live;
  // A Retry with nowhere to go (a failed hand-off with no board task) isn't offered (Mira's fix 3).
  const base = askAction(item);
  const action = switched ?? (base === 'retry' && !retryRoute(item) ? null : base);
  const clearable = canClear(item) && !switched;
  const n = shown.length;
  const bot = item.kwant_name || 'the bot';
  const heading = stripHeading(shown);
  const headId = `needs-you-head-${item.id}`;
  // The action button is described by the line and the hint, so a screen reader that goes straight to it reads them too.
  const lineId = `needs-you-line-${item.id}`;
  const hintId = `needs-you-hint-${item.id}`;
  const manyBots = new Set(shown.map((a) => a.kwant_id)).size > 1 || n > 1;
  const time = localClock(item.timestamp, now);
  const goTo = action === 'answer' || action === 'decide';
  const resolving = !!action && RESOLVES.has(action);
  // The banner gave its Stop to the strip, so Stop shows on whichever ask is up (QA: an older ask first left no Stop).
  // The rail goes with the waiting bot's own question only.
  const turnHere = waitTurn && action === 'answer' && item.kwant_id === waitTurn.bot ? waitTurn : null;
  const stopHere = waitTurn?.onStop ? waitTurn : null;

  const step = (d: number) => {
    const next = Math.min(Math.max(0, i + d), n - 1);
    if (next === i) return;
    shownId.current = shown[next].id;
    setIndex(next);
    void onShow?.(shown[next], { quiet: true });
  };
  const clear = async () => {
    if (clearLock.current || leaving) return;
    clearLock.current = true;
    setError(null);
    setClearing(true);
    cleared.current = true;
    try {
      const r = await onDismiss(item);
      const use = r && typeof r === 'object' && 'use' in r ? (r as { use: AskAction }).use : null;
      if (use) {
        // Not an error: this ask is resolved on its own card, so the button goes there.
        cleared.current = false;
        setSwitched(use);
        focusAfterRender(() => actionRef.current);
      }
    } catch (e) {
      cleared.current = false;
      setError({ plain: failPlain('dismiss', e, bot), problem: 'strip-mark-handled' });
    } finally {
      clearLock.current = false;
      setClearing(false);
    }
  };
  const act = async () => {
    if (actLock.current || clearLock.current || leaving || !action) return;
    if (gone) return onOpenInbox?.(item);
    // A bot blocked on the person's answer: nothing to send, the answer goes in the message box (bot-remembers-minors d).
    if (action === 'reply') return focusComposer();
    actLock.current = true;
    setError(null);
    setSent(false);
    setSkipped(false);
    setActing(true);
    let waiting = false;
    try {
      if (goTo) {
        const found = onShow ? await onShow(item) : true;
        if (!found) setGone(true);
      } else {
        const r = await onAction(item, action);
        if (r === 'skipped') {
          // Nothing was sent, and the button comes back. Not now on a Retry needs no words.
          if (action === 'run_again') {
            setSkipped(true);
            setSaid(RUN_AGAIN_SKIPPED);
          } else focusAfterRender(() => actionRef.current);
        } else if (resolving) {
          // Sent: wait for the close event. Still open after 5 s, the button comes back with a note.
          waiting = true;
          if (action === 'run_again') {
            setActing(false);
            setStarted(true);
            setSent(true);
            setSaid('Started.');
          }
          sentTimer.current = window.setTimeout(() => {
            sentTimer.current = null;
            actLock.current = false;
            setActing(false);
            setStarted(false);
            setSent(true);
          }, sentWaitMs);
        }
      }
    } catch (e) {
      // Marked handled meanwhile: the strip shows the next ask, and this one's trouble isn't its own.
      if (shownId.current === item.id) setError({ plain: failPlain(action, e, bot), problem: 'strip-action-failed' });
    } finally {
      if (!waiting) {
        actLock.current = false;
        setActing(false);
      }
    }
  };

  const stacked = phone || narrow;
  // Neither answer is the likelier one until the person has checked: on a phone both buttons get the same width.
  const even = phone && !gone && checkBeforeRetry(item, action);
  const btnH = phone ? 'h-11 text-ui' : 'h-8';
  const Icon = gone ? Inbox : started ? Check : action ? ICON[action] : null;
  const busyAct = acting && resolving;
  const label = gone ? 'Open in Inbox' : action === 'reply' ? replyButtonLabel(bot, phone) : action ? (busyAct ? BUSY_LABEL[action] ?? ACTION_LABEL[action] : started ? 'Started' : ACTION_LABEL[action]) : '';
  // After a 409 switch: why Done went away (Mira's fix 5).
  const switchedHint =
    switched === 'answer'
      ? 'This one clears when you answer it on its card.'
      : switched === 'decide'
        ? 'This one clears when you Allow or Deny it on its card.'
        : switched === 'browser' || switched === 'tools'
          ? 'This one clears when you press Done or Skip on its card in the chat.'
          : null;
  const hint = gone ? 'Its card isn’t in this chat anymore.' : sent ? (action === 'run_again' ? 'Started.' : `Sent. This clears once ${bot} answers.`) : skipped ? RUN_AGAIN_SKIPPED : switchedHint ?? askHint(item, action, bot, clearable);
  const stepBtn =
    'kws-hit inline-flex items-center justify-center w-7 h-7 rounded-lg border border-hairline-strong text-zinc-200 hover:bg-ink/[0.08] disabled:opacity-40 disabled:cursor-default kw-focus';

  const buttons = (
    <div
      data-strip-buttons
      className={phone ? `mt-2.5 flex shrink-0 gap-2 ${(action === 'browser' || action === 'tools') && !gone ? 'flex-col-reverse' : ''}` : stacked ? 'mt-2 flex shrink-0 justify-end gap-2' : 'flex items-center gap-2 self-center row-start-2 col-start-2'}
    >
      {clearable && (
        <button
          type="button"
          data-strip-dismiss
          disabled={clearing || leaving}
          aria-busy={clearing || undefined}
          aria-label={markHandledName(bot, !!item.prepush_hold)}
          title={markHandledHint(bot, !!item.prepush_hold)}
          onClick={() => void clear()}
          className={`kw-btn-ghost ${btnH} ${phone ? 'flex-1' : ''} ${even ? 'px-2' : ''} disabled:opacity-60 disabled:cursor-default`}
        >
          {clearing ? <Loader2 size={13} aria-hidden="true" className="kw-dict-spin" /> : <Check size={13} aria-hidden="true" className={even ? 'shrink-0' : undefined} />}
          {clearing ? 'Marking handled…' : MARK_HANDLED}
        </button>
      )}
      {stopHere && (
        <button
          type="button"
          data-strip-stop=""
          disabled={leaving}
          onClick={stopHere.onStop}
          className={`kw-btn-ghost ${btnH} ${phone ? 'flex-1' : ''} whitespace-nowrap disabled:opacity-60 disabled:cursor-default`}
        >
          <Square size={10} aria-hidden="true" className="fill-current shrink-0" />
          {stopHere.stopLabel || 'Stop'}
        </button>
      )}
      {action && (
        <button
          ref={actionRef}
          type="button"
          data-strip-action={gone ? 'inbox' : action}
          disabled={busyAct || started || clearing || leaving}
          aria-busy={busyAct || undefined}
          aria-label={gone ? 'Open in Inbox' : actionName(action, bot)}
          aria-describedby={`${lineId} ${hintId}`}
          onClick={() => void act()}
          // Neither button is filled until the person has checked: Retry could send it a second time.
          className={`${!gone && checkBeforeRetry(item, action) ? 'kw-btn-ghost' : 'kw-btn-primary'} ${btnH} ${even ? 'flex-1 px-2' : phone ? 'flex-[1.4]' : ''} whitespace-nowrap`}
        >
          {busyAct ? <Loader2 size={14} aria-hidden="true" className="kw-dict-spin shrink-0" /> : Icon && <Icon size={14} aria-hidden="true" className="shrink-0" />}
          {label}
        </button>
      )}
    </div>
  );

  return (
    <>
      {live}
      <section
        ref={sectionRef}
        tabIndex={-1}
        data-needs-you-strip={item.id}
        data-action={action ?? 'none'}
        data-strip-state={clearing ? 'clearing' : busyAct ? 'busy' : gone ? 'gone' : error ? 'error' : skipped ? 'skipped' : started ? 'started' : sent ? 'sent' : 'idle'}
        aria-labelledby={headId}
        onFocus={(e) => {
          hadFocus.current = true;
          hadKeyFocus.current = (e.target as HTMLElement).matches(':focus-visible');
        }}
        onBlur={(e) => {
          if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget as Node)) hadFocus.current = false;
        }}
        className={`${leaving ? 'kw-needs-leave' : 'kw-pin-enter'} max-w-chat mx-auto mb-2 rounded-xl border border-warn/35 bg-surface-main px-3 py-2.5 kw-focus ${
          phone ? 'max-h-[45vh]' : 'max-h-[240px]'
        } ${whole ? 'overflow-y-auto' : 'overflow-hidden'} ${stacked ? 'flex flex-col' : `grid grid-cols-[1fr_auto] gap-x-4 ${whole ? '' : 'grid-rows-[auto_minmax(0,1fr)]'}`}`}
        style={{ backgroundImage: 'linear-gradient(rgb(252 211 77 / 0.06), rgb(252 211 77 / 0.06))' }}
      >
        <div className="flex items-center gap-1.5 min-w-0 shrink-0 col-span-2">
          <Hand size={12} aria-hidden="true" className="shrink-0 text-warn" />
          <h2 id={headId} className="text-meta font-semibold text-warn truncate">
            {heading}
          </h2>
          {n > 1 && (
            <span className="ml-auto flex items-center gap-1.5 shrink-0" data-strip-steps>
              <button type="button" data-compact className={stepBtn} onClick={() => step(-1)} disabled={i === 0} aria-label="Previous ask">
                <ChevronLeft size={14} aria-hidden="true" />
              </button>
              <span className="text-meta tabular-nums text-zinc-300" aria-live="polite" data-strip-count>
                {i + 1} of {n}
              </span>
              <button type="button" data-compact className={stepBtn} onClick={() => step(1)} disabled={i === n - 1} aria-label="Next ask">
                <ChevronRight size={14} aria-hidden="true" />
              </button>
            </span>
          )}
        </div>
        <StripText itemId={item.id} bot={bot} error={error} whole={whole} onWhole={setWhole} className={stacked ? '' : 'col-start-1 row-start-2'}>
          {/* Stepping cross-fades the ask (opacity only); keyed so each ask enters on its own. */}
          <div key={item.id} className="kw-needs-fade min-w-0">
            <p className="mt-0.5 text-meta text-zinc-400" data-strip-kind>
              <span className="font-semibold text-warn">{askKind(item, action)}</span>
              {manyBots && <> · {bot}</>}
              {time && <> · {time}</>}
            </p>
            {/* The whole line, never cut: it wraps, and the text scrolls at the strip's height limit. */}
            <p id={lineId} data-strip-line className="mt-0.5 text-ui font-medium text-zinc-50 break-words">
              {approvalLine(item) ?? bandLine(item, action)}
            </p>
            <p id={hintId} data-strip-hint className={`mt-0.5 text-meta ${gone ? 'text-zinc-300' : 'text-zinc-400'}`}>
              {hint}
            </p>
            {!!turnHere?.rail?.length && <TurnRail rail={turnHere.rail} className="mt-1" />}
            {/* errors-once IR-04/IR-18: one plain block; the strip's own button is its one retry, so the block has none. */}
            {error && (
              <div data-strip-error className="mt-1">
                <PlainMessage error={error.plain} problem={error.problem} />
              </div>
            )}
          </div>
        </StripText>
        {clearable || action || stopHere ? buttons : null}
      </section>
      {away}
    </>
  );
};
