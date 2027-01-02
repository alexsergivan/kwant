import React from 'react';
import type { SheetSlide } from '../useSheetSlide';

/** The one handle every phone sheet draws. It promises a slide, so it can't be drawn without one (useSheetSlide).
 *  `className`: the room around the bar, which can be grabbed too. */
export const SheetHandle: React.FC<{ slide: SheetSlide; className?: string }> = ({ slide, className = 'pt-2' }) => (
  <div {...slide} aria-hidden="true" className={`shrink-0 ${className}`} data-sheet-handle>
    <span className="mx-auto block h-1 w-9 rounded-full bg-zinc-600" />
  </div>
);
