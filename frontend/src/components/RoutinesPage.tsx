import React from 'react';
import { ChevronLeft } from 'lucide-react';
import { PageHeader } from './PageHeader';
import type { Channel, Kwant } from './Sidebar';
import type { NotifiedChat } from '../chatTarget';
import type { MessageTarget } from './DoneDetail';
import { RoutinesPanel, type AddBoxKept, type RoutineFocus } from './RoutinesPanel';
import type { Space } from '../spaces';

/**
 * new-look 4b: Routines as a page in the main sheet (the sidebar's Pinned row, Settings › Routines and every
 * "open Routines" link land here). Today's Routines content, plus the add row. No This space / All spaces tabs:
 * routines are per space, and that pair stays the Settings scope. PR 5: the title is the shared PageHeader.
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
  addBoxKept?: React.RefObject<AddBoxKept>;
}> = ({ kwants, channels, focus, phone, onBack, onOpenSettings, onOpenRunResult, onOpenRunCard, space, addBoxKept }) => (
  <main className="flex h-full min-h-0 min-w-0 flex-1 flex-col bg-surface-main" aria-labelledby="routines-page-title" data-routines-page>
    <PageHeader
      titleId="routines-page-title"
      title="Routines"
      subtitle={phone ? 'Bots doing things for you on a schedule.' : 'Bots doing things for you on a schedule, in this space. Also in Settings, under Routines.'}
      lead={
        phone && onBack ? (
          <button type="button" aria-label="Back to Pinned" onClick={onBack} className="grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus">
            <ChevronLeft size={22} aria-hidden="true" />
          </button>
        ) : undefined
      }
    />
    <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5 pt-6 md:px-10">
      <div className="max-w-5xl">
        <RoutinesPanel kwants={kwants} channels={channels} focus={focus} addRow={phone ? 'short' : true} addBoxKept={addBoxKept} onOpenSettings={onOpenSettings} onOpenRunResult={onOpenRunResult} onOpenRunCard={onOpenRunCard} space={space} />
      </div>
    </div>
  </main>
);
