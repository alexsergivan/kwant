import React from 'react';
import { Check, CircleAlert, CircleDot, Clock, Hand, LoaderCircle, type LucideIcon } from 'lucide-react';
import { STATUS_WORD, statusLineText, type StatusKind, type StatusLineValue } from '../statusLine';

const ICON: Record<StatusKind, LucideIcon> = {
  working: LoaderCircle,
  waiting: Hand,
  standing: CircleDot,
  done: Check,
  stuck: CircleAlert,
  resting: Clock,
};

interface StatusLineProps extends StatusLineValue {
  /** Up to two lines instead of one truncated line (the chat list's asks). */
  wrap?: boolean;
  /** The detail on its own line under the word, each cut to one line (a sidebar row that waits for you). */
  stacked?: boolean;
  className?: string;
  /** Extra classes for the stacked detail's line only, such as the room a row's buttons need. */
  detailClassName?: string;
  /** The tooltip; the whole line when missing, none when null (a row that has its own tooltip). */
  title?: string | null;
  /** Extra data attributes the callers' tests and queries use (data-bot-busy, data-bot-done). */
  data?: Record<string, string | undefined>;
  id?: string;
}

/**
 * One plain line per bot (tokens.json > statusLine): the icon and the word in the status colour, then " · detail" in
 * muted ink. Working's spinner is still under reduced motion. Text only: the detail is never HTML.
 */
export const StatusLine: React.FC<StatusLineProps> = ({ kind, word, detail, wrap = false, stacked = false, className = '', detailClassName = '', title, data, id }) => {
  const Icon = ICON[kind];
  const w = word ?? STATUS_WORD[kind];
  const full = statusLineText({ kind, word, detail });
  return (
    <p
      id={id}
      className={`kw-sl flex items-start gap-1.5 min-w-0 text-meta${wrap ? '' : ' truncate'} ${className}`}
      data-kind={kind}
      title={title === null ? undefined : title ?? full}
      {...data}
    >
      <Icon size={12} strokeWidth={2.25} className="kw-sl-icon shrink-0" aria-hidden="true" />
      {stacked && detail ? (
        // Its own key, so a row that starts or stops waiting gets a new element: the one-line span kept with new classes
        // had an empty text column for one frame under Reduce motion (flex-grow started from 0).
        <span key="stacked" className="min-w-0 flex-1">
          <span className="kw-sl-word block truncate font-semibold">{w}</span>
          {/* Not drawn, but read: the line stays "Waiting for you · Check …" and the words never run together. */}
          <span className="sr-only">{' · '}</span>
          <span className={`kw-sl-detail block truncate ${detailClassName}`}>{detail}</span>
        </span>
      ) : (
        <span className={`min-w-0 ${wrap ? 'line-clamp-2 whitespace-normal' : 'truncate'}`}>
          <span className="kw-sl-word font-semibold">{w}</span>
          {detail && <span className="kw-sl-detail">{` · ${detail}`}</span>}
        </span>
      )}
    </p>
  );
};
