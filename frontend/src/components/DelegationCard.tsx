import React, { useState } from 'react';
import { ArrowRightLeft, CheckCircle2, ShieldCheck, Undo2, Clock, ExternalLink, Hand, Loader2, Repeat, Square, XCircle, AlertTriangle } from 'lucide-react';
import { MarkdownRenderer } from './MarkdownRenderer';
import { ModernAvatar } from './ModernAvatar';
import { Sticker } from './Sticker';
import { Delegation, DelegationMeta, DelegationReview, DelegationStatus, DelegationWaiting, delegationReview, delegationRetryAt, delegationStatusLine, failoverText, isOpenDelegation, notStartedReason } from '../threads';
import { usageResetTime } from '../profiles';

export interface DelegationCardProps {
  meta: DelegationMeta;
  /** The message text: the result for `delegation_result`, kwnt's note otherwise. */
  text: string;
  messageId: string;
  /** Live record from `delegation_updated`, when known; wins over `meta.status`. */
  live?: Delegation | null;
  /** Place in line while the specialist's turn waits for a slot. */
  queuePos?: number | null;
  onOpenThread: (meta: DelegationMeta) => void;
  /** Stops the delegation; resolves to an error message on failure. */
  onCancel: (delegationId: string) => Promise<string | void>;
  flash?: boolean;
  /** 32j: the teammate is blocked on the person (an approval or a question in its thread), or waits out a usage limit. */
  waiting?: DelegationWaiting | null;
  /** 32j: for an approval, what it asks to do in the approval card's words ("send an email"). */
  waitingAction?: string | null;
  /** The hand-off never began and its result card is on screen too: that one gives the reason, this one doesn't repeat it. */
  reasonBelow?: boolean;
}

const LONG_RESULT = 1400;

const tone: Record<DelegationStatus, { icon: React.ReactNode; ring: string; text: string }> = {
  queued: { icon: <Clock size={13} aria-hidden="true" />, ring: 'border-warn/30', text: 'text-warn' },
  running: { icon: <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />, ring: 'border-sky-500/30', text: 'text-sky-300' },
  completed: { icon: <CheckCircle2 size={13} aria-hidden="true" />, ring: 'border-ok/30', text: 'text-ok' },
  failed: { icon: <XCircle size={13} aria-hidden="true" />, ring: 'border-bad/30', text: 'text-bad' },
  cancelled: { icon: <Square size={11} aria-hidden="true" />, ring: 'border-zinc-700', text: 'text-zinc-400' },
  interrupted: { icon: <AlertTriangle size={13} aria-hidden="true" />, ring: 'border-warn/30', text: 'text-warn' },
};

/** 32j: running but waiting on the person: queued's amber, a still hand instead of the spinner. */
const waitingTone = { ...tone.queued, icon: <Hand size={13} aria-hidden="true" /> };
/** limit-wait-says-so: running but held by a usage limit: the same quiet amber, a clock instead of the spinner. */
const limitTone = { ...tone.queued, icon: <Clock size={13} aria-hidden="true" /> };

/**
 * review-verdict-on-card: the lead's fresh-eyes check under the result card's status, instead of a second
 * chat message. A pass earned the card's one holo sticker; a send-back stays a plain amber chip.
 */
const ReviewLine: React.FC<{ review: DelegationReview; leadId?: string }> = ({ review, leadId }) => {
  const pass = review.verdict === 'passed';
  const verdict = pass ? 'passed' : 'sent back';
  return (
    <div data-review-verdict={review.verdict} className="basis-full flex items-start gap-2 min-w-0 mt-1">
      {review.by && (
        <ModernAvatar role={review.by} name={review.by} size={18} kwantId={leadId} className="flex-shrink-0 mt-px" />
      )}
      <p className="min-w-0 flex-1 text-meta text-zinc-400 leading-snug [overflow-wrap:anywhere]">
        <span className="inline-flex flex-wrap items-center gap-x-1.5 gap-y-1 align-middle">
          <span>
            Checked{review.by ? <> by <span className="text-zinc-200">{review.by}</span></> : null}
            <span className="sr-only">: {verdict}.{review.note ? " " : ""}</span>
          </span>
          {pass ? (
            <Sticker tone="holo" size="sm" icon={<ShieldCheck size={10} aria-hidden="true" />} className="pointer-events-none">
              <span aria-hidden="true">Passed</span>
            </Sticker>
          ) : (
            <span aria-hidden="true" className="kw-chip kw-chip-warn inline-flex items-center gap-1">
              <Undo2 size={10} aria-hidden="true" />
              Sent back
            </span>
          )}
        </span>
        {review.note && <span data-review-note className="block mt-0.5">{review.note}</span>}
      </p>
    </div>
  );
};

/**
 * A delegation in the lead's chat: who got the task, its live status, a link to the specialist's
 * thread and Stop while it runs. The result card also shows the specialist's answer.
 */
export const DelegationCard: React.FC<DelegationCardProps> = ({ meta, text, messageId, live, queuePos, onOpenThread, onCancel, flash, waiting, waitingAction, reasonBelow }) => {
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);

  const status: DelegationStatus = live?.status ?? meta.status;
  const isResult = meta.kind === 'delegation_result';
  const running = isOpenDelegation({ status });
  // A finished turn can't hold a live approval, but its question can still be open in Needs you:
  // then the card says one answer is all it needs, not "finished".
  const waitingOn = (status === 'running' && waiting) || (status === 'completed' && waiting === 'question') ? waiting : null;
  const t = waitingOn === 'usage_limit' ? limitTone : waitingOn ? waitingTone : tone[status] ?? tone.queued;
  const retryAt = waitingOn === 'usage_limit' ? delegationRetryAt(live) : null;
  // A usage limit isn't an ask: the thread button keeps its own words, "Go to it" is for the person's OK or answer.
  const asks = waitingOn === 'approval' || waitingOn === 'question';
  // The message says it too, so the line is right before the live record is here, and without it.
  const notStarted = notStartedReason(meta, text, live);
  const line = delegationStatusLine(status, meta.specialist_name, {
    queuePos,
    error: notStarted ? `not started: ${notStarted}` : live?.error,
    reasonBelow,
    waiting: waitingOn,
    action: waitingAction,
    back: retryAt ? usageResetTime(retryAt) : null,
  });
  const headingId = `dlg-${messageId}`;
  const long = isResult && text.length > LONG_RESULT;
  // 32m: only a finished result says it ran on another account; started, stalled, failed and stopped cards never do.
  const failover = isResult && status === 'completed' && meta.failover ? meta.failover : null;
  const failoverLabel = failover ? failoverText(meta.specialist_name, failover) : '';
  const review = isResult ? delegationReview(live, messageId) : null;

  const stop = async () => {
    setStopping(true);
    setError(null);
    const err = await onCancel(meta.delegation_id);
    if (err) setError(err);
    setStopping(false);
  };

  return (
    <section
      data-message-id={messageId}
      aria-labelledby={headingId}
      className={`flex items-start gap-3.5 w-full max-w-5xl rounded-xl ${flash ? 'kw-flash' : ''}`}
    >
      {isResult ? (
        <ModernAvatar role={meta.specialist_name} name={meta.specialist_name} size={34} kwantId={meta.specialist_id || undefined} />
      ) : (
        <div className="w-[34px] h-[34px] flex-shrink-0 rounded-full bg-zinc-900 border border-zinc-800 flex items-center justify-center">
          <ArrowRightLeft size={15} className="text-warn" aria-hidden="true" />
        </div>
      )}
      <div className={`flex-1 min-w-0 max-w-4xl rounded-2xl rounded-tl-sm border ${t.ring} bg-zinc-900/60 shadow-sm`}>
        <div className="px-4 pt-3 pb-2 flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="text-meta font-medium text-zinc-400">
            {isResult ? 'Result from' : meta.kind === 'delegation_stalled' ? 'Still running at' : 'Delegated to'}{' '}
            <span className="text-zinc-200">{meta.specialist_name}</span>
          </span>
          {failover && (
            <span
              data-failover-chip
              title={failoverLabel}
              className="inline-flex items-center gap-1 min-w-0 max-w-full px-1.5 py-px rounded-md border border-zinc-700/70 bg-zinc-800/40 text-meta text-zinc-400"
            >
              <Repeat size={10} className="flex-shrink-0" aria-hidden="true" />
              <span aria-hidden="true" className="min-w-0 [overflow-wrap:anywhere]">on {failover.to_name}</span>
              <span className="sr-only">{failoverLabel}</span>
            </span>
          )}
          <h3 id={headingId} className="basis-full text-ui font-semibold text-zinc-100 break-words">
            {meta.title}
          </h3>
          <p className={`basis-full flex items-center gap-1.5 text-meta ${t.text}`} role="status" aria-live="polite">
            {t.icon}
            <span className="min-w-0 break-words">{line}</span>
          </p>
          {review && <ReviewLine review={review} leadId={live?.lead_kwant_id ?? meta.lead_id} />}
        </div>

        {notStarted ? null : isResult ? (
          <div className="px-4 pb-2 text-ui text-zinc-200 leading-relaxed border-t border-zinc-800/80 pt-3">
            <div className={long && !expanded ? 'max-h-72 overflow-hidden relative' : ''}>
              <MarkdownRenderer content={text} />
              {long && !expanded && (
                <div className="absolute inset-x-0 bottom-0 h-12 bg-gradient-to-t from-zinc-900 to-transparent" aria-hidden="true" />
              )}
            </div>
            {long && (
              <button
                type="button"
                onClick={() => setExpanded((v) => !v)}
                aria-expanded={expanded}
                className="mt-1 text-meta font-medium text-sky-300 hover:text-sky-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 rounded"
              >
                {expanded ? 'Show less' : 'Show the whole answer'}
              </button>
            )}
          </div>
        ) : (
          meta.kind === 'delegation_stalled' && <p className="px-4 pb-2 text-meta text-zinc-400">{text}</p>
        )}

        <div className="px-4 pb-3 pt-1 flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => onOpenThread(meta)}
            aria-label={asks ? `Go to ${meta.specialist_name}'s thread` : undefined}
            className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-meta font-medium text-sky-300 bg-sky-500/10 border border-sky-500/30 hover:bg-sky-500/20 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${asks ? 'max-sm:min-h-[44px] max-sm:px-3.5' : ''}`}
          >
            <ExternalLink size={12} aria-hidden="true" />
            {asks ? 'Go to it' : `Open ${meta.specialist_name}'s thread`}
          </button>
          {running && (
            <button
              type="button"
              onClick={stop}
              disabled={stopping}
              aria-label={`Stop “${meta.title}”`}
              className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-meta font-medium text-bad bg-bad/10 border border-bad/30 hover:bg-bad/20 transition-colors disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-bad ${asks ? 'max-sm:min-h-[44px] max-sm:px-3.5' : ''}`}
            >
              <Square size={10} fill="currentColor" aria-hidden="true" />
              {stopping ? 'Stopping…' : 'Stop'}
            </button>
          )}
          {error && (
            <span role="alert" className="text-meta text-bad">
              {error}
            </span>
          )}
        </div>
      </div>
    </section>
  );
};
