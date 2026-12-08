// Inbox: one place for what came in while you were elsewhere. "Needs you" (was New) is one list of what waits on
// you plus what finished while you were away; "Loose ends" is the Loose ends page, unchanged. Segmented tabs sit above.
import React from 'react';
import { ChevronLeft } from 'lucide-react';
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
  /** Unseen items. Shown on the Needs you tab only while Loose ends is open (M1, Mira): on the Needs you page its header line carries the number. */
  count?: number;
  /** Something really needs you (a rank 1–2 row): only then is the count amber, as on the sidebar pill. */
  ask?: boolean;
  /** Phones: back to the list. */
  onBack?: () => void;
  newPage: React.ReactNode;
  loosePage: React.ReactNode;
}> = ({ tab, onTab, count = 0, ask = false, onBack, newPage, loosePage }) => (
  <div className="flex-1 min-w-0 flex flex-col h-full bg-zinc-950 overflow-hidden" data-inbox>
    <div className={`shrink-0 flex items-center gap-2 border-b border-hairline ${onBack ? 'px-2' : 'px-4'} sm:px-6 py-2 bg-surface-main select-none`}>
      {onBack && (
        <button
          type="button"
          onClick={onBack}
          aria-label="Back to chats"
          className={`shrink-0 -ml-0.5 ${buttonClass({ variant: 'quiet', icon: true })}`}
        >
          <ChevronLeft size={18} />
        </button>
      )}
      <div role="tablist" aria-label="Needs you" className="inline-flex items-center gap-0.5 p-0.5 rounded-xl bg-zinc-900 ring-1 ring-inset ring-hairline">
        {TABS.map((t) => {
          const on = t.id === tab;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              id={`inbox-tab-${t.id}`}
              aria-selected={on}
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
              className={`relative flex items-center gap-1.5 min-h-9 max-sm:min-h-11 px-3 rounded-lg text-meta font-medium transition-colors motion-reduce:transition-none kw-focus ${
                on ? 'bg-surface-raised text-zinc-100 shadow-card' : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              {t.label}
              {t.id === 'new' && tab !== 'new' && count > 0 && (
                <span className={`min-w-[16px] px-1 rounded-full ${inboxPillClass(ask)} text-meta font-semibold text-center`}>
                  {badgeText(count)}
                  <span className="sr-only"> new</span>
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
