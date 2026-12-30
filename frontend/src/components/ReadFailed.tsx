import React from 'react';
import { RotateCcw } from 'lucide-react';

/** The line for a list that didn't load. Retry leaves with it, so `onRetry` first puts focus somewhere that stays. */
export const ReadFailed: React.FC<{ text: string; onRetry: (button: HTMLButtonElement) => void }> = ({ text, onRetry }) => (
  <p role="alert" className="flex items-center gap-2 min-h-[32px] text-meta text-bad">
    <span className="flex-1 min-w-0 break-words">{text}</span>
    <button
      type="button"
      onClick={(e) => onRetry(e.currentTarget)}
      className="inline-flex shrink-0 items-center gap-1 min-h-[24px] max-md:-my-1.5 text-zinc-300 underline underline-offset-2"
    >
      <RotateCcw size={11} aria-hidden="true" /> Retry
    </button>
  </p>
);
