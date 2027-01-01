// Settings › This space › Apps & accounts (0.9.5): the AI accounts the bots think with, under one line that opens
// Plugins & MCPs (components/PluginsPage.tsx), where the apps, tool servers and Telegram are since plugins-page.
// The Connect sheet is here too: three steps, and the bots picked in step 3 get the app, turned on.

import { KWANT_AI_LABEL, useHosted } from '../hosted';
import { ManagedByCloud } from './HostedBits';
import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { AlertTriangle, Check, ChevronRight, ExternalLink, Eye, EyeOff, Loader2, RefreshCw, X } from 'lucide-react';
import { scrollInScroller } from '../scrollInScroller';
import { PERSON_SIGNED_IN_EVENT, requestPersonToken } from '../auth';
import { CatalogEntry, Connection, ConnectionsError, ConnectionsList, composioErrorText, composioKeyRefused, connectionsApi } from '../connections';
import {
  AppTile,
  AppsSection,
  GiveError,
  accountsNeedingYou,
  appInitials,
  approvalLine,
  botsWithServer,
  giveServerTo,
  listNames,
  serverIdOf,
} from '../appsAccounts';
import { inDesktopApp } from '../externalLinks';
import { useEscapeLayer } from '../escape';
import { ProfilesState, useProfiles } from '../useProfiles';
import { EnginesApi, useEngines } from '../useEngines';
import { parsePick, type EngineInfo } from '../engines';
import { accountGroups, failoverOrder } from '../failover';
import { AccountPriority } from './AccountPriority';
import { Profile, cardOf, runsOnOwnKey } from '../profiles';
import type { Kwant } from './Sidebar';
import { usePhoneLayout } from '../usePhoneLayout';
import { ModernAvatar } from './ModernAvatar';
import { useAfterRender, useFocusAfterFailure } from '../focusAfterRender';
import type { SignInAgain } from '../signInEnds';
import { useSignInEnds } from '../useSignInEnds';
import { BotChips } from './ServerBotsSheet';
import { useSheetSlide } from '../useSheetSlide';
import { SheetHandle } from './SheetHandle';

/** The tile mark: plain initials on the overlay colour, never a brand logo. */
const TILE_BG = 'rgb(var(--kw-zinc-800))';
/** Where a Composio key is made, when the server doesn't say (#548 sends key_url). */
export const COMPOSIO_HOME = 'https://dashboard.composio.dev';
const keyUrlOf = (e: CatalogEntry | undefined) => (e?.key_url && /^https:\/\//.test(e.key_url) ? e.key_url : COMPOSIO_HOME);

const btnShape =
  'inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[32px] px-3 py-1 rounded-lg text-meta font-medium transition-colors disabled:opacity-50';
const btn = `${btnShape} focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500`;
const quietBtn = `${btn} border border-zinc-700 bg-zinc-800/80 text-zinc-100 hover:bg-zinc-700 hover:border-zinc-600`;
const primaryBtn = `${btnShape} kw-focus bg-sky-600 text-white hover:bg-sky-700`;
const linkBtn =
  'inline-flex items-center gap-1 min-h-[44px] sm:min-h-[32px] text-meta font-medium text-sky-300 hover:text-sky-200 underline-offset-2 hover:underline rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500';
const field =
  'w-full min-h-[40px] sm:min-h-[36px] px-2.5 py-1.5 bg-zinc-950 border border-zinc-800 rounded-lg text-meta text-zinc-100 placeholder:text-zinc-500 focus:border-sky-500 [&:not([aria-invalid=true])]:outline-none aria-[invalid=true]:border-bad';
const sectionTitle = 'text-meta font-semibold text-zinc-300';

const errText = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

export const AppMark: React.FC<{ name: string; size?: number; tint?: string }> = ({ name, size = 36, tint = 'text-sky-100' }) => (
  <span
    aria-hidden="true"
    data-app-mark-tint={tint}
    className={`shrink-0 inline-flex items-center justify-center rounded-lg font-semibold ${tint} border border-sky-400/20`}
    style={{ background: TILE_BG, width: size, height: size, fontSize: size * 0.36 }}
  >
    {appInitials(name)}
  </span>
);

// ── The Connect sheet ────────────────────────────────────────────────────────────────────────

export interface ConnectApi {
  addComposio: (body: { url?: string; api_key?: string; enabled: boolean }) => Promise<{ connection_id: string }>;
  connect: (slug: string) => Promise<{ redirect_url: string }>;
  give: (serverId: string, kwantIds: string[], chosen: string[]) => Promise<void>;
  botsWith: (serverId: string, kwantIds: string[]) => Promise<string[]>;
}

const defaultConnectApi: ConnectApi = {
  addComposio: (b) => connectionsApi.addComposio(b),
  connect: (slug) => connectionsApi.connectComposioApp(slug),
  give: (s, k, c) => giveServerTo(s, k, c),
  botsWith: (s, k) => botsWithServer(s, k),
};

export interface ConnectSheetProps {
  /** The app being connected; null sets up Composio on its own. */
  app: AppTile | null;
  /** Composio's catalogue entry: added or not, and what kwant can do with it. */
  composio: CatalogEntry;
  kwants: Kwant[];
  /** The bot list didn't load: an empty `kwants` is then not "no bots yet". */
  kwantsFailed?: boolean;
  spaceName: string;
  spaceMode?: string;
  onClose: () => void;
  /** After the bots have it: which app (null: Composio itself) and the names of the bots that have it now. */
  onDone: (result: { app: AppTile | null; who: string[] }) => void;
  api?: ConnectApi;
  phone?: boolean;
  /** Tests and screenshots: start with these filled in. */
  initial?: { key?: string; picked?: string[]; opened?: boolean; error?: string; choosing?: boolean };
}

/** One numbered step of the sheet. Outside the sheet, so typing in a step keeps its focus.
 * `n` is the step's key (errors, tests); `label` is the number shown (null: a lone step, no number). */
const Step: React.FC<{ n: 1 | 2 | 3; label?: number | null; title: string; done: boolean; error: string | null; errorInChildren?: boolean; children: React.ReactNode }> = ({
  n,
  label = n,
  title,
  done,
  error,
  errorInChildren,
  children,
}) => (
  <li className="flex gap-3" data-sheet-step={n} data-step-label={label ?? undefined} data-done={done || undefined}>
    {label !== null && (
      <span
        aria-hidden="true"
        className={`shrink-0 mt-0.5 w-6 h-6 rounded-full inline-flex items-center justify-center text-meta font-semibold ${
          done ? 'bg-ok/20 text-ok border border-ok/40' : 'bg-zinc-800 text-zinc-200 border border-zinc-700'
        }`}
      >
        {done ? <Check size={12} /> : label}
      </span>
    )}
    <div className="min-w-0 flex-1 space-y-2">
      <p className="text-meta font-medium text-zinc-100">
        {label !== null && <span className="sr-only">Step {label}{done ? ', done' : ''}: </span>}
        {title}
      </p>
      {children}
      {error && !errorInChildren && (
        <p role="alert" className="px-3 py-2 rounded-lg border border-bad/30 bg-bad/10 text-meta text-bad" data-sheet-error={n}>
          {error}
        </p>
      )}
    </div>
  </li>
);

export const ConnectSheet: React.FC<ConnectSheetProps> = ({ app, composio, kwants, kwantsFailed, spaceName, spaceMode, onClose, onDone, api = defaultConnectApi, phone, initial = {} }) => {
  const id = useId();
  const rootRef = useRef<HTMLDivElement>(null);
  const phoneLayout = usePhoneLayout();
  const isPhone = phone ?? phoneLayout;
  // Rendered into <body> once mounted, so it sits above Settings' own layer and the phone install hint.
  // The focus trap starts there too, on the element that stays.
  const [inBody, setInBody] = useState(false);
  useEffect(() => setInBody(true), []);
  useEscapeLayer(rootRef, inBody, onClose, { modal: true });
  const slide = useSheetSlide(rootRef, isPhone, onClose);

  // Composio set up already (or just now, if giving it to bots failed after): skip to the app.
  const [serverId, setServerId] = useState<string | null>(composio.added ? serverIdOf(composio.connection_id) : null);
  const ready = composio.added;
  const [key, setKey] = useState(initial.key ?? '');
  const [addingKey, setAddingKey] = useState(false);
  const keyRef = useRef<HTMLInputElement>(null);
  const sending = useFocusAfterFailure();
  const [showKey, setShowKey] = useState(false);
  // 36f: a first connect starts with every bot in the space ticked, unless a chat card passed its own bot.
  // Once Composio is set up the sheet starts from the bots that have it now (the effect below).
  const passedPicks = !!initial.picked?.length;
  const allIds = kwants.map((k) => k.id);
  const [picked, setPicked] = useState<string[]>(passedPicks ? initial.picked! : ready ? initial.picked ?? [] : allIds);
  const [touched, setTouched] = useState(false);
  // The bot list can arrive after the sheet opens: keep "every bot" until the person changes a tick.
  useEffect(() => {
    if (!ready && !passedPicks && !touched) setPicked(allIds);
  }, [allIds.join(',')]); // eslint-disable-line react-hooks/exhaustive-deps
  // With 2 or more bots, a first connect folds the chips behind "Choose bots".
  const fold = !ready && kwants.length > 1;
  const notLoaded = !!kwantsFailed && kwants.length === 0;
  const [choosing, setChoosing] = useState(!!initial.choosing);
  const [pickedLoaded, setPickedLoaded] = useState(!ready || !!initial.picked);
  const [error, setError] = useState<{ step: 1 | 2 | 3; text: string; wrongKey?: boolean } | null>(initial.error ? { step: 1, text: initial.error, wrongKey: true } : null);
  const keyUrl = keyUrlOf(composio);
  const [saving, setSaving] = useState(false);
  const [signingIn, setSigningIn] = useState(false);
  const [signInOpened, setSignInOpened] = useState(false);

  // Already set up: start from the bots that have Composio now (the sheet changes, not adds).
  useEffect(() => {
    if (!ready || !serverId || initial.picked) return;
    let live = true;
    api.botsWith(serverId, kwants.map((k) => k.id)).then(
      (ids) => live && (setPicked(ids), setPickedLoaded(true)),
      () => live && setPickedLoaded(true),
    );
    return () => {
      live = false;
    };
  }, [ready, serverId]); // eslint-disable-line react-hooks/exhaustive-deps

  const title = app ? `Connect ${app.name}` : ready ? 'Choose bots for Composio' : 'Add Composio';
  // The sign-in step: before setup it waits for the key (step 2); once Composio is added it's step 1.
  const signInStep: 1 | 2 = ready ? 1 : 2;
  const chosenBots = kwants.filter((k) => picked.includes(k.id));
  const whoLine =
    picked.length === 0
      ? ready
        ? 'No bot has it. Tick the ones that should.'
        : 'None until you tick one.'
      : fold && chosenBots.length === kwants.length
        ? `All ${kwants.length} bots in ${spaceName} get it, turned on.`
        : fold && chosenBots.length > 3
          ? `${chosenBots.length} of ${kwants.length} bots get it, turned on.`
          : `${listNames(chosenBots.map((k) => k.name))} ${chosenBots.length === 1 ? 'gets' : 'get'} it, turned on.`;
  const approval = approvalLine(app?.acts ?? 'Send, post or change things', chosenBots, spaceMode);
  const toggle = (kid: string) => (
    setTouched(true), setPicked((p) => (p.includes(kid) ? p.filter((x) => x !== kid) : [...p, kid])), setError((x) => (x?.step === 3 ? null : x))
  );

  const signIn = async () => {
    if (!app) return;
    const tab = typeof window !== 'undefined' && !inDesktopApp() ? window.open('', '_blank') : null;
    if (tab) tab.opener = null;
    setSigningIn(true);
    setError(null);
    try {
      const { redirect_url } = await api.connect(app.slug);
      if (tab) tab.location.href = redirect_url;
      else if (inDesktopApp()) window.location.assign(redirect_url);
      else window.open(redirect_url, '_blank', 'noopener,noreferrer');
      setSignInOpened(true);
    } catch (e) {
      tab?.close();
      // 409: Composio refused the saved key. Anything else (502, no answer) is Composio being down or slow.
      const keyRefused = (e as { status?: number } | null)?.status === 409;
      setError({
        step: signInStep,
        text: keyRefused
          ? `Composio didn’t accept your saved key, so the ${app.name} sign-in can’t start. Replace the key in Plugins & MCPs, under Composio.`
          : `Composio couldn’t be reached, so the ${app.name} sign-in didn’t open. Try again in a minute.`,
      });
    } finally {
      setSigningIn(false);
    }
  };

  /** Step 1 before setup: saves the key (off, for nobody yet); the server checks it with Composio. */
  const addKey = async (): Promise<string | null> => {
    if (serverId) return serverId;
    if (!key.trim()) {
      setError({ step: 1, text: 'Paste your Composio API key first.', wrongKey: true });
      return null;
    }
    const refocus = sending(rootRef.current);
    setAddingKey(true);
    setError(null);
    try {
      const r = await api.addComposio({ api_key: key.trim(), enabled: false });
      const sid = serverIdOf(r.connection_id);
      if (!sid) {
        setError({ step: 1, text: 'Composio was added, but kwant didn’t say which server it is. Find it in the Connected list.' });
        refocus(() => keyRef.current);
        return null;
      }
      setServerId(sid);
      return sid;
    } catch (err) {
      setError({ step: 1, text: composioErrorText(err), wrongKey: composioKeyRefused(err) });
      refocus(() => keyRef.current);
      return null;
    } finally {
      setAddingKey(false);
    }
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    let sid = serverId;
    if (!sid && !key.trim()) return setError({ step: 1, text: 'Paste your Composio API key first.', wrongKey: true });
    if (picked.length === 0 && !ready) return setChoosing(true), setError({ step: 3, text: 'Tick at least one bot. Only the bots you tick can use it.' });
    const refocus = sending(rootRef.current);
    setSaving(true);
    try {
      if (!sid) {
        sid = await addKey();
        if (!sid) return;
      }
      try {
        await api.give(sid, kwants.map((k) => k.id), picked);
      } catch (err) {
        const why = errText(err).replace(/\.$/, '');
        setError({ step: 3, text: ready ? `Giving it to your bots didn’t work: ${why}. Try again.` : `Composio is added, but giving it to your bots didn’t work: ${why}. Try again.` });
        refocus(() => rootRef.current?.querySelector<HTMLElement>('[data-sheet-submit]'));
        return;
      }
      onDone({ app, who: chosenBots.map((k) => k.name) });
    } finally {
      setSaving(false);
    }
  };

  const stepDone = (n: 1 | 2 | 3) =>
    n === 3 ? picked.length > 0 : n === signInStep ? signInOpened : !!serverId;
  const stepProps = (n: 1 | 2 | 3) => ({ n, done: stepDone(n), error: error?.step === n ? error.text : null });

  const panel = isPhone
    ? 'absolute inset-x-0 bottom-0 max-h-[92vh] rounded-t-2xl border-t'
    : 'absolute right-0 top-0 h-full w-full max-w-[460px] border-l';

  // The bot chips: shown as they are, or behind "Choose bots" on a first connect.
  const chips = <BotChips kwants={kwants} picked={picked} onToggle={toggle} legend={`Bots in ${spaceName}`} />;

  const sheet = (
    <div className="fixed inset-0 z-[60]" data-connect-sheet={app?.slug ?? 'composio'}>
      <div className="absolute inset-0 bg-scrim" aria-hidden="true" onClick={onClose} />
      <div ref={rootRef} role="dialog" aria-modal="true" aria-labelledby={`${id}-t`} tabIndex={-1} className={`${panel} flex flex-col focus:outline-none bg-zinc-900 border-zinc-800 shadow-2xl`}>
        {isPhone && <SheetHandle slide={slide} />}
        <div {...slide} className="flex items-start gap-3 px-4 sm:px-5 pt-4 pb-3 border-b border-zinc-800">
          {app ? <AppMark name={app.name} tint={app.tint} /> : <AppMark name="Composio" />}
          <div className="min-w-0 flex-1">
            <h2 id={`${id}-t`} className="text-ui font-semibold text-zinc-100">
              {title}
            </h2>
            <p className="text-meta text-zinc-400">{!ready ? 'Takes about a minute' : app ? 'Composio is set up, so this takes a minute' : 'Picked bots can use every app on your Composio'}</p>
          </div>
          <button type="button" onClick={onClose} aria-label="Close" className="inline-flex items-center justify-center w-11 h-11 sm:w-8 sm:h-8 -mr-2 sm:-mr-1 rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500">
            <X size={17} />
          </button>
        </div>

        <form onSubmit={submit} noValidate className="flex-1 min-h-0 flex flex-col" aria-label={title}>
          <div className="flex-1 min-h-0 overflow-y-auto px-4 sm:px-5 py-4 space-y-4">
            <div className="rounded-xl border border-zinc-800 bg-zinc-950/60 p-3 space-y-2" data-sheet-can>
              <p className="text-meta font-medium text-zinc-200">Your bots will be able to</p>
              <ul className="space-y-1">
                {(app?.can ?? ['Use the apps you connect on Composio']).map((c) => (
                  <li key={c} className="flex items-start gap-2 text-meta text-zinc-300">
                    <Check size={13} className="mt-px shrink-0 text-ok" aria-hidden="true" />
                    {c}
                  </li>
                ))}
                <li className={`flex items-start gap-2 text-meta ${approval.tone === 'ok' ? 'text-zinc-300' : 'text-warn'}`} data-sheet-approval={approval.tone}>
                  <span aria-hidden="true" className={`mt-1 shrink-0 w-2 h-2 rounded-full ${approval.tone === 'ok' ? 'bg-sky-400' : 'bg-warn'}`} />
                  {approval.text}
                </li>
              </ul>
              <p className="text-meta text-zinc-400">
                Through Composio, a service with a free plan. {app ? `Your ${app.name} sign-in stays on Composio’s servers, not in kwant.` : 'Your app sign-ins stay on Composio’s servers, not in kwant.'}
              </p>
            </div>

            <ol className="space-y-4" aria-label="Steps">
              {!ready && (
                <Step {...stepProps(1)} errorInChildren title="Add your free Composio key">
                  <p className="text-meta text-zinc-400">kwant bots use Composio to sign in to apps; the key is free. Add it once for every app you connect.</p>
                  <div className="flex items-center justify-between gap-2">
                    <label htmlFor={`${id}-key`} className="text-meta font-medium text-zinc-300">
                      Composio API key
                    </label>
                    <a href={keyUrl} target="_blank" rel="noopener noreferrer" className={linkBtn} data-sheet-key-link>
                      Get a free key <ExternalLink size={12} aria-hidden="true" />
                      <span className="sr-only">(opens in a new tab)</span>
                    </a>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <div className="relative flex-1 min-w-[12rem]">
                      <input
                        ref={keyRef}
                        id={`${id}-key`}
                        className={`${field} pr-11`}
                        type={showKey ? 'text' : 'password'}
                        autoComplete="off"
                        spellCheck={false}
                        placeholder="Paste your key"
                        value={key}
                        readOnly={!!serverId || addingKey}
                        onChange={(e) => (setKey(e.target.value), setError((x) => (x?.step === 1 ? null : x)))}
                        aria-describedby={error?.step === 1 ? `${id}-key-e ${id}-key-h` : `${id}-key-h`}
                        aria-invalid={error?.wrongKey || undefined}
                      />
                      <button
                        type="button"
                        onClick={() => setShowKey((v) => !v)}
                        aria-label={showKey ? 'Hide key' : 'Show key'}
                        aria-pressed={showKey}
                        className="absolute right-0 top-0 h-full w-11 inline-flex items-center justify-center text-zinc-400 hover:text-zinc-200 rounded-r-lg focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
                      >
                        {showKey ? <EyeOff size={15} aria-hidden="true" /> : <Eye size={15} aria-hidden="true" />}
                      </button>
                    </div>
                    {serverId ? (
                      <span className="inline-flex items-center gap-1 text-meta text-ok" data-sheet-key-added>
                        <Check size={13} aria-hidden="true" /> Key added
                      </span>
                    ) : (
                      <button type="button" className={quietBtn} onClick={() => void addKey()} disabled={addingKey || !key.trim()} data-sheet-add-key>
                        {addingKey && <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
                        {addingKey ? 'Checking your key…' : 'Add key'}
                      </button>
                    )}
                  </div>
                  {error?.step === 1 && (
                    <p id={`${id}-key-e`} role="alert" className="px-3 py-2 rounded-lg border border-bad/30 bg-bad/10 text-meta text-bad" data-sheet-error={1}>
                      {error.text}{' '}
                      <a href={keyUrl} target="_blank" rel="noopener noreferrer" className="text-sky-300 hover:underline">
                        Open your API keys ↗
                      </a>
                    </p>
                  )}
                  <p id={`${id}-key-h`} className="text-meta text-zinc-400">
                    Free plan: 10,000 tool calls a month. Kept on this computer and never shown again.
                  </p>
                </Step>
              )}
              {app && (
                <Step {...stepProps(signInStep)} title={`Sign in to ${app.name}`}>
                    {composio.can_connect || (!ready && serverId) ? (
                      <>
                        <p className="text-meta text-zinc-400">Opens {app.name}’s own sign-in on Composio {inDesktopApp() ? 'in your browser' : 'in a new tab'}. Come back here when it says you’re connected.</p>
                        <button type="button" className={quietBtn} onClick={signIn} disabled={signingIn || (!ready && !serverId)} data-sheet-signin>
                          {signingIn ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <ExternalLink size={12} aria-hidden="true" />}
                          {signInOpened ? `Open ${app.name} sign-in again` : `Sign in to ${app.name}`}
                        </button>
                        {signInOpened && <p className="text-meta text-ok">Opened. Finish there, then choose the bots below.</p>}
                      </>
                    ) : !ready ? (
                      <p className="text-meta text-zinc-400">Add your key first, then sign in to {app.name} here.</p>
                    ) : (
                      <p className="text-meta text-zinc-400">
                        Sign in to {app.name} on{' '}
                        <a href={keyUrl} target="_blank" rel="noopener noreferrer" className="text-sky-300 hover:underline focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 rounded">
                          your Composio dashboard ↗
                        </a>
                        . To sign in from here instead, add your Composio API key under Composio on this page.
                      </p>
                    )}
                </Step>
              )}
              <Step {...stepProps(3)} label={ready ? (app ? 2 : null) : app ? 3 : 2} title="Which bots get it?">
                {!pickedLoaded ? (
                  <p className="flex items-center gap-2 text-meta text-zinc-400">
                    <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> Checking which bots have it…
                  </p>
                ) : notLoaded ? (
                  <p role="status" className="text-meta text-zinc-400">Couldn’t load bots.</p>
                ) : kwants.length === 0 ? (
                  <p className="text-meta text-zinc-400">{spaceName} has no bots yet. Make one first, then come back.</p>
                ) : fold ? (
                  <>
                    <div className="flex flex-col items-start gap-1" data-sheet-who>
                      <div className="flex items-center gap-2">
                        {chosenBots.length > 0 && (
                          <span aria-hidden="true" className="inline-flex shrink-0 -space-x-1" data-sheet-who-faces>
                            {chosenBots.slice(0, 5).map((k) => (
                              <span key={k.id} className="inline-flex rounded-full ring-2 ring-zinc-900 bg-zinc-800">
                                <ModernAvatar role={k.avatar_sprite} name={k.name} size={20} kwantId={k.id} />
                              </span>
                            ))}
                          </span>
                        )}
                        <p className="min-w-0 text-meta text-zinc-200" aria-live="polite" data-sheet-who-line>
                          {whoLine}
                        </p>
                      </div>
                      <button
                        type="button"
                        className={linkBtn}
                        aria-expanded={choosing}
                        aria-controls={`${id}-bots`}
                        onClick={() => setChoosing((v) => !v)}
                        data-sheet-choose
                      >
                        Choose bots
                        <ChevronRight size={13} aria-hidden="true" className={`transition-transform motion-reduce:transition-none ${choosing ? 'rotate-90' : ''}`} />
                      </button>
                    </div>
                    <div id={`${id}-bots`} hidden={!choosing} data-sheet-bots>
                      {chips}
                    </div>
                  </>
                ) : (
                  chips
                )}
                {!fold && !notLoaded && <p className="text-meta text-zinc-400">{whoLine}</p>}
                <p className="text-meta text-zinc-300" data-sheet-one-connection>
                  Composio is one connection: the bots that get it can use every app on it{app ? `, not only ${app.name}` : ''}.
                </p>
              </Step>
            </ol>
          </div>
          <div className="flex flex-wrap gap-2 px-4 sm:px-5 py-3 border-t border-zinc-800 bg-zinc-900" style={isPhone ? { paddingBottom: 'max(0.75rem, env(safe-area-inset-bottom))' } : undefined}>
            <button type="submit" className={`${primaryBtn} ${isPhone ? 'flex-1' : ''}`} disabled={saving || !pickedLoaded} data-sheet-submit>
              {saving && <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
              {ready ? 'Save' : title}
            </button>
            <button type="button" className={quietBtn} onClick={onClose}>
              Cancel
            </button>
          </div>
        </form>
      </div>
    </div>
  );
  return inBody ? createPortal(sheet, document.body) : sheet;
};

// ── The page ─────────────────────────────────────────────────────────────────────────────────

export interface AppsAccountsProps {
  spaceName: string;
  spaceMode?: string;
  kwants: Kwant[];
  /** The bot list didn't load (see ConnectSheetProps). */
  kwantsFailed?: boolean;
  /** Where to open: the top, or AI accounts. */
  section?: AppsSection;
  /** Changes when the same section is asked for again, to scroll there again. */
  sectionSeq?: number;
  /** With section 'accounts': the account (profile id) to scroll to and focus, e.g. from a gave-up notice's Update key. */
  focusAccount?: string;
  /** Bumped to open "Sign in with Claude" (it's inside Manage AI accounts). */
  focusClaudeSignIn?: number;
  /** Sign-ins and settings: each AI's sign-in, install and API keys (the old Accounts tab, without its order).
   * Gets the page's own engines and accounts, so both stay in step. */
  manageAccounts: (shared: { engines: EnginesApi; accounts: ProfilesState; signInEnds: SignInAgain }) => React.ReactNode;
  /** Every fresh accounts list, so bot pickers stay current. */
  onProfilesChanged?: (profiles: Profile[]) => void;
  /** The line that opens Plugins & MCPs. */
  pluginsLine?: React.ReactNode;
  /** Tests and screenshots. */
  data?: ConnectionsList | null;
  profiles?: Profile[] | null;
  engines?: EngineInfo[] | null;
}

// An older server (or an empty reply) may leave out a list; treat it as empty rather than crash.
export const tidyList = (d: Partial<ConnectionsList> | null | undefined): ConnectionsList =>
  ({ ...(d && !Array.isArray(d) ? d : {}), connections: Array.isArray(d?.connections) ? d!.connections : [], catalog: Array.isArray(d?.catalog) ? d!.catalog : [] }) as ConnectionsList;

/** An account whose key is replaced in its own card (Replace key): an API key, or a custom server's key. */
export const hasReplaceableKey = (a: Pick<Profile, 'kind' | 'has_key'>): boolean => a.has_key && (a.kind === 'api_key' || a.kind === 'custom_api');

type Load = { state: 'loading' } | { state: 'error'; text: string } | { state: 'token' } | { state: 'ok'; data: ConnectionsList };

export const AppsAccounts: React.FC<AppsAccountsProps> = (p) => {
  const { hosted } = useHosted();
  const [load, setLoad] = useState<Load>(p.data ? { state: 'ok', data: tidyList(p.data) } : { state: 'loading' });
  const profilesHook = useProfiles(p.profiles === undefined, p.onProfilesChanged);
  const profiles = p.profiles !== undefined ? p.profiles : profilesHook.profiles;
  const enginesHook = useEngines(p.engines === undefined);
  const engines = p.engines !== undefined ? p.engines : enginesHook.engines;
  const accountsState: ProfilesState = p.profiles !== undefined ? { profiles: p.profiles, error: null, reload: async () => {} } : profilesHook;
  const enginesState: EnginesApi = p.engines !== undefined ? { ...enginesHook, engines: p.engines } : enginesHook;
  const [manageOpen, setManageOpen] = useState(!!p.focusClaudeSignIn);
  const accountsRef = useRef<HTMLElement>(null);
  const manageRef = useRef<HTMLDetailsElement>(null);
  const alive = useRef(true);
  const fixed = p.data !== undefined;

  const reload = useCallback(async (): Promise<ConnectionsList | null> => {
    if (fixed) return p.data ? tidyList(p.data) : null;
    try {
      const data = tidyList(await connectionsApi.list());
      if (alive.current) setLoad({ state: 'ok', data });
      return data;
    } catch (e) {
      if (!alive.current) return null;
      if (e instanceof ConnectionsError && e.status === 401) setLoad({ state: 'token' });
      else setLoad({ state: 'error', text: errText(e) });
      return null;
    }
  }, [fixed]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    alive.current = true;
    reload();
    window.addEventListener(PERSON_SIGNED_IN_EVENT, reload);
    return () => {
      alive.current = false;
      window.removeEventListener(PERSON_SIGNED_IN_EVENT, reload);
    };
  }, [reload]);

  // sign-in-ends-soon: the same rule as the Needs you item. An item put away still shows on its row here.
  const { hints } = useSignInEnds(profiles, engines, p.kwants);
  // Opened from that item: "Sign-ins and settings" at the account, its own "Sign in again" focused. Once a visit:
  // the dates load after the page does, and the sign-in itself makes the hint go away again.
  const endsHere = p.section === 'accounts' && !!p.focusAccount && !!hints[p.focusAccount];
  const landedAt = useRef<number | null>(null);
  useEffect(() => {
    if (!endsHere || load.state === 'loading' || landedAt.current === (p.sectionSeq ?? 0)) return;
    landedAt.current = p.sectionSeq ?? 0;
    openManageAt(p.focusAccount!);
  }, [endsHere, p.sectionSeq, load.state]); // eslint-disable-line react-hooks/exhaustive-deps

  // Opened at a section: scroll there once it's drawn.
  useEffect(() => {
    if (endsHere) return;
    // An account whose key needs replacing (a gave-up notice's Update key): its key is only in
    // "Sign-ins and settings", so open that and land on the account's Replace key (#1798, QA 1).
    const target = p.section === 'accounts' && p.focusAccount ? profiles?.find((a) => a.id === p.focusAccount) : undefined;
    if (target && hasReplaceableKey(target)) {
      openManageAt(target.id);
      return;
    }
    const row = p.focusAccount ? accountsRef.current?.querySelector<HTMLElement>(`[data-account="${CSS.escape(p.focusAccount)}"]`) : null;
    if (p.section === 'accounts' && row) {
      scrollInScroller(row, 'center');
      row.querySelector<HTMLElement>('button:not([disabled])')?.focus({ preventScroll: true });
    } else if (p.section === 'accounts' && accountsRef.current) scrollInScroller(accountsRef.current, 'start');
  }, [p.section, p.sectionSeq, p.focusAccount, load.state === 'ok', !!profiles]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!p.focusClaudeSignIn) return;
    setManageOpen(true);
    manageRef.current?.scrollIntoView({ block: 'start' });
  }, [p.focusClaudeSignIn]);

  const data = load.state === 'ok' ? load.data : null;

  // The server names bots on auto on every engine's main account; `pinnedOnly` keeps the bots pinned to an engine.
  const usedByOf = (profileId: string, pinnedOnly = false) =>
    (data?.connections.find((c) => c.id === `account:${profileId}`)?.used_by ?? [])
      .filter((u) => {
        const bot = p.kwants.find((k) => k.id === u.id);
        return !pinnedOnly || !bot || parsePick(bot.preferred_model).family !== 'auto';
      })
      .map((u) => u.name);
  // Only accounts a bot relies on: used and broken, pinned, or anything broken when nothing is used (31a).
  const split = profiles ? accountGroups(failoverOrder(profiles), (a) => engines?.find((e) => e.id === cardOf(a))) : null;
  const usedIds = split ? split.used.map((a) => a.id) : [];
  const notSetUpIds = split ? split.notUsed.filter((x) => x.reason === 'not_installed').map((x) => x.p.id) : [];
  const pinnedIds = (profiles ?? []).filter((a) => usedByOf(a.id, true).length > 0).map((a) => a.id);
  const needs = data ? accountsNeedingYou(data.connections, usedIds, pinnedIds, notSetUpIds) : 0;
  /** Opens "Sign-ins and settings", at one AI's card when given: its existing sign-in or set-up. */
  const afterRender = useAfterRender();
  const openManage = (engineCard?: string) => {
    setManageOpen(true);
    // After the render that opens the section, so its cards are there to scroll to and focus.
    afterRender(() => {
      const card = engineCard ? manageRef.current?.querySelector<HTMLElement>(`[data-engine="${CSS.escape(engineCard)}"]`) : null;
      (card ?? manageRef.current)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      card?.querySelector<HTMLElement>('button:not([disabled]), a[href]')?.focus({ preventScroll: true });
    });
  };
  /** Opens "Sign-ins and settings" at one account's card and focuses its "Sign in again" while its sign-in ends soon,
   * else its key button (Replace key). */
  const openManageAt = (profileId: string) => {
    setManageOpen(true);
    afterRender(() => {
      const card = manageRef.current?.querySelector<HTMLElement>(`[data-profile-id="${CSS.escape(profileId)}"]`);
      if (!card) return manageRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      scrollInScroller(card, 'center');
      (card.querySelector<HTMLElement>('[data-sign-in-again]:not([disabled])') ?? card.querySelector<HTMLElement>('[data-key-button]:not([disabled])') ?? card.querySelector<HTMLElement>('button:not([disabled])'))?.focus({ preventScroll: true });
    });
  };
  /** Signed in again: focus goes back to the account's row, which stays when its button goes. */
  const signedInAgain = (profileId: string) =>
    afterRender(() => {
      const row = accountsRef.current?.querySelector<HTMLElement>(`[data-account-order] [data-account="${CSS.escape(profileId)}"]`);
      if (!row) return;
      scrollInScroller(row, 'center');
      row.querySelector<HTMLElement>('[data-row-menu]')?.focus({ preventScroll: true });
    });
  const reloadAccounts = async () => {
    await Promise.all([accountsState.reload(), enginesState.reload(), reload()]);
  };

  return (
    <div className="space-y-6" data-apps-accounts>
      <p className="text-meta text-zinc-400">{hosted ? 'The AI your bots think with.' : 'The AI your bots think with, and dictation.'}</p>

      {p.pluginsLine}

      {load.state === 'error' && (
        <div role="alert" className="flex flex-wrap items-center gap-2 px-3 py-2.5 rounded-xl border border-bad/30 bg-bad/10 text-meta text-bad" data-apps-error>
          <AlertTriangle size={14} className="shrink-0" aria-hidden="true" />
          <span className="flex-1 min-w-0">Couldn’t load your accounts. {load.text}</span>
          <button type="button" className={quietBtn} onClick={() => (setLoad({ state: 'loading' }), reload())}>
            <RefreshCw size={12} aria-hidden="true" /> Try again
          </button>
        </div>
      )}
      {load.state === 'token' && (
        <div className="flex flex-wrap items-center gap-2 px-3 py-2.5 rounded-xl border border-warn/30 bg-warn/10 text-meta text-warn" data-apps-token>
          <span className="flex-1 min-w-0">Only you can see accounts. Confirm it’s you to see them.</span>
          <button type="button" className={quietBtn} onClick={requestPersonToken}>
            Confirm it’s you
          </button>
        </div>
      )}

      {/* AI accounts; on kwant Cloud the AI is the service's (H2): no accounts, keys or sign-ins. */}
      {hosted ? (
      <section ref={accountsRef} aria-labelledby="apps-ai" className="space-y-2 scroll-mt-4" data-ai-accounts data-hosted-ai>
        <h3 id="apps-ai" className={sectionTitle}>
          {KWANT_AI_LABEL}
        </h3>
        <ManagedByCloud what="The AI is included in your plan, with nothing to sign in to. Settings › All spaces › kwant AI says how it works." />
      </section>
      ) : (
      <section ref={accountsRef} aria-labelledby="apps-ai" className="space-y-2 scroll-mt-4" data-ai-accounts>
        <div className="flex items-baseline justify-between gap-2">
          <h3 id="apps-ai" className={sectionTitle}>
            AI accounts
          </h3>
          {needs > 0 && (
            <span className="text-meta font-medium text-warn" data-ai-needs>
              {needs} {needs === 1 ? 'needs' : 'need'} you
            </span>
          )}
        </div>
        {!profiles || (load.state === 'loading' && !data) ? (
          <div className="rounded-xl border border-zinc-800 bg-zinc-900/60 p-3 space-y-2" aria-hidden="true" data-ai-loading>
            <div className="h-3 w-40 rounded bg-zinc-800 animate-pulse motion-reduce:animate-none" />
            <div className="h-3 w-56 rounded bg-zinc-800 animate-pulse motion-reduce:animate-none" />
          </div>
        ) : (
          <div className="rounded-xl border border-zinc-800 bg-zinc-900/60 p-3">
            <AccountPriority
              profiles={profiles}
              engines={engines}
              spaceName={p.spaceName}
              usedBy={usedByOf}
              onChanged={reloadAccounts}
              // A key is added or replaced in its account's own card, so land on its key button.
              onSignIn={(a) => (runsOnOwnKey(a) ? openManageAt(a.id) : openManage(cardOf(a)))}
              onSetUp={(a) => openManage(cardOf(a))}
              onAddAccount={() => openManage()}
              onEngineOn={(id) => enginesState.setEnabled(id, true)}
              onEngineOff={(id) => enginesState.setEnabled(id, false)}
              endHints={hints}
              // Its card below has the same button: one of them at a time.
              onSignInAgain={manageOpen ? undefined : (a) => openManageAt(a.id)}
            />
          </div>
        )}
        <details
          ref={manageRef}
          open={manageOpen}
          onToggle={(e) => setManageOpen((e.target as HTMLDetailsElement).open)}
          className="group rounded-xl border border-zinc-800 scroll-mt-4"
          data-manage-accounts
        >
          <summary className="flex items-center gap-2 min-h-[44px] px-3 cursor-pointer list-none text-meta font-medium text-zinc-300 hover:text-zinc-100 rounded-xl focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500">
            <ChevronRight size={14} className="transition-transform group-open:rotate-90 motion-reduce:transition-none" aria-hidden="true" />
            Sign-ins and settings
            <span className="font-normal text-zinc-500">· add an account or an API key</span>
          </summary>
          {manageOpen && <div className="px-3 pb-3 space-y-3">{p.manageAccounts({ engines: enginesState, accounts: accountsState, signInEnds: { hints, onDone: signedInAgain } })}</div>}
        </details>
      </section>
      )}

    </div>
  );
};

export type { Connection };
export { GiveError };
