import React, { useEffect, useRef, useState } from 'react';
import { ArrowUp, Check, CheckCheck, CheckCircle2, Clock, HelpCircle, Loader2, MinusCircle } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { BubbleFold } from './BubbleFold';
import { ViaTelegram } from './TelegramMarks';
import { ANSWER_MAX, Answer, AnswerOutcome, Question, QuestionMeta, answerLength, answerTextError, answeredLine, questionView } from '../questions';
import { whyYouText } from '../decideFirst';
import { offerButton, offerText } from '../standingYes';
import { StandingYesOnCard } from './StandingYesNote';
import { askedAgo } from '../waitingState';
import { longerAnswer } from '../questions';

export interface QuestionCardProps {
  meta: QuestionMeta;
  messageId: string;
  kwantName: string;
  kwantId?: string;
  /** Live record from `question_updated`, when known; wins over `meta`. */
  live?: Question | null;
  /** A turn is paused on this question right now (else an answer starts a new reply). */
  waiting: boolean;
  onAnswer: (questionId: string, answer: Answer) => Promise<AnswerOutcome>;
  onDismiss: (questionId: string) => Promise<string | void>;
  flash?: boolean;
}

/**
 * An agent's question in the chat: 2–5 one-tap choices plus a typed answer. Closed (answered or
 * dismissed) cards keep the answer and disable everything. Choices are a group: arrow keys move.
 */
export const QuestionCard: React.FC<QuestionCardProps> = ({ meta, messageId, kwantName, kwantId, live, waiting, onAnswer, onDismiss, flash }) => {
  const view = questionView(meta, live);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState<number | 'always' | 'text' | 'dismiss' | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Shown right away; the server's question_updated confirms it.
  const [sent, setSent] = useState<string | null>(null);
  // They asked something or wait: the server left the card open and the bot answers in the chat.
  const [passedOn, setPassedOn] = useState(false);
  const choiceRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const open = view.status === 'open' && sent === null;
  // "asked N min ago" on an open card: a quiet minute tick, no running timer (UX audit #2).
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!open || !live?.created_at) return;
    const id = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(id);
  }, [open, live?.created_at]);
  const ago = open ? askedAgo(live?.created_at, now) : null;
  const answer = view.answer ?? sent;
  const headingId = `q-${messageId}`;
  const line = answeredLine(answer, view.choices);
  const whole = longerAnswer(line.text, meta.saved_answer);
  const whyYou = whyYouText(view.why_you);
  const offer = open ? view.offer : null;
  const around = offer && offerText(offer);
  // Too long to send: the text stays whole in the box, the counter and the line say why Send is off.
  const length = answerLength(text);
  const over = open && length > ANSWER_MAX;
  const problem = error ?? (over ? answerTextError(text) : null);

  const submit = async (a: Answer) => {
    if (!open || busy !== null) return;
    if ('text' in a) {
      if (over) return; // its line is already on the card
      const invalid = answerTextError(a.text);
      if (invalid) {
        setError(invalid);
        return;
      }
    }
    setBusy('text' in a ? 'text' : a.always ? 'always' : a.choice);
    setError(null);
    const err = await onAnswer(meta.question_id, 'text' in a ? { text: a.text.trim() } : a);
    setBusy(null);
    if (typeof err === 'string') setError(err);
    else {
      // Their words are in the chat and the bot answers them there: the card waits on
      if (err?.stillOpen) setPassedOn(true);
      else setSent('text' in a ? a.text.trim() : view.choices[a.choice]);
      setText('');
    }
  };

  const dismiss = async () => {
    if (!open || busy !== null) return;
    setBusy('dismiss');
    setError(null);
    const err = await onDismiss(meta.question_id);
    setBusy(null);
    if (err) setError(err);
  };

  const onChoiceKey = (e: React.KeyboardEvent, i: number) => {
    const n = view.choices.length;
    const to = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? (i + 1) % n : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? (i - 1 + n) % n : e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : -1;
    if (to < 0) return;
    e.preventDefault();
    choiceRefs.current[to]?.focus();
  };

  const status =
    view.status === 'cancelled' ? (
      <span className="inline-flex items-center gap-1.5 text-zinc-400">
        <MinusCircle size={13} aria-hidden="true" /> Dismissed: {kwantName} was told you skipped it
      </span>
    ) : !open ? (
      // 14c: the card says what you answered, so the answer isn't drawn again as a "You" bubble.
      // Answered in Telegram (G4): the record also says where the decision came from.
      <span className="inline-flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 text-ok" data-answered-line="" data-answered-via={view.answered_via === 'telegram' ? 'telegram' : undefined}>
        <CheckCircle2 size={13} className="self-center shrink-0" aria-hidden="true" />
        <b className="font-semibold">{line.lead}</b>
        {line.text && !whole && <span className="min-w-0 text-ui text-zinc-100 whitespace-pre-wrap break-words" data-answer-text="">{line.text}</span>}
        {view.status === 'open' && <span className="text-zinc-400">sending…</span>}
        {view.answered_via === 'telegram' && (
          <>
            {!whole && <span aria-hidden="true">·</span>}
            <ViaTelegram />
          </>
        )}
      </span>
    ) : waiting ? (
      // Not on a phone: the working strip under the chat already says the bot waits, and says it once (spec C2).
      <span className="inline-flex items-center gap-1.5 text-warn max-md:hidden" data-question-waiting="">
        <Clock size={13} aria-hidden="true" /> {kwantName} is waiting for your answer. A message you send here answers it.
      </span>
    ) : passedOn ? (
      <span className="inline-flex items-center gap-1.5 text-zinc-400">
        <Clock size={13} className="shrink-0" aria-hidden="true" /> {kwantName} got your message and answers in the chat. The question is still open.
      </span>
    ) : live && !live.turn_id ? (
      // No reply ever waited on this one, so none stopped.
      <span className="inline-flex items-center gap-1.5 text-zinc-400">
        <Clock size={13} className="shrink-0" aria-hidden="true" /> This question stays open until you answer or skip it.
      </span>
    ) : (
      <span className="inline-flex items-center gap-1.5 text-zinc-400">
        <Clock size={13} aria-hidden="true" /> {kwantName} stopped waiting. Answer any time to pick it up in a new reply.
      </span>
    );

  return (
    <section
      data-message-id={messageId}
      data-question-card={open ? 'open' : 'closed'}
      aria-labelledby={headingId}
      className={`flex items-start gap-3.5 w-full max-w-5xl rounded-xl ${flash ? 'kw-flash' : ''}`}
    >
      <ModernAvatar role={kwantName} name={kwantName} size={34} kwantId={kwantId} modelBadge={false} />
      <div
        className={`flex-1 min-w-0 max-w-2xl rounded-2xl rounded-tl-sm border bg-zinc-900/60 shadow-sm ${
          open ? 'border-warn/60' : 'border-zinc-800'
        }`}
      >
        <div className="px-4 pt-3 pb-2 space-y-1">
          <span className="flex items-center gap-1.5 text-meta font-medium text-zinc-400">
            <HelpCircle size={12} className="text-warn" aria-hidden="true" />
            <span className="text-zinc-200">{kwantName}</span> asks
            {ago && (
              <span className="text-zinc-500" data-asked-ago="">
                {' · '}
                {ago}
              </span>
            )}
          </span>
          <h3 id={headingId} className="text-ui font-semibold text-zinc-100 whitespace-pre-wrap break-words leading-snug">
            {view.question}
          </h3>
          {view.asks_anyway ? (
            <p className="flex items-start gap-1.5 text-meta text-zinc-300" data-asks-anyway="">
              <CheckCheck size={13} className="mt-0.5 shrink-0 text-zinc-400" aria-hidden="true" />
              <span className="min-w-0 break-words">{view.asks_anyway}</span>
            </p>
          ) : (
            whyYou && <p className="text-meta text-zinc-400 break-words">Only you can answer: {whyYou}</p>
          )}
          {view.checked && <p className="text-meta text-zinc-500 break-words">Already tried: {view.checked}</p>}
        </div>

        <div role="group" aria-label="Choices" className="px-4 pb-2 flex flex-col sm:flex-row sm:flex-wrap gap-2">
          {view.choices.map((c, i) => {
            const chosen = !open && answer === c;
            return (
              <button
                key={i}
                ref={(el) => { choiceRefs.current[i] = el; }}
                type="button"
                disabled={!open || busy !== null}
                aria-pressed={chosen}
                onClick={() => submit({ choice: i })}
                onKeyDown={(e) => onChoiceKey(e, i)}
                className={`w-full sm:w-auto inline-flex items-center justify-center sm:justify-start gap-1.5 min-h-[48px] max-sm:!min-h-[48px] sm:min-h-[44px] px-3 py-1.5 rounded-xl text-body leading-[22px] sm:text-ui sm:leading-normal text-left border transition-colors break-words focus-visible:outline focus-visible:outline-2 focus-visible:outline-warn ${
                  chosen
                    ? 'bg-ok/15 border-ok/40 text-ok'
                    : open
                      ? 'bg-zinc-800/80 border-zinc-700 text-zinc-100 hover:bg-zinc-700 hover:border-zinc-600 active:scale-[0.98] disabled:opacity-60'
                      : 'bg-zinc-900 border-zinc-800 text-zinc-500'
                }`}
              >
                {busy === i ? (
                  <Loader2 size={13} className="shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                ) : chosen ? (
                  <Check size={13} className="shrink-0" aria-hidden="true" />
                ) : null}
                <span className="min-w-0">{c}</span>
              </button>
            );
          })}
        </div>

        {/* kwant's own choice, apart from the bot's: a quick tap on the usual place stays a plain yes. */}
        {offer && around && (
          <div className="mx-4 mb-3 pt-3 border-t border-zinc-800 space-y-1.5" data-standing-offer="">
            <div id={`${headingId}-offer`} className="space-y-1 text-meta leading-[18px] text-zinc-400 break-words">
              <p>
                {around.before}
                <span className="text-zinc-200">{offer.address}</span>
                {around.after}
              </p>
              <p>{around.limits}</p>
            </div>
            <button
              type="button"
              disabled={busy !== null}
              aria-describedby={`${headingId}-offer`}
              onClick={() => submit({ choice: offer.choice, always: true })}
              className="w-full sm:w-auto inline-flex items-center gap-2 min-h-[48px] max-sm:!min-h-[48px] sm:min-h-[44px] px-3 py-1.5 rounded-xl text-body leading-[22px] sm:text-ui sm:leading-normal text-left border border-zinc-700 text-zinc-200 hover:bg-zinc-800 active:scale-[0.98] disabled:opacity-60 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-warn"
            >
              {busy === 'always' ? (
                <Loader2 size={14} className="shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              ) : (
                <CheckCheck size={14} className="shrink-0 text-zinc-400" aria-hidden="true" />
              )}
              <span className="min-w-0 break-words">{offerButton(offer)}</span>
            </button>
          </div>
        )}

        {open ? (
          <form
            className="px-4 pb-2"
            onSubmit={(e) => {
              e.preventDefault();
              submit({ text });
            }}
          >
            <label htmlFor={`${headingId}-text`} className="sr-only">
              Your own answer
            </label>
            <div className="flex items-center sm:items-end gap-2 min-h-[44px] rounded-xl bg-zinc-950 border border-zinc-800 focus-within:border-warn/50 pl-1.5 sm:p-1.5">
              <textarea
                id={`${headingId}-text`}
                rows={1}
                value={text}
                aria-describedby={over ? `${headingId}-problem` : undefined}
                disabled={busy !== null}
                onChange={(e) => {
                  setText(e.target.value);
                  // An older error must not hide why this text can't go out.
                  if (answerLength(e.target.value) > ANSWER_MAX) setError(null);
                  e.target.style.height = 'auto';
                  e.target.style.height = `${Math.min(e.target.scrollHeight, 120)}px`;
                }}
                onKeyDown={(e) => {
                  // A key that belongs to a word being built (Japanese, Chinese, Korean); Safari's Enter carries only 229.
                  if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    submit({ text });
                  }
                }}
                placeholder="Your own answer…"
                className="flex-1 min-w-0 bg-transparent px-2 py-2.5 sm:py-1 text-body leading-6 sm:text-ui sm:leading-relaxed text-zinc-100 placeholder-zinc-500 placeholder:whitespace-nowrap placeholder:overflow-hidden placeholder:text-ellipsis focus:outline-none resize-none"
              />
              {over && (
                <span data-answer-counter="" aria-hidden="true" className="shrink-0 sm:h-7 inline-flex items-center px-1.5 text-meta tabular-nums whitespace-nowrap text-bad">
                  {length.toLocaleString('en-US')} / {ANSWER_MAX.toLocaleString('en-US')}
                </span>
              )}
              <button
                type="submit"
                disabled={!text.trim() || over || busy !== null}
                aria-label="Send answer"
                className="w-11 h-11 sm:w-7 sm:h-7 shrink-0 rounded-lg flex items-center justify-center bg-warn-soft text-warn hover:bg-warn/25 disabled:bg-zinc-800 disabled:text-zinc-500 focus-visible:outline focus-visible:outline-2 focus-visible:outline-warn"
              >
                {busy === 'text' ? <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <ArrowUp size={14} strokeWidth={2.4} aria-hidden="true" />}
              </button>
            </div>
          </form>
        ) : null}

        <div className={`px-4 ${open ? 'pb-1' : 'pb-3'} sm:pb-3 pt-0.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-meta`}>
          <p role="status" aria-live="polite" className="min-w-0">
            {status}
          </p>
          {/* Outside the status line, so opening the fold doesn't make a screen reader read the whole answer again. */}
          {whole && (
            <div className="basis-full min-w-0" data-answer-whole="">
              <BubbleFold>
                <p className="text-ui text-zinc-100 whitespace-pre-wrap break-words" data-answer-text="">{whole}</p>
              </BubbleFold>
            </div>
          )}
          {!open && view.standing && <StandingYesOnCard yes={view.standing} now={now} />}
          {open && (
            <button
              type="button"
              onClick={dismiss}
              disabled={busy !== null}
              className="ml-auto inline-flex items-center min-h-[44px] sm:min-h-0 px-2 -mr-2 sm:px-0 sm:mr-0 text-ui sm:text-meta text-muted sm:text-zinc-500 hover:text-zinc-300 underline-offset-2 hover:underline disabled:opacity-50 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-zinc-500"
            >
              {busy === 'dismiss' ? 'Skipping…' : 'Skip question'}
            </button>
          )}
          {problem && (
            <span id={`${headingId}-problem`} role="alert" className="basis-full text-bad">
              {problem}
            </span>
          )}
        </div>
      </div>
    </section>
  );
};
