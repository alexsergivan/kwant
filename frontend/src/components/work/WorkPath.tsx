// work-transparency slice 1: the path inside the Work tab. OWNED BY IRIS (s1-frontend-seam.md): this is the
// stand-in with the agreed props, so the shell, its states and its keyboard can ship and be tested. Iris replaces
// the body (fold of done steps, Now with live lines, Next on the dashed line); the props and the row rules stay.
import React from 'react';
import { Check, X } from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import type { WorkStep, WorkStepStatus } from './types';
import type { WorkLiveLine } from './liveLines';

export interface WorkPathProps {
  steps: WorkStep[];
  botName: string;
  /** ModernAvatar creature key for the Now dot. */
  botId: string;
  /** The Now step's newest live lines (liveLines.ts), oldest first. */
  live?: WorkLiveLine[];
  stopped?: boolean;
  /** Clock for tests; Iris's body uses it for Now's "6 min". */
  now?: number;
  /** Click or Enter on a step row; the shell decides what it does (shows the step's message in the chat). */
  onOpenStep?: (id: string) => void;
}

/** What a screen reader hears for each dot: status colour is never the only signal. */
export const STEP_WORDS: Record<WorkStepStatus, string> = {
  done: 'Done, bot says',
  now: 'Now',
  next: 'Next',
  failed: 'Failed',
};
const CHECKED_WORDS = 'Checked by kwant';

export const STEP_ROW = 'rounded-[var(--kw-r-sm)] focus:outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus';

const Dot: React.FC<{ status: WorkStepStatus; checked?: boolean }> = ({ status, checked }) => {
  const ring = 'w-[18px] h-[18px] rounded-full inline-flex items-center justify-center shrink-0';
  if (status === 'done' && checked) return <span className={`${ring} bg-ok text-panel`}><Check size={11} strokeWidth={3} aria-hidden="true" /></span>;
  if (status === 'done') return <span className={`${ring} bg-ok-soft text-ok ring-[1.5px] ring-ok`}><Check size={11} strokeWidth={3} aria-hidden="true" /></span>;
  if (status === 'failed') return <span className={`${ring} text-bad ring-[1.5px] ring-bad`}><X size={11} strokeWidth={3} aria-hidden="true" /></span>;
  return <span className={`${ring} ring-[1.5px] ring-hairline-strong`} />;
};

export const WorkPath: React.FC<WorkPathProps> = ({ steps, botName, botId, live, stopped, onOpenStep }) => (
  <ol className="px-4 py-3 flex flex-col gap-1" aria-label="Steps" data-work-path="">
    {steps.map((s) => {
      const now = s.status === 'now';
      const notStarted = !!stopped && s.status === 'next';
      const words = notStarted ? 'Not started' : s.status === 'done' && s.checked ? CHECKED_WORDS : STEP_WORDS[s.status];
      return (
        <li key={s.id}>
          <div
            role="button"
            tabIndex={-1}
            data-work-step={s.id}
            data-work-status={s.status}
            onClick={() => onOpenStep?.(s.id)}
            className={`${STEP_ROW} grid grid-cols-[28px_1fr] gap-2.5 items-start px-2 py-2 min-h-[44px] cursor-pointer ${now ? 'bg-working-soft ring-1 ring-inset ring-working/30' : 'hover:bg-ink/[0.04]'}`}
          >
            <span className="flex justify-center pt-0.5">
              {now ? <ModernAvatar name={botName} kwantId={botId} size={22} /> : <Dot status={s.status} checked={s.checked} />}
            </span>
            <span className="min-w-0">
              <span className="sr-only">{words}: </span>
              <span className={`block text-ui ${s.status === 'next' ? 'text-ink2' : 'text-ink'}`}>{s.text}</span>
              {now && <span className="block text-meta text-muted">{botName}</span>}
              {notStarted && <span className="block text-meta text-muted">Not started</span>}
              {s.note && <span className="block text-meta text-muted">{s.note}</span>}
              {now && live?.map((l) => (
                <span key={l.id} className="block text-meta text-muted truncate">
                  {l.verb}
                  {l.code && <> <code className="font-mono">{l.code}</code></>}
                </span>
              ))}
            </span>
          </div>
        </li>
      );
    })}
  </ol>
);
