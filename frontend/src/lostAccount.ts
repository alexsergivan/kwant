// signed-out-in-the-sidebar-too: which account to name when nothing can run because a sign-in or a key was refused.
// The sidebar's bottom line and the "Getting started" bar both ask here, so they never disagree.
import { canRunNow, type EngineInfo } from './engines';
import { clip } from './ideas';
import type { GaveUpAccount } from './interruptions';
import { cardOf, ENGINES, type Profile } from './profiles';

export interface LostAccount extends GaveUpAccount {
  /** The engine as the chat's card says it: "Claude", "Codex", or a Custom API account's own name. */
  engine: string;
}

/** Runs on a key: its own, or one saved on this computer (the server says "API key" as that sign-in's name). */
const onKey = (p: Profile): boolean => p.kind === 'api_key' || p.kind === 'custom_api' || (p.kind === 'system' && p.account_label === 'API key');

/**
 * The server's rule for the chat's card (`lost_sign_in`, src/server/profile_turn.rs), as far as the app has the data:
 * an account that is on, whose last turn was refused, and whose engine is neither off nor uninstalled. The server names
 * the newest refusal; the app isn't told when each one was, so of several it takes the server's next order, priority.
 * null while something can run, while that is still being checked, and when no account was lost.
 */
export function lostAccount(profiles: readonly Profile[] | null | undefined, engines: EngineInfo[] | null | undefined): LostAccount | null {
  if (canRunNow(engines) !== false) return null;
  const lost = (profiles ?? [])
    .filter((p) => p.enabled && p.last_error === 'auth')
    .filter((p) => {
      const e = engines?.find((x) => x.id === cardOf(p.kind === 'system' && onKey(p) ? { ...p, kind: 'api_key' } : p));
      // An API engine without a working key reads "not installed" too: a new key fixes that, so it still counts.
      return !!e && e.enabled !== false && e.status !== 'disabled' && !(e.kind === 'cli' && e.status === 'not_installed');
    })
    .sort((a, b) => a.priority - b.priority || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))[0];
  if (!lost) return null;
  const engine = lost.engine === 'custom' ? lost.name : (ENGINES.find((e) => e.id === lost.engine)?.label ?? lost.name).replace(/ \(.*\)$/, '');
  return { profileId: lost.id, name: lost.name, engine, fix: onKey(lost) ? 'update_key' : 'sign_in' };
}

/** The longest name the line shows: a Custom API account can be called anything, and the words after it must stay. */
const shortName = (name: string): string => clip(name, 24);

/** The first half of the sidebar's line for it; the card's own button (`fixAccountLabel`) is the second. */
export const lostAccountWhat = (a: LostAccount): string =>
  a.fix === 'sign_in' ? `${shortName(a.engine)} is signed out` : `${shortName(a.engine)}'s key no longer works`;
