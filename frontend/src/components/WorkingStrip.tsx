import React, { useEffect, useRef, useState } from 'react';
import { ArrowUp, Route, Square } from 'lucide-react';
import type { LiveActivity } from '../activity';
import { formatElapsed, liveTurnStart, stripSentence, waitingOn } from '../workingStrip';
import { usePhoneLayout } from '../usePhoneLayout';
import { ModernAvatar } from './ModernAvatar';
import { WatchButton } from './WatchLive';
import { StripPlan, stripPlanParts, validStripPlan } from './work/planLine';

interface WorkingStripProps {
  active: boolean;
  name: string;
  /** Picks the avatar's creature. */
  title: string;
  live?: LiveActivity | null;
  /** #1815: the turn's start from the server (/api/turns), so the clock survives a refresh. */
  since?: string | null;
  queued?: boolean;
  awaitingAnswer?: boolean;
  awaitingBrowser?: boolean;
  awaitingTools?: boolean;
  writing?: boolean;
  onStop?: () => void;
  /**
   * Brings the card the bot waits on into view. With it, a waiting strip shows "Answer ↑": on a phone for a
   * question or an approval (standing in for the "Approval waiting" pill), on desktop for a question only.
   */
  onAnswer?: (on: 'question' | 'approval') => void;
  /** W1: this chat's browser is active and the panel is closed: "Watch" opens it. */
  onWatch?: () => void;
  /** Forces the phone or desktop look (tests); by default it follows the window. */
  phone?: boolean;
  /**
   * 16b: the turn double-checks another bot's work: its line replaces "is getting started" / "is working
   * on it". On a phone, where the live bubble is hidden, the strip also carries "Open the task".
   */
  audit?: { line: string; short?: string; onOpenTask?: () => void } | null;
  /**
   * Work transparency slice 1 (Iris, design.md section 2 point 2): the running plan's place, from workModel's
   * stepCounts. With it the strip shows while the bot works too, with a second line "Step 4 of 7 | Next: ..." and
   * See plan. Without it the strip is as before (36d: only while the bot waits on the person).
   */
  plan?: StripPlan | null;
  /** Opens the Work tab (the Work sheet on a phone): openWork(). See plan shows only with it. */
  onSeePlan?: () => void;
}

/**
 * Summary of the running turn (the composer holds the one Stop; onStop is unused there), kept in view
 * above the composer; the card in the stream holds the step details. On a phone it is the one live
 * line (0.6.13 spec A3), kept quiet (0.7.5): a plain ~28 px line, no card, 12 px text and a 16 px avatar,
 * with space below it so it never touches the composer. "Answer ↑" is the one thing with emphasis while
 * the bot waits on the person. Its buttons stay 28 px tall but tap like 44 px (kws-hit in modern.css).
 * On desktop (0.8.0) it is the same kind of quiet line at desktop size. Both sit inside the composer
 * section (ChatView renders them there; on a phone too since 0.8.1 F4), lined up with the box below.
 */
export const WorkingStrip: React.FC<WorkingStripProps> = ({ active, name, title, live, since, queued, awaitingAnswer, awaitingBrowser, awaitingTools, writing, onStop, onAnswer, onWatch, phone: forcePhone, audit, plan, onSeePlan }) => {
  const mountedAt = useRef(Date.now());
  const [now, setNow] = useState(() => Date.now());
  const phoneLayout = usePhoneLayout();
  const phone = forcePhone ?? phoneLayout;
  useEffect(() => {
    if (!active) return;
    mountedAt.current = Date.now();
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [active]);
  if (!active) return null;

  const state = { live, queued, awaitingAnswer, awaitingBrowser, awaitingTools, writing };
  const sentence = stripSentence(name, state, audit?.line);
  const elapsed = formatElapsed(Math.max(0, now - liveTurnStart(live, mountedAt.current, since)));
  const on = waitingOn(state);
  const waiting = !!queued || !!awaitingAnswer || on !== null;
  // Desktop shows Answer only for a question: approvals already have the "Approval waiting" pill there.
  const answer = on && onAnswer && (phone || on === 'question') ? on : null;
  // 36d (working-scene/design.md §3): the scene in the stream is the one working status, so the strip is only the
  // "needs you" line: it shows while the bot waits on the person and Answer ↑ would show. Never while it works.
  if (validStripPlan(plan)) {
    return (
      <PlanStrip
        name={name}
        title={title}
        sentence={sentence.text}
        plan={plan}
        elapsed={elapsed}
        waiting={waiting}
        waitingOn={on}
        answer={answer}
        phone={phone}
        onAnswer={onAnswer}
        onSeePlan={onSeePlan}
        onStop={onStop}
      />
    );
  }
  if (!answer) return null;
  if (phone) {
    return (
      <div className="kws-strip kws-strip-phone mx-auto mb-2 max-w-chat pl-[21px] pr-[9px]" data-working-strip="" data-waiting-on={on ?? undefined}>
        <div className="flex h-7 items-center gap-2">
          <span className={`shrink-0 inline-flex ${waiting ? '' : 'kw-avatar-working'}`}>
            <ModernAvatar role={title} name={name} size={16} />
          </span>
          <p className="min-w-0 flex-1 truncate text-meta leading-4 text-zinc-400" role="status" aria-live="polite" title={sentence.audit ? sentence.text : undefined} data-strip-audit={sentence.audit ? '' : undefined}>
            {sentence.audit ? audit?.short || sentence.text : <><span className="font-medium text-zinc-300">{name}</span>{sentence.text.slice(name.length)}</>}
          </p>
          {sentence.audit && audit?.onOpenTask && !answer && (
            <button
              type="button"
              onClick={audit.onOpenTask}
              data-open-audited-task=""
              data-compact=""
              className="kws-hit -mr-1 shrink-0 inline-flex h-7 items-center rounded-md px-1.5 text-meta font-medium text-accent-ink underline underline-offset-2 hover:text-accent-ink focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink"
            >
              Open the task
            </button>
          )}
          {/* Hidden behind Answer: what to do next matters more than for how long. Below 400 px with
              Watch or "Open the task" showing, the time goes so the line never wraps. */}
          {!answer && (
            <span
              className={`shrink-0 tabular-nums text-meta leading-4 text-zinc-500${onWatch || (sentence.audit && audit?.onOpenTask) ? ' hidden min-[400px]:inline' : ''}`}
              aria-hidden="true"
              data-working-elapsed=""
            >
              {elapsed}
            </span>
          )}
          {onWatch && !answer && <WatchButton name={name} phone onWatch={onWatch} />}
          {answer && (
            <button
              type="button"
              onClick={() => onAnswer?.(answer)}
              data-strip-answer=""
              data-compact=""
              className="kws-hit -mr-2 shrink-0 inline-flex h-7 items-center gap-1 rounded-md px-2 text-meta font-semibold text-warn hover:bg-warn/10 active:bg-warn/15 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink"
            >
              Answer
              <ArrowUp size={12} aria-hidden="true" />
            </button>
          )}
          {onStop && (
            <button
              type="button"
              onClick={onStop}
              title="Stop"
              data-compact=""
              className="kws-hit -mr-2 shrink-0 inline-flex h-7 items-center gap-1 rounded-md px-2 text-meta font-medium text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400"
            >
              <Square size={10} className="fill-current" aria-hidden="true" />
              Stop
            </button>
          )}
        </div>
      </div>
    );
  }
  // Desktop (0.8.0, Oleks 2026-11-09): the composer's status line, inside the composer section right
  // above its box, in the same max-w-chat column. No card: one quiet 28 px line like the phone's. Its
  // edges follow the box below: 21 px in (the box's 1 px border + 8 px padding + the field's 12 px
  // inset), so the avatar starts where the placeholder text does, and 9 px in on the right, so the
  // last item ends where the Stop square does. mb-2 keeps 8 px to the box.
  return (
    <div
      className="kws-strip kws-strip-line mx-auto mb-2 flex h-7 max-w-chat items-center gap-2 pl-[21px] pr-[9px]"
      data-working-strip=""
      data-waiting-on={on ?? undefined}
    >
      <span className={`shrink-0 inline-flex ${waiting ? '' : 'kw-avatar-working'}`}>
        <ModernAvatar role={title} name={name} size={20} />
      </span>
      <p className="min-w-0 flex-1 truncate text-meta leading-4 text-zinc-400" role="status" aria-live="polite" title={sentence.audit ? sentence.text : undefined} data-strip-audit={sentence.audit ? '' : undefined}>
        {sentence.audit ? sentence.text : <><span className="font-medium text-zinc-200">{name}</span>{sentence.text.slice(name.length)}</>}
      </p>
      {/* Own box, so a long step name never cuts the time off. Hidden behind Answer, as on the phone. */}
      {!answer && (
        <span className="shrink-0 tabular-nums text-meta leading-4 text-zinc-500" aria-hidden="true" data-working-elapsed="">
          {elapsed}
        </span>
      )}
      {onWatch && !answer && <WatchButton name={name} line onWatch={onWatch} />}
      {answer && (
        <button
          type="button"
          onClick={() => onAnswer?.(answer)}
          data-strip-answer=""
          className="-mr-2 shrink-0 inline-flex h-7 items-center gap-1 rounded-md px-2 text-meta font-semibold text-warn hover:bg-warn/10 active:bg-warn/15 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink"
        >
          Answer
          <ArrowUp size={12} aria-hidden="true" />
        </button>
      )}
      {onStop && (
        <button
          type="button"
          onClick={onStop}
          title="Stop"
          className="-mr-2 shrink-0 inline-flex h-7 items-center gap-1 rounded-md px-2 text-meta font-medium text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400"
        >
          <Square size={10} className="fill-current" aria-hidden="true" />
          Stop
        </button>
      )}
    </div>
  );
};

/**
 * Work transparency slice 1 (Iris, design.md section 3 "Strip", mockup 01): the strip while a plan runs. 56 px on
 * desktop and phone, working-soft (warn-soft while it waits on you), avatar 28, line 1 the sentence, line 2 "Step 4 of 7
 * | Next: ...", the clock, and See plan. Answer keeps its place in front of See plan while the bot waits on you. Plan
 * text is the bot's words: React text only, no links.
 */
const PlanStrip: React.FC<{
  name: string;
  title: string;
  sentence: string;
  plan: StripPlan;
  elapsed: string;
  waiting: boolean;
  waitingOn: 'question' | 'approval' | null;
  answer: 'question' | 'approval' | null;
  phone: boolean;
  onAnswer?: (on: 'question' | 'approval') => void;
  onSeePlan?: () => void;
  onStop?: () => void;
}> = ({ name, title, sentence, plan, elapsed, waiting, waitingOn, answer, phone, onAnswer, onSeePlan, onStop }) => {
  const [where, next] = stripPlanParts(plan);
  const amber = !!waitingOn;
  // Name once (name-once/spec.md C, Oleks Dec 19): while the bot works, the working scene in the stream is on screen
  // and already says who and what ("Getting started", "Working . 0:04"). So the strip says only where the plan is:
  // "Step 4 of 7 | Next: ..." and See plan, with no name, no creature, no sentence and no clock. Queued and waiting
  // turns have no scene, so there line 1 keeps its words ("TechLead is waiting for your answer").
  const scene = !waiting;
  // Mira's fix 4: on a phone the waiting strip keeps "TechLead is waiting for your answer" whole (it may wrap, never
  // cut), so See plan goes (the header's Work button opens the same sheet) and Stop is its icon alone.
  const seePlan = onSeePlan && !(phone && amber);
  const iconBtn = 'kws-hit shrink-0 inline-flex h-11 w-11 items-center justify-center rounded-md';
  const planLine = (
    <>
      <span className="tabular-nums">{where}</span>
      {next && (
        <>
          <span aria-hidden="true" className="mx-1.5 text-muted">|</span>
          <span className="sr-only">. </span>
          {next}
        </>
      )}
    </>
  );
  return (
    <div
      role="group"
      aria-label={`${name}'s plan`}
      className={`kws-strip kws-strip-plan mx-auto mb-2 flex w-full max-w-chat items-center gap-2.5 rounded-[var(--kw-r-sm)] pl-3 ${scene ? 'min-h-11 py-0.5' : 'min-h-14 py-1.5'} ${phone ? 'pr-1' : 'pr-2'} ring-1 ring-inset ${
        amber ? 'bg-warn-soft ring-warn/35' : 'bg-working-soft ring-working/30'
      }`}
      data-working-strip=""
      data-strip-plan=""
      data-strip-scene={scene ? '' : undefined}
      data-waiting-on={waitingOn ?? undefined}
    >
      {scene ? (
        <p className="min-w-0 flex-1 truncate text-ui text-ink" role="status" aria-live="polite" data-strip-plan-line="">
          {planLine}
        </p>
      ) : (
        <>
          <span className="shrink-0 inline-flex">
            <ModernAvatar role={title} name={name} size={28} />
          </span>
          <div className="min-w-0 flex-1" role="status" aria-live="polite">
            <p className={`text-ui font-semibold leading-5 text-ink ${phone && amber ? 'break-words' : 'truncate'}`} data-strip-sentence="">
              {sentence}
            </p>
            <p className="truncate text-meta text-ink2" data-strip-plan-line="">
              {planLine}
            </p>
          </div>
        </>
      )}
      {!answer && !scene && (
        <span className={`shrink-0 tabular-nums text-meta text-muted${phone ? ' hidden min-[400px]:inline' : ''}`} aria-hidden="true" data-working-elapsed="">
          {elapsed}
        </span>
      )}
      {answer && (
        <button
          type="button"
          onClick={() => onAnswer?.(answer)}
          data-strip-answer=""
          className="kws-hit shrink-0 inline-flex h-7 items-center gap-1 rounded-md px-2 text-meta font-semibold text-warn hover:bg-warn/10 active:bg-warn/15 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink"
        >
          Answer
          <ArrowUp size={12} aria-hidden="true" />
        </button>
      )}
      {seePlan &&
        (phone ? (
          // Icon alone on a phone, 44 x 44, labelled: its words would squeeze "Step 4 of 7" out at 390 px.
          <button
            type="button"
            onClick={onSeePlan}
            data-see-plan=""
            aria-label={`See plan from ${name}`}
            title="See plan"
            className={`${iconBtn} text-ink hover:bg-ink/[0.06] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--kw-focus)]`}
          >
            <Route size={16} aria-hidden="true" />
          </button>
        ) : (
          <button type="button" onClick={onSeePlan} data-see-plan="" className="kw-button kw-button-quiet kw-button-edge kw-button-sm shrink-0 gap-1.5 text-meta font-semibold text-ink">
            <Route size={14} aria-hidden="true" />
            <span>See plan</span>
          </button>
        ))}
      {onStop &&
        (phone ? (
          <button
            type="button"
            onClick={onStop}
            data-strip-stop=""
            aria-label={`Stop ${name}`}
            title="Stop"
            className={`${iconBtn} text-ink2 hover:bg-ink/[0.06] hover:text-ink transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--kw-focus)]`}
          >
            <Square size={12} className="fill-current" aria-hidden="true" />
          </button>
        ) : (
          <button
            type="button"
            onClick={onStop}
            data-strip-stop=""
            aria-label={`Stop ${name}`}
            title="Stop"
            className="kws-hit shrink-0 inline-flex h-7 items-center gap-1 rounded-md px-2 text-meta font-medium text-ink2 hover:bg-ink/[0.06] hover:text-ink transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--kw-focus)]"
          >
            <Square size={10} className="fill-current" aria-hidden="true" />
            Stop
          </button>
        ))}
    </div>
  );
};
