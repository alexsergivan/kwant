// Slice 1 work transparency (Iris, design.md section 2 "This reply started a plan", mockup 01): one quiet meta line
// under a reply whose turn wrote a plan: "7 steps planned  See plan". No card. See plan opens the Work tab (the Work
// sheet on a phone).
import React from 'react';
import { Route } from 'lucide-react';
import { plannedLabel } from './planLine';

export const PlannedLine: React.FC<{ count: number; botName: string; onSeePlan: () => void }> = ({ count, botName, onSeePlan }) => {
  const label = plannedLabel(count);
  if (!label) return null;
  return (
    <p className="mt-1.5 flex min-w-0 items-center gap-1.5 text-meta text-muted" data-reply-planned="">
      <Route size={12} aria-hidden="true" className="shrink-0" />
      <span className="tabular-nums">{label}</span>
      <button
        type="button"
        onClick={onSeePlan}
        aria-label={`See plan from ${botName}`}
        data-see-plan="reply"
        className="kws-hit ml-1 rounded-md px-1 font-semibold text-accent-ink hover:underline underline-offset-2 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--kw-focus)]"
      >
        See plan
      </button>
    </p>
  );
};
