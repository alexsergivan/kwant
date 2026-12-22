import React, { useState } from 'react';
import { Archive, ArchiveRestore, Loader2 } from 'lucide-react';
import { ARCHIVED_LINE, restoreNote } from '../channels';

/**
 * archived-channel-quiet: what an archived channel shows where the composer was. One line and Restore;
 * `onRestore` answers with the plain line to show when it didn't work.
 */
export const ArchivedBar: React.FC<{ paused?: number | null; onRestore: () => Promise<string | void> }> = ({ paused, onRestore }) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const note = restoreNote(paused);
  const restore = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      setError((await onRestore()) ?? null);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section data-archived-bar aria-label="Archived channel">
      <div className="mx-auto flex max-w-chat items-center gap-3 rounded-2xl border border-hairline bg-surface-raised px-3.5 py-2.5">
        <Archive size={18} aria-hidden="true" className="shrink-0 text-muted max-sm:hidden" />
        <div className="min-w-0 flex-1">
          <p className="text-ui text-ink2">{ARCHIVED_LINE}</p>
          {note && <p className="text-meta text-muted">{note}</p>}
          {error && (
            <p role="alert" className="text-meta text-bad">
              {error}
            </p>
          )}
        </div>
        {/* aria-disabled, not disabled: the button keeps keyboard focus while it works */}
        <button type="button" data-archived-restore aria-disabled={busy || undefined} onClick={() => void restore()} className="kw-button kw-button-quiet kw-button-edge kw-button-sm shrink-0 max-sm:min-h-11">
          {busy ? <Loader2 size={14} aria-hidden="true" className="animate-spin motion-reduce:animate-none" /> : <ArchiveRestore size={14} aria-hidden="true" />}
          {busy ? 'Restoring…' : 'Restore'}
        </button>
      </div>
    </section>
  );
};

/** A question, choice or approval nobody answered before the channel was archived: its words, with nothing to press. */
export const ArchivedAsk: React.FC<{ messageId: string; from: string; text: string; flash: boolean }> = ({ messageId, from, text, flash }) => (
  <div data-message-id={messageId} data-archived-ask="" role="note" className={`w-full max-w-5xl rounded-xl border border-hairline px-4 py-3 ${flash ? 'kw-flash' : ''}`}>
    <p className="text-meta text-muted">{from} · Closed when the channel was archived</p>
    {text && <p className="mt-1 whitespace-pre-wrap break-words text-ui text-ink2">{text}</p>}
  </div>
);
