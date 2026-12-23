import type { KeyboardEvent } from 'react';

/**
 * True when the key belongs to a word still being built (Japanese, Chinese, Korean): Enter confirms it, Escape, Tab
 * and the arrows steer its word list. First line of a box's onKeyDown: `if (leaveToIme(e)) return;`.
 * Safari ends the word before it sends that Enter, so there `isComposing` is false and only keyCode 229 tells.
 * The key also stops here, so a panel around the box doesn't close on that Escape. The browser still gets it.
 */
export function leaveToIme(e: KeyboardEvent): boolean {
  if (!e.nativeEvent.isComposing && e.keyCode !== 229) return false;
  e.stopPropagation();
  return true;
}
