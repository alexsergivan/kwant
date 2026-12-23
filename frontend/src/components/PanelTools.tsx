// new-look B2c: Panel › Tools (direct chats). This bot's tool servers with the same switches as Edit bot,
// each server's state with Manage servers, and the tool log built from this chat's loaded `tool_calls`.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { AlertCircle, Ban, CheckCircle2, Globe, Info, Loader2, MousePointer2, RotateCw, Server, ShieldCheck, SquareTerminal, Wrench } from 'lucide-react';
import { EngineKeys, McpServer, mcpSupportFor, serverSwitch, toggleServerId } from '../mcp';
import { TOOL_LOG_SHOWN, ToolLogEntry, toolArgLine } from '../panel';
import { timeText } from '../clock';
import { Button } from './Button';
import { ModernAvatar } from './ModernAvatar';
import { SwitchTrack } from './KwantToolsPicker';
import { Empty, Glyph, heading } from './PanelTabs';
import { TOOL_NAME, fetchBotScreen, fetchScreen, saveBotScreen, screenReady, toolsRowView, type ScreenView } from '../screenControl';
import { useHosted } from '../hosted';
import { formatToolDuration } from '../toolCallsSummary';
import { ToolTime } from './SaidAs';

/** The kit's pixel plug (9×7), for "No tool servers yet". currentColor only. */
const PLUG = ['..#...#..', '..#...#..', '#########', '#########', '.#######.', '...###...', '....#....'];
/** The kit's pixel log (9×7), for "No tool calls yet". */
const LOG = ['#.#######', '.........', '#.#####..', '.........', '#.######.', '.........', '#.####...'];

export interface PanelToolsProps {
  kwantId: string;
  botName: string;
  /** The bot's avatar_sprite: its pixel face (with its mood) by the heading. */
  avatar?: string;
  /** preferred_model, to say honestly when tools won't work (as Edit bot does). */
  model: string;
  /** This bot's approvals come to off: its tools run without a card. */
  approvalsOff: boolean;
  /** App's saveKwantMcpServers: PUT /api/kwants/{id}/mcp-servers { server_ids }. A string is a failure line. */
  save: (kwantId: string, serverIds: string[]) => Promise<string | void>;
  onManageServers: () => void;
  onAddServer: () => void;
  /** Settings › General › Computer, at the row that lets bots use this Mac's screen. */
  onOpenScreenSettings?: () => void;
  /** Goes up when Edit bot or the servers screen may have changed something: load again. */
  refreshKey?: number;
  log: ToolLogEntry[];
  /** Scroll the chat to the reply that made this call. */
  onJump: (messageId: string) => void;
}

/** `kwantId` is whose lists these are: another bot's lists never show (or save) under this bot's name. */
type Loaded = { kwantId: string; servers: McpServer[]; ids: string[] };
/** screen-control-s4b: this Mac's screen for the bot `kwantId`; no row until the server answers with both halves. */
type Screen = { kwantId: string; view: ScreenView; on: boolean };
type SaveState = { kind: 'idle' } | { kind: 'saving' } | { kind: 'saved' } | { kind: 'failed'; line: string };

const CALL: Record<string, { Icon: typeof CheckCircle2; label: string; cls: string }> = {
  ok: { Icon: CheckCircle2, label: 'Done', cls: 'text-ok' },
  allowed: { Icon: ShieldCheck, label: 'Allowed', cls: 'text-ok' },
  error: { Icon: AlertCircle, label: 'Failed', cls: 'text-bad' },
  denied: { Icon: Ban, label: 'Denied', cls: 'text-zinc-400' },
};

// tool-time-one-helper: the same text as the tool list and Details ("8.4 s", "1 m 15 s", never "75.0 s").
const seconds = (ms: number | undefined) => (typeof ms === 'number' ? formatToolDuration(ms) ?? '' : '');

/** Built in, not a server: shown with their approval wording, read only (no per-bot switch exists for them). */
const builtIns = (approvalsOff: boolean) => [
  { id: 'browser', name: 'Browser', line: 'Opens pages and fills forms', Icon: Globe },
  { id: 'terminal', name: 'Terminal', line: approvalsOff ? 'Runs without asking (approvals off)' : 'Asks you first, every time', Icon: SquareTerminal },
];

const SCREEN_IN_LINE = TOOL_NAME.charAt(0).toLowerCase() + TOOL_NAME.slice(1);

/** How long the "Saved" line stays. */
export const SAVED_CLEAR_MS = 4000;

export const PanelTools: React.FC<PanelToolsProps> = ({ kwantId, botName, avatar, model, approvalsOff, save, onManageServers, onAddServer, onOpenScreenSettings, refreshKey = 0, log, onJump }) => {
  const [held, setLoaded] = useState<Loaded | null>(null);
  // Only this bot's lists count: while another bot's are still held (its load is on the way), show Loading
  const loaded = held && held.kwantId === kwantId ? held : null;
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [keys, setKeys] = useState<EngineKeys>({ anthropic: false, openai: false, xai: false });
  const [saveState, setSaveState] = useState<SaveState>({ kind: 'idle' });
  const [full, setFull] = useState(false);
  // The list the server last accepted, where a failed switch goes back to; and which save is the newest.
  const savedIds = useRef<string[]>([]);
  const seq = useRef(0);
  // The bot on screen now, so a save that finishes after a switch to another bot changes nothing here
  const bot = useRef(kwantId);
  bot.current = kwantId;
  // Retry was pressed: when the lists arrive, focus goes to the first switch (or the Servers heading), not to the page
  const refocus = useRef(false);
  const toolsList = useRef<HTMLUListElement>(null);
  const serversHeading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    let cancelled = false;
    setFailed(false);
    // Both lists or neither: switches without this bot's ids could save an empty list and switch every server off.
    Promise.all([
      fetch('/api/mcp/servers').then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status))))),
      fetch(`/api/kwants/${kwantId}/mcp-servers`).then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status))))),
    ])
      .then(([servers, d]) => {
        if (cancelled) return;
        if (!Array.isArray(servers) || !Array.isArray(d?.server_ids)) throw new Error('shape');
        savedIds.current = d.server_ids;
        setLoaded({ kwantId, servers, ids: d.server_ids });
      })
      .catch(() => {
        if (!cancelled) {
          setLoaded(null);
          setFailed(true);
          refocus.current = false;
        }
      });
    return () => {
      cancelled = true;
    };
  }, [kwantId, refreshKey, attempt]);

  useEffect(() => {
    let cancelled = false;
    fetch('/api/settings')
      .then((r) => r.json())
      .then((s) => !cancelled && setKeys({ anthropic: !!s.anthropic_api_key, openai: !!s.openai_api_key, xai: !!s.xai_api_key }))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  const { hosted } = useHosted();
  const [heldScreen, setScreen] = useState<Screen | null>(null);
  const screen = heldScreen && heldScreen.kwantId === kwantId && !hosted ? heldScreen : null;
  // What the server last accepted, where a failed switch goes back to; and which save is the newest
  const savedScreen = useRef(false);
  const screenSeq = useRef(0);
  useEffect(() => {
    if (hosted) return;
    let cancelled = false;
    const asked = screenSeq.current;
    void Promise.all([fetchScreen(), fetchBotScreen(kwantId)]).then(([view, on]) => {
      // A switch pressed while this loaded is newer than its answer
      if (cancelled || asked !== screenSeq.current) return;
      savedScreen.current = on === true;
      setScreen(view && on !== null ? { kwantId, view, on } : null);
    });
    return () => {
      cancelled = true;
    };
  }, [kwantId, refreshKey, attempt, hosted]);

  useEffect(() => setSaveState({ kind: 'idle' }), [kwantId]);

  useEffect(() => {
    if (!loaded || !refocus.current) return;
    refocus.current = false;
    (toolsList.current?.querySelector<HTMLElement>('[role=switch]:not([disabled])') ?? serversHeading.current)?.focus();
  }, [loaded]);

  // "Saved" says its piece and goes; saving and failed lines stay until the next switch
  useEffect(() => {
    if (saveState.kind !== 'saved') return;
    const t = setTimeout(() => setSaveState((st) => (st.kind === 'saved' ? { kind: 'idle' } : st)), SAVED_CLEAR_MS);
    return () => clearTimeout(t);
  }, [saveState]);

  const flip = useCallback(
    async (id: string) => {
      if (!loaded) return;
      const next = toggleServerId(loaded.ids, id);
      const forBot = kwantId;
      const mine = ++seq.current;
      setLoaded({ ...loaded, ids: next });
      setSaveState({ kind: 'saving' });
      let line: string | void;
      try {
        line = await save(kwantId, next);
      } catch {
        line = 'Couldn’t reach kwant.';
      }
      if (bot.current !== forBot) return; // another bot is on screen now; its lists came from the server
      if (mine !== seq.current) {
        // A newer switch is saving the whole list again; if this one was accepted, that's where a failed newer one goes back to
        if (!line) savedIds.current = next;
        return;
      }
      if (line) {
        setLoaded((l) => (l ? { ...l, ids: savedIds.current } : l));
        const why = line.replace(/^Saved, but /, '');
        setSaveState({ kind: 'failed', line: why.charAt(0).toUpperCase() + why.slice(1) });
      } else {
        savedIds.current = next;
        setSaveState({ kind: 'saved' });
      }
    },
    [loaded, kwantId, save],
  );

  const flipScreen = async () => {
    if (!screen) return;
    const on = !screen.on;
    const forBot = kwantId;
    const mine = ++screenSeq.current;
    // One "Saved" line for both kinds of switch: the newest press owns it
    const line = ++seq.current;
    setScreen({ ...screen, on });
    setSaveState({ kind: 'saving' });
    const ok = await saveBotScreen(kwantId, on);
    if (bot.current !== forBot) return;
    if (ok) savedScreen.current = on;
    if (mine !== screenSeq.current) return;
    if (!ok) setScreen((s) => (s && s.kwantId === forBot ? { ...s, on: savedScreen.current } : s));
    if (!ok) setSaveState({ kind: 'failed', line: `Try the switch for ${SCREEN_IN_LINE} again.` });
    else if (line === seq.current) setSaveState({ kind: 'saved' });
  };

  const support = mcpSupportFor(model, keys);
  const servers = loaded?.servers ?? [];
  const screenRow = screen && toolsRowView(screen.view, screen.on, approvalsOff);
  const screenCounts = !!screen && screen.on && screenReady(screen.view);
  const onCount = (loaded ? servers.filter((s) => serverSwitch(s, loaded.ids).on).length : 0) + (screenCounts ? 1 : 0);
  const shown = full ? log : log.slice(0, TOOL_LOG_SHOWN);

  return (
    <div className="flex-1 min-h-0 overflow-y-auto pb-4" data-panel-tools="">
      <h3 className={heading}>
        <ModernAvatar role={avatar ?? botName} name={botName} size={20} kwantId={kwantId} />
        <span className="truncate">{botName}’s tools</span>
        {loaded && (servers.length > 0 || screenCounts) && <span className="ml-auto shrink-0 text-meta font-normal text-zinc-400 tabular-nums">{onCount} on</span>}
      </h3>
      <p className="px-4 -mt-1 pb-2 text-meta text-zinc-400" data-tools-approvals="">
        {approvalsOff ? (
          <span className="text-warn">Runs them without asking (approvals off)</span>
        ) : (
          'Asks you before each use'
        )}
      </p>
      {support.note && (
        <p className={`mx-4 mb-2 flex items-start gap-1.5 px-2.5 py-2 rounded-lg border text-meta leading-snug ${support.supported ? 'border-hairline text-zinc-400' : 'bg-warn/5 border-warn/20 text-warn'}`}>
          <Info size={13} aria-hidden="true" className="shrink-0 mt-px" />
          <span>{support.note}</span>
        </p>
      )}

      <ul ref={toolsList} className="px-2" aria-label={`${botName}’s tools`}>
        {builtIns(approvalsOff).map(({ id, name, line, Icon }) => (
          <li key={id} className="flex items-center gap-3 px-2 py-2 border-b border-hairline" data-tool-builtin={id}>
            <Icon size={16} aria-hidden="true" className="shrink-0 text-zinc-400" />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-ui text-zinc-100">{name}</span>
              <span className="block truncate text-meta text-zinc-400">{line}</span>
            </span>
            <span className="shrink-0 text-meta text-zinc-400">Built in</span>
          </li>
        ))}
        {screen && screenRow && (
          <li data-screen-tool={screen.on ? 'on' : 'off'} className="flex items-center gap-3 px-2 py-2 border-b border-hairline last:border-b-0">
            <MousePointer2 size={16} aria-hidden="true" className={`shrink-0 text-zinc-400 ${screenRow.disabled ? 'opacity-70' : ''}`} />
            <div className="min-w-0 flex-1">
              <p className={`flex flex-wrap items-center gap-x-2 gap-y-0.5 text-ui text-zinc-100 ${screenRow.disabled ? 'opacity-70' : ''}`}>
                {TOOL_NAME}
                <span className="text-meta px-1.5 rounded border border-zinc-800 bg-sunken text-zinc-400">Part of kwant</span>
              </p>
              <p className={`text-meta ${screenRow.warn ? 'text-warn' : 'text-zinc-400'}`}>
                <span id="panel-screen-sub">{screenRow.sub}</span>
                {screenRow.link && onOpenScreenSettings && (
                  <>
                    {' '}
                    <button
                      type="button"
                      data-screen-open-settings=""
                      onClick={onOpenScreenSettings}
                      className="rounded font-medium text-sky-300 hover:text-sky-200 max-sm:flex max-sm:min-h-[44px] max-sm:-my-1.5 max-sm:items-center focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-500"
                    >
                      Open Settings
                    </button>
                  </>
                )}
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={screen.on}
              aria-label={`${TOOL_NAME} for ${botName}`}
              aria-describedby="panel-screen-sub"
              aria-disabled={screenRow.disabled || undefined}
              onClick={() => {
                if (!screenRow.disabled) void flipScreen();
              }}
              data-panel-screen-switch=""
              className={`shrink-0 flex items-center justify-center -my-1 -mr-2 px-2 min-w-[44px] min-h-[44px] rounded-lg focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-500 ${screenRow.disabled ? 'cursor-not-allowed opacity-70' : ''}`}
            >
              <SwitchTrack on={screen.on} size="md" />
            </button>
          </li>
        )}
        {loaded &&
          servers.map((s) => {
            const { on, paused } = serverSwitch(s, loaded.ids);
            return (
              <li key={s.id} className="border-b border-hairline last:border-b-0">
                <button
                  type="button"
                  role="switch"
                  aria-checked={on}
                  aria-disabled={paused || undefined}
                  disabled={paused}
                  aria-label={paused ? `${s.name}, paused in Tools` : s.name}
                  onClick={() => flip(s.id)}
                  data-tool-switch={s.id}
                  className={`w-full flex items-center gap-3 px-2 py-2 rounded-lg text-left transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 ${
                    paused ? 'cursor-not-allowed opacity-60' : 'cursor-pointer hover:bg-ink/[0.04]'
                  } ${support.supported ? '' : 'opacity-60'}`}
                >
                  <Server size={16} aria-hidden="true" className="shrink-0 text-zinc-400" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-ui text-zinc-100">{s.name}</span>
                    <span className="block truncate text-meta text-zinc-400">
                      {paused ? `Paused in Tools${loaded.ids.includes(s.id) ? '. This bot gets it once it’s on.' : ''}` : `From the ${s.name} server`}
                    </span>
                  </span>
                  <SwitchTrack on={on} size="md" />
                </button>
              </li>
            );
          })}
      </ul>
      <p className="px-4 pt-1 min-h-5 text-meta" role="status" aria-live="polite" data-tools-save={saveState.kind}>
        {saveState.kind === 'saving' && <span className="text-zinc-400">Saving…</span>}
        {saveState.kind === 'saved' && <span className="text-zinc-400">Saved</span>}
        {saveState.kind === 'failed' && <span className="text-bad">Couldn’t save, so the switch went back. {saveState.line}</span>}
      </p>

      <h3 ref={serversHeading} tabIndex={-1} className={`${heading} focus:outline-none`}>
        <span>Servers</span>
        {loaded && servers.length > 0 && (
          <Button size="sm" className="ml-auto -mr-2.5" onClick={onManageServers} data-manage-servers="">
            Manage servers
          </Button>
        )}
      </h3>
      {failed ? (
        <div className="mx-4 flex items-center gap-2 text-meta text-bad" data-tools-error="">
          <span className="flex-1">Couldn’t load the tool servers.</span>
          <Button size="sm" edge onClick={() => {
              refocus.current = true;
              setAttempt((a) => a + 1);
            }}
          >
            <RotateCw size={13} aria-hidden="true" />
            Retry
          </Button>
        </div>
      ) : !loaded ? (
        <p className="px-4 py-2 flex items-center gap-2 text-meta text-zinc-400" data-tools-loading="">
          <Loader2 size={14} aria-hidden="true" className="animate-spin motion-reduce:animate-none" />
          Loading tool servers…
        </p>
      ) : servers.length === 0 ? (
        <div className="flex flex-col items-center text-center gap-2 px-6 py-6 text-zinc-400" data-panel-empty="servers">
          <span className="text-zinc-500">
            <Glyph rows={PLUG} name="plug" />
          </span>
          <p className="text-ui font-medium text-zinc-200">No tool servers yet</p>
          <Button size="sm" edge onClick={onAddServer} data-add-server="">
            Add one
          </Button>
        </div>
      ) : (
        <ul className="px-2" aria-label="Tool servers">
          {servers.map((s) => {
            // What /api/mcp/servers says (no live check here): paused in Tools, signed in, or where it runs
            const state = !s.enabled ? 'Paused' : s.oauth?.connected ? 'Signed in' : s.transport === 'stdio' ? 'On this computer' : 'By address';
            return (
              <li key={s.id} className="flex items-center gap-3 px-2 py-1.5" data-server-row={s.id}>
                <Server size={16} aria-hidden="true" className="shrink-0 text-zinc-400" />
                <span className="min-w-0 flex-1 truncate text-ui text-zinc-100">{s.name}</span>
                <span className={`shrink-0 text-meta ${s.enabled ? 'text-zinc-400' : 'text-zinc-500'}`} data-server-state="">
                  {state}
                </span>
              </li>
            );
          })}
        </ul>
      )}

      <h3 className={heading}>
        <span>Tool log</span>
        {log.length > TOOL_LOG_SHOWN && (
          <Button size="sm" className="ml-auto -mr-2.5" aria-expanded={full} onClick={() => setFull((f) => !f)} data-full-log="">
            {full ? 'Last 20' : `Full log (${log.length})`}
          </Button>
        )}
      </h3>
      {log.length === 0 ? (
        <Empty glyph={<Glyph rows={LOG} name="log" />} title="No tool calls yet" line={`When ${botName} uses a tool in this chat, it shows up here.`} />
      ) : (
        <ul className="px-2" aria-label={`${log.length} tool ${log.length === 1 ? 'call' : 'calls'} in this chat, newest first`} data-tool-log="">
          {shown.map(({ key, call, messageId, at }) => {
            const st = CALL[call.status ?? ''] ?? { Icon: Wrench, label: call.status || 'Ran', cls: 'text-zinc-400' };
            const name = call.server ? `${call.server}.${call.tool ?? call.name}` : call.tool ?? call.name;
            const args = toolArgLine(call.arguments);
            const when = timeText(at);
            const secs = seconds(call.duration_ms);
            return (
              <li key={key}>
                <button
                  type="button"
                  onClick={() => onJump(messageId)}
                  title="Show its reply in the chat"
                  data-tool-log-row={messageId}
                  className="w-full flex items-center gap-2 px-2 py-1.5 rounded-lg text-left cursor-pointer hover:bg-ink/[0.04] focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
                >
                  <st.Icon size={13} aria-hidden="true" className={`shrink-0 ${st.cls}`} />
                  <span className="min-w-0 flex-1 truncate font-mono text-meta text-zinc-200">
                    {name}
                    {args && <span className="text-zinc-400"> {args}</span>}
                  </span>
                  {call.status === 'error' && <span className="shrink-0 text-meta text-bad">Failed</span>}
                  {call.status === 'denied' && <span className="shrink-0 text-meta text-zinc-400">Denied</span>}
                  <span className="shrink-0 font-mono text-meta text-zinc-400 tabular-nums">{secs ? <ToolTime ms={call.duration_ms!} /> : when}</span>
                  {/* The name starts with what's on screen (WCAG 2.5.3), then what isn't */}
                  <span className="sr-only">{`${call.status === 'error' || call.status === 'denied' ? '' : `, ${st.label}`}${secs && when ? `, ${when}` : ''}. Show its reply`}</span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
};
