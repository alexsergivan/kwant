import React, { useRef, useState } from 'react';
import { AlertTriangle, CheckCircle2, ExternalLink, Globe, KeyRound, Loader2, MinusCircle, Monitor, Plug } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { Suggestion, SuggestionMeta, failureText, inputKey, inputLabel, installPayload, runsLine, suggestionView, valueRefused } from '../mcpSuggestions';
import { inDesktopApp } from '../externalLinks';
import { useFocusAfterFailure } from '../focusAfterRender';
import { type SignInDeadEnd, type SignInDeadEndCode, signInDeadEnd } from '../mcpSignInDeadEnd';
import type { SuggestionServerState } from '../suggestionServerState';

/** What a sign-in attempt from the card reports: an error message, or a code retrying can't fix. */
export type SuggestionSignInResult = string | { code: SignInDeadEndCode } | void;

export interface McpSuggestionCardProps {
  meta: SuggestionMeta;
  messageId: string;
  kwantName: string;
  kwantId?: string;
  /** Live record from `mcp_suggestion_updated` or the list, when known; wins over `meta`. */
  live?: Suggestion | null;
  /**
   * Resolves to an error message on failure, with `retry` false when another try can't help, or to `gone` when the bot
   * was deleted; `signIn` true when the server still needs a sign-in.
   */
  onInstall: (suggestionId: string, body: { env?: Record<string, string>; headers?: Record<string, string> }) => Promise<{ error?: string; retry?: boolean; gone?: boolean; signIn?: boolean }>;
  /** Resolves to what the card says on failure, to `gone` when the bot was deleted, or to nothing. */
  onDismiss: (suggestionId: string) => Promise<string | { gone: true } | void>;
  /**
   * Opens the server's sign-in; resolves to an error message, a dead-end `code` (the button goes and
   * a next step shows), or nothing once signed in.
   */
  onSignIn: (serverId: string) => Promise<SuggestionSignInResult>;
  /**
   * The installed server's real state (34i): from the connections list, or the install's answer until
   * the list answers. `needs_sign_in` shows the Sign in row; `removed` says it was removed in Settings.
   */
  serverState?: SuggestionServerState;
  flash?: boolean;
}

/**
 * A bot's suggestion to add a tool server, in the chat. Says what it is, why the bot wants it and
 * exactly what would run (or which address it connects to); the person types any keys and installs.
 * A failed install keeps the form and its values so they can fix a key and try again.
 */
export const McpSuggestionCard: React.FC<McpSuggestionCardProps> = ({
  meta,
  messageId,
  kwantName,
  kwantId,
  live,
  onInstall,
  onDismiss,
  onSignIn,
  serverState = 'ready',
  flash,
}) => {
  /** The bot was deleted, and its suggestion with it: nothing is left to decide, so the card closes. */
  const [gone, setGone] = useState(false);
  const known = suggestionView(meta, live);
  const view = gone ? { ...known, status: 'dismissed' as const } : known;
  const [values, setValues] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<'install' | 'dismiss' | 'signin' | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Install was pressed with a required field still empty. */
  const [blank, setBlank] = useState(false);
  /** The server said another try can't help: only "Not now" is left. */
  const [final, setFinal] = useState(false);
  const [dismissError, setDismissError] = useState<string | null>(null);
  const [signInError, setSignInError] = useState<string | SignInDeadEnd | null>(null);

  const formRef = useRef<HTMLFormElement>(null);
  const notNowRef = useRef<HTMLButtonElement>(null);
  const sending = useFocusAfterFailure();

  const headingId = `mcp-s-${messageId}`;
  const pending = view.status === 'pending' && busy !== 'install';
  const installing = view.status === 'installing' || busy === 'install';
  const failure = error ?? (view.status === 'pending' ? view.last_error : null);
  const runs = runsLine(view);
  const local = view.runs_on_your_computer || view.transport === 'stdio';
  const installed = view.status === 'installed';
  const needsSignIn = installed && serverState === 'needs_sign_in';
  const removed = installed && serverState === 'removed';

  const install = async () => {
    if (!pending || busy || final) return;
    const { body, missing } = installPayload(view.inputs, values);
    setBlank(missing.length > 0);
    if (missing.length) {
      setError(`Fill in ${missing.join(', ')} first.`);
      return;
    }
    const refocus = sending(formRef.current);
    setBusy('install');
    setError(null);
    const res = await onInstall(view.suggestion_id, body);
    setBusy(null);
    if (res.gone) setGone(true);
    else if (res.error) {
      setError(res.error);
      setFinal(res.retry === false);
      refocus(() => formRef.current?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? formRef.current?.querySelector<HTMLElement>('[type="submit"]') ?? notNowRef.current);
    } else setValues({});
  };

  const dismiss = async () => {
    if (!pending || busy) return;
    const refocus = sending(formRef.current);
    setBusy('dismiss');
    setDismissError(null);
    const res = await onDismiss(view.suggestion_id);
    setBusy(null);
    if (res && typeof res !== 'string') setGone(true);
    else if (res) {
      setDismissError(res);
      refocus(() => notNowRef.current);
    }
  };

  const signIn = async () => {
    if (!view.server_id || busy) return;
    setBusy('signin');
    setSignInError(null);
    const res = await onSignIn(view.server_id);
    setBusy(null);
    if (typeof res === 'string') setSignInError(res);
    else if (res) setSignInError(signInDeadEnd(res.code, view.title, 'card'));
  };

  const border =
    installed && !removed ? 'border-ok/30' : view.status === 'dismissed' || removed ? 'border-zinc-800' : failure ? 'border-bad/40' : 'border-sky-500/35';

  return (
    <section data-message-id={messageId} aria-labelledby={headingId} className={`flex items-start gap-3.5 w-full max-w-5xl rounded-xl ${flash ? 'kw-flash' : ''}`}>
      <ModernAvatar role={kwantName} name={kwantName} size={34} kwantId={kwantId} />
      <div className={`flex-1 min-w-0 max-w-2xl rounded-2xl rounded-tl-sm border bg-zinc-900/60 shadow-sm ${border}`}>
        <div className="px-4 pt-3 pb-2 space-y-1.5">
          <span className="flex items-center gap-1.5 text-meta font-medium text-zinc-400">
            <Plug size={12} className="text-sky-300" aria-hidden="true" />
            <span className="text-zinc-200">{kwantName}</span> suggests a tool
          </span>
          <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
            <h3 id={headingId} className="text-ui font-semibold text-zinc-100 break-words leading-snug">
              {view.title}
            </h3>
            {view.version && <span className="text-meta text-zinc-500">v{view.version}</span>}
          </div>
          {view.description && <p className="text-ui text-zinc-300 break-words leading-relaxed">{view.description}</p>}
          {view.reason && (
            <p className="text-ui text-zinc-300 break-words leading-relaxed">
              <span className="text-zinc-500">Why: </span>
              {view.reason}
            </p>
          )}
        </div>

        <div className="mx-4 mb-2 rounded-xl border border-zinc-800 bg-zinc-950/70 px-3 py-2 space-y-1.5">
          <div className="flex flex-wrap items-center gap-2 text-meta">
            {local ? (
              <span className="inline-flex items-center gap-1 rounded-full border border-warn/40 bg-warn/10 px-2 py-0.5 font-medium text-warn">
                <Monitor size={11} aria-hidden="true" /> Runs on your computer
              </span>
            ) : (
              <span className="inline-flex items-center gap-1 rounded-full border border-sky-500/30 bg-sky-500/10 px-2 py-0.5 font-medium text-sky-200">
                <Globe size={11} aria-hidden="true" /> Online service
              </span>
            )}
            {view.repository_url && (
              <a
                href={view.repository_url}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex items-center gap-1 text-zinc-400 hover:text-zinc-200 underline-offset-2 hover:underline rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
              >
                Source code <ExternalLink size={11} aria-hidden="true" />
                <span className="sr-only">(opens in a new tab)</span>
              </a>
            )}
          </div>
          <p className="text-meta text-zinc-500">{local ? 'Installing runs this command:' : 'Installing connects to:'}</p>
          <code className="block text-meta text-zinc-200 font-mono break-all whitespace-pre-wrap">{runs || 'Unknown'}</code>
          {(view.fixed_env.length > 0 || view.fixed_headers.length > 0) && (
            <p className="text-meta text-zinc-500 break-words">
              Also sets: {[...view.fixed_env, ...view.fixed_headers].join(', ')}
            </p>
          )}
        </div>

        {view.status === 'pending' || installing ? (
          <form
            ref={formRef}
            className="px-4 pb-2 space-y-2.5"
            autoComplete="off"
            onSubmit={(e) => {
              e.preventDefault();
              install();
            }}
          >
            {view.inputs.map((i) => {
              const key = inputKey(i);
              const id = `${headingId}-${key}`;
              const { label, code, note } = inputLabel(i);
              return (
                <div key={key} className="space-y-1">
                  <label htmlFor={id} className="flex flex-wrap items-center gap-1.5 text-meta text-zinc-300">
                    {i.secret && <KeyRound size={11} className="text-zinc-500" aria-hidden="true" />}
                    <span className={code ? 'font-mono' : 'font-medium'}>{label}</span>
                    {!i.required && <span className="text-zinc-500">(optional)</span>}
                  </label>
                  {(i.description || note) && (
                    <p id={`${id}-hint`} className="text-meta text-zinc-500 break-words">
                      {[i.description, note].filter(Boolean).join(' · ')}
                    </p>
                  )}
                  <input
                    id={id}
                    type={i.secret ? 'password' : 'text'}
                    autoComplete={i.secret ? 'new-password' : 'off'}
                    spellCheck={false}
                    data-1p-ignore
                    data-lpignore="true"
                    required={i.required}
                    aria-describedby={i.description || note ? `${id}-hint` : undefined}
                    aria-invalid={(blank ? i.required && !values[key]?.trim() : !!failure && valueRefused(failure, i, view.inputs)) || undefined}
                    disabled={installing || busy !== null}
                    value={values[key] ?? ''}
                    placeholder={i.placeholder && !i.secret ? i.placeholder : i.secret ? 'Paste it here' : ''}
                    onChange={(e) => setValues((v) => ({ ...v, [key]: e.target.value }))}
                    className="w-full min-h-[40px] sm:min-h-[34px] rounded-lg bg-zinc-950 border border-zinc-800 px-2.5 py-1.5 text-ui text-zinc-100 placeholder-zinc-600 focus:border-sky-500 [&:not([aria-invalid=true])]:outline-none aria-[invalid=true]:border-bad disabled:opacity-60"
                  />
                </div>
              );
            })}
            {failure && (
              <p role="alert" className="flex items-start gap-1.5 rounded-lg border border-bad/30 bg-bad/10 px-2.5 py-1.5 text-meta text-bad break-words">
                <AlertTriangle size={13} className="mt-px shrink-0" aria-hidden="true" />
                <span>It didn’t install. {blank ? failure : failureText(failure, view.inputs, !final)}</span>
              </p>
            )}
            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              {!final && (
                <button
                  type="submit"
                  disabled={busy !== null || installing}
                  className="inline-flex items-center justify-center gap-1.5 min-h-[40px] sm:min-h-[34px] px-3.5 rounded-xl text-ui font-medium bg-sky-500 text-zinc-950 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400"
                >
                  {installing && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
                  {installing ? 'Installing and testing…' : failure ? 'Try again' : 'Install'}
                </button>
              )}
              <button
                ref={notNowRef}
                type="button"
                onClick={dismiss}
                disabled={busy !== null || installing}
                className="min-h-[40px] sm:min-h-[34px] px-3 rounded-xl text-ui text-zinc-300 border border-zinc-700 hover:bg-zinc-800 disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-zinc-500"
              >
                {busy === 'dismiss' ? 'Saying no…' : 'Not now'}
              </button>
            </div>
          </form>
        ) : null}

        <div className="px-4 pb-3 pt-0.5 text-meta space-y-1.5">
          <p role="status" aria-live="polite" className="min-w-0">
            {view.status === 'installed' ? (
              needsSignIn ? (
                <span className="inline-flex items-center gap-1.5 text-warn">
                  <KeyRound size={13} aria-hidden="true" /> Installed. Sign in to {view.title} so {kwantName} can use it.
                </span>
              ) : removed ? (
                <span className="inline-flex items-center gap-1.5 text-zinc-400">
                  <MinusCircle size={13} aria-hidden="true" /> Removed in Settings. {kwantName} carries on without it.
                </span>
              ) : (
                <span className="inline-flex items-center gap-1.5 text-ok">
                  <CheckCircle2 size={13} aria-hidden="true" /> Ready. {kwantName} can use it from its next reply.
                </span>
              )
            ) : view.status === 'dismissed' ? (
              <span className="inline-flex items-center gap-1.5 text-zinc-400">
                <MinusCircle size={13} aria-hidden="true" /> Not installed. {gone ? 'The bot that suggested this tool no longer exists.' : `${kwantName} carries on without it.`}
              </span>
            ) : installing ? (
              <span className="sr-only">Installing and testing…</span>
            ) : (
              <span className="text-zinc-500">Only you can install it. Keys you type are saved hidden and never appear in the chat.</span>
            )}
          </p>
          {needsSignIn && view.server_id && (
            <SuggestionSignIn busy={busy === 'signin'} disabled={busy !== null} error={signInError} onSignIn={signIn} />
          )}
          {dismissError && (
            <p role="alert" className="text-bad break-words">
              {dismissError}
            </p>
          )}
        </div>
      </div>
    </section>
  );
};

/**
 * The card's sign-in row. A plain error keeps "Try signing in again"; a dead end (the server can't let
 * this app in from here) has no button, just the error and one next step under it.
 */
export const SuggestionSignIn: React.FC<{
  busy: boolean;
  disabled: boolean;
  error: string | SignInDeadEnd | null;
  onSignIn: () => void;
}> = ({ busy, disabled, error, onSignIn }) => {
  if (error && typeof error !== 'string') {
    return (
      <div className="space-y-1">
        <p role="alert" className="text-bad break-words">
          {error.error}
        </p>
        <p className="text-zinc-400 break-words">{error.next}</p>
      </div>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-2">
      <button
        type="button"
        onClick={onSignIn}
        disabled={disabled}
        className="inline-flex items-center gap-1.5 min-h-[40px] sm:min-h-[34px] px-3.5 rounded-xl text-ui font-medium bg-warn-soft text-warn hover:bg-warn/25 disabled:opacity-60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-warn"
      >
        {busy && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
        {busy ? (inDesktopApp() ? 'Finish signing in in your browser…' : 'Waiting for sign-in…') : error ? 'Try signing in again' : 'Sign in'}
      </button>
      {error && (
        <span role="alert" className="text-bad break-words">
          {error}
        </span>
      )}
    </div>
  );
};
