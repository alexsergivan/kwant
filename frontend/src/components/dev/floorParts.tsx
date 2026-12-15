// Parts the production floor cards share: ProdFloorCard (a command on the floor) and DeployCard (kd3a, a deploy).
// Extracted from ProdFloorCard without changing its markup, so its look and tests stay as they were.
import React from 'react';
import { Target } from 'lucide-react';

export const FLOOR_BTN =
  'flex items-center justify-center gap-1.5 rounded-lg px-3 py-1.5 text-meta font-medium transition-colors min-h-[44px] sm:min-h-0 max-sm:w-full focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 disabled:cursor-not-allowed disabled:opacity-50 aria-disabled:opacity-50 aria-disabled:cursor-not-allowed';
/** The one amber action on a floor card ("Allow this deploy"). */
export const FLOOR_AMBER = `${FLOOR_BTN} bg-warn-soft text-warn shadow-sm hover:bg-warn/25`;
export const FLOOR_PLAIN = `${FLOOR_BTN} bg-zinc-800 text-zinc-300 hover:bg-zinc-700`;
export const FLOOR_QUIET = `${FLOOR_BTN} text-zinc-300 hover:bg-ink/[.06] hover:text-zinc-100`;

export interface BlastRow {
  key: string;
  label: string;
  value: React.ReactNode;
  /** A risk row (design.md: label in warn 600, row tint warn at 7%). */
  warn?: boolean;
}

/**
 * The "Blast radius" block. `labelCol` is the label column from sm up: ProdFloorCard keeps its 120 px, the deploy
 * card uses design.md's 132 px. On a phone the label sits above the value.
 */
export const BlastRadius: React.FC<{ rows: BlastRow[]; labelCol?: 'sm:grid-cols-[120px_1fr]' | 'sm:grid-cols-[132px_1fr]' }> = ({
  rows,
  labelCol = 'sm:grid-cols-[120px_1fr]',
}) => (
  <section aria-label="Blast radius" className="mb-3 overflow-hidden rounded-xl border border-ink/[0.14]">
    <h4 className="flex items-center gap-1.5 border-b border-ink/[0.14] bg-zinc-950/30 px-3 py-1.5 text-meta font-semibold text-zinc-400">
      <Target size={12} aria-hidden="true" />
      Blast radius
    </h4>
    <dl className="divide-y divide-ink/[0.08] text-meta">
      {rows.map((r) => (
        <div key={r.key} data-blast-row={r.key} data-warn={r.warn ? '' : undefined} className={`grid grid-cols-1 gap-0.5 px-3 py-2 ${labelCol} sm:gap-3${r.warn ? ' bg-warn/[.07]' : ''}`}>
          <dt className={r.warn ? 'font-semibold text-warn' : 'text-zinc-400'}>{r.label}</dt>
          <dd className="min-w-0 text-zinc-100 [overflow-wrap:anywhere]">{r.value}</dd>
        </div>
      ))}
    </dl>
  </section>
);
