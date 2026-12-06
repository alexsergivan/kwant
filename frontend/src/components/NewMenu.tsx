import React, { useEffect, useRef, useState } from 'react';
import { Hash, LayoutTemplate, Plus, UserPlus, Users } from 'lucide-react';
import { useReadyTeams } from './ReadyTeams';
import { ModernAvatar } from './ModernAvatar';

// new-look-shell B1 (audit.md §4): one "+ New" menu. Every sidebar section's "+" opens this same menu: Bot, Team,
// Channel, and Team from a template (the ready-made teams that used to sit in a box under the bot list). Arrow
// keys move, Home/End jump, Esc closes and returns focus to the "+", Tab closes.

export interface NewMenuProps {
  /** Which section's "+" this is; it names the button ("New in Bots"). */
  section: string;
  phone?: boolean;
  onBot: () => void;
  onTeam: () => void;
  /** Absent, or no bot yet: the Channel item is not offered (a channel needs a bot to answer). */
  onChannel?: () => void;
}

/** The menu's most height (max-h-[22rem], 352 px) plus its gap. */
const MENU_ROOM = 358;
/** Never cap the menu below this: a smaller list scrolls inside. */
const MENU_MIN = 120;
/** The menu's width (w-60), and the least it narrows to in a tight sidebar. */
const MENU_W = 240;
const MENU_MIN_W = 176;

export const NewMenu: React.FC<NewMenuProps> = ({ section, phone = false, onBot, onTeam, onChannel }) => {
  const [open, setOpen] = useState(false);
  // Near the bottom of the window the menu opens upward, so the sidebar's scroll area never cuts it off
  const [up, setUp] = useState(false);
  // In a short window neither side may fit the whole menu: it is capped to the room on its side and scrolls inside
  const [cap, setCap] = useState<number | null>(null);
  // A narrow sidebar (216-240 px) has less room left of the + than the menu's 240 px: it is narrowed to fit, or the
  // sidebar's scroll area cut its left edge off (new-look-monitor, Mira R2-2)
  const [wcap, setWcap] = useState<number | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const rt = useReadyTeams();
  const templates = rt?.available ? rt.templates ?? [] : [];
  const items = () => Array.from(menu.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])') ?? []);
  const close = (refocus = true) => {
    setOpen(false);
    if (refocus) btn.current?.focus();
  };
  useEffect(() => {
    if (!open) return;
    // preventScroll: focusing the first item must not scroll the sidebar and push the + out of view (Rigel S1)
    items()[0]?.focus({ preventScroll: true });
    const away = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!menu.current?.contains(t) && !btn.current?.contains(t)) setOpen(false);
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const onKey = (e: React.KeyboardEvent) => {
    const list = items();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = list.length;
      list[(i + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n]?.focus();
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      list[e.key === 'Home' ? 0 : list.length - 1]?.focus();
    } else if (e.key === 'Tab') {
      setOpen(false);
    }
  };
  const toggle = (next: boolean) => {
    if (next) {
      const r = btn.current?.getBoundingClientRect();
      // The room that counts is the sidebar's scroll area (it clips the menu), else the window
      let box: Element | null = btn.current?.parentElement ?? null;
      while (box && !/(auto|scroll)/.test(getComputedStyle(box).overflowY)) box = box.parentElement;
      const area = box?.getBoundingClientRect() ?? { top: 0, bottom: window.innerHeight, left: 0 };
      const below = r ? area.bottom - r.bottom : MENU_ROOM;
      const above = r ? r.top - area.top : 0;
      const goUp = below < MENU_ROOM && above > below;
      setUp(goUp);
      const room = (goUp ? above : below) - 6;
      setCap(room < MENU_ROOM - 6 ? Math.max(MENU_MIN, Math.floor(room)) : null);
      const roomW = r ? Math.floor(r.right - area.left - 8) : MENU_W;
      setWcap(roomW < MENU_W ? Math.max(MENU_MIN_W, roomW) : null);
    }
    setOpen(next);
  };
  const pick = (run: () => void) => () => {
    close(false);
    run();
  };
  const row = `flex w-full items-center gap-2.5 rounded-lg px-2.5 text-left text-ui text-zinc-100 hover:bg-ink/[0.06] kw-focus ${
    phone ? 'min-h-11' : 'min-h-9'
  }`;
  const label = `New in ${section}: bot, team or channel`;
  return (
    <span className="relative shrink-0">
      <button
        ref={btn}
        type="button"
        aria-label={label}
        title="New bot, team or channel"
        aria-haspopup="menu"
        aria-expanded={open}
        data-new-menu-opener={section}
        onClick={() => toggle(!open)}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown') {
            e.preventDefault();
            toggle(true);
          }
        }}
        className={`inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-50 hover:bg-ink/[0.06] transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 ${
          phone ? 'h-11 w-11 -mr-2 -my-2.5' : 'h-6 w-6'
        } ${open ? 'bg-ink/[0.08] text-zinc-50' : ''}`}
      >
        <Plus size={phone ? 18 : 14} aria-hidden="true" />
      </button>
      {open && (
        <div
          ref={menu}
          role="menu"
          aria-label="New"
          data-new-menu
          onKeyDown={onKey}
          style={cap || wcap ? { ...(cap ? { maxHeight: cap } : {}), ...(wcap ? { width: wcap } : {}) } : undefined}
          className={`absolute right-0 ${up ? 'bottom-full mb-1.5' : 'top-full mt-1.5'} z-50 w-60 max-h-[22rem] overflow-y-auto overscroll-contain rounded-xl border border-hairline-strong bg-surface-raised p-1.5 shadow-float normal-case tracking-normal font-normal animate-[t-rise_140ms_ease-out] motion-reduce:animate-none`}
        >
          <button type="button" role="menuitem" data-new-item="bot" onClick={pick(onBot)} className={row}>
            <UserPlus size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
            Bot
          </button>
          <button type="button" role="menuitem" data-new-item="team" onClick={pick(onTeam)} className={row}>
            <Users size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
            Team
          </button>
          {onChannel && (
            <button type="button" role="menuitem" data-new-item="channel" onClick={pick(onChannel)} className={row}>
              <Hash size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
              Channel
            </button>
          )}
          {/* Team from a template: each ready-made team opens its preview sheet. With none loaded (an older server,
              or still loading), the one item opens the New team form, which shows the same templates. */}
          <div role="separator" className="my-1 h-px bg-hairline" />
          {templates.length > 0 ? (
            <div role="group" aria-labelledby="kw-new-templates-head">
              <div id="kw-new-templates-head" className="px-2.5 pt-1 pb-0.5 text-meta text-zinc-400">
                Team from a template
              </div>
              {templates.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  role="menuitem"
                  data-new-item={`template:${t.id}`}
                  title={t.card_line}
                  onClick={pick(() => rt!.open({ kind: 'template', templateId: t.id }))}
                  className={row}
                >
                  {/* The template's own pixel creatures, as TeamTemplatePicks draws them (Mira S2) */}
                  <span className="flex shrink-0 -space-x-[5px]" aria-hidden="true">
                    {(t.bots ?? []).slice(0, 3).map((b) => (
                      <span key={b.key} className="rounded-full ring-2 ring-surface-raised">
                        <ModernAvatar role={b.avatar_sprite} name={b.name} size={16} />
                      </span>
                    ))}
                  </span>
                  <span className="truncate">{t.label} team</span>
                </button>
              ))}
            </div>
          ) : (
            <button type="button" role="menuitem" data-new-item="template" onClick={pick(onTeam)} className={row}>
              <LayoutTemplate size={16} className="shrink-0 text-zinc-400" aria-hidden="true" />
              Team from a template
            </button>
          )}
        </div>
      )}
    </span>
  );
};
