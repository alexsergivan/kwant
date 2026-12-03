// Dictation on kwant's own computer (Whisper): the offer in the mic's popover, where a phone asks for it
// too, and its card in Settings › This space › Apps & accounts.
import React, { useEffect, useReducer, useState } from 'react';
import { personFetch } from '../auth';
import { cachedAvailability, getAvailability, onDictationChange, refreshDictation } from '../dictation';
import { EngineInstall } from './EngineInstall';

const DOCS = 'https://github.com/alexsergivan/kwant/blob/main/docs/dictation.md#on-this-computer';

/** Install and Try again in the mic's popover look like the popover's own buttons (one primary there). */
const POPOVER_BTN =
  'kw-focus inline-flex items-center gap-1.5 min-h-8 px-3 text-[12.5px] rounded-[10px] bg-accent-gradient kw-hover-deepen text-white font-semibold motion-reduce:transition-none';

export const LocalDictationInstall: React.FC<{ phone?: boolean; popover?: boolean }> = ({ phone, popover }) => (
  <div data-local-dictation="" className={`mb-3 space-y-2 ${phone ? '[&_button]:min-h-11 [&_button]:px-3.5 [&_button]:text-[13px]' : ''}`}>
    <p className={`m-0 text-zinc-300 ${popover ? 'text-[13px] leading-[19px]' : 'text-[12px] leading-[18px]'}`}>
      {popover
        ? 'No key? Whisper is a small speech model you can install on the computer kwant runs on. It sends nothing to a cloud service and shows the words while you speak.'
        : 'Whisper is a small speech model you can install on the computer kwant runs on. It needs no key, sends nothing to a cloud service, and shows the words while you speak.'}
    </p>
    <EngineInstall
      item="dictation"
      name="Whisper"
      url={DOCS}
      needed
      onInstalled={refreshDictation}
      hideLead
      buttonClass={popover ? POPOVER_BTN : undefined}
      manualName="whisper.cpp"
      manualLead="kwant can’t install Whisper on its computer by itself."
      manualThen=", then open the mic again."
    />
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
