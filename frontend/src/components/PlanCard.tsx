import React, { useState } from 'react';
import {
  AlertTriangle,
  Bot,
  CalendarClock,
  Check,
  CheckCircle2,
  Circle,
  Hand,
  Hash,
  Info,
  LayoutGrid,
  ListTree,
  Loader2,
  MinusCircle,
  Pencil,
  QrCode,
  ShieldQuestion,
  SlidersHorizontal,
  Sparkles,
  UserRound,
  Users,
  Undo2,
  Wrench,
} from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { sentence } from '../botActions';
import {
  BotPlanMeta,
  BotPlanStep,
  KIND_WORDS,
  NEED_DONE,
  NEED_WHERE,
  PlanBusy,
  PlanStepResult,
  PlanTone,
  ROW_ALT,
  RowState,
  botPlanView,
  notAllSaved,
  nothingMade,
  planHeader,
  planRows,
  planStatus,
  rowState,
  shownStatus,
  undoableSteps,
  yoursOpen,
  yoursStatus,
  yoursSteps,
} from '../botPlans';

export type PlanAct = 'apply' | 'undo' | 'decline';

/** A plan button's outcome: an error line, the Undo all 409 line, or the reply's per-step results. */
export type PlanActOutcome = { error?: string; conflict?: string; results?: PlanStepResult[] } | void;

export interface PlanCardProps {
  meta: BotPlanMeta;
  messageId: string;
  kwantName: string;
  kwantId?: string;
  /** Newer card from a step's `bot_action_updated` (`action.plan`) or a route's reply. */
  live?: BotPlanMeta | null;
  onAct: (planId: string, act: PlanAct) => Promise<PlanActOutcome>;
  /** [I added it]: resolves to an error line on failure. */
  onStepDone: (planId: string, step: number) => Promise<string | void>;
  /** [Change]: puts the plan in the composer as a draft. Left out when not given. */
  onChange?: (text: string) => void;
  /** [Show me] on a yours step (Pixel's kg5 spotlight). Left out when not given. */
  onShowMe?: (step: BotPlanStep) => void;
  flash?: boolean;
}

const btn =
  'inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[32px] px-3 rounded-xl text-ui sm:text-meta font-semibold transition-colors active:translate-y-px motion-reduce:active:translate-y-0 disabled:opacity-55 disabled:cursor-default focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300';
const go = `${btn} bg-sky-600 border border-sky-500 text-white hover:bg-sky-700`;
const plain = `${btn} border border-zinc-700 text-zinc-200 hover:bg-zinc-800`;
const quiet = `${btn} text-sky-300 hover:text-sky-200`;
const spin = 'animate-spin motion-reduce:animate-none';
const errChip = 'kw-chip kw-chip-bad max-w-full whitespace-normal items-start gap-1.5 text-meta leading-snug';

const KIND_ICON: Record<string, React.ElementType> = {
  routine: CalendarClock,
  bot: Bot,
  team: Users,
  channel: Hash,
  space: LayoutGrid,
  settings: SlidersHorizontal,
  pocket: QrCode,
  profile: UserRound,
};

const TONE_TEXT: Record<PlanTone, string> = { info: 'text-zinc-400', work: 'text-sky-200', ok: 'text-ok', off: 'text-zinc-400' };

const StatusLine: React.FC<{ label: string; tone: PlanTone }> = ({ label, tone }) => (
  <p role="status" aria-live="polite" className="text-meta leading-4">
    <span className={`inline-flex items-start gap-1.5 ${TONE_TEXT[tone]}`}>
      {tone === 'ok' ? (
        <CheckCircle2 size={13} className="mt-px shrink-0" aria-hidden="true" />
      ) : tone === 'work' ? (
        <Loader2 size={13} className={`mt-px shrink-0 ${spin}`} aria-hidden="true" />
      ) : tone === 'off' ? (
        <MinusCircle size={13} className="mt-px shrink-0" aria-hidden="true" />
      ) : (
        <Info size={13} className="mt-px shrink-0" aria-hidden="true" />
      )}
      <span>{label}</span>
    </span>
  </p>
);

const ErrorLine: React.FC<{ text: string }> = ({ text }) => (
  <p role="alert" className="flex">
    <span className={errChip}>
      <AlertTriangle size={12} className="mt-0.5 shrink-0" aria-hidden="true" />
      <span>{text}</span>
    </span>
  </p>
);

function RowIcon({ state, kind }: { state: RowState; kind: string }) {
  const alt = <span className="sr-only">{ROW_ALT[state]}: </span>;
  const box = 'mt-0.5 shrink-0';
  switch (state) {
    case 'done':
      return (<>{alt}<CheckCircle2 size={14} className={`${box} text-ok`} aria-hidden="true" /></>);
    case 'current':
      return (<>{alt}<Loader2 size={14} className={`${box} text-sky-200 ${spin}`} aria-hidden="true" /></>);
    case 'waiting':
      return (<>{alt}<Circle size={14} className={`${box} text-zinc-500`} aria-hidden="true" /></>);
    case 'undone':
    case 'not_done':
      return (<>{alt}<MinusCircle size={14} className={`${box} text-zinc-500`} aria-hidden="true" /></>);
    case 'failed':
      return (<>{alt}<AlertTriangle size={14} className={`${box} text-bad`} aria-hidden="true" /></>);
    case 'own':
      return (<>{alt}<ShieldQuestion size={14} className={`${box} text-warn`} aria-hidden="true" /></>);
    case 'own_done':
      return (<>{alt}<ShieldQuestion size={14} className={`${box} text-zinc-500`} aria-hidden="true" /></>);
    case 'stays':
      return (<>{alt}<CheckCircle2 size={14} className={`${box} text-zinc-400`} aria-hidden="true" /></>);
    default: {
      const Icon = KIND_ICON[kind] ?? Wrench;
      return (<>{alt}<Icon size={14} className={`${box} text-sky-300`} aria-hidden="true" /></>);
    }
  }
}

/**
 * kg6a: a bot's plan on the real BotActionCard frame (avatar, bubble, 11 px header, 14 px summary,
 * facts box, 11 px status line, buttons), one row per change, then one "This one's yours" card per
 * step the person does themselves. Never holo: these are actions and requests, not earned results.
 */
export const PlanCard: React.FC<PlanCardProps> = ({ meta, messageId, kwantName, kwantId, live, onAct, onStepDone, onChange, onShowMe, flash }) => {
  const view = botPlanView(meta, live);
  const [busy, setBusy] = useState<PlanBusy>(null);
  const [error, setError] = useState<string | null>(null);
  const [conflict, setConflict] = useState<string | null>(null);
  const [results, setResults] = useState<PlanStepResult[]>([]);
  const [resultsOf, setResultsOf] = useState<PlanBusy>(null);

  const act = async (a: 'apply' | 'undo' | 'decline') => {
    if (busy) return;
    setBusy(a);
    setError(null);
    if (a !== 'undo') setConflict(null);
    const out = await onAct(view.plan_id, a);
    setBusy(null);
    if (out?.results) {
      setResults(out.results);
      setResultsOf(a);
    }
    if (out?.error) setError(out.error);
    if (a === 'undo') setConflict(out?.conflict ?? null);
  };

  const status = shownStatus(view, busy);
  const running = status === 'applying' || status === 'undoing';
  const resolved = status === 'undone' || status === 'declined';
  const headingId = `bot-plan-${messageId}`;
  const header = planHeader(view, kwantName, busy);
  const line = planStatus(view, busy, results);
  const rows = planRows(view);
  const undoN = undoableSteps(view).length;
  // Undo all that left steps as they were: name each with what the server said.
  const partly = status === 'applied' ? results.filter((r) => r.reason && r.status === 'applied') : [];
  const notBack = resultsOf === 'undo' ? partly.filter((r) => !/^it stays/i.test(r.reason!)) : [];
  // Apply that did only part of a step: say what wasn't saved.
  const notSaved = resultsOf === 'apply' ? partly.filter((r) => notAllSaved(r.reason)) : [];
  const Icon = running ? Loader2 : status === 'applied' ? Wrench : status === 'undone' ? Undo2 : ListTree;
  // Teal only when something was set up; a plan where every step failed keeps the plain zinc border.
  const border = running ? 'border-sky-800' : status === 'applied' && !nothingMade(view) ? 'border-ok/25' : 'border-zinc-800';

  return (
    <>
      <section data-message-id={messageId} data-plan-status={status} aria-labelledby={headingId} className={`flex items-start gap-3.5 w-full max-w-5xl rounded-xl ${flash ? 'kw-flash' : ''}`}>
        <ModernAvatar role={kwantName} name={kwantName} size={34} kwantId={kwantId} modelBadge={false} />
        <div className={`flex-1 min-w-0 max-w-2xl rounded-2xl rounded-tl-sm border bg-zinc-900/60 shadow-sm ${border}`}>
          <div className="px-4 pt-3 pb-2 space-y-1.5">
            <span className="flex items-center gap-1.5 text-meta font-medium text-zinc-400">
              <Icon size={12} className={`shrink-0 text-sky-300 ${running ? spin : ''}`} aria-hidden="true" />
              <span id={headingId}>{header}</span>
            </span>
            <p className={`text-ui break-words leading-relaxed ${resolved ? 'text-zinc-400 line-through decoration-zinc-600' : 'text-zinc-100'}`}>
              {sentence(view.summary) || 'A few changes in the app.'}
            </p>
          </div>

          {rows.length > 0 && (
            <ul aria-label="The changes" className="mx-4 mb-2 rounded-xl border border-zinc-800 bg-zinc-950/70 px-3 divide-y divide-zinc-800/70">
              {rows.map((s) => {
                const st = rowState(view, s, { busy: busy === 'decline' ? null : busy });
                const struck = st === 'undone' || st === 'not_done' || (status === 'declined' && !s.own_card);
                return (
                  <li key={s.id} data-plan-row={st} className="flex items-start gap-2 py-2 text-meta leading-[18px]">
                    <RowIcon state={st} kind={s.target_kind} />
                    <span className="w-[52px] shrink-0 text-zinc-400">{KIND_WORDS[s.target_kind] ?? 'Change'}</span>
                    <span className="min-w-0 flex-1 space-y-1">
                      <span className={`block break-words ${struck ? 'text-zinc-500 line-through decoration-zinc-600' : 'text-zinc-200'}`}>
                        {sentence(s.summary) || 'A change'}
                        {s.own_card && (
                          <span className={st === 'own' ? 'text-warn' : 'text-zinc-400'}>
                            {st === 'own' ? ' · asks you on its own card' : ' · decided on its own card'}
                          </span>
                        )}
                      </span>
                      {st === 'failed' && s.reason && (
                        <span className={`${errChip} inline-flex`}>
                          <span>Not done: {s.reason}</span>
                        </span>
                      )}
                    </span>
                  </li>
                );
              })}
            </ul>
          )}

          <div className="px-4 pb-3 pt-0.5 space-y-2">
            <StatusLine {...line} />

            {status === 'proposed' && view.can_apply && (
              <div className="flex flex-wrap items-center gap-2">
                <button type="button" onClick={() => act('apply')} disabled={busy !== null} className={go}>
                  <Check size={13} aria-hidden="true" /> Set it all up
                </button>
                {onChange && (
                  <button type="button" onClick={() => onChange(`Change the plan: ${sentence(view.summary)}`)} disabled={busy !== null} className={plain}>
                    <Pencil size={12} aria-hidden="true" /> Change
                  </button>
                )}
                <button type="button" onClick={() => act('decline')} disabled={busy !== null} className={quiet}>
                  {busy === 'decline' ? 'Declining…' : 'Not now'}
                </button>
              </div>
            )}
            {running && (
              <div className="flex flex-wrap items-center gap-2">
                <button type="button" disabled className={go}>
                  <Loader2 size={13} className={spin} aria-hidden="true" />
                  {status === 'undoing' ? 'Undoing…' : 'Setting up…'}
                </button>
              </div>
            )}
            {status === 'applied' && view.can_undo && undoN > 0 && (
              <div className="flex flex-wrap items-center gap-2">
                <button type="button" onClick={() => act('undo')} disabled={busy !== null} className={plain}>
                  <Undo2 size={13} aria-hidden="true" /> {undoN === 1 ? 'Undo' : `Undo all ${undoN}`}
                </button>
              </div>
            )}
            {conflict && status === 'applied' && <ErrorLine text={conflict} />}
            {notBack.map((r) => (
              <ErrorLine key={r.id} text={`Couldn’t put back ${r.summary}: ${r.reason!.replace(/[.!]+$/, '')}.`} />
            ))}
            {notSaved.map((r) => (
              <ErrorLine key={r.id} text={notAllSaved(r.reason)!} />
            ))}
            {error && <ErrorLine text={error} />}
          </div>
        </div>
      </section>
      {yoursSteps(view).map((s) => (
        <YoursCard key={s.id} plan={view} step={s} messageId={messageId} kwantName={kwantName} kwantId={kwantId} onStepDone={onStepDone} onShowMe={onShowMe} />
      ))}
    </>
  );
};

interface YoursCardProps {
  plan: BotPlanMeta;
  step: BotPlanStep;
  messageId: string;
  kwantName: string;
  kwantId?: string;
  onStepDone: PlanCardProps['onStepDone'];
  onShowMe?: PlanCardProps['onShowMe'];
}

/** "This one's yours": a key, sign-in, payment or email the bot never does. Rendered from the meta, so a key the server spots flips it. */
const YoursCard: React.FC<YoursCardProps> = ({ plan, step, messageId, kwantName, kwantId, onStepDone, onShowMe }) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const done = step.status === 'done';
  const open = yoursOpen(plan, step);
  const headingId = `bot-plan-${messageId}-yours-${step.step}`;
  const line = yoursStatus(plan, step, kwantName);
  const where = step.need ? NEED_WHERE[step.need] : null;

  const markDone = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    const err = await onStepDone(plan.plan_id, step.step);
    setBusy(false);
    if (err) setError(err);
  };

  return (
    <section data-message-id={messageId} data-yours-step={step.step} data-yours-status={step.status} aria-labelledby={headingId} className="flex items-start gap-3.5 w-full max-w-5xl rounded-xl">
      <ModernAvatar role={kwantName} name={kwantName} size={34} kwantId={kwantId} modelBadge={false} />
      <div className={`flex-1 min-w-0 max-w-2xl rounded-2xl rounded-tl-sm border bg-zinc-900/60 shadow-sm ${done ? 'border-ok/25' : 'border-zinc-800'}`}>
        <div className="px-4 pt-3 pb-2 space-y-1.5">
          <span className="flex items-center gap-1.5 text-meta font-medium text-zinc-400">
            <Hand size={12} className="shrink-0 text-sky-300" aria-hidden="true" />
            <span id={headingId} className="flex-1">{done ? 'This one was yours' : 'This one’s yours'}</span>
            {open && <span className="kw-chip kw-chip-warn">Needs you</span>}
          </span>
          <p className="text-ui break-words leading-relaxed text-zinc-100">{sentence(step.what ?? step.summary) || 'A step for you.'}</p>
          {step.why && !done && (
            <p className="text-ui text-zinc-300 break-words leading-relaxed">
              <span className="text-zinc-500">Why: </span>
              {step.why}
            </p>
          )}
        </div>

        {where && !done && (
          <dl className="mx-4 mb-2 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 rounded-xl border border-zinc-800 bg-zinc-950/70 px-3 py-2 text-meta">
            <dt className="text-zinc-500">Where</dt>
            <dd className="min-w-0 break-words font-semibold text-zinc-200">{where}</dd>
          </dl>
        )}

        <div className="px-4 pb-3 pt-0.5 space-y-2">
          <StatusLine {...line} />
          {open && (
            <div className="flex flex-wrap items-center gap-2">
              {onShowMe && (
                <button type="button" onClick={() => onShowMe(step)} disabled={busy} className={go}>
                  <Sparkles size={13} aria-hidden="true" /> Show me
                </button>
              )}
              <button type="button" onClick={markDone} disabled={busy} className={plain}>
                {busy ? <Loader2 size={13} className={spin} aria-hidden="true" /> : <Check size={13} aria-hidden="true" />}
                {step.need ? NEED_DONE[step.need] : 'I did it'}
              </button>
            </div>
          )}
          {error && <ErrorLine text={error} />}
        </div>
      </div>
    </section>
  );
};
