// Dictation on kwant's own computer (Whisper): the offer in the mic's popover, where a phone asks for it
// too, and its card in Settings › This space › Apps & accounts.
import React, { useEffect, useReducer, useState } from 'react';
import { personFetch } from '../auth';
import { cachedAvailability, getAvailability, onDictationChange, refreshDictation } from '../dictation';
import { EngineInstall } from './EngineInstall';

const DOCS = 'https://github.com/alexsergivan/kwant/blob/main/docs/dictation.md#on-this-computer';

export const LocalDictationInstall: React.FC<{ phone?: boolean }> = ({ phone }) => (
  <div data-local-dictation="" className={`mb-3 space-y-1.5 ${phone ? '[&_button]:min-h-11 [&_button]:text-[13px]' : ''}`}>
    <p className="m-0 text-[12px] leading-[18px] text-zinc-300">
      Whisper is a small speech model for the computer kwant runs on: no key, nothing sent to a cloud service, and you see the words while you speak, on your phone too.
    </p>
    <EngineInstall item="dictation" name="Whisper" url={DOCS} needed onInstalled={refreshDictation} />
  </div>
);

export const LocalDictationSetting: React.FC<{ spaceId: string }> = ({ spaceId }) => {
  const [, changed] = useReducer((x: number) => x + 1, 0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => onDictationChange(changed), []);
  useEffect(() => void getAvailability(spaceId), [spaceId]);
  const now = cachedAvailability(spaceId);
  if (!now || now === 'error') return null;

  const remove = async () => {
    setBusy(true);
    setError(null);
    const r = await personFetch('/api/setup/dictation', { method: 'DELETE' }).catch(() => null);
    if (r?.ok) refreshDictation();
    else setError((await r?.json().catch(() => null))?.error ?? 'Couldn’t remove it.');
    setBusy(false);
  };

  return (
    <section aria-labelledby="kw-local-dictation" className="rounded-xl border border-zinc-800 bg-zinc-900/60 p-3 space-y-2">
      <h4 id="kw-local-dictation" className="m-0 text-xs font-medium text-zinc-200">
        Dictation
      </h4>
      {now.source === 'local' ? (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="m-0 text-[11px] text-zinc-400">The mic uses Whisper on the computer kwant runs on, in every space.</p>
          <button
            type="button"
            disabled={busy}
            onClick={() => void remove()}
            className="kw-focus px-2.5 py-1 min-h-[28px] rounded-md border border-zinc-700 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
          >
            Remove
          </button>
        </div>
      ) : (
        <LocalDictationInstall />
      )}
      {error && (
        <p role="alert" className="m-0 text-[11px] text-rose-300">
          {error}
        </p>
      )}
    </section>
  );
};
