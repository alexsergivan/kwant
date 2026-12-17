import React, { useCallback, useEffect, useReducer, useRef, useState } from 'react';
import { AlertTriangle, AppWindow, Box, Check, Copy, Laptop, Loader2, PanelRight, X } from 'lucide-react';
import { playSfx } from '../audio/chiptune';
import {
  COMPUTER_MODE_EVENT,
  LOCAL_BROWSER_NOTE,
  ComputerMode,
  ComputerSettings,
  SwitchState,
  computerModes,
  fetchComputerSettings,
  initialSwitchState,
  modeLabel,
  otherMode,
  saveComputerMode,
  saveIsolateClaude,
  saveLocalWindow,
  showsLocalWindow,
  shownMode,
  splitReason,
  stuckOnUnavailable,
  switchReducer,
  unavailableReason,
} from '../computerMode';
import { pollInterval } from '../claudeVm';

export interface ComputerModeApi {
  state: SwitchState;
  /** Saves at once; on failure the control goes back and `state.error` says why. */
  select: (mode: ComputerMode) => void;
  dismissError: () => void;
  /** Local mode: opens the bots' Chrome as a window, or brings it back into the app. */
  setWindow: (visible: boolean, untilSignedIn?: boolean) => void;
  /** True while a window switch restarts Chrome. */
  windowPending: boolean;
  /** "Run Claude inside the VM": saves at once; on failure the switch goes back and `isoError` says why. */
  setIsolateClaude?: (on: boolean) => void;
  /** The value being saved, shown until the server answers. */
  isoPending?: boolean | null;
  isoError?: string | null;
  dismissIsoError?: () => void;
  /** Reads the setting again ("Check again"). */
  refresh?: () => Promise<void>;
}

/** Loads the setting while `enabled`, and follows switches made elsewhere in this tab. */
export function useComputerMode(enabled: boolean): ComputerModeApi {
  const [state, dispatch] = useReducer(switchReducer, initialSwitchState);
  const stateRef = useRef(state);
  stateRef.current = state;

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    fetchComputerSettings()
      .then((s) => alive && s && dispatch({ type: 'loaded', settings: s }))
      .catch(() => {});
    const onSwitched = (e: Event) => dispatch({ type: 'loaded', settings: (e as CustomEvent<ComputerSettings>).detail });
    window.addEventListener(COMPUTER_MODE_EVENT, onSwitched);
    return () => {
      alive = false;
      window.removeEventListener(COMPUTER_MODE_EVENT, onSwitched);
    };
  }, [enabled]);

  const select = useCallback((mode: ComputerMode) => {
    const { settings, pending } = stateRef.current;
    if (!settings || pending || mode === settings.mode) return;
    playSfx('click');
    dispatch({ type: 'start', mode });
    saveComputerMode(mode).then((r) => {
      if (r.ok) {
        dispatch({ type: 'saved', settings: r.settings });
        window.dispatchEvent(new CustomEvent(COMPUTER_MODE_EVENT, { detail: r.settings }));
      } else {
        dispatch({ type: 'failed', error: r.error });
      }
    });
  }, []);

  const [windowPending, setWindowPending] = useState(false);
  const setWindow = useCallback((visible: boolean, untilSignedIn = false) => {
    if (stateRef.current.pending) return;
    playSfx('click');
    setWindowPending(true);
    saveLocalWindow(visible, untilSignedIn).then((r) => {
      setWindowPending(false);
      if (r.ok) {
        dispatch({ type: 'saved', settings: r.settings });
        window.dispatchEvent(new CustomEvent(COMPUTER_MODE_EVENT, { detail: r.settings }));
      } else {
        dispatch({ type: 'failed', error: r.error });
      }
    });
  }, []);

  // Closing the window puts the browser back in the app on the server; notice that.
  const windowOpen = enabled && showsLocalWindow(state.settings);
  useEffect(() => {
    if (!windowOpen) return;
    const timer = window.setInterval(() => {
      fetchComputerSettings()
        .then((s) => s && dispatch({ type: 'loaded', settings: s }))
        .catch(() => {});
    }, 5000);
    return () => window.clearInterval(timer);
  }, [windowOpen]);

  const refresh = useCallback(async () => {
    const s = await fetchComputerSettings().catch(() => null);
    if (s) dispatch({ type: 'loaded', settings: s });
  }, []);

  const [isoPending, setIsoPending] = useState<boolean | null>(null);
  const [isoError, setIsoError] = useState<string | null>(null);
  const isoLock = useRef(false);
  const setIsolateClaude = useCallback((on: boolean) => {
    if (isoLock.current || !stateRef.current.settings?.claudeVm) return;
    isoLock.current = true;
    playSfx('click');
    setIsoPending(on);
    setIsoError(null);
    saveIsolateClaude(on).then((r) => {
      isoLock.current = false;
      setIsoPending(null);
      if (r.ok) {
        dispatch({ type: 'saved', settings: r.settings });
        window.dispatchEvent(new CustomEvent(COMPUTER_MODE_EVENT, { detail: r.settings }));
      } else {
        setIsoError(r.error);
      }
    });
  }, []);
  const dismissIsoError = useCallback(() => setIsoError(null), []);

  // Every second while Claude's VM gets ready, every 10 s while it's stopped, so the chip clears
  // after someone starts Docker even if they never press Check again.
  const every = enabled ? pollInterval(state.settings?.claudeVm) : null;
  useEffect(() => {
    if (!every) return;
    const timer = window.setInterval(() => void refresh(), every);
    return () => window.clearInterval(timer);
  }, [every, refresh]);

  const dismissError = useCallback(() => dispatch({ type: 'dismiss' }), []);
  return { state, select, dismissError, setWindow, windowPending, setIsolateClaude, isoPending, isoError, dismissIsoError, refresh };
}

const ICONS: Record<ComputerMode, typeof Laptop> = { local: Laptop, vm: Box };

export const ComputerModeError: React.FC<{ error: string; onDismiss?: () => void }> = ({ error, onDismiss }) => (
  <div role="alert" className="flex items-start gap-2 px-3 py-2 rounded-lg bg-bad/10 border border-bad/20 text-bad text-meta">
    <AlertTriangle size={13} className="shrink-0 mt-px" aria-hidden="true" />
    <span className="flex-1">{error}</span>
    {onDismiss && (
      <button type="button" onClick={onDismiss} aria-label="Dismiss" className="shrink-0 text-bad/70 hover:text-bad">
        <X size={12} />
      </button>
    )}
  </div>
);

/** A shell command in a code block, with a Copy button. */
const CopyCommand: React.FC<{ command: string }> = ({ command }) => {
  const [copied, setCopied] = useState(false);
  const copy = () =>
    navigator.clipboard?.writeText(command).then(
      () => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1500);
      },
      () => {},
    );
  return (
    <div className="flex items-start gap-2 mt-1.5 px-2.5 py-2 rounded-lg border border-zinc-800 bg-zinc-950">
      <code className="flex-1 min-w-0 break-all font-mono text-meta text-zinc-200">{command}</code>
      <button
        type="button"
        onClick={copy}
        aria-label={copied ? 'Copied' : 'Copy command'}
        className="shrink-0 flex items-center gap-1 text-meta text-zinc-400 hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 rounded"
      >
        {copied ? <Check size={12} aria-hidden="true" /> : <Copy size={12} aria-hidden="true" />}
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  );
};

/** Two-option control for the Settings screen. Renders nothing until the setting is loaded. */
export const ComputerModeControl: React.FC<{ api: ComputerModeApi }> = ({ api }) => {
  const { state, select, dismissError } = api;
  const refs = useRef<Partial<Record<ComputerMode, HTMLButtonElement | null>>>({});
  const settings = state.settings;
  if (!settings) return null;
  // A mode that can't run here is never drawn as selected (#1799).
  const shown = shownMode(state);
  const selected = shown && !unavailableReason(settings, shown) ? shown : null;
  const switchTo = state.pending ? null : stuckOnUnavailable(settings);
  const blocked = computerModes(settings)
    .map((m) => ({ ...m, reason: unavailableReason(settings, m.id) }))
    .filter((m): m is typeof m & { reason: string } => !!m.reason && !!splitReason(m.reason).more);

  const onKeyDown = (e: React.KeyboardEvent, mode: ComputerMode) => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    e.preventDefault();
    const next = otherMode(mode);
    if (unavailableReason(settings, next)) return;
    refs.current[next]?.focus();
    select(next);
  };

  return (
    <div className="space-y-2">
      <div role="radiogroup" aria-labelledby="computer-mode-label" className="grid grid-cols-1 sm:grid-cols-2 gap-2">
        {computerModes(settings).map(({ id, label, hint, note }) => {
          const Icon = ICONS[id];
          const reason = unavailableReason(settings, id);
          const checked = selected === id;
          const saving = state.pending === id;
          return (
            <button
              key={id}
              ref={(el) => { refs.current[id] = el; }}
              type="button"
              role="radio"
              aria-checked={checked}
              aria-disabled={!!reason || undefined}
              aria-describedby={`computer-mode-${id}-hint`}
              tabIndex={checked || (!selected && !reason) ? 0 : -1}
              // Not disabled while saving, so keyboard focus stays put; select() ignores it.
              disabled={!!reason}
              aria-busy={saving || undefined}
              onClick={() => select(id)}
              onKeyDown={(e) => onKeyDown(e, id)}
              className={`flex flex-col justify-start text-left p-3 rounded-xl border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${
                checked
                  ? 'border-sky-500/60 bg-sky-500/10'
                  : reason
                    ? 'border-zinc-800 bg-zinc-950/40 cursor-not-allowed'
                    : 'border-zinc-800 bg-zinc-950/60 hover:border-sky-500/40'
              } ${state.pending && !saving ? 'opacity-60' : ''}`}
            >
              <span className={`flex items-center gap-2 text-meta font-medium ${reason ? 'text-zinc-500' : 'text-zinc-100'}`}>
                {saving ? <Loader2 size={14} className="animate-spin text-sky-400" aria-hidden="true" /> : <Icon size={14} className={checked ? 'text-sky-400' : 'text-zinc-500'} aria-hidden="true" />}
                {label}
                {saving && <span className="sr-only">(switching)</span>}
              </span>
              <span id={`computer-mode-${id}-hint`} className="block mt-1 text-meta leading-snug">
                <span className={reason ? 'text-zinc-500' : 'text-zinc-500'}>{hint}</span>
                {note && (
                  <>
                    {' '}
                    <span className={`block mt-1 ${reason ? 'text-zinc-500' : 'text-zinc-400'}`}>{note}</span>
                  </>
                )}
                {reason && <span className="block mt-1 text-warn/90">Unavailable: {splitReason(reason).line}</span>}
              </span>
            </button>
          );
        })}
      </div>
      {switchTo && (
        <div role="status" className="flex flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 rounded-lg border border-warn/30 bg-warn-soft/40 text-meta text-warn">
          <span>
            {modeLabel(settings.mode, settings)} can't run here, so bots can't open web pages. {modeLabel(switchTo, settings)} works now.
          </span>
          <button type="button" onClick={() => select(switchTo)} className="font-semibold underline underline-offset-2 hover:text-ink">
            Use {modeLabel(switchTo, settings)}
          </button>
        </div>
      )}
      {blocked.map(({ id, short, reason }) => {
        const { more, command } = splitReason(reason);
        return (
          <details key={id} className="text-meta text-zinc-400">
            <summary className="cursor-pointer select-none text-zinc-300 hover:text-zinc-100">How to turn on {short}</summary>
            <p className="mt-1.5 leading-snug">{command ? more!.replace(command, 'the command below').replace(/\s{2,}/g, ' ') : more}</p>
            {command && <CopyCommand command={command} />}
          </details>
        );
      })}
      {state.error && <ComputerModeError error={state.error} onDismiss={dismissError} />}
    </div>
  );
};

/** One-click switch for the browser pane header. Renders nothing until the setting is loaded. */
export const ComputerModeChip: React.FC<{ api: ComputerModeApi }> = ({ api }) => {
  const { state, select } = api;
  const settings = state.settings;
  const current = shownMode(state);
  if (!settings || !current) return null;
  const next = otherMode(current);
  const reason = unavailableReason(settings, next);
  const Icon = ICONS[current];
  const short = computerModes(settings).find((m) => m.id === current)!.short;
  const label = (m: ComputerMode) => modeLabel(m, settings);
  const title = state.pending
    ? `Switching to ${label(current)}…`
    : reason
      ? `Using ${label(current)}. ${label(next)} is unavailable: ${reason}`
      : `Using ${label(current)}. Click to switch to ${label(next)}.`;
  return (
    <button
      type="button"
      onClick={() => select(next)}
      disabled={!!reason}
      aria-busy={!!state.pending || undefined}
      title={title}
      aria-label={title}
      className={`flex items-center gap-1 px-1.5 py-1 rounded-md border text-meta font-semibold transition-colors disabled:cursor-not-allowed focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${
        current === 'local'
          ? 'border-warn/30 bg-warn/10 text-warn enabled:hover:bg-warn/20'
          : 'border-sky-500/30 bg-sky-500/10 text-sky-200 enabled:hover:bg-sky-500/20'
      }`}
    >
      {state.pending ? <Loader2 size={12} className="animate-spin" aria-hidden="true" /> : <Icon size={12} aria-hidden="true" />}
      <span>{short}</span>
    </button>
  );
};

/** Local mode, in-app view: opens the same browser as a real window for a sign-in or CAPTCHA. */
export const OpenWindowButton: React.FC<{ api: ComputerModeApi; label?: boolean }> = ({ api, label }) => {
  const settings = api.state.settings;
  if (settings?.mode !== 'local' || settings.window.visible) return null;
  const reason = settings.window.available ? null : settings.window.reason;
  const title = reason
    ? `Can't open a window: ${reason}`
    : 'Open this browser as a window on your computer, to sign in or solve a CAPTCHA yourself';
  return (
    <button
      type="button"
      onClick={() => api.setWindow(true)}
      disabled={!!reason || api.windowPending}
      aria-busy={api.windowPending || undefined}
      title={title}
      aria-label={title}
      className="flex items-center gap-1 p-1.5 rounded-md text-zinc-400 enabled:hover:text-zinc-100 enabled:hover:bg-zinc-800 disabled:opacity-50 disabled:cursor-not-allowed"
    >
      {api.windowPending ? <Loader2 size={13} className="animate-spin" aria-hidden="true" /> : <AppWindow size={13} aria-hidden="true" />}
      {label && <span className="text-meta font-semibold whitespace-nowrap">Open as window</span>}
    </button>
  );
};

/**
 * A sign-in page that refuses a windowless browser (Google's "This browser or app may not be
 * secure"): one line, and on the desktop apps one button that opens the same Chrome as a real
 * window for the sign-in. It comes back into the app by itself once the sign-in is over.
 */
export const SignInLine: React.FC<{ signIn: { text: string; action: string | null } | null; api?: ComputerModeApi }> = ({ signIn, api }) => {
  if (!signIn) return null;
  return (
    <div role="status" data-signin-line className="flex flex-wrap items-center gap-x-2 gap-y-1 px-2.5 py-2 rounded-lg border border-warn/30 bg-warn-soft/40 text-meta text-warn">
      <span>{signIn.text}</span>
      {signIn.action && api && (
        <button
          type="button"
          onClick={() => api.setWindow(true, true)}
          disabled={api.windowPending}
          aria-busy={api.windowPending || undefined}
          className="inline-flex items-center gap-1 font-semibold underline underline-offset-2 text-warn enabled:hover:text-ink disabled:opacity-60"
        >
          {api.windowPending ? <Loader2 size={12} className="animate-spin" aria-hidden="true" /> : <AppWindow size={12} aria-hidden="true" />}
          {signIn.action}
        </button>
      )}
    </div>
  );
};

/** Shown in place of the live view while the bots' Chrome is open as a window. */
export const LocalBrowserNote: React.FC<{ api?: ComputerModeApi }> = ({ api }) => (
  <div className="flex-1 flex items-center justify-center p-6 rounded-xl border border-zinc-800 bg-zinc-950 text-center">
    <div className="max-w-xs space-y-2">
      <Laptop size={28} className="mx-auto text-warn/80" aria-hidden="true" />
      <p className="text-meta font-medium text-zinc-200">{LOCAL_BROWSER_NOTE}</p>
      <p className="text-meta text-zinc-500">Sign in or finish what you need there. Closing the window, or the button below, brings it back here.</p>
      {api && (
        <button
          type="button"
          onClick={() => api.setWindow(false)}
          disabled={api.windowPending}
          aria-busy={api.windowPending || undefined}
          className="inline-flex items-center gap-1.5 mt-1 px-3 py-1.5 rounded-lg text-meta font-semibold border border-sky-500/30 bg-sky-500/10 text-sky-200 enabled:hover:bg-sky-500/20 disabled:opacity-60"
        >
          {api.windowPending ? <Loader2 size={12} className="animate-spin" aria-hidden="true" /> : <PanelRight size={12} aria-hidden="true" />}
          Show it here instead
        </button>
      )}
    </div>
  </div>
);
