import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { ArrowUpRight, ChevronDown, Square } from 'lucide-react';
import { formatElapsed } from '../workingStrip';
import { HEAD_FIT_EVENT } from '../headerFit';
import { monitorPillLabel, type MonitorRow } from '../monitor';
import { ModernAvatar } from './ModernAvatar';

// new-look-monitor B2a (audit.md §4 Monitor, mockups/2/monitor-1440): the "N working · View" pill at the top right of
// Main, and its popover, "Running now": one row per bot with a running turn, with its face, what it's doing, how long
// it has run, Open (go to that chat) and Stop (the same stop path as the chat's own). Nothing is drawn at 0. Needs-you
// items are never listed: the Needs you row holds the one count. Esc closes and returns focus to the pill; Tab stays
// inside while it is open.

export interface MonitorBot {
  id: string;
  name: string;
  avatar_sprite: string;
}

export interface WorkingMonitorProps<K extends MonitorBot> {
  rows: MonitorRow<K>[];
  onOpen: (row: MonitorRow<K>) => void;
  /** Resolves with an error line when it couldn't stop. */
  onStop: (row: MonitorRow<K>) => Promise<string | void> | string | void;
  /** Tests: a fixed clock. */
  now?: () => number;
}

/** How many faces the pill shows before it lets the count speak. */
const PILL_FACES = 3;
/** A Stop whose turn hasn't ended by then (its end was missed, or the cancel didn't take) can be pressed again. */
export const STOP_RETRY_MS = 10_000;
/** The room kept beside the open list: half of the 2rem its max width leaves free. */
const EDGE = 16;
/** The chat's sheet (ChatView), which clips what is inside it. */
const SHEET = '[data-main-sheet]';
/** What a row's Stop is tied to: its turn, so a bot's next turn gets a fresh Stop. */
const stopKey = (r: { turn: { turn_id: string } | null }) => r.turn?.turn_id ?? '';

export function WorkingMonitor<K extends MonitorBot>({ rows, onOpen, onStop, now = Date.now }: WorkingMonitorProps<K>) {
  const [open, setOpen] = useState(false);
  // Bot id -> the turn its Stop was pressed for (Rigel S1): a row whose turn changed is stoppable again.
  const [stopping, setStopping] = useState<Record<string, string>>({});
  const retry = useRef(new Map<string, number>());
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [clock, setClock] = useState(now);
  // A bot first seen without a server start time counts from when it showed up here.
  const firstSeen = useRef(new Map<string, number>());
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const headId = useId();
  const popId = useId();
  // How far the open list moves right of the pill's edge to stay on screen. On a phone + and search sit to the pill's
  // right, so a list lined up with the pill ran off the left edge and cut off the faces and names.
  const [shift, setShift] = useState(0);
  // The list's widest size when the chat sheet is narrower than the list; 0 leaves its own width.
  const [cap, setCap] = useState(0);
  const n = rows.length;

  for (const r of rows) if (!firstSeen.current.has(r.kwant.id)) firstSeen.current.set(r.kwant.id, now());
  const ids = rows.map((r) => r.kwant.id).join(',');
  // Each row's bot and turn: a Stop is cleared when its bot leaves or moves on to another turn.
  const keys = rows.map((r) => `${r.kwant.id}:${stopKey(r)}`).join(',');
  useEffect(() => {
    const live = new Set(ids ? ids.split(',') : []);
    for (const id of [...firstSeen.current.keys()]) if (!live.has(id)) firstSeen.current.delete(id);
    setErrors((e) => Object.fromEntries(Object.entries(e).filter(([id]) => live.has(id))));
  }, [ids]);
  useEffect(() => {
    const current = new Map(rows.map((r) => [r.kwant.id, stopKey(r)]));
    setStopping((s) => {
      const kept = Object.fromEntries(Object.entries(s).filter(([id, turn]) => current.get(id) === turn));
      return Object.keys(kept).length === Object.keys(s).length ? s : kept;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keys]);
  useEffect(() => () => retry.current.forEach((t) => window.clearTimeout(t)), []);

  const close = (refocus = true) => {
    setOpen(false);
    if (refocus) btn.current?.focus();
  };
  // The last bot finished while it was open: close, and keep focus off the page body.
  useEffect(() => {
    if (n === 0 && open) setOpen(false);
  }, [n, open]);

  useEffect(() => {
    if (!open) return;
    setClock(now());
    const tick = window.setInterval(() => setClock(now()), 1000);
    const first = pop.current?.querySelector<HTMLElement>('button:not([disabled])');
    (first ?? pop.current)?.focus({ preventScroll: true });
    const away = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!pop.current?.contains(t) && !btn.current?.contains(t)) setOpen(false);
    };
    document.addEventListener('pointerdown', away, true);
    return () => {
      window.clearInterval(tick);
      document.removeEventListener('pointerdown', away, true);
    };
  }, [open]);

  // In a chat on desktop the list sits inside the chat's sheet, which cuts off whatever crosses its edges (next to the
  // sidebar, the faces and names). Elsewhere, as on the phone's lists, the window is the edge.
  const place = () => {
    const list = pop.current;
    if (!btn.current || !list) return;
    const sheet = btn.current.closest(SHEET)?.getBoundingClientRect();
    // Its width without the cap, so it grows back when there is room again. offsetWidth: the opening animation
    // doesn't change it. The list is `transition-none`: under reduced motion look.css gives everything a 0.01ms
    // transition, so this would still read the capped width, and the cap would switch on and off without end.
    const capped = list.style.maxWidth;
    list.style.maxWidth = '';
    const own = list.offsetWidth;
    list.style.maxWidth = capped;
    const room = sheet ? Math.floor(sheet.width - 2 * EDGE) : own;
    const width = Math.min(own, room);
    const left = btn.current.getBoundingClientRect().right - width;
    setCap(width < own ? width : 0);
    setShift(Math.max(0, Math.ceil((sheet?.left ?? 0) + EDGE - left)));
  };
  // Before paint, so the list never shows in the wrong place first; again on each tick, in case the pill moved.
  useLayoutEffect(() => {
    if (open) place();
  });
  useEffect(() => {
    if (!open) return;
    window.addEventListener('resize', place);
    // A phone fires resize a frame before it lays the page out at the new width: the list's own size says when it has.
    const seen = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(place);
    if (pop.current) seen?.observe(pop.current);
    // The sheet changes size without a window resize when the sidebar folds or the Panel opens.
    const sheet = btn.current?.closest(SHEET);
    if (sheet) seen?.observe(sheet);
    return () => {
      window.removeEventListener('resize', place);
      seen?.disconnect();
    };
  }, [open]);

  // The chat header gave way or got its words back: the pill is somewhere else now.
  useEffect(() => {
    const header = open ? btn.current?.closest('[data-chat-header]') : null;
    header?.addEventListener(HEAD_FIT_EVENT, place);
    return () => header?.removeEventListener(HEAD_FIT_EVENT, place);
  }, [open]);

  if (n === 0) return null;

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
      return;
    }
    if (e.key !== 'Tab') return;
    // Focus trap: Tab and Shift+Tab cycle through the popover's own buttons.
    const list = Array.from(pop.current?.querySelectorAll<HTMLElement>('button:not([disabled])') ?? []);
    if (!list.length) return;
    const i = list.indexOf(document.activeElement as HTMLElement);
    const next = e.shiftKey ? (i <= 0 ? list.length - 1 : i - 1) : i === -1 || i === list.length - 1 ? 0 : i + 1;
    e.preventDefault();
    list[next].focus();
  };

  const unstop = (id: string, turn: string) =>
    setStopping((s) => {
      if (s[id] !== turn) return s;
      const { [id]: _, ...rest } = s;
      return rest;
    });
  const stop = async (r: MonitorRow<K>) => {
    const id = r.kwant.id;
    const turn = stopKey(r);
    if (id in stopping && stopping[id] === turn) return;
    setStopping((s) => ({ ...s, [id]: turn }));
    setErrors((e) => {
      const { [id]: _, ...rest } = e;
      return rest;
    });
    window.clearTimeout(retry.current.get(id));
    const err = await onStop(r);
    if (typeof err === 'string' && err) {
      unstop(id, turn);
      setErrors((e) => ({ ...e, [id]: err }));
      return;
    }
    // Still listed on the same turn after a while: the end was missed or the cancel didn't take. Let it be pressed again.
    retry.current.set(id, window.setTimeout(() => unstop(id, turn), STOP_RETRY_MS));
  };

  const faces = rows.slice(0, PILL_FACES);
  const names = rows.map((r) => r.kwant.name).join(', ');
  return (
    <div className="relative shrink-0" data-monitor>
      <button
        ref={btn}
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        aria-haspopup="dialog"
        aria-controls={open ? popId : undefined}
        aria-label={`${monitorPillLabel(n)}: ${names}. View what's running`}
        title={`Running now: ${names}`}
        data-monitor-pill={n}
        className={`relative inline-flex h-8 items-center gap-1.5 rounded-full border after:absolute after:inset-x-0 after:-inset-y-1.5 after:content-[''] after:min-h-11 pl-1 pr-2.5 text-meta font-medium transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 ${
          open ? 'border-sky-300/50 bg-sky-400/20 text-sky-100' : 'border-sky-300/30 bg-sky-400/10 text-sky-200 hover:bg-sky-400/15 hover:text-sky-100'
        }`}
      >
        <span className="flex gap-0.5" aria-hidden="true" data-fit-pill-faces="">
          {faces.map((r) => (
            <span key={r.kwant.id} className="inline-flex rounded-md">
              <ModernAvatar role={r.kwant.avatar_sprite} name={r.kwant.name} size={20} kwantId={r.kwant.id} />
            </span>
          ))}
        </span>
        <span className="whitespace-nowrap">
          {n}
          <span data-fit-pill-word=""> working</span>
          <span className="text-sky-300/80 [@media(max-width:767px)]:hidden" data-fit-pill-view=""> · View</span>
        </span>
        <ChevronDown size={12} aria-hidden="true" className={`transition-transform motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} />
      </button>
      {open && (
        <div
          ref={pop}
          id={popId}
          role="dialog"
          aria-labelledby={headId}
          tabIndex={-1}
          data-monitor-popover
          onKeyDown={onKey}
          style={shift || cap ? { right: shift ? -shift : undefined, maxWidth: cap || undefined } : undefined}
          className="absolute right-0 top-full z-50 mt-2 w-[26rem] max-w-[calc(100vw-2rem)] rounded-2xl border border-hairline-strong bg-surface-raised p-3 shadow-float focus:outline-none transition-none animate-[t-rise_140ms_ease-out] motion-reduce:animate-none"
        >
          <div className="flex items-baseline justify-between px-1 pb-2">
            <h2 id={headId} className="text-ui font-semibold text-zinc-50">
              Running now
            </h2>
            <span className="text-meta text-zinc-400">{n} in this space</span>
          </div>
          <ul className="flex max-h-[min(28rem,70vh)] flex-col gap-2 overflow-y-auto overscroll-contain" aria-label="Running now">
            {rows.map((r) => {
              const id = r.kwant.id;
              const since = r.since ?? firstSeen.current.get(id) ?? clock;
              const busy = id in stopping && stopping[id] === stopKey(r);
              return (
                <li key={id} data-monitor-row={id} className="rounded-xl border border-hairline bg-surface-main/60 p-3">
                  <div className="flex items-start gap-2.5">
                    <ModernAvatar role={r.kwant.avatar_sprite} name={r.kwant.name} size={24} kwantId={id} className="mt-0.5 shrink-0 rounded-md" />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-baseline gap-2">
                        <span className="truncate text-ui font-semibold text-zinc-50">{r.kwant.name}</span>
                        <span className="ml-auto shrink-0 tabular-nums text-meta text-zinc-400" data-monitor-elapsed="">
                          <span className="sr-only">running for </span>
                          {formatElapsed(Math.max(0, clock - since))}
                        </span>
                      </div>
                      {/* Mira S1: Open and Stop sit on the busy line, so a row is two lines, not three. */}
                      <div className="mt-1 flex items-center gap-2">
                        <p className="min-w-0 flex-1 truncate text-meta text-zinc-300" title={r.title ?? r.line} data-monitor-line="">
                          {r.line}
                        </p>
                        <button
                          type="button"
                          onClick={() => {
                            close(false);
                            onOpen(r);
                          }}
                          aria-label={`Open ${r.kwant.name}'s chat`}
                          data-monitor-open={id}
                          className="inline-flex h-7 min-w-[24px] shrink-0 items-center gap-1 rounded-lg border border-hairline-strong px-2.5 text-meta font-medium text-zinc-200 hover:bg-ink/[0.06] hover:text-zinc-50 kw-focus"
                        >
                          <ArrowUpRight size={12} aria-hidden="true" />
                          Open
                        </button>
                        <button
                          type="button"
                          onClick={() => void stop(r)}
                          // aria-disabled, not disabled: a disabled button would drop keyboard focus to the page body
                          aria-disabled={busy || undefined}
                          aria-label={busy ? `Stopping ${r.kwant.name}` : `Stop ${r.kwant.name}`}
                          data-monitor-stop={id}
                          className="inline-flex h-7 min-w-[5.5rem] justify-center shrink-0 items-center gap-1 rounded-lg border border-bad/30 bg-bad/10 px-2.5 text-meta font-medium text-bad hover:bg-bad/15 aria-disabled:cursor-default aria-disabled:opacity-60 kw-focus"
                        >
                          <Square size={10} className="fill-current" aria-hidden="true" />
                          {busy ? 'Stopping…' : 'Stop'}
                        </button>
                      </div>
                    </div>
                  </div>
                  {errors[id] && (
                    <p role="alert" className="mt-2 text-meta text-bad" data-monitor-error="">
                      {errors[id]}
                    </p>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}
