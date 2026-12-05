// steps-path-chip (df6c, Iris): "{Framework} · Lead picks ▾" in the composer hint row, after the Answers chip, and its
// menu "Steps for your next message" (design.md §6). Only for a team whose Framework has two paths; the pick rides on
// the next message only (ChatView sends it, then puts the chip back to Lead picks).

import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Check, ChevronDown } from 'lucide-react';
import { Framework } from '../frameworks';
import { STEPS_TITLE, StepsPath, stepsChipAria, stepsChipLabel, stepsRows, twoPathFramework } from '../stepsPath';
import { FrameworkBot, FrameworkSheet, FrameworkTeam, useFrameworks, useTeamView } from './FrameworkSettings';

export const StepsPathChip: React.FC<{
  team: FrameworkTeam;
  bots: FrameworkBot[];
  leadName?: string | null;
  path: StepsPath;
  onPick: (p: StepsPath) => void;
  phone: boolean;
}> = ({ team: raw, bots, leadName, path, onPick, phone }) => {
  const team = useTeamView(raw);
  const { list } = useFrameworks();
  const f = twoPathFramework(list, team);
  // The team moved to a one-path Framework while a pick was waiting: drop it, so nothing stale is sent.
  useEffect(() => {
    if (list && !f && path !== 'lead') onPick('lead');
  }, [list, f, path, onPick]);
  if (!f || !list) return null;
  return <ChipAndMenu f={f} frameworks={list} team={team} bots={bots} leadName={leadName} path={path} onPick={onPick} phone={phone} />;
};

const ChipAndMenu: React.FC<{
  f: Framework;
  frameworks: Framework[];
  team: FrameworkTeam;
  bots: FrameworkBot[];
  leadName?: string | null;
  path: StepsPath;
  onPick: (p: StepsPath) => void;
  phone: boolean;
}> = ({ f, frameworks, team, bots, leadName, path, onPick, phone }) => {
  const [open, setOpen] = useState(false);
  const [sheet, setSheet] = useState(false);
  const chipRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const menuId = useId();
  const rows = stepsRows(f, leadName);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) chipRef.current?.focus();
  };
  // Opening puts focus on the row that's picked now, and keeps the menu 8 px inside the window (a chip far right on
  // a phone would push a 358 px menu off screen).
  const [shift, setShift] = useState(0);
  useLayoutEffect(() => {
    if (!open) return setShift(0);
    const m = menuRef.current;
    if (m) {
      const b = m.getBoundingClientRect();
      const over = b.right - (window.innerWidth - 8);
      if (over > 0) setShift(-Math.min(over, Math.max(0, b.left - 8)));
    }
    m?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
  }, [open]);
  // A tap outside closes it, as the Answers list does.
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      const t = e.target as Node | null;
      if (t && (menuRef.current?.contains(t) || chipRef.current?.contains(t))) return;
      setOpen(false);
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);

  const onMenuKey = (e: React.KeyboardEvent) => {
    const items = Array.from(menuRef.current?.querySelectorAll<HTMLElement>('[data-steps-item]') ?? []);
    const at = items.indexOf(document.activeElement as HTMLElement);
    const go = (i: number) => items[(i + items.length) % items.length]?.focus();
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      go(at + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      go(at < 0 ? items.length - 1 : at - 1);
    } else if (e.key === 'Home') {
      e.preventDefault();
      go(0);
    } else if (e.key === 'End') {
      e.preventDefault();
      go(items.length - 1);
    } else if (e.key === 'Tab') {
      // Tab leaves the menu: it closes, and focus moves on from the chip.
      close(false);
    }
  };

  const picked = path !== 'lead';
  return (
    <span className="relative inline-flex min-w-0 shrink-0" data-steps-path="">
      <button
        ref={chipRef}
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        aria-label={stepsChipAria(f.name, path)}
        className={`kw-chip min-w-0 max-w-full ${picked ? 'kw-chip-info' : ''} ${phone ? 'kws-hit h-8' : ''} cursor-pointer hover:border-sky-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400`}
        data-steps-chip=""
        data-steps-picked={path}
        data-compact={phone ? '' : undefined}
      >
        <span className="min-w-0 truncate">{stepsChipLabel(f.name, path, phone)}</span>
        <ChevronDown
          size={12}
          className={`shrink-0 ${picked ? '' : 'text-zinc-400'} transition-transform duration-150 motion-reduce:transition-none ${open ? 'rotate-180' : ''}`}
          aria-hidden="true"
        />
      </button>
      {open && (
        <div
          ref={menuRef}
          id={menuId}
          role="menu"
          aria-labelledby={titleId}
          onKeyDown={onMenuKey}
          style={shift ? { transform: `translateX(${shift}px)` } : undefined}
          className={`absolute bottom-full mb-2 z-40 ${phone ? 'w-[min(358px,calc(100vw-16px))]' : 'w-[340px]'} left-0 rounded-2xl border border-hairline-strong bg-surface-overlay shadow-card p-1.5 text-left animate-[kw-chip-fade_120ms_ease-out] motion-reduce:animate-none`}
          data-steps-menu=""
        >
          <p id={titleId} className="px-2.5 pt-1.5 pb-1 text-[11px] font-semibold uppercase tracking-[0.08em] text-zinc-400">
            {STEPS_TITLE}
          </p>
          {rows.map((r) => {
            const on = r.path === path;
            return (
              <button
                key={r.path}
                type="button"
                role="menuitemradio"
                aria-checked={on}
                tabIndex={on ? 0 : -1}
                onClick={() => {
                  onPick(r.path);
                  close(true);
                }}
                className={`w-full min-h-[44px] flex items-start gap-2 rounded-xl px-2.5 py-2 text-left ${on ? 'bg-white/[0.05]' : ''} hover:bg-white/[0.06] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-sky-400`}
                data-steps-item={r.path}
              >
                <span className="w-4 shrink-0 pt-0.5 text-sky-300" aria-hidden="true">
                  {on && <Check size={14} strokeWidth={2.4} />}
                </span>
                <span className="min-w-0">
                  <span className="block text-body font-semibold text-zinc-100">{r.title}</span>
                  <span className="block text-meta text-zinc-400">{r.body}</span>
                </span>
              </button>
            );
          })}
          <p className="mt-1 border-t border-hairline px-2.5 pt-2 pb-1.5 text-meta text-zinc-400" data-steps-footer="">
            Only for this message. Team Framework: {f.name} ·{' '}
            <button
              type="button"
              role="menuitem"
              data-steps-item="change"
              data-compact=""
              tabIndex={-1}
              onClick={() => {
                close(false);
                setSheet(true);
              }}
              className="kw-hit font-semibold text-sky-300 hover:text-sky-200 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400"
              aria-label={`Change the Framework for ${team.name}`}
            >
              Change
            </button>
          </p>
        </div>
      )}
      {sheet && (
        <FrameworkSheet
          team={team}
          frameworks={frameworks}
          bots={bots}
          onClose={() => {
            setSheet(false);
            chipRef.current?.focus();
          }}
        />
      )}
    </span>
  );
};
