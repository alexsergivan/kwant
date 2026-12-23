// kwant Life: one Prep card in Today's list, with everything Today has an answer for wired in. The card draws itself
// (PrepCard, with its send block); this only names the card for the callbacks and marks its place in the list.
// Not passed on purpose, so no button does nothing: `onEdit` (the draft's edit form isn't here yet) and `onPrepareNow`
// (the server has no route for it).

import { useCallback } from 'react';
import type { PrepCard as Card } from '../../life/types';
import { PrepCard } from './PrepCard';

export interface PrepCardSlotProps {
  card: Card;
  /** The server answered with this card after a tap. */
  onChange: (next: Card) => void;
  /** Done, or put off: off the list. */
  onGone: (card: Card) => void;
  /** The card on screen was out of date: load it again. */
  onStale: (card: Card) => void;
  /** Goes to Today's one status line. */
  onAnnounce: (text: string) => void;
  onBusy: (id: string, busy: boolean) => void;
  /** Whether the card's message waits for the person, or null when the card's own state says so. */
  onNeedsYou: (id: string, needs: boolean | null) => void;
  /** The card's message went out while the person was here. */
  onSent: (card: Card, text: string) => void;
  /** Opens Your apps; `id` is the card to come back to. Left out while there is nowhere to go. */
  onReconnect?: (id: string) => void;
}

export function PrepCardSlot({ card, onChange, onGone, onStale, onAnnounce, onBusy, onNeedsYou, onSent, onReconnect }: PrepCardSlotProps) {
  const id = card.moment_id;
  const busy = useCallback((b: boolean) => onBusy(id, b), [id, onBusy]);
  const needsYou = useCallback((n: boolean | null) => onNeedsYou(id, n), [id, onNeedsYou]);
  return (
    <div data-prep-card={id}>
      <PrepCard
        card={card}
        onChange={onChange}
        onGone={onGone}
        onStale={onStale}
        onAnnounce={onAnnounce}
        onBusy={busy}
        onNeedsYou={needsYou}
        onSent={(text) => onSent(card, text)}
        onReconnect={onReconnect ? () => onReconnect(id) : undefined}
      />
    </div>
  );
}
