// Slice 1 work transparency (Iris, design.md section 2 and 3, mockup 01): the path inside the Work tab. Done steps
// fold into one line ("3 done | read the ticket, wrote the plan, found the bug"), the Now step is raised with the bot's
// creature on its dot and its last live lines, then the Next steps on a dashed line with hollow dots.
//
// Trust: a light tick is the bot's word; a solid tick (`checked: true`) means kwant checked it. Slice 1 has no checks,
// so every tick is light. Plan text is the model's own words: drawn as React text, never as HTML, never auto-linked.
// No holo anywhere in the path. The shell (Pixel's WorkTab) owns the keyboard: every focusable row here is one
// element with data-work-step, tabIndex -1 and the focus ring, and this component handles no keys. Enter in the shell
// clicks the row: the fold opens or closes, any other row calls onOpenStep.
//
// Geometry (Mira's design check, fixes 2 and 3): each row is a 28 px dot column, gap 10, padding 7 px top and bottom
// (9 px under 640 px), body 4 px down, so a one-line row is 40 px on desktop and 44 px on a phone. The rail is one
// 2 px line through the dot column's centre from a dot to the next one: solid soft green below done steps, dashed
// --kw-hairline-strong from Now down to the last step ahead (none below the last).
import React, { useState } from 'react';
import { Check, ChevronDown, FilePen, FileText, Globe, SquareTerminal, X, type LucideIcon } from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import type { WorkStep, WorkStepStatus } from './types';
import type { WorkLiveIcon, WorkLiveLine } from './liveLines';

export interface WorkPathProps {
  /** In plan order, from workModel. Dropped items never get here. */
  steps: WorkStep[];
  botName: string;
  /** The bot whose creature sits on the Now dot. */
  botId?: string;
  /** The Now step's newest live lines (liveLines()), oldest first. */
  live?: readonly WorkLiveLine[];
  /** The person stopped the job: nothing is working, the steps left read "Not started". */
  stopped?: boolean;
  /** Clock for "6 min" (tests); by default the time it renders. */
  now?: number;
  /** Click or Enter on a step row (not the fold); the shell decides what it does. */
  onOpenStep?: (id: string) => void;
}

const ROW_FOCUS = 'rounded-[var(--kw-r-sm)] outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus';
/** One row: dot column and body, 40 px desktop / 44 px phone for one line. */
const ROW = `${ROW_FOCUS} relative grid w-full grid-cols-[28px_minmax(0,1fr)] gap-x-[10px] py-[7px] pr-2 text-left min-h-[40px] max-[639px]:py-[9px] max-[639px]:min-h-[44px]`;
const BODY = 'min-w-0 pt-1';

const LIVE_ICON: Record<WorkLiveIcon, LucideIcon | null> = { edit: FilePen, run: SquareTerminal, read: FileText, web: Globe, other: null };

const lowerFirst = (t: string) => (t && !/^[A-Z]{2}/.test(t) ? t.charAt(0).toLowerCase() + t.slice(1) : t);

/** "read the ticket, wrote the plan, found the bug": the plan's own words, first letter lowered. */
export function foldSummary(done: readonly { text: string }[]): string {
  return done.map((s) => lowerFirst(s.text.trim())).filter(Boolean).join(', ');
}

/** Whole minutes since `at`, as the mockup's "6 min"; null when unknown. Under a minute reads "just now". */
export function nowFor(at: string | undefined, now: number): string | null {
  const t = at ? Date.parse(at) : NaN;
  if (!Number.isFinite(t)) return null;
  const min = Math.floor(Math.max(0, now - t) / 60000);
  if (min < 1) return 'just now';
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  return `${h} h ${min % 60} min`;
}

/** How a dot is drawn: a step's status, plus kwant's solid tick and a stopped job's steps left. */
export type DotStatus = WorkStepStatus | 'checked' | 'not_started';

/** What a dot is when drawn: a done step kwant checked is solid; a stopped job has no Now, its steps left are not started. */
export function shownStatus(status: WorkStepStatus, stopped = false, checked = false): DotStatus {
  if (status === 'done' && checked) return 'checked';
  if (stopped && (status === 'now' || status === 'next')) return 'not_started';
  return status;
}

/** The words a screen reader hears for a dot, since colour is never the only signal. */
export const STEP_WORDS: Record<DotStatus, string> = {
  done: 'Done, bot says',
  checked: 'Checked by kwant',
  now: 'Now',
  next: 'Next',
  failed: 'Failed',
  not_started: 'Not started',
};

export function dotWord(status: WorkStepStatus, stopped = false, checked = false): string {
  return STEP_WORDS[shownStatus(status, stopped, checked)];
}

type RailKind = 'done' | 'ahead';

/**
 * The line from this row's dot down to the next row's dot. It runs from the dot's bottom (`top`) past the row's own
 * bottom by the next row's padding and dot offset (7 + 5 px, 9 + 5 on a phone), so it meets the next dot exactly.
 */
const Rail: React.FC<{ kind: RailKind; avatar?: boolean }> = ({ kind, avatar }) => (
  <span
    aria-hidden="true"
    data-work-rail={kind}
    className={`pointer-events-none absolute left-[13px] w-0 border-l-2 -bottom-[12px] max-[639px]:-bottom-[14px] ${
      avatar ? 'top-[37px] max-[639px]:top-[39px]' : 'top-[30px] max-[639px]:top-[32px]'
    } ${kind === 'ahead' ? 'border-dashed border-hairline-strong' : 'border-ok/55'}`}
  />
);

const DOT = 'relative z-[1] mt-[5px] inline-flex h-[18px] w-[18px] items-center justify-center rounded-full';

const Dot: React.FC<{ status: DotStatus }> = ({ status }) => {
  if (status === 'done' || status === 'checked')
    return (
      <span aria-hidden="true" data-work-dot={status} className={`${DOT} ${status === 'checked' ? 'bg-ok text-panel' : 'bg-ok-soft text-ok ring-[1.5px] ring-inset ring-ok'}`}>
        <Check size={11} strokeWidth={3} />
      </span>
    );
  if (status === 'failed')
    return (
      <span aria-hidden="true" data-work-dot="failed" className={`${DOT} bg-panel text-bad ring-[1.5px] ring-inset ring-bad`}>
        <X size={11} strokeWidth={3} />
      </span>
    );
  return <span aria-hidden="true" data-work-dot={status} className={`${DOT} bg-panel ring-[1.5px] ring-inset ring-hairline-strong`} />;
};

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

export const WorkPath: React.FC<WorkPathProps> = ({ steps, botName, botId, live = [], stopped = false, now, onOpenStep }) => {
  const [open, setOpen] = useState(false);
  const clock = now ?? Date.now();
  // Done steps (checked or not) fold, wherever they sit before the steps ahead; failed steps stay in their own rows.
  const isDone = (s: WorkStep) => s.status === 'done';
  const done = steps.filter(isDone);
  const rest = steps.filter((s) => !isDone(s));
  const items: React.ReactNode[] = [];

  if (done.length) {
    const allChecked = done.every((s) => !!s.checked);
    const last = rest.length === 0;
    items.push(
      <li key="fold" className="kw-step-in relative">
        {/* Mira's re-check fix 4: on a stopped job the green line ends at the last done step; dashed from there. */}
        {!(last && !open) && <Rail kind={stopped && !open ? 'ahead' : 'done'} />}
        <button
          type="button"
          data-work-step="fold"
          data-work-status="fold"
          tabIndex={-1}
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
          className={`${ROW} cursor-pointer text-meta text-ink2 hover:text-ink`}
        >
          <span className="flex justify-center">
            <Dot status={allChecked ? 'checked' : 'done'} />
          </span>
          <span className={`${BODY} flex min-w-0 items-start gap-2`}>
            <span className="min-w-0 flex-1 line-clamp-2 leading-5">
              <span className="font-semibold text-ink">{done.length} done</span>
              <span aria-hidden="true" className="mx-1.5 text-muted">|</span>
              <span className="sr-only">: </span>
              {foldSummary(done)}
            </span>
            <ChevronDown size={14} aria-hidden="true" className={`mt-[3px] shrink-0 text-muted transition-transform motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} />
          </span>
        </button>
      </li>,
    );
    if (open) {
      done.forEach((s, i) => {
        const tail = i === done.length - 1 && rest.length === 0;
        const dot = shownStatus(s.status, false, s.checked);
        items.push(
          <li key={s.id} className="kw-step-in relative">
            {!tail && <Rail kind={stopped && i === done.length - 1 ? 'ahead' : 'done'} />}
            <div role="button" data-work-step={s.id} data-work-status={dot} tabIndex={-1} onClick={() => onOpenStep?.(s.id)} className={`${ROW} cursor-pointer`}>
              <span className="flex justify-center">
                <Dot status={dot} />
              </span>
              <span className={BODY}>
                <span className="block text-ui text-ink2">
                  <span className="sr-only">{STEP_WORDS[dot]}: </span>
                  <span className="break-words">{s.text}</span>
                </span>
                {s.note && <span className="block text-meta text-muted">{s.note}</span>}
              </span>
            </div>
          </li>,
        );
      });
    }
  }

  rest.forEach((s, i) => {
    const tail = i === rest.length - 1;
    // From Now on (and below a failed step) the rail is dashed.
    const status = shownStatus(s.status, stopped);
    if (status === 'now') {
      const since = nowFor(s.startedAt, clock);
      items.push(
        <li
          key={s.id}
          className="kw-step-in relative before:absolute before:inset-x-[-8px] before:inset-y-0 before:rounded-[var(--kw-r-sm)] before:bg-working-soft before:ring-1 before:ring-inset before:ring-working/30 before:content-['']"
        >
          {!tail && <Rail kind="ahead" avatar />}
          <div
            role="button"
            data-work-step={s.id}
            data-work-status="now"
            data-work-now=""
            tabIndex={-1}
            aria-current="step"
            onClick={() => onOpenStep?.(s.id)}
            className={`${ROW} cursor-pointer`}
          >
            {/* ModernAvatar 28 renders 32 (kw-avatar-sm), centred on the rail; it overflows its 28 px column by 2 px a
                side so the Now title keeps the other titles' x. */}
            <span className="relative z-[1] -mt-[2px] flex justify-center" aria-hidden="true" data-work-dot="now">
              <ModernAvatar kwantId={botId} name={botName} size={28} modelBadge={false} />
            </span>
            <span className={BODY}>
              <span className="block text-ui text-ink">
                <span className="sr-only">{dotWord('now')}: </span>
                <span className="break-words">{s.text}</span>
              </span>
              <span className="block text-meta text-muted tabular-nums">
                {botName}
                {since && (
                  <>
                    <span aria-hidden="true" className="mx-1.5">|</span>
                    <span className="sr-only">, </span>
                    {since}
                  </>
                )}
              </span>
              {s.note && <span className="block text-meta text-muted">{s.note}</span>}
              {live.length > 0 && (
                <ul className="mt-1 space-y-0.5" aria-label={`What ${botName} is doing`}>
                  {live.slice(-2).map((l) => (
                    <LiveLineRow key={l.id} line={l} />
                  ))}
                </ul>
              )}
            </span>
          </div>
        </li>,
      );
      return;
    }
    // A stopped step: no creature, no live lines, no clock; "Not started" under it (mockup 04 Stopped).
    const sub = status === 'not_started' ? s.note || 'Not started' : s.note;
    items.push(
      <li key={s.id} className="kw-step-in relative">
        {!tail && <Rail kind="ahead" />}
        <div role="button" data-work-step={s.id} data-work-status={status} tabIndex={-1} onClick={() => onOpenStep?.(s.id)} className={`${ROW} cursor-pointer hover:bg-ink/[0.04]`}>
          <span className="flex justify-center">
            <Dot status={status} />
          </span>
          <span className={BODY}>
            <span className={`block text-ui ${status === 'next' ? 'text-ink2' : 'text-ink'}`}>
              <span className="sr-only">{STEP_WORDS[status]}: </span>
              <span className="break-words">{s.text}</span>
            </span>
            {sub && <span className="block text-meta text-muted">{sub}</span>}
          </span>
        </div>
      </li>,
    );
  });

  if (!items.length) return null;
  const nowIdx = stopped ? -1 : steps.findIndex((s) => s.status === 'now');
  return (
    <ol className="kw-work-path list-none px-4 py-3" aria-label={`${botName}'s plan`} data-work-path="" data-work-now-index={nowIdx >= 0 ? nowIdx : undefined}>
      {items}
    </ol>
  );
};

