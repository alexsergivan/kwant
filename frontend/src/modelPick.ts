// new-look-pickers (F): the part of the picker's rows the composer needs up front: the Model chip's label (from
// /api/engines, no catalog), the row a bot's model points at, and the account pin a pick keeps or drops (App).
// The catalog, its formatting and the picker itself load on first open (modelCatalog.ts, BigModelPicker.tsx).
import { readyCustomAccounts, type Engine, type Profile } from './profiles';
import { encodePick, familyLabel, familyOptions, parsePick, type CustomSource, type EngineInfo, type EngineModel, type Family } from './engines';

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

/** What a bot is set to, as the Model chip writes it: "Auto", "Claude Opus 5.5", or the AI's name when it picks the model. */
export function modelChipLabel(bot: { preferred_model?: string | null; profile_id?: string | null } | null | undefined, catalog: PickerRow[] | null, fallback: PickerRow[] | null): string {
  const value = bot?.preferred_model || 'auto';
  const pick = parsePick(value);
  if (pick.family === 'auto') return 'Auto';
  const row = rowFor(catalog ?? [], value, bot?.profile_id) ?? rowFor(fallback ?? [], value, bot?.profile_id);
  return row?.name ?? pick.model ?? (pick.family ? familyLabel(pick.family) : value);
}
