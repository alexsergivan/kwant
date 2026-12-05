// new-look-pickers (F): the big model picker's rows. Facts come only from GET /api/models/catalog
// (new-look-model-data, #1585). When that route is missing (404, an older server) or fails, the rows come
// from /api/engines and the Custom API accounts, as ModelPicker's do, with every fact blank (D9, D13):
// kwant never shows a number it doesn't have.
import type { Engine } from './profiles';
import { FAMILY_OF, encodePick, familyLabel, familyOptions, parsePick, type CustomSource, type EngineId, type EngineInfo, type EngineModel, type Family } from './engines';

export interface CatalogAbilities {
  vision: boolean | null;
  tools: boolean | null;
  reasoning: boolean | null;
  web: boolean | null;
}

/** One `models[]` entry of GET /api/models/catalog (new-look-model-data impl.md §3). */
export interface CatalogModel {
  engine: EngineId;
  engine_kind?: string;
  ready?: boolean;
  account_id?: string;
  account?: string;
  id: string;
  label: string;
  default?: boolean;
  known?: boolean;
  provider?: string | null;
  name?: string | null;
  where?: 'cloud' | 'local' | null;
  context_window?: number | null;
  max_output?: number | null;
  price_in?: number | null;
  price_out?: number | null;
  basis?: 'list' | 'local' | null;
  abilities?: Partial<CatalogAbilities> | null;
  sources?: string[];
  checked_on?: string | null;
  unknown_reason?: string | null;
  speed_tps?: number | null;
}

export interface Catalog {
  checked_on?: string | null;
  models: CatalogModel[];
}

/** The catalog, or null when the server has none (404), can't be reached, or answers with something else. */
export async function loadCatalog(fetcher: typeof fetch = fetch): Promise<Catalog | null> {
  try {
    const res = await fetcher('/api/models/catalog');
    if (!res.ok) return null;
    const body = await res.json();
    return body && Array.isArray(body.models) ? (body as Catalog) : null;
  } catch {
    return null;
  }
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

const PROVIDERS: Record<string, string> = {
  anthropic: 'Anthropic',
  openai: 'OpenAI',
  google: 'Google',
  xai: 'xAI',
  mistral: 'Mistral',
  meta: 'Meta',
  deepseek: 'DeepSeek',
  qwen: 'Qwen',
  alibaba: 'Alibaba',
};
export const LOCAL_GROUP = 'On this machine';

const ENGINE_NAMES: Partial<Record<EngineId, string>> = {
  claude: 'Claude Code',
  codex: 'Codex',
  grok: 'Grok CLI',
  anthropic_api: 'Anthropic API',
  openai_api: 'OpenAI API',
  xai_api: 'xAI API',
  mistral_api: 'Mistral API',
  ollama: 'Ollama',
};

const providerName = (p: string) => PROVIDERS[p.toLowerCase()] ?? p.charAt(0).toUpperCase() + p.slice(1);
const NO_ABILITIES: CatalogAbilities = { vision: null, tools: null, reasoning: null, web: null };
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** Rows from the catalog: one per model a family (or a Custom API account) offers; the first engine wins. */
export function rowsFromCatalog(catalog: Catalog): PickerRow[] {
  const seen = new Set<string>();
  const out: PickerRow[] = [];
  for (const m of catalog.models) {
    const family = FAMILY_OF[m.engine];
    if (!family) continue;
    const custom = family === 'custom';
    const key = custom ? `custom:${m.account_id ?? ''}:${m.id}` : `${family}:${m.id}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const known = m.known !== false;
    const where = m.where ?? null;
    const group = where === 'local' ? LOCAL_GROUP : m.provider ? providerName(m.provider) : custom ? m.account ?? familyLabel(family) : familyLabel(family);
    const via = custom ? m.account ?? 'Custom API' : ENGINE_NAMES[m.engine] ?? m.engine;
    out.push({
      key,
      value: encodePick(family, m.id),
      accountId: custom ? m.account_id : undefined,
      family,
      modelId: m.id,
      name: (known && m.name) || m.label || m.id,
      line: known ? via : `${via} · no catalog data`,
      group,
      where,
      priceIn: num(m.price_in),
      priceOut: num(m.price_out),
      basis: m.basis ?? null,
      viaCli: m.engine_kind === 'cli',
      context: num(m.context_window),
      maxOutput: num(m.max_output),
      speed: num(m.speed_tps),
      abilities: { ...NO_ABILITIES, ...(m.abilities ?? {}) },
      ready: m.ready !== false,
      isDefault: !!m.default,
      source: m.sources?.[0] ?? null,
      checkedOn: m.checked_on ?? null,
    });
  }
  return out;
}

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

export interface Filters {
  where: 'all' | 'cloud' | 'local';
  vision: boolean;
  tools: boolean;
  reasoning: boolean;
}
export const NO_FILTERS: Filters = { where: 'all', vision: false, tools: false, reasoning: false };

/** Search and the chips. An ability filter keeps only rows the catalog says have it (unknown is not yes). */
export function filterRows(rows: PickerRow[], query: string, f: Filters): PickerRow[] {
  const q = query.trim().toLowerCase();
  return rows.filter(
    (r) =>
      (!q || `${r.name} ${r.modelId} ${r.group} ${r.line}`.toLowerCase().includes(q)) &&
      (f.where === 'all' || r.where === f.where) &&
      (!f.vision || r.abilities.vision === true) &&
      (!f.tools || r.abilities.tools === true) &&
      (!f.reasoning || r.abilities.reasoning === true),
  );
}

/** Groups in first-seen order, "On this machine" last. */
export function groupRows(rows: PickerRow[]): Array<{ name: string; rows: PickerRow[] }> {
  const groups = new Map<string, PickerRow[]>();
  for (const r of rows) groups.set(r.group, [...(groups.get(r.group) ?? []), r]);
  return [...groups.entries()].map(([name, list]) => ({ name, rows: list })).sort((a, b) => Number(a.name === LOCAL_GROUP) - Number(b.name === LOCAL_GROUP));
}

/** The row a bot's preferred_model (and pinned account) points at, if it's offered. */
export function rowFor(rows: PickerRow[], value: string, profileId?: string | null): PickerRow | undefined {
  const pick = parsePick(value);
  if (!pick.family || pick.family === 'auto' || !pick.model) return undefined;
  const same = rows.filter((r) => r.family === pick.family && r.modelId === pick.model);
  return same.find((r) => !r.accountId || r.accountId === profileId) ?? same[0];
}

// ---------- formatting: a null is a blank cell, never a guess ----------

const money = (n: number) => `$${n < 1 && n > 0 ? n.toFixed(2).replace(/0$/, '') : Number.isInteger(n) ? n : n.toFixed(2).replace(/0$/, '')}`;

export function priceCell(r: Pick<PickerRow, 'priceIn' | 'priceOut' | 'basis' | 'where'>): string {
  if (r.basis === 'local' || (r.where === 'local' && r.priceIn === 0 && r.priceOut === 0)) return 'Free';
  if (r.priceIn === null || r.priceOut === null) return '';
  return `${money(r.priceIn)} / ${money(r.priceOut)}`;
}

export function tokensShort(n: number | null): string {
  if (n === null || n <= 0) return '';
  if (n >= 1_000_000) return `${+(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1000) return `${Math.round(n / 1000)}k`;
  return String(n);
}

/** D12/M3: measured on this server; the server sends null under 5 runs, so this stays blank then. */
export const speedCell = (n: number | null) => (n === null || n <= 0 ? '' : `${Math.round(n)} tok/s`);
export const speedDetail = (n: number | null) => (n === null || n <= 0 ? '' : `${Math.round(n)} tok/s on this server`);

/** "about 2,500 pages" at roughly 400 tokens a page. */
export const contextPages = (n: number | null) => (n === null || n <= 0 ? '' : `about ${(Math.round(n / 400 / 100) * 100 || Math.round(n / 400)).toLocaleString('en-US')} pages`);

/** Where a catalog fact came from, as a short host: "anthropic.com". */
export function sourceHost(url: string | null): string {
  if (!url) return '';
  try {
    return new URL(url).hostname.replace(/^(www|docs|platform)\./, '');
  } catch {
    return '';
  }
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
