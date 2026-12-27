// 0.8.0 B3: the pre-push card in the author bot's thread (Mira b3-fresh-eyes.md §2–§4, Juno
// fresh-eyes-audit.md §4). Every state and number comes from the server card; the client only
// picks the words. Amber appears only where the person must act (Needs you, the reason form). There is
// never an "always allow" or "skip this check": an override covers one push of one commit.
// prepush-bots-fix (Oleks, Dec 14): every blocker is the bots' job. The card never asks the person to "try again" or
// "run the checks again"; kwant does both itself. Push anyway… stays the person's quiet override, never the ask.

import React, { useEffect, useId, useRef, useState } from 'react';
import { ArrowDown, ArrowUp, ArrowUpFromLine, ChevronDown, ChevronRight, GitBranch } from 'lucide-react';
import { DiffStat, Led } from './parts';
import { DevModeError } from '../../devMode';
import { Message, PlainMessage } from '../Message';
import { plainError, type PlainError } from '../../plainWords';
import {
  CHECK_NAME,
  COULDNT_RUN_AGAIN,
  COULDNT_RUN_HEAD,
  answerFor,
  fixingLine,
  openFindings,
  settledAnswers,
  verdictWords,
  whyLine,
  type PrepushAnswer,
  ELSEWHERE_HEAD,
  couldntRunWhy,
  elsewhereDetails,
  elsewhereWhy,
  notSentLine,
  showsCouldntRun,
  STATE_LED,
  STATE_WORD,
  canOverride,
  clearedParts,
  comparedNote,
  unreadNote,
  foldLine,
  foldable,
  footer,
  storyOf,
  needsYouLead,
  overriddenLine,
  passedRows,
  phaseOf,
  reasonOk,
  reviewDetails,
  rowBlocks,
  rowWords,
  rowFindingGroups,
  statusChip,
  toolLine,
  afterRetryLine,
  pushedLine,
  type Story,
  MIN_REASON,
  MAX_REASON,
  type PrepushCard as Card,
  type PrepushCheck,
  type PrepushFinding,
} from '../../dev/prepush';

const BTN =
  'inline-flex items-center justify-center gap-1.5 rounded-lg px-3 text-meta font-medium transition-colors min-h-11 sm:min-h-[32px] max-sm:w-full outline-none focus-visible:ring-2 focus-visible:ring-sky-400 focus-visible:ring-offset-2 focus-visible:ring-offset-zinc-900 disabled:cursor-not-allowed disabled:opacity-50';
const PLAIN = `${BTN} border border-hairline-strong bg-zinc-800 text-zinc-200 hover:bg-zinc-700`;
const AMBER = `${BTN} bg-warn-soft text-warn shadow-sm hover:bg-warn/25`;
/** prepush-bots-fix: Push anyway… is the person's quiet override, never the card's ask: no fill, no amber. */
const QUIET = `${BTN} border border-hairline bg-transparent text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200`;
const LINK = 'inline-flex items-center gap-0.5 rounded px-1 text-meta font-medium text-accent outline-none hover:underline focus-visible:ring-2 focus-visible:ring-sky-400 min-h-11 sm:min-h-0';

const CHIP: Record<string, string> = { plain: 'kw-chip', ok: 'kw-chip kw-chip-ok', bad: 'kw-chip kw-chip-bad', warn: 'kw-chip kw-chip-warn' };

export interface PrepushCardProps {
  card: Card;
  /** The author bot's name, from the space's bot list. */
  bot: string;
  /** "Push anyway": /override with the reason, then tell the bot. Absent: read-only. */
  onOverride?: (c: Card, reason: string) => Promise<void>;
  /** The card turned clear while the thread was open: show P2 for about 2 s, then fold to P2b. */
  live?: boolean;
  /** Start with the reason form open (screenshots and tests). */
  startOverride?: boolean;
  /** Start with the folded passing rows open on phone (screenshots and tests). */
  startUnfolded?: boolean;
  /** 0.9.7: after a retry or override, what happens next, following the bot's new push live. */
  story?: Story | null;
  /** 0.9.7: this card is the new push after the person's retry on `after`: one story, linked both ways. */
  after?: Card | null;
  /** Scroll to another pre-push card in this thread. */
  onOpenCard?: (id: string) => void;
  /** Open the approval the push still needs (floor, payment) in this chat. */
  onOpenApproval?: (id: string) => void;
  /** errors-once IR-03: send the chat message that didn't go again, quietly. Resolves true once it went. */
  onSendAgain?: (message: string) => Promise<boolean>;
}

const rowDetails = (k: PrepushCheck, card: Card): string[] => (k.key === 'review' && k.state === 'error' ? reviewDetails(card) : []);

const where = (f: PrepushFinding) => (f.file ? `${f.file}${f.line !== null ? `:${f.line}` : ''}` : null);

const Finding: React.FC<{ f: PrepushFinding; holds: boolean }> = ({ f, holds }) => (
  <li data-finding={holds ? 'holds' : 'noted'} className="min-w-0 text-meta text-zinc-300 [overflow-wrap:anywhere]">
    {holds && (
      <span data-holds className="kw-chip kw-chip-bad mb-0.5 mr-1.5 px-1.5 py-0 align-middle text-meta leading-[16px]">
        Holds the push
        <span className="sr-only">{': '}</span>
      </span>
    )}
    <span className={holds ? 'text-bad' : 'text-zinc-300'}>{f.title}</span>
    {where(f) && <code className="dv-sha ml-1.5 inline-block max-w-full align-middle [overflow-wrap:anywhere]">{where(f)}</code>}
    {f.detail && <span className="mt-0.5 block text-zinc-400">{f.detail}</span>}
  </li>
);

// `said`: the card's message block already says this row's problem, so the row keeps its one line only (errors-once).
const Row: React.FC<{ k: PrepushCheck; card: Card; hidePhone: boolean; needsYou?: boolean; said?: boolean }> = ({ k, card, hidePhone, needsYou = false, said = false }) => {
  const { holds, noted } = k.state === 'hit' ? rowFindingGroups(card, k.key) : { holds: [], noted: [] };
  // prepush-last-try F (Ada, Dec 3): when the card needs the person, every row with a finding that holds
  // the push starts open (secrets, packages, tamper, review alike); rows with only noted findings stay
  // closed. Hide still works; a move into P4 while on screen opens the same rows.
  const openFirst = needsYou && holds.length > 0;
  const [show, setShow] = useState(openFirst);
  useEffect(() => {
    if (openFirst) setShow(true);
  }, [openFirst]);
  const id = useId();
  // B2: a review that couldn't run says so in one line; each reviewer's short reason waits behind Show.
  const details = said && k.key === 'review' ? [] : rowDetails(k, card);
  const words = rowWords(k, card);
  const quiet = said && k.key === 'review' ? null : words.quiet;
  const count = holds.length + noted.length + details.length;
  const dim = k.state === 'not_installed';
  // A hit the server doesn't count as a blocker (risk, a low tamper or review finding): the LED stays
  // "found a problem", the words say it doesn't hold the push (Mira Later 4, contract §4.3).
  const soft = k.state === 'hit' && card.status !== 'checking' && !rowBlocks(card, k.key);
  const tone = k.state === 'hit' ? (soft ? 'text-zinc-300' : 'text-bad') : dim ? 'text-zinc-500' : 'text-zinc-300';
  const ledClass = k.state === 'running' ? 'dv-led-still mt-[5px]' : k.state === 'not_installed' ? 'dv-led-dashed mt-[5px]' : 'mt-[5px]';
  return (
    <li data-check={k.key} data-state={k.state} className={`border-t border-hairline py-2 first:border-t-0 ${hidePhone ? 'max-sm:hidden' : ''}`}>
      <div className="flex min-w-0 items-start gap-2.5">
        <Led s={STATE_LED[k.state]} className={ledClass} />
        <span className="sr-only">{STATE_WORD[k.state]}:</span>
        <div className="flex min-w-0 flex-1 flex-col gap-0.5 sm:flex-row sm:items-start sm:gap-3">
          <div className="min-w-0 sm:w-[168px] sm:shrink-0">
            <p className={`text-ui leading-[18px] ${dim ? 'text-zinc-500' : 'text-zinc-100'}`}>{CHECK_NAME[k.key]}</p>
            <p className="text-meta leading-[15px] text-zinc-500 [overflow-wrap:anywhere]">{toolLine(k.key, card)}</p>
          </div>
          <p className={`min-w-0 flex-1 text-meta [overflow-wrap:anywhere] ${tone}`}>
            {words.text}
            {soft && <span data-soft className="text-zinc-400"> · doesn't block</span>}
            {quiet && <span data-review-quiet className="text-zinc-400"> · {quiet}</span>}
          </p>
        </div>
        {count > 0 && (
          <button type="button" className={LINK} aria-expanded={show} aria-controls={id} onClick={() => setShow((s) => !s)}>
            {show ? 'Hide' : 'Show'}
            <span className="sr-only"> {CHECK_NAME[k.key]} {details.length > 0 ? 'details' : 'findings'}</span>
          </button>
        )}
      </div>
      {show && count > 0 && (
        <div id={id} className="mt-1.5 pl-[18px] sm:pl-[198px]">
          {details.length > 0 && (
            <ul role="list" aria-label={`Why ${CHECK_NAME[k.key]} couldn't run`} data-review-details className="space-y-1 text-meta text-zinc-400">
              {details.map((d) => (
                <li key={d} className="min-w-0 [overflow-wrap:anywhere]">
                  {d}
                </li>
              ))}
            </ul>
          )}
          {holds.length > 0 && (
            <ul role="list" aria-label="Holds the push" className="space-y-1.5">
              {holds.map((f, i) => (
                <Finding key={f.id ?? `${f.title}-${i}`} f={f} holds />
              ))}
            </ul>
          )}
          {noted.length > 0 && (
            <>
              {holds.length > 0 && (
                <p data-noted-head className="mt-2.5 text-meta font-medium leading-[15px] text-zinc-500">
                  Also noted, doesn't hold the push
                </p>
              )}
              <ul role="list" aria-label="Also noted, doesn't hold the push" className={`space-y-1.5 ${holds.length > 0 ? 'mt-1' : ''}`}>
                {noted.map((f, i) => (
                  <Finding key={f.id ?? `${f.title}-${i}`} f={f} holds={false} />
                ))}
              </ul>
            </>
          )}
        </div>
      )}
    </li>
  );
};

/** Text with the branch rendered as code (Mira Later 6), at its first appearance. */
const withBranch = (text: string, branch: string): React.ReactNode => {
  const i = text.indexOf(branch);
  if (i < 0) return text;
  return (
    <>
      {text.slice(0, i)}
      <code className="dv-sha dv-sha-wrap">{branch}</code>
      {text.slice(i + branch.length)}
    </>
  );
};

/**
 * prepush-card-says-how-compared: the server's note word for word; a `name` it quotes in backticks (scan::as_data_up_to)
 * is drawn as code, like the branch elsewhere on the card, instead of showing the backticks.
 */
const withCode = (text: string): React.ReactNode =>
  text.split(/`([^`\n]+)`/).map((part, i) =>
    i % 2 ? (
      <code key={i} className="dv-sha dv-sha-wrap">
        {part}
      </code>
    ) : (
      part
    ),
  );

/** The reviewer's verdict on one answer: a plain chip and its one line why. */
const Verdict: React.FC<{ a: PrepushAnswer }> = ({ a }) => {
  const v = verdictWords(a);
  return (
    <span data-verdict={a.verdict ?? 'waiting'} className="mt-0.5 flex min-w-0 flex-wrap items-baseline gap-x-1.5 gap-y-0.5 text-zinc-400">
      <span className={`${CHIP[v.tone]} px-1.5 py-0 text-meta leading-[16px]`}>{v.text}</span>
      {a.why && (
        <span className="min-w-0 [overflow-wrap:anywhere]">
          {whyLine(a)}
        </span>
      )}
    </span>
  );
};

/** One answer: what the author said about a finding in its fix commit (Prepush-Answer). */
const AnswerLine: React.FC<{ a: PrepushAnswer; bot: string }> = ({ a, bot }) => (
  <span data-answer className="mt-0.5 block min-w-0 text-zinc-400 [overflow-wrap:anywhere]">
    <span className="text-zinc-500">{bot}’s answer: </span>
    {a.answer}
  </span>
);

/**
 * prepush-bots-fix: the findings that hold the push, one line each, with the author's answer and the reviewer's verdict
 * under it. While the bot fixes them they read calm; after kwant hands off they are what is stuck.
 */
const FindingLines: React.FC<{ card: Card; bot: string; stuck: boolean; only?: 'open' | 'settled' }> = ({ card, bot, stuck, only }) => {
  // Mira, design check #1: after the hand-off the amber box holds only what is stuck; the answered list sits after it,
  // on the card surface, where its green chip keeps its contrast.
  const open = only === 'settled' ? [] : openFindings(card);
  const settled = only === 'open' ? [] : settledAnswers(card);
  if (open.length === 0 && settled.length === 0) return null;
  return (
    <div className="flex min-w-0 flex-col gap-2">
      {open.length > 0 && (
        <ul role="list" aria-label={stuck ? 'Still stuck' : 'Open findings'} data-open-findings className="space-y-1.5">
          {open.map((f, i) => {
            const a = answerFor(card, f);
            return (
              <li key={f.id ?? `${f.title}-${i}`} data-open-finding className="flex min-w-0 items-start gap-2 text-meta">
                <span aria-hidden="true" className={`mt-[7px] h-1 w-1 shrink-0 rounded-full ${stuck ? 'bg-bad' : 'bg-zinc-500'}`} />
                <span className="min-w-0 flex-1">
                  <span className={stuck ? 'text-zinc-100' : 'text-zinc-200'}>{f.title}</span>
                  {where(f) && <code className="dv-sha ml-1.5 inline-block max-w-full align-middle [overflow-wrap:anywhere]">{where(f)}</code>}
                  {a && <AnswerLine a={a} bot={bot} />}
                  {a && <Verdict a={a} />}
                </span>
              </li>
            );
          })}
        </ul>
      )}
      {settled.length > 0 && (
        <>
          <p data-answered-head className="text-meta font-medium leading-[15px] text-zinc-500">
            Answered
          </p>
          <ul role="list" aria-label="Answered" data-answered className="space-y-1.5">
            {settled.map((a) => (
              <li key={a.finding} className="min-w-0 text-meta">
                <span className="text-zinc-300 [overflow-wrap:anywhere]">{a.finding}</span>
                <AnswerLine a={a} bot={bot} />
                <Verdict a={a} />
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
};

const STORY_LED: Record<Story['step'], 'ok' | 'off' | 'run' | 'bad' | 'warn'> = {
  fixing: 'run',
  checking: 'run',
  pushing: 'run',
  asks: 'warn',
  pushed: 'ok',
  blocked: 'bad',
  not_pushed: 'bad',
  expired: 'off',
  replaced: 'off',
};

/**
 * 0.9.7: where the push is after the person's press. One live line under the lead; the new card and an
 * approval the floor still needs are one link away, so the person never has to hunt for them.
 */
const StoryLine: React.FC<{ story: Story; card: Card; bot: string; onOpenCard?: (id: string) => void; onOpenApproval?: (id: string) => void }> = ({
  story,
  card,
  bot,
  onOpenCard,
  onOpenApproval,
}) => (
  <div data-story={story.step} className="mt-1.5 flex min-w-0 flex-col gap-1">
    {story.step === 'asks' && story.approval ? (
      // One amber line that says it and links to the approval (no second status line repeating it).
      <p
        role="status"
        data-story-approval={story.approval.id}
        className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 rounded-lg border border-warn/40 bg-warn/[.06] px-2.5 py-1.5 text-meta text-zinc-200"
      >
        <Led s={STORY_LED.asks} className="shrink-0 dv-led-still" />
        <span data-story-now className="min-w-0 flex-1 [overflow-wrap:anywhere]">{withBranch(story.now, card.branch)}</span>
        {onOpenApproval && (
          <button type="button" className={LINK} onClick={() => onOpenApproval(story.approval!.id)}>
            Open it <ArrowDown size={12} aria-hidden="true" />
          </button>
        )}
      </p>
    ) : (
      <p role="status" className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-meta">
        {/* The light stays beside the first line of text when a long line wraps on a phone (round 2). */}
        <span data-story-text className="flex min-w-0 items-start gap-2">
          <Led s={STORY_LED[story.step]} className={`mt-[5px] shrink-0 ${story.step === 'pushed' || story.step === 'blocked' || story.step === 'not_pushed' ? '' : 'dv-led-still'}`} />
          <span data-story-now className={`min-w-0 [overflow-wrap:anywhere] ${story.step === 'pushed' ? 'font-medium text-ok' : story.step === 'blocked' || story.step === 'not_pushed' ? 'text-bad' : 'text-zinc-200'}`}>
            {story.step === 'asks' ? `${bot}'s push still needs your OK.` : story.now}
          </span>
        </span>
        {story.approval && onOpenApproval && story.step !== 'asks' && (
          // Round 3: an expired story still links the approval that waits for this push.
          <button type="button" data-story-approval={story.approval.id} className={LINK} onClick={() => onOpenApproval(story.approval!.id)}>
            Open it <ArrowDown size={12} aria-hidden="true" />
          </button>
        )}
        {story.next && onOpenCard && story.step !== 'asks' && !(story.approval && onOpenApproval) && (
          <button type="button" data-story-next={story.next.id} className={LINK} onClick={() => onOpenCard(story.next!.id)}>
            {story.step === 'blocked' ? 'See what it found' : story.step === 'pushed' ? 'See the push' : story.step === 'replaced' ? 'See the newer check' : 'See the new check'} <ArrowDown size={12} aria-hidden="true" />
          </button>
        )}
      </p>
    )}
  </div>
);

/** A one-line card (P0, retried, cleared and folded). */
const Line: React.FC<{ children: React.ReactNode; led?: 'ok' | 'off'; status?: boolean; extra?: React.ReactNode; phase: string; error?: string }> = ({
  children,
  led = 'off',
  status,
  extra,
  phase,
  error,
}) => (
  <div
    data-prepush-phase={phase}
    role={status ? 'status' : undefined}
    className="flex max-w-[640px] flex-wrap items-center gap-x-2.5 gap-y-1 rounded-xl border border-hairline bg-surface-main px-3 py-2 text-meta text-zinc-400"
  >
    <Led s={led} className="shrink-0" />
    <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{children}</span>
    {extra}
    {error && (
      // A retry that applied but whose chat message failed lands here, on the retried line (#475 review 2).
      <p role="alert" className="w-full text-meta text-bad [overflow-wrap:anywhere]">
        {error}
      </p>
    )}
  </div>
);

export const PrepushCard: React.FC<PrepushCardProps> = ({
  card,
  bot,
  onOverride,
  live = false,
  startOverride = false,
  startUnfolded = false,
  story = null,
  after = null,
  onOpenCard,
  onOpenApproval,
  onSendAgain,
}) => {
  const phase = phaseOf(card);
  const [form, setForm] = useState(startOverride && canOverride(card));
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState<null | 'override'>(null);
  // `keep`: how many status changes the error survives. Only a 409 keeps one, for the refetch it
  // starts; the change after that clears it like any other error (#475 review 1).
  // errors-once IR-03: `resend`, the chat message that didn't go. That error stays through every status change until
  // Send again gets it out: the card moved on, but the bot still hasn't heard.
  // errors-once IR-02: `plain` is the failure in plain words (plainWords.ts); raw server text sits behind Show details.
  const [error, setErrorState] = useState<{ plain: PlainError; keep: number; resend: string | null } | null>(null);
  const setError = (plain: PlainError | null, keep = 0, resend: string | null = null) => setErrorState(plain ? { plain, keep, resend } : null);
  const [resending, setResending] = useState(false);
  const notSentRef = useRef<HTMLDivElement>(null);
  const statusNow = useRef(card.status);
  statusNow.current = card.status;
  const [collapsed, setCollapsed] = useState(phase === 'P2' && !live);
  const [unfold, setUnfold] = useState(startUnfolded);
  const cardRef = useRef<HTMLElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  // "Push anyway…" that opened the form gets focus back on Cancel or Esc (Ada Later 3).
  const opener = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  // role=alert only on the move into P4 while watched, not on mount or after Cancel (Mira Later 5).
  const [seenPhase, setSeenPhase] = useState(phase);
  const [announceP4, setAnnounceP4] = useState(false);
  if (seenPhase !== phase) {
    // Set during render so the move into P4 renders with role=alert from its first frame.
    setSeenPhase(phase);
    setAnnounceP4(phase === 'P4');
  }
  const hintId = useId();
  const titleId = useId();

  // P2 → P2b: a card that turned clear while watched folds after about 2 s; history starts folded.
  useEffect(() => {
    if (phase !== 'P2') return;
    if (!live) {
      setCollapsed(true);
      return;
    }
    setCollapsed(false);
    const t = window.setTimeout(() => setCollapsed(true), 2000);
    return () => window.clearTimeout(t);
  }, [phase, live]);

  // The server moved the card on: drop a form that no longer applies.
  useEffect(() => {
    if (!canOverride(card)) setForm(false);
    setErrorState((e) => (e && e.resend ? e : e && e.keep > 0 ? { ...e, keep: e.keep - 1 } : null));
  }, [card.status, card.id]);

  useEffect(() => {
    if (form) {
      setAnnounceP4(false);
      area.current?.focus({ preventScroll: true });
      cardRef.current?.scrollIntoView?.({ block: 'nearest' });
      return;
    }
    if (refocus.current) {
      refocus.current = false;
      opener.current?.focus({ preventScroll: true });
    }
  }, [form]);

  // On phone the card can sit under the composer: bring the unsent line into view once (IR-03).
  const unsent = error?.resend ?? null;
  useEffect(() => {
    if (unsent) notSentRef.current?.scrollIntoView?.({ block: 'nearest' });
  }, [unsent]);
  const sendAgain = async () => {
    if (!error?.resend || !onSendAgain || resending) return;
    setResending(true);
    try {
      if (await onSendAgain(error.resend)) setErrorState(null);
    } catch {
      // Still unsent: the same line stays, with its one button.
    } finally {
      setResending(false);
    }
  };
  // One block in the card (errors-said-once). The card's own buttons stay the one retry, so a failed press adds none;
  // only the unsent chat message gets its own "Send again" (IR-03).
  const errorLine = (cls: string) =>
    !error ? null : error.resend && onSendAgain ? (
      <div ref={notSentRef} data-not-sent className={cls}>
        <Message
          tone="bad"
          problem="prepush-not-sent"
          head={notSentLine(bot)}
          action={{ label: 'Send again', busyLabel: 'Sending…', busy: resending, onClick: () => void sendAgain() }}
        />
      </div>
    ) : (
      <div data-prepush-error className={cls}>
        <PlainMessage error={error.plain} problem="prepush-action-failed" />
      </div>
    );

  const openForm = () => {
    setError(null);
    setForm(true);
  };
  const cancelForm = () => {
    refocus.current = true;
    setForm(false);
  };

  if (phase === 'P0') {
    return (
      <Line phase="P0" status>
        Nothing to check: <code className="dv-sha dv-sha-wrap">{card.branch}</code> has no new commits. Nothing was pushed.
      </Line>
    );
  }
  if (phase === 'UN') {
    return (
      <Line phase="UN">
        Pre-push check of <code className="dv-sha dv-sha-wrap">{card.branch}</code>. This version of the app can't show where it is yet. Update the app to see it.
      </Line>
    );
  }
  if (phase === 'SS') {
    return (
      <Line
        phase="SS"
        extra={
          card.superseded_by && onOpenCard ? (
            <button type="button" data-superseded-by={card.superseded_by} className={LINK} onClick={() => onOpenCard(card.superseded_by!)}>
              See the newer push <ArrowDown size={12} aria-hidden="true" />
            </button>
          ) : undefined
        }
      >
        Replaced by a newer push of <code className="dv-sha dv-sha-wrap">{card.branch}</code>. Nothing waits for you here.
      </Line>
    );
  }
  if (phase === 'RT') {
    // 0.9.7: the press is the approval. The card says at once what happens next and follows the new push.
    const lead = story?.lead ?? storyOf(card, [card], bot)?.lead ?? footer(card, bot);
    return (
      <div
        data-prepush-phase="RT"
        className="flex max-w-[640px] flex-col rounded-xl border border-hairline bg-surface-main px-3 py-2 text-meta text-zinc-400"
      >
        <p className="min-w-0 text-zinc-300 [overflow-wrap:anywhere]">{withBranch(lead, card.branch)}</p>
        {story && <StoryLine story={story} card={card} bot={bot} onOpenCard={onOpenCard} onOpenApproval={onOpenApproval} />}
        {/* A retry that applied but whose chat message failed lands here, on the retried line (#475 review 2). */}
        {errorLine('mt-1 w-full')}
      </div>
    );
  }
  if (phase === 'P2' && collapsed) {
    return (
      <Line
        phase="P2b"
        led="ok"
        extra={
          <button type="button" className={LINK} aria-expanded={false} onClick={() => setCollapsed(false)}>
            Show checks <ChevronRight size={12} aria-hidden="true" />
          </button>
        }
      >
        {(() => {
          const p = clearedParts(card);
          const used = card.grant?.used_at ?? null;
          if (used !== null)
            return (
              <span data-pushed>
                {/* Mira FIX 4: keyed on the grant, so it reads the same when the pressed card is out of view. */}
                <span className="font-medium text-ok">{pushedLine(used)}</span> · <code className="dv-sha dv-sha-whole" title={p.branch} data-pushed-branch>{p.branch}</code>
                {card.grant?.kind === 'override'
                  ? " · your Push anyway was the OK, so it didn't ask again."
                  : " · your retry was the OK, so it didn't ask again."}
                {card.unread && unreadNote(card)?.calm === false && (
                  <span data-prepush-unread-short>
                    {' '}
                    The review read {card.unread.read} of {card.unread.files} {card.unread.files === 1 ? 'file' : 'files'}.
                  </span>
                )}
              </span>
            );
          return (
            <>
              {p.before}
              <code className="dv-sha dv-sha-wrap">{p.branch}</code>
              {p.after}
              {/* A folded card still says it when code, tests or docs weren't read. */}
              {card.unread && unreadNote(card)?.calm === false && (
                <span data-prepush-unread-short>
                  {' '}
                  · the review read {card.unread.read} of {card.unread.files} {card.unread.files === 1 ? 'file' : 'files'}
                </span>
              )}
            </>
          );
        })()}
      </Line>
    );
  }

  const chip = statusChip(card, story ?? null);
  const fold = foldable(card) && passedRows(card).length > 1;
  const run = async () => {
    if (busy) return;
    setBusy('override');
    setError(null);
    const from = card.status;
    try {
      await onOverride?.(card, reason);
      setForm(false);
      setReason('');
    } catch (e) {
      // message_not_sent: the card already moved before the chat send, so the next change may clear it.
      // 409: keep it through the refetch, unless the card already moved on its own while we waited.
      const keep = e instanceof DevModeError && e.status === 409 && statusNow.current === from ? 1 : 0;
      const resend = e instanceof DevModeError && e.code === 'message_not_sent' ? e.resend : null;
      const what = 'push it anyway';
      // The server's own sentence when it wrote one for people: a 409 ("This card moved on…") is calm news, and
      // message_not_sent means the press worked, so neither starts with "Couldn’t …".
      const own = e instanceof DevModeError && (e.status === 409 || e.code === 'message_not_sent') && e.message.trim() ? e : null;
      const plain: PlainError = own
        ? { kind: own.status === 409 ? 'already-answered' : 'other', tone: own.status === 409 ? 'info' : 'bad', head: own.message.trim(), retry: false }
        : plainError(e, { what, check: 'fresh-eyes review' });
      setError(plain, keep, resend);
    } finally {
      setBusy(null);
    }
  };
  const ok = reasonOk(reason);
  // errors-once IR-01: mockup 01 (the review couldn't run) and mockup 02 (kwant moved the review: calm, no button). Each
  // says the review's problem once; the row and the chip stay quiet about it. prepush-bots-fix: neither has a button;
  // while kwant re-runs it (P7) the block is calm news, and only after the hand-off (P4) is it red.
  const couldnt = !form && showsCouldntRun(card);
  const moved = !form && phase === 'P1' ? elsewhereWhy(card) : null;
  // prepush-card-says-how-compared: the server's one sentence when it couldn't compare against the merge base
  const compared = comparedNote(card);
  const unread = unreadNote(card);
  const anyway = (cls: string) =>
    onOverride && (
      <button type="button" className={cls} disabled={busy !== null} ref={opener} onClick={openForm}>
        Push anyway…
      </button>
    );

  return (
    <article
      ref={cardRef}
      data-prepush={card.id}
      data-prepush-phase={form ? 'P5' : phase}
      aria-labelledby={titleId}
      className="kw-card w-full max-w-[640px] p-3 sm:p-4"
    >
      {after && (
        <p data-after-retry={after.id} className="-mt-0.5 mb-2 flex min-w-0 flex-wrap items-center gap-x-1.5 text-meta text-zinc-400">
          <span className="min-w-0 [overflow-wrap:anywhere]">{afterRetryLine(card, undefined, after)}</span>
          {onOpenCard && (
            <button type="button" className={LINK} onClick={() => onOpenCard(after.id)}>
              See your request <ArrowUp size={12} aria-hidden="true" />
            </button>
          )}
        </p>
      )}
      <header className="flex flex-wrap items-start gap-x-3 gap-y-2">
        <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-zinc-800 text-zinc-300" aria-hidden="true">
          <ArrowUpFromLine size={15} />
        </span>
        <div className="min-w-0 flex-1 max-[420px]:min-w-[150px]">
          <h3 id={titleId} className="text-ui font-semibold text-zinc-100 [overflow-wrap:anywhere]">
            Before {bot} pushes
          </h3>
          <p className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-meta text-zinc-400">
            <code className="dv-branch dv-branch-wrap max-w-full">
              <GitBranch size={11} className="i" aria-hidden="true" />
              <span className="h">{card.branch}</span>
            </code>
            {card.diffstat && (
              <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
                <span>
                  {card.diffstat.files} {card.diffstat.files === 1 ? 'file' : 'files'}
                </span>
                <span aria-hidden="true">·</span>
                <DiffStat add={card.diffstat.add} del={card.diffstat.del} />
              </span>
            )}
          </p>
          {compared && (
            <p data-prepush-compared={compared.how} className="mt-1 text-meta text-zinc-400 [overflow-wrap:anywhere]">
              {withCode(compared.note)}
            </p>
          )}
          {unread && (
            <p data-prepush-unread={unread.calm ? 'calm' : 'code'} className={`mt-1 text-meta [overflow-wrap:anywhere] ${unread.calm ? 'text-zinc-400' : 'text-zinc-200'}`}>
              {unread.before}
              {unread.file && <code className="dv-sha dv-sha-wrap">{unread.file}</code>}
              {unread.after}
            </p>
          )}
        </div>
        {chip && (
          <span data-prepush-chip aria-live={couldnt || moved ? undefined : 'polite'} className={`${CHIP[chip.tone]} shrink-0 max-[420px]:order-last max-[420px]:ml-10`}>
            {chip.led && <Led s={chip.led} className="dv-led-still mx-0.5" />}
            {chip.text}
          </span>
        )}
      </header>

      {card.checks.length > 0 && (
        <ul role="list" aria-label="Checks" className="mt-3 rounded-xl border border-hairline bg-[var(--dv-code-bg)] px-3">
          {fold && (
            <li data-fold className="border-t border-hairline py-2 first:border-t-0 sm:hidden">
              <div className="flex items-center gap-2.5">
                <Led s="ok" className="shrink-0" />
                <span className="min-w-0 flex-1 text-meta text-zinc-300 [overflow-wrap:anywhere]">{foldLine(card)}</span>
                <button type="button" className={LINK} aria-expanded={unfold} onClick={() => setUnfold((u) => !u)}>
                  {unfold ? 'Hide' : 'Show'}
                  <span className="sr-only"> passed checks</span>
                  <ChevronDown size={12} aria-hidden="true" className={unfold ? 'rotate-180' : ''} />
                </button>
              </div>
            </li>
          )}
          {card.checks.map((k) => (
            <Row key={k.key} k={k} card={card} needsYou={phase === 'P4'} said={couldnt || !!moved} hidePhone={(fold && k.state === 'pass' && !unfold) || k.state === 'not_installed'} />
          ))}
        </ul>
      )}

      {/* Footer per phase */}
      {!form && phase === 'P1' && <p className="mt-3 text-meta text-zinc-400">{footer(card, bot)}</p>}
      {moved && <Message className="mt-3" problem="prepush-review-elsewhere" tone="warn" head={ELSEWHERE_HEAD} why={moved} details={elsewhereDetails(card)} />}

      {couldnt && (
        <>
          <Message
            className="mt-3"
            problem="prepush-review-couldnt-run"
            tone={phase === 'P4' ? 'bad' : 'info'}
            head={COULDNT_RUN_HEAD}
            why={phase === 'P4' ? couldntRunWhy(card, bot) : `${couldntRunWhy(card, bot)} ${COULDNT_RUN_AGAIN}`}
            details={reviewDetails(card)}
          />
          {onOverride && <div className="mt-2.5 flex flex-col sm:flex-row sm:justify-end">{anyway(QUIET)}</div>}
        </>
      )}

      {!form && phase === 'P2' && (
        <p className="mt-3 flex items-center gap-2 text-meta text-zinc-300">
          <span className="min-w-0 flex-1">{footer(card, bot)}</span>
          {!live && (
            <button type="button" className={LINK} onClick={() => setCollapsed(true)}>
              Hide checks
            </button>
          )}
        </p>
      )}

      {!form && phase === 'P3' && (
        // prepush-bots-fix: the bot owns it. One calm status line, the open findings with any answers, and the quiet
        // override. No amber, no Needs you, no button that asks the person to do the bot's job.
        <div data-prepush-fixing className="mt-3 flex flex-col gap-2.5">
          <p role="status" className="flex min-w-0 items-start gap-2 text-meta text-zinc-300">
            <Led s="run" className="dv-led-still mt-[5px] shrink-0" />
            <span className="min-w-0 [overflow-wrap:anywhere]">
              <strong data-fixing-line className="font-semibold text-zinc-100">
                {fixingLine(card, bot)}
              </strong>
              <span className="block text-zinc-400">{footer(card, bot)}</span>
            </span>
          </p>
          <div className="pl-[18px]">
            <FindingLines card={card} bot={bot} stuck={false} />
          </div>
          {onOverride && (
            <div data-prepush-actions className="flex flex-col sm:flex-row sm:justify-end">
              {anyway(QUIET)}
            </div>
          )}
        </div>
      )}

      {!couldnt && !form && phase === 'P7' && (
        <div className="mt-3 flex flex-col gap-2.5">
          <p role="status" className="flex min-w-0 items-start gap-2 text-meta text-zinc-300">
            <Led s={card.fixing === true ? 'run' : 'off'} className="dv-led-still mt-[5px] shrink-0" />
            <span className="min-w-0 [overflow-wrap:anywhere]">{footer(card, bot)}</span>
          </p>
          {onOverride && (
            <div data-prepush-actions className="flex flex-col sm:flex-row sm:justify-end">
              {anyway(QUIET)}
            </div>
          )}
        </div>
      )}

      {!couldnt && !form && phase === 'P4' && (
        // Only after kwant handed the push off: one line per stuck finding (what the bot answered, what the reviewer
        // said). No "try again": the person writes to the bot, or uses the quiet override.
        <div data-needs-you role={announceP4 ? 'alert' : undefined} className="mt-3 rounded-xl border border-warn/40 bg-warn/[.06] p-3">
          <p className="text-meta text-zinc-200">
            <strong className="font-semibold text-warn">{needsYouLead(card, bot)}</strong> {footer(card, bot)}
          </p>
          <div className="mt-2">
            <FindingLines card={card} bot={bot} stuck only="open" />
          </div>
          {onOverride && (
            <div data-prepush-actions className="mt-2.5 flex flex-col sm:flex-row sm:justify-end">
              {anyway(QUIET)}
            </div>
          )}
        </div>
      )}
      {!couldnt && !form && phase === 'P4' && settledAnswers(card).length > 0 && (
        <div data-answered-after className="mt-3 pl-[18px]">
          <FindingLines card={card} bot={bot} stuck={false} only="settled" />
        </div>
      )}

      {form && (
        <form
          data-override-form
          className="mt-3 rounded-xl border border-warn/40 bg-warn/[.06] p-3"
          onSubmit={(e) => {
            e.preventDefault();
            if (ok) void run();
          }}
        >
          <p className="text-ui font-semibold text-zinc-100">Push anyway?</p>
          <p className="mt-1 text-meta text-zinc-300">Say why. Your reason is saved on this card, so anyone who looks at this push later sees it.</p>
          <label htmlFor={`${hintId}-r`} className="mt-2.5 block text-meta font-medium text-zinc-200">
            Your reason
          </label>
          <textarea
            id={`${hintId}-r`}
            ref={area}
            required
            rows={3}
            maxLength={MAX_REASON}
            value={reason}
            aria-describedby={hintId}
            placeholder="e.g. the key is a revoked test key"
            onChange={(e) => setReason(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation();
                cancelForm();
              }
            }}
            className="mt-1 block w-full resize-y rounded-lg border border-hairline-strong bg-zinc-950/60 px-2.5 py-2 text-body text-zinc-100 placeholder:text-zinc-500 outline-none focus-visible:ring-2 focus-visible:ring-sky-400 sm:text-ui"
          />
          <p id={hintId} className="mt-1 text-meta leading-[15px] text-zinc-400">
            Needed, at least {MIN_REASON} characters. This push only; next time the checks run again.
          </p>
          <div data-prepush-actions className="mt-2.5 flex flex-col gap-2 sm:flex-row">
            <button type="submit" className={AMBER} disabled={!ok || busy !== null}>
              {busy === 'override' ? 'Letting it go…' : 'Push anyway'}
            </button>
            <button type="button" className={PLAIN} disabled={busy !== null} onClick={cancelForm}>
              Cancel
            </button>
          </div>
        </form>
      )}

      {phase === 'P6' && (
        <div className="mt-3 text-meta text-zinc-300">
          <p>{story ? story.lead : overriddenLine(card, bot)}</p>
          {story && <StoryLine story={story} card={card} bot={bot} onOpenCard={onOpenCard} onOpenApproval={onOpenApproval} />}
          {card.override?.reason && (
            <blockquote className="mt-1.5 border-l-2 border-zinc-600 pl-2 italic text-zinc-300 [overflow-wrap:anywhere]">
              <span className="sr-only">Your reason: </span>
              {card.override.reason}
            </blockquote>
          )}
        </div>
      )}

      {errorLine('mt-2')}
    </article>
  );
};
