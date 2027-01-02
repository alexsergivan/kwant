import React, { useEffect, useReducer, useRef, useState, useSyncExternalStore } from 'react';
import { Archive, Check, Loader2, Plus, RotateCcw, Settings, X, AlertTriangle, KeyRound, Server, Briefcase, Users } from 'lucide-react';
import { markBusinessSpace, preloadBusiness } from '../business/space';
import { NewTag } from './NewTag';
import { ReadFailed } from './ReadFailed';
import { inDesktopApp } from '../externalLinks';
import { useHosted } from '../hosted';
import { moveDialog, serverForUrl, shortHost } from '../spaceMove';
import { MovedInCard, useMoveServers } from './SpaceMoveBits';
import { playSfx } from '../audio/chiptune';
import {
  SPACE_COLORS,
  SPACE_ICONS,
  Space,
  type SpaceCounts,
  firstUnusedColor,
  spaceColor,
  spaceIcon,
  spaceNameError,
  spaceSummary,
  spaceSummaryTitle,
  spacesApi,
} from '../spaces';
import { useEscapeLayer } from '../escape';
import { READ_LIMIT_MS, readWithin } from '../readWithin';
import { NeedsBitwardenError } from '../approvalMode';
import { SAVE_FIRST, acceptRiskText, restoreRiskLabel } from '../passwordStore';
import { MoveToBitwardenFirst, usePasswordStore } from './PasswordStorePanel';
import { devApi, devStore } from '../devMode';
import { DevBadge } from './DevModeSwitch';
import { glyphPx, iconKey, iconTitle, pixelIconFor } from '../spaceIcons';
import { useRailJust, onRailJustEnd } from '../railJust';
import { useSheetSlide } from '../useSheetSlide';
import { SheetHandle } from './SheetHandle';

const badge = (n: number) => (n > 99 ? '99+' : String(n));

/** 36j: a space icon as a 9x9 pixel glyph. Main tone is the space colour lifted 35% toward white; the detail is
 * the creatures' eye ink (--kw-wa-screen), so a space tile and a bot face read as one sprite sheet.
 * light-rail: inside a SpaceTile in light, layers.css sets --kw-space-glyph-keep/-mix (60 % + ink) so the glyph
 * reads on a light surface. The mix goes through style (fill), since var() in an SVG fill attribute isn't reliable in WebKit. */
export const SpaceGlyph: React.FC<{ rows: readonly string[]; px: number; colour: string; className?: string }> = ({ rows, px, colour, className }) => {
  const main = `color-mix(in srgb, ${colour} var(--kw-space-glyph-keep, 65%), var(--kw-space-glyph-mix, white))`;
  const cells: React.ReactNode[] = [];
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) {
      const ch = row[x];
      if (ch === '#' || ch === 'o') cells.push(<rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} {...(ch === 'o' ? { fill: 'var(--kw-wa-screen)' } : { style: { fill: main } })} />);
    }
  });
  return (
    <svg viewBox="0 0 9 9" width={px} height={px} shapeRendering="crispEdges" aria-hidden="true" focusable="false" data-space-glyph className={className}>
      {cells}
    </svg>
  );
};

/** The kit's holo sticker (the Verified foil) cut down to a 2 px ring. Only on the picked icon and the form's
 * preview tile: picked = earned. The rail, header, switcher and Space ready card never wear it. */
export const FoilRing: React.FC = () => <span aria-hidden="true" className="kw-sticker kw-sticker-holo kw-foil-ring" />;

/** A space's icon on its colour (a pixel glyph for the 24 picker icons, else the emoji); `dev` adds the Dev mode
 * `</>` badge bottom-right. `foil` (New space and Space settings only) adds the holo ring while the form is open;
 * `just` plays the one press + foil sweep after a change. */
export const SpaceTile: React.FC<{
  space: Pick<Space, 'id' | 'icon' | 'color'>;
  size?: number;
  className?: string;
  dev?: boolean;
  devBehind?: string;
  foil?: boolean;
  just?: boolean;
  onJustEnd?: (e: React.AnimationEvent) => void;
}> = ({ space, size = 40, className = '', dev = false, devBehind, foil = false, just = false, onJustEnd }) => {
  const c = spaceColor(space);
  const emoji = spaceIcon(space);
  const g = pixelIconFor(emoji);
  const tile = (
    <span
      aria-hidden="true"
      data-space-tile
      data-space-tile-foil={foil ? '' : undefined}
      onAnimationEnd={foil ? onJustEnd : undefined}
      className={`inline-flex items-center justify-center shrink-0 rounded-xl ${foil ? `relative isolate kw-tile-foiled${just ? ' kw-just' : ''}` : ''} ${dev ? '' : className}`}
      style={{ width: size, height: size, background: `${c}33`, boxShadow: `inset 0 0 0 1px ${c}66`, ...(g ? {} : { fontSize: size * 0.5 }) }}
    >
      {foil && <FoilRing />}
      {g ? <SpaceGlyph rows={g.rows} px={glyphPx(size)} colour={c} className={foil ? 'relative z-[1]' : undefined} /> : foil ? <span className="relative z-[1]">{emoji}</span> : emoji}
    </span>
  );
  if (!dev) return tile;
  return (
    <span className={`relative inline-flex shrink-0 ${className}`} data-dev-tile>
      {tile}
      <DevBadge behind={devBehind} />
    </span>
  );
};

/** An icon picker button's face: the glyph in the colour picked in the same form, so it previews the tile.
 * 18 px in a 36 px button; `className` grows it to 27 px in the phone's ~50 px buttons. */
export const PickerGlyph: React.FC<{ icon: string; colour: string; className?: string }> = ({ icon, colour, className }) => {
  const g = pixelIconFor(icon);
  return g ? <SpaceGlyph rows={g.rows} px={18} colour={colour} className={className} /> : <>{icon}</>;
};

const prefersReducedMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

/** space-icons-2: "just picked" for the picker and its preview tile. When the icon or colour changes (never on
 * first mount) it names the picked icon for one 160 ms press + 200 ms foil sweep, cleared on the sweep's
 * animationend (or a 400 ms backstop). A change while it is on doesn't restart it, so arrow-key repeat stays
 * calm; under reduced motion it never turns on. */
export function useJustPicked(icon: string, colour: string) {
  const [just, setJust] = useState<string | null>(null);
  const first = useRef(true);
  const on = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const end = () => {
    on.current = false;
    clearTimeout(timer.current);
    setJust(null);
  };
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    if (on.current || prefersReducedMotion()) return;
    on.current = true;
    setJust(icon);
    timer.current = setTimeout(end, 400);
  }, [icon, colour]);
  useEffect(() => () => clearTimeout(timer.current), []);
  const onJustEnd = (e: React.AnimationEvent) => {
    if (e.animationName === 'kw-foil-sweep') end();
  };
  return { just, onJustEnd };
}

/** space-icons-2: the 24-icon picker of New space and Space settings, one radio group. Tab enters it once (the
 * picked button, else the first) and leaves once; arrows move the pick (up/down by the grid's live column count,
 * 8 on desktop, 6 on a phone), Home/End go to the ends. The picked button wears the foil ring. */
export const SpaceIconPicker: React.FC<{
  id: string;
  value: string;
  colour: string;
  onChange: (icon: string) => void;
  just: string | null;
  onJustEnd: (e: React.AnimationEvent) => void;
  /** Grid columns per breakpoint, e.g. `grid-cols-6 sm:grid-cols-8 sm:w-max`. */
  gridClass: string;
  /** Button size per breakpoint (36 px desktop, square ≥44 px phone). */
  buttonClass: string;
  /** Grows the glyph to 27 px where the buttons are phone-sized. */
  glyphClass: string;
  disabled?: boolean;
}> = ({ id, value, colour, onChange, just, onJustEnd, gridClass, buttonClass, glyphClass, disabled = false }) => {
  const gridRef = useRef<HTMLDivElement>(null);
  const picked = SPACE_ICONS.findIndex((i) => iconKey(i) === iconKey(value));
  const pickedName = picked >= 0 ? pixelIconFor(SPACE_ICONS[picked])?.name : undefined;
  const move = (n: number) => {
    const next = (n + SPACE_ICONS.length) % SPACE_ICONS.length;
    onChange(SPACE_ICONS[next]);
    gridRef.current?.querySelectorAll<HTMLButtonElement>('[role="radio"]')[next]?.focus();
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    // ⌘←/⌘→ (Back/Forward on a Mac), Ctrl and Alt combos belong to the browser and OS.
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const from = Math.max(0, picked);
    const grid = gridRef.current;
    const cols = (grid && getComputedStyle(grid).gridTemplateColumns.split(' ').filter(Boolean).length) || 8;
    const to: Record<string, number> = {
      ArrowRight: from + 1,
      ArrowLeft: from - 1,
      ArrowDown: from + cols,
      ArrowUp: from - cols,
      Home: 0,
      End: SPACE_ICONS.length - 1,
    };
    if (!(e.key in to)) return;
    e.preventDefault();
    move(to[e.key]);
  };
  return (
    <fieldset>
      <legend id={`${id}-legend`} className="text-meta font-medium text-zinc-300 mb-1.5">
        Icon{pickedName && <span className="text-zinc-400 font-normal"> · {iconTitle(pickedName)}</span>}
      </legend>
      <div
        ref={gridRef}
        role="radiogroup"
        aria-labelledby={`${id}-legend`}
        data-space-icon-picker
        onKeyDown={onKeyDown}
        className={`grid gap-2 ${gridClass} ${disabled ? 'opacity-60 pointer-events-none' : ''}`}
      >
        {SPACE_ICONS.map((i, n) => {
          const on = n === picked;
          const name = pixelIconFor(i)?.name ?? i;
          return (
            <button
              key={i}
              type="button"
              role="radio"
              aria-checked={on}
              aria-label={`Icon: ${name}`}
              title={iconTitle(name)}
              tabIndex={on || (picked < 0 && n === 0) ? 0 : -1}
              onClick={() => onChange(i)}
              onAnimationEnd={on ? onJustEnd : undefined}
              className={`relative isolate rounded-lg flex items-center justify-center border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400 focus-visible:ring-offset-2 focus-visible:ring-offset-zinc-900 ${buttonClass} ${
                on ? `border-transparent${just === i ? ' kw-just' : ''}` : 'border-zinc-800 bg-zinc-950/40 hover:border-zinc-600 hover:bg-zinc-900'
              }`}
              style={on ? { background: `${colour}33` } : undefined}
            >
              {on && <FoilRing />}
              <PickerGlyph icon={i} colour={colour} className={`relative z-[1] ${glyphClass}`} />
            </button>
          );
        })}
      </div>
    </fieldset>
  );
};

/** The rail shows the badge on every Dev space, but the spaces list has no dev_mode field: ask each once. */
function useRailDevMode(spaces: Space[]) {
  useSyncExternalStore(devStore.subscribe, () => spaces.map((s) => (devStore.isOn(s.id) ? 1 : 0)).join(''), () => '');
  const ids = spaces.map((s) => s.id).join(',');
  useEffect(() => {
    for (const id of ids ? ids.split(',') : []) {
      if (devStore.get(id) || railAsked.has(id)) continue;
      railAsked.add(id);
      devApi.get(id).then((st) => devStore.set(id, st), () => undefined);
    }
  }, [ids]);
}
const railAsked = new Set<string>();

// ---------------------------------------------------------------------------
// Desktop rail

interface RailProps {
  spaces: Space[];
  currentId: string | null;
  onSwitch: (id: string) => void;
  onCreate: () => void;
  onOpenAppSettings: () => void;
  /** new-look-layers 2: Help for the current view, first in the small capsule (RailGuideHelp; none without a guide).
   * On a computer this is Pip (#2282): it shows in every sidebar state, with Pip's peek beside it. */
  help?: React.ReactNode;
}

/** new-look-layers 2 (direction.md rule 6): the rail is two capsules on the canvas. The big one holds the spaces
 * (each its own icon and colour, the `</>` Dev badge), a short rule and New space; the small one holds Help for the
 * current view and Settings. The current space sits on the lifted --kw-rail-tile with a plain 2 px --kw-rail-ring
 * after a 2 px capsule gap (D6, no foil). A space that needs you shows a --kw-rail-dot count; one with only unseen
 * activity keeps today's quiet dot. */
export const SpaceRail: React.FC<RailProps> = ({ spaces, currentId, onSwitch, onCreate, onOpenAppSettings, help }) => {
  useRailDevMode(spaces);
  // Living avatars: the space whose icon or colour was just saved plays one press + foil sweep (never on switch)
  const justId = useRailJust();
  return (
  <nav aria-label="Spaces" data-rail className="kw-rail hidden md:flex shrink-0 flex-col justify-between select-none">
    <div className="kw-rail-cap min-h-0" data-rail-capsule="spaces">
      {/* The list scrolls inside the capsule, so it clips what sticks out: py-1 and px-1 leave room for the current
          tile's ring (2 + 2 px) and the dot (-3 px). */}
      <ul className="flex flex-col items-center gap-2 min-h-0 overflow-y-auto overflow-x-hidden -m-1 p-1">
        {spaces.map((s, i) => {
          const active = s.id === currentId;
          const needs = active ? 0 : s.counts?.needs_you ?? 0;
          const fresh = !active && !needs && (s.counts?.unread ?? 0) > 0;
          const state = needs ? `, ${needs} ${needs === 1 ? 'needs' : 'need'} you` : fresh ? ', new activity' : '';
          return (
            <li key={s.id} className="flex justify-center">
              <button
                type="button"
                onClick={() => onSwitch(s.id)}
                data-rail-space={s.id}
                aria-current={active ? 'true' : undefined}
                aria-label={`${s.name}${devStore.isOn(s.id) ? ', Dev mode on' : ''}${state}`}
                title={`${s.name}${state}${i < 9 ? ` (Ctrl/⌘ ${i + 1})` : ''}`}
                className={`kw-rail-tile${active ? ' kw-rail-cur' : ''}`}
              >
                <SpaceTile
                  space={s}
                  size={40}
                  dev={devStore.isOn(s.id)}
                  devBehind="var(--kw-rail-capsule)"
                  foil={justId === s.id}
                  just={justId === s.id}
                  onJustEnd={onRailJustEnd}
                />
                {needs > 0 && (
                  <span data-rail-dot="needs" className="kw-rail-dot" aria-hidden="true">
                    {badge(needs)}
                  </span>
                )}
                {fresh && <span data-rail-dot="fresh" className="kw-rail-dot-quiet" aria-hidden="true" />}
              </button>
            </li>
          );
        })}
      </ul>
      <hr className="kw-rail-rule" aria-hidden="true" />
      <button type="button" onClick={onCreate} aria-label="New space" title="New space" data-rail-new className="kw-rail-tile kw-rail-btn">
        <Plus size={20} aria-hidden="true" />
      </button>
    </div>
    <div className="kw-rail-cap" data-rail-capsule="settings">
      {help}
      <button
        type="button"
        onClick={onOpenAppSettings}
        data-settings-opener
        data-preload="settings"
        aria-label="Settings (all spaces)"
        title="Settings (all spaces)"
        className="kw-rail-tile kw-rail-btn"
      >
        <Settings size={20} aria-hidden="true" />
      </button>
    </div>
  </nav>
  );
};

// ---------------------------------------------------------------------------
// Switcher: a popover under the space header (desktop) or a bottom sheet (phone)

interface SwitcherProps {
  spaces: Space[];
  currentId: string | null;
  onSwitch: (id: string) => void;
  onCreate: () => void;
  onOpenSpaceSettings: () => void;
  onOpenArchived: () => void;
  onClose: () => void;
  /** Bottom sheet on phones. */
  sheet?: boolean;
  /** The current space's counts as its header shows them (without the guide), so the header and this list agree. */
  currentCounts?: SpaceCounts;
}

export const SpaceSwitcher: React.FC<SwitcherProps> = ({ spaces, currentId, onSwitch, onCreate, onOpenSpaceSettings, onOpenArchived, onClose, sheet, currentCounts }) => {
  const sheetRef = useRef<HTMLDivElement>(null);
  const slide = useSheetSlide(sheetRef, !!sheet, onClose);
  const ref = useRef<HTMLDivElement>(null);
  const current = spaces.find((s) => s.id === currentId);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    const onDown = (e: MouseEvent) =>
      !sheet &&
      ref.current &&
      !ref.current.contains(e.target as Node) &&
      !(e.target as Element).closest?.('[data-space-toggle]') &&
      onClose();
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onDown);
    ref.current?.querySelector<HTMLElement>('[aria-current="true"]')?.focus();
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onDown);
    };
  }, [onClose, sheet]);

  const item = 'w-full flex items-center gap-2.5 px-2.5 py-2 rounded-lg text-left text-meta transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400';
  // away-p1b: where a moved space runs. On the Mac: the server it went to; on the server (phone): this server.
  const servers = useMoveServers(spaces.some((s) => s.moved));
  const here = typeof location !== 'undefined' ? shortHost(location.hostname) : 'this server';
  const runsOn = (s: Space): string | null =>
    s.moved ? serverForUrl(servers ?? [], s.moved.server_url).name : s.moved_in ? here : null;
  const second = (s: Space) => {
    const where = runsOn(s);
    const counts = s.id === currentId && currentCounts ? currentCounts : s.counts;
    if (!where) return spaceSummary(counts);
    const n = counts?.bots ?? 0;
    return `${n} ${n === 1 ? 'bot' : 'bots'}, runs on ${where}`;
  };
  // H2 §8.3: a kwant Cloud space already runs on kwant's server; nothing to move.
  const { hosted } = useHosted();
  const canMove = !hosted && !!current && !current.moved && inDesktopApp();
  const list = (
    <div ref={ref} role="menu" aria-label="Switch space" className="space-y-0.5">
      {spaces.map((s) => {
        const active = s.id === currentId;
        return (
          <button
            key={s.id}
            type="button"
            role="menuitem"
            aria-current={active ? 'true' : undefined}
            onClick={() => {
              onClose();
              if (!active) onSwitch(s.id);
            }}
            className={`${item} ${active ? 'bg-zinc-800 text-zinc-100' : 'text-zinc-300 hover:bg-zinc-800/60'}`}
          >
            <SpaceTile space={s} size={28} />
            <span className="flex-1 min-w-0">
              <span className="block font-medium truncate">{s.name}</span>
              <span className="block text-meta text-zinc-500 truncate" title={runsOn(s) ? second(s) : spaceSummaryTitle(s.counts)} data-space-second>{second(s)}</span>
            </span>
            {!active && (s.counts?.unread ?? 0) > 0 && (
              <span className="min-w-[18px] px-1.5 py-px rounded-full bg-bad-soft text-bad text-meta font-semibold text-center">{badge(s.counts.unread)}</span>
            )}
            {active && <Check size={14} className="text-sky-400" aria-hidden="true" />}
          </button>
        );
      })}
      <div className="my-1 border-t border-zinc-800" />
      <button type="button" role="menuitem" onClick={() => { onClose(); onCreate(); }} className={`${item} text-sky-300 hover:bg-sky-500/10`}>
        <Plus size={15} aria-hidden="true" /> New space
      </button>
      {current && (
        <button type="button" role="menuitem" onClick={() => { onClose(); onOpenSpaceSettings(); }} className={`${item} text-zinc-300 hover:bg-zinc-800/60`}>
          <Settings size={15} aria-hidden="true" /> {current.name} settings
        </button>
      )}
      {canMove && (
        <button
          type="button"
          role="menuitem"
          data-space-move
          onClick={() => {
            onClose();
            moveDialog.open({ spaceId: current.id, from: 'menu' });
          }}
          className={`${item} min-h-[44px] text-zinc-300 hover:bg-zinc-800/60`}
        >
          <Server size={15} aria-hidden="true" className="shrink-0 text-accent-ink" />
          <span className="min-w-0 flex-1">
            <span className="block font-medium">Keep running while this Mac is off</span>
            <span className="block text-meta text-muted">Move it to your kwant server</span>
          </span>
          <NewTag id="space-move" className="shrink-0" />
        </button>
      )}
      <button type="button" role="menuitem" onClick={() => { onClose(); onOpenArchived(); }} className={`${item} text-zinc-300 hover:bg-zinc-800/60`}>
        <Archive size={15} aria-hidden="true" /> Archived spaces
      </button>
    </div>
  );

  if (sheet) {
    return (
      <div className="fixed inset-0 z-50 bg-scrim flex items-end" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
        <div ref={sheetRef} className="kw-sheet w-full max-h-[80vh] overflow-y-auto rounded-t-2xl bg-zinc-900 border-t border-zinc-800 p-3 pb-6 shadow-2xl">
          <SheetHandle slide={slide} className="-mx-3 -mt-3 pb-2 pt-3" />
          <p {...slide} className="px-2.5 pb-2 text-meta font-semibold text-zinc-500">Spaces</p>
          {list}
          {current?.moved_in && <MovedInCard space={current} server={here} />}
        </div>
      </div>
    );
  }
  return <div className="absolute left-2 w-[300px] top-full mt-1 z-40 rounded-xl border border-zinc-700/70 bg-zinc-900 p-1.5 shadow-2xl">{list}</div>;
};

// ---------------------------------------------------------------------------
// Dialog frame shared by the space dialogs

const Dialog: React.FC<{
  title: string;
  subtitle?: string;
  labelId: string;
  onClose: () => void;
  children: React.ReactNode;
  wide?: boolean;
  /** Changes Escape would lose: it does nothing while there are some. */
  unsaved?: boolean;
}> = ({ title, subtitle, labelId, onClose, children, wide, unsaved }) => {
  const rootRef = useRef<HTMLDivElement>(null);
  useEscapeLayer(rootRef, true, onClose, { modal: true, unsaved });
  return (
    <div className="kw-dialog kw-dialog-bottom fixed inset-0 z-50 bg-scrim backdrop-blur-sm flex items-end sm:items-center justify-center sm:p-4" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={rootRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelId}
        className={`kw-dialog-panel outline-none bg-zinc-900 border border-zinc-800 rounded-t-2xl sm:rounded-2xl w-full ${wide ? 'sm:max-w-xl' : 'sm:max-w-md'} max-h-[92vh] overflow-y-auto p-4 sm:p-6 text-zinc-100 shadow-2xl space-y-5`}
      >
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 id={labelId} className="text-ui font-semibold text-zinc-100">{title}</h2>
            {subtitle && <p className="mt-0.5 text-meta text-zinc-400">{subtitle}</p>}
          </div>
          <button type="button" onClick={onClose} aria-label="Close" className="p-1.5 rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 transition-colors">
            <X size={18} />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------
// New space

interface NewSpaceProps {
  /** Every space, archived ones too, for taken names and colours. */
  spaces: Space[];
  onClose: () => void;
  /** `addAccounts`: open the new space's Accounts next. */
  onCreated: (space: Space, addAccounts: boolean) => void;
}

export const NewSpaceModal: React.FC<NewSpaceProps> = ({ spaces, onClose, onCreated }) => {
  const [name, setName] = useState('');
  // Like the colour, the first icon no other space uses, so two spaces don't look alike on the rail.
  const [icon, setIcon] = useState(() => SPACE_ICONS.find((i) => !spaces.some((s) => s.icon === i)) ?? SPACE_ICONS[0]);
  const [color, setColor] = useState(() => firstUnusedColor(spaces));
  const [thisMachine, setThisMachine] = useState(true);
  const [addAccounts, setAddAccounts] = useState(true);
  // A Business space opens on Otto's desk and nothing else; an ordinary one on its bots and chats.
  const [business, setBusiness] = useState(false);
  const [touched, setTouched] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const nameErr = spaceNameError(name, spaces.map((s) => s.name));
  const nameRef = useRef<HTMLInputElement>(null);
  useEffect(() => nameRef.current?.focus(), []);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setTouched(true);
    if (nameErr || saving) return;
    setSaving(true);
    setError(null);
    try {
      const space = await spacesApi.create({ name: name.trim(), icon, color, this_machine_enabled: thisMachine });
      if (business) markBusinessSpace(space.id);
      playSfx('coin');
      onCreated(space, addAccounts);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Couldn’t create the space.');
      setSaving(false);
    }
  };

  const preview = { id: 'preview', icon, color };
  const { just, onJustEnd } = useJustPicked(icon, color);
  const picked = SPACE_ICONS.some((i) => iconKey(i) === iconKey(icon));
  return (
    <Dialog title="New space" subtitle="Its own bots, teams, accounts and chats. Nothing is shared with your other spaces." labelId="new-space-title" onClose={onClose} unsaved={!!name.trim()}>
      <form onSubmit={submit} className="space-y-4" noValidate>
        <div role="group" aria-label="Kind of space" className="grid grid-cols-2 gap-2" data-space-kind>
          {([
            [false, Users, 'Bots and chats', 'Your own bots, teams and chats.'],
            [true, Briefcase, 'Business', 'Only Otto’s desk: start and run a business.'],
          ] as const).map(([biz, Icon, title, detail]) => (
            <button
              key={title}
              type="button"
              aria-pressed={business === biz}
              onPointerEnter={biz ? () => void preloadBusiness() : undefined}
              onClick={() => {
                setBusiness(biz);
                if (biz && !name.trim()) setName(spaces.some((s) => s.name.toLowerCase() === 'business') ? '' : 'Business');
                if (biz && !spaces.some((s) => s.icon === '💼')) setIcon('💼');
              }}
              className={`text-left p-3 rounded-xl border transition-colors ${business === biz ? 'border-sky-500 bg-sky-500/10' : 'border-zinc-800 bg-zinc-950/60 hover:border-zinc-600'}`}
            >
              <span className="flex items-center gap-1.5 text-meta font-medium text-zinc-100">
                <Icon size={14} className={business === biz ? 'text-sky-400' : 'text-zinc-500'} aria-hidden="true" /> {title}
              </span>
              <span className="block mt-0.5 text-meta text-zinc-500">{detail}</span>
            </button>
          ))}
        </div>

        <div className="flex items-center gap-3">
          <SpaceTile space={preview} size={48} foil={picked} just={!!just} onJustEnd={onJustEnd} />
          <div className="flex-1 min-w-0">
            <label htmlFor="space-name" className="block text-meta font-medium text-zinc-300 mb-1">Name</label>
            <input
              id="space-name"
              ref={nameRef}
              value={name}
              maxLength={60}
              onChange={(e) => setName(e.target.value)}
              onBlur={() => setTouched(true)}
              placeholder="Personal"
              aria-invalid={touched && !!nameErr}
              aria-describedby="space-name-error"
              className={`w-full bg-zinc-950 border rounded-lg px-3 py-2 text-ui text-zinc-100 placeholder-zinc-600 ${
                touched && nameErr ? 'border-bad' : 'border-zinc-800 focus:border-sky-500 focus:outline-none'
              }`}
            />
          </div>
        </div>
        <p id="space-name-error" className="-mt-2 text-meta text-bad min-h-[1em]">{touched ? nameErr : ''}</p>

        <SpaceIconPicker
          id="new-space-icon"
          value={icon}
          colour={color}
          onChange={setIcon}
          just={just}
          onJustEnd={onJustEnd}
          gridClass="grid-cols-6 sm:grid-cols-8 sm:w-max"
          buttonClass="aspect-square min-h-11 sm:h-9 sm:w-9 sm:min-h-0"
          glyphClass="max-sm:w-[27px] max-sm:h-[27px]"
          disabled={saving}
        />

        <fieldset>
          <legend className="text-meta font-medium text-zinc-300 mb-1.5">Colour</legend>
          <div className="flex flex-wrap gap-2">
            {SPACE_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                aria-pressed={color === c}
                aria-label={`Colour ${c}`}
                onClick={() => setColor(c)}
                className={`w-7 h-7 rounded-full transition-transform ${color === c ? 'ring-2 ring-white ring-offset-2 ring-offset-zinc-900 scale-110' : 'hover:scale-110'}`}
                style={{ background: c }}
              />
            ))}
          </div>
        </fieldset>

        <div className="flex items-start gap-3 bg-zinc-950/60 p-3 rounded-xl border border-zinc-800">
          <div className="flex-1">
            <p id="space-this-machine" className="text-meta font-medium text-zinc-200">Use This machine</p>
            <p className="text-meta text-zinc-500">
              Bots here can use the CLIs signed in on this computer. Turn it off to keep this space on its own accounts only; bots never fall back to it.
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={thisMachine}
            aria-labelledby="space-this-machine"
            onClick={() => setThisMachine((v) => !v)}
            className="shrink-0 -m-3 p-3 rounded-full focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
          >
            <span className={`relative block w-9 h-5 rounded-full transition-colors ${thisMachine ? 'bg-sky-600' : 'bg-zinc-700'}`}>
              <span className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform motion-reduce:transition-none ${thisMachine ? 'translate-x-4' : ''}`} />
            </span>
          </button>
        </div>

        <label className="flex items-start gap-3 bg-zinc-950/60 p-3 rounded-xl border border-zinc-800 cursor-pointer">
          <input type="checkbox" checked={addAccounts} onChange={(e) => setAddAccounts(e.target.checked)} className="mt-0.5 accent-sky-500" aria-describedby="space-add-accounts-detail" />
          <span className="flex-1">
            <span className="flex items-center gap-1.5 text-meta font-medium text-zinc-200">
              <KeyRound size={12} className="text-sky-400" aria-hidden="true" /> Add accounts next
            </span>
            <span id="space-add-accounts-detail" className="block text-meta text-zinc-500">
              Sign in to more Claude, Codex or Grok accounts, or add an Anthropic, OpenAI or xAI API key. They stay in this space.
            </span>
          </span>
        </label>

        {error && (
          <div role="alert" className="bg-bad/10 border border-bad/20 text-bad px-3 py-2 rounded-lg text-meta flex items-center gap-2">
            <AlertTriangle size={14} /> <span>{error}</span>
          </div>
        )}

        <div className="flex justify-end gap-2 pt-1">
          <button type="button" onClick={onClose} className="px-3.5 py-2 rounded-lg text-meta font-medium text-zinc-300 hover:text-zinc-100 hover:bg-zinc-800">
            Cancel
          </button>
          <button
            type="submit"
            disabled={saving}
            className="px-4 py-2 rounded-lg text-meta font-medium text-white bg-sky-600 hover:bg-sky-700 disabled:opacity-50 flex items-center gap-1.5"
          >
            {saving && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
            {saving ? 'Creating…' : 'Create space'}
          </button>
        </div>
      </form>
    </Dialog>
  );
};

// ---------------------------------------------------------------------------
// Archived spaces

/** The archived spaces, or the sentence the server refused them with. Fails when no whole answer came: the browser's words stay out. */
const readArchived = (ms: number, left: AbortSignal): Promise<Space[] | string> =>
  readWithin((...a) => fetch(...a), ms, left, async (send) => {
    let refused = false;
    try {
      return await spacesApi.archived(async (...a) => {
        const r = await send(...a);
        refused = !r.ok;
        return r;
      });
    } catch (e) {
      if (refused && e instanceof Error) return e.message;
      throw e;
    }
  });

export const ArchivedSpacesModal: React.FC<{ onClose: () => void; onRestored: (space: Space) => void; readLimit?: number }> = ({
  onClose,
  onRestored,
  readLimit = READ_LIMIT_MS,
}) => {
  const [list, setList] = useState<Space[] | null>(null);
  // Why the list isn't here. `error` is a restore that failed.
  const [failed, setFailed] = useState<string | null>(null);
  const [attempt, askAgain] = useReducer((n: number) => n + 1, 0);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  // The server wants the one-time choice before this space comes back (0.7.3 A3, as in the approvals confirm).
  const [risk, setRisk] = useState<{ id: string; message: string; count: number | null } | null>(null);
  const passwords = usePasswordStore(!!risk, true);
  useEffect(() => {
    // Closing the window stops the request and its timer. A restore isn't stopped and has no limit.
    const left = new AbortController();
    readArchived(readLimit, left.signal).then(
      (got) => (typeof got === 'string' ? setFailed(got) : setList(got)),
      () => setFailed('Couldn’t load archived spaces.'),
    );
    return () => left.abort();
  }, [attempt, readLimit]);

  const restore = async (s: Space, acceptRisk = false) => {
    setBusy(s.id);
    setError(null);
    try {
      const restored = await spacesApi.patch(s.id, acceptRisk ? { archived: false, accept_risk: true } : { archived: false });
      setRisk(null);
      setList((prev) => prev?.filter((x) => x.id !== s.id) ?? null);
      playSfx('coin');
      onRestored(restored);
    } catch (e) {
      if (e instanceof NeedsBitwardenError && e.canAccept && !acceptRisk) setRisk({ id: s.id, message: e.message, count: e.localCount });
      else setError(e instanceof Error ? e.message : 'Couldn’t restore the space.');
    } finally {
      setBusy(null);
    }
  };

  return (
    <Dialog title={`Archived spaces${list ? ` (${list.length})` : ''}`} subtitle="Their routines are paused and nothing new runs until you restore them." labelId="archived-title" onClose={onClose}>
      {error && <p role="alert" className="text-meta text-bad">{error}</p>}
      {failed && (
        <ReadFailed
          text={failed}
          onRetry={(button) => {
            button.closest<HTMLElement>('[role="dialog"]')?.focus();
            setFailed(null);
            askAgain();
          }}
        />
      )}
      {!list && !failed && (
        <p role="status" className="flex items-center gap-2 text-meta text-zinc-400"><Loader2 size={13} className="animate-spin motion-reduce:animate-none" /> Loading…</p>
      )}
      {list?.length === 0 && <p className="text-meta text-zinc-500">No archived spaces.</p>}
      <ul className="space-y-1.5">
        {list?.map((s) => (
          <li key={s.id} className="flex flex-wrap items-center gap-3 p-2.5 rounded-xl border border-zinc-800 bg-zinc-950/50">
            <SpaceTile space={s} size={32} />
            <div className="flex-1 min-w-0">
              <p className="text-meta font-medium text-zinc-200 truncate">{s.name}</p>
              <p className="text-meta text-zinc-500">{spaceSummary(s.counts)}</p>
              {s.paused_routines ? (
                <p className="text-meta text-warn/80">
                  {s.paused_routines} {s.paused_routines === 1 ? 'routine' : 'routines'} paused
                </p>
              ) : null}
            </div>
            <button
              type="button"
              disabled={busy === s.id}
              onClick={() => restore(s)}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-meta font-medium text-sky-300 border border-sky-500/30 bg-sky-500/10 hover:bg-sky-500/20 disabled:opacity-50"
            >
              {busy === s.id ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" /> : <RotateCcw size={12} />}
              Restore
            </button>
            {risk?.id === s.id && (
              <div role="group" aria-label={`Restore ${s.name}`} className="basis-full rounded-lg border border-warn/40 bg-warn/10 p-2.5 space-y-2" data-restore-accept-risk>
                <p className="text-meta text-warn leading-snug">{risk.count ? acceptRiskText(risk.count) : risk.message}</p>
                <div className="flex flex-wrap items-start gap-2">
                  <button
                    type="button"
                    autoFocus
                    disabled={busy === s.id}
                    onClick={() => restore(s, true)}
                    className="kw-focus px-2.5 py-1.5 rounded-lg text-meta font-semibold text-zinc-950 bg-sky-500 hover:bg-sky-400 disabled:opacity-50"
                    data-restore-save
                  >
                    {restoreRiskLabel(risk.count)}
                  </button>
                  <MoveToBitwardenFirst store={passwords} label={SAVE_FIRST.bitwarden} quiet onMoved={() => restore(s)} />
                  <button type="button" onClick={() => setRisk(null)} className="px-2.5 py-1.5 rounded-lg text-meta font-medium text-zinc-300 hover:text-zinc-100 hover:bg-zinc-800">
                    Cancel
                  </button>
                </div>
              </div>
            )}
          </li>
        ))}
      </ul>
    </Dialog>
  );
};
