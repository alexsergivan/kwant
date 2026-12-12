import React from 'react';
import { AlertCircle, Clock, Info } from 'lucide-react';
import type { PlainError } from '../plainWords';

/**
 * The one message block (errors-said-once, Dec 7 2026): the kit's `.kw-msg` (mockup-kit/messages.css, MESSAGES.md).
 * Every failure, warning or calm "kwant is handling it" line in kwant uses it, in the one place the problem concerns
 * (the card, the item's pane, the field, the composer). Elsewhere show at most a <MessageChip> status word.
 *
 * - tone `bad`: the person must act, so it carries one action. role=alert.
 * - tone `warn`: kwant is handling it. No button, role=status.
 * - tone `info`: plain news. role=status.
 * - Raw server or driver text goes in `details` (behind "Show details"); at most 2 `items` show, the rest behind
 *   "Show all N".
 * - Keep it mounted with the same `problem` and change its props: it updates in place and never stacks.
 */

export type MessageTone = 'bad' | 'warn' | 'info';

export interface MessageAction {
  label: string;
  onClick: () => void;
  /** While the action runs: the button says `busyLabel` ("Sending…") and is disabled. The block stays. */
  busy?: boolean;
  busyLabel?: string;
}

export interface MessageProps {
  tone: MessageTone;
  /** Names the problem for the guard (data-problem) and keeps one block per problem. */
  problem: string;
  head: string;
  why?: string;
  /** Named paths or items: the first 2 show in the block, all of them behind "Show all N". */
  items?: string[];
  /** Raw server/driver text or a log line, behind "Show details". */
  details?: string | string[];
  /** The one action. Ignored for `warn` and `info`: only a problem the person must act on gets a button. */
  action?: MessageAction;
  className?: string;
  id?: string;
}

/** How many named items show before "Show all N". */
export const MESSAGE_ITEMS_SHOWN = 2;

const ICONS: Record<MessageTone, typeof AlertCircle> = { bad: AlertCircle, warn: Clock, info: Info };

/** "a and b" / "a, b and 3 more". */
export function namedItems(items: string[], shown = MESSAGE_ITEMS_SHOWN): string {
  const head = items.slice(0, shown);
  const rest = items.length - head.length;
  if (rest > 0) return `${head.join(', ')} and ${rest} more`;
  return head.length === 2 ? `${head[0]} and ${head[1]}` : head.join('');
}

export const Message: React.FC<MessageProps> = ({ tone, problem, head, why, items, details, action, className, id }) => {
  const Icon = ICONS[tone];
  const act = tone === 'bad' ? action : undefined;
  const list = items ?? [];
  const raw = details == null ? [] : (Array.isArray(details) ? details : [details]).filter((d) => d && d.trim());
  return (
    <div
      id={id}
      className={`kw-msg kw-msg--${tone}${className ? ` ${className}` : ''}`}
      role={tone === 'bad' ? 'alert' : 'status'}
      data-problem={problem}
      data-tone={tone}
    >
      <Icon className="kw-msg-icon" aria-hidden="true" />
      <div className="kw-msg-body">
        <p className="kw-msg-head">{head}</p>
        {(why || list.length > 0) && (
          <p className="kw-msg-why">
            {list.length > 0 && <span className="kw-msg-items">{namedItems(list)}. </span>}
            {why}
          </p>
        )}
        {list.length > MESSAGE_ITEMS_SHOWN && (
          <details className="kw-msg-more">
            <summary>Show all {list.length}</summary>
            <ul>
              {list.map((it, i) => (
                <li key={`${i}-${it}`}>{it}</li>
              ))}
            </ul>
          </details>
        )}
        {raw.length > 0 && (
          <details className="kw-msg-more">
            <summary>Show details</summary>
            <ul>
              {raw.map((d, i) => (
                <li key={i}>{d}</li>
              ))}
            </ul>
          </details>
        )}
      </div>
      {act && (
        <button type="button" className="kw-msg-act" onClick={act.onClick} disabled={act.busy} aria-busy={act.busy || undefined}>
          {act.busy ? (act.busyLabel ?? `${act.label}…`) : act.label}
        </button>
      )}
    </div>
  );
};

/** A Message from plainError(): the map decides tone, words and whether a retry belongs. */
export const PlainMessage: React.FC<{
  error: PlainError;
  problem?: string;
  items?: string[];
  /** The retry, used only when the map says one makes sense. */
  retry?: MessageAction;
  className?: string;
}> = ({ error, problem, items, retry, className }) => (
  <Message
    tone={error.tone}
    problem={problem ?? error.kind}
    head={error.head}
    why={error.why}
    items={items}
    details={error.raw}
    action={error.retry ? retry : undefined}
    className={className}
  />
);

/** A status word that points at the one place (row chips, sidebar): never the sentence again, never live. */
export const MessageChip: React.FC<{ tone?: MessageTone; children: string; className?: string }> = ({ tone, children, className }) => (
  <span className={`kw-msg-chip${tone && tone !== 'info' ? ` kw-msg-chip--${tone}` : ''}${className ? ` ${className}` : ''}`}>{children}</span>
);
