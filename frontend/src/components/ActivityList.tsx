import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Brain, Check, ChevronRight, CircleDashed, CircleSlash, Hand, Info, ListTree, Loader2, RotateCcw, ShieldQuestion, TimerOff, X } from 'lucide-react';
import {
  ANSWER_LABEL,
  ActivityStep,
  CardAnswer,
  ShownStatus,
  LiveActivity,
  SavedActivity,
  activitySummaryParts,
  shownStepCount,
  foldAnswers,
  formatDuration,
  isFileStep,
  isOpenStep,
  pathBreakParts,
  plainTitle,
  retriedNote,
  retriedSteps,
  shownStatus,
  statusLabel,
  thinkingText,
} from '../activity';
import { plainShellTitle, readableStepTitle, shellCommandText } from '../toolLabel';
import { RecordedToolCall, formatArgs } from '../mcp';
import { matchStepCalls } from '../stepCalls';
import { useMoreDetail } from '../moreDetail';
import { ToolCallsList } from './ToolCallsList';
import { SaidAs, ToolTime } from './SaidAs';
import { useLiveStepsToggle, type LiveStepsKeep } from '../liveStepsKeep';

/** "Running `cargo test`" with the quoted part in mono. */
const Title: React.FC<{ text: string }> = ({ text }) => (
  <>
    {text.split(/(`[^`]*`)/g).map((part, i) =>
      part.startsWith('`') && part.endsWith('`') && part.length > 1 ? (
        <code key={i} className="font-mono text-meta px-1 py-px rounded bg-zinc-800/80 text-zinc-100 [overflow-wrap:anywhere] [box-decoration-break:clone] [-webkit-box-decoration-break:clone]">
          {part.slice(1, -1)}
        </code>
      ) : (
        <React.Fragment key={i}>{part}</React.Fragment>
      ),
    )}
  </>
);

const StatusIcon: React.FC<{ step: ActivityStep; retried?: boolean }> = ({ step, retried = false }) => {
  const label = statusLabel(step, retried);
  const icon = (() => {
    switch (shownStatus(step, retried)) {
      case 'running':
        return step.kind === 'thinking' ? (
          <Brain size={13} className="text-info animate-pulse motion-reduce:animate-none" />
        ) : (
          <Loader2 size={13} className="text-sky-300 animate-spin motion-reduce:animate-none" />
        );
      case 'waiting':
        return step.kind === 'approval' ? <ShieldQuestion size={13} className="text-warn" /> : <Hand size={13} className="text-warn" />;
      case 'ok':
      case 'done':
        return step.kind === 'thinking' ? <Brain size={13} className="text-sky-300/80" /> : <Check size={13} className="text-ok" />;
      case 'failed':
        return <X size={13} className="text-bad" />;
      // 36a: the bot went on past it, so it is grey, not rose.
      case 'retried':
        return <RotateCcw size={13} className="text-zinc-400" />;
      case 'declined':
        return <CircleSlash size={13} className="text-zinc-400" />;
      case 'stopped':
        return <CircleSlash size={13} className="text-zinc-400" />;
      case 'unanswered':
        return <TimerOff size={13} className="text-warn" />;
      case 'rehearsed':
        return <CircleDashed size={13} className="text-zinc-400" />;
    }
  })();
  return (
    <span className="mt-px flex-shrink-0 inline-flex" role="img" aria-label={label} title={label}>
      {icon}
    </span>
  );
};

/** Re-renders every second while `on`, for the time a running step has taken so far. */
function useNow(on: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [on]);
  return now;
}

/** A step's time in ms, drawn with formatDuration's words (ToolTime) and said in full; null when it has none. */
const stepTime = (s: ActivityStep, now: number): number | null => {
  if (typeof s.duration_ms === 'number') return s.kind === 'note' || formatDuration(s.duration_ms) === null ? null : s.duration_ms;
  if (!isOpenStep(s)) return null;
  const started = Date.parse(s.started_at);
  return Number.isFinite(started) && now - started >= 1000 ? now - started : null;
};

/** Live thinking text: follows the end while the person hasn't scrolled up. */
const ThinkingBox: React.FC<{ text: string; live: boolean; id: string }> = ({ text, live, id }) => {
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && live && stick.current) el.scrollTop = el.scrollHeight;
  }, [text, live]);
  return (
    <div
      id={id}
      ref={ref}
      tabIndex={0}
      onScroll={(e) => {
        const el = e.currentTarget;
        stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
      className="mt-1 max-h-56 overflow-y-auto rounded-lg bg-zinc-950/80 border border-zinc-800 px-3 py-2 text-meta text-zinc-300 whitespace-pre-wrap break-words leading-relaxed focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
      aria-label="Thinking"
    >
      {text || <span className="text-zinc-400 italic">Nothing shared yet…</span>}
    </div>
  );
};

const STEP_MARK: Partial<Record<ShownStatus, string>> = {
  failed: 'text-bad border-bad/30',
  // 36a (Mira, simplify-review "States for engineers"): zinc-300 words, hairline-strong border, no fill, never holo.
  retried: 'text-zinc-300 border-hairline-strong',
  unanswered: 'text-warn border-warn/30',
  // 28a: a call the person said no to says so in words too, neutral (their choice, not a failure).
  declined: 'text-zinc-300 border-zinc-500/40',
};

/**
 * The row's chip, and words only a screen reader hears. 28s: a command row whose card folded into it carries the
 * card's answer: "You said no" (grey) or "Not approved in time" (amber) as its chip. "You said OK" has no chip
 * (Mira: too loud on a reply of many approved calls); it is read after the title instead. A command that then
 * failed keeps "Failed" and reads its answer after it. A human step the person said no to has no chip (its title
 * says "You said no: …"), nor does a card that said no on its own row (its title says so too).
 */
function stepMark(step: ActivityStep, answer: CardAnswer | undefined, retried = false): { chip: { text: string; cls: string; kind: string } | null; also?: string } {
  const shown = shownStatus(step, retried);
  const failedLike = shown === 'failed' || shown === 'retried';
  if (answer === 'ok' && !failedLike) return { chip: null, also: ANSWER_LABEL.ok };
  if (answer && !failedLike) return { chip: { text: ANSWER_LABEL[answer], cls: STEP_MARK[answer]!, kind: answer } };
  const also = answer ? ANSWER_LABEL[answer] : undefined;
  if (step.status === 'declined' && (step.kind === 'approval' || step.kind === 'human_step')) return { chip: null, also };
  const cls = STEP_MARK[shown];
  return { chip: cls ? { text: statusLabel(step, retried), cls, kind: shown } : null, also };
}

/** 36a: a shell step's title in words; the host it ran on is set in bold. */
const PlainTitle: React.FC<{ text: string; host: string | null }> = ({ text, host }) => {
  const at = host ? text.indexOf(host) : -1;
  if (!host || at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <strong className="font-semibold text-zinc-100 [overflow-wrap:anywhere]">{host}</strong>
      {text.slice(at + host.length)}
    </>
  );
};

/**
 * 36a: the raw command behind a shell step's plain title. A real button (Tab, Enter, Space) that says what it does,
 * 44 px tall on a touch phone; the command opens under it as text, never as HTML.
 */
const ShowCommand: React.FC<{ cmd: string; id: string }> = ({ cmd, id }) => {
  const [open, setOpen] = useState(false);
  return (
    <div className="ml-5" data-show-command="">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        className="inline-flex items-center gap-1 rounded px-1 -ml-1 text-meta leading-4 text-zinc-400 hover:text-zinc-200 underline decoration-zinc-600 underline-offset-2 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 focus-visible:outline-offset-2 [@media(max-width:767px)_and_(pointer:coarse)]:min-h-[44px] [@media(max-width:767px)_and_(pointer:coarse)]:text-meta"
      >
        {open ? 'Hide command' : 'Show command'}
      </button>
      {open && (
        <pre
          id={id}
          tabIndex={0}
          aria-label="Command"
          className="mt-1 whitespace-pre-wrap [overflow-wrap:anywhere] rounded-md border border-zinc-800 bg-zinc-950/80 px-2 py-1.5 max-h-40 overflow-y-auto font-mono text-meta text-zinc-300 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
        >
          {cmd}
        </pre>
      )}
    </div>
  );
};

const StepRow: React.FC<{
  step: ActivityStep;
  live?: LiveActivity;
  now: number;
  listId: string;
  opened?: boolean;
  answer?: CardAnswer;
  reason?: string;
  /** 36a: a failed step the bot went on past: "Retried", grey. */
  retried?: boolean;
  /** 36a: who tried again, for a retried step's title ("…so Quant tried again"). */
  who?: string;
  /** run-details-once (#1810): the recorded call behind this step; the row opens to its Input and Result. */
  call?: RecordedToolCall;
}> = ({ step, live, now, listId, opened = false, answer, reason, retried = false, who, call }) => {
  const time = stepTime(step, now);
  const running = step.kind === 'thinking' && step.status === 'running';
  const text = step.kind === 'thinking' ? thinkingText(step, live) : '';
  // The running thought is open; finished ones fold until asked.
  const [open, setOpen] = useState(running);
  useEffect(() => {
    if (running) setOpen(true);
  }, [running]);

  if (step.kind === 'note')
    return (
      <li className="flex items-start gap-2 px-3 py-1.5 text-meta text-zinc-400">
        <Info size={13} className="mt-px flex-shrink-0 text-zinc-400" aria-hidden="true" />
        <span className="min-w-0 break-words">{step.title}</span>
      </li>
    );

  const waiting = step.status === 'waiting';
  // 36a: a shell step reads in words; its command sits behind "Show command", so a detail that is only the
  // command isn't drawn twice (a failed step's detail is its error and stays in the row's box).
  const shell = step.kind === 'tool' ? plainShellTitle(step, retried, who) : null;
  const cmd = shell ? shellCommandText(step) : null;
  const ownDetail = cmd && step.detail === cmd ? undefined : step.detail;
  // 29x: the reason the person gave with their no, from the card folded into this row, is a second line under
  // "You said no; nothing ran" in the same box. The saved detail stays as it is (readDenials matches it exactly).
  const detail = reason ? (ownDetail ? `${ownDetail}\n${reason}` : reason) : ownDetail;
  // #1810: the call's Input and Result, once each; a result that only repeats the step's own detail (a failed call's
  // error) isn't drawn twice. Its status word and time are the step's, never the call's.
  const same = (a?: string) => !!a && !!detail && a.trim() === detail.trim();
  const input = call ? formatArgs(call.arguments) : '';
  // Mira's #1863 check: a detail that is the call's result (a retried call's error) or its input moves into that
  // labelled part, so every call opens to Input, then Result, and the text is still drawn once.
  const detailIsResult = !!call?.result && same(call.result);
  const detailIsInput = !detailIsResult && same(input);
  const topDetail = detailIsResult || detailIsInput ? undefined : detail;
  const callInput = detailIsInput ? detail! : input && !same(input) ? input : '';
  const callResult = detailIsResult ? detail! : call?.result && !same(call.result) ? call.result : '';
  // show-command-once (Mira's follow-up on #2233): when the drawn Input already holds the command, raw or JSON-escaped
  // as formatArgs prints it, "Show command" would only offer it again, so it isn't drawn. A title's command cut at 80
  // ("…") counts by what is left of it. A shell step with no recorded call keeps its button.
  const cmdHead = cmd && cmd.endsWith('…') ? cmd.slice(0, -1) : cmd;
  const inputHasCmd =
    !!cmdHead && !!callInput && (callInput.includes(cmdHead) || callInput.includes(JSON.stringify(cmdHead).slice(1, -1)));
  const tone: 'bad' | 'plain' = step.status === 'failed' && !retried ? 'bad' : 'plain';
  const hasBody = !!detail || !!callInput || !!callResult;
  // 26d: a step that failed or wasn't approved in time says so in words, not only by its icon, even when a later
  // step worked. The icon's label already names it for screen readers, so the mark is hidden from them.
  // The approval row keeps its icon only: the mark belongs on the command the person said no to.
  const { chip: mark, also } = stepMark(step, answer, retried);
  const head = (
    <>
      <StatusIcon step={step} retried={retried} />
      <span className={`min-w-0 flex-1 break-words ${step.status === 'stopped' ? 'text-zinc-400' : waiting ? 'text-warn' : 'text-zinc-200'}`}>
        {step.kind === 'thinking' ? (
          running ? 'Thinking…' : 'Thought'
        ) : shell ? (
          <PlainTitle text={shell.text} host={shell.host} />
        ) : (
          <Title text={readableStepTitle(step.title, step.outcome ?? step.status)} />
        )}
      </span>
      {also && <span className="sr-only">{also}</span>}
      {mark && (
        <span
          aria-hidden="true"
          data-step-mark={mark.kind}
          className={`flex-shrink-0 rounded border px-1 text-meta leading-4 font-medium ${mark.cls}`}
          data-answer={answer}
        >
          {mark.text}
        </span>
      )}
      {time !== null && <span className="flex-shrink-0 font-mono text-meta text-zinc-400 tabular-nums"><ToolTime ms={time} /></span>}
    </>
  );

  if (step.kind === 'thinking') {
    const boxId = `${listId}-${step.id}-text`;
    return (
      <li className="px-3 py-1.5 text-meta">
        <button
          type="button"
          onClick={() => setOpen((o) => !o)}
          aria-expanded={open}
          aria-controls={open ? boxId : undefined}
          disabled={!text && !running}
          className="w-full flex items-start gap-2 text-left rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 disabled:cursor-default"
        >
          {head}
          {(text || running) && (
            <ChevronRight size={13} className={`mt-px flex-shrink-0 text-zinc-400 transition-transform motion-reduce:transition-none ${open ? 'rotate-90' : ''}`} aria-hidden="true" />
          )}
        </button>
        {open && (text || running) && <ThinkingBox id={boxId} text={text} live={running} />}
      </li>
    );
  }

  return (
    <li
      id={`${listId}-${step.id}`}
      tabIndex={-1}
      data-step-status={step.status}
      className={`px-3 py-1.5 text-meta focus:outline-none focus-visible:bg-zinc-800/60 focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-400 ${waiting ? 'bg-warn/[0.06]' : ''}`}
    >
      {hasBody ? (
        // 29e: on a touch phone the 44 px summary takes in the li's py-1.5 (-my-1.5 py-1.5), so a row with › is 44 px
        // like the rows without, not 56, and its tap area stays 44 px. 29i: there its ring sits inside (-outline-offset-2,
        // like the li's), so the list's overflow-hidden doesn't clip it and it doesn't cross an open row's output.
        // 29m: -mx-0.5 px-0.5 widens the summary by 2 px each side without moving its content, so that inset ring
        // clears the ✓ again (Mira's 29i design check).
        <details className="group" open={opened || undefined}>
          <summary className="flex items-start [@media(max-width:767px)_and_(pointer:coarse)]:items-center [@media(max-width:767px)_and_(pointer:coarse)]:-my-1.5 [@media(max-width:767px)_and_(pointer:coarse)]:py-1.5 [@media(max-width:767px)_and_(pointer:coarse)]:-mx-0.5 [@media(max-width:767px)_and_(pointer:coarse)]:px-0.5 gap-2 cursor-pointer list-none rounded [&::-webkit-details-marker]:hidden focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 [@media(max-width:767px)_and_(pointer:coarse)]:focus-visible:-outline-offset-2">
            {head}
            <ChevronRight size={13} className="mt-px flex-shrink-0 text-zinc-400 transition-transform motion-reduce:transition-none group-open:rotate-90" aria-hidden="true" />
          </summary>
          {topDetail && (
            <pre
              className={`mt-1 ml-5 whitespace-pre-wrap [overflow-wrap:anywhere] rounded-md border px-2 py-1.5 max-h-40 overflow-y-auto ${
                // 28a: the person's no is a sentence, not output, so it isn't set in mono.
                step.status === 'declined' ? 'font-sans text-meta' : 'font-mono text-meta'
              } ${step.status === 'failed' && !retried ? 'text-bad bg-bad-soft/30 border-bad/20' : 'text-zinc-300 bg-zinc-950/80 border-zinc-800'}`}
            >
              <StepDetail text={topDetail} path={isFileStep(step) && !reason} />
            </pre>
          )}
          {callInput && <CallPart label="Input" text={callInput} id={`${listId}-${step.id}-in`} tone={detailIsInput ? tone : 'plain'} />}
          {callResult && <CallPart label="Result" text={callResult} id={`${listId}-${step.id}-out`} tone={detailIsResult ? tone : 'plain'} />}
        </details>
      ) : (
        <div className="flex items-start gap-2">{head}</div>
      )}
      {cmd && !inputHasCmd && <ShowCommand cmd={cmd} id={`${listId}-${step.id}-cmd`} />}
    </li>
  );
};

/** #1810: one labelled part of a step's call (Input or Result), drawn as text, never as HTML. */
/** `tone` 'bad' is the red box, only for a failed step nobody went on past; the label stays grey either way. */
const CallPart: React.FC<{ label: string; text: string; id: string; tone?: 'bad' | 'plain' }> = ({ label, text, id, tone = 'plain' }) => (
  <div className="mt-1.5 ml-5" data-call-part={label.toLowerCase()} data-tone={tone}>
    <p id={id} className="text-meta leading-4 text-zinc-400 mb-0.5">
      {label}
    </p>
    <pre
      aria-labelledby={id}
      className={`whitespace-pre-wrap [overflow-wrap:anywhere] rounded-md border px-2 py-1.5 max-h-40 overflow-y-auto font-mono text-meta ${
        tone === 'bad' ? 'text-bad bg-bad-soft/30 border-bad/20' : 'text-zinc-300 bg-zinc-950/80 border-zinc-800'
      }`}
    >
      {text}
    </pre>
  </div>
);

/**
 * 29i: a path detail may break after each "/" (<wbr>), so the file name stays whole; any other detail is plain text.
 * 29l: only a file step's detail (`path`) is read as a path; a command that starts with one renders as before 29i.
 */
const StepDetail: React.FC<{ text: string; path: boolean }> = ({ text, path }) => {
  const parts = path ? pathBreakParts(text) : null;
  if (!parts) return <>{text}</>;
  return <>{parts.map((p, i) => <React.Fragment key={i}>{i > 0 && <wbr />}{p}</React.Fragment>)}</>;
};

export const Steps: React.FC<{
  steps: ActivityStep[];
  live?: LiveActivity;
  dropped?: number;
  id: string;
  openStep?: string | null;
  who?: string;
  /** #1810: each step's recorded call (a saved reply's `tool_calls`), by step id. */
  calls?: ReadonlyMap<string, RecordedToolCall>;
  /** Show more detail: every row with a recorded call starts open. */
  moreDetail?: boolean;
}> = ({ steps, live, dropped = 0, id, openStep = null, who, calls, moreDetail = false }) => {
  // Read once per list, like ToolCallsList: switching the setting never opens or closes a row under the reader.
  const [startOpen] = useState(moreDetail);
  const now = useNow(steps.some(isOpenStep));
  // 28s: one row per answer. A settled card folds into its command row; draw time only.
  const { rows, answers, foldedInto, reasons } = useMemo(() => foldAnswers(steps), [steps]);
  // 36a: a failed step reads "Retried" while the turn runs, or when the bot went on past it.
  const retried = useMemo(() => retriedSteps(steps, !!live), [steps, live]);
  const opened = openStep ? foldedInto.get(openStep) ?? openStep : null;
  return (
    <ol id={id} aria-label="Steps" className="divide-y divide-zinc-700/40">
      {rows.map((s) => (
        <StepRow
          key={s.id}
          step={s}
          live={live}
          now={now}
          listId={id}
          opened={s.id === opened || (startOpen && !!calls?.get(s.id))}
          answer={answers.get(s.id)}
          reason={reasons.get(s.id)}
          retried={retried.has(s.id)}
          who={who}
          call={calls?.get(s.id)}
        />
      ))}
      {dropped > 0 && (
        <li className="px-3 py-1.5 text-meta text-zinc-400">
          {dropped} more {dropped === 1 ? 'step' : 'steps'} not kept
        </li>
      )}
    </ol>
  );
};

/** The saved reply's steps row (and the live one once it folds, 18f): one class string, so both are the same height. */
// 28z: on a phone the saved summary may wrap to two lines, so both rows keep their icons on the first line (items-start + 1.5px).
// Below sm the three children (icon, text, chevron) are a one-row grid centred in the 44 px touch box (content-center),
// so a one-line row still sits 14/14 and a two-line row fills the box (Mira, 28z round 2).
export const STEPS_ROW_BUTTON =
  'max-w-full min-w-0 flex items-center gap-2 px-3 py-1.5 rounded-xl text-meta text-zinc-400 hover:text-zinc-200 bg-zinc-900/70 hover:bg-zinc-800/70 border border-zinc-700/60 hover:border-zinc-600/80 transition-colors cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 max-sm:grid max-sm:grid-cols-[auto_minmax(0,1fr)_auto] max-sm:content-center max-sm:items-start';
/** The list the steps row opens to. */
export const STEPS_ROW_LIST = 'mt-1.5 w-full max-w-2xl rounded-xl border border-zinc-700/60 bg-zinc-900/60 overflow-hidden shadow-[var(--kws-shadow)]';

/**
 * While the bot works: every step so far, newest last. `compact` (phone, 0.6.13 spec C2) folds it to
 * one 44 px row, "Steps · 2 ▸", that opens to the same list; the engine's note (what it can't show of
 * its thinking) moves behind an ⓘ in that row, since the working strip already says the bot works.
 * `folded` (once the reply has words, 18f) is rendered below the bubble: on desktop it draws the saved reply's
 * one row instead of the card, and on a phone the compact row keeps its look. Either way it sits where the landed
 * action row goes, so nothing above the words moves; opened, it stays open until the reply lands.
 */
export const LiveActivityList: React.FC<{
  live: LiveActivity;
  idBase: string;
  compact?: boolean;
  folded?: boolean;
  lead?: React.ReactNode;
  /** 36a: the bot doing the work, for a retried step's title ("…so Quant tried again"). */
  who?: string;
  /** live-steps-keep-open: the turn's Steps toggle as ChatView keeps it, so it outlives this row. */
  keep?: LiveStepsKeep;
}> = ({ live, idBase, compact = false, folded = false, lead, who, keep }) => {
  const { steps } = live;
  const { open, toggle, ref: toggleRef } = useLiveStepsToggle(keep);
  const [noteOpen, setNoteOpen] = useState(false);
  if (steps.length === 0) return null;
  const work = shownStepCount(steps);
  // 36a: "Steps · 2 · 1 retried": a step the bot recovered from is counted in words, never a red mark.
  const retried = retriedNote(steps, true);
  const current = [...steps].reverse().find(isOpenStep);
  // Only waits are announced; a stream of tool names would be noise.
  const announce = (
    <p className="sr-only" role="status" aria-live="polite">
      {current?.status === 'waiting' ? readableStepTitle(plainTitle(current.title)) : ''}
    </p>
  );
  if (compact) {
    const notes = steps.filter((s) => s.kind === 'note');
    const workSteps = steps.filter((s) => s.kind !== 'note');
    const listId = `${idBase}-live`;
    const noteId = `${idBase}-note`;
    return (
      <section aria-label="What the bot is doing" data-steps-compact="" className={`${folded ? 'mt-1' : 'mb-2'} w-full max-w-2xl rounded-xl border border-zinc-700/60 bg-zinc-900/60 overflow-hidden`}>
        {lead && <div className="flex items-center min-h-[44px] px-2.5 border-b border-zinc-700/40">{lead}</div>}
        <div className="flex items-center">
          <button
            type="button"
            ref={toggleRef}
            onClick={toggle}
            aria-expanded={open}
            aria-controls={open ? listId : undefined}
            disabled={work === 0}
            className="min-w-0 flex-1 flex items-center gap-2 min-h-[44px] px-3 text-left text-ui text-zinc-300 disabled:cursor-default focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent-ink"
          >
            <ListTree size={14} className="shrink-0 text-sky-400/80" aria-hidden="true" />
            <span className="truncate">
              Steps · {work}
              {retried && (
                <>
                  {' · '}
                  <RotateCcw size={12} className="inline -mt-px mr-1 text-zinc-400" aria-hidden="true" />
                  {retried.slice(3)}
                </>
              )}
            </span>
            {work > 0 && (
              <ChevronRight size={14} className={`shrink-0 text-zinc-400 transition-transform duration-150 motion-reduce:transition-none ${open ? 'rotate-90' : ''}`} aria-hidden="true" />
            )}
          </button>
          {notes.length > 0 && (
            <button
              type="button"
              onClick={() => setNoteOpen((o) => !o)}
              aria-expanded={noteOpen}
              aria-controls={noteOpen ? noteId : undefined}
              aria-label="About this AI’s steps"
              className="shrink-0 inline-flex items-center justify-center w-11 h-11 text-zinc-400 hover:text-zinc-200 focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent-ink"
            >
              <Info size={16} aria-hidden="true" />
            </button>
          )}
        </div>
        {announce}
        {noteOpen && notes.length > 0 && (
          <div id={noteId} className="border-t border-zinc-700/40 px-3 py-2 space-y-1 text-meta leading-5 text-zinc-400">
            {notes.map((n) => (
              <p key={n.id} className="break-words">{n.title}</p>
            ))}
          </div>
        )}
        {open && work > 0 && (
          <div className="border-t border-zinc-700/40 max-h-[22rem] overflow-y-auto">
            <Steps steps={workSteps} live={live} id={listId} who={who} />
          </div>
        )}
      </section>
    );
  }
  if (folded) {
    const listId = `${idBase}-live`;
    return (
      <section aria-label="What the bot is doing" data-steps-folded="" className="mt-2 max-w-full">
        <div className="flex max-w-full min-w-0 items-center gap-2">
          <button type="button" ref={toggleRef} onClick={toggle} aria-expanded={open} aria-controls={open ? listId : undefined} className={STEPS_ROW_BUTTON}>
            <ListTree size={13} className="flex-shrink-0 text-sky-400/80" aria-hidden="true" />
            {/* No time while running, as in the card */}
            <span className="truncate min-w-0">
              Working · {work} {work === 1 ? 'step' : 'steps'}
              {retried}
            </span>
            <ChevronRight size={13} className={`flex-shrink-0 text-zinc-400 transition-transform motion-reduce:transition-none ${open ? 'rotate-90' : ''}`} aria-hidden="true" />
          </button>
          {lead && <div className="min-w-0 shrink">{lead}</div>}
        </div>
        {announce}
        {open && (
          <div className={STEPS_ROW_LIST}>
            <div className="max-h-[22rem] overflow-y-auto">
              <Steps steps={steps} live={live} id={listId} who={who} />
            </div>
          </div>
        )}
      </section>
    );
  }
  return (
    <section aria-label="What the bot is doing" className="mb-2 w-full max-w-2xl rounded-xl border border-zinc-700/60 bg-zinc-900/60 overflow-hidden shadow-[var(--kws-shadow)]">
      <p className="flex items-center gap-1.5 px-3 pt-2 pb-1 text-meta font-medium text-zinc-400">
        <ListTree size={11} className="text-sky-400/80" aria-hidden="true" />
        Working
        <span className="normal-case tracking-normal font-normal">
          {/* No time while running: the working strip shows the whole turn's, the open step its own. */}
          · {work} {work === 1 ? 'step' : 'steps'}
          {retried}
        </span>
      </p>
      {lead && <div className="px-3 pt-1 pb-2">{lead}</div>}
      {announce}
      <div className="max-h-[22rem] overflow-y-auto">
        <Steps steps={steps} live={live} id={`${idBase}-live`} who={who} />
      </div>
    </section>
  );
};

/** On a saved reply: "Worked 41 s · 12 steps" ("Worked 1 m 25 s" past a minute), opening to the list. `children` go under the steps. */
export const SavedActivityList: React.FC<{
  activity: SavedActivity;
  idBase: string;
  children?: React.ReactNode;
  /** 26d: a nonce from the line under the reply; each new value opens the list at `focusStep` and focuses it. */
  openRequest?: number;
  focusStep?: string | null;
  /** Start open (tests and shots). */
  defaultOpen?: boolean;
  /** 36a: the bot that replied, for a retried step's title ("…so Quant tried again"). */
  who?: string;
  /**
   * run-details-once (#1810): the reply's recorded calls (`msg.tool_calls`). Each one opens inside its step, so a call
   * is listed once; only a call no step took (its step wasn't kept) is listed under the steps.
   */
  toolCalls?: unknown;
}> = ({ activity, idBase, children, openRequest, focusStep = null, defaultOpen = false, who, toolCalls }) => {
  const [open, setOpen] = useState(defaultOpen);
  const [asked, setAsked] = useState<string | null>(defaultOpen ? focusStep : null);
  const moreDetail = useMoreDetail();
  const listId = `${idBase}-steps`;
  useEffect(() => {
    if (!openRequest) return;
    setOpen(true);
    setAsked(focusStep);
    // A row that started open (Show more detail) and was closed by hand has no `open` change for React to make.
    const row = focusStep && document.getElementById(`${listId}-${foldAnswers(activity.steps).foldedInto.get(focusStep) ?? focusStep}`)?.querySelector('details');
    if (row) row.open = true;
    // Only a new ask opens it: a later draw of the same steps must not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [openRequest, focusStep]);
  useEffect(() => {
    if (!openRequest || !focusStep) return;
    // 28s: a card that folded into its command row is focused there.
    const el = document.getElementById(`${listId}-${foldAnswers(activity.steps).foldedInto.get(focusStep) ?? focusStep}`);
    el?.focus({ preventScroll: true });
    el?.scrollIntoView({ block: 'nearest', behavior: window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
  }, [openRequest, focusStep, listId, open, activity.steps]);
  // 36a: rose only when the turn ended on a failed step; one the bot went on past is grey ("1 retried").
  const retried = retriedSteps(activity.steps, false);
  const failed = activity.steps.some((s) => s.status === 'failed' && !retried.has(s.id));
  const unanswered = activity.steps.some((s) => s.status === 'unanswered');
  const calls = useMemo(() => matchStepCalls(activity.steps, toolCalls), [activity.steps, toolCalls]);
  return (
    <div className="mb-2 max-w-full">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        className={STEPS_ROW_BUTTON}
      >
        <ListTree size={13} className={`flex-shrink-0 max-sm:mt-[1.5px] ${unanswered ? 'text-warn' : failed ? 'text-bad' : 'text-sky-400/80'}`} aria-hidden="true" />
        {/* 28z: on a phone two lines at most, left-aligned, and a line only breaks between " · " parts ("you said no to 1" stays whole). */}
        <span className="min-w-0 text-left break-words max-sm:line-clamp-2 sm:truncate" data-steps-summary="">
          {activitySummaryParts(activity).map((part, i) => (
            <React.Fragment key={i}>{i > 0 && ' · '}<span className="whitespace-nowrap">{part.said ? <SaidAs shown={part.text} said={part.said} /> : part.text}</span></React.Fragment>
          ))}
        </span>
        <ChevronRight size={13} className={`flex-shrink-0 max-sm:mt-[1.5px] text-zinc-400 transition-transform motion-reduce:transition-none ${open ? 'rotate-90' : ''}`} aria-hidden="true" />
      </button>
      {open && (
        <div className={STEPS_ROW_LIST}>
          <Steps steps={activity.steps} dropped={activity.dropped} id={listId} openStep={asked} who={who} calls={calls.byStep} moreDetail={moreDetail} />
          {calls.rest.length > 0 && (
            <div className="border-t border-zinc-800/60 p-2">
              <ToolCallsList raw={calls.rest} />
            </div>
          )}
          {children}
        </div>
      )}
    </div>
  );
};

