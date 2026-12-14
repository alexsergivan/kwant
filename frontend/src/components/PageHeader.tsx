import React, { createContext, useContext } from 'react';

/**
 * new-look-layers 5: Show sidebar, handed down by App while the sidebar is folded (768-1023, and 1024-1279 with the
 * Panel open). A page's PageHeader puts it first in its lead slot, so 1b's 40 px page strip is gone (design-check-1b).
 */
export const SideToggleContext = createContext<React.ReactNode>(null);

/**
 * new-look-layers 5: one sheet title for every page (Mission board, Needs you, Routines, Idea jar, Dev desk).
 * Title at display 28/600 -0.02em, one muted subtitle, actions on the right, padded by --kw-sheet-pad (32/40; 20/20 on
 * a phone). `lead` holds a phone's Back (its own row under 768, design-5 fix 1); Show sidebar goes in front of it when the sidebar is folded. `inset` drops the
 * sheet padding where the header sits inside something that pads already. Chat headers don't use it.
 */
export const PageHeader: React.FC<{
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  actions?: React.ReactNode;
  lead?: React.ReactNode;
  titleId?: string;
  /** h1 on a page; h2 inside a dialog. */
  level?: 1 | 2;
  inset?: boolean;
  className?: string;
}> = ({ title, subtitle, actions, lead, titleId, level = 1, inset, className = '' }) => {
  const sideToggle = useContext(SideToggleContext);
  const H = level === 1 ? 'h1' : 'h2';
  const hasLead = !!(sideToggle || lead);
  return (
    <header data-page-header="" className={`flex flex-wrap md:flex-nowrap shrink-0 items-start gap-x-3 gap-y-1 select-none ${inset ? '' : 'p-[var(--kw-sheet-pad)]'} ${className}`}>
      {hasLead && (
        <div data-page-lead="" className="flex h-9 shrink-0 items-center gap-1 -ml-2 max-md:basis-full max-md:-mt-2">
          {sideToggle}
          {lead}
        </div>
      )}
      <div className="min-w-0 flex-1">
        <H id={titleId} className="m-0 text-display font-semibold tracking-[-0.02em] text-zinc-50 break-words">
          {title}
        </H>
        {subtitle && <p className="mt-1 text-ui text-zinc-400" data-page-subtitle="">{subtitle}</p>}
      </div>
      {actions && <div data-page-actions="" className="ml-auto flex shrink-0 items-center gap-2 pt-1">{actions}</div>}
    </header>
  );
};
