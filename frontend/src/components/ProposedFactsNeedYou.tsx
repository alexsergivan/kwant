import React, { useEffect, useRef, useState } from 'react';
import { Check, Hand, RotateCcw, X } from 'lucide-react';
import { MissionError, factsApi, newIdempotencyKey } from '../missions';
import { factConflictText, type Fact } from '../truthLedger';
import { FACT_OUTCOME_TEXT, FACT_STATUS, factActionError, proposedFactLead, proposedFactSub, type FactOutcome } from '../proposedFacts';
import { ModernAvatar } from './ModernAvatar';
import { buttonClass } from './Button';

// A2 buttons (E1): Confirm is the row's primary, Not true the quiet edged one.
const busyCls = 'shrink-0 aria-disabled:opacity-60 aria-disabled:cursor-default';
const btnConfirm = `${buttonClass({ variant: 'primary' })} ${busyCls}`;
const btnQuiet = `${buttonClass({ variant: 'quiet', edge: true })} ${busyCls}`;

type Settled = { fact: Fact; outcome: FactOutcome };

/**
 * proposed-fact-inbox-row: a bot proposed a team or space fact, and nothing else tells the person (Mira's
 * ux-pass-bot-remembers fix #2). One Needs-you row per fact in the Inbox's top slot, built like
 * BudgetNeedsYou: Confirm and Not true on the row; after either the row settles to one plain line and
 * stays for this visit, so focus and the result stay put; it goes on the next visit. A failure keeps the
 * row with why and Try again. The app reads the facts (`useProposedFacts`) so the tab title counts them too.
 */
export const ProposedFactsNeedYou: React.FC<{
  facts: Fact[];
  names: Readonly<Record<string, string>>;
  /** After Confirm or Not true (and after a 409): read the list again. */
  onChanged?: () => void;
  /** How many rows wait on the person (not yet confirmed or rejected), for the page's Needs you count. */
  onWaiting?: (n: number) => void;
  api?: Pick<typeof factsApi, 'accept' | 'reject'>;
}> = ({ facts, names, onChanged, onWaiting, api = factsApi }) => {
  const [settled, setSettled] = useState<Record<string, Settled>>({});
  const [busy, setBusy] = useState<Record<string, FactOutcome>>({});
  const [failed, setFailed] = useState<Record<string, { fact: Fact; action: FactOutcome; text: string }>>({});
  const keys = useRef<Record<string, string>>({});

  const open = facts.filter((f) => !settled[f.id]);
  // A settled row, and one whose Confirm failed with a conflict (gone from the list on the re-read), stay for this visit.
  const kept = new Map<string, Fact>(open.map((f) => [f.id, f]));
  for (const s of Object.values(settled)) kept.set(s.fact.id, s.fact);
  for (const x of Object.values(failed)) if (!kept.has(x.fact.id)) kept.set(x.fact.id, x.fact);
  const rows = [...kept.values()].sort((a, b) => a.created_at.localeCompare(b.created_at));
  const waitingN = rows.filter((f) => !settled[f.id]).length;
  const waiting = waitingN > 0;
  // M1 (Mira): the Needs you count includes this strip's rows. A cleanup reports 0 when it unmounts.
  useEffect(() => {
    onWaiting?.(waitingN);
    return () => onWaiting?.(0);
  }, [waitingN, onWaiting]);
  if (rows.length === 0) return null;

  const decide = async (f: Fact, action: FactOutcome) => {
    const key = (keys.current[`${f.id}:${action}`] ??= newIdempotencyKey());
    setBusy((p) => ({ ...p, [f.id]: action }));
    setFailed(({ [f.id]: _, ...rest }) => rest);
    try {
      await (action === 'accepted' ? api.accept : api.reject)(f.id, key);
      setSettled((p) => ({ ...p, [f.id]: { fact: f, outcome: action } }));
      onChanged?.();
    } catch (e) {
      const conflict = e instanceof MissionError && e.status === 409;
      const why = conflict ? factConflictText(e as MissionError) : e instanceof Error && e.message ? e.message : 'the server didn’t answer';
      setFailed((p) => ({ ...p, [f.id]: { fact: f, action, text: factActionError(action, why) } }));
      if (conflict) onChanged?.();
    } finally {
      setBusy(({ [f.id]: _, ...rest }) => rest);
    }
  };

  return (
    // All rows settled: the block drops data-needs-you, so the all-clear line can come back.
    <section aria-labelledby="needs-facts-h" data-needs-facts data-needs-you={waiting ? '' : undefined}>
      {/* E1: a row of the Needs you list, so the heading is for screen readers only. */}
      <h3 id="needs-facts-h" className="sr-only">
        Needs you: facts to confirm
      </h3>
      <ul role="list" className="space-y-2">
        {rows.map((f) => {
          const id = `needs-fact-${f.id}`;
          const done = settled[f.id];
          const who = f.author_kwant_id ? names[f.author_kwant_id] ?? 'A bot' : 'A bot';
          const doing = busy[f.id];
          const fail = failed[f.id];
          return (
            <li
              key={f.id}
              data-needs-fact={f.id}
              data-state={done ? done.outcome : fail ? 'failed' : doing ? 'saving' : 'open'}
              className={`kw-card ${done ? 'opacity-80' : ''}`}
            >
              {/* new-look-needs-you-2 (S1): author face, name line, status line, the fact, then the buttons in the text column. */}
              <div className="flex items-start gap-3 p-4">
                <span className="mt-0.5 shrink-0" aria-hidden="true">
                  <ModernAvatar role={who} name={who} size={32} kwantId={f.author_kwant_id ?? undefined} />
                </span>
                <div className="min-w-0 flex-1">
                  <p className="text-meta font-semibold text-zinc-300 truncate" data-row-name>
                    {who}
                  </p>
                  {done ? (
                    <p className="mt-0.5 flex items-center gap-1 text-meta font-semibold text-zinc-300" data-needs-fact-done role="status">
                      {done.outcome === 'accepted' ? (
                        <Check size={12} strokeWidth={2.25} className="shrink-0 text-ok" aria-hidden="true" />
                      ) : (
                        <X size={12} strokeWidth={2.25} className="shrink-0 text-zinc-500" aria-hidden="true" />
                      )}
                      {FACT_OUTCOME_TEXT[done.outcome]}
                    </p>
                  ) : (
                    <p className="mt-0.5 flex items-center gap-1 text-meta font-semibold text-warn" data-row-status>
                      <Hand size={12} strokeWidth={2.25} aria-hidden="true" />
                      {FACT_STATUS}
                    </p>
                  )}
                  <p id={id} className={`mt-1.5 text-ui [overflow-wrap:anywhere] ${done ? 'text-zinc-400' : 'text-zinc-100'}`} data-needs-fact-line data-row-sentence>
                    <span className="sr-only">{proposedFactLead(f, names)}: </span>
                    {f.statement}
                  </p>
                  {!done && (
                    <p className="mt-0.5 text-meta text-zinc-400" data-needs-fact-sub>
                      {proposedFactSub(f.scope)}
                    </p>
                  )}
                  {fail && !done && (
                    <p role="alert" className="mt-1 text-meta text-bad [overflow-wrap:anywhere]" data-needs-fact-error>
                      {fail.text}
                    </p>
                  )}
                </div>
              </div>
              {!done && (
                <div className="flex flex-wrap items-center justify-start gap-2 px-4 pb-4 sm:pl-[60px]" data-needs-fact-actions>
                  <button type="button" aria-disabled={doing ? true : undefined} onClick={() => { if (doing) return; void decide(f, 'accepted'); }} className={btnConfirm} aria-describedby={id} data-fact-confirm>
                    {fail?.action === 'accepted' && !doing ? <RotateCcw size={13} aria-hidden="true" /> : <Check size={13} aria-hidden="true" />}
                    {doing === 'accepted' ? 'Confirming…' : fail?.action === 'accepted' ? 'Try again' : 'Confirm'}
                  </button>
                  <button type="button" aria-disabled={doing ? true : undefined} onClick={() => { if (doing) return; void decide(f, 'rejected'); }} className={btnQuiet} aria-describedby={id} data-fact-reject>
                    {fail?.action === 'rejected' && !doing && <RotateCcw size={13} aria-hidden="true" />}
                    {doing === 'rejected' ? 'Saving…' : fail?.action === 'rejected' ? 'Try again' : 'Not true'}
                  </button>
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
};
