import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { Bot, ChevronDown, ChevronRight, GitMerge, Info, Loader2, Moon, Scale, Trash2, Undo2, User } from 'lucide-react';
import {
  COULDNT_START,
  POLL_MS,
  TidyDisagreeSide,
  TidyRun,
  TidyState,
  asSentence,
  clock,
  dayClock,
  failedRow,
  failedSummary,
  listOf,
  memoryTidyApi,
  noteNamedIn,
  tidyDraw,
  tidyLook,
  tidyWhen,
  whenTidy,
  whenTidyInline,
  whenWords,
} from '../memoryTidy';
import { onContinuity } from '../continuity';
import { useAfterRender } from '../focusAfterRender';

/**
 * cb1b memory-tidy-card: "Tidied 100 notes down to 35 last night" at the top of a bot's Memory tab, with what
 * changed, Undo and Tidy now. Design: autonomy/memory-tidy-card/design.md (Mira, READY). Draws nothing on any GET
 * error, on an older server, or for a bot with too few notes, so the Memory tab is then as before.
 */

const focusRing = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-500';
const btnBase = `inline-flex items-center justify-center gap-1.5 px-2.5 h-7 max-sm:h-11 rounded-md text-meta font-medium border transition-colors ${focusRing}`;
// MemoryPanel's quietBtn, at 28 px (44 px on a phone).
const quietBtn = `${btnBase} border-zinc-700/70 bg-zinc-800/70 text-zinc-200 hover:bg-zinc-700 aria-disabled:opacity-60 aria-disabled:cursor-default aria-disabled:hover:bg-zinc-800/70`;
const primaryBtn = `${btnBase} border-sky-500/50 bg-sky-600 text-white hover:bg-sky-700 aria-disabled:opacity-70 aria-disabled:cursor-default`;
const linkBtn = `inline-flex items-center gap-0.5 rounded px-0.5 min-h-[28px] max-sm:min-h-[44px] text-meta font-medium text-sky-300 hover:text-sky-200 hover:underline ${focusRing}`;
// A link inside a calm sentence: inline on desktop so the line box stays 16 px and the icon lines up with the
// first text line; on a phone it takes its own 44 px row under the sentence.
const calmLink = `inline min-h-0 p-0 align-baseline rounded max-sm:flex max-sm:w-fit max-sm:min-h-[44px] max-sm:items-center text-meta font-medium text-sky-300 hover:text-sky-200 hover:underline ${focusRing}`;
const spin = 'animate-spin motion-reduce:animate-none';
// Text under the head lines up with the title on desktop (28 px mark + 12 px gap + 12 px padding); 12 px on a phone.
const indent = 'sm:pl-[52px] pl-3';

/** The tidy's own mark: a 10x10 pixel broom (Mira's BROOM grid, gen.py), drawn in currentColor. */
const BROOM = ['.........#', '........#.', '.......#..', '......#...', '....##....', '...####...', '..#####...', '.#.#.#....', '#.#.#.....', '..........'];
export const PixelBroom: React.FC<{ size?: number; className?: string }> = ({ size = 16, className }) => (
  <svg width={size} height={size} viewBox="0 0 10 10" shapeRendering="crispEdges" fill="currentColor" aria-hidden="true" focusable="false" className={className} data-px-broom>
    {BROOM.flatMap((row, y) => [...row].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} /> : null)))}
  </svg>
);

const SourceBadge: React.FC<{ source?: 'user' | 'agent' }> = ({ source }) =>
  source === undefined ? null : source === 'agent' ? (
    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-meta font-medium bg-sky-500/10 text-info border border-sky-500/20 shrink-0">
      <Bot size={10} aria-hidden="true" /> Bot
    </span>
  ) : (
    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-meta font-medium bg-sky-500/10 text-sky-300 border border-sky-500/20 shrink-0">
      <User size={10} aria-hidden="true" /> You
    </span>
  );

const item = 'bg-sunken border border-hairline rounded-lg px-2.5 py-2';
const SHOWN = 3;

const SectionHead: React.FC<{ icon: React.ReactNode; label: string; count: number; warn?: boolean; id: string }> = ({ icon, label, count, warn, id }) => (
  <h4 id={id} className={`flex items-center gap-1.5 text-meta font-semibold ${warn ? 'text-warn' : 'text-zinc-300'}`}>
    {icon}
    {label}{' '}
    <span className="text-muted font-normal">{count}</span>
  </h4>
);

/** The three lists of one run (merged, removed, disagreeing). Read only. */
const RunChanges: React.FC<{
  run: TidyRun;
  sourceOf: (id: string) => 'user' | 'agent' | undefined;
  onOpenDispute?: (disputeId: string) => void;
}> = ({ run, sourceOf, onOpenDispute }) => {
  const uid = useId();
  const merged = listOf(run, 'merged');
  const removed = listOf(run, 'removed');
  const disagreeing = listOf(run, 'disagreeing');
  const [allMerged, setAllMerged] = useState(false);
  const [allRemoved, setAllRemoved] = useState(false);
  const side = (s: TidyDisagreeSide) => (
    <p className="flex items-start gap-1.5">
      <SourceBadge source={s.source ?? sourceOf(s.id)} />{' '}
      <span className="text-ink break-words min-w-0">{s.text}</span>
    </p>
  );
  return (
    <div className="space-y-3">
      {disagreeing.length > 0 && (
        <section aria-labelledby={`${uid}-d`} className="space-y-1.5" data-tidy-disagree>
          <SectionHead id={`${uid}-d`} warn icon={<Scale size={14} aria-hidden="true" />} label="These disagree, you decide" count={disagreeing.length} />
          <ul className="space-y-1.5">
            {disagreeing.map((d, i) => (
              <li key={`${d.a.id}-${d.b.id}-${i}`} className="bg-warn-soft border border-hairline rounded-lg px-2.5 py-2 space-y-1.5 text-meta">
                {side(d.a)}
                {side(d.b)}
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <p className="text-muted min-w-0 flex-1 basis-48">
                    {d.why ? `${asSentence(d.why)} ` : ''}Both stay until you pick.
                  </p>
                  {onOpenDispute && d.dispute_id && (
                    <button type="button" className={linkBtn} onClick={() => onOpenDispute(d.dispute_id as string)} data-tidy-dispute={d.dispute_id}>
                      Decide in the Truth Ledger <ChevronRight size={14} aria-hidden="true" />
                    </button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
      {merged.length > 0 && (
        <section aria-labelledby={`${uid}-m`} className="space-y-1.5" data-tidy-merged>
          <SectionHead id={`${uid}-m`} icon={<GitMerge size={14} aria-hidden="true" />} label="Merged" count={merged.length} />
          <ul className="space-y-1.5">
            {(allMerged ? merged : merged.slice(0, SHOWN)).map((m, i) => {
              const before = m.before ?? [];
              return (
              <li key={`${m.kept_id}-${i}`} className={`${item} text-meta space-y-1`}>
                <p className="text-ink break-words">{m.text}</p>
                <ul className="border-l-2 border-hairline-strong pl-2.5 text-muted space-y-0.5" aria-label={`Before: ${before.length} ${before.length === 1 ? 'note' : 'notes'}`}>
                  <li className="text-zinc-500" aria-hidden="true">
                    From {before.length} {before.length === 1 ? 'note' : 'notes'}:
                  </li>
                  {before.map((b, j) => (
                    <li key={`${b.id}-${j}`} className="break-words">
                      {b.text}
                    </li>
                  ))}
                </ul>
              </li>
              );
            })}
          </ul>
          {!allMerged && merged.length > SHOWN && (
            <button type="button" className={linkBtn} onClick={() => setAllMerged(true)}>
              Show all {merged.length} merges
            </button>
          )}
        </section>
      )}
      {removed.length > 0 && (
        <section aria-labelledby={`${uid}-r`} className="space-y-1.5" data-tidy-removed>
          <SectionHead id={`${uid}-r`} icon={<Trash2 size={14} aria-hidden="true" />} label="Removed" count={removed.length} />
          <ul className="space-y-1.5">
            {(allRemoved ? removed : removed.slice(0, SHOWN)).map((r, i) => (
              <li key={`${r.id}-${i}`} className={`${item} text-meta space-y-0.5`}>
                <p className="text-ink break-words">{r.text}</p>
                {r.why && (
                  <p className="text-muted break-words">
                    <span className="font-semibold text-zinc-400">Why:</span> {r.why}
                  </p>
                )}
              </li>
            ))}
          </ul>
          {!allRemoved && removed.length > SHOWN && (
            <button type="button" className={linkBtn} onClick={() => setAllRemoved(true)}>
              Show all {removed.length} removed
            </button>
          )}
        </section>
      )}
    </div>
  );
};

/** Older runs, folded: time, what it did, Undone chip, and Show (that run's lists, read only). Never Undo. */
const EarlierTidies: React.FC<{
  runs: TidyRun[];
  sourceOf: (id: string) => 'user' | 'agent' | undefined;
  onOpenDispute?: (disputeId: string) => void;
}> = ({ runs, sourceOf, onOpenDispute }) => {
  const uid = useId();
  const [open, setOpen] = useState(false);
  const [shown, setShown] = useState<string | null>(null);
  if (runs.length === 0) return null;
  return (
    <div className="border-t border-hairline pt-2" data-tidy-earlier>
      <button type="button" aria-expanded={open} aria-controls={`${uid}-list`} onClick={() => setOpen((v) => !v)} className={`${linkBtn} text-zinc-300 hover:text-ink`}>
        <ChevronDown size={14} aria-hidden="true" className={`transition-transform duration-[140ms] motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} />
        Earlier tidies{' '}
        <span className="text-muted font-normal">{runs.length}</span>
      </button>
      {open && (
        <ul id={`${uid}-list`} className="kw-tidy-in divide-y divide-hairline">
          {runs.map((r) => {
            const look = tidyLook(r);
            const isShown = shown === r.id;
            return (
              <li key={r.id} className="py-1.5 text-meta" data-tidy-run={r.id}>
                <div className="flex flex-wrap sm:flex-nowrap items-center gap-x-2 gap-y-0.5 max-sm:min-h-[44px]">
                  <time dateTime={r.finished_at ?? r.started_at} className="text-muted sm:w-[104px] shrink-0">
                    {dayClock(r.finished_at ?? r.started_at)}
                  </time>{' '}
                  <span className="text-ink2 min-w-0 flex-1 break-words">
                    {look === 'failed' ? failedRow(r.error) : `Tidied ${r.memories_before} notes down to ${r.memories_after}`}
                  </span>{' '}
                  {look === 'undone' && <span className="rounded-full bg-sunken border border-hairline px-1.5 text-muted leading-[18px]">Undone</span>}{' '}
                  {look !== 'failed' && (
                    <button
                      type="button"
                      className={linkBtn}
                      aria-expanded={isShown}
                      aria-label={`${isShown ? 'Hide' : 'Show'} the tidy from ${dayClock(r.finished_at ?? r.started_at)}`}
                      onClick={() => setShown(isShown ? null : r.id)}
                    >
                      {isShown ? 'Hide' : 'Show'}
                    </button>
                  )}
                </div>
                {isShown && (
                  <div className="kw-tidy-in pt-2">
                    <RunChanges run={r} sourceOf={sourceOf} onOpenDispute={onOpenDispute} />
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
};

type Calm = { tone: 'info' | 'warn' | 'off'; text: string; noteId?: string | null };

export const MemoryTidyCard: React.FC<{
  kwantId: string;
  kwantName: string;
  /** Ids (and You/Bot) of the notes the bot has now, for the badges and "Show that note". */
  notes?: ReadonlyArray<{ id: string; source: 'user' | 'agent' }> | null;
  /** Scrolls the Memory list to a note (MemoryPanel's focusNoteId). */
  onShowNote?: (id: string) => void;
  /** Opens the Mission board's Truth Ledger at that dispute. Without it (board off) the link isn't drawn. */
  onOpenDispute?: (disputeId: string) => void;
  /** Opens Settings › All spaces › Bots at the tidy switch. */
  onOpenSetting?: () => void;
  /** The bot's notes are off: the nightly tidy skips it and the server refuses Tidy now, but a past tidy can be undone. */
  notesOff?: boolean;
  /** Tests: a fixed "now" for the last night / today words. */
  now?: Date;
}> = ({ kwantId, kwantName, notes = null, onShowNote, onOpenDispute, onOpenSetting, notesOff = false, now }) => {
  const uid = useId();
  const [state, setState] = useState<TidyState | null>(null);
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [undoing, setUndoing] = useState(false);
  const [starting, setStarting] = useState(false);
  // Set after 202 until a GET says the run is over; a GET that says running sets it too.
  const [localRunning, setLocalRunning] = useState(false);
  const [calm, setCalm] = useState<Calm | null>(null);
  // A refused Undo hides Undo for the rest of this visit (until the panel remounts).
  const [undoRefused, setUndoRefused] = useState(false);
  const undoRef = useRef<HTMLButtonElement>(null);
  const keepRef = useRef<HTMLButtonElement>(null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const afterRender = useAfterRender();
  const live = useRef(true);

  const reload = useCallback(
    async (clearCalm = true) => {
      const s = await memoryTidyApi.get(kwantId);
      if (!live.current) return s;
      setState(s);
      if (s && !s.running) setLocalRunning(false);
      if (s?.running) setLocalRunning(true);
      if (clearCalm) setCalm((c) => (c && c.tone === 'info' ? null : c));
      return s;
    },
    [kwantId],
  );

  useEffect(() => {
    live.current = true;
    setState(null);
    setOpen(false);
    setConfirming(false);
    setCalm(null);
    setUndoRefused(false);
    setLocalRunning(false);
    reload();
    const off = onContinuity('memory_changed', (d) => {
      if (d.kwant_id === kwantId) reload();
    });
    return () => {
      live.current = false;
      off();
    };
  }, [kwantId, reload]);

  const running = localRunning || !!state?.running;

  // While a tidy runs, ask again every 3 s; stops on unmount and once a GET says it is over.
  useEffect(() => {
    if (!running) return;
    const t = setTimeout(() => {
      reload(false);
    }, POLL_MS);
    return () => clearTimeout(t);
  }, [running, state, reload]);

  const tidyNow = async () => {
    if (running || starting) return;
    setCalm(null);
    setStarting(true);
    const a = await memoryTidyApi.run(kwantId);
    if (!live.current) return;
    setStarting(false);
    if (a.ok) {
      setLocalRunning(true);
      setConfirming(false);
      return;
    }
    if (a.status === 409 && a.skipped === 'running') {
      setLocalRunning(true);
      return;
    }
    if (a.status === 409 && a.skipped === 'off') {
      setState((s) => (s ? { ...s, enabled: false } : s));
      return;
    }
    setCalm({ tone: 'info', text: a.status === 409 && a.error ? asSentence(a.error) : COULDNT_START });
  };

  const draw = tidyDraw(state);
  const run = state?.runs[0] ?? null;
  const ids = new Set((notes ?? []).map((n) => n.id));
  const sourceOf = (id: string) => (notes ?? []).find((n) => n.id === id)?.source;

  const closeConfirm = () => {
    setConfirming(false);
    afterRender(() => undoRef.current?.focus());
  };

  const doUndo = async () => {
    if (!run || undoing) return;
    setUndoing(true);
    const a = await memoryTidyApi.undo(kwantId, run.id);
    if (!live.current) return;
    setUndoing(false);
    setConfirming(false);
    if (a.ok) {
      await reload();
      afterRender(() => titleRef.current?.focus());
      return;
    }
    if (a.status === 404) {
      await reload();
      return;
    }
    if (a.status === 409) {
      setUndoRefused(true);
      setCalm({ tone: 'warn', text: a.error ? asSentence(a.error) : 'Undo was refused. Nothing was restored.', noteId: noteNamedIn(a.error, ids) });
      afterRender(() => titleRef.current?.focus());
      return;
    }
    setCalm({ tone: 'warn', text: 'Couldn’t undo the tidy. Try again in a moment.' });
  };

  const tidyNowBtn = (extra = '') =>
    state?.enabled && !notesOff ? (
      <button
        type="button"
        className={`${quietBtn} ${extra}`}
        onClick={tidyNow}
        aria-disabled={running || starting ? true : undefined}
        data-tidy-now
      >
        {running || starting ? <Loader2 size={14} className={spin} aria-hidden="true" /> : <PixelBroom size={14} />}
        {running ? 'Tidying…' : 'Tidy now'}
      </button>
    ) : null;

  const calmLine = (c: Calm | null, place = 'mx-3 mb-3 mt-2 sm:pl-10') =>
    c && (
      <p role="status" className={`flex items-start gap-1.5 text-meta ${place}`} data-tidy-calm={c.tone}>
        {c.tone === 'off' ? (
          <Moon size={14} aria-hidden="true" className="text-muted shrink-0 mt-px" />
        ) : (
          <Info size={14} aria-hidden="true" className={`${c.tone === 'warn' ? 'text-warn' : 'text-muted'} shrink-0 mt-px`} />
        )}
        <span className={c.tone === 'warn' ? 'text-ink2' : 'text-muted'}>
          {c.text}
          {c.noteId && onShowNote && (
            <>
              {' '}
              <button type="button" className={calmLink} onClick={() => onShowNote(c.noteId as string)}>
                Show that note
              </button>
            </>
          )}
          {c.tone === 'off' && onOpenSetting && (
            <>
              {' '}
              <button type="button" className={calmLink} onClick={onOpenSetting}>
                Turn it on in Settings
              </button>
            </>
          )}
        </span>
      </p>
    );

  if (draw === 'nothing' || !state) return null;
  // Notes off: no "Each night…" promise. A tidy already under way still says so.
  if (notesOff && draw === 'quiet' && !running) return null;

  if (draw === 'quiet' || !run) {
    return (
      <div className="space-y-0" data-memory-tidy="quiet">
        <div className="flex flex-wrap sm:flex-nowrap items-center gap-2.5 px-2.5 py-2 rounded-[10px] border border-dashed border-zinc-800 text-meta text-muted">
          <span className="grid place-items-center w-7 h-7 rounded-lg bg-sunken text-muted shrink-0">
            <PixelBroom size={16} />
          </span>
          <p className="flex-1 min-w-0">
            <span role="status" data-tidy-running={running ? '' : undefined}>
              {running
                ? `${kwantName} is tidying its ${state.memories} notes. This can take a minute.`
                : `Each night ${kwantName} tidies its ${state.memories} notes: it merges repeats and drops finished one-offs. You can undo it.`}
            </span>
          </p>
          {tidyNowBtn('max-sm:w-full')}
        </div>
        {calmLine(calm, 'mt-2 px-2.5')}
      </div>
    );
  }

  const look = tidyLook(run);
  const when = tidyWhen(run.finished_at ?? run.started_at, now);
  const merged = listOf(run, 'merged');
  const removed = listOf(run, 'removed');
  const disagreeing = listOf(run, 'disagreeing');
  const canUndo = run.can_undo && look === 'applied' && !undoRefused;
  const offLine: Calm | null = !state.enabled ? { tone: 'off', text: 'Nightly tidying is off for all bots.' } : null;
  const bodyId = `${uid}-body`;
  const titleId = `${uid}-title`;
  const hasLists = look !== 'failed' && merged.length + removed.length + disagreeing.length > 0;
  const earlier = state.runs.slice(1);
  // Notes off leaves no Tidy now, so a failed tidy can have nothing for its footer.
  const noFooter = notesOff && !canUndo && !hasLists && earlier.length === 0;

  const title =
    look === 'undone'
      ? `Tidy undone: all ${run.memories_before} notes are back`
      : look === 'failed'
        ? `${whenTidy(when)} didn’t run`
        : `Tidied ${run.memories_before} notes down to ${run.memories_after} ${whenWords(when)}`;

  return (
    <section aria-labelledby={titleId} className="kw-card rounded-2xl border border-hairline bg-surface-raised shadow-card" data-memory-tidy={look}>
      <div className="flex gap-3 px-3 pt-3">
        <span
          className={`grid place-items-center w-7 h-7 rounded-lg shrink-0 ${look === 'applied' ? 'bg-accent-tint text-sky-300' : 'bg-sunken text-muted'}`}
          data-tidy-mark
        >
          {look === 'undone' ? <Undo2 size={16} aria-hidden="true" /> : <PixelBroom size={16} />}
        </span>
        <div className="flex-1 min-w-0">
          <div className="flex items-baseline gap-2">
            <h3
              id={titleId}
              ref={titleRef}
              tabIndex={-1}
              className={`flex-1 min-w-0 text-ui font-semibold break-words focus:outline-none focus-visible:outline-none ${look === 'undone' ? 'text-ink2' : 'text-ink'}`}
            >
              {title}
            </h3>
            {run.finished_at && (
              <time dateTime={run.finished_at} className="text-meta text-muted whitespace-nowrap shrink-0">
                {clock(run.finished_at)}
              </time>
            )}
          </div>
          <p className="mt-0.5 text-meta text-muted flex flex-wrap items-center gap-x-1.5 gap-y-1" data-tidy-summary>
            {look === 'applied' && (
              <>
                <span>
                  {merged.length} merged, {removed.length} removed
                </span>{' '}
                {disagreeing.length > 0 && (
                  <span className="rounded-full px-1.5 font-semibold text-warn bg-warn-soft leading-[18px]">{disagreeing.length} for you to decide</span>
                )}
              </>
            )}
            {look === 'undone' && (
              <>
                <span className="rounded-full bg-sunken border border-hairline px-1.5 leading-[18px]">Undone</span>{' '}
                {run.undone_at && <span>at {clock(run.undone_at)}, by you</span>}
              </>
            )}
            {look === 'failed' && <span>{failedSummary(run.error)}</span>}
          </p>
        </div>
      </div>

      {running && (
        <p role="status" className={`flex items-center gap-1.5 mt-2 pr-3 text-meta text-muted ${indent}`} data-tidy-running>
          <Loader2 size={14} className={`${spin} shrink-0`} aria-hidden="true" />
          {kwantName} is tidying its {state.memories} notes. This can take a minute.
        </p>
      )}

      {open && (
        <div id={bodyId} className={`kw-tidy-in mt-3 pr-3 ${indent} space-y-3`} data-tidy-body>
          {hasLists && (
            <>
              {look === 'undone' && <p className="text-meta text-muted">What it had changed:</p>}
              <RunChanges run={run} sourceOf={sourceOf} onOpenDispute={onOpenDispute} />
            </>
          )}
          <EarlierTidies runs={earlier} sourceOf={sourceOf} onOpenDispute={onOpenDispute} />
        </div>
      )}

      {confirming ? (
        <div className="mt-3 mx-3 mb-3 sm:ml-[52px]">
          <div
            role="alertdialog"
            aria-labelledby={`${uid}-q`}
            aria-describedby={`${uid}-qd`}
            className="kw-tidy-in bg-sunken border border-hairline-strong rounded-[10px] py-2.5 px-3 space-y-2"
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault();
                e.stopPropagation();
                closeConfirm();
              }
            }}
            data-tidy-confirm
          >
            <p id={`${uid}-q`} className="text-ui font-semibold text-ink">
              Undo {whenTidyInline(when)}?
            </p>
            <p id={`${uid}-qd`} className="text-meta text-ink2">
              All {run.memories_before} notes come back as they were before {clock(run.finished_at ?? run.started_at)}. Notes added since then stay.
              {disagreeing.length === 1 ? ' The open disagreement closes.' : disagreeing.length > 1 ? ' The open disagreements close.' : ''}
            </p>
            <div className="flex flex-col-reverse sm:flex-row sm:justify-end gap-2">
              <button ref={keepRef} type="button" className={`${quietBtn} max-sm:w-full`} onClick={closeConfirm}>
                Keep the tidy
              </button>
              <button type="button" className={`${primaryBtn} max-sm:w-full`} onClick={doUndo} aria-disabled={undoing ? true : undefined} data-tidy-undo-confirm>
                {undoing ? <Loader2 size={14} className={spin} aria-hidden="true" /> : <Undo2 size={14} aria-hidden="true" />}
                Undo the tidy
              </button>
            </div>
          </div>
        </div>
      ) : noFooter ? (
        <div className="h-3" />
      ) : (
        <div className="mt-3 px-3 py-2 border-t border-hairline flex flex-wrap sm:flex-nowrap items-center gap-2" data-tidy-footer>
          {(hasLists || earlier.length > 0) && (
            <button
              type="button"
              aria-expanded={open}
              aria-controls={bodyId}
              onClick={() => setOpen((v) => !v)}
              className={`inline-flex items-center gap-1 h-7 max-sm:h-11 max-sm:w-full rounded px-1 -mx-1 text-meta font-medium text-zinc-300 hover:text-ink ${focusRing}`}
              data-tidy-toggle
            >
              <ChevronDown size={14} aria-hidden="true" className={`transition-transform duration-[140ms] motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} />
              {look === 'failed' || !hasLists ? (open ? 'Hide earlier tidies' : 'Show earlier tidies') : open ? 'Hide changes' : 'Show changes'}
            </button>
          )}
          <span className={`sm:ml-auto flex gap-2 max-sm:w-full${notesOff ? ' empty:hidden' : ''}`}>
            {canUndo && (
              <button
                ref={undoRef}
                type="button"
                className={`${quietBtn} max-sm:flex-1`}
                aria-disabled={running ? true : undefined}
                onClick={() => {
                  if (running) return;
                  setCalm(null);
                  setConfirming(true);
                  afterRender(() => keepRef.current?.focus());
                }}
                data-tidy-undo
              >
                <Undo2 size={14} aria-hidden="true" /> Undo
              </button>
            )}
            {tidyNowBtn('max-sm:flex-1')}
          </span>
        </div>
      )}
      {calmLine(calm ?? offLine)}
    </section>
  );
};
