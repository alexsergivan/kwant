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
  WatchdogGroup,
  WatchdogMute,
  calmLine,
  evidenceParts,
  groupFindings,
  muteUntil,
  ruleShort,
  timesSince,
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

type PendingKind = { kind: 'dismiss' } | { kind: 'mute'; hours: number | null; done: string };
type Pending = PendingKind & {
  /** The findings this tap covers, taken when it was tapped. */
  ids: number[];
  sent?: true;
};

const fade = 'motion-safe:animate-[kw-dd-in_160ms_ease-out]';
const DISMISS_ERR = 'Couldn’t dismiss it. Try again.';

/**
 * cb5b watchdog-inbox-row: the watchdog's open findings as rows of the Inbox's Needs you list, after the other
 * strips. Built like GoalsNeedYou: reads on mount and on each Inbox load, reports its rows with `onWaiting`, and
 * renders nothing at all when nothing is open (no heading, no all-clear line). Newest first, 5 then "Show N more".
 * Dismiss and Mute are one tap with 6 s to undo; nothing is sent until then. Stop asks first.
 * Findings of one bot and one rule share one card (newest shown, "N times since ..."), and Dismiss clears them all.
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
  // Keyed by group (bot + rule); errors by finding, so a finding that failed keeps its reason.
  const [pending, setPending] = useState<Record<string, Pending>>({});
  const [leaving, setLeaving] = useState<Record<string, true>>({});
  const [errors, setErrors] = useState<Record<number, string>>({});
  const [details, setDetails] = useState<Record<string, true>>({});
  const [stopped, setStopped] = useState<Record<string, true>>({});
  const [confirm, setConfirm] = useState<string | null>(null);
  const [menu, setMenu] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [muteErr, setMuteErr] = useState<string | null>(null);
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const sends = useRef(new Map<string, () => void>());
  /** Findings under a Dismiss or Mute that hasn't finished: a read that no longer has them keeps them. */
  const held = useRef(new Set<number>());
  /** Findings the server cleared in this session: a read that started before that never brings them back. */
  const gone = useRef(new Set<number>());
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
      const fresh = l.findings.filter((f) => !gone.current.has(f.id));
      // A row waiting for Undo keeps its place even when this read no longer has it.
      setFindings((prev) => {
        const keep = prev.filter((f) => held.current.has(f.id) && !fresh.some((g) => g.id === f.id));
        return [...fresh, ...keep].sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || b.id - a.id);
      });
      setMutes(l.mutes);
    });
    return () => {
      live = false;
    };
  }, [api, refreshKey, loadKey]);

  const groups = useMemo(() => groupFindings(findings), [findings]);
  const groupsRef = useRef(groups);
  groupsRef.current = groups;

  // A group counts as one; a group waiting for Undo doesn't count.
  const waitingN = groups.filter((g) => !pending[g.key]).length;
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

  /** Where focus goes for a group: its Dismiss (the newest finding's id is the card's id). */
  const dismissOf = (key: string) => {
    const g = groupsRef.current.find((x) => x.key === key);
    return g ? `[data-watchdog-dismiss="${g.items[0].id}"]` : 'heading';
  };

  const clearPending = (key: string) => {
    const t = timers.current.get(key);
    if (t) clearTimeout(t);
    timers.current.delete(key);
    sends.current.delete(key);
    setPending((p) => {
      if (!p[key]) return p;
      for (const id of p[key].ids) held.current.delete(id);
      const { [key]: _, ...rest } = p;
      return rest;
    });
  };

  /** The slim line leaves (160 ms fade, instant under reduced motion), then focus goes to the next row. */
  const leave = (ids: number[], key: string) => {
    for (const id of ids) gone.current.add(id);
    const order = groupsRef.current.map((g) => g.key);
    const at = order.indexOf(key);
    const nextKey = order.slice(at + 1).concat(order.slice(0, Math.max(at, 0))).find((k) => k !== key && !timers.current.has(k));
    const next = groupsRef.current.find((g) => g.key === nextKey);
    const slim = [...(root.current?.querySelectorAll('[data-watchdog-slim-key]') ?? [])].find((el) => el.getAttribute('data-watchdog-slim-key') === key);
    const hadFocus = !!slim?.contains(document.activeElement);
    setLeaving((l) => ({ ...l, [key]: true }));
    const reduce = typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    setTimeout(
      () => {
        if (!alive.current) return;
        if (hadFocus) focusAfter.current = next ? `[data-watchdog-dismiss="${next.items[0].id}"]` : 'heading';
        setFindings((fs) => fs.filter((f) => !ids.includes(f.id)));
        for (const id of ids) held.current.delete(id);
        setLeaving(({ [key]: _, ...rest }) => rest);
        clearPending(key);
      },
      reduce ? 0 : 160,
    );
  };

  /** Some of a group's findings failed: those stay, with their reason, and the card comes back without a fade. */
  const partly = (key: string, done: number[], failed: number[], msg: string, focus = true) => {
    if (!alive.current) return;
    for (const id of done) gone.current.add(id);
    setFindings((fs) => fs.filter((f) => !done.includes(f.id)));
    for (const id of [...done, ...failed]) held.current.delete(id);
    clearPending(key);
    setErrors((e) => ({ ...e, ...Object.fromEntries(failed.map((id) => [id, msg])) }));
    const lead = findingsRef.current.filter((f) => failed.includes(f.id)).sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || b.id - a.id)[0];
    if (focus && lead) focusAfter.current = `[data-watchdog-dismiss="${lead.id}"]`;
  };

  /** Dismiss every id (each its own request, as the server takes them); the ones that went leave, the rest stay. */
  const dismissAll = (key: string, ids: number[], focus = true) =>
    Promise.all(ids.map((id) => api.dismiss(id).then(() => true, () => false))).then((oks) => {
      if (!alive.current) return;
      const done = ids.filter((_, i) => oks[i]);
      const failed = ids.filter((_, i) => !oks[i]);
      if (failed.length) partly(key, done, failed, DISMISS_ERR, focus);
      else leave(done, key);
    });

  const begin = (g: WatchdogGroup, p: PendingKind, send: (ids: number[]) => void) => {
    const ids = g.items.map((f) => f.id);
    setErrors((e) => Object.fromEntries(Object.entries(e).filter(([id]) => !ids.includes(Number(id)))));
    setMenu(null);
    setConfirm(null);
    for (const id of ids) held.current.add(id);
    const go = () => {
      sends.current.delete(g.key);
      timers.current.delete(g.key);
      // From here the request is out: Undo can no longer take it back, so it is not offered (QA F3).
      if (alive.current) setPending((x) => (x[g.key] ? { ...x, [g.key]: { ...x[g.key], sent: true } } : x));
      send(ids);
    };
    setPending((x) => ({ ...x, [g.key]: { ...p, ids } }));
    sends.current.set(g.key, go);
    timers.current.set(g.key, setTimeout(go, undoMs));
  };

  const startDismiss = (g: WatchdogGroup) => begin(g, { kind: 'dismiss' }, (ids) => void dismissAll(g.key, ids));

  const startMute = (g: WatchdogGroup, hours: number | null, done: string) => {
    const f = g.items[0];
    begin(g, { kind: 'mute', hours, done }, (ids) =>
      api.mute(f.bot.id, f.rule, hours).then(
        (m) => {
          if (alive.current) setMutes((ms) => [...ms.filter((x) => !(x.bot.id === m.bot.id && x.rule === m.rule)), m]);
          // A mute stops new findings only; dismiss the open ones of this bot and rule on screen, so the tap does what it
          // says. Only rows the server cleared leave; one whose dismiss failed stays open there, so it stays here too,
          // with its error, instead of coming back on the next load (QA F4).
          const late = findingsRef.current.filter((x) => x.bot.id === f.bot.id && x.rule === f.rule && !ids.includes(x.id)).map((x) => x.id);
          for (const id of late) held.current.add(id);
          void dismissAll(g.key, [...ids, ...late]);
        },
        () => partly(g.key, [], [f.id], 'Couldn’t mute it. Try again.'),
      ),
    );
  };

  const undo = (key: string) => {
    if (!timers.current.has(key)) return; // already sent
    const target = dismissOf(key);
    clearPending(key);
    focusAfter.current = target;
  };

  const stop = (g: WatchdogGroup) => {
    const f = g.items[0];
    setConfirm(null);
    api.stop(f).then(
      () => {
        if (!alive.current) return;
        setStopped((s) => ({ ...s, [g.key]: true }));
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
  if (groups.length === 0) return null;
  const shown = showAll ? groups : groups.slice(0, FIRST_ROWS);
  const more = groups.length - shown.length;

  return (
    <section ref={root} aria-labelledby="needs-watchdog-h" data-needs-watchdog data-needs-you className="space-y-2">
      <h3 id="needs-watchdog-h" className="sr-only">
        Needs you: watchdog
      </h3>
      {shown.map((g) => {
        const f = g.items[0];
        const n = g.items.length;
        const p = pending[g.key];
        if (p) {
          const short = ruleShort(f.rule);
          const count = p.ids.length;
          return (
            <div
              key={g.key}
              role="status"
              data-watchdog-slim={f.id}
              data-watchdog-slim-key={g.key}
              className={`kw-card flex min-h-11 items-center gap-2 px-4 py-2 text-meta text-ink2 ${fade} ${
                leaving[g.key] ? 'opacity-0 -translate-y-1 transition duration-150 motion-reduce:transition-none' : ''
              }`}
            >
              {p.kind === 'dismiss' ? <Check size={14} aria-hidden="true" className="shrink-0 text-muted" /> : <span className="text-warn"><WatchdogMark /></span>}
              <p className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                <b className="font-semibold text-ink">{p.kind === 'dismiss' ? (count > 1 ? `Dismissed ${count}.` : 'Dismissed.') : `${p.done}:`}</b> {f.bot.name}, {short}.
              </p>
              <Button
                size="sm"
                autoFocus
                aria-disabled={p.sent || undefined}
                className={p.sent ? 'cursor-default opacity-50' : undefined}
                onClick={() => undo(g.key)}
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
        const isOpen = !!details[g.key];
        const since = n > 1 ? timesSince(n, g.items[n - 1].at, now ?? Date.now()) : null;
        const errs = [...new Set(g.items.map((x) => errors[x.id]).filter(Boolean))];
        return (
          <article key={g.key} aria-labelledby={`wd-${f.id}`} data-watchdog-row={f.id} data-watchdog-count={n} data-rule={f.rule} className={`kw-card p-4 ${fade}`}>
            <h3 id={`wd-${f.id}`} className="sr-only">
              Needs you: watchdog, {f.bot.name}, {short}
              {since ? `, ${since}` : ''}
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
                {since && (
                  <p className="mt-0.5 text-meta tabular-nums text-muted" data-watchdog-times aria-hidden="true">
                    {since}
                  </p>
                )}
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
              <Button size="sm" edge onClick={() => startDismiss(g)} data-watchdog-dismiss={f.id} aria-label={n > 1 ? `Dismiss all ${n}` : undefined}>
                <Check size={14} aria-hidden="true" />
                Dismiss
              </Button>
              <MuteSplit finding={f} open={menu === g.key} onOpen={(o) => setMenu(o ? g.key : null)} onPick={(c) => startMute(g, c.hours, c.done)} />
            </div>
            {errs.map((e) => (
              <p key={e} role="alert" className="mt-2 text-meta text-bad sm:pl-11" data-watchdog-error>
                {e}
              </p>
            ))}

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
                {n > 1 && <Occurrences items={g.items} onOpen={onOpen ? open : undefined} />}
                <p className="mt-3 flex items-start gap-1.5 text-meta text-muted">
                  <Lock size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
                  <span>
                    <b className="font-semibold text-ink2">Keys stay hidden.</b> The watchdog hides keys and passwords before it saves anything, so the real value is not stored here.
                  </span>
                </p>
              </div>
            )}

            {confirm === g.key ? (
              <StopConfirm name={f.bot.name} onKeep={() => { setConfirm(null); focusAfter.current = `[data-watchdog-stop="${f.id}"]`; }} onStop={() => stop(g)} />
            ) : (
              <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-hairline pt-2 sm:ml-11">
                <button
                  type="button"
                  aria-expanded={isOpen}
                  aria-controls={`wd-det-${f.id}`}
                  onClick={() => setDetails(({ [g.key]: was, ...d }) => (was ? d : { ...d, [g.key]: true }))}
                  className="kw-focus inline-flex min-h-7 items-center gap-1 whitespace-nowrap rounded-md px-1 text-meta font-semibold text-ink2 hover:text-ink max-sm:min-h-11"
                  data-watchdog-details-toggle={f.id}
                >
                  <ChevronDown size={14} aria-hidden="true" className={`transition-transform duration-[140ms] motion-reduce:transition-none ${isOpen ? 'rotate-180' : ''}`} />
                  Details
                </button>
                <span className="flex-1" />
                {stopped[g.key] ? (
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
                {f.stop && !stopped[g.key] && (
                  <Button size="sm" variant="danger" className="whitespace-nowrap" onClick={() => setConfirm(g.key)} data-watchdog-stop={f.id}>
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

/** A grouped card's Details: every time it happened, newest first, each with its evidence and its own Open. */
const Occurrences: React.FC<{ items: WatchdogFinding[]; onOpen?: (f: WatchdogFinding) => void }> = ({ items, onOpen }) => (
  <div className="mt-3" data-watchdog-occurrences>
    <p className="text-meta font-semibold text-muted">All {items.length} times</p>
    <ol className="mt-1.5 divide-y divide-hairline rounded-md border border-hairline">
      {items.map((x) => (
        <li key={x.id} className="px-2 py-2" data-watchdog-occurrence={x.id}>
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <time dateTime={x.at} className="min-w-0 flex-1 text-meta text-ink2">
              <When at={x.at} />
            </time>
            {x.conversation && onOpen && (
              <button
                type="button"
                className="kw-focus inline-flex items-center gap-1 rounded text-meta text-accent underline-offset-2 hover:underline max-sm:min-h-11"
                onClick={() => onOpen(x)}
                aria-label={`Open the chat from ${whenLong(x.at)}`}
                data-watchdog-occurrence-open={x.id}
              >
                <ExternalLink size={12} aria-hidden="true" />
                Open
              </button>
            )}
          </div>
          {x.evidence && <Evidence text={x.evidence} />}
        </li>
      ))}
    </ol>
  </div>
);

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
