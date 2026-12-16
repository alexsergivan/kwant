import React from 'react';
import { Loader2, Wifi } from 'lucide-react';
import { useConnection } from '../connection';

/** #1815: a slim line at the top while kwant can't be reached, and "Back online" for a moment after. */
export const OfflineBar: React.FC = () => {
  const c = useConnection();
  return (
    <div role="status" aria-live="polite" data-connection={c}>
      {c === 'offline' && (
        <p className="flex items-center justify-center gap-1.5 px-3 py-1 text-meta bg-warn-soft/70 text-warn border-b border-warn/30">
          <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
          Offline · reconnecting…
        </p>
      )}
      {c === 'back' && (
        <p className="flex items-center justify-center gap-1.5 px-3 py-1 text-meta bg-ok/10 text-ok border-b border-ok/20">
          <Wifi size={12} aria-hidden="true" />
          Back online
        </p>
      )}
    </div>
  );
};
