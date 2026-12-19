// Slice 1 work transparency (Iris, design.md section 2 and 3, mockup 01): the path inside the Work tab. Done steps
// fold into one line ("3 done | read the ticket, wrote the plan, found the bug"), the Now step is raised with the bot's
// creature on its dot and its last live lines, then the Next steps on a dashed line with hollow dots.
//
// Trust: a light tick is the bot's word; a solid tick (step.checked) means kwant checked it. Slice 1 has no checks, so
// every tick is light. Plan text is the model's own words: drawn as React text, never as HTML, never auto-linked.
// No holo anywhere in the path. The shell (Pixel's WorkTab) owns the keyboard: every focusable row here is one
// element with data-work-step, tabIndex -1 and the focus ring, and this component handles no keys.
import React, { useState } from 'react';
import { Check, ChevronDown, FilePen, FileText, Globe, SquareTerminal, X, type LucideIcon } from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import type { WorkStep } from './types';
import type { WorkLiveIcon, WorkLiveLine } from './liveLines';

export interface WorkPathProps {
  /** In plan order, from workModel. Dropped items never get here. */
  steps: WorkStep[];
  botName: string;
  /** The bot whose creature sits on the Now dot. */
  botId: string;
  /** The Now step's newest live lines (liveLines()), oldest first. */
  live?: WorkLiveLine[];
  /** The person stopped the job: the steps ahead read "Not started". */
  stopped?: boolean;
  /** Clock for "6 min" (tests); by default the time it renders. */
  now?: number;
}

const ROW_FOCUS = 'rounded-[var(--kw-r-sm)] outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--kw-focus)]';

const LIVE_ICON: Record<WorkLiveIcon, LucideIcon | null> = { edit: FilePen, run: SquareTerminal, read: FileText, web: Globe, other: null };

/** "3 done | read the ticket, wrote the plan, found the bug": the plan's own words, first letter lowered. */
export function foldSummary(done: readonly WorkStep[]): string {
  return done.map((s) => lowerFirst(s.text.trim())).filter(Boolean).join(', ');
}

const lowerFirst = (t: string) => (t && !/^[A-Z]{2}/.test(t) ? t.charAt(0).toLowerCase() + t.slice(1) : t);

/** Whole minutes since `startedAt`, as the mockup's "6 min"; null when unknown. Under a minute reads "just now". */
export function nowFor(startedAt: string | undefined, now: number): string | null {
  const t = startedAt ? Date.parse(startedAt) : NaN;
  if (!Number.isFinite(t)) return null;
  const min = Math.floor(Math.max(0, now - t) / 60000);
  if (min < 1) return 'just now';
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  return `${h} h ${min % 60} min`;
}

/** The words a screen reader hears for a dot, since colour is never the only signal. */
export function dotWord(step: WorkStep, stopped = false): string {
  if (step.status === 'done') return step.checked ? 'Checked by kwant' : 'Done, bot says';
  if (step.status === 'failed') return 'Failed';
  if (step.status === 'now') return 'Now';
  return stopped ? 'Not started' : 'Next';
}

/** The line from a dot down to the next row: solid soft green below done steps, dashed below the steps ahead. */
const Rail: React.FC<{ ahead: boolean }> = ({ ahead }) => (
  <span
    aria-hidden="true"
    data-work-rail={ahead ? 'ahead' : 'done'}
    className={`absolute left-1/2 top-[24px] -bottom-1 -translate-x-1/2 border-l-2 ${ahead ? 'border-dashed border-hairline-strong' : 'border-ok/55'}`}
  />
);

const TickDot: React.FC<{ checked?: boolean }> = ({ checked }) => (
  <span
    aria-hidden="true"
    data-work-dot={checked ? 'checked' : 'done'}
    className={`relative z-[1] mt-0.5 inline-flex h-[18px] w-[18px] items-center justify-center rounded-full ${
      checked ? 'bg-ok text-panel' : 'bg-ok-soft text-ok ring-[1.5px] ring-inset ring-ok'
    }`}
  >
    <Check size={11} strokeWidth={3} />
  </span>
);

const HollowDot: React.FC<{ failed?: boolean }> = ({ failed }) => (
  <span
    aria-hidden="true"
    data-work-dot={failed ? 'failed' : 'next'}
    className={`relative z-[1] mt-0.5 inline-flex h-[18px] w-[18px] items-center justify-center rounded-full bg-panel ring-[1.5px] ring-inset ${
      failed ? 'text-bad ring-bad' : 'ring-hairline-strong'
    }`}
  >
    {failed && <X size={11} strokeWidth={3} />}
  </span>
);

const Row: React.FC<{ rail: 'done' | 'ahead' | null; dot: React.ReactNode; children: React.ReactNode; className?: string }> = ({ rail, dot, children, className = '' }) => (
  <li className={`kw-step-in relative grid grid-cols-[28px_minmax(0,1fr)] gap-x-[10px] pb-3 ${className}`}>
    <span className="relative flex justify-center">
      {dot}
      {rail && <Rail ahead={rail === 'ahead'} />}
    </span>
    {children}
  </li>
);

const LiveLineRow: React.FC<{ line: WorkLiveLine }> = ({ line }) => {
  const Icon = LIVE_ICON[line.icon];
  return (
    <li className="flex min-w-0 items-center gap-1.5 text-meta text-muted" data-work-live={line.icon}>
      {Icon ? <Icon size={12} aria-hidden="true" className="shrink-0" /> : <span aria-hidden="true" className="w-3 shrink-0" />}
      <span className="min-w-0 truncate">
        {line.verb}
        {line.code && (
          <>
            {' '}
            <code className="font-mono">{line.code}</code>
          </>
        )}
      </span>
    </li>
  );
};

export const WorkPath: React.FC<WorkPathProps> = ({ steps, botName, botId, live = [], stopped = false, now }) => {
  const [open, setOpen] = useState(false);
  const clock = now ?? Date.now();
  const nowIdx = steps.findIndex((s) => s.status === 'now');
  // Done steps fold, wherever they sit before the steps ahead; failed steps stay visible in their own rows.
  const done = steps.filter((s) => s.status === 'done');
  const rest = steps.filter((s) => s.status !== 'done');
  const items: React.ReactNode[] = [];

  if (done.length) {
    const summary = foldSummary(done);
    const last = rest.length === 0;
    items.push(
      <Row key="fold" rail={last && !open ? null : 'done'} dot={<TickDot checked={done.every((s) => s.checked)} />}>
        <button
          type="button"
          data-work-step="fold"
          tabIndex={-1}
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
          className={`${ROW_FOCUS} -mx-1 flex min-w-0 items-start gap-2 px-1 text-left text-meta text-ink2 hover:text-ink`}
        >
          <span className="min-w-0 flex-1 line-clamp-2">
            <span className="font-semibold text-ink">{done.length} done</span>
            <span aria-hidden="true" className="mx-1.5 text-muted">|</span>
            <span className="sr-only">: </span>
            {summary}
          </span>
          <ChevronDown size={14} aria-hidden="true" className={`mt-0.5 shrink-0 text-muted transition-transform motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} />
        </button>
      </Row>,
    );
    if (open) {
      done.forEach((s, i) => {
        const tail = i === done.length - 1 && rest.length === 0;
        items.push(
          <Row key={s.id} rail={tail ? null : 'done'} dot={<TickDot checked={s.checked} />}>
            <div data-work-step={s.id} tabIndex={-1} className={`${ROW_FOCUS} -mx-1 min-w-0 px-1 text-ui text-ink2`}>
              <span className="sr-only">{dotWord(s)}: </span>
              <span className="break-words">{s.text}</span>
            </div>
          </Row>,
        );
      });
    }
  }

  rest.forEach((s, i) => {
    const tail = i === rest.length - 1;
    // Below the done steps the rail is solid; from Now on (and below a failed step) it is dashed.
    const rail = tail ? null : 'ahead';
    if (s.status === 'now') {
      const since = nowFor(s.startedAt, clock);
      items.push(
        <Row
          key={s.id}
          rail={rail}
          className="before:absolute before:inset-x-[-8px] before:-top-1.5 before:bottom-1.5 before:rounded-[var(--kw-r-sm)] before:bg-working-soft before:ring-1 before:ring-inset before:ring-working/30 before:content-['']"
          dot={
            <span className="relative z-[1] -mt-0.5 inline-flex" aria-hidden="true" data-work-dot="now">
              <ModernAvatar kwantId={botId} name={botName} size={28} modelBadge={false} />
            </span>
          }
        >
          <div data-work-step={s.id} data-work-now="" tabIndex={-1} className={`${ROW_FOCUS} relative -mx-1 min-w-0 px-1`} aria-current="step">
            <p className="text-ui text-ink">
              <span className="sr-only">{dotWord(s)}: </span>
              <span className="break-words">{s.text}</span>
            </p>
            <p className="text-meta text-muted tabular-nums">
              {botName}
              {since && (
                <>
                  <span aria-hidden="true" className="mx-1.5">|</span>
                  <span className="sr-only">, </span>
                  {since}
                </>
              )}
            </p>
            {live.length > 0 && (
              <ul className="mt-1 space-y-0.5" aria-label={`What ${botName} is doing`}>
                {live.slice(-2).map((l) => (
                  <LiveLineRow key={l.id} line={l} />
                ))}
              </ul>
            )}
          </div>
        </Row>,
      );
      return;
    }
    const failed = s.status === 'failed';
    items.push(
      <Row key={s.id} rail={rail} dot={<HollowDot failed={failed} />}>
        <div data-work-step={s.id} tabIndex={-1} className={`${ROW_FOCUS} -mx-1 min-w-0 px-1`}>
          <p className={`text-ui ${failed ? 'text-ink' : 'text-ink2'}`}>
            <span className="sr-only">{dotWord(s, stopped)}: </span>
            <span className="break-words">{s.text}</span>
          </p>
          {stopped && s.status === 'next' && <p className="text-meta text-muted">Not started</p>}
        </div>
      </Row>,
    );
  });

  if (!items.length) return null;
  return (
    <ol className="kw-work-path list-none" aria-label={`${botName}'s plan`} data-work-path="" data-work-now-index={nowIdx >= 0 ? nowIdx : undefined}>
      {items}
    </ol>
  );
};
