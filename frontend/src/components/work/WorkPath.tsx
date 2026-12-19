// work-transparency slice 1: the path inside the Work tab. OWNED BY IRIS (s1-frontend-seam.md): this is the
// stand-in with the agreed props, so the shell, its states and its keyboard can ship and be tested. Iris replaces
// the body (fold of done steps, Now with live lines, Next on the dashed line); the props and the row rules stay.
import React from 'react';
import { Check, Hand, X } from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import type { WorkStep, WorkStepStatus } from './types';

export interface WorkPathProps {
  steps: WorkStep[];
  botName: string;
  botId?: string;
  live?: string[];
  stopped?: boolean;
  /** Click or Enter on a step row; the shell decides what it does (shows the step's message in the chat). */
  onOpenStep?: (id: string) => void;
}

/** What a screen reader hears for each dot: status colour is never the only signal. */
export const STEP_WORDS: Record<WorkStepStatus, string> = {
  done: 'Done, bot says',
  checked: 'Checked by kwant',
  now: 'Now',
  next: 'Next',
  failed: 'Failed',
  yours: 'Yours',
  not_started: 'Not started',
};

export const STEP_ROW = 'rounded-[var(--kw-r-sm)] focus:outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus';

const Dot: React.FC<{ status: WorkStepStatus }> = ({ status }) => {
  const ring = 'w-[18px] h-[18px] rounded-full inline-flex items-center justify-center shrink-0';
  if (status === 'done') return <span className={`${ring} bg-ok-soft text-ok ring-[1.5px] ring-ok`}><Check size={11} strokeWidth={3} aria-hidden="true" /></span>;
  if (status === 'checked') return <span className={`${ring} bg-ok text-panel`}><Check size={11} strokeWidth={3} aria-hidden="true" /></span>;
  if (status === 'failed') return <span className={`${ring} text-bad ring-[1.5px] ring-bad`}><X size={11} strokeWidth={3} aria-hidden="true" /></span>;
  if (status === 'yours') return <span className={`${ring} text-warn ring-[1.5px] ring-warn`}><Hand size={10} aria-hidden="true" /></span>;
  return <span className={`${ring} ring-[1.5px] ring-hairline-strong`} />;
};

export const WorkPath: React.FC<WorkPathProps> = ({ steps, botName, botId, live, onOpenStep }) => (
  <ol className="px-4 py-3 flex flex-col gap-1" aria-label="Steps" data-work-path="">
    {steps.map((s) => {
      const now = s.status === 'now';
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
              {now ? <ModernAvatar name={botName} kwantId={botId} size={22} /> : <Dot status={s.status} />}
            </span>
            <span className="min-w-0">
              <span className="sr-only">{STEP_WORDS[s.status]}: </span>
              <span className={`block text-ui ${s.status === 'not_started' || s.status === 'next' ? 'text-ink2' : 'text-ink'}`}>{s.title}</span>
              {now && <span className="block text-meta text-muted">{botName}</span>}
              {s.note && <span className="block text-meta text-muted">{s.note}</span>}
              {now && live?.map((l, i) => (
                <span key={i} className="block text-meta text-muted truncate">{l}</span>
              ))}
            </span>
          </div>
        </li>
      );
    })}
  </ol>
);
