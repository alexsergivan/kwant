import React, { createContext, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowUp, Check, ChevronLeft, ChevronRight, Globe, Hand, Inbox, Loader2, Play, Plug, Reply, RotateCcw, Square, type LucideIcon } from 'lucide-react';
import type { AwayItem } from '../away';
import { approvalLine } from '../approvals';
import { localClock } from '../clock';
import { useMedia } from '../useMedia';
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
  /** The open asks in this chat, in the order of its bot's row (`asksHere`). Nothing shows when empty. */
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
  /**
   * The ask a tapped card or row named, set only in the render that opens the chat: the strip starts on it, or on the
   * first when it isn't here.
   */
  opensOn?: string | null;
  /** The chat on screen: another one starts at its first ask, and announcements only compare asks within one chat. */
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

/** What the strip says about one ask's own presses. Kept per ask, so it never shows under another one. */
interface AskState {
  /** The action can be sending while "Mark handled" stays pressable; clearing stops both. */
  acting: boolean;
  clearing: boolean;
  error: { plain: PlainError; problem: string } | null;
  sent: boolean;
  /** routine-run-again: Run again says "Started." at once and holds its button until the run takes the item away. */
  started: boolean;
  /** A Run again the server skipped because a run is still going: said in the hint, and the button comes back. */
  skipped: boolean;
  gone: boolean;
  /** A dismiss the server refused (409 use_*): the ask's own button instead, and no Done. */
  switched: AskAction | null;
}
const FRESH: AskState = { acting: false, clearing: false, error: null, sent: false, started: false, skipped: false, gone: false, switched: null };
type AskStates = Record<string, AskState>;
const without = (states: AskStates, id: string): AskStates => {
  if (!states[id]) return states;
  const { [id]: _, ...rest } = states;
  return rest;
};
/**
 * The ask left the screen: what its last press said goes. A press still running stays with it (its button is held), and
 * so does "Sent": that is true until the ask closes.
 */
const left = (states: AskStates, id: string): AskStates => {
  const { acting, clearing, started, sent } = states[id] ?? FRESH;
  const rest = without(states, id);
  return acting || clearing || started || sent ? { ...rest, [id]: { ...FRESH, acting, clearing, started, sent } } : rest;
};

/**
 * The ask on screen in each chat, and what its last press said. Turning a phone past 768 px draws the chat anew: the new
 * strip mounts before the old one has cleaned up, finds this, and goes on with the same ask. After any other way out of
 * the chat it is gone, and the strip starts at its first ask.
 */
const onScreenIn = new Map<string, { id: string; state?: AskState }>();
/** A press on its way ends in the strip that sent it, so the new one doesn't wait for it. */
const keptStates = (kept?: { id: string; state?: AskState }): AskStates => (kept?.state ? { [kept.id]: { ...kept.state, acting: false, clearing: false, started: false } } : {});

/** About two lines of the ask. With less room than this for the text, the whole strip scrolls instead. */
const MIN_TEXT_PX = 44;
/** The fade at the top of scrolled text (--kw-fade-t in modern.css). */
const TOP_FADE_PX = 12;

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
  // Text above the view fades out under the heading, as the text below does at the bottom (`useMoreBelow`).
  const markAbove = () => {
    if (ref.current) ref.current.dataset.moreAbove = String(ref.current.scrollTop > 1);
  };
  const measure = () => {
    const el = ref.current;
    const all = box();
    if (!el || !all) return;
    markAbove();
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
  useLayoutEffect(() => {
    if (!error) return;
    const scroller = whole ? box() : ref.current;
    const block = ref.current?.querySelector('[data-strip-error]');
    if (!scroller || !block) return;
    const view = scroller.getBoundingClientRect();
    const at = block.getBoundingClientRect();
    // One taller than the view shows its start, below the fade.
    if (at.bottom > view.bottom) scroller.scrollTop += Math.min(at.bottom - view.bottom, at.top - view.top - (whole ? 0 : TOP_FADE_PX));
  }, [error, itemId, whole]);

  return (
    <div
      ref={ref}
      data-strip-text
      onScroll={markAbove}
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
export const NeedsYouStrip: React.FC<NeedsYouStripProps> = ({ asks: open, onCards, onAction, onDismiss, onShow, onOpenInbox, focusKey, opensOn, hereKey, phone, waitTurn, elsewhere, now, sentWaitMs = SENT_WAIT_MS }) => {
  const asks = onCards?.length ? open.filter((a) => !(a.kind === 'stopped' && a.message_id && onCards.includes(a.message_id))) : open;
  const [index, setIndex] = useState(0);
  const [kept] = useState(() => onScreenIn.get(hereKey ?? ''));
  const shownId = useRef<string | null>(kept?.id ?? null);
  const [states, setStates] = useState(() => keptStates(kept));
  // A second press before the first re-renders: the state isn't set yet, so refs hold the locks, by ask.
  const actLocks = useRef(new Set<string>());
  const clearLocks = useRef(new Set<string>());
  // Sent asks waiting for their close event.
  const sentTimers = useRef(new Map<string, number>());
  const actionRef = useRef<HTMLButtonElement | null>(null);
  const sectionRef = useRef<HTMLElement | null>(null);
  const hadFocus = useRef(false);
  const hadKeyFocus = useRef(false);
  const [narrow, setNarrow] = useState(false);
  /** A phone held upright, as `max-[479px]:` in the classes below. */
  const upright = useMedia('(max-width: 479px)');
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

  // Another chat starts at its first ask. In an open one the ask on screen stays, whatever arrives. While the last chat's
  // strip fades out it is still that chat's, so its ask stays too.
  const shownIn = useRef(hereKey);
  const at = (id: string | null) => shown.findIndex((a) => a.id === id);
  // The tapped ask, until the person steps on. When its own card comes on screen it leaves the strip, which then shows
  // the first one, not a neighbour nobody chose.
  const tapped = useRef<string | null>(null);
  const toItsCard = !!tapped.current && shownId.current === tapped.current && at(tapped.current) < 0 && open.some((a) => a.id === tapped.current);
  const i = opensOn && asks.length ? Math.max(0, at(opensOn)) : asks.length && (shownIn.current !== hereKey || toItsCard) ? 0 : stripIndex(shown, shownId.current, index);
  const item = shown[i];
  useEffect(() => {
    if (i !== index) setIndex(i);
  }, [i, index]);
  useEffect(() => {
    if (asks.length) shownIn.current = hereKey;
  }, [asks.length, hereKey]);
  const itemId = item?.id ?? null;
  useEffect(() => {
    if (opensOn) tapped.current = opensOn;
    else if (itemId !== tapped.current) tapped.current = null;
  }, [opensOn, itemId]);
  const { acting, clearing, error, sent, started, skipped, gone, switched } = (itemId && states[itemId]) || FRESH;
  // The one place an ask's leftovers go, whether the person stepped away or the ask on screen changed by itself.
  useEffect(() => {
    shownId.current = itemId;
    if (itemId) return () => setStates((was) => left(was, itemId));
  }, [itemId]);
  // An ask that closed (or belongs to another chat now) waits for nothing. A press still on its way keeps its lock.
  useEffect(() => {
    const closed = (id: string) => id !== itemId && !asks.some((a) => a.id === id);
    for (const [id, timer] of sentTimers.current) {
      if (!closed(id)) continue;
      window.clearTimeout(timer);
      sentTimers.current.delete(id);
      actLocks.current.delete(id);
      note(id, { acting: false, started: false, sent: false });
    }
    const running = (id: string) => actLocks.current.has(id) || clearLocks.current.has(id);
    const drop = Object.keys(states).filter((id) => closed(id) && !running(id));
    if (drop.length) setStates((was) => drop.reduce(without, was));
  }, [asks, itemId, states]);
  useEffect(() => () => {
    for (const timer of sentTimers.current.values()) window.clearTimeout(timer);
  }, []);
  const onScreenState = itemId ? states[itemId] : undefined;
  useEffect(() => {
    if (!hereKey || !itemId) return;
    onScreenIn.set(hereKey, { id: itemId, state: onScreenState });
    return () => void onScreenIn.delete(hereKey);
  }, [hereKey, itemId, onScreenState]);
  /** Notes a press on its own ask, on screen or not. */
  const note = (id: string, change: Partial<AskState>) => setStates((was) => ({ ...was, [id]: { ...(was[id] ?? FRESH), ...change } }));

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
  const cleared = useRef(new Set<string>());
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
    const handled = [...cleared.current].filter((id) => was.ids.has(id) && !ids.has(id));
    if (handled.length) {
      for (const id of handled) cleared.current.delete(id);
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
  // The line keeps its place among the children, so it isn't drawn anew (losing its focus) as the strip above it goes.
  if (!item) return <>{live}{null}{away}</>;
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
  // Both can end after the person stepped to another ask: all they note goes to `id`, and only an ask still on
  // screen takes the focus or is spoken.
  const id = item.id;
  const onScreen = () => shownId.current === id;
  /**
   * A button is switched off while it works, and the browser takes the focus off it. After a failure it gets the focus
   * back, if it had it before and the person didn't move it or step on. Nothing scrolls for it: the error comes into view.
   */
  const keepPlace = (button: HTMLButtonElement) => {
    const had = document.activeElement === button;
    return () => {
      if (had) focusAfterRender(() => (onScreen() && document.activeElement === document.body ? button : null), { preventScroll: true });
    };
  };
  const clear = async (button: HTMLButtonElement) => {
    if (clearLocks.current.has(id) || leaving) return;
    const giveBack = keepPlace(button);
    clearLocks.current.add(id);
    note(id, { error: null, clearing: true });
    cleared.current.add(id);
    try {
      const r = await onDismiss(item);
      const use = r && typeof r === 'object' && 'use' in r ? (r as { use: AskAction }).use : null;
      if (use) {
        // Not an error: this ask is resolved on its own card, so the button goes there.
        cleared.current.delete(id);
        note(id, { switched: use });
        if (onScreen()) focusAfterRender(() => actionRef.current);
      }
    } catch (e) {
      cleared.current.delete(id);
      note(id, { error: { plain: failPlain('dismiss', e, bot), problem: 'strip-mark-handled' } });
      giveBack();
    } finally {
      clearLocks.current.delete(id);
      note(id, { clearing: false });
    }
  };
  const act = async (button: HTMLButtonElement) => {
    if (actLocks.current.has(id) || clearLocks.current.has(id) || leaving || !action) return;
    if (gone) return onOpenInbox?.(item);
    // A bot blocked on the person's answer: nothing to send, the answer goes in the message box (bot-remembers-minors d).
    if (action === 'reply') return focusComposer();
    const giveBack = keepPlace(button);
    actLocks.current.add(id);
    note(id, { error: null, sent: false, skipped: false, acting: true });
    let waiting = false;
    try {
      if (goTo) {
        const found = onShow ? await onShow(item) : true;
        if (!found) note(id, { gone: true });
      } else {
        const r = await onAction(item, action);
        if (r === 'skipped') {
          // Nothing was sent, and the button comes back. Not now on a Retry needs no words.
          if (action === 'run_again') {
            note(id, { skipped: true });
            if (onScreen()) setSaid(RUN_AGAIN_SKIPPED);
          } else if (onScreen()) focusAfterRender(() => actionRef.current);
        } else if (resolving) {
          // Sent: wait for the close event. Still open after 5 s, the button comes back with a note.
          // Closed already while another ask is on screen: nothing to wait for.
          waiting = onScreen() || prevAsks.current.some((a) => a.id === id);
          if (!waiting) return;
          if (action === 'run_again') {
            note(id, { acting: false, started: true, sent: true });
            if (onScreen()) setSaid('Started.');
          }
          const timer = window.setTimeout(() => {
            sentTimers.current.delete(id);
            actLocks.current.delete(id);
            note(id, { acting: false, started: false, sent: true });
          }, sentWaitMs);
          sentTimers.current.set(id, timer);
        }
      }
    } catch (e) {
      note(id, { error: { plain: failPlain(action, e, bot), problem: 'strip-action-failed' } });
      giveBack();
    } finally {
      if (!waiting) {
        actLocks.current.delete(id);
        note(id, { acting: false });
      }
    }
  };

  const stacked = phone || narrow;
  // Neither answer is the likelier one until the person has checked: on a phone both buttons get the same width.
  const even = phone && !gone && checkBeforeRetry(item, action);
  // Below 390 px, Mark handled beside a short label: the same width for both leaves room for its whole check icon.
  const tight = phone && resolving && !gone && !stopHere;
  // With Stop as a third button, up to 479 px: the main one has a row of its own, and the other two share the row below.
  const twoRows = phone && upright && clearable && !!stopHere && !!action;
  const inColumn = phone && (action === 'browser' || action === 'tools') && !gone;
  // Beside a longer label ("Answer <bot>") below 390 px, Mark handled is only as wide as its words: the name gets the rest.
  // From there to 479 px the name may come nearer to its button's edges before it ends in "…". The 30 px are what the usual
  // padding and border take, so both buttons stay as wide as they were.
  const wordsOnly = phone && !!action && !stopHere && !even && !tight && !inColumn;
  // Beside Stop alone ("Go to the question") the main button takes a bit more of the row there.
  const besideStop = phone && !!stopHere && !clearable && !inColumn;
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

  const handledButton = clearable && (
    <button
      key="handled"
      type="button"
      data-strip-dismiss
      disabled={clearing || leaving}
      aria-busy={clearing || undefined}
      aria-label={markHandledName(bot, !!item.prepush_hold)}
      title={markHandledHint(bot, !!item.prepush_hold)}
      onClick={(e) => void clear(e.currentTarget)}
      className={`kw-btn-ghost ${btnH} ${phone ? 'flex-1' : ''} ${even || twoRows ? 'px-2' : tight ? 'max-[389px]:px-2' : wordsOnly ? 'max-[389px]:flex-none max-[389px]:px-2' : ''} disabled:opacity-60 disabled:cursor-default`}
    >
      {clearing ? <Loader2 size={13} aria-hidden="true" className="kw-dict-spin shrink-0" /> : <Check size={13} aria-hidden="true" className={even || twoRows ? 'shrink-0' : tight ? 'max-[389px]:shrink-0' : wordsOnly ? 'max-[389px]:hidden' : undefined} />}
      {clearing ? (phone ? 'Marking…' : 'Marking handled…') : MARK_HANDLED}
    </button>
  );
  const stopButton = stopHere && (
    <button
      key="stop"
      type="button"
      data-strip-stop=""
      disabled={leaving}
      onClick={stopHere.onStop}
      className={`kw-btn-ghost ${btnH} ${phone ? 'flex-1' : ''} ${twoRows ? 'px-2' : ''} whitespace-nowrap disabled:opacity-60 disabled:cursor-default`}
    >
      <Square size={10} aria-hidden="true" className="fill-current shrink-0" />
      {stopHere.stopLabel || 'Stop'}
    </button>
  );
  const mainButton = action && (
    <button
      key="main"
      ref={actionRef}
      type="button"
      data-strip-action={gone ? 'inbox' : action}
      disabled={busyAct || started || clearing || leaving}
      aria-busy={busyAct || undefined}
      aria-label={gone ? 'Open in Inbox' : actionName(action, bot)}
      aria-describedby={`${lineId} ${hintId}`}
      onClick={(e) => void act(e.currentTarget)}
      // Neither button is filled until the person has checked: Retry could send it a second time.
      className={`${!gone && checkBeforeRetry(item, action) ? 'kw-btn-ghost' : 'kw-btn-primary'} ${btnH} ${twoRows ? 'min-w-0 basis-full' : even ? 'flex-1 px-2' : phone ? `flex-[1.4] ${tight ? 'max-[389px]:flex-1 max-[389px]:px-2' : wordsOnly ? 'max-[479px]:min-w-0 max-[479px]:basis-[30px] max-[479px]:px-[3px] max-[389px]:px-1.5' : besideStop ? 'max-[389px]:flex-[1.7]' : ''}` : ''} whitespace-nowrap`}
    >
      {busyAct ? <Loader2 size={14} aria-hidden="true" className="kw-dict-spin shrink-0" /> : Icon && <Icon size={14} aria-hidden="true" className="shrink-0" />}
      {upright && action === 'reply' && !gone ? <span className="min-w-0 truncate">{label}</span> : label}
    </button>
  );
  const buttons = (
    <div
      data-strip-buttons
      // A held Enter keeps pressing. After a failure the button has the focus again, so each repeat would send once more.
      onKeyDown={(e) => {
        if (e.key === 'Enter' && e.repeat) e.preventDefault();
      }}
      className={phone ? `mt-2.5 flex shrink-0 gap-2 ${twoRows ? 'flex-wrap' : inColumn ? 'flex-col-reverse min-[480px]:flex-row' : ''}` : stacked ? 'mt-2 flex shrink-0 justify-end gap-2' : 'flex items-center gap-2 self-center row-start-2 col-start-2'}
    >
      {/* In the order they're seen, which is also the keyboard's. */}
      {twoRows ? [mainButton, handledButton, stopButton] : [handledButton, stopButton, mainButton]}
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
          phone ? 'max-h-[45vh]' : 'max-h-[min(240px,45vh)]'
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
              <div data-strip-error className="mt-1 pb-px">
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
