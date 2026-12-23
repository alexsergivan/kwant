import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Check, CircleAlert, CircleCheck, CircleDashed, CircleX, Download, ExternalLink, Info, Laptop, Loader2, MousePointerClick, RefreshCw, RotateCcw } from 'lucide-react';
import {
  DOWNLOAD_EVERY_MS,
  FAILED_HEAD,
  GONE_HEAD,
  NO_BOT_LINE,
  Pane,
  RowChip,
  SCREEN_HINT,
  SCREEN_LABEL,
  ScreenAnswer,
  ScreenView,
  WATCH_EVERY_MS,
  WATCH_MS,
  allowedCount,
  bothAllowed,
  botsLine,
  checkScreen,
  downloadFigure,
  fetchScreen,
  openPane,
  permissionRows,
  rowView,
  saveScreen,
  screenNews,
} from '../screenControl';
import { COMPUTER_MODE_EVENT } from '../computerMode';
import { isLoopbackHost } from '../pwa';
import { playSfx } from '../audio/chiptune';
import { ComputerModeError } from './ComputerModeSwitch';
import { ModernAvatar } from './ModernAvatar';

export interface ScreenApi {
  /** Null while loading and on a server without screen control: draw nothing. */
  view: ScreenView | null;
  /** The value being saved, shown until the server answers. */
  pending: boolean | null;
  /** "Check again" or "Try again" is running. */
  checking: boolean;
  error: string | null;
  dismissError: () => void;
  set: (on: boolean) => void;
  check: () => void;
  open: (pane: Pane) => void;
}

/**
 * The screen switch and macOS permissions while `active` (Settings › General is open). The person's own presses
 * come first: background looks wait for them, and an answer that was overtaken is dropped.
 */
export function useScreenControl(active: boolean): ScreenApi {
  const [view, setView] = useState<ScreenView | null>(null);
  const [pending, setPending] = useState<boolean | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Set by an "Open System Settings" press: macOS is asked again until then.
  const [watchUntil, setWatchUntil] = useState(0);
  const viewRef = useRef(view);
  viewRef.current = view;
  const latest = useRef(0);
  const pressing = useRef(false);
  const looking = useRef(false);

  const look = useCallback(async (how: 'read' | 'check', now = false) => {
    if (!now && (pressing.current || looking.current)) return;
    const mine = ++latest.current;
    looking.current = true;
    const next = how === 'read' ? await fetchScreen() : await checkScreen().then((r) => (r.ok ? r.view : null));
    if (mine !== latest.current) return;
    looking.current = false;
    // An answer that didn't come leaves what is on screen; the first one that doesn't come leaves nothing.
    if (next) setView(next);
  }, []);

  const press = useCallback(
    async (ask: () => Promise<ScreenAnswer>, done: () => void) => {
      if (pressing.current) return;
      pressing.current = true;
      looking.current = false;
      const mine = ++latest.current;
      setError(null);
      playSfx('click');
      const r = await ask();
      if (mine !== latest.current) return;
      pressing.current = false;
      done();
      if (r.ok) setView(r.view);
      else {
        setError(r.error);
        void look('read', true);
      }
    },
    [look],
  );
  const set = useCallback(
    (on: boolean) => {
      if (pressing.current) return;
      setPending(on);
      void press(() => saveScreen(on), () => setPending(null));
    },
    [press],
  );
  const check = useCallback(() => {
    if (pressing.current) return;
    setChecking(true);
    // A helper that was removed is fetched by turning the switch on again; one that failed restarts with the check.
    const gone = viewRef.current?.helper.state === 'none';
    void press(gone ? () => saveScreen(true) : checkScreen, () => setChecking(false));
  }, [press]);
  const open = useCallback(async (pane: Pane) => {
    playSfx('click');
    setError(null);
    setWatchUntil(Date.now() + WATCH_MS);
    const failed = await openPane(pane);
    if (failed) setError(failed);
  }, []);

  useEffect(() => {
    if (!active) return;
    void look('read', true);
    // Local computer or VM mode: that alone decides whether the switch can be used.
    const onMode = () => {
      if (!pressing.current) void look('read', true);
    };
    window.addEventListener(COMPUTER_MODE_EVENT, onMode);
    return () => {
      window.removeEventListener(COMPUTER_MODE_EVENT, onMode);
      latest.current++;
      pressing.current = false;
      looking.current = false;
      setView(null);
      setPending(null);
      setChecking(false);
      setError(null);
      setWatchUntil(0);
    };
  }, [active, look]);

  // Coming back from System Settings: ask macOS again. Anything but a helper that's ready is only read, so a
  // failed download isn't started again behind the person's back.
  const askAgain = useCallback(() => {
    const v = viewRef.current;
    if (!v || document.visibilityState === 'hidden') return;
    void look(v.available && v.enabled && v.helper.state === 'ready' ? 'check' : 'read');
  }, [look]);
  useEffect(() => {
    if (!active) return;
    window.addEventListener('focus', askAgain);
    document.addEventListener('visibilitychange', askAgain);
    return () => {
      window.removeEventListener('focus', askAgain);
      document.removeEventListener('visibilitychange', askAgain);
    };
  }, [active, askAgain]);

  const watching = active && watchUntil > 0 && !!view?.available && view.enabled && !bothAllowed(view);
  useEffect(() => {
    if (!watching) return;
    const timer = window.setInterval(() => {
      if (Date.now() >= watchUntil) setWatchUntil(0);
      else askAgain();
    }, WATCH_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [watching, watchUntil, askAgain]);

  const downloading = active && !!view?.available && view.enabled && view.helper.state === 'downloading';
  useEffect(() => {
    if (!downloading) return;
    const timer = window.setInterval(() => void look('read'), DOWNLOAD_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [downloading, look]);

  const dismissError = useCallback(() => setError(null), []);
  return { view, pending, checking, error, dismissError, set, check, open };
}

const focusRing = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-500';
const spin = 'animate-spin motion-reduce:animate-none';
const quietLink = `inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-0 rounded text-meta font-medium text-sky-300 hover:text-sky-200 ${focusRing}`;
const actionButton = 'inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[32px] px-3 rounded-lg text-meta font-medium border';
const warnButton = `${actionButton} text-warn bg-zinc-950 border-warn/40 hover:bg-zinc-900 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-warn`;
const skyButton = `${actionButton} text-sky-300 bg-sky-500/10 border-sky-500/35 hover:bg-sky-500/20 ${focusRing}`;
const badButton = `${actionButton} text-bad bg-zinc-950 border-bad/40 hover:bg-zinc-900 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-bad`;

/** The bots' own pointer: a 9x9 pixel cursor (Mira's kit), drawn in currentColor. */
const CURSOR = ['#........', '##.......', '###......', '####.....', '#####....', '######...', '###......', '#..##....', '....##...'];
export const PixelCursor: React.FC<{ size?: number; className?: string }> = ({ size = 16, className }) => (
  <svg width={size} height={size} viewBox="0 0 9 9" shapeRendering="crispEdges" fill="currentColor" aria-hidden="true" focusable="false" className={className} data-px-cursor>
    {CURSOR.flatMap((row, y) => [...row].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} /> : null)))}
  </svg>
);

const TONE: Record<RowChip['tone'], string> = {
  isolated: 'border-ok/30 bg-ok/[.08] text-ok',
  neutral: 'border-zinc-800 bg-zinc-950/60 text-zinc-400',
  preparing: 'border-sky-500/35 bg-sky-500/10 text-sky-300',
  stopped: 'border-warn/35 bg-warn/10 text-warn',
};
const StatusChip: React.FC<{ chip: RowChip }> = ({ chip }) => (
  <span data-screen-chip={chip.tone} className={`inline-flex items-center gap-[5px] h-6 px-2 rounded-md border text-meta font-normal whitespace-nowrap ${TONE[chip.tone]}`}>
    {chip.tone === 'neutral' && <Loader2 size={12} className={spin} aria-hidden="true" />}
    {chip.tone === 'preparing' && <Download size={12} aria-hidden="true" />}
    {chip.tone === 'isolated' && <Check size={12} aria-hidden="true" />}
    {chip.label}
  </span>
);

/** True once `on` has lasted `ms`, so a quick answer never flashes "Checking…". */
function useLasting(on: boolean, ms: number): boolean {
  const [lasting, setLasting] = useState(false);
  useEffect(() => {
    if (!on) return;
    const timer = window.setTimeout(() => setLasting(true), ms);
    return () => {
      window.clearTimeout(timer);
      setLasting(false);
    };
  }, [on, ms]);
  return on && lasting;
}

const Getting: React.FC<{ helper: ScreenView['helper'] }> = ({ helper }) => {
  const figure = downloadFigure(helper);
  return (
    <div data-screen-status="getting" className="mt-2.5 ml-[23px] text-meta leading-[1.45]">
      <div className="flex items-baseline gap-3">
        <p className="flex-1 text-zinc-300">Getting the screen helper…</p>
        {figure && <span className="shrink-0 tabular-nums text-zinc-400">{figure}</span>}
      </div>
      {figure && helper.totalMb !== null && (
        <div
          role="progressbar"
          aria-label="Getting the screen helper"
          aria-valuemin={0}
          aria-valuemax={helper.totalMb}
          aria-valuenow={Math.min(helper.gotMb, helper.totalMb)}
          aria-valuetext={figure}
          className="mt-1.5 h-1 rounded-full bg-zinc-800 overflow-hidden"
        >
          <div
            className="h-full w-full origin-left bg-sky-500 transition-transform duration-200 ease-linear motion-reduce:transition-none"
            style={{ transform: `scaleX(${Math.min(1, helper.gotMb / helper.totalMb)})` }}
          />
        </div>
      )}
      <p className="mt-1.5 text-zinc-500">A small app from kwant that lets bots see and use the screen. Once only.</p>
    </div>
  );
};

const GRANT_LOOK = {
  missing: { Icon: CircleDashed, icon: 'text-zinc-500', word: 'text-zinc-400' },
  granted: { Icon: CircleCheck, icon: 'text-ok', word: 'text-ok' },
  denied: { Icon: CircleAlert, icon: 'text-warn', word: 'text-warn' },
};
// Only what changed fades in: the icon and the word are keyed by their state.
const fresh = 'motion-safe:[animation:kw-wa-in_150ms_ease-out]';

const PermissionsPanel: React.FC<{ api: ScreenApi; view: ScreenView; onThisMac: boolean }> = ({ api, view, onThisMac }) => (
  <section aria-label="Permissions this Mac needs" data-screen-permissions className="mt-3 sm:ml-[23px] rounded-[10px] border border-zinc-800 bg-sunken text-meta leading-[1.45]">
    <div className="flex items-center justify-between gap-3 px-3 py-1 sm:py-2.5 min-h-[44px] sm:min-h-0 border-b border-zinc-800">
      <p className="font-semibold text-zinc-200">macOS permissions · {allowedCount(view)} of 2</p>
      {onThisMac && (
        <button type="button" data-screen-check aria-disabled={api.checking || undefined} onClick={api.check} className={`shrink-0 ${quietLink} ${api.checking ? 'cursor-progress' : ''}`}>
          {api.checking ? <Loader2 size={13} className={spin} aria-hidden="true" /> : <RefreshCw size={13} aria-hidden="true" />}
          {api.checking ? 'Checking…' : 'Check again'}
        </button>
      )}
    </div>
    <ul className="divide-y divide-zinc-800">
      {permissionRows(view).map((row) => {
        const look = GRANT_LOOK[row.state];
        return (
          <li key={row.pane} data-permission={row.pane} data-state={row.state} className="grid grid-cols-[20px_minmax(0,1fr)] sm:grid-cols-[20px_minmax(0,1fr)_auto] items-start sm:items-center gap-x-2 gap-y-2 px-3 py-2.5">
            <look.Icon key={row.state} size={16} className={`mt-0.5 sm:mt-0 ${look.icon} ${fresh}`} aria-hidden="true" />
            <div className="min-w-0">
              <p className="flex flex-wrap items-baseline gap-x-2">
                <span className="font-medium text-zinc-100">{row.name}</span>
                <span key={row.state} className={`${look.word} ${fresh}`}>
                  {row.word}
                </span>
              </p>
              <p className="text-zinc-500">{row.about}</p>
            </div>
            {onThisMac && row.state !== 'granted' && (
              <button
                type="button"
                data-open-pane={row.pane}
                aria-label={`Open System Settings at ${row.name}`}
                onClick={() => api.open(row.pane)}
                className={`col-start-2 sm:col-start-3 justify-self-stretch sm:justify-self-end ${row.state === 'denied' ? warnButton : skyButton}`}
              >
                Open System Settings
                <ExternalLink size={13} aria-hidden="true" />
              </button>
            )}
          </li>
        );
      })}
    </ul>
    <div className="flex items-start gap-2 px-3 py-2.5 border-t border-zinc-800 text-zinc-400">
      {onThisMac ? <Info size={14} className="shrink-0 mt-[3px] text-zinc-500" aria-hidden="true" /> : <Laptop size={14} className="shrink-0 mt-[3px] text-zinc-500" aria-hidden="true" />}
      {onThisMac ? (
        <div className="min-w-0 space-y-1">
          <p>
            In System Settings › Privacy &amp; Security, turn on <strong className="font-semibold text-zinc-200">kwant</strong> in both lists. kwant checks again when you come back.
          </p>
          <p>The first time a bot looks, macOS asks once more. Choose Allow.</p>
        </div>
      ) : (
        <p className="min-w-0">Open kwant on your Mac to allow these.</p>
      )}
    </div>
  </section>
);

export interface ScreenBot {
  id: string;
  name: string;
  avatar_sprite: string;
}

/**
 * "Let bots see and use this Mac's screen" (screen-control-s4a): one switch in the Computer card, what it still
 * needs, and who can use it. Nothing is drawn until the server answers with a state.
 */
export const ScreenControlRow: React.FC<{ api: ScreenApi; bots?: ScreenBot[]; onOpenBots?: () => void }> = ({ api, bots = [], onOpenBots }) => {
  const { view, pending, error } = api;
  const switchRef = useRef<HTMLButtonElement>(null);

  // One live region for the whole row, always there, so the news is heard when the panel itself goes away.
  const prev = useRef(view);
  const [said, setSaid] = useState('');
  useEffect(() => {
    const news = screenNews(prev.current, view);
    prev.current = view;
    if (news) setSaid(news);
  }, [view]);

  // A button that did its job goes away ("Open System Settings" once allowed): focus stays in the row, on the switch.
  const held = useRef<Element | null>(null);
  useLayoutEffect(() => {
    if (!held.current || held.current.isConnected) return;
    held.current = null;
    if (!document.activeElement || document.activeElement === document.body) switchRef.current?.focus({ preventScroll: true });
  });

  const slow = useLasting(pending === true, 150);
  if (!view) return null;

  const row = rowView(view, pending);
  const busy = pending !== null;
  const who = botsLine(view.botsOn, bots);
  const showsLine = row.kind === 'vm' || row.kind === 'not_mac';
  const chip = row.kind === 'checking' && !slow ? null : row.chip;
  const gone = row.kind === 'gone';
  const failed = row.kind === 'failed' || gone;
  // Nothing failed when the helper was only removed, so its button says what it does.
  const RetryIcon = gone ? Download : RotateCcw;

  return (
    <div
      data-screen-control={row.kind}
      className="p-3 rounded-xl border border-zinc-800 bg-zinc-950/60"
      onFocusCapture={(e) => {
        held.current = e.target;
      }}
      onBlurCapture={(e) => {
        // Left for something else on the page; when only the window lost focus, the button keeps its place.
        if (document.hasFocus() && e.target.isConnected) held.current = null;
      }}
    >
      <div className="flex items-start gap-3">
        <div className="flex-1 min-w-0">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <p id="screen-control-label" className={`flex items-start gap-2 text-meta font-medium ${row.disabled ? 'text-zinc-500' : 'text-zinc-200'}`}>
              <MousePointerClick size={15} className={`shrink-0 mt-px ${row.disabled ? 'text-zinc-500' : 'text-sky-400'}`} aria-hidden="true" />
              {SCREEN_LABEL}
            </p>
            {chip && (
              <span id="screen-control-chip" className="max-sm:ml-[23px]">
                <StatusChip chip={chip} />
              </span>
            )}
          </div>
          <p id="screen-control-hint" className={`mt-1 pl-[23px] text-meta leading-[1.45] ${row.disabled ? 'text-zinc-500' : 'text-zinc-400'}`}>
            {SCREEN_HINT}
          </p>
        </div>
        <button
          ref={switchRef}
          type="button"
          role="switch"
          data-switch="screen-control"
          aria-checked={row.checked}
          aria-label={SCREEN_LABEL}
          aria-describedby={['screen-control-hint', chip && 'screen-control-chip', showsLine && 'screen-control-line'].filter(Boolean).join(' ')}
          aria-disabled={row.disabled || undefined}
          aria-busy={busy || undefined}
          onClick={() => {
            if (!row.disabled && !busy) api.set(!view.enabled);
          }}
          className={`group shrink-0 -m-3 p-3 rounded-full ${focusRing} ${row.disabled ? 'cursor-not-allowed' : busy ? 'cursor-progress' : ''}`}
        >
          <span className={`relative block w-9 h-5 rounded-full transition-colors motion-reduce:transition-none ${row.disabled ? 'bg-zinc-800' : row.checked ? 'bg-sky-600' : 'bg-zinc-700'}`}>
            <span
              className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full transition-transform duration-150 motion-reduce:transition-none ${row.disabled ? 'bg-zinc-600' : 'bg-white'} ${row.checked ? 'translate-x-4' : ''}`}
            />
          </span>
        </button>
      </div>
      <span className="sr-only" aria-live="polite" data-screen-live>
        {said}
      </span>

      {showsLine && (
        <p id="screen-control-line" data-screen-line className="mt-2 pl-[23px] text-meta leading-[1.45] text-warn/90">
          {row.line}
        </p>
      )}
      {row.kind === 'getting' && <Getting helper={view.helper} />}
      {failed && (
        <div role="alert" data-screen-status={row.kind} className="mt-2.5 sm:ml-[23px] flex flex-col sm:flex-row sm:items-center gap-2 px-2.5 py-2 rounded-lg border border-bad/30 bg-bad/10 text-meta leading-[1.45]">
          <div className="flex items-start gap-2 flex-1 min-w-0">
            <CircleX size={16} className="mt-0.5 shrink-0 text-bad" aria-hidden="true" />
            <div className="min-w-0">
              <p className="font-medium text-bad">{gone ? GONE_HEAD : FAILED_HEAD}</p>
              <p className="text-zinc-400">{row.line}</p>
            </div>
          </div>
          <button type="button" data-screen-retry aria-disabled={api.checking || undefined} onClick={api.check} className={`shrink-0 ${badButton} ${api.checking ? 'cursor-progress opacity-70' : ''}`}>
            {api.checking ? <Loader2 size={13} className={spin} aria-hidden="true" /> : <RetryIcon size={13} aria-hidden="true" />}
            {gone ? 'Get it again' : 'Try again'}
          </button>
        </div>
      )}
      {row.kind === 'needs' && <PermissionsPanel api={api} view={view} onThisMac={isLoopbackHost(window.location.hostname)} />}
      {row.kind === 'ready' && (
        <div data-screen-status="ready" className="mt-2.5 pl-[23px] space-y-1.5 text-meta leading-[1.45]">
          <p className="flex items-start gap-1.5 text-zinc-300">
            <CircleCheck size={14} className="shrink-0 mt-[3px] text-ok" aria-hidden="true" />
            {row.line}
          </p>
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-zinc-400">
            {!who && <PixelCursor size={16} className="shrink-0 text-sky-400" />}
            {who && who.shown.length > 0 && (
              <span className="shrink-0 flex -space-x-1" aria-hidden="true">
                {who.shown.map((b) => (
                  <ModernAvatar key={b.id} role={b.avatar_sprite} name={b.name} size={22} kwantId={b.id} modelBadge={false} />
                ))}
              </span>
            )}
            <span className="min-w-0 [overflow-wrap:anywhere]" data-screen-bots>
              {who ? who.text : NO_BOT_LINE}
            </span>
            {/* Bots of other spaces aren't on this space's Bots page. */}
            {who && who.shown.length > 0 && onOpenBots && (
              <button type="button" onClick={onOpenBots} className={`${quietLink} max-sm:-my-2.5`}>
                Change in each bot’s tools
              </button>
            )}
          </div>
        </div>
      )}
      {error && !showsLine && (
        <div className="mt-2.5 sm:ml-[23px]">
          <ComputerModeError error={error} onDismiss={api.dismissError} />
        </div>
      )}
    </div>
  );
};
