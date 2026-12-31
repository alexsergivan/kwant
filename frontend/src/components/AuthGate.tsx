import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Check, ChevronRight, Copy, KeyRound, Loader2, RefreshCw, Terminal, X } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { DeviceRequestPrompt, DeviceWait } from './DeviceSignIn';
import {
  SIGNED_OUT_EVENT,
  PERSON_PROMPT_CLOSED_EVENT,
  PERSON_SIGNED_IN_EVENT,
  PERSON_TOKEN_EVENT,
  UNAUTHORIZED_EVENT,
  AuthStatusRefused,
  LINK_SPENT,
  LINK_UNANSWERED,
  type OpenedLink,
  TOKEN_UNANSWERED,
  consumeTokenLink,
  endSession,
  extractHashToken,
  failureText,
  fetchAuthStatus,
  installUnauthorizedListener,
  isLinkCode,
  redeemSignIn,
  signinHintOf,
} from '../auth';
import { clearComposerDrafts } from '../composerDrafts';
import { fillTimeZone } from '../continuity';
import { copyText } from '../copyText';
import { READ_LIMIT_MS } from '../readWithin';
import { AuthContext, useAuth } from '../authContext';

export { useAuth };

const SESSION_ENDED = 'Your session ended. Sign in again to continue.';

type GateState =
  | { kind: 'checking' }
  | { kind: 'ready'; authRequired: boolean; deviceLogin: boolean; signinHint: string | null }
  | { kind: 'locked'; notice: string | null; deviceLogin: boolean; signinHint: string | null }
  | { kind: 'offline'; message: string };

installUnauthorizedListener();

/** What the start screen says when the sign-in check failed. It doesn't try again by itself, so it doesn't say so. */
export function offlineMessage(e: unknown, online: boolean): string {
  if (!online) return 'You’re offline. kwant opens once this device is connected again.';
  if (e instanceof AuthStatusRefused) return e.message;
  return 'kwant isn’t answering. Check that it’s running and that this device can reach it.';
}

let zoneFilled = false;

/** Shows its children once the API answers, and the token screen while it needs a token. */
export const AuthGate: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [state, setState] = useState<GateState>({ kind: 'checking' });
  // A person-only action (passwords, approvals) answered 401: ask for the token over the app.
  const [personPrompt, setPersonPrompt] = useState(false);
  const checking = useRef(false);
  // A sign-in on this page went through and no check asked after it has answered yet.
  const signedIn = useRef(false);
  // The opened link that had no answer after 15 seconds, and what the form says about it when it opens.
  const late = useRef<{ unanswered: string; says: string } | null>(null);
  // Goes up when Continue is pressed or a sign-in works: a link opened before that no longer says it has no answer.
  const triedSince = useRef(0);
  const left = useRef(new AbortController());

  useEffect(() => {
    const onPerson = () => setPersonPrompt(true);
    window.addEventListener(PERSON_TOKEN_EVENT, onPerson);
    return () => window.removeEventListener(PERSON_TOKEN_EVENT, onPerson);
  }, []);

  const check = useCallback(async (notice: string | null = null) => {
    if (checking.current) return;
    checking.current = true;
    const askedAfterSignIn = signedIn.current;
    let askAgain = false;
    try {
      const s = await fetchAuthStatus(left.current.signal);
      const locked = s.auth_required && !s.authenticated;
      // A "not signed in" to a check from before the sign-in says nothing about it: ask once more. That check knows of
      // the sign-in, so its answer counts.
      askAgain = locked && signedIn.current && !askedAfterSignIn;
      if (askAgain) return;
      signedIn.current = false;
      if (!locked) late.current = null;
      const linkSays = late.current?.says ?? null;
      const deviceLogin = s.device_login === true;
      const signinHint = signinHintOf(s);
      setState((prev) =>
        locked
          ? { kind: 'locked', notice: notice ?? (prev.kind === 'locked' ? prev.notice : linkSays), deviceLogin, signinHint }
          : { kind: 'ready', authRequired: s.auth_required, deviceLogin, signinHint },
      );
    } catch (e) {
      const message = offlineMessage(e, navigator.onLine);
      // Once open, the app stays open when a check fails. Only a refusal (a 403) right after a "signed out" closes it:
      // the live updates have stopped for good then, and nothing else asks again.
      const refused = notice === SESSION_ENDED && e instanceof AuthStatusRefused;
      // The sign-in form stays too, with what was typed and a waiting device code. After a sign-in it would be an
      // emptied form that says nothing, so there the start screen comes, with "Try again".
      const keepForm = !signedIn.current;
      setState((prev) => ((prev.kind === 'ready' && !refused) || (prev.kind === 'locked' && keepForm) ? prev : { kind: 'offline', message }));
    } finally {
      checking.current = false;
      if (askAgain) void check(notice);
    }
  }, []);

  // Continue was pressed or a sign-in worked: "hasn't answered this link yet" goes, or never comes when the link's 15
  // seconds still run, and a late no to it says nothing.
  const dropLate = useCallback(() => {
    triedSince.current++;
    const link = late.current;
    late.current = null;
    if (link) setState((prev) => (prev.kind === 'locked' && prev.notice === link.unanswered ? { ...prev, notice: null } : prev));
  }, []);

  const onSignedIn = useCallback(() => {
    signedIn.current = true;
    dropLate();
    void check();
  }, [check, dropLate]);

  useEffect(() => {
    let cancelled = false;
    const page = new AbortController();
    left.current = page;
    const timers = new Set<ReturnType<typeof setTimeout>>();
    const follow = (link: OpenedLink) => {
      const mine = { unanswered: link.unanswered, says: link.unanswered };
      const sayOnForm = (says: string, instead?: string) =>
        setState((prev) => (prev.kind === 'locked' && (!instead || prev.notice === instead) ? { ...prev, notice: says } : prev));
      const tried = triedSince.current;
      let isLate = false;
      // The request goes on: a late yes still opens the app. Only the check is asked, never the link a second time.
      const timer = setTimeout(() => {
        isLate = true;
        if (tried === triedSince.current) {
          late.current = mine;
          sayOnForm(mine.says);
        }
        void check();
      }, READ_LIMIT_MS);
      timers.add(timer);
      void link.answer.then(({ says, refused }) => {
        clearTimeout(timer);
        if (cancelled) return;
        if (says === null) return onSignedIn();
        if (!isLate) {
          // On the form at once: the check after it may fail, or not start because one is running.
          sayOnForm(says);
          void check(says);
        } else if (refused && late.current === mine) {
          mine.says = says;
          sayOnForm(says, mine.unanswered);
        }
      });
    };
    const opened = consumeTokenLink();
    if (opened) follow(opened);
    // Not at once: React's second effect run in development would ask twice.
    else
      queueMicrotask(() => {
        if (!cancelled) void check();
      });
    const onUnauthorized = () => check(SESSION_ENDED);
    // A token link opened in a tab that already shows kwnt only changes the hash.
    const onHash = () => {
      if (!window.location.hash.includes('kwnt_token=')) return;
      const link = consumeTokenLink();
      if (link) follow(link);
    };
    // Back on the network (the installed app opened offline): try again without a tap.
    const onOnline = () => check();
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    window.addEventListener('hashchange', onHash);
    window.addEventListener('online', onOnline);
    return () => {
      cancelled = true;
      timers.forEach(clearTimeout);
      page.abort();
      checking.current = false;
      window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
      window.removeEventListener('hashchange', onHash);
      window.removeEventListener('online', onOnline);
    };
  }, [check, onSignedIn]);

  // The live connection's own check said so: no second one, which could hang and leave the app open without live updates.
  useEffect(() => {
    const onSignedOut = () => {
      // While a check runs, a sign-in may be newer than this "signed out": that check's answer decides.
      if (!checking.current) signedIn.current = false;
      setState((prev) => (prev.kind === 'ready' ? { kind: 'locked', notice: SESSION_ENDED, deviceLogin: prev.deviceLogin, signinHint: prev.signinHint } : prev));
    };
    window.addEventListener(SIGNED_OUT_EVENT, onSignedOut);
    return () => window.removeEventListener(SIGNED_OUT_EVENT, onSignedOut);
  }, []);

  // Once per page load, after sign-in: the person's time zone from this browser, if none is set
  const ready = state.kind === 'ready';
  useEffect(() => {
    if (!ready || zoneFilled) return;
    zoneFilled = true;
    void fillTimeZone((url, init) => fetch(url, init));
  }, [ready]);

  const signOut = useCallback(async () => {
    try {
      await endSession();
    } finally {
      clearComposerDrafts();
      signedIn.current = false;
      setState((prev) => ({
        kind: 'locked',
        notice: 'Signed out.',
        deviceLogin: prev.kind === 'ready' && prev.deviceLogin,
        signinHint: prev.kind === 'ready' ? prev.signinHint : null,
      }));
    }
  }, []);

  if (state.kind === 'ready') {
    return (
      <AuthContext.Provider value={{ authRequired: state.authRequired, deviceLogin: state.deviceLogin, signOut }}>
        {children}
        {/* Only where browsers sign in: a Mac in local mode has no other devices to let in */}
        {state.authRequired && state.deviceLogin && <DeviceRequestPrompt />}
        {personPrompt && (
          <PersonTokenDialog
            deviceLogin={state.deviceLogin}
            signinHint={state.signinHint}
            onClose={() => {
              setPersonPrompt(false);
              window.dispatchEvent(new Event(PERSON_PROMPT_CLOSED_EVENT));
            }}
            onSignedIn={() => {
              setPersonPrompt(false);
              window.dispatchEvent(new Event(PERSON_SIGNED_IN_EVENT));
            }}
          />
        )}
      </AuthContext.Provider>
    );
  }

  return (
    <div className="min-h-[100dvh] w-screen flex items-center justify-center transition-none bg-zinc-950 text-zinc-100 p-4 pt-[max(1rem,env(safe-area-inset-top))] pb-[max(1rem,env(safe-area-inset-bottom))] font-sans">
      <div className="w-full max-w-md bg-zinc-900 border border-zinc-800 rounded-2xl p-6 shadow-2xl space-y-5">
        <div className="flex items-center gap-3">
          <ModernAvatar role="brand" name="kwant" size={36} />
          <div>
            <h1 className="text-ui font-semibold">kwant</h1>
            <p className="text-meta text-zinc-400">Your team of AI bots</p>
          </div>
        </div>
        {state.kind === 'checking' && (
          <p className="flex items-center gap-2 text-meta text-zinc-400" role="status">
            <Loader2 size={14} className="animate-spin motion-reduce:animate-none" /> Connecting…
          </p>
        )}
        {state.kind === 'offline' && (
          <div className="space-y-3" role="alert">
            <p className="text-meta text-bad">{state.message}</p>
            <button
              type="button"
              onClick={() => {
                setState({ kind: 'checking' });
                check();
              }}
              className="flex items-center gap-1.5 min-h-[44px] px-4 rounded-lg text-meta font-medium bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 transition-colors"
            >
              <RefreshCw size={13} /> Try again
            </button>
          </div>
        )}
        {state.kind === 'locked' && <TokenForm notice={state.notice} deviceLogin={state.deviceLogin} signinHint={state.signinHint} onSignedIn={onSignedIn} onSend={dropLate} />}
      </div>
    </div>
  );
};

/** The token screen as a dialog, for an action only the person may take. The app stays open under it. */
export const PersonTokenDialog: React.FC<{
  onClose: () => void;
  onSignedIn: () => void;
  deviceLogin?: boolean;
  signinHint?: string | null;
}> = ({ onClose, onSignedIn, deviceLogin = false, signinHint = null }) => {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);
  return (
    <div className="kw-dialog kw-dialog-bottom fixed inset-0 z-[100] flex items-center justify-center bg-scrim p-4 font-sans" onClick={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="kwnt-person-token-title"
        className="kw-dialog-panel relative w-full max-w-md bg-zinc-900 border border-zinc-800 rounded-2xl p-6 shadow-2xl text-zinc-100"
        onClick={(e) => e.stopPropagation()}
      >
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          className="absolute top-3 right-3 p-1.5 rounded-lg text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 transition-colors"
        >
          <X size={14} />
        </button>
        <TokenForm notice={null} onSignedIn={onSignedIn} personOnly onCancel={onClose} deviceLogin={deviceLogin} signinHint={signinHint} />
      </div>
    </div>
  );
};

/** Where a locked page is: Docker publishes kwant on 127.0.0.1 and still asks for the token there. */
export function isLoopback(hostname: string): boolean {
  const h = hostname.replace(/^\[|\]$/g, '').toLowerCase();
  return h === 'localhost' || h === '::1' || h.startsWith('127.');
}

/**
 * The SSH tunnel that skips the token, or null when it wouldn't work: only for kwant itself on plain http at a
 * network address with its port in the URL. Behind an HTTPS proxy, or with no port, the page can't know kwant's port.
 */
export function tunnelCommand(loc: Pick<Location, 'protocol' | 'hostname' | 'port'>): { command: string; url: string } | null {
  if (loc.protocol !== 'http:' || !loc.port || !loc.hostname || isLoopback(loc.hostname)) return null;
  const host = loc.hostname.includes(':') ? `[${loc.hostname}]` : loc.hostname;
  return { command: `ssh -N -L ${loc.port}:127.0.0.1:${loc.port} user@${host}`, url: `http://127.0.0.1:${loc.port}` };
}

const DOCKER_COMMAND = 'docker compose exec kwnt kwnt token --raw';
const FILE_COMMAND = 'cat ~/.kwnt/api-token';
const DOCKER_LINK_COMMAND = 'docker compose exec kwnt kwnt signin-link';
const LINK_COMMAND = 'kwnt signin-link';

/** The token from what was pasted: the token itself, or the whole sign-in link. */
export function tokenFromPaste(value: string): string {
  const v = value.trim();
  const hash = v.indexOf('#');
  if (hash >= 0 && v.includes('kwnt_token=')) return extractHashToken(v.slice(hash)).token ?? '';
  return v;
}

/** One command, selectable in a tap, with a copy button where the browser allows it. */
const Command: React.FC<{ children: string }> = ({ children }) => {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    // When it can't, nothing to do: the command stays selectable
    if (!(await copyText(children))) return;
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="flex items-start gap-1.5 bg-zinc-950 border border-zinc-800 rounded-md pl-2 pr-1 py-1">
      <Terminal size={12} className="shrink-0 mt-[7px] text-zinc-500" aria-hidden="true" />
      <code className="flex-1 min-w-0 py-1 break-words select-all text-meta font-mono text-zinc-200">{children}</code>
      <button
        type="button"
        onClick={copy}
        aria-label={copied ? 'Copied' : `Copy: ${children}`}
        className="shrink-0 p-1.5 rounded text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 transition-colors"
      >
        {copied ? <Check size={12} className="text-ok" /> : <Copy size={12} />}
      </button>
    </div>
  );
};

/**
 * The fallback: paste a link or the API token (`children`), and the ways to get the token, folded
 * away. `open` when a pasted value was refused, so its error stays in view. Exported for tests.
 */
export const OtherSetups: React.FC<{
  loc: Pick<Location, 'protocol' | 'hostname' | 'port'>;
  docker: boolean;
  open?: boolean;
  onToggle?: (open: boolean) => void;
  children?: React.ReactNode;
}> = ({ loc, docker, open, onToggle, children }) => {
  const tunnel = tunnelCommand(loc);
  return (
    <details className="group text-meta text-zinc-400" open={open} onToggle={(e) => onToggle?.((e.currentTarget as HTMLDetailsElement).open)}>
      <summary className="flex items-center gap-1 w-fit min-h-[32px] cursor-pointer select-none list-none [&::-webkit-details-marker]:hidden text-zinc-400 hover:text-zinc-200 rounded focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500">
        <ChevronRight size={13} className="transition-transform group-open:rotate-90 motion-reduce:transition-none" aria-hidden="true" />
        Other setups
      </summary>
      <div className="mt-2 space-y-2.5 leading-relaxed">
        {children}
        <p className="text-meta text-zinc-500 leading-snug">Get the access token on the machine running kwant:</p>
        <Setup label={docker ? 'Docker, in the folder with docker-compose.yml' : 'As the user that runs kwant'}>{docker ? DOCKER_COMMAND : FILE_COMMAND}</Setup>
        {docker ? (
          <Setup label="Without Docker, as the user that runs kwant">{FILE_COMMAND}</Setup>
        ) : (
          <Setup label="Docker, in the folder with docker-compose.yml">{DOCKER_COMMAND}</Setup>
        )}
        <Setup label="systemd service">sudo cat /var/lib/kwnt/api-token</Setup>
        <Setup label="Built from source and not on your PATH">./target/release/kwnt token --raw</Setup>
        {tunnel && (
          <Setup label={`No sign-in: open an SSH tunnel on this computer, then go to ${tunnel.url} (not for Docker)`}>{tunnel.command}</Setup>
        )}
      </div>
    </details>
  );
};

const Setup: React.FC<{ label: string; children: string }> = ({ label, children }) => (
  <div className="space-y-1">
    <p className="text-meta text-zinc-500 leading-snug">{label}</p>
    <Command>{children}</Command>
  </div>
);

/** After a rejected token, focus and select the box so the next paste replaces it. Exported for tests. */
export const selectForRetry = (el: Pick<HTMLInputElement, 'focus' | 'select'> | null) => {
  if (!el) return;
  el.focus();
  el.select();
};

export const WRONG_TOKEN = "That token isn't right. It has to come from the machine running kwant, as the user running it.";
/** Only shown with the wrong-token error, not up front. */
export const OWN_TOKEN_HINT = "Each install has its own token, so one copied from another computer won't work here.";
/** With a store hint the person has no shell, so the wrong-token error points back to the hint instead. */
export const HINT_WRONG_TOKEN = "That isn't this install's token. Copy it again from the place named above.";
/** The error for a refused token: with a store hint, back to the hint; without, where it has to come from. */
export const wrongTokenError = (signinHint: string | null) => (signinHint ? HINT_WRONG_TOKEN : WRONG_TOKEN);

export const TokenForm: React.FC<{
  notice: string | null;
  onSignedIn: () => void;
  /** Continue was pressed. */
  onSend?: () => void;
  personOnly?: boolean;
  onCancel?: () => void;
  /** The server can let this browser in from a signed-in device: that comes first. */
  deviceLogin?: boolean;
  /**
   * An app store or host set this install's token and says where it shows it (`KWNT_SIGNIN_HINT`):
   * the hint and the token box then lead, open, since its users have no shell for the link commands.
   */
  signinHint?: string | null;
}> = ({ notice, onSignedIn, onSend, personOnly = false, onCancel, deviceLogin = false, signinHint = null }) => {
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  // Under the box: why the value was refused (`wrong`), that kwant can't be reached, or that nobody knows yet (`waiting`, not an error).
  const [said, setSaid] = useState<{ text: string; wrong?: boolean; waiting?: boolean; late?: boolean } | null>(null);
  const error = said && !said.waiting ? said.text : null;
  // "Confirm it's you" is over: closed, or signed in.
  const over = useRef(false);
  const [othersOpen, setOthersOpen] = useState(false);
  const loc = typeof window === 'undefined' ? { protocol: 'https:', hostname: '', port: '' } : window.location;
  // A locked page on loopback is Docker, so its command comes first there
  const docker = isLoopback(loc.hostname);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!said || busy) return;
    if (!signinHint) setOthersOpen(true);
    // Not while nobody knows, or for a late no: the person may be typing or somewhere else by then.
    if (!said.waiting && !said.late) selectForRetry(inputRef.current);
  }, [said, busy, signinHint]);

  useEffect(() => {
    over.current = false;
    return () => void (over.current = true);
  }, []);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const value = tokenFromPaste(token);
    if (!value) return;
    setBusy(true);
    setSaid(null);
    onSend?.();
    const waiting = { text: isLinkCode(value) ? LINK_UNANSWERED : TOKEN_UNANSWERED, waiting: true };
    let isLate = false;
    // The request goes on, and Continue can be pressed again. From here on it only speaks where its own sentence still is.
    const timer = setTimeout(() => {
      isLate = true;
      setBusy(false);
      if (inputRef.current?.value === token) setSaid(waiting);
    }, READ_LIMIT_MS);
    try {
      const result = await redeemSignIn(value);
      if (result === 'ok') {
        if (personOnly && over.current) return;
        over.current = true;
        setToken('');
        onSignedIn();
        return;
      }
      const text = result === 'link_used_or_expired' ? LINK_SPENT : wrongTokenError(signinHint);
      setSaid((prev) => (!isLate ? { text, wrong: true } : prev === waiting ? { text, wrong: true, late: true } : prev));
    } catch (err) {
      if (!isLate) setSaid({ text: failureText(err) });
    } finally {
      clearTimeout(timer);
      if (!isLate) setBusy(false);
    }
  };

  const tokenBox = (
    <div className="space-y-1.5">
      <label htmlFor="kwnt-token" className="block text-meta text-zinc-500 leading-snug">
        Paste a sign-in link or the access token
      </label>
      <div className="flex gap-2">
        <input
          id="kwnt-token"
          ref={inputRef}
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={token}
          onChange={(e) => {
            setToken(e.target.value);
            setSaid((prev) => (prev?.waiting ? null : prev));
          }}
          aria-invalid={!!said?.wrong}
          aria-describedby={said ? 'kwnt-token-error' : undefined}
          className={`flex-1 min-w-0 min-h-[44px] sm:min-h-0 bg-zinc-950 border rounded-lg px-3 py-2 text-meta font-mono text-zinc-100 placeholder-zinc-600 transition-colors ${said?.wrong ? 'border-bad' : 'border-zinc-800 focus:border-sky-500 focus:outline-none'}`}
          placeholder="Link or token"
        />
        <button
          type="submit"
          disabled={busy || !token.trim()}
          className="shrink-0 flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-0 px-4 py-2 rounded-lg text-meta font-medium text-white bg-sky-600 hover:bg-sky-700 transition-colors disabled:opacity-50"
        >
          {busy && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" />} Continue
        </button>
      </div>
      {said && (
        <p id="kwnt-token-error" className={`text-meta leading-snug ${said.waiting ? 'text-warn' : 'text-bad'}`} role="alert">
          {said.text}
          {error === WRONG_TOKEN && ` ${OWN_TOKEN_HINT}`}
        </p>
      )}
    </div>
  );

  const deviceWays = (open: string) => (
    <>
      {deviceLogin && <DeviceWait onSignedIn={onSignedIn} />}
      <div className="space-y-1.5">
        <p className="text-meta text-zinc-400 leading-relaxed">
          {open} the one-time sign-in link kwant printed when it started, or scan its QR code with your phone. Used or lost
          it? Make a new one on the machine running kwant:
        </p>
        <Command>{docker ? DOCKER_LINK_COMMAND : LINK_COMMAND}</Command>
      </div>
    </>
  );

  return (
    <form onSubmit={submit} className="space-y-4">
      <div className="space-y-1.5">
        <h2 id={personOnly ? 'kwnt-person-token-title' : undefined} className="flex items-center gap-2 text-ui font-medium">
          <KeyRound size={15} className="text-sky-400" /> {personOnly ? 'Confirm it’s you' : 'Sign in'}
        </h2>
        {personOnly && (
          <p className="text-meta text-zinc-400 leading-relaxed">
            Saved passwords, answers to approval cards and deleting bots or teams need you signed in from another computer, so a bot can’t do them for you. You need it once per browser.
          </p>
        )}
      </div>
      {/* The same "hasn't answered" is already under the box */}
      {notice && !(said?.waiting && said.text === notice) && (
        <p className={`text-meta leading-relaxed ${notice === LINK_SPENT ? 'text-bad' : 'text-warn'}`} role="status">
          {notice}
        </p>
      )}
      {/* A store install has no other signed-in device yet, so its own way in comes first */}
      {signinHint && (
        <div className="space-y-2">
          <p className="text-meta text-zinc-300 leading-relaxed" data-testid="kwnt-signin-hint">
            {signinHint}
          </p>
          {tokenBox}
        </div>
      )}
      {/* Without a hint: the device code and the link lead, the token box is the fallback. With one,
          a fresh store install has no other device and no shell, so they move into the fold. */}
      {!signinHint && deviceWays(deviceLogin ? 'Or open' : 'Open')}
      <OtherSetups loc={loc} docker={docker} open={othersOpen} onToggle={setOthersOpen}>
        {signinHint ? deviceWays('Open') : tokenBox}
      </OtherSetups>
      <p className="text-meta text-zinc-500">Stays signed in for a year. Anyone with a sign-in link or the token controls this server.</p>
      {onCancel && (
        <button
          type="button"
          onClick={onCancel}
          className="w-full px-4 py-2 rounded-lg text-meta font-medium text-zinc-200 bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 transition-colors"
        >
          Not now
        </button>
      )}
    </form>
  );
};
