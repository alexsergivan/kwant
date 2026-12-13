// one-ask-one-reply F1 (#1808), Mira's D1 "Several bots working": with 2 or more bots working in one chat, one group
// card at the end of the stream, one compact row per running bot (name, what it's on, the ask, timer, Stop).
// Rows are keyed by turn id. A bot waiting for the person is never a row here (WorkingStrip says it, once).
import React, { useEffect, useState } from 'react';
import { CornerDownRight, Square } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { LiveActivityList } from './ActivityList';
import { formatClock } from '../activity';
import { WORKING_ROWS_SHOWN, type WorkingRow } from '../workingGroup';

/** One clock for every row, ticking once a second; frozen (no tick) when `frozen`. */
function useNow(frozen: boolean, initial?: number): number {
  const [now, setNow] = useState(() => initial ?? Date.now());
  useEffect(() => {
    if (frozen) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [frozen]);
  return now;
}

export const WorkingGroup: React.FC<{
  rows: WorkingRow[];
  /** Turn ids whose Stop was pressed and that the server hasn't ended yet. */
  stopping?: ReadonlySet<string>;
  onStop?: (row: WorkingRow) => void;
  phone?: boolean;
  /** Tests and shots: the clock's "now". */
  now?: number;
}> = ({ rows, stopping, onStop, phone = false, now: fixedNow }) => {
  const ticking = useNow(fixedNow !== undefined, fixedNow);
  const now = fixedNow ?? ticking;
  const [openId, setOpenId] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const shown = all ? rows : rows.slice(0, WORKING_ROWS_SHOWN);
  const more = rows.length - shown.length;
  return (
    <div className="w-full max-w-5xl !mt-3 sm:pl-12" data-working-group="">
      <div
        role="group"
        aria-label={`${rows.length} bots working`}
        className="max-w-4xl rounded-2xl bg-panel ring-1 ring-inset ring-hairline py-1 pl-3 pr-1.5"
      >
        <ul className="divide-y divide-hairline">
          {shown.map((r) => {
            const isStopping = !!stopping?.has(r.turnId);
            const open = openId === r.turnId;
            const name = r.name || 'A bot';
            return (
              <li key={r.turnId} data-working-row={r.turnId} data-open={open ? '' : undefined}>
                <div className={`flex items-center gap-2.5 ${phone ? 'min-h-[44px]' : 'min-h-[40px]'}`}>
                  <button
                    type="button"
                    aria-expanded={open}
                    aria-controls={`wg-steps-${r.turnId}`}
                    onClick={() => setOpenId(open ? null : r.turnId)}
                    className="flex min-w-0 flex-1 items-center gap-2.5 self-stretch rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus"
                  >
                    <span className="inline-flex shrink-0" aria-hidden="true">
                      <ModernAvatar role={name} name={name} size={22} kwantId={r.kwantId} modelBadge={false} />
                    </span>
                    <span className="min-w-0 flex-1 truncate text-ui text-ink2" data-working-doing="">
                      <span className="font-semibold text-ink">{name}</span> {r.doing}
                    </span>
                    {!phone && r.ask && (
                      <span className="hidden sm:inline-flex min-w-0 max-w-[220px] items-center gap-1 text-meta text-muted" data-working-ask="">
                        <CornerDownRight size={12} aria-hidden="true" className="shrink-0" />
                        <span className="truncate">“{r.ask}”</span>
                      </span>
                    )}
                    <span className="w-10 shrink-0 text-right text-meta tabular-nums text-muted" data-working-timer="">
                      {r.queued ? 'In line' : formatClock(now - r.startedAt)}
                    </span>
                  </button>
                  <button
                    type="button"
                    // aria-disabled, not disabled: focus stays on the pressed Stop while it says "Stopping…".
                    aria-disabled={isStopping || !onStop || undefined}
                    onClick={() => {
                      if (!isStopping) onStop?.(r);
                    }}
                    aria-label={isStopping ? `Stopping ${name}` : `Stop ${name}`}
                    className={`relative shrink-0 inline-flex h-7 items-center gap-1.5 rounded-lg px-2 text-meta text-muted transition-colors motion-reduce:transition-none hover:bg-surface-overlay hover:text-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus aria-disabled:cursor-default aria-disabled:hover:bg-transparent aria-disabled:hover:text-muted ${
                      phone ? "after:absolute after:-inset-y-2 after:inset-x-0 after:content-['']" : ''
                    }`}
                  >
                    <Square size={10} fill="currentColor" aria-hidden="true" />
                    <span>{isStopping ? 'Stopping…' : 'Stop'}</span>
                  </button>
                </div>
                {open && (
                  <div id={`wg-steps-${r.turnId}`} className="pb-2 pr-1.5" data-working-steps="">
                    {r.live?.steps.length ? (
                      <LiveActivityList live={r.live} idBase={`wg-${r.turnId}`} compact={phone} who={name} />
                    ) : (
                      <p className="py-1 text-meta text-muted">{r.queued ? 'Waiting in line.' : 'No steps yet.'}</p>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
        {more > 0 && (
          <button
            type="button"
            onClick={() => setAll(true)}
            className="flex h-8 w-full items-center rounded-lg text-meta text-accent-ink hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus"
            data-working-more=""
          >
            Show {more} more
          </button>
        )}
      </div>
    </div>
  );
};
