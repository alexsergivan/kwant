// browser-outage-self-heals BR-01/BR-06 (Pixel, Dec 7 2026): the one calm block for "the bot browser stopped answering".
// The bot's creature (design asks 36 px; the kit's avatar tiles are 24/32/48/96, so 32), a 14 px gap, then the shared Message block in tone warn (role=status, Clock, no action).
import React, { useEffect, useState } from 'react';
import { Message } from './Message';
import { ModernAvatar } from './ModernAvatar';
import type { OutageCopy } from '../browserOutage';

/** The fade when the browser is back (design: 140 ms, opacity; reduced motion: none). */
export const OUTAGE_FADE_MS = 140;

/** The kit's nearest avatar tile to the design's 36 px (tokens.json > avatar.sizes); the real token wins. */
export const OUTAGE_AVATAR_PX = 32;

export const BrowserOutageBlock: React.FC<{
  /** Whose creature shows above the block. */
  bot: string | null | undefined;
  copy: OutageCopy;
  /** The panel shows the creature; the phone's full-screen bar already names the bot, so it can leave it out. */
  avatar?: boolean;
  leaving?: boolean;
  className?: string;
}> = ({ bot, copy, avatar = true, leaving = false, className }) => (
  <div
    data-browser-outage=""
    className={`flex flex-col items-center w-full transition-opacity duration-[140ms] motion-reduce:transition-none ${leaving ? 'opacity-0' : 'opacity-100'}${className ? ` ${className}` : ''}`}
  >
    {avatar && bot && (
      <div className="mb-[14px]" data-outage-avatar="">
        <ModernAvatar role={bot} name={bot} size={OUTAGE_AVATAR_PX} modelBadge={false} />
      </div>
    )}
    <Message tone="warn" problem="browser-outage" head={copy.head} why={copy.why} details={copy.details} className="w-full max-w-[380px] text-left" />
  </div>
);

/** Keeps the block on screen for the fade after `show` goes false. */
export function useOutageFade(show: boolean): { mounted: boolean; leaving: boolean } {
  const [mounted, setMounted] = useState(show);
  useEffect(() => {
    if (show) {
      setMounted(true);
      return;
    }
    const reduce = typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (reduce) {
      setMounted(false);
      return;
    }
    const t = window.setTimeout(() => setMounted(false), OUTAGE_FADE_MS);
    return () => window.clearTimeout(t);
  }, [show]);
  return { mounted: show || mounted, leaving: !show && mounted };
}
