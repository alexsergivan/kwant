// new-look-pickers (F): the big model picker (mockups/2 model-picker-*, screens-2.md row 2, D9, D12, D13, M3).
// Opened from the composer's Model chip. "Auto" on top, then one group per provider and "On this machine".
// Every fact is the catalog's (modelCatalog.ts); a blank cell means kwant has no data and never guesses.
// Picking does what ModelPicker does: the bot's preferred_model (and, for Custom API, its account).
import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { AlertTriangle, Brain, Check, Cloud, Eye, Laptop, Search, Sparkles, Wrench, X } from 'lucide-react';
import { useEscapeLayer } from '../escape';
import { useFocusAfterRender } from '../focusAfterRender';
import type { Profile } from '../profiles';
import { Button } from './Button';
import { SettingsLink } from './SettingsLink';
import {
  NO_FILTERS,
  catalogFor,
  rowsFromCatalog,
  contextPages,
  filterRows,
  groupRows,
  noKeyLine,
  offeredRows,
  priceCell,
  rowFor,
  sourceHost,
  speedCell,
  speedDetail,
  tokensShort,
  type Catalog,
  type Filters,
  type PickerRow,
} from '../modelCatalog';

export interface BigModelPickerProps {
  open: boolean;
  /** The bot whose model this sets. */
  botName: string;
  /** Its preferred_model now ("auto", "claude/opus"…) and pinned account. */
  value: string;
  profileId?: string | null;
  /** null while loading. */
  rows: PickerRow[] | null;
  /** false: the server has no catalog, so every column is blank. */
  hasCatalog: boolean;
  phone: boolean;
  /** The same change ModelPicker makes: the new preferred_model, and the account for a Custom API pick. */
  onPick: (value: string, accountId?: string) => void;
  /** Opens Settings › Apps & accounts, at the account whose key is missing. */
  onOpenAccounts?: (accountId?: string) => void;
  onClose: () => void;
}

const AUTO_KEY = 'auto';

/**
 * The same words and look as the line in a bot's settings (ModelPicker), then the way to where the key goes: beside it
 * when there is room, else under its words. On touch the link is 44 px tall and takes 28 px of the list's room.
 */
const NoKey: React.FC<{ row: PickerRow; id?: string; onOpenSettings?: () => void }> = ({ row, id, onOpenSettings }) => (
  <div className="flex flex-wrap items-center gap-x-1.5 pl-[calc(12px+0.375rem)] text-meta">
    <p id={id} className="-ml-[calc(12px+0.375rem)] flex items-start gap-1.5 min-w-0 text-warn [overflow-wrap:anywhere]" data-name="model-no-key">
      <AlertTriangle size={12} className="mt-px shrink-0" aria-hidden="true" />
      {noKeyLine(row.noKey ?? '', row.name)}
    </p>
    <SettingsLink onOpenSettings={onOpenSettings} className="[@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:-my-2" />
  </div>
);

const Ability: React.FC<{ on: boolean | null; icon: React.ReactNode; label: string }> = ({ on, icon, label }) =>
  on ? (
    <span className="text-muted" title={label} aria-label={label} role="img">
      {icon}
    </span>
  ) : null;

const abilityIcons = (r: PickerRow) => (
  <span className="inline-flex items-center gap-1.5 shrink-0">
    <Ability on={r.abilities.vision} icon={<Eye size={13} aria-hidden="true" />} label="Sees images" />
    <Ability on={r.abilities.tools} icon={<Wrench size={13} aria-hidden="true" />} label="Uses tools" />
    <Ability on={r.abilities.reasoning} icon={<Brain size={13} aria-hidden="true" />} label="Thinks step by step" />
  </span>
);

const WhereCell: React.FC<{ where: PickerRow['where'] }> = ({ where }) =>
  where ? (
    <span className="inline-flex items-center gap-1.5 text-meta text-ink2">
      {where === 'local' ? <Laptop size={13} aria-hidden="true" /> : <Cloud size={13} aria-hidden="true" />}
      {where === 'local' ? 'Local' : 'Cloud'}
    </span>
  ) : null;

const FILTER_CHIPS: Array<{ key: keyof Omit<Filters, 'where'>; label: string; icon: React.ReactNode }> = [
  { key: 'vision', label: 'Sees images', icon: <Eye size={13} aria-hidden="true" /> },
  { key: 'tools', label: 'Uses tools', icon: <Wrench size={13} aria-hidden="true" /> },
  { key: 'reasoning', label: 'Thinks step by step', icon: <Brain size={13} aria-hidden="true" /> },
];

export const BigModelPicker: React.FC<BigModelPickerProps> = ({ open, botName, value, profileId, rows, hasCatalog, phone, onPick, onOpenAccounts, onClose }) => {
  const rootRef = useRef<HTMLDivElement>(null);
  const whyId = useId();
  const searchRef = useRef<HTMLInputElement>(null);
  const focusAfter = useFocusAfterRender();
  const [query, setQuery] = useState('');
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  const current = useMemo(() => (rows ? rowFor(rows, value, profileId) : undefined), [rows, value, profileId]);
  const [picked, setPickedState] = useState<string>(AUTO_KEY);
  // Until the person picks, the selection follows the bot's model, so rows that arrive after opening (the catalog
  // loads lazily, the fallback shows first) still select the current model.
  const touched = useRef(false);
  const setPicked = (key: string) => {
    touched.current = true;
    setPickedState(key);
  };
  useEscapeLayer(rootRef, open, onClose, { modal: true });

  useEffect(() => {
    if (!open) return;
    touched.current = false;
    setQuery('');
    setFilters(NO_FILTERS);
    focusAfter(() => searchRef.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
  const currentKey = value === 'auto' || !current ? AUTO_KEY : current.key;
  useEffect(() => {
    if (open && !touched.current) setPickedState(currentKey);
  }, [open, currentKey]);

  if (!open) return null;

  const shown = rows ? filterRows(rows, query, filters) : [];
  const groups = groupRows(shown);
  const sel = picked === AUTO_KEY ? null : rows?.find((r) => r.key === picked) ?? null;
  const selName = sel ? sel.name : 'Auto';
  const unchanged = picked === AUTO_KEY ? value === 'auto' : sel?.key === current?.key && value !== 'auto';
  const currentName = value === 'auto' ? 'Auto' : current?.name ?? value;
  const use = () => {
    if (picked === AUTO_KEY) onPick('auto');
    else if (sel) onPick(sel.value, sel.accountId);
    onClose();
  };
  // Settings opens over the chat, so what is typed there stays; the picker steps aside for it.
  const openAccounts = onOpenAccounts && (() => {
    onOpenAccounts(sel?.accountId);
    onClose();
  });
  const toggle = (k: keyof Omit<Filters, 'where'>) => setFilters((f) => ({ ...f, [k]: !f[k] }));
  const rowClass = (on: boolean) =>
    `w-full text-left grid items-center gap-3 rounded-xl px-3 py-2 border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${
      on ? 'bg-accent-tint border-accent' : 'border-transparent hover:bg-ink/[0.05]'
    } ${phone ? 'grid-cols-[1fr_auto]' : 'grid-cols-[minmax(0,1fr)_7rem_4.5rem_6.5rem_5rem]'}`;

  const detail = sel && (
    <div className="space-y-3" data-name="model-detail">
      <div>
        <p className="text-title font-semibold text-ink flex items-center gap-2">
          {sel.where === 'local' ? <Laptop size={16} aria-hidden="true" /> : <Cloud size={16} aria-hidden="true" />}
          {sel.name}
        </p>
        <p className="text-meta text-muted">{[sel.group, sel.where === 'local' ? 'local' : sel.where === 'cloud' ? 'cloud' : ''].filter(Boolean).join(' · ')}</p>
      </div>
      {sel.noKey && <NoKey row={sel} onOpenSettings={openAccounts} />}
      {(sel.abilities.vision || sel.abilities.tools || sel.abilities.reasoning) && (
        <div className="flex flex-wrap gap-1.5">
          {FILTER_CHIPS.filter((c) => sel.abilities[c.key]).map((c) => (
            <span key={c.key} className="kw-chip">
              {c.icon}
              {c.label}
            </span>
          ))}
        </div>
      )}
      <dl className="divide-y divide-hairline text-ui">
        {[
          ['Context', sel.context ? [`${tokensShort(sel.context)} tokens`, contextPages(sel.context)].join(' · ') : ''],
          ['Longest reply', sel.maxOutput ? `${tokensShort(sel.maxOutput)} tokens` : ''],
          [
            sel.viaCli ? 'API price' : 'Price',
            priceCell(sel) === 'Free' ? 'Free' : sel.priceIn !== null && sel.priceOut !== null ? `${priceCell(sel).replace(' / ', ' in · ')} out per 1M tokens` : '',
          ],
          ['Speed', speedDetail(sel.speed)],
        ].map(([k, v]) => (
          <div key={k} className="py-2">
            <dt className="text-meta text-muted">{k}</dt>
            <dd className="text-ink">{v || <span className="text-muted">No data</span>}</dd>
          </div>
        ))}
      </dl>
      {sel.source && (
        <p className="text-meta text-muted">
          From {sourceHost(sel.source)}
          {sel.checkedOn ? `, checked ${sel.checkedOn}` : ''}.
        </p>
      )}
    </div>
  );

  // The list always keeps room for a model: with a long line under it on a very low screen, the whole picker scrolls.
  return createPortal(
    <div className={`fixed inset-0 z-50 flex ${phone ? 'items-end' : 'items-center justify-center p-6'}`}>
      <div className="absolute inset-0 bg-canvas/70" aria-hidden="true" onClick={onClose} />
      <div
        ref={rootRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="kw-model-picker-title"
        tabIndex={-1}
        data-name="big-model-picker"
        className={`relative flex flex-col overflow-y-auto bg-overlay border border-hairline shadow-raised text-ink ${
          phone ? 'w-full h-[92dvh] rounded-t-2xl' : 'w-full max-w-5xl max-h-[min(52rem,calc(100dvh-3rem))] rounded-2xl'
        }`}
      >
        <header className="flex items-start gap-3 px-5 pt-4 pb-3">
          <div className="min-w-0 flex-1">
            <h2 id="kw-model-picker-title" className="text-title font-semibold">
              Choose a model
            </h2>
            <p className="text-meta text-muted truncate">
              For {botName}. Now {currentName}.
            </p>
          </div>
          <Button icon aria-label="Close" onClick={onClose} className={phone ? 'kws-hit' : ''}>
            <X size={18} aria-hidden="true" />
          </Button>
        </header>

        <div className="px-5 pb-3 flex flex-wrap items-center gap-2">
          <label className="relative flex-1 min-w-[12rem]">
            <span className="sr-only">Find a model or provider</span>
            <Search size={15} className="absolute left-3 top-1/2 -translate-y-1/2 text-muted" aria-hidden="true" />
            <input
              ref={searchRef}
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Find a model or provider"
              className="w-full h-9 rounded-xl bg-sunken border border-control-edge pl-9 pr-3 text-ui text-ink placeholder:text-muted focus:outline focus:outline-2 focus:outline-focus"
            />
          </label>
          {/* Phone (Mira 3): the where-radios and ability chips share one row that scrolls sideways. */}
          <div className={phone ? 'w-full flex flex-nowrap items-center gap-2 overflow-x-auto py-1' : 'contents'} data-picker-filters="">
          <div role="radiogroup" aria-label="Where it runs" className="flex shrink-0 rounded-xl bg-sunken p-0.5">
            {(['all', 'cloud', 'local'] as const).map((w) => (
              <button
                key={w}
                type="button"
                role="radio"
                aria-checked={filters.where === w}
                onClick={() => setFilters((f) => ({ ...f, where: w }))}
                className={`${phone ? 'kws-hit ' : ''}h-8 px-3 rounded-lg text-meta inline-flex items-center gap-1.5 focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${
                  filters.where === w ? 'bg-raised text-ink' : 'text-muted hover:text-ink'
                }`}
              >
                {w === 'cloud' && <Cloud size={13} aria-hidden="true" />}
                {w === 'local' && <Laptop size={13} aria-hidden="true" />}
                {w === 'all' ? 'All' : w === 'cloud' ? 'Cloud' : 'Local'}
              </button>
            ))}
          </div>
          {hasCatalog &&
            FILTER_CHIPS.map((c) => (
              <button
                key={c.key}
                type="button"
                aria-pressed={filters[c.key]}
                onClick={() => toggle(c.key)}
                className={`kw-chip shrink-0 cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${phone ? 'kws-hit h-8' : ''} ${filters[c.key] ? 'kw-chip-accent' : ''}`}
              >
                {c.icon}
                {c.label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex-1 min-h-[4.5rem] flex border-t border-hairline">
          <div className="flex-1 min-w-0 overflow-y-auto px-3 py-2" data-name="model-list">
            {!phone && (
              <div className="grid grid-cols-[minmax(0,1fr)_7rem_4.5rem_6.5rem_5rem] gap-3 px-3 py-1.5 text-meta text-muted" aria-hidden="true">
                <span>Model</span>
                <span>Price in / out</span>
                <span>Context</span>
                <span>Speed</span>
                <span>Where</span>
              </div>
            )}
            <div role="radiogroup" aria-label="Models">
              <button type="button" role="radio" aria-checked={picked === AUTO_KEY} onClick={() => setPicked(AUTO_KEY)} onDoubleClick={use} className={rowClass(picked === AUTO_KEY)}>
                <span className="flex items-center gap-3 min-w-0">
                  <Sparkles size={16} className="text-accent-ink shrink-0" aria-hidden="true" />
                  <span className="min-w-0">
                    <span className="block text-ui text-ink">Auto</span>
                    <span className="block text-meta text-muted truncate">kwant picks per task</span>
                  </span>
                </span>
              </button>
              {rows === null && <p className="px-3 py-4 text-meta text-muted">Loading models…</p>}
              {rows !== null && shown.length === 0 && (
                <p className="px-3 py-4 text-meta text-muted">{rows.length === 0 ? 'No AI can run right now. Settings › Engines sets one up.' : 'No model matches. Clear the search or the filters.'}</p>
              )}
              {groups.map((g) => (
                <div key={g.name} role="group" aria-label={g.name}>
                  <p className="flex items-center gap-2 px-3 pt-3 pb-1 text-ui text-ink2" aria-hidden="true">
                    {g.rows[0]?.where === 'local' ? <Laptop size={14} /> : <Cloud size={14} />}
                    {g.name}
                    <span className="text-meta text-muted">{g.rows.length}</span>
                  </p>
                  {g.rows.map((r) => {
                    const on = picked === r.key;
                    const facts = [priceCell(r), tokensShort(r.context), speedCell(r.speed)].filter(Boolean).join(' · ');
                    return (
                      <button
                        key={r.key}
                        type="button"
                        role="radio"
                        aria-checked={on}
                        aria-describedby={on && r.noKey ? whyId : undefined}
                        aria-label={`${r.name}, ${r.line}${facts ? `, ${facts}` : ''}${r.ready ? '' : ", can't run now"}`}
                        onClick={() => setPicked(r.key)}
                        onDoubleClick={() => {
                          setPicked(r.key);
                          onPick(r.value, r.accountId);
                          onClose();
                        }}
                        className={rowClass(on)}
                        data-model-row={r.key}
                      >
                        <span className="min-w-0">
                          <span className="flex items-center gap-2 min-w-0">
                            <span className="text-ui text-ink truncate">{r.name}</span>
                            {abilityIcons(r)}
                          </span>
                          <span className="block text-meta text-muted truncate">
                            {/* First, so a narrow column cuts off the rest and not this. */}
                            {r.ready ? '' : "Can't run now · "}
                            {r.line}
                            {phone && facts ? ` · ${facts}` : ''}
                          </span>
                        </span>
                        {phone ? (
                          <span className="flex items-center gap-2 shrink-0">
                            <WhereCell where={r.where} />
                            {on && <Check size={16} className="text-accent-ink" aria-hidden="true" />}
                          </span>
                        ) : (
                          <>
                            <span className="text-ui text-ink2 tabular-nums">{priceCell(r)}</span>
                            <span className="text-ui text-ink2 tabular-nums">{tokensShort(r.context)}</span>
                            <span className="text-ui text-ink2 tabular-nums">{speedCell(r.speed)}</span>
                            <WhereCell where={r.where} />
                          </>
                        )}
                      </button>
                    );
                  })}
                </div>
              ))}
            </div>
          </div>
          {!phone && (
            <aside className="hidden lg:block w-80 shrink-0 border-l border-hairline overflow-y-auto p-5" aria-label="About the picked model">
              {detail ?? (
                <div className="space-y-2">
                  <p className="text-title font-semibold text-ink flex items-center gap-2">
                    <Sparkles size={16} className="text-accent-ink" aria-hidden="true" />
                    Auto
                  </p>
                  <p className="text-ui text-ink2 leading-relaxed">kwant picks a model for each task from the ones that can run here.</p>
                </div>
              )}
            </aside>
          )}
        </div>

        {/* A phone, and a window too narrow for the details beside the list, reads it here. Always the row's description. */}
        {sel?.noKey && (
          <div className={`px-5 py-3 border-t border-hairline ${phone ? '' : 'lg:hidden'}`}>
            <NoKey row={sel} id={whyId} onOpenSettings={openAccounts} />
          </div>
        )}

        <footer className="flex flex-wrap items-center gap-3 px-5 py-3 border-t border-hairline">
          <p className="flex-1 min-w-[14rem] text-meta text-muted">
            {hasCatalog
              ? phone
                ? 'Per 1M tokens, in / out. Blank means no data.'
                : 'Prices in US dollars per 1M tokens. A blank cell means there is no data for that model; nothing is guessed. Speed is measured on this server.'
              : 'This server has no model facts yet, so prices, context and speed stay blank rather than guessed.'}
          </p>
          {!phone && <Button onClick={onClose}>Cancel</Button>}
          <Button variant="primary" onClick={use} disabled={unchanged} className={phone ? 'flex-1 max-w-full' : 'max-w-full'}>
            <span className="truncate">{unchanged ? `Using ${selName}` : `Use ${selName}`}</span>
          </Button>
        </footer>
      </div>
    </div>,
    document.body,
  );
};

export type ModelPickerPanelProps = Omit<BigModelPickerProps, 'rows' | 'hasCatalog'> & {
  /** Rows from /api/engines, shown when the server has no catalog. */
  fallbackRows: PickerRow[] | null;
  /** The space whose catalog this is: the read is shared with the chip, the bar and Settings (modelPick.ts). */
  spaceId?: string | null;
  /** The space's accounts: one without its key offers no models. */
  profiles?: Profile[];
};

/**
 * What ChatView lazy-loads on the first open (ui-perf budget). The catalog is the space's shared read (catalogFor):
 * usually done already, since the chat starts it once idle; the engine rows (every fact blank) when there is none.
 */
export const ModelPickerPanel: React.FC<ModelPickerPanelProps> = ({ fallbackRows, spaceId, profiles, ...props }) => {
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [tried, setTried] = useState(false);
  const asked = useRef(false);
  useEffect(() => {
    if (!props.open || asked.current) return;
    asked.current = true;
    catalogFor(spaceId).then((c) => {
      setCatalog(c);
      setTried(true);
    });
  }, [props.open, spaceId]);
  const catalogRows = useMemo(() => (catalog ? rowsFromCatalog(catalog) : null), [catalog]);
  const known = catalogRows ?? (tried ? fallbackRows : null);
  const rows = useMemo(() => known && offeredRows(known, profiles, props.value, props.profileId, !catalogRows), [known, catalogRows, profiles, props.value, props.profileId]);
  return <BigModelPicker {...props} rows={rows} hasCatalog={!!catalog} />;
};
