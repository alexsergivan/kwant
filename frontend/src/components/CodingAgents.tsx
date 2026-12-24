import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { useFocusAfterRender } from '../focusAfterRender';
import { AlertTriangle, Check, ChevronDown, Copy, Loader2, Plus, RotateCcw, TerminalSquare } from 'lucide-react';
import {
  AgentCall,
  AgentConnection,
  ConnectionError,
  Created,
  limitText,
  NAME_MAX,
  NewConnection,
  READ_LIMIT_MS,
  SETUP_TOOLS,
  SetupTool,
  TOKEN_WARNING,
  agentConnectionsApi,
  botsLine,
  callLine,
  callTime,
  createBody,
  lastUsed,
  nameError,
  readWithin,
  serverUrl,
  setupSnippets,
  shortDate,
  spacesLine,
} from '../agentConnections';
import { copyText } from '../copyText';
import { spacesApi } from '../spaces';

export interface ScopeSpace {
  id: string;
  name: string;
  bots: Array<{ id: string; name: string }>;
  /** Set while `bots` isn't the server's answer: they didn't load, or Retry is asking again. */
  botsState?: 'loading' | 'failed';
}

const errText = (e: unknown, fallback: string) => (e instanceof ConnectionError || e instanceof Error ? e.message : fallback);
/** For a list: the server's sentence or ours, never the browser's ("The operation was aborted"). */
const readErrText = (e: unknown, fallback: string) => (e instanceof ConnectionError ? e.message : fallback);

const btn =
  'inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[36px] px-3 rounded-lg text-meta font-medium transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 disabled:opacity-50';
const quiet = `${btn} text-zinc-300 border border-zinc-800 hover:bg-zinc-800 hover:text-zinc-100`;
const primary = `${btn} text-white bg-sky-600 hover:bg-sky-700`;

/** A Copy button that says Copied (or Couldn’t copy) for two seconds. Copies only on click; nothing is kept. */
export const CopyButton: React.FC<{ text: string; label: string }> = ({ text, label }) => {
  const [copied, setCopied] = useState<'ok' | 'failed' | null>(null);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(null), 2000);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <button
      type="button"
      aria-label={copied === 'ok' ? `${label} copied` : copied === 'failed' ? `Couldn’t copy ${label}` : `Copy ${label}`}
      onClick={async () => setCopied((await copyText(text)) ? 'ok' : 'failed')}
      className={`${quiet} shrink-0`}
    >
      {copied === 'ok' ? <Check size={13} className="text-ok" aria-hidden="true" /> : <Copy size={13} className={copied === 'failed' ? 'text-bad' : undefined} aria-hidden="true" />}
      {copied === 'ok' ? 'Copied' : copied === 'failed' ? 'Couldn’t copy' : 'Copy'}
    </button>
  );
};

export const CodeBox: React.FC<{ text: string; label: string }> = ({ text, label }) => (
  <div className="flex items-start gap-2 rounded-lg border border-zinc-800 bg-zinc-950 p-2">
    <pre
      tabIndex={0}
      aria-label={label}
      className="flex-1 min-w-0 overflow-x-auto whitespace-pre text-meta leading-relaxed font-mono text-zinc-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 rounded"
    >
      {text}
    </pre>
    <CopyButton text={text} label={label} />
  </div>
);

/** The one view that shows the token: copy it, set up a tool, then Done forgets it. */
export const TokenReveal: React.FC<{ name: string; token: string; origin: string | null; onDone: () => void }> = ({ name, token, origin, onDone }) => {
  const [tool, setTool] = useState<SetupTool>('claude');
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => head.current?.focus(), []);
  const server = serverUrl(origin);
  const picked = SETUP_TOOLS.find((t) => t.id === tool) ?? SETUP_TOOLS[0];
  const snippets = setupSnippets(tool, server, token);
  return (
    <section aria-labelledby="agent-token-h" className="space-y-3 rounded-xl border border-sky-500/30 bg-sky-500/5 p-3" data-agent-token-view>
      <h4 id="agent-token-h" ref={head} tabIndex={-1} className="text-meta font-semibold text-zinc-100 focus:outline-none">
        {name} is connected. Copy its token now.
      </h4>
      <div className="flex items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-950 p-2">
        <code className="flex-1 min-w-0 break-all font-mono text-meta text-zinc-100" data-agent-token aria-label="Token">
          {token}
        </code>
        <CopyButton text={token} label="token" />
      </div>
      <p className="flex items-start gap-1.5 text-meta text-warn">
        <AlertTriangle size={13} className="mt-px shrink-0" aria-hidden="true" />
        <span>{TOKEN_WARNING}</span>
      </p>
      <div className="space-y-2">
        <p id="agent-setup-label" className="text-meta font-medium text-zinc-300">
          Set up your tool
        </p>
        <div role="radiogroup" aria-labelledby="agent-setup-label" className="flex flex-wrap gap-1.5">
          {SETUP_TOOLS.map((t) => (
            <button
              key={t.id}
              type="button"
              role="radio"
              aria-checked={tool === t.id}
              onClick={() => setTool(t.id)}
              className={`${btn} border ${tool === t.id ? 'border-sky-500/60 bg-sky-500/10 text-sky-200' : 'border-zinc-800 text-zinc-400 hover:text-zinc-200'}`}
            >
              {t.label}
            </button>
          ))}
        </div>
        <p className="text-meta text-zinc-500">{picked.where}</p>
        {snippets.map((s, i) => (
          <CodeBox key={`${tool}-${i}`} text={s} label={i === 0 ? `${picked.label} setup` : `${picked.label} token line`} />
        ))}
      </div>
      <div className="flex justify-end">
        <button type="button" onClick={onDone} className={primary} data-agent-token-done>
          Done, I’ve saved it
        </button>
      </div>
    </section>
  );
};

/** The form's line while a list loads. As high as the list's first row, so nothing jumps when it arrives. */
const FormLoading: React.FC<{ text: string }> = ({ text }) => (
  <p role="status" className="flex items-center gap-2 min-h-[32px] text-meta text-zinc-500">
    <Loader2 size={12} className="shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
    <span className="min-w-0 break-words">{text}</span>
  </p>
);

/** The form's line for a list that didn't load. Retry leaves with it, so `onRetry` first puts focus somewhere that stays. */
const FormFailed: React.FC<{ text: string; onRetry: (button: HTMLButtonElement) => void }> = ({ text, onRetry }) => (
  <p role="alert" className="flex items-center gap-2 min-h-[32px] text-meta text-bad">
    <span className="flex-1 min-w-0 break-words">{text}</span>
    <button
      type="button"
      onClick={(e) => onRetry(e.currentTarget)}
      className="inline-flex shrink-0 items-center gap-1 min-h-[24px] max-md:-my-1.5 text-zinc-300 underline underline-offset-2"
    >
      <RotateCcw size={11} aria-hidden="true" /> Retry
    </button>
  </p>
);

/** Name, spaces, and all of their bots or some. */
export const NewConnectionForm: React.FC<{
  spaces: ScopeSpace[];
  /** Where the list of spaces is: still loading, failed to load, or here (and maybe empty). */
  spacesState?: Scope['kind'];
  onRetrySpaces?: () => void;
  /** Asks again for one space's bots. */
  onRetryBots?: (spaceId: string) => void;
  busy: boolean;
  error: string | null;
  onCreate: (body: NewConnection) => void;
  onCancel: () => void;
  initialSpace?: string | null;
}> = ({ spaces, spacesState = 'ready', onRetrySpaces, onRetryBots, busy, error, onCreate, onCancel, initialSpace }) => {
  const uid = useId();
  const [name, setName] = useState('');
  const [touched, setTouched] = useState(false);
  // null until the person ticks or unticks a space: till then the form uses the current space, or the first one,
  // from the list as it is now, so it can open before the spaces have loaded. [] means they unticked them all.
  const [chosen, setChosen] = useState<string[] | null>(null);
  const first = spaces.find((s) => s.id === initialSpace) ?? spaces[0];
  const spaceIds = chosen ?? (first ? [first.id] : []);
  const [allBots, setAllBots] = useState(true);
  const [botIds, setBotIds] = useState<string[]>([]);
  const nameRef = useRef<HTMLInputElement>(null);
  const spacesRef = useRef<HTMLFieldSetElement>(null);
  useEffect(() => nameRef.current?.focus(), []);
  const inScope = spaces.filter((s) => spaceIds.includes(s.id));
  const pickedBots = botIds.filter((id) => inScope.some((s) => s.bots.some((b) => b.id === id)));
  const body = createBody(name, spaceIds, allBots, pickedBots);
  const nErr = touched ? nameError(name) : null;
  const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);
  return (
    <form
      className="space-y-3 rounded-xl border border-zinc-800 bg-zinc-950/60 p-3"
      aria-label="Connect a coding agent"
      onSubmit={(e) => {
        e.preventDefault();
        setTouched(true);
        if (body && !busy) onCreate(body);
      }}
      data-agent-new
    >
      <div className="space-y-1">
        <label htmlFor={`${uid}-name`} className="block text-meta font-medium text-zinc-300">
          Name
        </label>
        <input
          id={`${uid}-name`}
          ref={nameRef}
          value={name}
          maxLength={NAME_MAX + 10}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => setTouched(true)}
          placeholder="Claude Code on my laptop"
          autoComplete="off"
          spellCheck={false}
          aria-invalid={!!nErr}
          aria-describedby={`${uid}-name-hint`}
          className={`w-full bg-zinc-950 border rounded-lg px-3 py-2 text-meta text-zinc-100 placeholder-zinc-600 focus:outline-none ${
            nErr ? 'border-bad/60 focus:border-bad' : 'border-zinc-800 focus:border-sky-500'
          }`}
        />
        <p id={`${uid}-name-hint`} className={`text-meta ${nErr ? 'text-bad' : 'text-zinc-500'}`}>
          {nErr ?? 'One per tool, so you can revoke each on its own.'}
        </p>
      </div>
      <fieldset ref={spacesRef} tabIndex={-1} className="min-w-0 space-y-1 focus:outline-none" data-agent-spaces={spacesState}>
        <legend className="text-meta font-medium text-zinc-300">Spaces it can reach</legend>
        {spacesState === 'loading' ? (
          <FormLoading text="Loading your spaces…" />
        ) : spacesState === 'failed' ? (
          <FormFailed
            text={SPACES_FAILED}
            onRetry={() => {
              spacesRef.current?.focus();
              onRetrySpaces?.();
            }}
          />
        ) : spaces.length ? (
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            {spaces.map((s) => (
              <label key={s.id} className="flex items-center gap-2 min-h-[32px] text-meta text-zinc-200 cursor-pointer">
                <input type="checkbox" className="accent-sky-500" checked={spaceIds.includes(s.id)} onChange={() => setChosen(toggle(spaceIds, s.id))} />
                {s.name}
              </label>
            ))}
          </div>
        ) : (
          <p className="text-meta text-zinc-500">No spaces to connect yet.</p>
        )}
      </fieldset>
      <fieldset className="min-w-0 space-y-1">
        <legend className="text-meta font-medium text-zinc-300">Bots it can ask</legend>
        <label className="flex items-center gap-2 min-h-[32px] text-meta text-zinc-200 cursor-pointer">
          <input type="radio" name={`${uid}-bots`} className="accent-sky-500" checked={allBots} onChange={() => setAllBots(true)} />
          All bots in these spaces
        </label>
        <label className="flex items-center gap-2 min-h-[32px] text-meta text-zinc-200 cursor-pointer">
          <input type="radio" name={`${uid}-bots`} className="accent-sky-500" checked={!allBots} onChange={() => setAllBots(false)} />
          Only the bots I pick
        </label>
        {!allBots && (
          <div className="ml-6 space-y-2" data-agent-bot-picks>
            {inScope.map((s) => (
              <div key={s.id} role="group" aria-label={`Bots in ${s.name}`} tabIndex={-1} className="focus:outline-none" data-agent-bots={s.botsState ?? 'ready'}>
                {inScope.length > 1 && <p className="text-meta text-zinc-500">{s.name}</p>}
                {s.botsState === 'loading' ? (
                  <FormLoading text={`Loading the bots in ${s.name}…`} />
                ) : s.botsState === 'failed' ? (
                  <FormFailed
                    text={`Couldn’t load the bots in ${s.name}.`}
                    onRetry={(button) => {
                      button.closest<HTMLElement>('[role="group"]')?.focus();
                      onRetryBots?.(s.id);
                    }}
                  />
                ) : s.bots.length ? (
                  <div className="flex flex-wrap gap-x-4 gap-y-1">
                    {s.bots.map((b) => (
                      <label key={b.id} className="flex items-center gap-2 min-h-[32px] text-meta text-zinc-200 cursor-pointer">
                        <input type="checkbox" className="accent-sky-500" checked={botIds.includes(b.id)} onChange={() => setBotIds((l) => toggle(l, b.id))} />
                        {b.name}
                      </label>
                    ))}
                  </div>
                ) : (
                  <p className="text-meta text-zinc-500">No bots in {s.name} yet.</p>
                )}
              </div>
            ))}
            {spacesState === 'ready' && !inScope.length && <p className="text-meta text-zinc-500">Pick a space first.</p>}
          </div>
        )}
      </fieldset>
      {error && (
        <p role="alert" className="flex items-start gap-1.5 text-meta text-bad">
          <AlertTriangle size={13} className="mt-px shrink-0" aria-hidden="true" />
          <span>{error}</span>
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <button type="button" onClick={onCancel} className={quiet}>
          Cancel
        </button>
        <button type="submit" disabled={!body || busy} aria-busy={busy} className={primary}>
          {busy && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
          Create
        </button>
      </div>
    </form>
  );
};

type Activity = { kind: 'loading' } | { kind: 'error'; message: string } | { kind: 'ready'; calls: AgentCall[] };

export const ActivityList: React.FC<{ state: Activity; onRetry: () => void; now?: Date }> = ({ state, onRetry, now }) => {
  if (state.kind === 'loading')
    return (
      <p role="status" className="flex items-center gap-2 text-meta text-zinc-500">
        <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> Loading…
      </p>
    );
  if (state.kind === 'error')
    return (
      <p role="alert" className="flex items-center gap-2 text-meta text-bad">
        <span className="flex-1">{state.message}</span>
        <button type="button" onClick={onRetry} className="inline-flex items-center gap-1 text-zinc-300 underline underline-offset-2">
          <RotateCcw size={11} aria-hidden="true" /> Retry
        </button>
      </p>
    );
  if (!state.calls.length) return <p className="text-meta text-zinc-500">Nothing yet.</p>;
  return (
    <ul className="space-y-0.5" aria-label="Recent activity">
      {state.calls.slice(0, 20).map((c, i) => (
        <li key={`${c.at}-${i}`} className="flex items-baseline gap-2 text-meta">
          <span className="w-24 shrink-0 font-mono tabular-nums text-zinc-500">{callTime(c.at, now)}</span>
          <span className={`flex-1 min-w-0 break-words ${c.outcome === 'refused' ? 'text-warn' : 'text-zinc-300'}`}>{callLine(c)}</span>
        </li>
      ))}
    </ul>
  );
};

/** One live connection: what it reaches, when it was used, its activity, and Revoke with one confirm. */
export const ConnectionRow: React.FC<{
  c: AgentConnection;
  /** null until the spaces have loaded: a name we can't look up yet is not a removed space. */
  spaceName: ((id: string) => string | undefined) | null;
  /** The same for archived spaces, null until that list is here. */
  archivedName: ((id: string) => string | undefined) | null;
  botName: (id: string) => string | undefined;
  confirming: boolean;
  revoking: boolean;
  onAskRevoke: () => void;
  onKeep: () => void;
  onRevoke: () => void;
  activity: Activity | null;
  onToggleActivity: () => void;
  onRetryActivity: () => void;
  now?: number;
}> = ({ c, spaceName, archivedName, botName, confirming, revoking, onAskRevoke, onKeep, onRevoke, activity, onToggleActivity, onRetryActivity, now }) => {
  const actId = `agent-activity-${c.id}`;
  return (
    <li className="rounded-xl border border-zinc-800 bg-zinc-950/60 p-3 space-y-2" data-agent-row={c.id}>
      <div className="flex flex-wrap items-start gap-2">
        <div className="flex-1 min-w-[12rem]">
          <p className="text-meta font-medium text-zinc-100 break-words">{c.name}</p>
          <p className="text-meta text-zinc-400 break-words">
            {spacesLine(c.space_ids, spaceName, archivedName)} · {botsLine(c.bots, botName)}
          </p>
          <p className="text-meta text-zinc-500">
            Added {shortDate(c.created_at)} · Last used {lastUsed(c.last_used_at, now)}
          </p>
        </div>
        {!confirming && (
          <button type="button" onClick={onAskRevoke} className={`${quiet} hover:text-bad`} aria-label={`Revoke ${c.name}`}>
            Revoke
          </button>
        )}
      </div>
      {confirming && (
        <div role="group" aria-label={`Revoke ${c.name}?`} className="flex flex-wrap items-center gap-2 rounded-lg border border-bad/30 bg-bad/5 p-2">
          <p className="flex-1 min-w-[12rem] text-meta text-bad">Revoke {c.name}? Its token stops working at once. Its threads stay.</p>
          <button type="button" onClick={onKeep} className={quiet} data-agent-keep>
            Keep
          </button>
          <button type="button" onClick={onRevoke} disabled={revoking} aria-busy={revoking} className={`${btn} text-bad bg-bad-soft hover:bg-bad/25`} data-agent-revoke>
            {revoking && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
            Revoke
          </button>
        </div>
      )}
      <button
        type="button"
        aria-expanded={!!activity}
        aria-controls={actId}
        onClick={onToggleActivity}
        className="inline-flex items-center gap-1 min-h-[32px] text-meta text-zinc-400 hover:text-zinc-200 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
      >
        <ChevronDown size={13} className={`transition-transform motion-reduce:transition-none ${activity ? 'rotate-180' : ''}`} aria-hidden="true" />
        Recent activity
      </button>
      {activity && (
        <div id={actId}>
          <ActivityList state={activity} onRetry={onRetryActivity} now={now === undefined ? undefined : new Date(now)} />
        </div>
      )}
    </li>
  );
};

type ListState = { kind: 'loading' } | { kind: 'error'; message: string } | { kind: 'ready'; connections: AgentConnection[]; max: number };

/** The spaces a connection can reach, for the form and the rows' names. */
type Scope = { kind: 'loading' } | { kind: 'failed' } | { kind: 'ready'; spaces: ScopeSpace[] };

const SPACES_FAILED = 'Couldn’t load your spaces.';

/** Runs one read with the page's time limit (`readWithin`). */
type Read = <T>(read: (send: typeof fetch) => Promise<T>) => Promise<T>;

/** One space's bots, for its ScopeSpace. An error, a dropped or unanswered request or an answer that isn't a list is "didn't load", never "none". */
async function loadBots(read: Read, spaceId: string): Promise<Pick<ScopeSpace, 'bots' | 'botsState'>> {
  try {
    const list: unknown = await read(async (send) => {
      const r = await send(`/api/kwants?space=${encodeURIComponent(spaceId)}`, { cache: 'no-store' });
      return r.ok ? r.json() : null;
    });
    if (Array.isArray(list)) return { bots: list.filter((x) => x && typeof x.id === 'string').map((x) => ({ id: x.id, name: x.name })) };
  } catch {
    // Falls through to "didn't load".
  }
  return { bots: [], botsState: 'failed' };
}

async function loadScope(read: Read): Promise<ScopeSpace[]> {
  const all = await read(async (send) => {
    const r = await send('/api/spaces', { cache: 'no-store' });
    if (!r.ok) throw new Error(SPACES_FAILED);
    return (await r.json()) as Array<{ id: string; name: string; archived_at?: string | null }>;
  });
  const spaces = all.filter((s) => !s.archived_at);
  return Promise.all(spaces.map(async (s) => ({ id: s.id, name: s.name, ...(await loadBots(read, s.id)) })));
}

/** Settings → Coding agents. Self-contained: it saves at once, outside the Settings form. */
export const CodingAgents: React.FC<{ send?: typeof fetch; currentSpace?: string | null; origin?: string | null; readLimit?: number }> = ({
  send = (...a) => fetch(...a),
  currentSpace = null,
  origin = typeof window === 'undefined' ? null : window.location.origin,
  readLimit = READ_LIMIT_MS,
}) => {
  const api = useRef(agentConnectionsApi(send)).current;
  // Made when the card opens and aborted when it goes, which stops the reads still waiting and their timers.
  const left = useRef<AbortController | null>(null);
  const read = useRef<Read>((r) => readWithin(send, readLimit, left.current!.signal, r)).current;
  const [list, setList] = useState<ListState>({ kind: 'loading' });
  const [scope, setScope] = useState<Scope>({ kind: 'loading' });
  // null until the archived spaces are here; also when they didn't load.
  const [archived, setArchived] = useState<Array<{ id: string; name: string }> | null>(null);
  const [adding, setAdding] = useState(false);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  // The token lives here, only while the copy view is open.
  const [created, setCreated] = useState<Created | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [revoking, setRevoking] = useState<string | null>(null);
  const [rowError, setRowError] = useState<string | null>(null);
  const [activity, setActivity] = useState<Record<string, Activity>>({});
  const addRef = useRef<HTMLButtonElement>(null);
  const focusAfterRender = useFocusAfterRender();

  const load = useCallback(async () => {
    try {
      const l = await read((s) => agentConnectionsApi(s).list());
      setList({ kind: 'ready', ...l });
    } catch (e) {
      setList({ kind: 'error', message: readErrText(e, 'Couldn’t load coding agents.') });
    }
  }, [read]);
  const loadSpaces = useCallback(async () => {
    setScope({ kind: 'loading' });
    try {
      setScope({ kind: 'ready', spaces: await loadScope(read) });
    } catch {
      setScope({ kind: 'failed' });
    }
  }, [read]);
  const retryBots = async (id: string) => {
    const put = (got: Pick<ScopeSpace, 'bots' | 'botsState'>) =>
      setScope((c) => (c.kind === 'ready' ? { ...c, spaces: c.spaces.map((s) => (s.id === id ? { id: s.id, name: s.name, ...got } : s)) } : c));
    put({ bots: [], botsState: 'loading' });
    put(await loadBots(read, id));
  };
  useEffect(() => {
    const here = new AbortController();
    left.current = here;
    load();
    loadSpaces();
    return () => here.abort();
  }, [load, loadSpaces]);
  // Leaving the card (closing Settings) drops the token with the component's state.
  useEffect(() => () => setCreated(null), []);

  const spaces = scope.kind === 'ready' ? scope.spaces : [];
  const spaceName = scope.kind === 'ready' ? (id: string) => spaces.find((s) => s.id === id)?.name : null;
  const archivedName = archived ? (id: string) => archived.find((s) => s.id === id)?.name : null;
  // Only a connection with a space that isn't an active one needs the archived ones.
  const needsArchived = list.kind === 'ready' && !!spaceName && list.connections.some((c) => c.space_ids.some((id) => !spaceName(id)));
  useEffect(() => {
    if (!needsArchived) return;
    let open = true;
    read((s) => spacesApi.archived(s)).then(
      (l) => open && setArchived(l),
      () => undefined, // The rows keep counting: "Work and 1 other space".
    );
    return () => {
      open = false;
    };
  }, [needsArchived, read]);
  const botName = (id: string) => spaces.flatMap((s) => s.bots).find((b) => b.id === id)?.name;

  const fetchActivity = async (id: string) => {
    // Closed and opened again, the row waits for the new request: the old one's limit must not end it.
    const asking: Activity = { kind: 'loading' };
    const put = (got: Activity) => setActivity((a) => (a[id] === asking ? { ...a, [id]: got } : a));
    setActivity((a) => ({ ...a, [id]: asking }));
    try {
      put({ kind: 'ready', calls: await read((s) => agentConnectionsApi(s).activity(id)) });
    } catch (e) {
      put({ kind: 'error', message: readErrText(e, 'Couldn’t load recent activity.') });
    }
  };

  const full = list.kind === 'ready' && list.connections.length >= list.max;
  const done = () => {
    setCreated(null);
    // Focus on a frame, not after render (kept): only Done (a click) calls this, and React renders that update before the next frame
    requestAnimationFrame(() => addRef.current?.focus());
  };

  return (
    <fieldset className="min-w-0 space-y-3 pt-2 border-t border-zinc-800" data-coding-agents>
      <legend className="flex items-center gap-2 text-meta font-medium text-zinc-300 pt-3">
        <TerminalSquare size={14} className="text-sky-300" aria-hidden="true" />
        <span>Coding agents</span>
      </legend>
      <p className="text-meta text-zinc-500 leading-relaxed">
        Let Claude Code, Codex or Cursor ask your bots for work and get the reply where you’re coding. Each connection reaches only the spaces and
        bots you pick, can’t approve anything, and can be revoked at once.
      </p>

      {created ? (
        <TokenReveal name={created.connection.name} token={created.token} origin={origin} onDone={done} />
      ) : adding ? (
        <NewConnectionForm
          spaces={spaces}
          spacesState={scope.kind}
          onRetrySpaces={loadSpaces}
          onRetryBots={retryBots}
          busy={busy}
          error={formError}
          initialSpace={currentSpace}
          onCancel={() => {
            setAdding(false);
            // Focus on a frame, not after render (kept): only Cancel (a click) calls this, and React renders that update before the next frame
            setFormError(null);
            requestAnimationFrame(() => addRef.current?.focus());
          }}
          onCreate={async (body) => {
            setBusy(true);
            setFormError(null);
            try {
              const c = await api.create(body);
              setAdding(false);
              setCreated(c);
              setList((l) => (l.kind === 'ready' ? { ...l, connections: [c.connection, ...l.connections.filter((x) => x.id !== c.connection.id)] } : l));
            } catch (e) {
              setFormError(errText(e, 'Couldn’t connect it. Try again.'));
            } finally {
              setBusy(false);
            }
          }}
        />
      ) : (
        <div className="space-y-1">
          <button
            ref={addRef}
            type="button"
            disabled={list.kind !== 'ready' || full}
            onClick={() => {
              setFormError(null);
              setAdding(true);
            }}
            className={quiet}
            data-agent-add
          >
            <Plus size={13} aria-hidden="true" /> Connect a coding agent
          </button>
          {full && <p className="text-meta text-warn">{limitText(list.max)}</p>}
        </div>
      )}

      {list.kind === 'loading' && (
        <p role="status" className="flex items-center gap-2 text-meta text-zinc-500">
          <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> Loading coding agents…
        </p>
      )}
      {list.kind === 'error' && (
        <p role="alert" className="flex items-center gap-2 text-meta text-bad">
          <span className="flex-1">{list.message}</span>
          <button
            type="button"
            onClick={() => {
              setList({ kind: 'loading' });
              load();
            }}
            className="inline-flex items-center gap-1 text-zinc-300 underline underline-offset-2"
          >
            <RotateCcw size={11} aria-hidden="true" /> Retry
          </button>
        </p>
      )}
      {rowError && (
        <p role="alert" className="text-meta text-bad">
          {rowError}
        </p>
      )}
      {list.kind === 'ready' && list.connections.length > 0 && (
        <ul className="space-y-2" aria-label="Connected coding agents">
          {list.connections.map((c) => (
            <ConnectionRow
              key={c.id}
              c={c}
              spaceName={spaceName}
              archivedName={archivedName}
              botName={botName}
              confirming={confirm === c.id}
              revoking={revoking === c.id}
              onAskRevoke={() => {
                setRowError(null);
                setConfirm(c.id);
              }}
              onKeep={() => setConfirm(null)}
              onRevoke={async () => {
                setRevoking(c.id);
                setRowError(null);
                try {
                  await api.revoke(c.id);
                } catch (e) {
                  if (!(e instanceof ConnectionError && e.status === 404)) {
                    setRowError(errText(e, 'Couldn’t revoke it. Try again.'));
                    setRevoking(null);
                    return;
                  }
                }
                setRevoking(null);
                setConfirm(null);
                if (created?.connection.id === c.id) setCreated(null);
                setList((l) => (l.kind === 'ready' ? { ...l, connections: l.connections.filter((x) => x.id !== c.id) } : l));
                focusAfterRender(() => addRef.current);
              }}
              activity={activity[c.id] ?? null}
              onToggleActivity={() => {
                if (activity[c.id]) setActivity(({ [c.id]: _, ...rest }) => rest);
                else fetchActivity(c.id);
              }}
              onRetryActivity={() => fetchActivity(c.id)}
            />
          ))}
        </ul>
      )}
      {list.kind === 'ready' && !list.connections.length && !created && !adding && (
        <p className="text-meta text-zinc-500">No coding agents connected.</p>
      )}
    </fieldset>
  );
};
