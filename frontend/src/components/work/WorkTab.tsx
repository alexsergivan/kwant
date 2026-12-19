// work-transparency slice 1 (design.md §2-3, 04-states; Mira): the Work tab, first tab of the Panel and the body of
// the phone's Work sheet. One place for what the bot is doing now and what it does next. This file is the shell
// (header, states, keyboard); the path itself is WorkPath (Iris, s1-frontend-seam.md).
import React, { useLayoutEffect, useRef } from 'react';
import { CircleAlert, Info, LoaderCircle, Check, ShieldCheck } from 'lucide-react';
import { Sticker } from '../Sticker';
import { WorkPath } from './WorkPath';
import { stepLine } from './workModel';
import type { WorkView } from './types';

export interface WorkTabProps {
  view: WorkView;
  botName: string;
  botId?: string;
  /** Enter or a click on a step: show that step's reply in the chat. */
  onShowMessage?: (messageId: string) => void;
  /** Esc: focus goes back to the chat's composer. */
  onBackToChat?: () => void;
  /** Error state: load again. */
  onRetry?: () => void;
  /** The phone sheet hides the keys footer (no keyboard there). */
  phone?: boolean;
}

/** A 9x7 path glyph of our own (Mira's PATH_GLYPH, gen.py): three stops joined by a line, in currentColor. */
const PATH_GLYPH = ['##.......', '##.......', '.#.......', '.####....', '....#..##', '....####.', '.......##'];
export const PixelPath: React.FC<{ size?: number; className?: string }> = ({ size = 36, className }) => (
  <svg width={size} height={Math.round((size * 7) / 9)} viewBox="0 0 9 7" shapeRendering="crispEdges" fill="currentColor" aria-hidden="true" focusable="false" className={className} data-px-path="">
    {PATH_GLYPH.flatMap((row, y) => [...row].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} /> : null)))}
  </svg>
);

const clock = (iso?: string) => {
  if (!iso) return '';
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? '' : d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hour12: false });
};
const minutes = (from?: string, to?: string) => {
  const a = from ? Date.parse(from) : NaN;
  const b = to ? Date.parse(to) : Date.now();
  if (!Number.isFinite(a) || !Number.isFinite(b) || b < a) return '';
  const m = Math.max(1, Math.round((b - a) / 60000));
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`;
};

/** "just now", "12 min ago", "29 h ago", "3 days ago": static, worked out once per render, never a running clock. */
export const agoText = (iso?: string, now = Date.now()) => {
  const t = iso ? Date.parse(iso) : NaN;
  if (!Number.isFinite(t)) return '';
  const m = Math.max(0, Math.floor((now - t) / 60000));
  if (m < 1) return 'just now';
  if (m < 60) return `${m} min ago`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h} h ago`;
  return `${Math.floor(h / 24)} days ago`;
};

const Sep = () => <span aria-hidden="true" className="mx-1.5 inline-block h-3 w-px bg-[var(--kw-hairline-strong)] align-[-1px]" />;

const StatusChip: React.FC<{ view: WorkView }> = ({ view }) => {
  const { state, job } = view;
  if (state === 'stopped') return <span className="kw-chip" data-work-chip="stopped">Stopped</span>;
  // The turn is over but the plan isn't: say so plainly, never "Working" with a clock that keeps counting.
  if ((state === 'paused' || state === 'failed') && !view.running) return <span className="kw-chip" data-work-chip="paused">Paused</span>;
  if (state === 'finished' || ((state === 'no_plan') && !view.running))
    return (
      <span className="kw-chip kw-chip-ok" data-work-chip="finished">
        <Check size={12} aria-hidden="true" />
        {job?.key ? 'Landed' : 'Finished'}
      </span>
    );
  return (
    <span className="kw-chip kw-chip-info" data-work-chip="working">
      <LoaderCircle size={12} aria-hidden="true" />
      Working
    </span>
  );
};

/** Static skeleton: pulses only when the person allows motion. */
const Skeleton: React.FC = () => {
  const bar = 'block h-3 rounded-full bg-ink/[0.06] motion-safe:animate-pulse';
  return (
    <div data-work-loading="" aria-busy="true">
      <p role="status" className="sr-only">Loading the work</p>
      <div aria-hidden="true" className="px-4 py-4 border-b border-hairline flex flex-col gap-2">
        <span className={`${bar} w-1/3`} />
        <span className={`${bar} w-3/4`} />
      </div>
      <div aria-hidden="true" className="px-4 py-4 flex flex-col gap-5">
        {[58, 44, 72, 40].map((w) => (
          <span key={w} className="flex items-center gap-3">
            <span className="h-[18px] w-[18px] shrink-0 rounded-full bg-ink/[0.06] motion-safe:animate-pulse" />
            <span className={bar} style={{ width: `${w}%` }} />
          </span>
        ))}
      </div>
    </div>
  );
};

export const WorkTab: React.FC<WorkTabProps> = ({ view, botName, botId, onShowMessage, onBackToChat, onRetry, phone = false }) => {
  const rootRef = useRef<HTMLDivElement>(null);
  /** The step that keeps tabIndex 0 (roving): the last one focused, else Now, else the first. */
  const current = useRef<string | null>(null);

  const rows = () => Array.from(rootRef.current?.querySelectorAll<HTMLElement>('[data-work-step]') ?? []);

  useLayoutEffect(() => {
    const all = rows();
    if (!all.length) return;
    const keep =
      all.find((r) => r.dataset.workStep === current.current) ?? all.find((r) => r.dataset.workStatus === 'now') ?? all[0];
    for (const r of all) r.tabIndex = r === keep ? 0 : -1;
  });

  const onFocus = (e: React.FocusEvent) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('[data-work-step]');
    if (!row) return;
    current.current = row.dataset.workStep ?? null;
    for (const r of rows()) r.tabIndex = r === row ? 0 : -1;
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.defaultPrevented) return;
    const at = (e.target as HTMLElement).closest<HTMLElement>('[data-work-step]');
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Home' || e.key === 'End') {
      // Queried on each press: opening the fold adds rows (Iris's path).
      const all = rows();
      if (!all.length) return;
      e.preventDefault();
      const i = at ? all.indexOf(at) : -1;
      const to =
        e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : e.key === 'ArrowDown' ? Math.min(all.length - 1, i + 1) : Math.max(0, i < 0 ? 0 : i - 1);
      all[to].focus();
      return;
    }
    // Rows are role="button": Space acts like Enter (and doesn't scroll the list).
    if ((e.key === 'Enter' || e.key === ' ') && at) {
      e.preventDefault();
      at.click();
      return;
    }
    if (e.key === 'Escape' && onBackToChat) {
      // Handled here, so the Panel (which checks defaultPrevented) stays open: Esc in Work goes back to the chat.
      e.preventDefault();
      onBackToChat();
    }
  };

  const openStep = (id: string) => {
    const s = view.steps.find((x) => x.id === id);
    if (s?.messageId) onShowMessage?.(s.messageId);
  };

  const body = (() => {
    if (view.state === 'loading') return <Skeleton />;
    if (view.state === 'error')
      return (
        <div className="p-4">
          <div className="kw-msg kw-msg--bad" role="alert" data-work-error="">
            <CircleAlert className="kw-msg-icon" size={18} aria-hidden="true" />
            <div className="kw-msg-body">
              <p className="kw-msg-head">Couldn’t load the work.</p>
              <p className="kw-msg-why">kwant hit an error. The bot keeps working.</p>
              {view.error && (
                <details className="kw-msg-more">
                  <summary className="py-[14px] sm:py-0">Show details</summary>
                  <p className="font-mono [overflow-wrap:anywhere]">{view.error.request}</p>
                  <p>{view.error.status}</p>
                </details>
              )}
            </div>
            {onRetry && (
              <button type="button" className="kw-msg-act min-h-[44px] sm:min-h-0" onClick={onRetry} data-work-retry="">
                Try again
              </button>
            )}
          </div>
        </div>
      );
    if (view.state === 'empty')
      return (
        <div className="flex-1 flex flex-col items-center justify-center text-center px-8 py-16 gap-2" data-work-empty="">
          <PixelPath size={36} className="text-accent-ink mb-1" />
          <p className="text-ui font-semibold text-ink">No work yet</p>
          <p className="text-meta text-ink2 max-w-[260px]">
            When {botName} starts a job, its plan, its steps and who it hands work to show here.
          </p>
        </div>
      );

    const job = view.job;
    // Stopped and paused say when it ended ("You stopped it at step 4 of 7, 13:32"), with no running duration.
    const ended = view.state === 'stopped' || (view.state === 'paused' && !view.running) || (view.state === 'failed' && !view.running);
    // The last job (no turn running): "Last job: 5 of 5 steps done, finished 29 h ago", no start and no duration (F12).
    const last = view.state === 'finished';
    const started = ended || last ? '' : clock(job?.startedAt);
    const took = ended || last ? '' : minutes(job?.startedAt, view.running ? undefined : job?.endedAt);
    const endedAt = ended ? clock(job?.endedAt) : last && agoText(job?.endedAt) ? `finished ${agoText(job?.endedAt)}` : '';
    const line = stepLine(view);
    const hasPlan = !!view.counts;
    return (
      <>
        <header className="px-4 pt-4 pb-3 border-b border-hairline" data-work-header="">
          <div className="flex flex-wrap items-center gap-2 mb-2">
            {job?.key && (
              <span className="font-mono text-meta whitespace-nowrap px-1.5 py-0.5 rounded-[var(--kw-r-xs)] bg-accent-tint text-accent-ink" data-work-key="">
                {job.key}
              </span>
            )}
            <StatusChip view={view} />
            {/* The one holo in the Work tab, earned: a finished job kwant's landed check passed (design.md, Trust). */}
            {view.state === 'finished' && job?.checked && (
              <Sticker tone="holo" size="sm" icon={<ShieldCheck size={10} aria-hidden="true" />}>
                Matches the ticket
              </Sticker>
            )}
          </div>
          {job?.title && (
            <h2 className="text-body font-semibold text-ink line-clamp-2 [overflow-wrap:anywhere]" title={job.title}>
              {job.title}
            </h2>
          )}
          <p className="mt-1 text-meta text-muted tabular-nums" data-work-sub="">
            {line}
            {endedAt && `, ${endedAt}`}
            {started && (
              <>
                <Sep />
                started {started}
              </>
            )}
            {took && (
              <>
                <Sep />
                {took}
              </>
            )}
          </p>
        </header>
        {view.state === 'no_plan' && (
          <p className="mx-4 mt-3 flex gap-2 text-meta text-ink2" data-work-no-plan="">
            <Info size={14} className="shrink-0 mt-0.5 text-muted" aria-hidden="true" />
            <span>{botName} didn’t write a plan for this job, so what comes next isn’t known. Steps show as it works.</span>
          </p>
        )}
        <WorkPath steps={view.steps} botName={botName} botId={botId ?? botName} live={view.live} stopped={view.state === 'stopped' && hasPlan} onOpenStep={openStep} />
        {hasPlan && view.state !== 'stopped' && (
          <div className="px-4 pb-4 pl-[54px] text-meta text-muted flex flex-col gap-1" data-work-plan-note="">
            <p>
              {botName}’s plan{view.planUpdatedAt ? `, updated ${clock(view.planUpdatedAt)}` : ''}. It can change as the work goes.
            </p>
            <p>A light tick is the bot’s word. A solid tick means kwant checked it.</p>
          </div>
        )}
      </>
    );
  })();

  const footer =
    view.state === 'stopped' || view.state === 'paused' ? (
      <p className="px-4 py-3 border-t border-hairline text-meta text-ink2" data-work-carry-on="">
        Say “carry on” in the chat to pick it up.
      </p>
    ) : !phone && view.steps.length > 0 ? (
      <p className="px-4 py-2 border-t border-hairline text-meta text-muted" data-work-keys="">
        <kbd className="font-sans">↑</kbd> <kbd className="font-sans">↓</kbd> steps
        <Sep />
        {view.steps.some((s) => s.messageId) && (
          <>
            <kbd className="font-sans">Enter</kbd> show in chat
            <Sep />
          </>
        )}
        <kbd className="font-sans">Esc</kbd> back to chat
      </p>
    ) : null;

  return (
    <div ref={rootRef} className="flex-1 min-h-0 flex flex-col" data-work-tab="" data-work-state={view.state} onKeyDown={onKeyDown} onFocus={onFocus}>
      <div className="flex-1 min-h-0 overflow-y-auto flex flex-col">{body}</div>
      {footer}
    </div>
  );
};
