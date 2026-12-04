// 0.10.9 project-map-tab: the Dev desk's Map tab (Mira's project-map/design.md §1-4, §6, States). Parts are
// absolutely placed buttons on the rank/order grid with one SVG for the wires: no graph library, no mermaid.
// Live-wire marks follow where the flag came from: solid hatch for a rule, half for the bot's own read.

import React, { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Blocks,
  BookOpen,
  Box,
  Calculator,
  ChartLine,
  Check,
  Circle,
  CircleAlert,
  Cloud,
  Cog,
  Cpu,
  Database,
  FileText,
  Folder,
  GitBranch,
  Globe,
  Info,
  Laptop,
  LayoutDashboard,
  Link2,
  Lock,
  MessageCircle,
  Monitor,
  Package,
  Plus,
  RefreshCw,
  Rocket,
  ScrollText,
  Send,
  Server,
  ShieldAlert,
  SlidersHorizontal,
  Undo2,
  Unlink,
  X,
  Zap,
  type LucideIcon,
} from 'lucide-react';
import {
  SOURCE_WORDS,
  FLAG_WORDS,
  MAIN_FOLDER,
  addedToast,
  agoText,
  botFor,
  drawnMap,
  folderOf,
  linkOffer,
  linkedFolders,
  namesWords,
  notDrawnLine,
  removedToast,
  drawingBotId,
  depsSentence,
  flagWords,
  hatchOf,
  layoutMap,
  outsideLine,
  liveParts,
  mapStore,
  mapView,
  neighbours,
  nextPart,
  outsideParts,
  partLabel,
  partOrder,
  phoneRows,
  phoneWireLine,
  registrySub,
  registryTitle,
  shortSha,
  talksTo,
  type MapData,
  type MapFolder,
  type MapLink,
  type MapPart,
  type MapRegistry,
  type MoveKey,
  type ProjectMap,
} from '../../dev/map';
import { ModernAvatar } from '../ModernAvatar';
import { SpaceGlyph } from '../Spaces';
import { SPACE_PIXEL_ICONS } from '../../spaceIcons';
import { Dialog } from './WorktreesTab';
import { useFocusAfterRender } from '../../focusAfterRender';

/** App re-sends the `dev_card` SSE as this window event (DevDesk's DEV_CARD_EVENT; repeated to keep the import one-way). */
const DEV_CARD_EVENT = 'kwant:dev-card';
/** While a map is being drawn, read it again this often, on top of every dev card event (no tight loop). */
export const DRAWING_REREAD_MS = 20_000;

const focusRing = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400';

/** The icons a drawing bot may name (design examples); anything else is a plain box. A fixed set keeps the bundle small. */
const ICONS: Record<string, LucideIcon> = {
  blocks: Blocks,
  'book-open': BookOpen,
  calculator: Calculator,
  'chart-line': ChartLine,
  cloud: Cloud,
  cog: Cog,
  cpu: Cpu,
  database: Database,
  'git-branch': GitBranch,
  globe: Globe,
  laptop: Laptop,
  'layout-dashboard': LayoutDashboard,
  lock: Lock,
  'message-circle': MessageCircle,
  monitor: Monitor,
  package: Package,
  rocket: Rocket,
  'scroll-text': ScrollText,
  send: Send,
  server: Server,
  'shield-alert': ShieldAlert,
  'sliders-horizontal': SlidersHorizontal,
  folder: Folder,
};
const PartIcon: React.FC<{ name: string; size?: number }> = ({ name, size = 14 }) => {
  const I = ICONS[name] ?? Box;
  return <I size={size} aria-hidden="true" />;
};

const STAR = Object.values(SPACE_PIXEL_ICONS).find((i) => i.name === 'star');

export interface MapBot {
  id: string;
  name: string;
  role?: string | null;
}

/** The map of one repo; reads again on dev card events and, while drawing, every 20 s. */
export function useMap(space: string, repo: string | null, on: boolean): MapData {
  const data = useSyncExternalStore(mapStore.subscribe, () => mapStore.get(space, repo), () => mapStore.get(space, repo));
  useEffect(() => {
    if (on) void mapStore.load(space, repo);
  }, [space, repo, on]);
  useEffect(() => {
    if (!on) return undefined;
    const onCard = (e: Event) => {
      const id = (e as CustomEvent<{ space_id?: string } | undefined>).detail?.space_id;
      if (!id || id === space) void mapStore.load(space, repo);
    };
    window.addEventListener(DEV_CARD_EVENT, onCard);
    return () => window.removeEventListener(DEV_CARD_EVENT, onCard);
  }, [space, repo, on]);
  const drawing = data.asked || data.map?.stale?.kind === 'drawing';
  useEffect(() => {
    if (!on || !drawing) return undefined;
    const t = window.setInterval(() => void mapStore.load(space, repo), DRAWING_REREAD_MS);
    return () => window.clearInterval(t);
  }, [space, repo, on, drawing]);
  return data;
}

export interface MapPanelProps {
  space: string;
  /** The repo key sent as `?repo=` (null: the space's only repo). */
  repo: string | null;
  /** "kwant": the repo's short name, for "Map of kwant" before a map names it. */
  repoName: string | null;
  hasRepo: boolean;
  data: MapData;
  bots: MapBot[];
  phone?: boolean;
  now?: number;
  /** A "Bots working now" row opens the Worktrees tab. */
  onOpenWorktrees?: () => void;
  /** B2a: the bots on the project's team, who get to read a linked folder (the Add dialog names them). Unknown: null. */
  team?: MapBot[] | null;
}

/** How long the Add / Remove toast stays (design §7: Undo for 8 s). */
export const LINK_TOAST_MS = 8000;

interface LinkToast {
  id: number;
  title: string;
  sub: string;
  undo?: () => void;
}

/** What the canvas needs to offer Add and Remove. */
interface LinkUi {
  onAdd: (l: MapLink, from: HTMLElement) => void;
  onRemove: (f: MapFolder) => void;
  busy: string | null;
  /** Mira F2: the not-drawn region's next step, the same drawing as "Draw the map". */
  onDraw: () => void;
  drawing: boolean;
}

export const MapPanel: React.FC<MapPanelProps> = ({ space, repo, repoName, hasRepo, data, bots, phone = false, now, onOpenWorktrees, team = null }) => {
  const view = mapView(data, hasRepo);
  const draw = useCallback(() => void mapStore.draw(space, repo), [space, repo]);
  const name = data.map?.project.name ?? repoName ?? 'this repo';
  // B2a: Add (dialog), Remove (one press) and their Undo toasts.
  const [adding, setAdding] = useState<MapLink | null>(null);
  const addFrom = useRef<HTMLElement | null>(null);
  const [toast, setToast] = useState<LinkToast | null>(null);
  const [linkError, setLinkError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const focusAfter = useFocusAfterRender();
  const focusSoon = (selector: string) => focusAfter(() => document.querySelector<HTMLElement>(selector));
  useEffect(() => {
    if (!toast) return undefined;
    const t = window.setTimeout(() => setToast(null), LINK_TOAST_MS);
    return () => window.clearTimeout(t);
  }, [toast]);
  const fail = (e: unknown, what: string) => setLinkError(e instanceof Error ? e.message : what);
  const unlink = async (f: MapFolder, thenToast: boolean): Promise<void> => {
    setBusy(f.id);
    setLinkError(null);
    try {
      const after = await mapStore.linked(space, repo, { remove: f.id });
      if (!thenToast) {
        setToast(null);
        return;
      }
      const path = f.path;
      setToast({ id: Date.now(), ...removedToast(f.name, name), undo: path ? () => void relink(path) : undefined });
      // The region is gone: focus goes to the folder's dependency box when the map lists one.
      const box = after?.deps.links.find((l) => l.kind === 'local_folder' && l.path === path);
      if (box) focusSoon(`[data-map-dep="link:${box.id}"] [data-map-dep-main]`);
    } catch (e) {
      fail(e, 'Couldn’t remove it.');
      void mapStore.load(space, repo);
    } finally {
      setBusy(null);
    }
  };
  const relink = async (path: string): Promise<void> => {
    setToast(null);
    setLinkError(null);
    try {
      await mapStore.linked(space, repo, { add: { path } });
    } catch (e) {
      fail(e, 'Couldn’t add it back.');
    }
  };
  const add = async (l: MapLink): Promise<string | null> => {
    try {
      const after = await mapStore.linked(space, repo, { add: { link_id: l.id } });
      const rows = after ? linkedFolders(after) : [];
      const row = rows.find((f) => !!l.path && f.path === l.path) ?? rows.find((f) => f.name === l.name) ?? null;
      setAdding(null);
      setLinkError(null);
      setToast({ id: Date.now(), ...addedToast(row?.name ?? l.name, name), undo: row ? () => void unlink(row, false) : undefined });
      if (row) focusSoon(`[data-map-linked-remove="${row.id}"]`);
      return null;
    } catch (e) {
      // A stale tab (already linked, or gone): re-read so the box stops offering what the server refuses.
      void mapStore.load(space, repo);
      return e instanceof Error ? e.message : 'Couldn’t add it.';
    }
  };
  const linkUi: LinkUi = {
    onAdd: (l, from) => {
      addFrom.current = from;
      setAdding(l);
    },
    onRemove: (f) => void unlink(f, true),
    busy,
    onDraw: draw,
    drawing: data.asked,
  };
  const closeAdd = () => {
    setAdding(null);
    const el = addFrom.current;
    if (el && el.isConnected) el.focus();
  };
  const failed = data.map?.stale?.kind === 'draw_failed' ? data.map.stale : null;
  const failBanner = failed ? (
    <div role="alert" className="kw-dm-banner" data-tone="bad" data-map-failed>
      <CircleAlert size={14} aria-hidden="true" />
      <span className="flex-1 min-w-0">
        Couldn’t draw the map{failed.why ? `: ${failed.why.replace(/([^.!?])$/, '$1.')}` : '.'}
        {view.kind === 'map' ? ' The last map is shown.' : ''}
      </span>
      <button type="button" onClick={draw} disabled={data.asked} className={`kw-btn-ghost ${phone ? 'min-h-[44px]' : ''} ${focusRing}`} data-map-retry>
        Try again
      </button>
    </div>
  ) : null;
  const drawError = data.drawError ? (
    <div role="alert" className="kw-dm-banner" data-tone="bad" data-map-draw-error>
      <CircleAlert size={14} aria-hidden="true" />
      <span className="flex-1 min-w-0">{data.drawError}</span>
    </div>
  ) : null;

  if (view.kind === 'loading') return <p className="text-meta text-zinc-400 py-6 text-center" role="status">Reading the map…</p>;
  if (view.kind === 'error')
    return (
      <div role="alert" className="kw-dm-banner" data-tone="bad" data-map-error>
        <CircleAlert size={14} aria-hidden="true" />
        <span className="flex-1 min-w-0">{view.text}</span>
        <button type="button" onClick={() => void mapStore.load(space, repo)} className={`kw-btn-ghost ${focusRing}`}>
          Try again
        </button>
      </div>
    );
  if (view.kind === 'no_repo')
    return (
      <EmptyState title="No map yet" data="no_repo" text="Maps show up once there’s a repo. Link a repo from Dev mode in the sidebar." />
    );
  if (view.kind === 'none')
    return (
      <div className="space-y-3">
        {failBanner}
        {drawError}
        <EmptyState
          title="No map yet"
          data="none"
          text={`A map shows the parts of ${name}, how they talk to each other, and which ones touch money, production or secrets. A bot reads folders, manifests and the README. Nothing is run.`}
        >
          {!failed && (
            <button type="button" onClick={draw} disabled={data.asked} className={`kw-btn-primary mt-3 ${phone ? 'min-h-[44px]' : ''} ${focusRing}`} data-map-draw>
              Draw the map
            </button>
          )}
        </EmptyState>
      </div>
    );
  if (view.kind === 'drawing') return <DrawingState name={name} map={view.map} bots={bots} />;
  return (
    <div className="space-y-3">
      {view.map.stale?.kind === 'drawing' && (
        <div role="status" className="kw-dm-banner" data-map-redrawing>
          <RefreshCw size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
          <span className="flex-1 min-w-0">{botFor(drawingBotId(view.map), bots)?.name ?? 'A bot'} is drawing a new map. This one stays until it’s done.</span>
        </div>
      )}
      {failBanner}
      {drawError}
      {linkError && (
        <div role="alert" className="kw-dm-banner" data-tone="bad" data-map-link-error>
          <CircleAlert size={14} aria-hidden="true" />
          <span className="flex-1 min-w-0">{linkError}</span>
        </div>
      )}
      <MapView map={drawnMap(view.map)} bots={bots} phone={phone} now={now} onOpenWorktrees={onOpenWorktrees} link={linkUi} />
      {adding && <AddDialog link={adding} project={name} team={team ?? []} phone={phone} onCancel={closeAdd} onAdd={() => add(adding)} />}
      <p className="sr-only" aria-live="polite" data-map-live>
        {toast ? `${toast.title}. ${toast.sub}` : ''}
      </p>
      {toast && (
        <div className="fixed inset-x-0 bottom-4 z-[70] flex justify-center px-4 pointer-events-none" data-map-toast>
          <div className="kw-dm-toast pointer-events-auto">
            <Check size={16} className="kw-dm-ok shrink-0" aria-hidden="true" />
            <span className="min-w-0 flex-1">
              <b>{toast.title}</b>
              <small>{toast.sub}</small>
            </span>
            {toast.undo && (
              <button type="button" onClick={toast.undo} className={`kw-btn-ghost shrink-0 ${phone ? 'min-h-[44px]' : 'h-8'} ${focusRing}`} data-map-toast-undo>
                <Undo2 size={14} aria-hidden="true" />
                Undo
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
};

/** The Add dialog (design §7 "Local folder"), read-only in B2a: bots read the folder and change files only in the
 *  project's own folder. No facts the server doesn't send (no file counts, no git state). */
const AddDialog: React.FC<{ link: MapLink; project: string; team: MapBot[]; phone: boolean; onCancel: () => void; onAdd: () => Promise<string | null> }> = ({ link, project, team, phone, onCancel, onAdd }) => {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const primary = useRef<HTMLButtonElement>(null);
  useEffect(() => primary.current?.focus(), []);
  const names = namesWords(team.map((b) => b.name));
  const go = async () => {
    if (busy) return;
    setBusy(true);
    setErr(null);
    const e = await onAdd();
    // On success the dialog closes; on a refusal its line stays here, with no toast.
    if (e) {
      setErr(e);
      setBusy(false);
    }
  };
  const cancel = (
    <button key="cancel" type="button" onClick={onCancel} disabled={busy} className={`kw-btn-ghost ${focusRing}`} data-map-add-cancel>
      Not now
    </button>
  );
  const confirm = (
    <button key="confirm" ref={primary} type="button" onClick={() => void go()} disabled={busy} aria-busy={busy} className={`kw-btn-primary ${focusRing}`} data-map-add-confirm>
      <Plus size={14} aria-hidden="true" />
      {busy ? 'Adding…' : 'Add to this project'}
    </button>
  );
  return (
    <Dialog role="dialog" labelledBy="kw-dm-add-title" describedBy="kw-dm-add-lead" phone={phone} onClose={onCancel} busy={busy} data="map-add">
      <div className="kw-dm-add" data-map-add-dialog={link.id}>
        {phone && <div className="kw-dm-grab" aria-hidden="true" />}
        <h2 id="kw-dm-add-title">
          Add {link.name} to <span className="whitespace-nowrap">{project}?</span>
        </h2>
        <p id="kw-dm-add-lead" className="kw-dm-add-lead" data-map-add-lead>
          Bots on Claude Code and Codex will be able to <b>read</b> <span className="kw-dm-add-path">{link.path ?? link.name}</span>, in the same turns as{' '}
          <span className="whitespace-nowrap">{project}</span>.
        </p>
        {team.length > 0 && (
          <div className="kw-dm-add-team" data-map-add-team>
            <span className="kw-dm-avs" aria-hidden="true">
              {team.slice(0, 4).map((b) => (
                <ModernAvatar key={b.id} name={b.name} role={b.role ?? undefined} kwantId={b.id} size={22} modelBadge={false} />
              ))}
            </span>
            <span>
              On the {project} team: <b>{names}</b>
            </span>
          </div>
        )}
        <h3 className="kw-dm-h4">Same rules as {project}</h3>
        <ul className="kw-dm-add-rules" data-map-add-rules>
          <li>
            <Check size={14} className="kw-dm-ok" aria-hidden="true" />
            They read and search its files
          </li>
          <li>
            <Check size={14} className="kw-dm-ok" aria-hidden="true" />
            They change files only in {project}’s own folder
          </li>
          <li>
            <Info size={14} className="text-sky-300" aria-hidden="true" />
            Changing files in {link.name} comes in a later version
          </li>
        </ul>
        {err && (
          <p role="alert" className="kw-dm-add-err" data-map-add-error>
            <CircleAlert size={14} aria-hidden="true" />
            <span>{err}</span>
          </p>
        )}
        <p className="kw-dm-add-fine">Remove it any time from the map. Removing never deletes the folder.</p>
        <div className={phone ? 'mt-5 flex flex-col gap-2 [&>button]:min-h-[46px] [&>button]:w-full [&>button]:justify-center' : 'mt-5 flex justify-end gap-2'}>
          {/* Phone: the primary on top, full width (Mira's 06-add-local-390); desktop: Not now, then the primary. DOM order = visual order. */}
          {phone ? [confirm, cancel] : [cancel, confirm]}
        </div>
      </div>
    </Dialog>
  );
};

/** A linked folder's head (design §7): name, path, Linked, Remove; or the amber Folder missing card. Desktop places it
 *  over its region; phone puts it at the top of the stacked region. */
const LinkedHead: React.FC<{ folder: MapFolder; empty: boolean; link?: LinkUi; phone: boolean; style?: React.CSSProperties }> = ({ folder: f, empty, link, phone, style }) => {
  const remove = link && (
    <button
      type="button"
      onClick={() => link.onRemove(f)}
      disabled={link.busy === f.id}
      aria-label={`Remove ${f.name} from this project`}
      className={`kw-btn-ghost shrink-0 ${phone ? 'min-h-[44px]' : 'h-8'} ${focusRing}`}
      data-map-linked-remove={f.id}
    >
      <Unlink size={14} aria-hidden="true" />
      {link.busy === f.id ? 'Removing…' : 'Remove'}
    </button>
  );
  if (!f.exists)
    return (
      <div className="kw-dm-lk" data-missing="" style={style} role="group" aria-label={`${f.name}: folder missing`} data-map-linked={f.id}>
        <div className="kw-dm-lk-row">
          <Link2 size={14} aria-hidden="true" />
          <b>{f.name}</b>
          <span className="flex-1" />
          <span className="kw-dm-missing" data-map-missing-chip>
            Folder missing
          </span>
        </div>
        <p data-map-missing-why>{f.missing_why ?? `Linked from ${f.path ?? f.name}, which isn’t there any more.`}</p>
        {remove && <div className="kw-dm-lk-act">{remove}</div>}
      </div>
    );
  return (
    <div className="kw-dm-lk" style={style} role="group" aria-label={`${f.name}: a linked folder${f.path ? `, ${f.path}` : ''}`} data-map-linked={f.id}>
      <div className="kw-dm-lk-row">
        <Link2 size={14} aria-hidden="true" />
        <b>{f.name}</b>
        {f.path && <span className="kw-dm-lk-path">{f.path}</span>}
        <span className="kw-dm-linked">Linked</span>
        <span className="flex-1" />
        {remove}
      </div>
      {empty && <p data-map-linked-empty>{notDrawnLine(f.name)}</p>}
      {empty && link && (
        <div className="kw-dm-lk-act">
          <button type="button" onClick={link.onDraw} disabled={link.drawing} aria-busy={link.drawing} className={`kw-btn-ghost ${phone ? 'min-h-[44px]' : 'h-8'} ${focusRing}`} data-map-linked-draw={f.id}>
            <RefreshCw size={14} aria-hidden="true" />
            {link.drawing ? 'Drawing…' : 'Redraw the map'}
          </button>
        </div>
      )}
    </div>
  );
};

const EmptyState: React.FC<{ title: string; data: string; text: React.ReactNode; children?: React.ReactNode }> = ({ title, data, text, children }) => {
  return (
    <div className="kw-dm-card kw-dm-state" data-map-empty={data}>
      {STAR && <SpaceGlyph rows={STAR.rows} px={40} colour="var(--kw-info)" />}
      <h3>{title}</h3>
      <p>{text}</p>
      {children}
    </div>
  );
};

const DrawingState: React.FC<{ name: string; map: ProjectMap | null; bots: MapBot[] }> = ({ name, map, bots }) => {
  const bot = botFor(drawingBotId(map), bots);
  return (
    <div className="kw-dm-card kw-dm-state" role="status" data-map-drawing>
      {bot ? (
        <ModernAvatar name={bot.name} role={bot.role ?? undefined} kwantId={bot.id ?? undefined} size={64} mood="working" modelBadge={false} />
      ) : (
        STAR && <SpaceGlyph rows={STAR.rows} px={40} colour="var(--kw-info)" />
      )}
      <h3 className="flex items-center gap-2">
        <RefreshCw size={14} className="text-sky-300 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        {bot ? `${bot.name} is drawing the map of ${name}` : `A bot is drawing the map of ${name}`}
      </h3>
      <p>{bot ? bot.name : 'The bot'} reads folders, manifests and the README. Nothing is run.</p>
      <ul className="kw-dm-steps" aria-label="What it reads">
        <li>
          <Circle size={8} aria-hidden="true" />
          Folders and entry points
        </li>
        <li>
          <Circle size={8} aria-hidden="true" />
          Manifests such as Cargo.toml, package.json and docker-compose.yml
        </li>
        <li>
          <Circle size={8} aria-hidden="true" />
          Who calls whom
        </li>
      </ul>
    </div>
  );
};

// ---------------------------------------------------------------------------
// The map

type Sel = { kind: 'part'; id: string } | { kind: 'reg'; i: number } | { kind: 'link'; id: string } | null;

interface Shown {
  live: boolean;
  bots: boolean;
  deps: boolean;
}

const MapView: React.FC<{ map: ProjectMap; bots: MapBot[]; phone: boolean; now?: number; onOpenWorktrees?: () => void; link?: LinkUi }> = ({ map, bots, phone, now, onOpenWorktrees, link }) => {
  const [shown, setShown] = useState<Shown>({ live: true, bots: true, deps: true });
  const [sel, setSel] = useState<Sel>(null);
  const opener = useRef<HTMLElement | null>(null);
  const partIds = useMemo(() => new Set(map.parts.map((p) => p.id)), [map]);
  // A redraw may drop the selected part.
  useEffect(() => {
    if (sel?.kind === 'part' && !partIds.has(sel.id)) setSel(null);
  }, [sel, partIds]);
  const workOf = useCallback(
    (id: string) => (shown.bots ? map.work.filter((w) => w.part_id === id).map((w) => ({ ...w, bot: botFor(w.bot_id, bots)! })) : []),
    [map, bots, shown.bots],
  );
  const select = (next: Sel, from?: HTMLElement | null) => {
    if (from) opener.current = from;
    setSel(next);
  };
  const close = useCallback(() => {
    setSel(null);
    const el = opener.current;
    if (el && el.isConnected) el.focus();
  }, []);
  useEffect(() => {
    if (!sel) return undefined;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        close();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [sel, close]);

  const drawnBy = botFor(map.drawn?.by_bot_id ?? null, bots);
  const ago = now !== undefined ? agoText(map.drawn?.at ?? null, now) : agoText(map.drawn?.at ?? null, Date.now());
  const sha = shortSha(map.drawn?.sha ?? null);
  const toggles: Array<{ key: keyof Shown; label: string }> = [
    { key: 'live', label: 'Live wires' },
    { key: 'bots', label: 'Bots working' },
    { key: 'deps', label: 'Dependencies' },
  ];

  const detail = sel ? <Detail map={map} sel={sel} workOf={workOf} live={shown.live} onClose={close} onPick={(id, el) => select({ kind: 'part', id }, el)} /> : null;
  const summary = <Summary map={map} bots={bots} shown={shown} phone={phone} onOpenWorktrees={onOpenWorktrees} onPick={(id, el) => select({ kind: 'part', id }, el)} />;

  return (
    <div className={phone ? 'kw-dm-phone space-y-3' : 'space-y-3'} data-map-view>
      <div className="kw-dm-bar">
        <span className="kw-dm-drawn" data-map-drawn>
          {drawnBy && <ModernAvatar name={drawnBy.name} role={drawnBy.role ?? undefined} kwantId={drawnBy.id ?? undefined} size={22} modelBadge={false} />}
          <span className="min-w-0">
            {drawnBy ? (
              <>
                Drawn by <b>{drawnBy.name}</b>
              </>
            ) : (
              'Drawn'
            )}
            {map.project.branch ? ` from ${map.project.branch}` : ''}
            {sha && (
              <>
                {' '}
                at <span className="font-mono">{sha}</span>
              </>
            )}
            {ago ? ` · ${ago}` : ''}
          </span>
        </span>
        <span className="flex-1" />
        <div role="group" aria-label="Show on the map" className="flex flex-wrap gap-2">
          {toggles.map((t) => (
            <button
              key={t.key}
              type="button"
              role="switch"
              aria-checked={shown[t.key]}
              onClick={() => setShown((s) => ({ ...s, [t.key]: !s[t.key] }))}
              className={`kw-dm-toggle ${focusRing}`}
              data-map-toggle={t.key}
            >
              <span className="kw-dm-box" aria-hidden="true">
                {shown[t.key] && <Check size={9} strokeWidth={3.5} />}
              </span>
              {t.label}
            </button>
          ))}
        </div>
      </div>
      {phone ? (
        <>
          <PhoneCanvas map={map} shown={shown} sel={sel} workOf={workOf} onPick={select} link={link} />
          <div className="kw-dm-card">{summary}</div>
          {detail && (
            <>
              <div className="kw-dm-scrim" onClick={close} aria-hidden="true" data-map-scrim />
              <Sheet onClose={close}>{detail}</Sheet>
            </>
          )}
        </>
      ) : (
        <div className="kw-dm-row">
          <DesktopCanvas map={map} shown={shown} sel={sel} workOf={workOf} onPick={select} link={link} />
          <aside className="kw-dm-card" aria-label={detail ? 'Part detail' : 'About this map'} data-map-side>
            {detail ?? summary}
          </aside>
        </div>
      )}
    </div>
  );
};

type WorkOf = (id: string) => Array<{ part_id: string; bot_id: string; what: string; ticket: string | null; worktree: string | null; bot: { id: string | null; name: string; role?: string | null } }>;

const Sheet: React.FC<{ onClose: () => void; children: React.ReactNode }> = ({ onClose, children }) => {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  return (
    <div ref={ref} role="dialog" aria-modal="true" aria-label="Part detail" tabIndex={-1} className="kw-dm-sheet outline-none" data-map-sheet>
      <div className="kw-dm-grab" aria-hidden="true" />
      {children}
      <button type="button" onClick={onClose} className={`kw-btn-ghost w-full mt-4 min-h-[44px] ${focusRing}`}>
        Close
      </button>
    </div>
  );
};

/** One part, desktop or phone. */
const PartButton: React.FC<{
  part: MapPart;
  map: ProjectMap;
  shown: Shown;
  work: ReturnType<WorkOf>;
  selected: boolean;
  dim: boolean;
  line: string | null;
  style?: React.CSSProperties;
  odd?: boolean;
  phone?: boolean;
  onClick: (el: HTMLElement) => void;
  onKeyDown?: (e: React.KeyboardEvent<HTMLButtonElement>) => void;
  btnRef?: (el: HTMLButtonElement | null) => void;
}> = ({ part, map, shown, work, selected, dim, line, style, odd, phone, onClick, onKeyDown, btnRef }) => {
  const hatch = shown.live ? hatchOf(part) : null;
  const out = part.where === 'outside';
  const folder = folderOf(map, part);
  const inLinked = folder !== MAIN_FOLDER ? map.project.folders.find((f) => f.id === folder)?.name ?? folder : null;
  const label =
    partLabel(
      part,
      work.map((w) => w.bot),
      { live: shown.live, bots: shown.bots, wire: line && (phone || out) ? line : null },
    ) + (inLinked ? `, in ${inLinked}` : '');
  return (
    <button
      ref={btnRef}
      type="button"
      className={`kw-dm-part ${focusRing}`}
      style={style}
      aria-label={label}
      aria-pressed={selected}
      data-map-part={part.id}
      data-live={hatch ?? undefined}
      data-work={work.length ? '' : undefined}
      data-sel={selected ? '' : undefined}
      data-dim={dim ? '' : undefined}
      data-out={out ? '' : undefined}
      data-odd={odd ? '' : undefined}
      data-linked={inLinked ? '' : undefined}
      onClick={(e) => onClick(e.currentTarget)}
      onKeyDown={onKeyDown}
    >
      <span className="kw-dm-pt">
        <PartIcon name={part.icon} />
        <b>{part.name}</b>
        {hatch && (
          <span className="kw-dm-zap" data-map-zap title={`Live wire: ${flagWords(part.flags)}`}>
            <Zap size={13} aria-hidden="true" />
          </span>
        )}
      </span>
      {out && line && !phone ? <small>{line}</small> : <small>{part.does}</small>}
      {phone && line && (
        <small className="kw-dm-to" data-map-wireline>
          {line}
        </small>
      )}
      {work.length > 0 && (
        <span className="kw-dm-who" title={`${work.map((w) => w.bot.name).join(', ')} working here`} aria-hidden="true">
          <ModernAvatar name={work[0].bot.name} role={work[0].bot.role ?? undefined} kwantId={work[0].bot.id ?? undefined} size={24} modelBadge={false} />
        </span>
      )}
    </button>
  );
};

const DesktopCanvas: React.FC<{ map: ProjectMap; shown: Shown; sel: Sel; workOf: WorkOf; onPick: (s: Sel, el?: HTMLElement | null) => void; link?: LinkUi }> = ({ map, shown, sel, workOf, onPick, link }) => {
  const lay = useMemo(() => layoutMap(map), [map]);
  const refs = useRef(new Map<string, HTMLButtonElement>());
  const selId = sel?.kind === 'part' ? sel.id : null;
  const near = useMemo(() => (selId ? neighbours(map, selId) : null), [map, selId]);
  const deps = shown.deps ? depBoxes(map) : [];
  const depTop = Math.max(lay.region.h, lay.height) + 44;
  const height = deps.length ? depTop + depRowH(map) : lay.height;
  const width = Math.max(lay.width, deps.length ? deps[deps.length - 1].x + deps[deps.length - 1].w : 0);
  const onKey = (id: string) => (e: React.KeyboardEvent<HTMLButtonElement>) => {
    const keys: MoveKey[] = ['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp', 'Home', 'End'];
    if (!keys.includes(e.key as MoveKey)) return;
    const to = nextPart(map, lay, id, e.key as MoveKey);
    e.preventDefault();
    if (to) refs.current.get(to)?.focus();
  };
  const hasOutside = outsideParts(map).length > 0;
  // A wire between the repo and a linked folder shows only while one of its ends is selected (design §7).
  const wires = lay.wires.filter((w) => !w.cross || (!!selId && (w.from === selId || w.to === selId)));
  const main = map.project.folders.find((f) => f.kind === 'main') ?? map.project.folders[0];
  return (
    <div className="kw-dm-card kw-dm-canvas-card" data-map-canvas-card>
      <div role="group" aria-label={`Map of ${map.project.name}`} className="kw-dm-canvas" style={{ width, height }} data-map-canvas>
        <div className="kw-dm-region" style={{ left: lay.region.x, top: lay.region.y, width: lay.region.w, height: lay.region.h }} aria-hidden="true">
          <div className="kw-dm-region-lbl">
            <b>{map.project.name}</b>
            {main?.path && <span className="font-mono text-[11px] truncate">{main.path}</span>}
            <span className="flex-1" />
            <span>This repo</span>
          </div>
        </div>
        {lay.linked.map((r) => (
          <div
            key={`bg:${r.folder.id}`}
            className="kw-dm-region"
            data-linked=""
            data-missing={r.folder.exists ? undefined : ''}
            style={{ left: r.x, top: r.y, width: r.w, height: r.h }}
            aria-hidden="true"
          />
        ))}
        <svg className="kw-dm-wires" width={width} height={height} aria-hidden="true" data-map-wires>
          <defs>
            <marker id="kw-dm-ah" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">
              <path d="M0 1 L9 5 L0 9 z" className="kw-dm-head" />
            </marker>
            <marker id="kw-dm-ahh" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">
              <path d="M0 1 L9 5 L0 9 z" className="kw-dm-head-hot" />
            </marker>
          </defs>
          {wires.map((w) => {
            const hot = !!selId && (w.from === selId || w.to === selId);
            return (
              <path
                key={`${w.from}>${w.to}`}
                d={w.d}
                className="kw-dm-wire"
                data-wire={`${w.from}>${w.to}`}
                data-hot={hot ? '' : undefined}
                data-dim={selId && !hot ? '' : undefined}
                markerEnd={hot ? 'url(#kw-dm-ahh)' : 'url(#kw-dm-ah)'}
              />
            );
          })}
        </svg>
        {wires.map((w) => {
          if (!w.labelAt || !w.label) return null;
          const hot = !!selId && (w.from === selId || w.to === selId);
          return (
            <span key={`l:${w.from}>${w.to}`} className="kw-dm-wire-lbl" style={{ left: w.labelAt.x, top: w.labelAt.y }} data-hot={hot ? '' : undefined} data-dim={selId && !hot ? '' : undefined} aria-hidden="true">
              {w.label}
            </span>
          );
        })}
        {hasOutside && (
          <span className="kw-dm-zone" style={{ left: lay.outsideX, top: -2 }} aria-hidden="true">
            Outside services
          </span>
        )}
        {deps.length > 0 && (
          <span className="kw-dm-zone" style={{ left: 0, top: depTop - 22 }} aria-hidden="true">
            Dependencies · read from the manifests
          </span>
        )}
        {partOrder(map).map((p) => {
          const b = lay.boxes.get(p.id)!;
          return (
            <PartButton
              key={p.id}
              part={p}
              map={map}
              shown={shown}
              work={workOf(p.id)}
              selected={selId === p.id}
              dim={!!selId && selId !== p.id && !near?.has(p.id)}
              line={p.where === 'outside' ? lay.outsideLines.get(p.id) ?? null : null}
              style={{ left: b.x, top: b.y, width: b.w, height: b.h }}
              onClick={(el) => onPick(selId === p.id ? null : { kind: 'part', id: p.id }, el)}
              onKeyDown={onKey(p.id)}
              btnRef={(el) => {
                if (el) refs.current.set(p.id, el);
                else refs.current.delete(p.id);
              }}
            />
          );
        })}
        {lay.linked.map((r) => (
          <LinkedHead key={`hd:${r.folder.id}`} folder={r.folder} empty={r.empty} link={link} phone={false} style={{ left: r.x, top: r.y, width: r.w }} />
        ))}
        {deps.map((d) => (
          <DepButton key={d.key} map={map} dep={d} style={{ left: d.x, top: depTop, width: d.w, height: d.link ? depRowH(map) : 56 }} sel={sel} onPick={onPick} link={link} />
        ))}
      </div>
    </div>
  );
};

interface DepBox {
  key: string;
  x: number;
  w: number;
  reg?: { r: MapRegistry; i: number };
  link?: MapLink;
  none?: boolean;
}

/** The dependency strip: one box per registry, one per linked folder or repo, or "No other folders or repos". */
function depBoxes(map: ProjectMap): DepBox[] {
  const out: DepBox[] = [];
  let x = 0;
  map.deps.registries.forEach((r, i) => {
    out.push({ key: `reg:${i}`, x, w: 178, reg: { r, i } });
    x += 178 + 16;
  });
  for (const l of map.deps.links) {
    out.push({ key: `link:${l.id}`, x, w: 292, link: l });
    x += 292 + 16;
  }
  if (!map.deps.links.length) out.push({ key: 'none', x, w: 260, none: true });
  return out;
}
/** A row of link boxes; 136 px when one has an Add button, a Linked chip or a why_not line that may wrap (B2a). */
const depRowH = (map: ProjectMap) => (!map.deps.links.length ? 56 : map.deps.links.some((l) => ['add', 'linked', 'cant'].includes(linkOffer(l).kind)) ? 136 : 104);

const linkWhere = (l: MapLink) => (l.kind === 'git_repo' ? [l.url, l.ref].filter(Boolean).join(' @ ') : l.path) ?? '';
const declaredAt = (l: MapLink) => (l.declared_in[0] ? `${l.declared_in[0].file}${l.declared_in[0].line !== null ? `:${l.declared_in[0].line}` : ''}` : null);
const usedBy = (map: ProjectMap, l: MapLink) => l.used_by.flatMap((id) => map.parts.filter((p) => p.id === id).map((p) => p.name));

const DepButton: React.FC<{ map: ProjectMap; dep: DepBox; style?: React.CSSProperties; sel: Sel; onPick: (s: Sel, el?: HTMLElement | null) => void; wide?: boolean; link?: LinkUi; phone?: boolean }> = ({
  map,
  dep,
  style,
  sel,
  onPick,
  wide,
  link,
  phone,
}) => {
  if (dep.none)
    return (
      <div className="kw-dm-dep" data-none="" data-wide={wide ? '' : undefined} style={style} data-map-dep="none">
        <span className="kw-dm-pt">
          <Folder size={14} aria-hidden="true" />
          <b>No other folders or repos</b>
        </span>
        <small>Only registry packages. Nothing to add.</small>
      </div>
    );
  const l = dep.link;
  const on = dep.reg ? sel?.kind === 'reg' && sel.i === dep.reg.i : sel?.kind === 'link' && sel.id === l!.id;
  const next: Sel = dep.reg ? { kind: 'reg', i: dep.reg.i } : { kind: 'link', id: l!.id };
  const pick = (e: React.MouseEvent<HTMLButtonElement>) => onPick(on ? null : next, e.currentTarget);
  if (dep.reg) {
    const title = registryTitle(dep.reg.r);
    return (
      <button type="button" className={`kw-dm-dep ${focusRing}`} data-wide={wide ? '' : undefined} style={style} aria-pressed={on} aria-label={`${title}, from ${registrySub(dep.reg.r) || 'the package registry'}`} onClick={pick} data-map-dep={dep.key}>
        <span className="kw-dm-pt">
          <Package size={14} aria-hidden="true" />
          <b>{title}</b>
        </span>
        <small>{registrySub(dep.reg.r)}</small>
      </button>
    );
  }
  const at = declaredAt(l!);
  const users = usedBy(map, l!);
  const where = linkWhere(l!);
  const whereLine = l!.kind === 'git_repo' ? `${l!.url ?? ''}${l!.copy_here === false ? ' · no copy here' : ''}` : `On this computer · ${where}`;
  const offer = linkOffer(l!);
  const note = offer.kind === 'cant' || offer.kind === 'later' ? offer.why : null;
  const state = offer.kind === 'linked' ? 'linked to this project' : offer.kind === 'add' ? 'can be added to this project' : note;
  return (
    <div className="kw-dm-dep" data-link="" data-wide={wide ? '' : undefined} data-offer={offer.kind} style={style} data-map-dep={dep.key}>
    <button
      type="button"
      className={`kw-dm-dep-main ${focusRing}`}
      aria-pressed={on}
      aria-label={[l!.name, l!.kind === 'git_repo' ? 'a git repo' : 'a folder', whereLine, at && `declared in ${at}`, users.length && `used by ${users.join(', ')}`, state].filter(Boolean).join(', ')}
      onClick={pick}
      data-map-dep-main
    >
      <span className="kw-dm-pt">
        {l!.kind === 'git_repo' ? <GitBranch size={14} aria-hidden="true" /> : <Folder size={14} aria-hidden="true" />}
        <b>{l!.name}</b>
        {at && (
          <span className="kw-dm-tag ml-auto shrink-0" data-map-declared>
            {at}
          </span>
        )}
      </span>
      <small className="kw-dm-where">{whereLine}</small>
      {users.length > 0 && <small>Used by {users.join(', ')}</small>}
      {note && (
        <small className="mt-1.5" data-map-later={offer.kind === 'later' ? '' : undefined} data-map-cant={offer.kind === 'cant' ? '' : undefined}>
          {note}
        </small>
      )}
    </button>
    {offer.kind === 'add' && link && (
      <div className="kw-dm-act">
        <button type="button" onClick={(e) => link.onAdd(l!, e.currentTarget)} aria-label={`Add ${l!.name} to this project`} className={`kw-btn-ghost ${phone ? 'min-h-[44px]' : 'h-8'} ${focusRing}`} data-map-add={l!.id}>
          <Plus size={14} aria-hidden="true" />
          Add to this project
        </button>
      </div>
    )}
    {offer.kind === 'linked' && (
      <div className="kw-dm-act">
        <span className="kw-dm-linked" data-map-linked-chip>
          Linked
        </span>
      </div>
    )}
    </div>
  );
};

const PhoneCanvas: React.FC<{ map: ProjectMap; shown: Shown; sel: Sel; workOf: WorkOf; onPick: (s: Sel, el?: HTMLElement | null) => void; link?: LinkUi }> = ({ map, shown, sel, workOf, onPick, link }) => {
  const selId = sel?.kind === 'part' ? sel.id : null;
  const rows = phoneRows(map);
  const outs = outsideParts(map).sort((a, b) => a.order - b.order);
  const deps = shown.deps ? depBoxes(map) : [];
  const part = (p: MapPart, odd: boolean) => (
    <PartButton
      key={p.id}
      part={p}
      map={map}
      shown={shown}
      work={workOf(p.id)}
      selected={selId === p.id}
      dim={false}
      line={p.where === 'outside' ? outsideLine(map, p.id) : phoneWireLine(map, p.id)}
      odd={odd}
      phone
      onClick={(el) => onPick({ kind: 'part', id: p.id }, el)}
    />
  );
  return (
    <div className="kw-dm-card kw-dm-canvas-card" data-map-canvas-card>
      <div role="group" aria-label={`Map of ${map.project.name}`} data-map-canvas>
        <div className="kw-dm-ph-region">
          <div className="kw-dm-region-lbl" aria-hidden="true">
            <b>{map.project.name}</b>
            <span className="flex-1" />
            <span>This repo</span>
          </div>
          <div className="space-y-3">
            {rows.map((r, i) => (
              <div key={i} className="kw-dm-grid">
                {r.map((p, j) => part(p, r.length % 2 === 1 && j === r.length - 1))}
              </div>
            ))}
          </div>
        </div>
        {linkedFolders(map).map((f) => {
          const fr = f.exists ? phoneRows(map, f.id) : [];
          return (
            <div key={f.id} className="kw-dm-ph-region mt-3" data-linked="" data-missing={f.exists ? undefined : ''}>
              <LinkedHead folder={f} empty={f.exists && !fr.length} link={link} phone />
              {fr.length > 0 && (
                <div className="space-y-3 mt-3">
                  {fr.map((r, i) => (
                    <div key={i} className="kw-dm-grid">
                      {r.map((p, j) => part(p, r.length % 2 === 1 && j === r.length - 1))}
                    </div>
                  ))}
                </div>
              )}
            </div>
          );
        })}
        {outs.length > 0 && (
          <>
            <p className="kw-dm-ph-zone" aria-hidden="true">
              Outside services
            </p>
            <div className="kw-dm-grid">{outs.map((p, j) => part(p, outs.length % 2 === 1 && j === outs.length - 1))}</div>
          </>
        )}
        {deps.length > 0 && (
          <>
            <p className="kw-dm-ph-zone" aria-hidden="true">
              Dependencies
            </p>
            <div className="kw-dm-grid">
              {deps.map((d, j) => (
                <DepButton key={d.key} map={map} dep={d} sel={sel} onPick={onPick} link={link} phone wide={!!d.none || !!d.link || (deps.length % 2 === 1 && j === deps.length - 1)} />
              ))}
            </div>
          </>
        )}
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------
// Side panel: the summary, or the selected part

const Summary: React.FC<{ map: ProjectMap; bots: MapBot[]; shown: Shown; phone: boolean; onOpenWorktrees?: () => void; onPick: (id: string, el: HTMLElement) => void }> = ({
  map,
  bots,
  shown,
  phone,
  onOpenWorktrees,
  onPick,
}) => {
  const live = liveParts(map);
  const work = map.work.map((w) => ({ ...w, bot: botFor(w.bot_id, bots)!, part: map.parts.find((p) => p.id === w.part_id)! }));
  return (
    <div className="kw-dm-panel" data-map-summary>
      {map.summary && (
        <section>
          <h4 className="kw-dm-h4">What {map.project.name} is</h4>
          <p>{map.summary}</p>
        </section>
      )}
      {shown.live && live.length > 0 && (
        <section data-map-live-list>
          <h4 className="kw-dm-h4">Live wires · {live.length}</h4>
          {phone ? (
            <div className="kw-dm-chips">
              {live.map((p) => (
                <button key={p.id} type="button" className={`kw-dm-live min-h-[44px] ${focusRing}`} onClick={(e) => onPick(p.id, e.currentTarget)} aria-label={`${p.name}: ${flagWords(p.flags)}`}>
                  <Zap size={12} aria-hidden="true" />
                  {p.name}
                </button>
              ))}
            </div>
          ) : (
            <ul className="kw-dm-rows">
              {live.map((p) => (
                <li key={p.id}>
                  <button type="button" className={`kw-dm-rowbtn ${focusRing}`} onClick={(e) => onPick(p.id, e.currentTarget)}>
                    <span className="kw-dm-zp">
                      <Zap size={13} aria-hidden="true" />
                    </span>
                    <span className="kw-dm-t">
                      {p.name}
                      <small>{flagWords(p.flags)}</small>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
      {shown.bots && work.length > 0 && (
        <section data-map-work-list>
          <h4 className="kw-dm-h4">Bots working now · {work.length}</h4>
          <ul className="kw-dm-rows">
            {work.map((w, i) => (
              <li key={`${w.bot_id}:${w.part_id}:${i}`}>
                <button type="button" className={`kw-dm-rowbtn ${focusRing}`} onClick={() => onOpenWorktrees?.()} disabled={!onOpenWorktrees} data-map-work-row>
                  <ModernAvatar name={w.bot.name} role={w.bot.role ?? undefined} kwantId={w.bot.id ?? undefined} size={22} modelBadge={false} />
                  <span className="kw-dm-t">
                    {w.bot.name} · <b className="font-medium text-zinc-50">{w.part.name}</b>
                    <small>
                      {w.what}
                      {w.worktree && (
                        <>
                          {w.what ? ' · ' : ''}
                          <span className="kw-dm-mono">{w.worktree}</span>
                        </>
                      )}
                    </small>
                  </span>
                  {onOpenWorktrees && <ArrowRight size={14} className="mt-0.5 text-zinc-400 shrink-0" aria-hidden="true" />}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {shown.deps && (
        <section>
          <h4 className="kw-dm-h4">Dependencies</h4>
          <p data-map-deps-line>{depsSentence(map)}</p>
        </section>
      )}
      <p className="kw-dm-hint">
        <Info size={14} className="text-sky-300 shrink-0" aria-hidden="true" />
        <span>{phone ? 'Tap' : 'Click'} a part to see its files and live wires.</span>
      </p>
    </div>
  );
};

/** The linked folder a part lives in (Rigel R16: its detail names it, so its paths don't read as the repo's). */
const linkedName = (m: ProjectMap, p: MapPart): string | null => {
  const id = folderOf(m, p);
  return id === MAIN_FOLDER ? null : linkedFolders(m).find((f) => f.id === id)?.name ?? null;
};

const linkDetailLine = (l: MapLink): string => {
  const o = linkOffer(l);
  if (o.kind === 'linked') return 'Linked to this project: bots read it in the same turns. Remove it from its region on the map.';
  if (o.kind === 'add') return 'Add it to this project from its box on the map, and bots can read it.';
  return o.why;
};

const Detail: React.FC<{ map: ProjectMap; sel: NonNullable<Sel>; workOf: WorkOf; live: boolean; onClose: () => void; onPick: (id: string, el: HTMLElement) => void }> = ({ map, sel, workOf, live, onClose, onPick }) => {
  const head = (icon: React.ReactNode, title: string, sub: string | null) => (
    <div className="kw-dm-ph-head">
      <span className="kw-dm-ico">{icon}</span>
      <div className="min-w-0">
        <h3>{title}</h3>
        {sub && <p>{sub}</p>}
      </div>
      <button type="button" className="kw-dm-x" onClick={onClose} aria-label="Close" data-map-close>
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  );
  if (sel.kind === 'reg') {
    const r = map.deps.registries[sel.i];
    if (!r) return null;
    return (
      <div className="kw-dm-panel" data-map-detail={`reg:${sel.i}`}>
        {head(<Package size={18} aria-hidden="true" />, registryTitle(r), r.registry ? `From ${r.registry}` : null)}
        {r.manifests.length > 0 && (
          <section>
            <h4 className="kw-dm-h4">Declared in</h4>
            <div className="kw-dm-chips">
              {r.manifests.map((m) => (
                <span key={m} className="kw-dm-tag">
                  {m}
                </span>
              ))}
            </div>
          </section>
        )}
        <p>Registry packages are read from the manifests. Bots don’t change them from here.</p>
      </div>
    );
  }
  if (sel.kind === 'link') {
    const l = map.deps.links.find((x) => x.id === sel.id);
    if (!l) return null;
    const users = l.used_by.flatMap((id) => map.parts.filter((p) => p.id === id));
    return (
      <div className="kw-dm-panel" data-map-detail={`link:${l.id}`}>
        {head(l.kind === 'git_repo' ? <GitBranch size={18} aria-hidden="true" /> : <Folder size={18} aria-hidden="true" />, l.name, l.kind === 'git_repo' ? 'A git repo outside this one' : 'A folder outside this repo')}
        <section>
          <h4 className="kw-dm-h4">Where it is</h4>
          <span className="kw-dm-tag">{linkWhere(l)}</span>
          {l.exists === false && <p className="mt-1.5">It isn’t there any more.</p>}
          {l.kind === 'git_repo' && l.copy_here === false && <p className="mt-1.5">There’s no copy of it on this computer.</p>}
        </section>
        {l.declared_in.length > 0 && (
          <section>
            <h4 className="kw-dm-h4">Declared in</h4>
            <ul className="kw-dm-rows">
              {l.declared_in.map((d, i) => (
                <li key={i}>
                  <FileText size={14} aria-hidden="true" />
                  <span className="kw-dm-t">
                    <span className="kw-dm-mono">
                      {d.file}
                      {d.line !== null ? `:${d.line}` : ''}
                    </span>
                    {d.text && <small className="font-mono">{d.text}</small>}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        )}
        {users.length > 0 && (
          <section>
            <h4 className="kw-dm-h4">Used by</h4>
            <ul className="kw-dm-rows">
              {users.map((p) => (
                <li key={p.id}>
                  <button type="button" className={`kw-dm-rowbtn ${focusRing}`} onClick={(e) => onPick(p.id, e.currentTarget)}>
                    <PartIcon name={p.icon} />
                    <span className="kw-dm-t">{p.name}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}
        <p className="kw-dm-hint" data-map-later>
          <Info size={14} className="text-sky-300 shrink-0" aria-hidden="true" />
          <span>{linkDetailLine(l)}</span>
        </p>
      </div>
    );
  }
  const p = map.parts.find((x) => x.id === sel.id);
  if (!p) return null;
  const work = workOf(p.id);
  const talks = talksTo(map, p.id);
  return (
    <div className="kw-dm-panel" data-map-detail={p.id}>
      {head(<PartIcon name={p.icon} size={18} />, p.name, p.does || null)}
      {live && p.flags.length > 0 && (
        <div className="kw-dm-chips">
          {[...new Set(p.flags.map((f) => f.kind))].map((k) => (
            <span key={k} className="kw-dm-live" data-map-flag-chip={k}>
              <Zap size={12} aria-hidden="true" />
              {FLAG_WORDS[k]}
            </span>
          ))}
        </div>
      )}
      {p.paths.length > 0 && (
        <section>
          <h4 className="kw-dm-h4">{linkedName(map, p) ? `Folders in ${linkedName(map, p)}` : 'Folders'}</h4>
          <div className="kw-dm-chips">
            {p.paths.map((x) => (
              <span key={x} className="kw-dm-tag">
                {x}
              </span>
            ))}
          </div>
        </section>
      )}
      {p.key_files.length > 0 && (
        <section>
          <h4 className="kw-dm-h4">Key files</h4>
          <ul className="kw-dm-rows">
            {p.key_files.map((k) => (
              <li key={k.path}>
                <FileText size={14} aria-hidden="true" />
                <span className="kw-dm-t">
                  <span className="kw-dm-mono">{k.path}</span>
                  {k.why && <small>{k.why}</small>}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {live && p.flags.length > 0 && (
        <section data-map-why-live>
          <h4 className="kw-dm-h4">Why it’s a live wire</h4>
          <ul className="kw-dm-rows">
            {p.flags.map((f, i) => (
              <li key={i} data-map-flag-source={f.source}>
                <span className="kw-dm-zp">
                  <Zap size={13} aria-hidden="true" />
                </span>
                <span className="kw-dm-t">
                  {f.why || FLAG_WORDS[f.kind]}
                  <small>{SOURCE_WORDS[f.source]}</small>
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {talks.length > 0 && (
        <section>
          <h4 className="kw-dm-h4">Talks to</h4>
          <ul className="kw-dm-rows">
            {talks.map((t, i) => (
              <li key={i}>
                <button type="button" className={`kw-dm-rowbtn ${focusRing}`} onClick={(e) => onPick(t.part.id, e.currentTarget)}>
                  {t.dir === 'out' ? <ArrowRight size={14} className="mt-0.5 text-zinc-400 shrink-0" aria-hidden="true" /> : <ArrowLeft size={14} className="mt-0.5 text-zinc-400 shrink-0" aria-hidden="true" />}
                  <span className="kw-dm-t">
                    {t.dir === 'in' ? `from ${t.part.name}` : t.part.name}
                    {t.label && <small>{t.label}</small>}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {work.length > 0 && (
        <section>
          <h4 className="kw-dm-h4">Working here now</h4>
          <ul className="kw-dm-rows">
            {work.map((w, i) => (
              <li key={i}>
                <ModernAvatar name={w.bot.name} role={w.bot.role ?? undefined} kwantId={w.bot.id ?? undefined} size={22} modelBadge={false} />
                <span className="kw-dm-t">
                  {w.bot.name}
                  {w.what ? `: ${w.what}` : ''}
                  {w.worktree && <small className="font-mono">{w.worktree}</small>}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {p.where === 'outside' && !talks.length && <p>Outside this repo. Nothing on the map calls it yet.</p>}
    </div>
  );
};
