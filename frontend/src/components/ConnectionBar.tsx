import React from 'react';
import { Clock, Wifi, WifiOff } from 'lucide-react';
import type { ConnectionState } from '../connection';

const WORDS = {
  offline: 'Offline · reconnecting…',
  waiting: 'Replies show a few seconds late',
  back: 'Back online',
};

/**
 * #1815: the one quiet line that says the live connection to kwant is lost, and that it came back. Not red and no
 * button: the browser reconnects by itself and nothing is lost (Send waits and keeps the text). It floats so it never
 * moves the page, and lets clicks through: on a phone just under the header (IdeaDropToast's offset, clear of the
 * back chevron, avatar and chat name), on desktop centred on the 55 px header row, both below the safe area.
 * In a chat (`chat`) it sits under the header at every width, because the header holds the bot's name and title.
 * The live region is always in the page, so a screen reader hears "Offline, reconnecting" and "Back online" once each.
 * `waiting`: kwant answers and Send works, only the live connection is held back, so it never says "Offline". That can
 * last all day, so it goes behind dialogs.
 */
export const ConnectionBar: React.FC<{ state: ConnectionState; chat?: boolean }> = ({ state, chat = false }) => (
  <div
    role="status"
    aria-live="polite"
    data-connection={state}
    className={`pointer-events-none fixed inset-x-0 top-[calc(env(safe-area-inset-top)+4.25rem)] ${
      chat ? '' : 'sm:top-[calc(env(safe-area-inset-top)+0.875rem)]'
    } ${state === 'waiting' ? 'z-30' : 'z-[70]'} flex justify-center px-4`}
  >
    {state !== 'online' && (
      <span
        className={`kw-connection-bar flex max-w-full items-center gap-1.5 rounded-full border border-[var(--kw-hairline-strong)] bg-raised px-3 py-1 text-meta shadow-raised kw-live-in ${
          state === 'back' ? 'text-ink2' : 'text-muted'
        }`}
      >
        {state === 'back' ? (
          <Wifi size={13} aria-hidden="true" className="shrink-0 text-ok" />
        ) : state === 'waiting' ? (
          <Clock size={13} aria-hidden="true" className="shrink-0" />
        ) : (
          <WifiOff size={13} aria-hidden="true" className="shrink-0" />
        )}
        <span className="truncate">{WORDS[state]}</span>
      </span>
    )}
  </div>
);
