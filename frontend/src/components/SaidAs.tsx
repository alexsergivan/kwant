import React from 'react';
import { formatToolDuration, spokenToolDuration } from '../toolCallsSummary';

/**
 * time-reads-one-way: the one way a time is drawn and said. The short text is on screen and hidden from screen
 * readers; its spoken twin ("1 minute 15 seconds") is in the DOM for them only. A visually hidden twin is read the
 * same by VoiceOver, NVDA, JAWS and TalkBack, where an aria-label on a plain span is often skipped.
 */
export const SaidAs: React.FC<{ shown: string; said: string }> = ({ shown, said }) =>
  shown === said ? (
    <>{shown}</>
  ) : (
    <>
      <span aria-hidden="true">{shown}</span>
      <span className="sr-only">{said}</span>
    </>
  );

/** A finished tool or step time: "1 m 15 s" on screen, "1 minute 15 seconds" to a screen reader. */
export const ToolTime: React.FC<{ ms: number }> = ({ ms }) => {
  const shown = formatToolDuration(ms);
  if (!shown) return null;
  return <SaidAs shown={shown} said={spokenToolDuration(ms) ?? shown} />;
};
