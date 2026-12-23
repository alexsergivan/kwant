// away-p1b-move-ui: the small, always-loaded pieces of the move (Mira's p1-design §1 and §3). The dialog itself is
// MoveSpaceDialog.tsx, loaded only when it opens.

import React, { Suspense, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ExternalLink, Server } from 'lucide-react';
import { useEscapeLayer } from '../escape';
import {
  keepsWorkingLine,
  moveApi,
  moveDialog,
  movedAtLine,
  noteTime,
  serverForUrl,
  shouldReopen,
  type MoveServer,
} from '../spaceMove';
import type { Space } from '../spaces';
import { inDesktopApp } from '../externalLinks';
import type { Kwant } from './Sidebar';
import { lazyPreload } from '../lazyPreload';

// Only the desktop app draws the dialog, so the idle warm-up leaves its chunk alone in a browser.
const MoveSpaceDialog = lazyPreload('moveSpace', () => import('./MoveSpaceDialog'), { idle: () => inDesktopApp() });

/** The kit's pixel `server` icon (mockup-kit, 9×9), in currentColor so the caller's ink tints it. */
const SERVER_ROWS = ['#########', '#.......#', '#.##..#.#', '#########', '#.......#', '#.##..#.#', '#########', '....#....', '..#####..'];

export const PixelServer: React.FC<{ size: number; className?: string }> = ({ size, className = '' }) => (
  <svg viewBox="0 0 9 9" width={size} height={size} shapeRendering="crispEdges" aria-hidden="true" focusable="false" className={`shrink-0 ${className}`} data-pixel-server>
    {SERVER_ROWS.flatMap((row, y) => [...row].map((ch, x) => (ch === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} fill="currentColor" /> : null)))}
  </svg>
);

/** Opens an outside page: the desktop app turns it into the default browser; a browser gets a new tab. */
export function openOutside(url: string): void {
  window.open(url, '_blank', 'noopener,noreferrer');
}

// ---- The one-time tip under P0's "Ran late" row (RoutinesPanel History) ----

export const MoveTip: React.FC<{ space: { id: string; name: string }; routine: string; note: string; onNotNow: () => void }> = ({ space, routine, note, onNotNow }) => {
  const at = noteTime(note);
  return (
    <div role="note" aria-labelledby={`move-tip-${space.id}`} data-move-tip className="my-1 flex items-start gap-3.5 rounded-[14px] bg-accent-tint px-4 py-3.5 ring-1 ring-inset ring-hairline">
      <PixelServer size={36} className="text-accent-ink" />
      <div className="min-w-0 flex-1 space-y-1.5">
        <p id={`move-tip-${space.id}`} className="text-ui font-semibold text-ink">Keep this space running while your Mac is off</p>
        <p className="text-ui text-ink2">
          Your own kwant server can run {space.name}, so {routine} goes out{at ? ` at ${at}` : ' on time'} even with this Mac closed.
        </p>
        <div className="flex flex-wrap items-center gap-2 pt-1">
          <button type="button" className="kw-button kw-button-primary kw-button-sm" onClick={() => moveDialog.open({ spaceId: space.id, from: 'tip' })}>
            <Server size={14} aria-hidden="true" /> Keep it running on a server
          </button>
          <button type="button" className="kw-button kw-button-quiet kw-button-sm" onClick={onNotNow}>
            Not now
          </button>
        </div>
        <p className="text-meta text-muted">Shown once. It's always in the space menu.</p>
      </div>
    </div>
  );
};

// ---- Afterwards: the sidebar place line and its details ----

/** The servers this Mac signed in to (reachability for the ok dot and the chip), read once and shared. */
let serversOnce: Promise<MoveServer[]> | null = null;
export const resetMoveServers = () => {
  serversOnce = null;
};

export function useMoveServers(enabled: boolean): MoveServer[] | null {
  const [servers, setServers] = useState<MoveServer[] | null>(null);
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    serversOnce ??= moveApi.listServers().then(
      (s) => (Array.isArray(s) ? s : []),
      () => {
        serversOnce = null;
        return [];
      },
    );
    serversOnce.then((s) => live && setServers(s));
    return () => {
      live = false;
    };
  }, [enabled]);
  return servers;
}

/** "Runs on {server}" in the sidebar footer, in place of "{engine} · signed in", with its 320 px details. */
export const PlaceLine: React.FC<{ space: Space; servers: MoveServer[] | null }> = ({ space, servers }) => {
  const [open, setOpen] = useState(false);
  const moved = space.moved;
  if (!moved) return null;
  const { name, server } = serverForUrl(servers ?? [], moved.server_url);
  const reachable = !!server?.reachable;
  return (
    <div className="relative min-w-0 flex-1">
      <button
        type="button"
        data-place-line
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`${space.name} runs on ${name}. Open details`}
        onClick={() => setOpen((o) => !o)}
        className={`kw-move-line flex min-h-8 w-full min-w-0 items-center gap-2 rounded-lg pl-2.5 pr-2 text-meta transition-colors motion-reduce:transition-none hover:bg-raised ${open ? 'bg-raised text-ink2' : 'text-muted'}`}
      >
        <Server size={14} aria-hidden="true" className="shrink-0" />
        <span className="truncate">Runs on {name}</span>
        {reachable && <span aria-hidden="true" className="h-1.5 w-1.5 shrink-0 rounded-full bg-ok" />}
      </button>
      {open && <PlaceDetails space={space} name={name} server={server} onClose={() => setOpen(false)} />}
    </div>
  );
};

const PlaceDetails: React.FC<{ space: Space; name: string; server: MoveServer | null; onClose: () => void }> = ({ space, name, server, onClose }) => {
  const ref = useRef<HTMLDivElement>(null);
  useEscapeLayer(ref, true, onClose);
  useEffect(() => {
    const down = (e: MouseEvent) => {
      const t = e.target as Element;
      if (ref.current && !ref.current.contains(t) && !t.closest?.('[data-place-line]')) onClose();
    };
    window.addEventListener('mousedown', down);
    return () => window.removeEventListener('mousedown', down);
  }, [onClose]);
  const moved = space.moved!;
  const url = server?.url ?? moved.server_url;
  return (
    <div
      ref={ref}
      role="dialog"
      aria-label={`Where ${space.name} runs`}
      data-place-details
      className="kw-move-in absolute bottom-full left-0 z-50 mb-2 flex w-[320px] max-w-[calc(100vw-24px)] flex-col gap-2.5 rounded-[14px] bg-surface-overlay px-4 py-3.5 shadow-float ring-1 ring-inset ring-hairline"
    >
      <div className="flex items-center gap-2.5">
        <Server size={18} aria-hidden="true" className="shrink-0 text-accent-ink" />
        <span className="min-w-0 flex-1 truncate text-ui font-semibold text-ink">Runs on {name}</span>
        {server?.reachable && <span className="kw-chip kw-chip-ok">Reachable</span>}
      </div>
      <p className="text-meta text-muted">{keepsWorkingLine({ space: space.name, server: name })}</p>
      <dl className="text-meta">
        <div className="flex items-center gap-2.5 border-b border-hairline py-2">
          <dt className="flex-1 text-muted">Server</dt>
          <dd className="text-ink2">{server ? `${name}, kwant ${server.version}` : name}</dd>
        </div>
        <div className="flex items-center gap-2.5 py-2">
          <dt className="flex-1 text-muted">Moved</dt>
          <dd className="text-ink2">{movedAtLine(moved.moved_at)}</dd>
        </div>
      </dl>
      {/* "Move it back to this Mac" waits for P1c (the reverse move on the server). */}
      <button type="button" className="kw-button kw-button-quiet kw-button-edge kw-button-sm self-start" onClick={() => openOutside(url)}>
        <ExternalLink size={14} aria-hidden="true" /> Open {name} in a browser
      </button>
    </div>
  );
};

/** A moved space's composer, off: its paused copy here can't send (P1b). */
export const MovedComposer: React.FC<{ space: Space; servers: MoveServer[] | null }> = ({ space, servers }) => {
  const moved = space.moved;
  if (!moved) return null;
  const { name, server } = serverForUrl(servers ?? [], moved.server_url);
  const url = server?.url ?? moved.server_url;
  const placeholder = `${space.name} runs on ${name} now. Open it there to send.`;
  return (
    <div data-moved-composer className="px-3 pb-3 sm:px-4 sm:pb-4">
      <div className="kw-composer mx-auto flex max-w-4xl items-center gap-2 rounded-2xl border border-hairline bg-surface-raised px-3.5 py-2.5">
        {/* composer-label-and-move-wrap: two lines on phones, one from sm up (away-p1b-move-ui/design-check.md:267). */}
        <span className="min-w-0 flex-1 max-sm:line-clamp-2 sm:truncate text-ui text-ink2" aria-hidden="true">
          {placeholder}
        </span>
        <textarea className="sr-only" aria-label="Message" aria-disabled="true" readOnly placeholder={placeholder} value="" tabIndex={-1} />
        <button type="button" aria-disabled="true" aria-label="Send" className="grid h-9 w-9 shrink-0 cursor-not-allowed place-items-center rounded-xl bg-raised text-muted" onClick={(e) => e.preventDefault()}>
          <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <path d="m5 12 7-7 7 7" />
            <path d="M12 19V5" />
          </svg>
        </button>
      </div>
      <div className="mx-auto mt-2 flex max-w-4xl justify-end">
        <button type="button" className="kw-button kw-button-quiet kw-button-sm" onClick={() => openOutside(url)} data-moved-open>
          <ExternalLink size={14} aria-hidden="true" /> Open {name} in a browser
        </button>
      </div>
    </div>
  );
};

/** Phone, on the server: the card under the Spaces sheet's list for a space that came from a Mac. */
export const MovedInCard: React.FC<{ space: Space; server: string }> = ({ space, server }) => (
  <div data-moved-in-card className="mx-1 mt-3 flex flex-col gap-1.5 rounded-[14px] bg-raised px-3.5 py-3 ring-1 ring-inset ring-hairline">
    <div className="flex items-center gap-2">
      <Server size={16} aria-hidden="true" className="shrink-0 text-accent-ink" />
      <span className="min-w-0 flex-1 text-ui font-semibold text-ink">
        {space.name} runs on {server}
      </span>
    </div>
    <p className="text-meta text-muted">It keeps working while your Mac is off.</p>
  </div>
);

// ---- The app shell's host: opens the dialog from the menu or the tip, and brings it back for a move in flight ----

export const SpaceMoveHost: React.FC<{ space: Space | null; kwants: Kwant[]; onMoved: () => void }> = ({ space, kwants, onMoved }) => {
  const open = useSyncExternalStore(moveDialog.subscribe, moveDialog.get, () => null);
  const desktop = inDesktopApp();
  const spaceId = space?.id ?? null;
  const moved = !!space?.moved;
  useEffect(() => {
    if (!desktop || !spaceId || moved) return;
    let live = true;
    moveApi.status(spaceId).then(
      (s) => {
        if (live && shouldReopen(spaceId, s) && !moveDialog.get()) moveDialog.open({ spaceId, from: 'reopen' });
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [desktop, spaceId, moved]);
  if (!desktop || !open || !space || open.spaceId !== space.id) return null;
  return (
    <Suspense fallback={null}>
      <MoveSpaceDialog space={space} kwants={kwants} onClose={moveDialog.close} onMoved={onMoved} />
    </Suspense>
  );
};
