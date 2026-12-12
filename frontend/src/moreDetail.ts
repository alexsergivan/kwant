// new-look-composer C1: Settings › Appearance › "Show more detail" (A saved it; this is its one reader). With it off
// (the default) tool calls, reasoning and a reply's Details start collapsed; on, they start open. A disclosure the
// person opens or closes by hand keeps their choice. Same store as the setting: appearance.ts, no second copy.
import { useSyncExternalStore } from 'react';
import { APPEARANCE_KEY, onAppearance, readAppearance } from './appearance';

const subscribe = (l: () => void) => onAppearance(() => l());

// Every reply reads this on each render: parse the saved look only when its text changed.
let seen: string | null | undefined;
let more = false;

/** Whether the stream opens its disclosures by default, right now. */
export function moreDetailNow(): boolean {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(APPEARANCE_KEY);
  } catch {
    /* no storage: the default */
  }
  if (raw !== seen) {
    seen = raw;
    more = readAppearance().moreDetail;
  }
  return more;
}

/** The setting, kept current when it changes in Settings or in another tab. */
export function useMoreDetail(): boolean {
  return useSyncExternalStore(subscribe, moreDetailNow, () => false);
}
