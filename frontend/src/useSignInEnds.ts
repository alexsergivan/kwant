// sign-in-ends-soon: the rule in signInEnds.ts, worked out again when the day changes, a sign-in's time passes or the
// window comes back into view. It uses the dates already loaded: no call of its own.
import { useCallback, useEffect, useMemo, useState } from 'react';
import type { EngineInfo } from './engines';
import { useHosted } from './hosted';
import type { Profile } from './profiles';
import { NO_SIGN_IN_ENDS, nextSignInChange, readPutAway, savePutAway, signInEnds, type PutAway, type SignInEnds } from './signInEnds';

export function useSignInEnds(
  accounts: readonly Profile[] | null,
  engines: readonly EngineInfo[] | null,
  bots: Parameters<typeof signInEnds>[0]['bots'],
): SignInEnds & { putAway: (put: PutAway) => void } {
  const { hosted } = useHosted();
  const [now, setNow] = useState(() => Date.now());
  const [away, setAway] = useState(readPutAway);
  const dated = !hosted && !!accounts?.some((p) => p.sign_in_ends);

  useEffect(() => {
    if (!dated || !accounts) return;
    const look = () => {
      if (document.visibilityState !== 'hidden') setNow(Date.now());
    };
    look();
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
    };
  }, [dated, accounts]);

  useEffect(() => {
    if (!dated || !accounts) return;
    const t = window.setTimeout(() => setNow(Date.now()), Math.max(1000, nextSignInChange(accounts, now) - Date.now()));
    return () => window.clearTimeout(t);
  }, [dated, accounts, now]);

  const ends = useMemo(() => (dated && accounts ? signInEnds({ accounts, engines, bots, now, putAway: away }) : NO_SIGN_IN_ENDS), [dated, accounts, engines, bots, now, away]);
  const putAway = useCallback((put: PutAway) => {
    setAway((was) => {
      const next = { ...was, ...put };
      savePutAway(next);
      return next;
    });
  }, []);
  return { ...ends, putAway };
}
