// kg6b guide-answer-pieces (Iris): Pip's answer in chat, per Mira's design.md A.4 (a03, a08), A.5 (the
// Show me button only) and A.7 (a06). The pieces under the reply's words come from the turn's kwant_help
// result (guideAnswer.ts): the path as chips, the manual page it came from, Show me, or the not-sure block.
// Plain text only, never HTML from data; no number is made up here.
import React from 'react';
import { ArrowRight, BookOpen, CircleHelp, ExternalLink, MousePointerClick } from 'lucide-react';
import { pathWords, saysLine, showMeTip, type GuideAnswer, type ShowMeTarget } from '../guideAnswer';
import { isScreenOnly, screenOnlyTip, showMe } from '../guide';

/** "kwant guide" next to Pip's name on each of its messages. */
export const GuideTag: React.FC = () => (
  <span
    className="shrink-0 inline-flex items-center rounded-md border border-sky-500/60 px-1.5 text-[11px] leading-[18px] font-semibold text-sky-200"
    data-guide-tag=""
  >
    kwant guide
  </span>
);

/**
 * The routing line above a #general reply the router sent to Pip (basis "guide"): part of the message's text
 * for a screen reader, 12 px muted. Its words are routeReasonText's fixed line for "guide".
 */
export const GuideRouteLine: React.FC<{ line: string }> = ({ line }) => (
  <p className="flex items-start gap-1.5 mb-1 text-xs leading-[18px] text-zinc-400" data-guide-route="">
    <CircleHelp size={14} aria-hidden="true" className="mt-0.5 shrink-0 text-sky-300" />
    <span>{line}</span>
  </p>
);

/** Settings › All spaces › Bots, as one chip group; the screen reader hears the path as words. */
export const PathChips: React.FC<{ path: readonly string[] }> = ({ path }) =>
  path.length ? (
    <span
      role="group"
      aria-label={`Where: ${pathWords(path)}`}
      className="inline-flex max-w-full flex-wrap items-center gap-x-1 gap-y-0.5 rounded-lg border border-hairline-strong bg-surface-raised px-2 py-0.5 text-[13px] leading-5 font-medium text-zinc-100"
      data-guide-path=""
    >
      {path.map((p, i) => (
        <React.Fragment key={i}>
          {i > 0 && (
            <span aria-hidden="true" className="text-zinc-400">
              ›
            </span>
          )}
          <span className="break-words">{p}</span>
        </React.Fragment>
      ))}
    </span>
  ) : null;

const LINK =
  'inline-flex items-center gap-0.5 rounded-sm font-semibold text-sky-300 hover:text-sky-200 underline-offset-2 hover:underline kw-hit focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300';

/** "From the kwant 0.10.1 manual · Pocket apps ↗": the one page the answer used. */
const SourceLine: React.FC<{ title: string; url: string | null; version: string | null }> = ({ title, url, version }) => (
  <p className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs leading-5 text-zinc-400" data-guide-source="">
    <BookOpen size={14} aria-hidden="true" className="shrink-0" />
    <span>{version ? `From the kwant ${version} manual` : 'From the kwant manual'}</span>
    <span aria-hidden="true">·</span>
    {url ? (
      <a href={url} target="_blank" rel="noopener noreferrer" className={LINK}>
        {title}
        <ExternalLink size={12} aria-hidden="true" />
        <span className="sr-only"> (opens in a new tab)</span>
      </a>
    ) : (
      <span className="font-semibold text-zinc-300">{title}</span>
    )}
  </p>
);

/**
 * Show me: Pixel's spotlight (kg5, ../guide) goes to the screen, rings the control and, when it can't find it, says
 * where it is in the path's own words. The tip is one sentence made of the answer's path (real UI labels).
 * A manual entry with a screen but no control gets "Take me there" instead: kg5 opens the screen with no ring and
 * says "You're in {last label}." (A.5 screen only), so it never waits and reports a miss it was never asked to find.
 */
export const ShowMeButton: React.FC<{ target: ShowMeTarget; path: readonly string[] }> = ({ target, path }) => {
  const screenOnly = isScreenOnly(target);
  const Icon = screenOnly ? ArrowRight : MousePointerClick;
  return (
    <button
      type="button"
      onClick={() =>
        showMe([{ ...target, tip: screenOnly ? screenOnlyTip([...path]) : showMeTip(path), path: [...path] }])
      }
      className="inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-8 rounded-xl border border-sky-500/60 bg-sky-950/60 px-3.5 text-[13px] font-semibold text-zinc-50 hover:bg-sky-900/60 hover:border-sky-400/70 active:translate-y-px motion-reduce:active:translate-y-0 transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300"
      data-guide-show-me={screenOnly ? 'screen' : ''}
    >
      <Icon size={15} aria-hidden="true" className="text-sky-200" />
      {screenOnly ? 'Take me there' : 'Show me'}
    </button>
  );
};

/** Under a found answer: the path, the source line, then Show me (A.4, in that order). */
const Found: React.FC<{ a: Extract<GuideAnswer, { kind: 'found' }> }> = ({ a }) => (
  <div className="mt-2 flex flex-col items-start gap-2 min-w-0 max-w-full" data-guide-answer="found">
    {a.path.length > 0 && (
      <p className="flex flex-wrap items-center gap-1.5 text-[13px] leading-5 text-zinc-400">
        <span>Where:</span>
        <PathChips path={a.path} />
      </p>
    )}
    {a.source && <SourceLine {...a.source} />}
    {a.showMe && <ShowMeButton target={a.showMe} path={a.path} />}
  </div>
);

/**
 * Not sure (A.7): the reply's own words sit in the left-ruled block (ChatView); the server's line is added word
 * for word only when the reply left it out, so the honest "I won't guess" is always there and never twice. Then
 * the closest page. Nothing here ever names a step or a path the manual didn't give.
 */
const NotSure: React.FC<{ a: Extract<GuideAnswer, { kind: 'notsure' }>; said: boolean }> = ({ a, said }) => (
  <div className="mt-2 flex flex-col items-start gap-2 min-w-0 max-w-full" data-guide-answer="notsure">
    {!said && (
      <div className="border-l-2 border-hairline-strong pl-3 text-sm leading-6 text-zinc-200" data-guide-say="">
        <p>{a.say}</p>
        {a.closest && (
          <p className="mt-1">
            The closest page is <b className="font-semibold text-zinc-50">{a.closest.title}</b>.
          </p>
        )}
      </div>
    )}
    {a.closest && a.closest.path.length > 0 && (
      <p className="flex flex-wrap items-center gap-1.5 text-[13px] leading-5 text-zinc-400">
        <span>Where:</span>
        <PathChips path={a.closest.path} />
      </p>
    )}
    {a.closest?.url && (
      <a
        href={a.closest.url}
        target="_blank"
        rel="noopener noreferrer"
        className="inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-8 max-w-full rounded-xl border border-hairline-strong bg-surface-raised px-3.5 text-[13px] font-semibold text-zinc-50 hover:bg-surface-overlay hover:border-sky-500/60 active:translate-y-px motion-reduce:active:translate-y-0 transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300"
        data-guide-closest=""
      >
        <BookOpen size={15} aria-hidden="true" className="shrink-0" />
        <span className="min-w-0 break-words">Open {a.closest.title}</span>
        <ExternalLink size={12} aria-hidden="true" className="shrink-0" />
        <span className="sr-only"> (opens in a new tab)</span>
      </a>
    )}
  </div>
);

/** The pieces under Pip's words for one answer. `replyText` is what the reply already says. */
export const GuideAnswerPieces: React.FC<{ answer: GuideAnswer; replyText: string }> = ({ answer, replyText }) =>
  answer.kind === 'found' ? <Found a={answer} /> : <NotSure a={answer} said={saysLine(replyText, answer.say)} />;
