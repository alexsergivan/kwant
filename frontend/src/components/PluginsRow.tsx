// The ways into Plugins & MCPs (plugins-page): the row at the bottom of the space's sidebar and the line at the top
// of Settings › Apps & accounts. Both say the same number (plugins.ts) and never start a check of their own.
import React from 'react';
import { AlertTriangle, ChevronRight, Plug } from 'lucide-react';
import { PLUGINS_NAME, PluginCounts, countWords, rowLabel } from '../plugins';

/** The sidebar's row. No number while it's zero, loading or unknown: never a spinner in the footer. */
export const PluginsRow: React.FC<{ counts: PluginCounts | null; active: boolean; className: string; onOpen: () => void }> = ({ counts, active, className, onOpen }) => {
  const words = countWords(counts);
  return (
    <button type="button" onClick={onOpen} className={`${className} plg-foot-row focus-visible:outline-offset-2`} aria-current={active ? 'page' : undefined} aria-label={rowLabel(counts)} data-plugins-row>
      <Plug size={15} className={`shrink-0 ${active ? '' : 'text-zinc-400'}`} aria-hidden="true" />
      <span className="min-w-0 truncate">{PLUGINS_NAME}</span>
      {words && (
        <span className={`plg-foot-n text-meta tabular-nums ${words.need ? 'font-medium text-warn' : 'font-normal text-muted'}`} data-plugins-count={words.need ? 'need' : 'on'} aria-hidden="true">
          {words.need ? (
            <>
              <span className="plg-foot-long">{words.text}</span>
              <span className="plg-foot-short">
                <AlertTriangle size={13} className="!text-warn" /> {words.need}
              </span>
            </>
          ) : (
            words.on
          )}
        </span>
      )}
    </button>
  );
};

/** Settings › Apps & accounts: one line where the apps and Advanced used to be. */
export const PluginsLine: React.FC<{ spaceName: string; counts: PluginCounts | null; onOpen: () => void }> = ({ spaceName, counts, onOpen }) => {
  const words = countWords(counts);
  return (
    <button type="button" onClick={onOpen} className="plg-card plg-settings transition-colors hover:bg-surface-overlay motion-reduce:transition-none kw-focus" data-plugins-line>
      <span className="plg-mark !self-center bg-accent-tint text-accent-ink" aria-hidden="true">
        <Plug size={16} />
      </span>
      <span className="min-w-0">
        <span className="block text-ui font-semibold text-ink">{PLUGINS_NAME}</span>
        <span className="block text-meta leading-[18px] text-muted">Apps, MCP servers and Telegram for {spaceName}</span>
      </span>
      <span className={`text-meta ${words?.need ? 'font-medium text-warn' : 'text-muted'}`}>{words?.text}</span>
      <ChevronRight size={16} className="text-muted" aria-hidden="true" />
    </button>
  );
};
