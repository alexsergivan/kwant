// needs-you-one-count R3 (Mira's design.md, "the Older row"): review items over 14 days old fold into one quiet
// row at the very end of Done, "Older results to check · N". It expands in place: the first open fetches
// `?older=1`, the list hangs under the row in the same hairline box, newest first, 25 at a time. Nothing here
// approves, sends back or hides anything; the count is the server's `counts.to_review_older`.
import React, { useEffect, useRef } from 'react';
import { ChevronDown, Loader2 } from 'lucide-react';
import type { InboxItem } from '../api/inbox';
import { OLDER_STEP, type OlderState } from '../inboxStore';

/** Own art in the kit's pixel style: a small stack of cards (Mira's STACK in design/src/gen.py). */
const STACK = ['..######', '..#....#', '######.#', '#....#.#', '#.##.#.#', '#....###', '#.##.#..', '#....#..', '######..'];

const StackGlyph: React.FC = () => (
  <svg
    viewBox={`0 0 ${STACK[0].length} ${STACK.length}`}
    width={16}
    height={16}
    aria-hidden="true"
    data-older-glyph
    className="shrink-0 text-zinc-400"
    style={{ shapeRendering: 'crispEdges' }}
  >
    {STACK.flatMap((row, y) => [...row].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} fill="currentColor" /> : null)))}
  </svg>
);

export const OLDER_TITLE = 'Older results to check';
export const OLDER_LINE = 'Over 14 days old. Kept until you check them.';

/** "Show 25 more", or the real rest on the last step ("Show 12 more"). */
export const showMoreText = (left: number): string => `Show ${Math.min(OLDER_STEP, left)} more`;

export interface OlderResultsProps {
  /** `counts.to_review_older`; the row shows only above 0. */
  count: number;
  older: OlderState;
  onToggle: () => void;
  onRetry: () => void;
  onMore: () => void;
  /** Draws one row as the page's own QueueRow. */
  row: (i: InboxItem) => React.ReactNode;
}

export const OlderResults: React.FC<OlderResultsProps> = ({ count, older, onToggle, onRetry, onMore, row }) => {
  const listRef = useRef<HTMLUListElement>(null);
  // After Show more, focus moves to the first new row.
  const focusFrom = useRef<number | null>(null);
  useEffect(() => {
    const at = focusFrom.current;
    if (at == null) return;
    focusFrom.current = null;
    const opts = listRef.current?.querySelectorAll<HTMLElement>('[role="option"]');
    opts?.[at]?.focus();
  }, [older.shown]);

  if (count <= 0) return null;
  const items = older.items ?? [];
  const listed = items.slice(0, older.shown);
  const left = items.length - listed.length;
  return (
    <div className="mt-2 rounded-[14px] border border-hairline" data-older>
      <button
        type="button"
        onClick={onToggle}
        aria-expanded={older.open}
        aria-controls="older-list"
        aria-label={`${OLDER_TITLE}, ${count}`}
        aria-describedby="older-line"
        data-older-row
        className="kw-focus w-full min-h-[56px] sm:min-h-[52px] px-3.5 py-2 flex items-center gap-3 rounded-[14px] text-left hover:bg-raised"
      >
        <StackGlyph />
        <span className="min-w-0 flex-1">
          <span className="block text-ui font-medium text-ink2 truncate">
            {OLDER_TITLE} <span className="text-muted">· {count}</span>
          </span>
          <span id="older-line" className="block text-meta text-muted">
            {OLDER_LINE}
          </span>
        </span>
        <span className="shrink-0 -mr-2.5 sm:mr-0 h-11 w-11 sm:h-4 sm:w-4 flex items-center justify-center" aria-hidden="true">
          <ChevronDown size={16} className={`text-muted transition-transform duration-[160ms] motion-reduce:transition-none ${older.open ? 'rotate-180' : ''}`} />
        </span>
      </button>
      {older.open && (
        <div id="older-list" className="p-2 pt-0" data-older-list>
          {older.loading && !older.items && (
            <p role="status" className="px-1.5 py-2 flex items-center gap-2 text-meta text-muted" data-older-loading>
              <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
              Loading older results
            </p>
          )}
          {older.error && (
            <div role="alert" className="px-1.5 py-1 flex items-center gap-2 text-meta text-bad" data-older-error>
              <span>Couldn’t load older results.</span>
              <button
                type="button"
                onClick={onRetry}
                className="kw-focus ml-auto px-2.5 min-h-[44px] sm:min-h-[28px] rounded-lg border border-bad/30 hover:bg-bad/10"
                data-older-retry
              >
                Try again
              </button>
            </div>
          )}
          {listed.length > 0 && (
            <ul ref={listRef} role="presentation" className="space-y-2">
              {listed.map(row)}
            </ul>
          )}
          {left > 0 && (
            <button
              type="button"
              onClick={() => {
                focusFrom.current = listed.length;
                onMore();
              }}
              className="kw-focus mt-2 w-full min-h-[44px] sm:min-h-[32px] rounded-lg text-meta font-medium text-ink2 hover:bg-raised"
              data-older-more
            >
              {showMoreText(left)}
            </button>
          )}
        </div>
      )}
    </div>
  );
};
