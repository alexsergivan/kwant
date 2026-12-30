// new-look-pickers (F): the part of the picker's rows the composer needs up front: the Model chip's label (from
// /api/engines, no catalog), the row a bot's model points at, and the account pin a pick keeps or drops (App).
// The catalog, its formatting and the picker itself load on first open (modelCatalog.ts, BigModelPicker.tsx).
import { lacksKey, readyCustomAccounts, type Engine, type Profile } from './profiles';
import { encodePick, familyLabel, type BadgeNames, familyOfRun, familyOptions, parsePick, type CustomSource, type EngineInfo, type EngineModel, type Family, type RunsOn } from './engines';
import type { Catalog } from './modelCatalog';

export interface CatalogAbilities {
  vision: boolean | null;
  tools: boolean | null;
  reasoning: boolean | null;
  web: boolean | null;
}

export interface PickerRow {
  /** Unique in the list. */
  key: string;
  /** What preferred_model becomes: the same value ModelPicker writes. */
  value: string;
  /** Custom API: the account the pick pins (ModelPicker's onPickAccount). */
  accountId?: string;
  family: Family;
  modelId: string;
  name: string;
  /** The small line: "Anthropic · Claude Code", "LM Studio · no catalog data". */
  line: string;
  group: string;
  where: 'cloud' | 'local' | null;
  priceIn: number | null;
  priceOut: number | null;
  /** "list" prices are API prices; a CLI on a subscription pays them only on the API. */
  basis: 'list' | 'local' | null;
  viaCli: boolean;
  context: number | null;
  maxOutput: number | null;
  speed: number | null;
  abilities: CatalogAbilities;
  ready: boolean;
  /** The bot's own pick, when only the key is missing: what noKeySaid says of the account that lacks it. */
  noKey?: string;
  isDefault: boolean;
  source: string | null;
  checkedOn: string | null;
}

export const LOCAL_GROUP = 'On this machine';
export const NO_ABILITIES: CatalogAbilities = { vision: null, tools: null, reasoning: null, web: null };

/** Rows without a catalog: what /api/engines offers, every fact blank. */
export function rowsFromEngines(engines: EngineInfo[], custom: Array<CustomSource & { id: string }>): PickerRow[] {
  const blank = (family: Family, m: EngineModel, group: string, line: string, accountId?: string): PickerRow => ({
    key: accountId ? `custom:${accountId}:${m.id}` : `${family}:${m.id}`,
    value: encodePick(family, m.id),
    accountId,
    family,
    modelId: m.id,
    name: m.label || m.id,
    line,
    group,
    where: family === 'ollama' ? 'local' : null,
    priceIn: null,
    priceOut: null,
    basis: null,
    viaCli: false,
    context: null,
    maxOutput: null,
    speed: null,
    abilities: NO_ABILITIES,
    ready: true,
    isDefault: m.default,
    source: null,
    checkedOn: null,
  });
  const out: PickerRow[] = [];
  for (const o of familyOptions(engines, custom)) {
    if (o.id === 'custom') continue;
    const group = o.id === 'ollama' ? LOCAL_GROUP : o.label;
    for (const m of o.models) out.push(blank(o.id, m, group, o.via.join(', ')));
  }
  for (const a of custom) for (const m of a.models) out.push(blank('custom', m, a.name, a.name, a.id));
  return out;
}

/** The row a bot's preferred_model (and pinned account) points at, if it's offered. */
export function rowFor(rows: PickerRow[], value: string, profileId?: string | null): PickerRow | undefined {
  const pick = parsePick(value);
  if (!pick.family || pick.family === 'auto' || !pick.model) return undefined;
  const same = rows.filter((r) => r.family === pick.family && r.modelId === pick.model);
  return same.find((r) => !r.accountId || r.accountId === profileId) ?? same[0];
}

/** An account that is on and only lacks its key: it offers no models until it has one. */
export const isKeyless = (p: Profile): boolean => p.kind === 'custom_api' && p.enabled && lacksKey(p);

/** Why a bot can't use its model when only the key is missing: the same words in its settings and in the chat's picker. */
export const noKeyLine = (said: string, model: string): string =>
  `${said}, so this bot can’t use “${model}”. Add a key, or pick another model.`;

/** What is missing on an account without its key; also that its server is down, as the key alone won't bring it back. */
export const noKeySaid = (p: Profile): string => `${p.name} has no key${p.custom?.status === 'unreachable' ? ' and nothing is answering at its address' : ''}`;

/**
 * The rows to offer. The server lists an account's models whether or not it has its key; here an account without its
 * key offers none. The bot's own pick stays in the list as one that can't run now, so the picker shows what is chosen.
 * `fallback`: the rows are engineRows, which left those accounts out already.
 */
export function offeredRows(rows: PickerRow[], profiles: Profile[] | null | undefined, value: string, profileId?: string | null, fallback = false): PickerRow[] {
  const keyless = (profiles ?? []).filter(isKeyless);
  if (!keyless.length) return rows;
  const all = fallback ? [...rows, ...rowsFromEngines([], keyless.map((p) => ({ id: p.id, name: p.name, models: customModels(p) })))] : rows;
  const lacks = (r: PickerRow) => keyless.some((p) => p.id === r.accountId);
  const offered = all.filter((r) => !lacks(r));
  const mine = rowFor(all, value, profileId);
  const kept = mine && lacks(mine) && (mine.accountId === profileId || !rowFor(offered, value, profileId)) ? mine : null;
  // Pinned to another account, a key here wouldn't help: no reason then, as in the bot's settings.
  const pinned = profiles?.some((p) => p.id === profileId);
  const account = kept && (!pinned || kept.accountId === profileId) ? keyless.find((p) => p.id === kept.accountId) : undefined;
  const noKey = account && noKeySaid(account);
  return all.flatMap((r) => (!lacks(r) ? [r] : r === kept ? [{ ...r, ready: false, noKey }] : []));
}

/**
 * The profile_id to send with a model pick: the picked account (Custom API), null to drop a pinned account that
 * belongs to another family, or undefined to leave the pin as it is. A profile's engine (claude, codex, grok,
 * mistral, custom) is already a family id, so it is compared as is, never looked up in FAMILY_OF (keyed by engine
 * ids such as mistral_api). Auto keeps the pin; Ollama, having no accounts, drops it.
 */
export function pinAfterPick(pinnedEngine: Engine | null | undefined, value: string, accountId?: string): string | null | undefined {
  if (accountId) return accountId;
  if (!pinnedEngine) return undefined;
  const family = parsePick(value).family;
  if (!family || family === 'auto') return undefined;
  return family === pinnedEngine ? undefined : null;
}

/** A ready Custom API account's models, with its own model first when its server doesn't list it (ModelPicker, picker fallback). */
export const customModels = (p: Profile): EngineModel[] => {
  const listed: EngineModel[] = (p.custom?.models ?? []).map((m) => ({ id: m.id, label: m.label, tier: m.tier, default: m.default }));
  const own = p.custom?.model;
  return own && !listed.some((m) => m.id === own) ? [{ id: own, label: own, default: true }, ...listed] : listed;
};

// ---- The chip's words, shared with the status bar (statusbar-picked-model) ----

/** The catalog's rows per space, once the picker has read them: the Model chip and the status bar name a model from the same list. */
const catalogBySpace = new Map<string, PickerRow[]>();
const catalogListeners = new Set<() => void>();
export const catalogRowsOf = (spaceId: string | null | undefined): PickerRow[] | null => catalogBySpace.get(spaceId ?? '') ?? null;
export function setCatalogRows(spaceId: string | null | undefined, rows: PickerRow[]): void {
  catalogBySpace.set(spaceId ?? '', rows);
  catalogListeners.forEach((l) => l());
}
export function subscribeCatalogRows(l: () => void): () => void {
  catalogListeners.add(l);
  return () => void catalogListeners.delete(l);
}

/** The rows /api/engines and the ready Custom API accounts offer; null while the engines aren't known. */
export const engineRows = (engines: EngineInfo[] | null | undefined, profiles: Profile[] | null | undefined): PickerRow[] | null =>
  engines ? rowsFromEngines(engines, readyCustomAccounts(profiles).map((p) => ({ id: p.id, name: p.name, models: customModels(p) }))) : null;

// ---- One name per model (settings-model-name-match) ----
// Settings, the Model chip, the bar at rest and running, and the drawer's "Ran on" name a model with these words:
// the catalog's name ("Claude Opus 5.5") once it is read, the engine's label without "(latest)" until then.

/** Claude Code's aliases: each moves to newer models by itself. */
const CLAUDE_ALIAS = /^(opus|sonnet|haiku|fable)$/;

/** The family's short name: "Grok", not "Grok (xAI)". */
const familyShort = (f: Family) => familyLabel(f).replace(/ \(.*\)$/, '');

/**
 * A model's name in words. "Claude Opus (latest)" reads "Claude Opus" (Settings adds "latest": it follows new versions);
 * a bare id keeps its AI in front ("Grok · grok-4.7-build-fast", Mira's n1), and a Claude Code alias reads as a
 * name ("sonnet" is "Claude Sonnet").
 */
export function plainModelName(family: Family | null | undefined, name: string): string {
  const out = name.replace(/\s*\(latest\)$/i, '').trim() || name;
  if (!family || family === 'custom' || family === 'ollama') return out;
  const fam = familyShort(family);
  if (family === 'claude' && CLAUDE_ALIAS.test(out)) return `${fam} ${out[0].toUpperCase()}${out.slice(1)}`;
  if (!/\s/.test(out) && out.toLowerCase().startsWith(`${fam.toLowerCase()}-`)) return `${fam} · ${out}`;
  return out;
}

/** Whether a model follows new versions by itself: Claude Code's aliases, "(latest)" labels, "-latest" ids. */
export const followsNewVersions = (m: { id: string; label?: string | null }): boolean =>
  /\(latest\)\s*$/i.test(m.label ?? '') || /-latest$/i.test(m.id) || CLAUDE_ALIAS.test(m.id);

/** The name of `family`'s model `modelId`: the catalog's row, else the engines' row, else the id itself. */
export function modelName(family: Family, modelId: string, catalog: PickerRow[] | null, fallback: PickerRow[] | null, profileId?: string | null): string {
  const value = encodePick(family, modelId);
  const row = rowFor(catalog ?? [], value, profileId) ?? rowFor(fallback ?? [], value, profileId);
  return plainModelName(family, row?.name ?? modelId);
}

/**
 * What a reply ran (or runs) on, in the same words as the chip: "Claude Haiku 5.5", "Grok · grok-4.7-build-fast".
 * The model the engine reported comes first. A saved run that only kept an alias reads "Claude Opus": which version
 * the alias meant then isn't known, and today's would be a guess.
 */
export function runModelName(run: RunsOn, catalog: PickerRow[] | null, fallback: PickerRow[] | null): string {
  const family = familyOfRun(run);
  if (!family) return run.engine;
  if (run.reported_name) return plainModelName(family, run.reported_name);
  const model = run.reported_model || run.model;
  if (!model) return familyShort(family);
  if (family === 'claude' && !run.live && CLAUDE_ALIAS.test(model)) return plainModelName(family, model);
  const value = encodePick(family, model);
  const row = rowFor(catalog ?? [], value) ?? rowFor(fallback ?? [], value);
  return plainModelName(family, row?.name ?? (run.reported_model ? null : run.model_label) ?? model);
}

/**
 * reply-details-model-name: a saved reply's model from its meta `ran_on`, in the chip's words ("Claude Opus 5.5").
 * The model the engine reported needs no list, nor does an alias. Null when there is no ran_on, or when neither the
 * catalog nor the engines list the model (an old reply keeps today's words).
 * It reads only the rows it is given (the per-space store and the engines): no fetch of its own.
 */
export function replyModelName(meta: string | null | undefined, catalog: PickerRow[] | null, fallback: PickerRow[] | null): string | null {
  if (!meta) return null;
  let run: RunsOn | null = null;
  try {
    const r = JSON.parse(meta)?.ran_on;
    if (r && typeof r.engine === 'string') run = r as RunsOn;
  } catch {
    return null;
  }
  if (!run) return null;
  const family = familyOfRun(run);
  if (!family) return null;
  if (run.reported_name || run.reported_model || (family === 'claude' && CLAUDE_ALIAS.test(run.model ?? ''))) return runModelName(run, catalog, fallback);
  if (!run.model) return null;
  const value = encodePick(family, run.model);
  if (!rowFor(catalog ?? [], value) && !rowFor(fallback ?? [], value)) return null;
  return runModelName(run, catalog, fallback);
}

/** What a bot is set to, as the Model chip writes it: "Auto", "Claude Opus 5.5", or the AI's name when it picks the model. */
export function modelChipLabel(bot: { preferred_model?: string | null; profile_id?: string | null } | null | undefined, catalog: PickerRow[] | null, fallback: PickerRow[] | null): string {
  const value = bot?.preferred_model || 'auto';
  const pick = parsePick(value);
  if (pick.family === 'auto') return 'Auto';
  if (!pick.family) return value;
  return pick.model ? modelName(pick.family, pick.model, catalog, fallback, bot?.profile_id) : familyShort(pick.family);
}

/** badge-tip-uses-chips-words: the avatar badge's tip names a model with the chip's words, from the same rows. */
export const badgeNames = (catalog: PickerRow[] | null, fallback: PickerRow[] | null): BadgeNames => ({
  run: (r) => runModelName(r, catalog, fallback),
  pick: (bot) => modelChipLabel(bot, catalog, fallback),
});

// ---- Reading the catalog ahead of the big picker (ui-perf budget: never on the path to first paint) ----

const catalogReads = new Map<string, Promise<Catalog | null>>();
/** The space last asked for: the open one. The server answers for that one only. */
let askedSpace: string | null = null;

/**
 * GET /api/models/catalog, read once per space and shared by everyone who asks (the chat once idle, Settings when
 * it opens, the big picker). A failed read (an older server, offline) gives null and is tried again next time.
 */
export function catalogFor(spaceId: string | null | undefined): Promise<Catalog | null> {
  const key = spaceId ?? '';
  askedSpace = key;
  const had = catalogReads.get(key);
  if (had) return had;
  const read = import('./modelCatalog')
    .then(async ({ loadCatalog, rowsFromCatalog }) => {
      const c = await loadCatalog();
      if (c) setCatalogRows(key, rowsFromCatalog(c));
      else catalogReads.delete(key);
      return c;
    })
    .catch(() => {
      catalogReads.delete(key);
      return null;
    });
  catalogReads.set(key, read);
  return read;
}

/**
 * Reads the open space's catalog again (the others when they are next opened): moving Claude into or out of the VM
 * changes which Claude Code runs, and with it what `opus` means. The names shown stay until the new ones arrive.
 */
export function rereadCatalog(): void {
  catalogReads.clear();
  if (askedSpace !== null) void catalogFor(askedSpace);
}

/** Reads the space's catalog into the shared rows; quiet when it can't. */
export const preloadCatalog = (spaceId: string | null | undefined): Promise<void> => catalogFor(spaceId).then(() => undefined);

/** Runs `fn` once the browser is idle (or after a short wait where it can't say), never during first paint. */
export function whenIdle(fn: () => void): () => void {
  const w = typeof window === 'undefined' ? null : (window as Window & { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number; cancelIdleCallback?: (id: number) => void });
  if (w?.requestIdleCallback) {
    const id = w.requestIdleCallback(fn, { timeout: 4000 });
    return () => w.cancelIdleCallback?.(id);
  }
  const t = setTimeout(fn, 1500);
  return () => clearTimeout(t);
}
