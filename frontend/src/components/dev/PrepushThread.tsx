// 0.8.0 B3: where pre-push cards live. One hook per space keeps the list (GET on open, one GET per
// `dev_prepush` event, and the list again after live updates were away or when the window comes
// back); the bot's thread shows that bot's cards, and the Inbox shows the ones that need the
// person. The Inbox item is derived here from `needs_you` (the server makes none:
// fresh-eyes-audit.md §4.6, open question 7), so it resolves as soon as the card moves on.

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Hand } from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import { PrepushCard } from './PrepushCard';
import { DevModeError } from '../../devMode';
import { READ_LIMIT_MS } from '../../readWithin';
import { rereadDue } from '../../threads';
import {
  PREPUSH_EVENT,
  inboxLine,
  mergeList,
  needsYou,
  prepushApi,
  pressedBefore,
  pushApproval,
  liveCard,
  storyOf,
  upsert,
  type PrepushCard as Card,
} from '../../dev/prepush';

export interface PrepushEventDetail {
  space_id: string;
  id: string;
  kwant_id?: string;
  status?: string;
}

export interface PrepushState {
  cards: Card[];
  /** Ids that turned clear while this page was open (P2 shows, then folds). */
  live: ReadonlySet<string>;
  put: (c: Card) => void;
  /** Fetch one card again (after a 409, so the card shows where it really is). */
  refresh: (id: string) => Promise<void>;
  /** Read the list again: live updates were away, so an event may have been missed. Stable. */
  reread: () => void;
  /** 0.9.7: cards the person just retried or overrode. They leave Needs you at once, before the server answers. */
  acted: ReadonlySet<string>;
  /** Mark a card acted on (true) or put it back when the call failed (false). */
  setActed: (id: string, on: boolean) => void;
}

type Api = Pick<typeof prepushApi, 'list' | 'get'>;

/** Statuses the server still moves on from by itself or by a press. */
const OPEN: ReadonlySet<Card['status']> = new Set(['checking', 'blocked', 'failed', 'overridden']);

export function usePrepushCards(spaceId: string, on: boolean, api: Api = prepushApi): PrepushState {
  const [cards, setCards] = useState<Card[]>([]);
  const [live, setLive] = useState<ReadonlySet<string>>(new Set());
  const [acted, setActedState] = useState<ReadonlySet<string>>(new Set());
  const setActed = useCallback((id: string, on: boolean) => {
    setActedState((s) => {
      if (s.has(id) === on) return s;
      const n = new Set(s);
      if (on) n.add(id);
      else n.delete(id);
      return n;
    });
  }, []);
  const seen = useRef(new Map<string, string>());
  // The list as it is now, for the reads below; `cards` is the same list, for drawing.
  const now = useRef<Card[]>([]);
  const show = useCallback((next: Card[]) => {
    now.current = next;
    setCards(next);
  }, []);
  // A list or card load that failed: load the list again on the next event or window focus, so a
  // card waiting for the person doesn't stay hidden until its own next event (Ada Later 1).
  const stale = useRef(false);
  const alive = useRef<() => boolean>(() => false);
  const loadRef = useRef<() => void>(() => undefined);
  const reread = useCallback(() => loadRef.current(), []);
  /** Cards that came in while a list was loading: newer than that list, unless its copy says otherwise. */
  const during = useRef(new Set<string>());
  /** Replacements already asked for since the last list, so one that is gone isn't asked for again and again. */
  const followed = useRef(new Set<string>());

  const put = useCallback((c: Card) => {
    // An answer that was overtaken by a newer one never puts the older card back.
    const have = now.current.find((x) => x.id === c.id);
    if (have && (have.updated_at ?? 0) > (c.updated_at ?? 0)) return;
    during.current.add(c.id);
    const before = seen.current.get(c.id);
    seen.current.set(c.id, c.status);
    if (c.status === 'clear' && before !== undefined && before !== 'clear') setLive((s) => new Set(s).add(c.id));
    show(upsert(now.current, c));
  }, [show]);

  const refresh = useCallback(
    async (id: string) => {
      const ok = alive.current;
      try {
        const c = await api.get(id);
        if (ok()) put(c);
      } catch (e) {
        // A card that is gone won't come back with the list.
        if (ok() && !(e instanceof DevModeError && e.status === 404)) stale.current = true;
      }
    },
    [api, put],
  );

  useEffect(() => {
    show([]);
    setLive(new Set());
    setActedState(new Set());
    seen.current = new Map();
    stale.current = false;
    if (!on || !spaceId) {
      alive.current = () => false;
      return;
    }
    let on_ = true;
    const isAlive = () => on_;
    alive.current = isAlive;
    let run = 0;
    let limit = 0;
    let loading = false;
    let again = false;
    let last = 0;
    const load = () => {
      // Asked for during a load: that answer may be from before the missed event, so read once more after it.
      if (loading) {
        again = true;
        return;
      }
      loading = true;
      again = false;
      stale.current = false;
      last = Date.now();
      during.current = new Set();
      const mine = ++run;
      const done = (ok: boolean) => {
        window.clearTimeout(limit);
        if (!ok) stale.current = true;
        loading = false;
        if (again) load();
      };
      // A request the computer slept through may never answer. It doesn't hold back the next read, and an answer
      // that comes late after all (the person signed in first) still counts for what isn't known better by then.
      limit = window.setTimeout(() => done(false), READ_LIMIT_MS);
      const current = () => on_ && loading && mine === run;
      api.list(spaceId).then(
        (list) => {
          if (!on_) return;
          const late = !current();
          const at = new Map(now.current.map((c) => [c.id, c.updated_at ?? 0]));
          const known = (c: Card) => (late || during.current.has(c.id)) && at.has(c.id) && at.get(c.id)! >= (c.updated_at ?? 0);
          const next = mergeList(now.current, list.filter((c) => !known(c)));
          // A card that turned clear while nobody watched is folded, like any other from before.
          for (const c of next) seen.current.set(c.id, c.status);
          followed.current = new Set();
          show(next);
          if (late) return;
          // The list holds the newest cards only: an older one still shown as open is read by itself.
          const listed = new Set(list.map((c) => c.id));
          for (const c of next) if (OPEN.has(c.status) && !listed.has(c.id) && !during.current.has(c.id)) void refresh(c.id);
          done(true);
        },
        () => {
          if (current()) done(false);
        },
      );
    };
    loadRef.current = load;
    load();
    const onEvent = (e: Event) => {
      const d = (e as CustomEvent<PrepushEventDetail>).detail;
      if (!d || d.space_id !== spaceId || typeof d.id !== 'string') return;
      if (stale.current) load();
      void refresh(d.id);
    };
    // The window is back in front (or the tab is shown again): the page may have slept through an event.
    const onBack = () => {
      const hidden = document.visibilityState === 'hidden';
      if ((stale.current && !hidden) || rereadDue(last, Date.now(), hidden)) load();
    };
    window.addEventListener(PREPUSH_EVENT, onEvent);
    window.addEventListener('focus', onBack);
    document.addEventListener('visibilitychange', onBack);
    return () => {
      on_ = false;
      window.clearTimeout(limit);
      loadRef.current = () => undefined;
      if (alive.current === isAlive) alive.current = () => false;
      window.removeEventListener(PREPUSH_EVENT, onEvent);
      window.removeEventListener('focus', onBack);
      document.removeEventListener('visibilitychange', onBack);
    };
  }, [spaceId, on, api, refresh, show]);

  // A replaced card points at the newer one. When that one isn't here (its own event was missed), get it.
  useEffect(() => {
    const have = new Set(cards.map((c) => c.id));
    for (const c of cards) {
      const to = c.superseded_by;
      if (!to || have.has(to) || followed.current.has(to)) continue;
      followed.current.add(to);
      void refresh(to);
    }
  }, [cards, refresh]);

  return { cards, live, put, refresh, reread, acted, setActed };
}

/** How many of a bot's cards the thread shows: the newest few, oldest first like the chat. */
export const THREAD_CARDS = 3;

export function threadCards(cards: Card[], kwantId: string): Card[] {
  const own = cards
    .filter((c) => c.kwant_id === kwantId)
    .slice()
    .sort((a, b) => (b.created_at ?? 0) - (a.created_at ?? 0));
  const shown = new Set(own.slice(0, THREAD_CARDS));
  // A replaced card never stands without the one that counts: a bot can push an older commit again, and that older
  // card is then the live one.
  for (const c of [...shown]) if (c.status === 'superseded') shown.add(liveCard(c, cards));
  return own.filter((c) => shown.has(c)).reverse();
}

type ApprovalLike = Parameters<typeof pushApproval>[1][number];

/** Scroll to a card in the open chat and ring it, like an Inbox item does (none under reduced motion, in CSS). */
export function jumpToCard(id: string): void {
  const el = document.getElementById(`prepush-${id}`);
  if (!el) return;
  el.scrollIntoView?.({ block: 'center' });
  el.classList.remove('kw-prepush-flash');
  void el.offsetWidth;
  el.classList.add('kw-prepush-flash');
  window.setTimeout(() => el.classList.remove('kw-prepush-flash'), 1300);
}

export const PrepushThread: React.FC<{
  cards: Card[];
  bot: string;
  live: ReadonlySet<string>;
  onOverride?: (c: Card, reason: string) => Promise<void>;
  /** 0.9.7: every card of the space, so a pressed card can follow the new push its retry led to. */
  all?: Card[];
  /** The chat's pending approvals: a floor or payment approval the pressed push still needs is linked. */
  approvals?: readonly ApprovalLike[];
  onOpenApproval?: (id: string) => void;
  /** Open a card that isn't in this chat: another bot can have made the newer push of the same branch. */
  onOpenCard?: (c: Card) => void;
  /** errors-once IR-03: a card's "Send again" for the chat message to the bot that didn't go. */
  onSendAgain?: (message: string) => Promise<boolean>;
}> = ({ cards, bot, live, onOverride, all, approvals = [], onOpenApproval, onOpenCard, onSendAgain }) => {
  if (cards.length === 0) return null;
  const every = all ?? cards;
  return (
    <section aria-label={`Checks before ${bot} pushes`} data-prepush-thread className="space-y-2">
      {cards.map((c) => {
        const story = storyOf(c, every, bot, pushApproval(c, approvals));
        const after = pressedBefore(c, every);
        return (
          <div
            key={c.id}
            id={`prepush-${c.id}`}
            // errors-said-once B3 (Mira, fix 2): "Open the check" from the keyboard focuses the card itself; the ring
            // shows only for keyboard focus.
            tabIndex={-1}
            aria-label={`Check before ${bot} pushes ${c.branch}`}
            className="relative max-w-[640px] scroll-mt-4 rounded-xl outline-none focus-visible:ring-2 focus-visible:ring-sky-400"
          >
            <PrepushCard
              card={c}
              bot={bot}
              live={live.has(c.id)}
              onOverride={onOverride}
              onSendAgain={onSendAgain}
              story={story}
              after={after}
              onOpenCard={(id) => {
                // Round 3: a "newer" link lands on the live card, never on one that is itself replaced.
                const t = every.find((x) => x.id === id);
                const to = t ? liveCard(t, every) : null;
                if (to && !cards.some((x) => x.id === to.id)) onOpenCard?.(to);
                else jumpToCard(to ? to.id : id);
              }}
              onOpenApproval={onOpenApproval}
            />
          </div>
        );
      })}
    </section>
  );
};

/** The Inbox's "Needs you" rows for pushes waiting on the person (Mira P4). */
export const PrepushNeedsYou: React.FC<{
  cards: Card[];
  names: Record<string, string>;
  onOpen: (c: Card) => void;
  acted?: ReadonlySet<string>;
  /** How many rows wait on the person, for the page's Needs you count. */
  onWaiting?: (n: number) => void;
}> = ({ cards, names, onOpen, acted, onWaiting }) => {
  const list = needsYou(cards, acted);
  const waitingN = list.length;
  // M1 (Mira): the Needs you count includes this strip's rows. A cleanup reports 0 when it unmounts.
  useEffect(() => {
    onWaiting?.(waitingN);
    return () => onWaiting?.(0);
  }, [waitingN, onWaiting]);
  if (list.length === 0) return null;
  return (
    <section aria-labelledby="needs-prepush-h" data-needs-prepush data-needs-you>
      {/* E1: a row of the Needs you list, so the heading is for screen readers only. */}
      <h3 id="needs-prepush-h" className="sr-only">
        Needs you: pushes
      </h3>
      <ul role="list" className="space-y-2">
        {list.map((c) => {
          const who = names[c.kwant_id] || 'A bot';
          return (
          <li key={c.id}>
            <button
              type="button"
              data-needs-prepush-item={c.id}
              onClick={() => onOpen(c)}
              className="kw-card-interactive flex min-h-11 w-full items-start gap-3 p-4 text-left"
            >
              <span className="mt-0.5 shrink-0" aria-hidden="true">
                <ModernAvatar role={who} name={who} size={32} kwantId={c.kwant_id} mood="needs_you" moodText={`${who}: needs you`} />
              </span>
              <span className="min-w-0 flex-1">
                {/* S1 (Mira): the item-row layout. Name line, then the status line (no chip: the list is already Needs you). */}
                <span className="block truncate text-meta font-semibold text-zinc-300">{who}</span>
                <span className="mt-0.5 flex items-center gap-1 text-meta font-semibold text-warn" data-row-status>
                  <Hand size={12} strokeWidth={2.25} aria-hidden="true" />
                  Push waiting
                </span>
                <span className="mt-1.5 block text-ui text-zinc-100 [overflow-wrap:anywhere]" data-row-sentence>{inboxLine(c, who)}</span>
                {/* One item per branch: the branch goes under the line at every width, since it is what tells two items apart (Mira FIX 5). */}
                <code data-needs-branch title={c.branch} className="dv-sha mt-1 inline-block max-w-full truncate align-top">{c.branch}</code>
              </span>
            </button>
          </li>
          );
        })}
      </ul>
    </section>
  );
};
