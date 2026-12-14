// Inbox: one place for what came in while you were elsewhere. "Needs you" (was New) is one list of what waits on
// you plus what finished while you were away; "Loose ends" is the Loose ends page, unchanged. Segmented tabs sit above.
import React from 'react';
import { ChevronLeft, RefreshCw } from 'lucide-react';
import { PageHeader } from './PageHeader';
import { refreshInbox, useInbox } from '../inboxStore';
import { buttonClass } from './Button';
import type { InboxTab } from '../nav';
import { playSfx } from '../audio/chiptune';
import { badgeText } from '../away';
import { inboxPillClass } from './Sidebar';

const TABS: { id: InboxTab; label: string }[] = [
  { id: 'new', label: 'Needs you' },
  { id: 'loose', label: 'Loose ends' },
];

export const InboxPage: React.FC<{
  tab: InboxTab;
  onTab: (tab: InboxTab) => void;
  /** needs-you-one-count R2: unread rows only, always calm (amber is the Needs you number's). Shown on the Needs you tab only while Loose ends is open (M1, Mira): on the Needs you page its header line carries the number. */
  count?: number;
  /** Phones: back to the list. */
  onBack?: () => void;
  newPage: React.ReactNode;
  loosePage: React.ReactNode;
}> = ({ tab, onTab, count = 0, onBack, newPage, loosePage }) => {
  const { loading } = useInbox();
  return (
  <div className="flex-1 min-w-0 flex flex-col h-full bg-zinc-950 overflow-hidden" data-inbox>
    {/* new-look-layers 5: the shared sheet title; Refresh re-reads Needs you (Loose ends has its own) */}
    <PageHeader
      title="Needs you"
      subtitle="Only you can decide these. Bots wait here, and only here."
      lead={
        onBack && (
          <button type="button" onClick={onBack} aria-label="Back to chats" className={`shrink-0 max-sm:w-11 max-sm:h-11 ${buttonClass({ variant: 'quiet', icon: true })}`}>
            <ChevronLeft size={18} />
          </button>
        )
      }
      actions={
        tab === 'new' && (
          <button type="button" onClick={() => void refreshInbox()} disabled={loading} aria-label="Refresh" data-inbox-refresh className={`max-sm:w-11 max-sm:h-11 max-sm:!px-0 ${buttonClass({ variant: 'quiet', edge: true })}`}>
            <RefreshCw size={14} className={loading ? 'animate-spin motion-reduce:animate-none' : ''} aria-hidden="true" />
            <span className="hidden sm:inline">Refresh</span>
          </button>
        )
      }
    />
    <div className="shrink-0 flex items-center gap-2 border-b border-hairline px-5 md:px-10 pt-4 pb-2 select-none">
      <div role="tablist" aria-label="Needs you" className="kw-seg inline-flex items-center">
        {TABS.map((t) => {
          const on = t.id === tab;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              id={`inbox-tab-${t.id}`}
              aria-selected={on}
              aria-label={t.id === 'new' && tab !== 'new' && count > 0 ? `${t.label}, ${count} unread` : undefined}
              aria-controls="inbox-panel"
              data-inbox-tab={t.id}
              onClick={() => {
                if (on) return;
                playSfx('click');
                onTab(t.id);
              }}
              onKeyDown={(e) => {
                if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
                e.preventDefault();
                const next = TABS[(TABS.findIndex((x) => x.id === tab) + 1) % TABS.length].id;
                onTab(next);
                // Focus on a frame, not after render (kept): an arrow key: React renders the tab change before the next frame, and the tabs are always on screen
                requestAnimationFrame(() => document.getElementById(`inbox-tab-${next}`)?.focus());
              }}
              tabIndex={on ? 0 : -1}
              className={`kw-raise flex items-center gap-1.5 min-h-[30px] max-sm:min-h-11 px-3 rounded-[9px] text-meta font-medium kw-focus ${
                on ? 'kw-raise-on' : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              {t.label}
              {t.id === 'new' && tab !== 'new' && count > 0 && (
                <span aria-hidden="true" data-new-count className={`min-w-[16px] px-1 rounded-full ${inboxPillClass(false)} text-meta font-semibold text-center tabular-nums`}>
                  {badgeText(count)}
                </span>
              )}
            </button>
          );
        })}
      </div>
    </div>
    <div id="inbox-panel" role="tabpanel" aria-labelledby={`inbox-tab-${tab}`} className="flex-1 min-h-0 flex">
      {tab === 'loose' ? loosePage : newPage}
    </div>
  </div>
  );
};
