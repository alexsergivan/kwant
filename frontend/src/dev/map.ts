// 0.10.9 project-map-tab: the Dev desk's Map tab. Types and a tolerant parser for the map JSON (Mira's
// project-map/design.md "The map JSON shape"), the grid layout from design §1 (no graph library), keyboard
// moves along wires, the copy helpers the tab and the tests share, and one cache per space and repo.
// Routes (Lin, project-map-server): GET /api/spaces/:id/dev/map?repo= -> { map: <json> | null } and
// POST /api/spaces/:id/dev/map/draw?repo=. Until that lands the GET may 404: the tab then stays hidden.

import { personFetch } from '../auth';
import { dateText } from '../clock';

export type FlagKind = 'money' | 'production' | 'secrets' | 'customer_data' | 'live_system';
export type FlagSource = 'risk_rule' | 'prod_floor' | 'bot_read';

export interface MapFlag {
  kind: FlagKind;
  why: string;
  source: FlagSource;
}

export interface MapKeyFile {
  path: string;
  why: string | null;
}

export interface MapPart {
  id: string;
  name: string;
  does: string;
  icon: string;
  where: 'inside' | 'outside';
  folder_id: string | null;
  rank: number;
  order: number;
  paths: string[];
  key_files: MapKeyFile[];
  flags: MapFlag[];
  /** B2a: the part sits in a linked folder that isn't there any more. */
  folder_missing: boolean;
}

export interface MapEdge {
  from: string;
  to: string;
  label: string | null;
  kind: 'calls' | 'feeds' | 'deploys';
}

export interface MapRegistry {
  ecosystem: string;
  label: string;
  count: number | null;
  registry: string | null;
  manifests: string[];
}

export interface MapLink {
  id: string;
  name: string;
  kind: 'local_folder' | 'git_repo';
  /** Local folder: the path. Git repo: the url (and ref). */
  path: string | null;
  url: string | null;
  ref: string | null;
  exists: boolean | null;
  copy_here: boolean | null;
  declared_in: { file: string; line: number | null; text: string | null }[];
  used_by: string[];
  why_not: string | null;
  /** B2a (project-map-linked): a local folder already linked to this project. */
  linked: boolean;
  /** B2a: true when Add would pass the server's checks now (or it's linked); false with `why_not`; null on an older
   *  server, which shows the old "later version" line and no button. */
  can_add: boolean | null;
}

/** The repo's own folder is "main"; every other row is a folder the person linked (B2a). */
export const MAIN_FOLDER = 'main';

export interface MapFolder {
  id: string;
  name: string;
  path: string | null;
  kind: string;
  added_at: string | null;
  added_by: string | null;
  /** False when a linked folder is gone; then `missing_why` is the server's line. */
  exists: boolean;
  missing_why: string | null;
}

export interface MapWork {
  part_id: string;
  bot_id: string;
  what: string;
  ticket: string | null;
  worktree: string | null;
}

export type MapStale = { kind: 'drawing'; by_bot_id: string | null; since: string | null } | { kind: 'draw_failed'; why: string | null } | { kind: 'update_failed'; change_id: string | null; why: string | null };

export interface ProjectMap {
  project: { name: string; repo: string | null; branch: string | null; folders: MapFolder[] };
  drawn: { at: string | null; sha: string | null; by_bot_id: string | null } | null;
  stale: MapStale | null;
  summary: string | null;
  parts: MapPart[];
  edges: MapEdge[];
  deps: { registries: MapRegistry[]; links: MapLink[] };
  work: MapWork[];
  /** map-tab-says-read-partly: linked folders the drawing read only in part, folder id -> the server's limits
   *  ("time", "paths"; later "tree"). Empty on an older server that doesn't send `read_partly`. */
  read_partly: Record<string, string[]>;
}

// ---------------------------------------------------------------------------
// Parsing: anything optional may be missing; a part without an id or name is dropped, and so is an edge
// whose ends aren't both known parts (design "Notes for builders": edges only between known ids).

const rec = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const str = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v : null);
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const strs = (v: unknown): string[] => arr(v).flatMap((x) => (str(x) ? [x as string] : []));

export const FLAG_KINDS: readonly FlagKind[] = ['money', 'production', 'secrets', 'customer_data', 'live_system'];
const SOURCES: readonly FlagSource[] = ['risk_rule', 'prod_floor', 'bot_read'];

function parseFlag(v: unknown): MapFlag | null {
  const o = rec(v);
  const kind = FLAG_KINDS.find((k) => k === o?.kind);
  if (!o || !kind) return null;
  // A flag with no known source counts as the bot's read: only a rule may make the hatch solid.
  return { kind, why: str(o.why) ?? '', source: SOURCES.find((s) => s === o.source) ?? 'bot_read' };
}

function parsePart(v: unknown): MapPart | null {
  const o = rec(v);
  const id = str(o?.id);
  const name = str(o?.name);
  if (!o || !id || !name) return null;
  const rank = num(o.rank);
  const order = num(o.order);
  return {
    id,
    name,
    does: str(o.does) ?? '',
    icon: str(o.icon) ?? '',
    where: o.where === 'outside' ? 'outside' : 'inside',
    folder_id: str(o.folder_id),
    rank: rank !== null && rank >= 0 ? Math.floor(rank) : -1,
    order: order !== null && order >= 0 ? Math.floor(order) : -1,
    paths: strs(o.paths),
    key_files: arr(o.key_files).flatMap((k) => {
      const r = rec(k);
      const path = str(r?.path);
      return path ? [{ path, why: str(r?.why) }] : [];
    }),
    flags: arr(o.flags).flatMap((f) => {
      const p = parseFlag(f);
      return p ? [p] : [];
    }),
    folder_missing: o.folder_missing === true,
  };
}

/** Parts with no usable rank or order get the next free cell: rank 0 for a missing rank, the end of the column for a
 *  missing order or a cell already taken (the server checks (rank, order) is unique; this keeps a bad map drawable). */
function placeMissing(parts: MapPart[]): MapPart[] {
  const taken = new Map<string, Set<number>>();
  const cell = (p: MapPart) => (p.where === 'inside' ? `inside:${p.folder_id ?? MAIN_FOLDER}:${p.rank}` : 'outside:0');
  const out = parts.map((p) => ({ ...p, rank: p.where === 'outside' ? 0 : Math.max(0, p.rank) }));
  const fixed = out.filter((p) => p.order >= 0);
  for (const p of fixed) {
    const s = taken.get(cell(p)) ?? new Set<number>();
    if (s.has(p.order)) p.order = -1;
    else s.add(p.order);
    taken.set(cell(p), s);
  }
  for (const p of out) {
    if (p.order >= 0) continue;
    const s = taken.get(cell(p)) ?? new Set<number>();
    let n = 0;
    while (s.has(n)) n++;
    s.add(n);
    taken.set(cell(p), s);
    p.order = n;
  }
  return out;
}

function parseStale(v: unknown): MapStale | null {
  const o = rec(v);
  if (!o) return null;
  if (o.kind === 'drawing') return { kind: 'drawing', by_bot_id: str(o.by_bot_id), since: str(o.since) };
  if (o.kind === 'draw_failed') return { kind: 'draw_failed', why: str(o.why) };
  if (o.kind === 'update_failed') return { kind: 'update_failed', change_id: str(o.change_id), why: str(o.why) };
  return null;
}

function parseLink(v: unknown): MapLink | null {
  const o = rec(v);
  const id = str(o?.id);
  if (!o || !id) return null;
  const w = rec(o.where);
  return {
    id,
    name: str(o.name) ?? id,
    kind: o.kind === 'git_repo' ? 'git_repo' : 'local_folder',
    path: str(w?.path),
    url: str(w?.url),
    ref: str(w?.ref),
    exists: typeof w?.exists === 'boolean' ? w.exists : null,
    copy_here: typeof w?.copy_here === 'boolean' ? w.copy_here : null,
    declared_in: arr(o.declared_in).flatMap((d) => {
      const r = rec(d);
      const file = str(r?.file);
      return file ? [{ file, line: num(r?.line), text: str(r?.text) }] : [];
    }),
    used_by: strs(o.used_by),
    why_not: str(o.why_not),
    linked: o.linked === true,
    can_add: typeof o.can_add === 'boolean' ? o.can_add : null,
  };
}

/** The map, or null for no map (or a shape this app can't draw from). */
export function parseMap(v: unknown): ProjectMap | null {
  const o = rec(v);
  if (!o) return null;
  const p = rec(o.project);
  const parts = placeMissing(
    arr(o.parts)
      .flatMap((x) => {
        const q = parsePart(x);
        return q ? [q] : [];
      })
      .filter((q, i, all) => all.findIndex((r) => r.id === q.id) === i),
  );
  const ids = new Set(parts.map((q) => q.id));
  const edges: MapEdge[] = arr(o.edges).flatMap((e) => {
    const r = rec(e);
    const from = str(r?.from);
    const to = str(r?.to);
    if (!r || !from || !to || from === to || !ids.has(from) || !ids.has(to)) return [];
    const kind = r.kind === 'feeds' || r.kind === 'deploys' ? r.kind : 'calls';
    return [{ from, to, label: str(r.label), kind }];
  });
  const d = rec(o.deps);
  const drawn = rec(o.drawn);
  return {
    project: {
      name: str(p?.name) ?? 'this repo',
      repo: str(p?.repo),
      branch: str(p?.branch),
      folders: arr(p?.folders).flatMap((f) => {
        const r = rec(f);
        const id = str(r?.id);
        return id && r
          ? [
              {
                id,
                name: str(r.name) ?? id,
                path: str(r.path),
                kind: str(r.kind) ?? 'main',
                added_at: str(r.added_at),
                added_by: str(r.added_by),
                exists: r.exists !== false,
                missing_why: str(r.missing_why),
              },
            ]
          : [];
      }),
    },
    drawn: drawn ? { at: str(drawn.at), sha: str(drawn.sha), by_bot_id: str(drawn.by_bot_id) } : null,
    stale: parseStale(o.stale),
    summary: str(o.summary),
    parts,
    edges,
    deps: {
      registries: arr(d?.registries).flatMap((x) => {
        const r = rec(x);
        const label = str(r?.label) ?? str(r?.ecosystem);
        return r && label ? [{ ecosystem: str(r.ecosystem) ?? label, label, count: num(r.count), registry: str(r.registry), manifests: strs(r.manifests) }] : [];
      }),
      links: arr(d?.links).flatMap((x) => {
        const l = parseLink(x);
        return l ? [l] : [];
      }),
    },
    work: arr(o.work).flatMap((x) => {
      const r = rec(x);
      const part_id = str(r?.part_id);
      const bot_id = str(r?.bot_id);
      return r && part_id && bot_id && ids.has(part_id) ? [{ part_id, bot_id, what: str(r.what) ?? '', ticket: str(r.ticket), worktree: str(r.worktree) }] : [];
    }),
    read_partly: parseReadPartly(o.read_partly),
  };
}

/** `read_partly: [{folder_id, limits}]` (src/server/dev/map/draw.rs): anything not of that shape, or with no limit, is
 *  dropped; the first entry for a folder wins. */
function parseReadPartly(v: unknown): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const x of arr(v)) {
    const r = rec(x);
    const id = str(r?.folder_id);
    const limits = strs(r?.limits);
    if (id && limits.length && !Object.prototype.hasOwnProperty.call(out, id)) out[id] = limits;
  }
  return out;
}

/** Who is drawing: `stale.by_bot_id` while a drawing runs (contract decision, Dec 3), else the last drawing's bot. */
export function drawingBotId(m: ProjectMap | null): string | null {
  const s = m?.stale;
  return (s?.kind === 'drawing' ? s.by_bot_id : null) ?? m?.drawn?.by_bot_id ?? null;
}

/** The GET answer `{ map: <json> | null }`. */
export const parseMapAnswer = (v: unknown): ProjectMap | null => parseMap(rec(v)?.map);

// ---------------------------------------------------------------------------
// Words

export const FLAG_WORDS: Record<FlagKind, string> = {
  money: 'Money',
  production: 'Production',
  secrets: 'Secrets',
  customer_data: 'Customer data',
  live_system: 'Live system',
};

export const SOURCE_WORDS: Record<FlagSource, string> = {
  risk_rule: 'From the risk rules',
  prod_floor: 'From the production floor',
  bot_read: 'The bot’s read: not checked by a rule',
};

/** "Money, Secrets": each kind once, in the part's order. */
export const flagWords = (flags: MapFlag[]): string => [...new Set(flags.map((f) => FLAG_WORDS[f.kind]))].join(', ');

/** Only a rule makes the hatch solid; a part whose flags are all the bot's read gets it at 50 %. */
export const hatchOf = (part: MapPart): 'solid' | 'faint' | null =>
  !part.flags.length ? null : part.flags.some((f) => f.source !== 'bot_read') ? 'solid' : 'faint';

export const insideParts = (m: ProjectMap) => m.parts.filter((p) => p.where === 'inside');

// ---------------------------------------------------------------------------
// Linked folders (B2a, Lin's #1590): the person links a local folder; bots read it in the same turns. Its parts sit
// in a second region once a drawing has read it.

/** The project's linked folders, in the server's order. */
export const linkedFolders = (m: ProjectMap): MapFolder[] => m.project.folders.filter((f) => f.kind === 'linked');

/** The folder a part belongs to: a linked folder's id, else the repo's own folder. */
export function folderOf(m: ProjectMap, p: MapPart): string {
  if (p.where !== 'inside' || !p.folder_id || p.folder_id === MAIN_FOLDER) return MAIN_FOLDER;
  return linkedFolders(m).some((f) => f.id === p.folder_id) ? p.folder_id : MAIN_FOLDER;
}

/** Inside parts of one folder. */
export const folderParts = (m: ProjectMap, folder: string) => insideParts(m).filter((p) => folderOf(m, p) === folder);

/** The map as drawn: parts of a gone folder (and their wires) leave the canvas; their folder shows the missing card. */
export function drawnMap(m: ProjectMap): ProjectMap {
  const gone = new Set(linkedFolders(m).filter((f) => !f.exists).map((f) => f.id));
  const off = (p: MapPart) => p.folder_missing || (p.where === 'inside' && !!p.folder_id && gone.has(p.folder_id));
  if (!m.parts.some(off)) return m;
  const parts = m.parts.filter((p) => !off(p));
  const ids = new Set(parts.map((p) => p.id));
  return { ...m, parts, edges: m.edges.filter((e) => ids.has(e.from) && ids.has(e.to)), work: m.work.filter((w) => ids.has(w.part_id)) };
}

/** What a dependency box offers (design §6): Add, the Linked chip, the server's reason, or the old "later" line. */
export type LinkOffer = { kind: 'add' } | { kind: 'linked' } | { kind: 'cant'; why: string } | { kind: 'later'; why: string };
export const LATER_LINE = 'Adding it to this project comes in a later version.';
export function linkOffer(l: MapLink): LinkOffer {
  if (l.kind === 'local_folder' && l.can_add !== null) {
    if (l.linked) return { kind: 'linked' };
    if (l.can_add) return { kind: 'add' };
    return { kind: 'cant', why: l.why_not ?? 'It can’t be added to this project.' };
  }
  return { kind: 'later', why: l.why_not ?? LATER_LINE };
}

/** "Quant and Bea" / "Quant, Bea and Ann" / null with no names. */
export const namesWords = (xs: string[]): string | null => (xs.length ? listWords(xs) : null);

/** Toast after Add: "engine-core added to trading-bot" + "Quant and Bea can read it now." */
/** Only bots on Claude Code (with kwant's tools) and Codex read a linked folder (Lin's #1590 engines table). */
export const addedToast = (folder: string, project: string) => ({
  title: `${folder} added to ${project}`,
  sub: 'Bots on Claude Code and Codex can read it now.',
});
export const removedToast = (folder: string, project: string) => ({ title: `${folder} removed from ${project}`, sub: 'The folder stays on your computer.' });

/** The limits a linked folder was read with when the drawing read it only in part, else null. */
export const readPartlyOf = (m: ProjectMap, folder: string): string[] | null =>
  m.read_partly && Object.prototype.hasOwnProperty.call(m.read_partly, folder) ? m.read_partly[folder] : null;

const READ_PARTLY_WHY: Record<string, string> = { time: 'listing stopped after a time limit', paths: 'it has more files than can be listed' };
/** map-tree-limit-says-why: "tree" (#2562) means git couldn't list a linked repo's files at all, so none of it was read.
 *  It gets its own sentence instead of "Only part…" (the server's own line: draw.rs `read_partly_line`). */
export const READ_NONE_LINE = 'kwant couldn’t list this folder’s files with git, so none of it was read.';
/** True when the drawing read none of the folder (the "tree" limit): the "next drawing" line would not be true. */
export const readNone = (limits: string[] | null): boolean => !!limits && limits.includes('tree');
/** The muted line under a linked folder read only in part (map-tab-says-read-partly; Mira's words, design-check.md).
 *  The folder's name is already in the head above it; a limit this app doesn't know yet gets the plain sentence. */
export function readPartlyLine(limits: string[]): string {
  if (readNone(limits)) return READ_NONE_LINE;
  const why = [...new Set(limits)].flatMap((l) => (READ_PARTLY_WHY[l] ? [READ_PARTLY_WHY[l]] : []));
  return `Only part of this folder was read${why.length ? ` (${why.join(', and ')})` : ''}, so some of its files and links may be missing.`;
}

/** The linked region's one line until a drawing has read the folder (wording to check with Mira). */
export const notDrawnLine = (folder: string) => `Bots can read ${folder} now. Its parts show on the map after the next drawing.`;
export const outsideParts = (m: ProjectMap) => m.parts.filter((p) => p.where === 'outside');
export const liveParts = (m: ProjectMap) => m.parts.filter((p) => p.flags.length > 0);

const byId = (m: ProjectMap) => new Map(m.parts.map((p) => [p.id, p]));

/** "Talks to": outgoing first, then incoming, in the map's edge order. */
export function talksTo(m: ProjectMap, id: string): { dir: 'out' | 'in'; part: MapPart; label: string | null }[] {
  const parts = byId(m);
  const out = m.edges.filter((e) => e.from === id).flatMap((e) => (parts.get(e.to) ? [{ dir: 'out' as const, part: parts.get(e.to)!, label: e.label }] : []));
  const inc = m.edges.filter((e) => e.to === id).flatMap((e) => (parts.get(e.from) ? [{ dir: 'in' as const, part: parts.get(e.from)!, label: e.label }] : []));
  return [...out, ...inc];
}

export const neighbours = (m: ProjectMap, id: string): Set<string> =>
  new Set(m.edges.flatMap((e) => (e.from === id ? [e.to] : e.to === id ? [e.from] : [])));

/** Phone (no wires): "→ Server, Bot router" for what a part calls, else "← Web app, Mac app" for who calls it. */
export function phoneWireLine(m: ProjectMap, id: string): string | null {
  const t = talksTo(m, id);
  const out = t.filter((x) => x.dir === 'out');
  if (out.length) return `→ ${out.map((x) => x.part.name).join(', ')}`;
  const inc = t.filter((x) => x.dir === 'in');
  return inc.length ? `← ${inc.map((x) => x.part.name).join(', ')}` : null;
}

/** An outside box's second line when its wire isn't drawn: "↔ Chat apps". */
export const outsideLine = (m: ProjectMap, id: string): string | null => {
  const names = [...new Set(talksTo(m, id).map((x) => x.part.name))];
  return names.length ? `↔ ${names.join(', ')}` : null;
};

/** The registry box's first line: "47 Rust crates" (the server's count, as is). */
export const registryTitle = (r: MapRegistry): string => (r.count !== null ? `${r.count} ${r.label}` : r.label);
export const registrySub = (r: MapRegistry): string => [r.registry, r.manifests.join(', ')].filter(Boolean).join(' · ');

/** The summary's dependencies sentence: "47 Rust crates, 17 npm packages. No other folders or repos." */
export function depsSentence(m: ProjectMap): string {
  const regs = m.deps.registries.map(registryTitle).join(', ');
  const n = m.deps.links.length;
  const links = n === 0 ? 'No other folders or repos.' : `${n === 1 ? 'One other folder or repo' : `${n} other folders or repos`}: ${m.deps.links.map((l) => l.name).join(', ')}.`;
  return regs ? `${regs}. ${links}` : links;
}

/** "Drawn by Ada from main at 43149e3 · 2 h ago" parts, for the bar. */
export function agoText(at: string | null, now: number): string | null {
  if (!at) return null;
  const t = Date.parse(at);
  if (!Number.isFinite(t)) return null;
  const s = Math.max(0, Math.round((now - t) / 1000));
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return dateText(t) ?? null;
}

export const shortSha = (sha: string | null): string | null => (sha ? sha.slice(0, 7) : null);

/** The bot named in the map: the space's bot with that id, else the one with that name, else the id with a capital. */
export function botFor(id: string | null, bots: { id: string; name: string; role?: string | null }[]): { id: string | null; name: string; role?: string | null } | null {
  if (!id) return null;
  const hit = bots.find((b) => b.id === id) ?? bots.find((b) => b.name.toLowerCase() === id.toLowerCase());
  return hit ? { id: hit.id, name: hit.name, role: hit.role } : { id: null, name: id.charAt(0).toUpperCase() + id.slice(1) };
}

/** A part's screen-reader name (design "Notes for builders"):
 *  "Order placer, sends live orders, live wire: money, secrets, Quant is working here". */
export function partLabel(part: MapPart, work: { name: string }[], opts: { live?: boolean; bots?: boolean; wire?: string | null } = {}): string {
  const bits = [part.name];
  if (part.does) bits.push(part.does.charAt(0).toLowerCase() + part.does.slice(1));
  if (opts.wire) bits.push(opts.wire.replace(/^→ /, 'calls ').replace(/^← /, 'called by ').replace(/^↔ /, 'talks to '));
  if (opts.live !== false && part.flags.length) bits.push(`live wire: ${flagWords(part.flags).toLowerCase()}`);
  if (opts.bots !== false && work.length) bits.push(`${listWords(work.map((w) => w.name))} ${work.length === 1 ? 'is' : 'are'} working here`);
  return bits.join(', ');
}

const listWords = (xs: string[]) => (xs.length <= 1 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);

// ---------------------------------------------------------------------------
// Desktop layout (design §1): x = PADX + rank*(BW+CG), y = PADT + order*(BH+RG); outside services in a column at
// the right edge; wires as cubic paths, right middle to left middle (same column: bottom middle to top middle).

export const L = { PADX: 20, PADT: 46, PADB: 20, BW: 164, BH: 58, CG: 34, RG: 22, GAP: 32, OW: 160, OH: 48, OUT_M: 30, LABEL_MIN: 90, LINK_GAP: 24, LINK_EMPTY_H: 132, LINK_MISSING_H: 124 } as const;

export interface Box {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Wire {
  from: string;
  to: string;
  d: string;
  label: string | null;
  /** Where the label sits, when the wire is wide enough for one (design: at least 90 px). */
  labelAt: { x: number; y: number } | null;
  /** Between the repo's folder and a linked one: drawn only while one end is selected (design §7). */
  cross: boolean;
}

/** A linked folder's region under the repo's own (design §7 "After adding"). */
export interface LinkedRegion {
  folder: MapFolder;
  x: number;
  y: number;
  w: number;
  h: number;
  /** No part of it is on the map yet (it was added after the last drawing). */
  empty: boolean;
  /** The read-partly line under its head, or null (map-tab-says-read-partly). */
  partly: string | null;
  /** Git couldn't list the empty folder at all ("tree"), so it has no "next drawing" line (map-tree-limit-says-why). */
  none: boolean;
}

/** Room the read-partly line takes under a linked folder's head: its 6 px margin plus 17 px a line. The lines are
 *  guessed from the text at 6 px a character (12 px kwant text measures ~5.3) over the head's width less its 16 + 12 px
 *  padding, so a guess errs towards a spare line, never towards the parts. */
export const readPartlyH = (line: string, w: number): number => 6 + 17 * Math.max(1, Math.ceil((line.length * 6) / Math.max(1, w - 28)));

export interface MapLayout {
  width: number;
  height: number;
  region: { x: number; y: number; w: number; h: number };
  linked: LinkedRegion[];
  outsideX: number;
  boxes: Map<string, Box>;
  wires: Wire[];
  /** Outside boxes whose wires aren't drawn get "↔ …" as their second line. */
  outsideLines: Map<string, string>;
}

export function layoutMap(m: ProjectMap): MapLayout {
  const ins = folderParts(m, MAIN_FOLDER);
  const outs = outsideParts(m).sort((a, b) => a.order - b.order);
  const folders = linkedFolders(m).map((f) => ({ f, parts: f.exists ? folderParts(m, f.id) : [] }));
  const span = (ps: MapPart[]) => ({ ranks: ps.length ? Math.max(...ps.map((p) => p.rank)) + 1 : 1, rows: ps.length ? Math.max(...ps.map((p) => p.order)) + 1 : 1 });
  const ranks = Math.max(span(ins).ranks, ...folders.map((x) => span(x.parts).ranks));
  const rows = span(ins).rows;
  const regionW = L.PADX * 2 + ranks * L.BW + (ranks - 1) * L.CG;
  const regionH = L.PADT + rows * L.BH + (rows - 1) * L.RG + L.PADB;
  const boxes = new Map<string, Box>();
  for (const p of ins) boxes.set(p.id, { id: p.id, x: L.PADX + p.rank * (L.BW + L.CG), y: L.PADT + p.order * (L.BH + L.RG), w: L.BW, h: L.BH });
  // Linked folders stack under the repo's region, each as wide as it, their parts on the same grid.
  const linked: LinkedRegion[] = [];
  let y = regionH;
  for (const { f, parts } of folders) {
    y += L.LINK_GAP;
    const fr = span(parts).rows;
    // A folder read only in part says so under its head; its parts move down by that line (none on a missing folder).
    const limits = f.exists ? readPartlyOf(m, f.id) : null;
    const partly = limits ? readPartlyLine(limits) : null;
    // A folder read not at all has no "next drawing" line (map-tree-limit-says-why): its line takes that line's one-line slot.
    const none = f.exists && !parts.length && readNone(limits);
    const extra = partly ? readPartlyH(partly, regionW) - (none ? readPartlyH('', regionW) : 0) : 0;
    const h = !f.exists ? L.LINK_MISSING_H : (parts.length ? L.PADT + fr * L.BH + (fr - 1) * L.RG + L.PADB : L.LINK_EMPTY_H) + extra;
    for (const p of parts) boxes.set(p.id, { id: p.id, x: L.PADX + p.rank * (L.BW + L.CG), y: y + L.PADT + extra + p.order * (L.BH + L.RG), w: L.BW, h: L.BH });
    linked.push({ folder: f, x: 0, y, w: regionW, h, empty: f.exists && !parts.length, partly, none });
    y += h;
  }
  const outsideX = outs.length ? regionW + L.GAP : regionW;
  // Outside boxes spread down the region's height, 30 px in from its top and bottom (Mira's mockups), never closer than
  // the 32 px gap; one box sits level with the first row.
  const step = outs.length > 1 ? Math.max(L.OH + L.GAP, (regionH - 2 * L.OUT_M - L.OH) / (outs.length - 1)) : 0;
  outs.forEach((p, i) => boxes.set(p.id, { id: p.id, x: outsideX, y: r1(outs.length > 1 ? L.OUT_M + i * step : L.PADT + (L.BH - L.OH) / 2), w: L.OW, h: L.OH }));
  const lastRank = span(ins).ranks - 1;
  const parts = byId(m);
  const drawnOutside = new Set<string>();
  const wires: Wire[] = [];
  for (const e of m.edges) {
    const a = parts.get(e.from)!;
    const b = parts.get(e.to)!;
    if (a.where === 'outside' && b.where === 'outside') continue;
    const out = a.where === 'outside' ? a : b.where === 'outside' ? b : null;
    if (out) {
      const inner = out === a ? b : a;
      // The outside-wire rule: only from the repo's last rank, so long wires never cross the map.
      if (inner.rank !== lastRank || folderOf(m, inner) !== MAIN_FOLDER) continue;
      drawnOutside.add(`${out.id}:${inner.id}`);
    }
    const ba = boxes.get(e.from);
    const bb = boxes.get(e.to);
    if (!ba || !bb) continue;
    wires.push(wireBetween(ba, bb, e.label, !out && folderOf(m, a) !== folderOf(m, b)));
  }
  const outsideLines = new Map<string, string>();
  for (const o of outs) {
    const missing = talksTo(m, o.id).filter((t) => !drawnOutside.has(`${o.id}:${t.part.id}`));
    if (missing.length) outsideLines.set(o.id, `↔ ${[...new Set(missing.map((t) => t.part.name))].join(', ')}`);
  }
  const outsH = outs.length ? Math.max(...outs.map((p) => boxes.get(p.id)!.y)) + L.OH + L.OUT_M : 0;
  return {
    width: outs.length ? outsideX + L.OW : regionW,
    height: Math.max(y, outsH),
    region: { x: 0, y: 0, w: regionW, h: regionH },
    linked,
    outsideX,
    boxes,
    wires,
    outsideLines,
  };
}

const r1 = (n: number) => Math.round(n * 10) / 10;

function wireBetween(a: Box, b: Box, label: string | null, cross = false): Wire {
  let x1: number, y1: number, x2: number, y2: number, d: string;
  if (Math.abs(a.x - b.x) < 1) {
    // Same column: bottom middle to top middle (or up).
    const down = b.y > a.y;
    x1 = a.x + a.w / 2;
    x2 = b.x + b.w / 2;
    y1 = down ? a.y + a.h : a.y;
    y2 = down ? b.y : b.y + b.h;
    const k = (y2 - y1) / 2;
    d = `M${r1(x1)},${r1(y1)} C${r1(x1)},${r1(y1 + k)} ${r1(x2)},${r1(y2 - k)} ${r1(x2)},${r1(y2)}`;
  } else {
    const right = b.x > a.x;
    x1 = right ? a.x + a.w : a.x;
    x2 = right ? b.x : b.x + b.w;
    y1 = a.y + a.h / 2;
    y2 = b.y + b.h / 2;
    const k = (x2 - x1) / 2;
    d = `M${r1(x1)},${r1(y1)} C${r1(x1 + k)},${r1(y1)} ${r1(x2 - k)},${r1(y2)} ${r1(x2)},${r1(y2)}`;
  }
  const wide = Math.abs(x2 - x1) >= L.LABEL_MIN;
  return { from: a.id, to: b.id, d, label, labelAt: label && wide ? { x: r1((x1 + x2) / 2), y: r1((y1 + y2) / 2) } : null, cross };
}

/** Tab order: inside parts rank by rank, top to bottom, then outside services top to bottom. */
export const partOrder = (m: ProjectMap): MapPart[] => [
  ...[MAIN_FOLDER, ...linkedFolders(m).map((f) => f.id)].flatMap((f) => folderParts(m, f).sort((a, b) => a.rank - b.rank || a.order - b.order)),
  ...outsideParts(m).sort((a, b) => a.order - b.order),
];

/** Phone (design §1): ranks become rows, rank 0 first; each row is up to 2 columns. */
export function phoneRows(m: ProjectMap, folder: string = MAIN_FOLDER): MapPart[][] {
  const ins = folderParts(m, folder).sort((a, b) => a.rank - b.rank || a.order - b.order);
  const rows: MapPart[][] = [];
  let rank = -1;
  for (const p of ins) {
    if (p.rank !== rank) {
      rows.push([]);
      rank = p.rank;
    }
    rows[rows.length - 1].push(p);
  }
  return rows;
}

export type MoveKey = 'ArrowRight' | 'ArrowLeft' | 'ArrowDown' | 'ArrowUp' | 'Home' | 'End';

/** Arrow keys move along wires: to the nearest wired neighbour in that direction; with none, to the nearest part
 *  in that direction on the grid, so every part is reachable. Home and End go to the first and last part. */
export function nextPart(m: ProjectMap, lay: MapLayout, from: string, key: MoveKey): string | null {
  const order = partOrder(m);
  if (key === 'Home') return order[0]?.id ?? null;
  if (key === 'End') return order[order.length - 1]?.id ?? null;
  const a = lay.boxes.get(from);
  if (!a) return order[0]?.id ?? null;
  const cx = (b: Box) => b.x + b.w / 2;
  const cy = (b: Box) => b.y + b.h / 2;
  const ahead = (b: Box) => {
    const dx = cx(b) - cx(a);
    const dy = cy(b) - cy(a);
    if (key === 'ArrowRight') return dx > 1 ? { main: dx, side: Math.abs(dy) } : null;
    if (key === 'ArrowLeft') return dx < -1 ? { main: -dx, side: Math.abs(dy) } : null;
    if (key === 'ArrowDown') return dy > 1 ? { main: dy, side: Math.abs(dx) } : null;
    return dy < -1 ? { main: -dy, side: Math.abs(dx) } : null;
  };
  const best = (ids: string[]) => {
    let pick: string | null = null;
    let score = Infinity;
    for (const id of ids) {
      const b = lay.boxes.get(id);
      const s = b && ahead(b);
      if (!s) continue;
      const v = s.main + s.side * 2;
      if (v < score) {
        score = v;
        pick = id;
      }
    }
    return pick;
  };
  return best([...neighbours(m, from)]) ?? best(order.map((p) => p.id).filter((id) => id !== from));
}

// ---------------------------------------------------------------------------
// Client and one cache per space and repo.

export class MapError extends Error {
  constructor(
    message: string,
    public status: number,
    public code: string | null = null,
  ) {
    super(message);
  }
}

async function call(url: string, method = 'GET', body: unknown = {}): Promise<unknown> {
  let res: Response;
  try {
    res = await personFetch(url, { method, cache: 'no-store', headers: method === 'POST' ? { 'Content-Type': 'application/json' } : undefined, body: method === 'POST' ? JSON.stringify(body) : undefined });
  } catch {
    throw new MapError('Couldn’t reach the server. Check your connection and try again.', 0);
  }
  const NOT_JSON = {};
  const answer: unknown = await res.json().catch(() => NOT_JSON);
  // A 200 that isn't JSON is an older server's app fallback page: it has no map route, same as its 404.
  if (res.ok && answer === NOT_JSON) throw new MapError('This server doesn’t draw maps yet. Update the app.', res.status, 'no_route');
  if (res.ok) return answer;
  const data = answer === NOT_JSON ? null : answer;
  const o = rec(data);
  const code = str(o?.code);
  if (res.status === 404 && !code) throw new MapError('This server doesn’t draw maps yet. Update the app.', 404, 'no_route');
  throw new MapError(str(o?.error) ?? `Something went wrong (HTTP ${res.status}).`, res.status, code);
}

const enc = encodeURIComponent;
const q = (repo: string | null) => (repo ? `?repo=${enc(repo)}` : '');

export const mapApi = {
  get: async (space: string, repo: string | null): Promise<ProjectMap | null> => parseMapAnswer(await call(`/api/spaces/${enc(space)}/dev/map${q(repo)}`)),
  draw: (space: string, repo: string | null) => call(`/api/spaces/${enc(space)}/dev/map/draw${q(repo)}`, 'POST'),
  /** B2a: link a local folder, by the map's link id or by its path (Undo of Remove). 200 `{map}`; 422 `cant_add`. */
  addLinked: async (space: string, repo: string | null, body: { link_id: string } | { path: string }): Promise<ProjectMap | null> =>
    parseMapAnswer(await call(`/api/spaces/${enc(space)}/dev/map/linked${q(repo)}`, 'POST', body)),
  /** B2a: unlink one folder. The folder itself stays on disk. 200 `{map}`. */
  removeLinked: async (space: string, repo: string | null, folderId: string): Promise<ProjectMap | null> =>
    parseMapAnswer(await call(`/api/spaces/${enc(space)}/dev/map/linked/${enc(folderId)}${q(repo)}`, 'DELETE')),
};

export interface MapData {
  map: ProjectMap | null;
  /** The GET has answered at least once. */
  loaded: boolean;
  loading: boolean;
  error: string | null;
  /** The server has no map route yet: the tab stays hidden. */
  missing: boolean;
  /** Draw was pressed and the server hasn't said "drawing" yet. */
  asked: boolean;
  drawError: string | null;
}

export const MAP_EMPTY: MapData = { map: null, loaded: false, loading: false, error: null, missing: false, asked: false, drawError: null };
const cache = new Map<string, MapData>();
const listeners = new Set<() => void>();
const inflight = new Map<string, Promise<void>>();
const key = (space: string, repo: string | null) => (repo ? `${space}\u0000${repo}` : space);

function put(k: string, patch: Partial<MapData>) {
  cache.set(k, { ...(cache.get(k) ?? MAP_EMPTY), ...patch });
  listeners.forEach((l) => l());
}

export const mapStore = {
  get: (space: string, repo: string | null = null): MapData => cache.get(key(space, repo)) ?? MAP_EMPTY,
  subscribe(l: () => void) {
    listeners.add(l);
    return () => void listeners.delete(l);
  },
  load(space: string, repo: string | null = null): Promise<void> {
    const k = key(space, repo);
    const running = inflight.get(k);
    if (running) return running;
    put(k, { loading: true });
    const p = mapApi
      .get(space, repo)
      .then((map) => put(k, { map, loaded: true, loading: false, error: null, missing: false, asked: map?.stale?.kind === 'drawing' ? false : mapStore.get(space, repo).asked && !map }))
      .catch((e: unknown) => {
        const gone = e instanceof MapError && e.code === 'no_route';
        put(k, { loading: false, loaded: true, missing: gone, error: gone ? null : e instanceof Error ? e.message : 'Couldn’t read the map.' });
      })
      .finally(() => inflight.delete(k));
    inflight.set(k, p);
    return p;
  },
  /** Draw the map (or Try again / Redraw): POST, then re-read for the "drawing" state. */
  async draw(space: string, repo: string | null = null): Promise<void> {
    const k = key(space, repo);
    put(k, { asked: true, drawError: null });
    try {
      // 202 starts a drawing; 200 means one is already running. Both answer `{map}` like GET.
      const now = parseMapAnswer(await mapApi.draw(space, repo));
      if (now) put(k, { map: now, loaded: true });
    } catch (e) {
      put(k, { asked: false, drawError: e instanceof Error ? e.message : 'Couldn’t start drawing the map.' });
      return;
    }
    await mapStore.load(space, repo);
  },
  /** Add or Remove a linked folder, then read the map again (linked folders apply at read time). Throws MapError. */
  async linked(space: string, repo: string | null, change: { add: { link_id: string } | { path: string } } | { remove: string }): Promise<ProjectMap | null> {
    const k = key(space, repo);
    const now = 'add' in change ? await mapApi.addLinked(space, repo, change.add) : await mapApi.removeLinked(space, repo, change.remove);
    if (now) put(k, { map: now, loaded: true, error: null });
    await mapStore.load(space, repo);
    return mapStore.get(space, repo).map ?? now;
  },
  _set: (space: string, patch: Partial<MapData>, repo: string | null = null) => put(key(space, repo), patch),
  _reset() {
    cache.clear();
    inflight.clear();
  },
};

/** What the tab shows, from the data: the map, or one of design "States". */
export type MapView =
  | { kind: 'loading' }
  | { kind: 'error'; text: string }
  | { kind: 'no_repo' }
  | { kind: 'none' }
  | { kind: 'drawing'; map: ProjectMap | null }
  | { kind: 'map'; map: ProjectMap };

export function mapView(d: MapData, hasRepo: boolean): MapView {
  if (!hasRepo) return { kind: 'no_repo' };
  if (!d.loaded) return { kind: 'loading' };
  if (d.error && !d.map) return { kind: 'error', text: d.error };
  const m = d.map;
  const drawing = d.asked || m?.stale?.kind === 'drawing';
  const drawn = !!m && m.parts.length > 0;
  if (drawing && !drawn) return { kind: 'drawing', map: m };
  if (!drawn) return { kind: 'none' };
  return { kind: 'map', map: m! };
}
