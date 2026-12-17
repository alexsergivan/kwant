import React from 'react';
import { Wifi, WifiOff } from 'lucide-react';
import type { ConnectionState } from '../connection';

/**
 * #1815: the one quiet line that says the live connection to kwant is lost, and that it came back. Not red and no
 * button: the browser reconnects by itself and nothing is lost (Send waits and keeps the text). It floats at the
 * top centre so it never moves the page, and lets clicks through. The live region is always in the page, so a
 * screen reader hears "Offline, reconnecting" and "Back online" once each.
 */
export const ConnectionBar: React.FC<{ state: ConnectionState }> = ({ state }) => (
  <div
    role="status"
    aria-live="polite"
    data-connection={state}
    className="pointer-events-none fixed inset-x-0 top-2 z-[70] flex justify-center px-4"
  >
    {state !== 'online' && (
      <span
        className={`kw-connection-bar flex max-w-full items-center gap-1.5 rounded-full border border-[var(--kw-hairline-strong)] bg-raised px-3 py-1 text-meta shadow-raised kw-live-in ${
          state === 'back' ? 'text-ink2' : 'text-muted'
        }`}
      >
        {state === 'back' ? (
          <Wifi size={13} aria-hidden="true" className="shrink-0 text-ok" />
        ) : (
          <WifiOff size={13} aria-hidden="true" className="shrink-0" />
        )}
        <span className="truncate">{state === 'back' ? 'Back online' : 'Offline · reconnecting…'}</span>
      </span>
    )}
  </div>
);
