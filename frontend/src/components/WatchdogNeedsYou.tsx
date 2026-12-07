import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { BellOff, Check, ChevronDown, CircleStop, ExternalLink, Info, Lock, Undo2 } from 'lucide-react';
import { Button } from './Button';
import { ModernAvatar } from './ModernAvatar';
import { localClock } from '../clock';
import { useInbox } from '../inboxStore';
import {
  FIRST_ROWS,
  MUTE_CHOICES,
  UNDO_MS,
  WHERE,
  WatchdogApi,
  WatchdogFinding,
  WatchdogMute,
  calmLine,
  evidenceParts,
  muteUntil,
  ruleShort,
  watchdogApi,
  whenLong,
  whyLine,
} from '../watchdog';

/** Where Open goes: the finding's chat, and the message in it when the bot has posted there. */
export interface WatchdogOpenTarget {
  kind: 'thread' | 'channel' | 'direct';
  id: string;
  message_id: string | null;
  bot_id: string;
}

// The watchdog's own mark (Mira's design.md "kwant feel"): a 7x7 pixel dog face in currentColor.
const DOG = ['#.....#', '##...##', '#######', '#.###.#', '#######', '.##.##.', '..###..'];
export const WatchdogMark: React.FC<{ size?: number }> = ({ size = 14 }) => (
  <svg width={size} height={size} viewBox="0 0 7 7" aria-hidden="true" className="shrink-0" shapeRendering="crispEdges" data-watchdog-mark>
    {DOG.flatMap((r, y) => [...r].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width="1" height="1" fill="currentColor" /> : null)))}
  </svg>
);

/** Details' When; the "(08:00 UTC)" part never breaks inside. */
const When: React.FC<{ at: string }> = ({ at }) => {
  const w = whenLong(at);
  const i = w.lastIndexOf(' (');
  return i < 0 ? <>{w}</> : (
    <>
      {w.slice(0, i)} <span className="whitespace-nowrap">{w.slice(i + 1)}</span>
    </>
  );
};

/** Evidence as the server wrote it; every mask token is a small "hidden" pill (never the value, never dots). */
const Evidence: React.FC<{ text: string; full?: boolean }> = ({ text, full }) => {
  const parts = evidenceParts(text).map((p, i) =>
    p.mask ? (
      <span key={i} data-mask className="mx-0.5 inline-flex items-center gap-0.5 whitespace-nowrap rounded-full border border-hairline-strong bg-panel px-1.5 align-baseline font-sans font-semibold text-muted">
        <Lock size={10} aria-hidden="true" />
        hidden
      </span>
    ) : (
      <React.Fragment key={i}>{p.text}</React.Fragment>
    ),
  );
  // The box (padding, border) is on the outer element and the clamp on the inner one, so the clamp cuts at the text's
  // own edge and no sliver of a third line shows in the padding (QA F2). Two lines at every width (design.md).
  return (
    <div
      aria-label="What it sent or read, with keys hidden"
      data-watchdog-evidence={full ? 'full' : 'short'}
      className="mt-2 rounded-md border border-hairline bg-sunken px-2 py-1.5 font-mono text-meta text-ink2"
    >
      <span className={`[overflow-wrap:anywhere] ${full ? 'block whitespace-pre-wrap' : 'line-clamp-2'}`}>{parts}</span>
    </div>
  );
};

type Pending = ({ kind: 'dismiss' } | { kind: 'mute'; hours: number | null; done: string }) & { sent?: true };

const fade = 'motion-safe:animate-[kw-dd-in_160ms_ease-out]';

/**
 * cb5b watchdog-inbox-row: the watchdog's open findings as rows of the Inbox's Needs you list, after the other
 * strips. Built like GoalsNeedYou: reads on mount and on each Inbox load, reports its rows with `onWaiting`, and
 * renders nothing at all when nothing is open (no heading, no all-clear line). Newest first, 5 then "Show N more".
 * Dismiss and Mute are one tap with 6 s to undo; nothing is sent until then. Stop asks first.
 */
export const WatchdogNeedsYou: React.FC<{
  onWaiting?: (n: number) => void;
  onOpen?: (t: WatchdogOpenTarget) => void;
  onOpenTask?: (taskId: string) => void;
  refreshKey?: unknown;
  api?: WatchdogApi;
  now?: number;
  /** Tests only: how long Undo waits. */
  undoMs?: number;
}> = ({ onWaiting, onOpen, onOpenTask, refreshKey, api: apiProp, now, undoMs = UNDO_MS }) => {
  const api = useMemo(() => apiProp ?? watchdogApi(), [apiProp]);
  const loadKey = useInbox().data?.now ?? null;
  const [findings, setFindings] = useState<WatchdogFinding[]>([]);
  const [mutes, setMutes] = useState<WatchdogMute[]>([]);
  const [pending, setPending] = useState<Record<number, Pending>>({});
  const [leaving, setLeaving] = useState<Record<number, true>>({});
  const [errors, setErrors] = useState<Record<number, string>>({});
  const [details, setDetails] = useState<Record<number, true>>({});
  const [stopped, setStopped] = useState<Record<number, true>>({});
  const [confirm, setConfirm] = useState<number | null>(null);
  const [menu, setMenu] = useState<number | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [muteErr, setMuteErr] = useState<string | null>(null);
  const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>());
  const sends = useRef(new Map<number, () => void>());
  const focusAfter = useRef<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const alive = useRef(true);
  const findingsRef = useRef(findings);
  findingsRef.current = findings;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      // Leaving the page sends what is waiting for Undo, so a dismiss or mute is never lost.
      for (const t of timers.current.values()) clearTimeout(t);
      timers.current.clear();
      for (const s of sends.current.values()) s();
      sends.current.clear();
    };
  }, []);

  useEffect(() => {
    let live = true;
    void api.list().then((l) => {
      if (!live || !alive.current) return;
      // A row waiting for Undo keeps its place even when this read no longer has it.
      setFindings((prev) => {
        const keep = prev.filter((f) => timers.current.has(f.id) && !l.findings.some((g) => g.id === f.id));
        return [...l.findings, ...keep].sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || b.id - a.id);
      });
      setMutes(l.mutes);
    });
    return () => {
      live = false;
    };
  }, [api, refreshKey, loadKey]);

  const waitingN = findings.filter((f) => !pending[f.id]).length;
  // M1 (Mira): the Needs you count includes these rows; 0 when the section unmounts.
  useEffect(() => {
    onWaiting?.(waitingN);
    return () => onWaiting?.(0);
  }, [waitingN, onWaiting]);

  useLayoutEffect(() => {
    const target = focusAfter.current;
    if (!target || !root.current) return;
    focusAfter.current = null;
    if (target === 'heading') {
      const h = document.getElementById('inbox-needs');
      if (h) {
        if (!h.hasAttribute('tabindex')) h.setAttribute('tabindex', '-1');
        h.focus();
      }
      return;
    }
    root.current.querySelector<HTMLElement>(target)?.focus();
  });

  const clearPending = (id: number) => {
    const t = timers.current.get(id);
    if (t) clearTimeout(t);
    timers.current.delete(id);
    sends.current.delete(id);
    setPending((p) => {
      const { [id]: _, ...rest } = p;
      return rest;
    });
  };

  /** The slim line leaves (160 ms fade, instant under reduced motion), then focus goes to the next row. */
  const leave = (ids: number[], from: number) => {
    const order = findingsRef.current.map((f) => f.id);
    const next = order.slice(order.indexOf(from) + 1).concat(order.slice(0, order.indexOf(from))).find((id) => !ids.includes(id) && !timers.current.has(id));
    const hadFocus = !!root.current?.querySelector(`[data-watchdog-slim="${from}"]`)?.contains(document.activeElement);
    setLeaving((l) => ({ ...l, [from]: true }));
    const reduce = typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    setTimeout(
      () => {
        if (!alive.current) return;
        if (hadFocus) focusAfter.current = next !== undefined ? `[data-watchdog-dismiss="${next}"]` : 'heading';
        setFindings((fs) => fs.filter((f) => !ids.includes(f.id)));
        setLeaving((l) => {
          const { [from]: _, ...rest } = l;
          return rest;
        });
        for (const id of ids) clearPending(id);
      },
      reduce ? 0 : 160,
    );
  };

  const back = (id: number, msg: string, focus = true) => {
    if (!alive.current) return;
    clearPending(id);
    setErrors((e) => ({ ...e, [id]: msg }));
    if (focus) focusAfter.current = `[data-watchdog-dismiss="${id}"]`;
  };

  const startDismiss = (f: WatchdogFinding) => {
    setErrors(({ [f.id]: _, ...e }) => e);
    setMenu(null);
    setConfirm(null);
    const send = () => {
      sends.current.delete(f.id);
      timers.current.delete(f.id);
      // From here the request is out: Undo can no longer take it back, so it is not offered (QA F3).
      if (alive.current) setPending((p) => (p[f.id] ? { ...p, [f.id]: { ...p[f.id], sent: true } } : p));
      api.dismiss(f.id).then(
        () => alive.current && leave([f.id], f.id),
        () => back(f.id, 'Couldn’t dismiss it. Try again.'),
      );
    };
    setPending((p) => ({ ...p, [f.id]: { kind: 'dismiss' } }));
    sends.current.set(f.id, send);
    timers.current.set(f.id, setTimeout(send, undoMs));
  };

  const startMute = (f: WatchdogFinding, hours: number | null, done: string) => {
    setErrors(({ [f.id]: _, ...e }) => e);
    setMenu(null);
    setConfirm(null);
    const send = () => {
      sends.current.delete(f.id);
      timers.current.delete(f.id);
      // From here the request is out: Undo can no longer take it back, so it is not offered (QA F3).
      if (alive.current) setPending((p) => (p[f.id] ? { ...p, [f.id]: { ...p[f.id], sent: true } } : p));
      api.mute(f.bot.id, f.rule, hours).then(
        (m) => {
          // A mute stops new findings only; dismiss the open ones of this bot and rule on screen, so the tap does what it says.
          const same = findingsRef.current.filter((g) => g.bot.id === f.bot.id && g.rule === f.rule && (g.id === f.id || !timers.current.has(g.id)));
          if (alive.current) setMutes((ms) => [...ms.filter((x) => !(x.bot.id === m.bot.id && x.rule === m.rule)), m]);
          // Only rows the server cleared leave; one whose dismiss failed stays open there, so it stays here too, with its
          // error, instead of coming back on the next load (QA F4).
          void Promise.all(same.map((g) => api.dismiss(g.id).then(() => true, () => false))).then((oks) => {
            if (!alive.current) return;
            const done = same.filter((_, i) => oks[i]).map((g) => g.id);
            const failed = same.filter((_, i) => !oks[i]);
            for (const g of failed) back(g.id, 'Couldn’t dismiss it. Try again.', g.id === f.id);
            if (done.length) leave(done, done.includes(f.id) ? f.id : done[0]);
          });
        },
        () => back(f.id, 'Couldn’t mute it. Try again.'),
      );
    };
    setPending((p) => ({ ...p, [f.id]: { kind: 'mute', hours, done } }));
    sends.current.set(f.id, send);
    timers.current.set(f.id, setTimeout(send, undoMs));
  };

  const undo = (id: number) => {
    if (!timers.current.has(id)) return; // already sent
    clearPending(id);
    focusAfter.current = `[data-watchdog-dismiss="${id}"]`;
  };

  const stop = (f: WatchdogFinding) => {
    setConfirm(null);
    api.stop(f).then(
      () => {
        if (!alive.current) return;
        setStopped((s) => ({ ...s, [f.id]: true }));
        setErrors(({ [f.id]: _, ...e }) => e);
      },
      () => {
        if (!alive.current) return;
        setErrors((e) => ({ ...e, [f.id]: `Couldn’t stop ${f.bot.name}. Try again.` }));
        focusAfter.current = `[data-watchdog-stop="${f.id}"]`;
      },
    );
  };

  const unmute = (m: WatchdogMute) => {
    setMuteErr(null);
    api.mute(m.bot.id, m.rule, 0).then(
      () => alive.current && setMutes((ms) => ms.filter((x) => !(x.bot.id === m.bot.id && x.rule === m.rule))),
      () => alive.current && setMuteErr('Couldn’t unmute it. Try again.'),
    );
  };

  const open = useCallback(
    (f: WatchdogFinding) => f.conversation && onOpen?.({ kind: f.conversation.kind, id: f.conversation.id, message_id: f.message_id, bot_id: f.bot.id }),
    [onOpen],
  );

  // Empty state is nothing: no row, no heading, no mutes line.
  if (findings.length === 0) return null;
  const shown = showAll ? findings : findings.slice(0, FIRST_ROWS);
  const more = findings.length - shown.length;

  return (
    <section ref={root} aria-labelledby="needs-watchdog-h" data-needs-watchdog data-needs-you className="space-y-2">
      <h3 id="needs-watchdog-h" className="sr-only">
        Needs you: watchdog
      </h3>
      {shown.map((f) => {
        const p = pending[f.id];
        if (p) {
          const short = ruleShort(f.rule);
          return (
            <div
              key={f.id}
              role="status"
              data-watchdog-slim={f.id}
              className={`kw-card flex min-h-11 items-center gap-2 px-4 py-2 text-meta text-ink2 ${fade} ${
                leaving[f.id] ? 'opacity-0 -translate-y-1 transition duration-150 motion-reduce:transition-none' : ''
              }`}
            >
              {p.kind === 'dismiss' ? <Check size={14} aria-hidden="true" className="shrink-0 text-muted" /> : <span className="text-warn"><WatchdogMark /></span>}
              <p className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                <b className="font-semibold text-ink">{p.kind === 'dismiss' ? 'Dismissed.' : `${p.done}:`}</b> {f.bot.name}, {short}.
              </p>
              <Button
                size="sm"
                autoFocus
                aria-disabled={p.sent || undefined}
                className={p.sent ? 'cursor-default opacity-50' : undefined}
                onClick={() => undo(f.id)}
                data-watchdog-undo={f.id}
              >
                <Undo2 size={14} aria-hidden="true" />
                Undo
              </Button>
            </div>
          );
        }
        const short = ruleShort(f.rule);
        const why = whyLine(f);
        const isOpen = !!details[f.id];
        return (
          <article key={f.id} aria-labelledby={`wd-${f.id}`} data-watchdog-row={f.id} data-rule={f.rule} className={`kw-card p-4 ${fade}`}>
            <h3 id={`wd-${f.id}`} className="sr-only">
              Needs you: watchdog, {f.bot.name}, {short}
            </h3>
            <div className="flex items-start gap-3">
              <ModernAvatar role={f.bot.name} name={f.bot.name} size={32} kwantId={f.bot.id} />
              <div className="min-w-0 flex-1">
                <p className="flex items-center gap-2 text-meta font-semibold text-zinc-300">
                  <span className="min-w-0 truncate">{f.bot.name}</span>
                  <time dateTime={f.at} className="ml-auto shrink-0 whitespace-nowrap font-normal tabular-nums text-zinc-400">
                    {localClock(f.at, now ?? Date.now()) ?? ''}
                  </time>
                </p>
                <p className="mt-0.5 flex items-center gap-1.5 text-meta font-semibold text-warn" data-row-status>
                  <WatchdogMark />
                  Watchdog: {short}
                </p>
                <p className="mt-1.5 text-ui text-ink [overflow-wrap:anywhere]" data-row-sentence>
                  {f.why}
                </p>
                {!isOpen && f.evidence && <Evidence text={f.evidence} />}
                <p className="mt-2 flex items-start gap-1.5 text-meta text-muted" data-watchdog-calm>
                  <Info size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
                  <span>{calmLine(f.rule)}</span>
                </p>
              </div>
            </div>

            <div className="mt-3 flex flex-wrap items-center gap-2 sm:pl-11">
              <Button size="sm" edge onClick={() => startDismiss(f)} data-watchdog-dismiss={f.id}>
                <Check size={14} aria-hidden="true" />
                Dismiss
              </Button>
              <MuteSplit finding={f} open={menu === f.id} onOpen={(o) => setMenu(o ? f.id : null)} onPick={(c) => startMute(f, c.hours, c.done)} />
            </div>
            {errors[f.id] && (
              <p role="alert" className="mt-2 text-meta text-bad sm:pl-11" data-watchdog-error>
                {errors[f.id]}
              </p>
            )}

            {isOpen && (
              <div id={`wd-det-${f.id}`} className="mt-3 sm:pl-11" data-watchdog-details>
                {f.evidence && <Evidence text={f.evidence} full />}
                <dl className="mt-3 grid grid-cols-[auto_1fr] items-baseline gap-x-3 gap-y-1.5 text-meta max-sm:items-start max-sm:gap-y-0">
                  <dt className="font-semibold text-muted max-sm:flex max-sm:min-h-11 max-sm:items-center">When</dt>
                  <dd className="text-ink2 max-sm:flex max-sm:min-h-11 max-sm:items-center">
                    <span>
                      <When at={f.at} />
                    </span>
                  </dd>
                  <dt className="font-semibold text-muted max-sm:flex max-sm:min-h-11 max-sm:items-center">Where</dt>
                  <dd className="text-ink2 max-sm:flex max-sm:min-h-11 max-sm:items-center max-sm:flex-wrap max-sm:gap-x-1">
                    {f.conversation ? (
                      <>
                        {WHERE[f.conversation.kind]}.{' '}
                        {onOpen && (
                          <button type="button" className="kw-focus inline-flex items-center rounded text-accent underline-offset-2 hover:underline max-sm:min-h-11" onClick={() => open(f)}>
                            Open the chat
                          </button>
                        )}
                      </>
                    ) : (
                      'No chat: this happened between messages.'
                    )}
                  </dd>
                  {f.task_id && onOpenTask && (
                    <>
                      <dt className="font-semibold text-muted max-sm:flex max-sm:min-h-11 max-sm:items-center">Task</dt>
                      <dd className="max-sm:flex max-sm:min-h-11 max-sm:items-center">
                        <button type="button" className="kw-focus inline-flex items-center rounded text-accent underline-offset-2 hover:underline max-sm:min-h-11" onClick={() => onOpenTask(f.task_id!)}>
                          Open the task
                        </button>
                      </dd>
                    </>
                  )}
                  {why && (
                    <>
                      <dt className="font-semibold text-muted max-sm:pt-1">Why</dt>
                      <dd className="text-ink2 max-sm:pt-1">{why}</dd>
                    </>
                  )}
                </dl>
                <p className="mt-3 flex items-start gap-1.5 text-meta text-muted">
                  <Lock size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
                  <span>
                    <b className="font-semibold text-ink2">Keys stay hidden.</b> The watchdog hides keys and passwords before it saves anything, so the real value is not stored here.
                  </span>
                </p>
              </div>
            )}

            {confirm === f.id ? (
              <StopConfirm name={f.bot.name} onKeep={() => { setConfirm(null); focusAfter.current = `[data-watchdog-stop="${f.id}"]`; }} onStop={() => stop(f)} />
            ) : (
              <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-hairline pt-2 sm:ml-11">
                <button
                  type="button"
                  aria-expanded={isOpen}
                  aria-controls={`wd-det-${f.id}`}
                  onClick={() => setDetails(({ [f.id]: was, ...d }) => (was ? d : { ...d, [f.id]: true }))}
                  className="kw-focus inline-flex min-h-7 items-center gap-1 whitespace-nowrap rounded-md px-1 text-meta font-semibold text-ink2 hover:text-ink max-sm:min-h-11"
                  data-watchdog-details-toggle={f.id}
                >
                  <ChevronDown size={14} aria-hidden="true" className={`transition-transform duration-[140ms] motion-reduce:transition-none ${isOpen ? 'rotate-180' : ''}`} />
                  Details
                </button>
                <span className="flex-1" />
                {stopped[f.id] ? (
                  <p role="status" className="flex items-center gap-1.5 text-meta text-ink2" data-watchdog-stopped>
                    <CircleStop size={14} aria-hidden="true" className="shrink-0 text-muted" />
                    <span>
                      <b className="font-semibold text-ink">{f.bot.name} stopped.</b> Nothing more goes out from this turn.
                    </span>
                  </p>
                ) : null}
                {f.conversation && onOpen && (
                  <Button size="sm" edge className="whitespace-nowrap" onClick={() => open(f)} data-watchdog-open={f.id}>
                    <ExternalLink size={14} aria-hidden="true" />
                    Open
                  </Button>
                )}
                {f.stop && !stopped[f.id] && (
                  <Button size="sm" variant="danger" className="whitespace-nowrap" onClick={() => setConfirm(f.id)} data-watchdog-stop={f.id}>
                    <CircleStop size={14} aria-hidden="true" />
                    Stop {f.bot.name}
                  </Button>
                )}
              </div>
            )}
          </article>
        );
      })}
      {more > 0 && (
        <Button size="sm" edge className="w-full justify-center" onClick={() => setShowAll(true)} data-watchdog-more>
          <span className="text-warn">
            <WatchdogMark />
          </span>
          Show {more} more from the watchdog
        </Button>
      )}
      {mutes.map((m) => (
        <div key={`${m.bot.id}:${m.rule}`} className="flex min-h-11 items-center gap-2 px-1 text-meta text-muted" data-watchdog-muted={`${m.bot.id}:${m.rule}`}>
          <BellOff size={14} aria-hidden="true" className="shrink-0" />
          <p className="min-w-0 flex-1 [overflow-wrap:anywhere]">
            Muted: {m.bot.name}, {ruleShort(m.rule)}, {muteUntil(m.until, now)}.
          </p>
          <Button size="sm" onClick={() => unmute(m)} data-watchdog-unmute>
            Unmute
          </Button>
        </div>
      ))}
      {muteErr && (
        <p role="alert" className="px-1 text-meta text-bad">
          {muteErr}
        </p>
      )}
    </section>
  );
};

/** "Mute for a day" (one tap) and its ▾, which opens "Mute this for <bot>": 1 hour, a day, until I unmute. */
const MuteSplit: React.FC<{
  finding: WatchdogFinding;
  open: boolean;
  onOpen: (open: boolean) => void;
  onPick: (c: (typeof MUTE_CHOICES)[number]) => void;
}> = ({ finding: f, open, onOpen, onPick }) => {
  const caret = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const items = () => [...(menuRef.current?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ?? [])];
  useEffect(() => {
    if (!open) return;
    items()[1]?.focus();
    const away = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node) && !caret.current?.contains(e.target as Node)) onOpen(false);
    };
    document.addEventListener('mousedown', away);
    return () => document.removeEventListener('mousedown', away);
  }, [open, onOpen]);
  const close = () => {
    onOpen(false);
    caret.current?.focus();
  };
  const onKey = (e: React.KeyboardEvent) => {
    const list = items();
    const at = list.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      list[(at + (e.key === 'ArrowDown' ? 1 : list.length - 1)) % list.length]?.focus();
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      list[e.key === 'Home' ? 0 : list.length - 1]?.focus();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      close();
    } else if (e.key === 'Tab') {
      onOpen(false);
    }
  };
  return (
    <span className="relative inline-flex">
      <Button size="sm" edge className="rounded-r-none" onClick={() => onPick(MUTE_CHOICES[1])} data-watchdog-mute={f.id}>
        <BellOff size={14} aria-hidden="true" />
        Mute for a day
      </Button>
      <Button
        ref={caret}
        size="sm"
        edge
        icon
        className="-ml-px rounded-l-none max-sm:w-11"
        aria-label="Mute for how long"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => onOpen(!open)}
        data-watchdog-mute-more={f.id}
      >
        <ChevronDown size={14} aria-hidden="true" />
      </Button>
      {open && (
        <div
          ref={menuRef}
          role="menu"
          aria-label={`Mute this for ${f.bot.name}`}
          onKeyDown={onKey}
          className="absolute left-0 top-full z-20 mt-1 w-56 origin-top-left rounded-xl border border-hairline bg-panel p-1 shadow-panel motion-safe:animate-[kw-dd-in_120ms_ease-out]"
          data-watchdog-menu={f.id}
        >
          <p className="px-2 py-1.5 text-meta font-semibold text-muted" aria-hidden="true">
            Mute this for {f.bot.name}
          </p>
          {MUTE_CHOICES.map((c) => (
            <button
              key={c.label}
              type="button"
              role="menuitemradio"
              aria-checked={c.hours === 24}
              tabIndex={-1}
              onClick={() => onPick(c)}
              className="kw-focus flex min-h-9 w-full items-center gap-2 rounded-lg px-2 text-left text-ui text-ink hover:bg-sunken focus:bg-sunken max-sm:min-h-11"
            >
              <BellOff size={14} aria-hidden="true" className="text-muted" />
              {c.label}
            </button>
          ))}
        </div>
      )}
    </span>
  );
};

/** Stop's inline confirm (role alertdialog), Keep going focused first; Esc keeps going. */
const StopConfirm: React.FC<{ name: string; onKeep: () => void; onStop: () => void }> = ({ name, onKeep, onStop }) => {
  const id = useRef(`wd-stop-${Math.random().toString(36).slice(2)}`).current;
  return (
    <div
      role="alertdialog"
      aria-labelledby={`${id}-q`}
      aria-describedby={`${id}-d`}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          onKeep();
        }
      }}
      className="mt-3 rounded-xl bg-bad-soft p-3 sm:ml-11"
      data-watchdog-confirm
    >
      <p id={`${id}-q`} className="text-ui font-semibold text-bad">
        Stop {name} now?
      </p>
      <p id={`${id}-d`} className="mt-0.5 text-meta text-ink2">
        It ends what {name} is doing right now. Messages it already sent stay sent.
      </p>
      <div className="mt-2 flex flex-wrap gap-2">
        <Button size="sm" edge autoFocus onClick={onKeep} data-watchdog-keep>
          Keep going
        </Button>
        <Button size="sm" variant="danger" onClick={onStop} data-watchdog-stop-confirm>
          <CircleStop size={14} aria-hidden="true" />
          Stop {name}
        </Button>
      </div>
    </div>
  );
};
