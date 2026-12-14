import React from 'react';
import { CalendarClock, ChevronLeft } from 'lucide-react';
import type { Channel, Kwant } from './Sidebar';
import type { NotifiedChat } from '../chatTarget';
import type { MessageTarget } from './DoneDetail';
import { RoutinesPanel, type RoutineFocus } from './RoutinesPanel';
import type { Space } from '../spaces';

/**
 * new-look 4b: Routines as a page in the main sheet (the sidebar's Pinned row, Settings › Routines and every
 * "open Routines" link land here). Today's Routines content, plus the add row. No This space / All spaces tabs:
 * routines are per space, and that pair stays the Settings scope. PR 5 swaps this header for PageHeader.
 */
export const RoutinesPage: React.FC<{
  kwants: Kwant[];
  channels: Channel[];
  focus?: RoutineFocus | null;
  phone?: boolean;
  onBack?: () => void;
  onOpenSettings?: () => void;
  onOpenRunResult?: (t: MessageTarget) => void;
  onOpenRunCard?: (t: NotifiedChat) => void;
  /** away-p1b-move-ui (#1728): the open space, so History's one-time "Keep it running on a server" tip can show here. */
  space?: Space | null;
}> = ({ kwants, channels, focus, phone, onBack, onOpenSettings, onOpenRunResult, onOpenRunCard, space }) => (
  <main className="flex h-full min-h-0 min-w-0 flex-1 flex-col bg-surface-main" aria-labelledby="routines-page-title" data-routines-page>
    <header className="flex shrink-0 items-center gap-3 border-b border-hairline px-4 py-3 sm:px-6">
      {phone && onBack ? (
        <button type="button" aria-label="Back to Pinned" onClick={onBack} className="-ml-2 grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus">
          <ChevronLeft size={22} aria-hidden="true" />
        </button>
      ) : (
        <CalendarClock size={20} className="shrink-0 text-zinc-300" aria-hidden="true" />
      )}
      <div className="min-w-0 flex-1">
        <h1 id="routines-page-title" className="text-body font-bold text-zinc-50">
          Routines
        </h1>
        <p className="text-ui leading-[18px] text-zinc-400 sm:truncate sm:text-meta">
          {phone ? 'Bots doing things for you on a schedule.' : 'Bots doing things for you on a schedule, in this space. Also in Settings, under Routines.'}
        </p>
      </div>
    </header>
    <div className="min-h-0 flex-1 overflow-y-auto px-4 py-5 sm:px-8">
      <div className="mx-auto max-w-5xl">
        <RoutinesPanel kwants={kwants} channels={channels} focus={focus} addRow={phone ? 'short' : true} onOpenSettings={onOpenSettings} onOpenRunResult={onOpenRunResult} onOpenRunCard={onOpenRunCard} space={space} />
      </div>
    </div>
  </main>
);
