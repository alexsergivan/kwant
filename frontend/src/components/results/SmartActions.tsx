import React, { useLayoutEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import { buttonClass } from '../Button';

/** The spot in a bot message's action row (next to "Copy markdown") where a block puts its buttons. */
export const SmartActionsSlot: React.FC<{ messageId: string }> = ({ messageId }) => (
  <span data-smart-actions={messageId} className="contents" />
);

/** The button every action under a result shares ("Show as text", "Copy data", a recipe's copies): the kit's A2
 *  quiet button with a hairline (new-look-results). No result action is the primary: the reply is the main thing.
 *  28 px tall on a desktop, 44 px on a phone (modern.css .kw-button-sm). */
export const actionClass = buttonClass({ variant: 'quiet', edge: true, size: 'sm' });
/** Where the data came from, when not the reply ("From task checks"): a quiet caption with an icon, at every width. No border, background or
 *  chip padding, so it never reads as a button next to the real ones; it does nothing, so no hover either. */
export const evidenceClass =
  'inline-flex items-center self-center gap-1.5 min-w-0 max-w-full px-1 text-meta font-normal text-zinc-500 cursor-default [&>svg]:text-zinc-500';
/** A chip that is switched on (Show as text while showing text). */
export const actionOnClass = 'border-accent/40 bg-accent/15 text-ink hover:bg-accent/20';

/**
 * A block's buttons go in its message's action row, so the reply itself keeps the streamed text's exact
 * size when the block replaces it. Outside a chat (no action row), they sit right under the block.
 */
export const SmartActions: React.FC<{ messageId: string; children: React.ReactNode }> = ({ messageId, children }) => {
  const [slot, setSlot] = useState<Element | null | undefined>(undefined);
  useLayoutEffect(() => {
    const found = [...document.querySelectorAll('[data-smart-actions]')].find((el) => el.getAttribute('data-smart-actions') === messageId);
    setSlot(found ?? null);
  }, [messageId]);
  if (slot) return createPortal(children, slot);
  if (slot === null) return <div className="mt-2 flex flex-wrap items-center gap-2 text-meta text-zinc-400">{children}</div>;
  return null;
};
