import React, { useEffect, useState } from 'react';
import { Plug, Terminal, Globe, Info, Loader2, MousePointer2 } from 'lucide-react';
import { McpServer, EngineKeys, mcpSupportFor, serverSwitch, toggleServerId } from '../mcp';
import { TOOL_NAME, toolsRowView, type ScreenView } from '../screenControl';

/** screen-control-s4a: the pinned "This Mac's screen" row. Absent for a new bot, on Cloud and without the server part. */
export interface ScreenTool {
  view: ScreenView;
  on: boolean;
  botName: string;
  onChange: (on: boolean) => void;
  /** Opens Settings › General › Computer; false when the dialog has unsaved changes and stays open. */
  onOpenSettings?: () => boolean;
}

interface KwantToolsPickerProps {
  /** Engine the kwant runs on (preferred_model), to say honestly when tools won't work. */
  model: string;
  selected: string[];
  onChange: (ids: string[]) => void;
  onManageServers?: () => void;
  /** The bot's approvals are off: its tools run without a card. */
  approvalsOff?: boolean;
  screen?: ScreenTool | null;
}

/** The switch's track and knob, shared with Panel › Tools. `md` is the Panel's larger one. */
export const SwitchTrack: React.FC<{ on: boolean; size?: 'sm' | 'md' }> = ({ on, size = 'sm' }) =>
  size === 'md' ? (
    <span aria-hidden="true" data-switch-track={on ? 'on' : 'off'} className={`relative flex-shrink-0 w-10 h-6 rounded-full transition-colors motion-reduce:transition-none ${on ? 'bg-sky-600' : 'bg-zinc-600'}`}>
      <span className={`absolute top-1 w-4 h-4 rounded-full bg-white shadow transition-all motion-reduce:transition-none ${on ? 'left-5' : 'left-1'}`} />
    </span>
  ) : (
    <span className={`relative flex-shrink-0 w-8 h-[18px] rounded-full transition-colors ${on ? 'bg-sky-600' : 'bg-zinc-700'}`}>
      <span className={`absolute top-0.5 w-3.5 h-3.5 rounded-full bg-white shadow transition-all ${on ? 'left-[16px]' : 'left-0.5'}`} />
    </span>
  );

const ScreenToolRow: React.FC<{ tool: ScreenTool; approvalsOff: boolean }> = ({ tool, approvalsOff }) => {
  const [saveFirst, setSaveFirst] = useState(false);
  const row = toolsRowView(tool.view, tool.on, approvalsOff);
  if (!row) return null;
  return (
    <li data-screen-tool={tool.on ? 'on' : 'off'} className="flex items-center gap-2.5 px-3 py-2 min-h-[52px] sm:min-h-[40px] bg-sky-500/5 rounded-t-[7px] last:rounded-b-[7px]">
      <MousePointer2 size={14} className={`shrink-0 text-sky-400 ${row.disabled ? 'opacity-70' : ''}`} aria-hidden="true" />
      <div className="flex-1 min-w-0 text-meta leading-snug">
        <p className={`flex flex-wrap items-center gap-x-2 gap-y-0.5 text-zinc-200 ${row.disabled ? 'opacity-70' : ''}`}>
          {TOOL_NAME}
          <span className="text-meta px-1.5 rounded border border-zinc-800 bg-sunken text-zinc-400">Part of kwant</span>
        </p>
        <p className={row.warn ? 'text-warn' : 'text-zinc-500'}>
          <span id="screen-tool-sub">{row.sub}</span>
          {row.link && tool.onOpenSettings && (
            <>
              {' '}
              <button
                type="button"
                data-screen-open-settings
                onClick={() => setSaveFirst(!tool.onOpenSettings?.())}
                className="rounded font-medium text-sky-300 hover:text-sky-200 max-sm:flex max-sm:min-h-[44px] max-sm:-my-2.5 max-sm:items-center focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-500"
              >
                Open Settings
              </button>
            </>
          )}
        </p>
        <p role="status" className="text-zinc-400" data-screen-save-first>
          {saveFirst && row.link ? 'Save your changes first, then open Settings.' : ''}
        </p>
      </div>
      <button
        type="button"
        role="switch"
        id="agent-screen-tool"
        aria-checked={tool.on}
        aria-label={`${TOOL_NAME} for ${tool.botName}`}
        aria-describedby="screen-tool-sub"
        aria-disabled={row.disabled || undefined}
        onClick={() => {
          if (!row.disabled) tool.onChange(!tool.on);
        }}
        className={`shrink-0 flex -my-2 -mr-3 px-3 py-[13px] rounded-lg focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-500 ${row.disabled ? 'cursor-not-allowed opacity-70' : ''}`}
      >
        <SwitchTrack on={tool.on} />
      </button>
    </li>
  );
};

/**
 * "Tools this bot can use": one switch per registered MCP server. Every server is on for every
 * kwant unless switched off here. A server paused in Tools shows greyed and keeps this kwant's
 * choice, so turning it back on there restores it.
 */
export const KwantToolsPicker: React.FC<KwantToolsPickerProps> = ({ model, selected, onChange, onManageServers, approvalsOff = false, screen = null }) => {
  const [servers, setServers] = useState<McpServer[] | null>(null);
  const [keys, setKeys] = useState<EngineKeys>({ anthropic: false, openai: false, xai: false });

  useEffect(() => {
    let cancelled = false;
    fetch('/api/mcp/servers')
      .then((r) => (r.ok ? r.json() : []))
      .then((list: McpServer[]) => !cancelled && setServers(list))
      .catch(() => !cancelled && setServers([]));
    fetch('/api/settings')
      .then((r) => r.json())
      .then(
        (s) =>
          !cancelled &&
          setKeys({ anthropic: !!s.anthropic_api_key, openai: !!s.openai_api_key, xai: !!s.xai_api_key }),
      )
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  const support = mcpSupportFor(model, keys);
  const toggle = (id: string) => onChange(toggleServerId(selected, id));
  const offCount = servers ? servers.filter((s) => s.enabled && !selected.includes(s.id)).length : 0;

  const pinned = screen?.view.available ? <ScreenToolRow tool={screen} approvalsOff={approvalsOff} /> : null;
  const listClass = `rounded-lg border border-zinc-800 divide-y divide-zinc-800/80 bg-zinc-950/60 ${support.supported ? '' : 'opacity-60'}`;
  const screenNote = `${TOOL_NAME} starts off for every bot.`;

  return (
    <div>
      <div className="flex items-center justify-between mb-1">
        <label className="text-meta font-medium text-zinc-400">
          Tools this bot can use{' '}
          <span className={`font-normal ${approvalsOff ? 'text-warn/90' : 'text-zinc-500'}`}>
            {approvalsOff ? '· runs them without asking (approvals off)' : '· asks you before each use'}
          </span>
        </label>
        {onManageServers && servers && servers.length > 0 && (
          <button type="button" onClick={onManageServers} className="text-meta text-sky-300 hover:text-sky-200">
            Manage servers
          </button>
        )}
      </div>

      {servers && servers.length > 0 && (
        <p className="mb-1.5 text-meta text-zinc-500 leading-snug">
          Every tool server is on by default, including ones you add later. Switch off any this bot shouldn’t have
          {offCount > 0 && <span className="text-zinc-400"> · {offCount} off</span>}.{pinned && ` ${screenNote}`}
        </p>
      )}
      {servers && servers.length === 0 && pinned && <p className="mb-1.5 text-meta text-zinc-500 leading-snug">{screenNote}</p>}

      {support.note && (
        <p
          className={`mb-1.5 flex items-start gap-1.5 px-2.5 py-2 rounded-lg border text-meta leading-snug ${
            support.supported
              ? 'bg-zinc-950/60 border-zinc-800 text-zinc-400'
              : 'bg-warn/5 border-warn/20 text-warn/90'
          }`}
        >
          <Info size={13} className={`flex-shrink-0 mt-px ${support.supported ? 'text-zinc-500' : 'text-warn'}`} />
          <span>{support.note}</span>
        </p>
      )}

      {servers === null ? (
        <div className="py-3 flex justify-center text-zinc-500">
          <Loader2 size={16} className="animate-spin" aria-label="Loading tool servers" />
        </div>
      ) : servers.length === 0 ? (
        <>
          {pinned && <ul className={`mb-1.5 ${listClass}`}>{pinned}</ul>}
          <div className="flex items-center justify-between gap-2 px-3 py-2.5 rounded-lg border border-dashed border-zinc-800 text-meta text-zinc-500">
            <span className="flex items-center gap-1.5">
              <Plug size={13} />
              No tool servers yet.
            </span>
            {onManageServers && (
              <button type="button" onClick={onManageServers} className="font-medium text-sky-300 hover:text-sky-200">
                Add one
              </button>
            )}
          </div>
        </>
      ) : (
        <ul className={listClass}>
          {pinned}
          {servers.map((s) => {
            const { on, paused } = serverSwitch(s, selected);
            return (
              <li key={s.id}>
                <button
                  type="button"
                  role="switch"
                  aria-checked={on}
                  aria-disabled={paused || undefined}
                  disabled={paused}
                  aria-label={paused ? `${s.name}, paused in Tools` : undefined}
                  onClick={() => toggle(s.id)}
                  className={`w-full flex items-center gap-2.5 px-3 py-2 text-left transition-colors ${
                    paused ? 'cursor-not-allowed opacity-60' : 'hover:bg-zinc-900/60'
                  }`}
                >
                  <span className="text-zinc-500">{s.transport === 'stdio' ? <Terminal size={13} /> : <Globe size={13} />}</span>
                  <span className="flex-1 min-w-0">
                    <span className="block text-meta text-zinc-200 truncate">{s.name}</span>
                    {paused && (
                      <span className="block text-meta text-zinc-500">
                        Paused in Tools{selected.includes(s.id) ? '. This bot gets it once it’s on.' : ''}
                      </span>
                    )}
                  </span>
                  <SwitchTrack on={on} />
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
};
