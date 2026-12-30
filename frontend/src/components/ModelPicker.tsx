import React, { useId, useSyncExternalStore } from 'react';
import { AlertTriangle, ChevronRight, Loader2 } from 'lucide-react';
import { claudeNeedsSignIn } from '../claudeLogin';
import { SettingsLink } from './SettingsLink';
import { Profile, profilesForEngine, readyCustomAccounts } from '../profiles';
import { catalogRowsOf, customModels, followsNewVersions, isKeyless, noKeyLine, noKeySaid, plainModelName, rowFor, subscribeCatalogRows, type PickerRow } from '../modelPick';
import {
  CustomSource,
  EngineInfo,
  FAMILIES,
  Family,
  FamilyOption,
  encodePick,
  familyLabel,
  familyOptions,
  groupByTier,
  parsePick,
  pickHealth,
  type PickHealth,
  withRefusedKey,
  withoutKeylessAccount,
} from '../engines';

interface ModelPickerProps {
  /** A kwant's preferred_model: "auto", "claude", "claude/sonnet"… */
  value: string;
  onChange: (value: string) => void;
  /** From useEngines; null while loading, [] from a server without engine checks. */
  engines: EngineInfo[] | null;
  /** Opens Settings → Engines. */
  onOpenSettings?: () => void;
  /** Opens Settings at "Sign in with Claude". */
  onSignInClaude?: () => void;
  /** The space's accounts: Custom API models come from each account's own server. */
  profiles?: Profile[];
  /** The bot's pinned account, and how to change it, so a Custom API model picks its account too. */
  profileId?: string | null;
  onPickAccount?: (profileId: string | null) => void;
  /** The space whose catalog names the models, as the Model chip does (settings-model-name-match). */
  spaceId?: string | null;
  /** The id of the line under the selects, for the Account box below to be described by. */
  hintId?: string;
}

/**
 * A model's option: the chip's words for it, then what kind of choice it is in one bracket:
 * "Claude Opus 5.5 (latest, default)", "Grok · grok-4.7-build-fast (default)".
 */
export function modelOptionText(family: Family, m: { id: string; label: string; default: boolean }, catalog: PickerRow[] | null): string {
  const name = plainModelName(family, rowFor(catalog ?? [], encodePick(family, m.id))?.name ?? m.label);
  const notes = [followsNewVersions(m) ? 'latest' : '', m.default ? 'default' : ''].filter(Boolean);
  return notes.length ? `${name} (${notes.join(', ')})` : name;
}

/** A Custom API option's value: the account and the model, so the same model on two servers stays apart. */
const SEP = '\n';

const SELECT =
  'w-full bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 text-meta text-zinc-100 focus:border-sky-500 focus:outline-none transition-colors disabled:opacity-50';

/** Swapped, not added: next to border-zinc-800 the amber one loses, as it comes first in the stylesheet. */
const SELECT_WARN = SELECT.replace('border-zinc-800', 'border-warn/60');

/** What the line under the selects says: the pick's health, or the one thing only the accounts know (`model` null: none chosen). */
type Hint = PickHealth | { kind: 'no_key'; account: Profile; model: string | null };

/**
 * No model chosen, and the bot's account only lacks its key: the Account box is the field to fix, and the line under the
 * selects says so. When Custom API can't run at all, the AI box says it instead.
 */
export function accountNeedsKey(value: string, engines: EngineInfo[] | null, profiles: Profile[] | undefined, profileId: string | null | undefined): boolean {
  const account = value === 'custom' ? profiles?.find((p) => p.id === profileId) : undefined;
  return !!account && !!engines && isKeyless(account) && (engines.length === 0 || readyCustomAccounts(profiles).length > 0);
}

/** One Engine → Model choice used wherever a kwant's model is set. Only engines that can run are offered. */
export const ModelPicker: React.FC<ModelPickerProps> = ({ value, onChange, engines: checked, onOpenSettings, onSignInClaude, profiles, profileId, onPickAccount, spaceId, hintId: givenHintId }) => {
  const id = useId();
  const rowsNow = () => catalogRowsOf(spaceId);
  const catalog = useSyncExternalStore(subscribeCatalogRows, rowsNow, rowsNow);
  const pick = parsePick(value);
  const engines = checked && withRefusedKey(withoutKeylessAccount(checked, profiles), profiles, profileId);
  const customAccounts = readyCustomAccounts(profiles);
  const custom: CustomSource[] = customAccounts.map((p) => ({ name: p.name, models: customModels(p) }));
  // A server without engine checks: offer every family, as before.
  const options: FamilyOption[] =
    engines && engines.length === 0
      ? // An older server has no Custom API.
        FAMILIES.filter((f) => f.id !== 'custom').map((f) => ({ id: f.id, label: f.label, via: [], models: [] }))
      : familyOptions(engines ?? [], custom);
  const checkedHealth: PickHealth = engines && engines.length === 0 ? { kind: 'ok' } : pickHealth(value, engines, custom);
  const family = pick.family;
  const current = family && family !== 'auto' ? options.find((o) => o.id === family) : undefined;
  const staleFamily = family && family !== 'auto' && !current ? family : null;
  const models = current?.models ?? [];
  const staleModel = pick.model && !models.some((m) => m.id === pick.model) ? pick.model : null;

  const pickFamily = (f: string) => onChange(f === 'auto' ? 'auto' : encodePick(f as Family, null));
  const pickModel = (m: string) => family && family !== 'auto' && onChange(encodePick(family, m || null));

  // Custom API: one group per account, and picking a model pins its account as well.
  const byAccount = family === 'custom' && customAccounts.length > 0;
  // Pinned to an account without its key: its model reads as not offered, never as the same one on another account.
  const pinned = profiles?.find((p) => p.id === profileId);
  const owner = byAccount && pick.model && !(pinned && isKeyless(pinned))
    ? customAccounts.find((p) => p.id === profileId && customModels(p).some((m) => m.id === pick.model)) ??
      customAccounts.find((p) => customModels(p).some((m) => m.id === pick.model))
    : undefined;
  // Only the key is missing: say so, not that the model is gone. The pinned account, else the first that lists the model.
  const keyless = family === 'custom' && !owner && (checkedHealth.kind === 'ok' || checkedHealth.kind === 'model_missing')
    ? (pinned ? [pinned] : profilesForEngine(profiles ?? [], 'custom').filter((p) => customModels(p).some((m) => m.id === pick.model))).find(isKeyless)
    : undefined;
  const health: Hint = keyless ? { kind: 'no_key', account: keyless, model: pick.model } : checkedHealth;
  // The name the chat's picker gives this model; the id when nobody names it.
  const pickedName = ((): string => {
    if (!pick.model) return '';
    const listed = rowFor(catalog ?? [], value, profileId ?? keyless?.id)?.name;
    if (listed) return plainModelName(family === 'auto' ? null : family, listed);
    const accounts = family === 'custom' ? [keyless, pinned, ...profilesForEngine(profiles ?? [], 'custom')] : [];
    return accounts.flatMap((p) => (p ? customModels(p) : [])).find((m) => m.id === pick.model)?.label || pick.model;
  })();
  const engineSelect = health.kind === 'engine_unavailable' ? SELECT_WARN : SELECT;
  const modelSelect = health.kind === 'model_missing' || (health.kind === 'no_key' && health.model) ? SELECT_WARN : SELECT;
  // Custom API names the accounts that are ready. Pinned to one that isn't, theirs would read as the bot's own: name none.
  const pinnedElsewhere = pinned?.kind === 'custom_api' && !customAccounts.includes(pinned);
  const optionText = (o: FamilyOption) => (o.via.length && !(o.id === 'custom' && pinnedElsewhere) ? `${o.label} · ${o.via.join(', ')}` : o.label);
  const pickCustom = (v: string) => {
    if (!v) return onChange('custom');
    const [pid, ...rest] = v.split(SEP);
    onChange(encodePick('custom', rest.join(SEP)));
    onPickAccount?.(pid);
  };

  const hintId = givenHintId ?? `${id}-hint`;
  const describedBy = health.kind !== 'ok' ? hintId : undefined;

  return (
    <div className="space-y-1.5">
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
        <div>
          <label htmlFor={`${id}-engine`} className="block text-meta font-medium text-zinc-400 mb-1">
            AI
          </label>
          <select
            id={`${id}-engine`}
            value={family === null ? value : family}
            onChange={(e) => pickFamily(e.target.value)}
            aria-describedby={describedBy}
            aria-invalid={health.kind === 'engine_unavailable' || undefined}
            className={engineSelect}
          >
            <option value="auto">Auto (kwant picks)</option>
            {options.map((o) => (
              <option key={o.id} value={o.id}>
                {optionText(o)}
              </option>
            ))}
            {staleFamily && <option value={staleFamily}>{`${familyLabel(staleFamily)} (can't run now)`}</option>}
            {family === null && <option value={value}>{value}</option>}
          </select>
        </div>

        <div>
          <label htmlFor={`${id}-model`} className="block text-meta font-medium text-zinc-400 mb-1">
            Model
          </label>
          {byAccount ? (
            <select
              id={`${id}-model`}
              value={owner && pick.model ? `${owner.id}${SEP}${pick.model}` : pick.model ?? ''}
              onChange={(e) => pickCustom(e.target.value)}
              aria-describedby={describedBy}
              className={modelSelect}
            >
              <option value="">Each account’s own model</option>
              {customAccounts.map((p) => (
                <optgroup key={p.id} label={p.name}>
                  {customModels(p).map((m) => (
                    <option key={m.id} value={`${p.id}${SEP}${m.id}`}>
                      {`${m.label} · ${p.name}`}
                    </option>
                  ))}
                </optgroup>
              ))}
              {pick.model && !owner && <option value={pick.model}>{`${pickedName} (not offered now)`}</option>}
            </select>
          ) : (
          <select
            id={`${id}-model`}
            value={pick.model ?? ''}
            onChange={(e) => pickModel(e.target.value)}
            disabled={family === 'auto' || family === null}
            aria-describedby={describedBy}
            className={modelSelect}
          >
            <option value="">{family === 'auto' ? 'kwant picks per task' : 'Auto (kwant picks)'}</option>
            {groupByTier(models).map((g) => (
              <optgroup key={g.label} label={g.label}>
                {g.models.map((m) => (
                  <option key={m.id} value={m.id}>
                    {family && family !== 'auto' ? modelOptionText(family, m, catalog) : m.label}
                  </option>
                ))}
              </optgroup>
            ))}
            {staleModel && <option value={staleModel}>{`${pickedName} (not offered now)`}</option>}
          </select>
          )}
        </div>
      </div>

      <PickHint id={hintId} health={health} model={pickedName} onOpenSettings={onOpenSettings} onSignInClaude={claudeNeedsSignIn(engines) ? onSignInClaude : undefined} />
    </div>
  );
};

/** "Sign in with Claude", when that's what fixes it. */
const SignInClaudeLink: React.FC<{ onSignInClaude: () => void }> = ({ onSignInClaude }) => (
  <button type="button" onClick={onSignInClaude} className="inline-flex items-center gap-0.5 font-medium text-sky-300 hover:text-sky-200 underline-offset-2 hover:underline">
    Sign in with Claude <ChevronRight size={11} />
  </button>
);

const PickHint: React.FC<{ id: string; health: Hint; model: string; onOpenSettings?: () => void; onSignInClaude?: () => void }> = ({
  id,
  health,
  model,
  onOpenSettings,
  onSignInClaude,
}) => {
  switch (health.kind) {
    case 'ok':
      return null;
    case 'loading':
      return (
        <p id={id} className="flex items-center gap-1.5 text-meta text-zinc-500" aria-live="polite">
          <Loader2 size={11} className="animate-spin motion-reduce:animate-none" /> Checking which AIs can run…
        </p>
      );
    case 'none_ready':
      return (
        <div id={id} role="status" className="rounded-lg border border-warn/30 bg-warn/5 px-3 py-2 text-meta text-warn space-y-1">
          <p className="flex items-center gap-1.5 font-medium">
            <AlertTriangle size={12} /> No AI can run right now
          </p>
          <p className="text-warn/80">
            {health.reason ? (
              <>
                {health.reason} <OwnLine><SettingsLink onOpenSettings={onOpenSettings} /></OwnLine>
              </>
            ) : onSignInClaude ? (
              <>
                Claude Code is installed but signed out. <OwnLine><SignInClaudeLink onSignInClaude={onSignInClaude} /></OwnLine>
              </>
            ) : (
              <>
                Sign in to a CLI like Claude Code, or add an API key. <OwnLine><SettingsLink onOpenSettings={onOpenSettings} /></OwnLine>
              </>
            )}
          </p>
        </div>
      );
    case 'engine_unavailable':
      return (
        <div id={id} role="status" className="rounded-lg border border-warn/30 bg-warn/5 px-3 py-2 text-meta text-warn space-y-1">
          <p className="flex items-center gap-1.5 font-medium">
            <AlertTriangle size={12} /> {familyLabel(health.family)} can't run right now
          </p>
          <p className="text-warn/80">
            {health.reason ? `${health.reason.replace(/`/g, '').replace(/\.$/, '')}. ` : ''}
            This bot won’t switch to another AI by itself: fix it, or pick another AI.{' '}
            <OwnLine>{health.family === 'claude' && onSignInClaude ? <SignInClaudeLink onSignInClaude={onSignInClaude} /> : <SettingsLink onOpenSettings={onOpenSettings} />}</OwnLine>
          </p>
        </div>
      );
    case 'model_missing':
      return (
        <p id={id} role="status" className="flex items-start gap-1.5 text-meta text-warn">
          <AlertTriangle size={12} className="mt-px shrink-0" />
          {familyLabel(health.family)} no longer offers “{model}”. Pick another model, or Auto.
        </p>
      );
    case 'no_key':
      return (
        <p id={id} role="status" className="flex items-start gap-1.5 text-meta text-warn">
          <AlertTriangle size={12} className="mt-px shrink-0" />
          {health.model ? noKeyLine(noKeySaid(health.account), model) : `${noKeySaid(health.account)}. Add a key, or pick another account.`}
        </p>
      );
    case 'unknown':
      return (
        <p id={id} role="status" className="flex items-start gap-1.5 text-meta text-warn">
          <AlertTriangle size={12} className="mt-px shrink-0" />
          “{health.value}” isn’t a model the app knows. Pick an AI above.
        </p>
      );
  }
};

/** Puts the link after a hint's text on its own line on phones. It's around the button, since touch screens make a
 * button with an icon inline-flex (modern.css). */
const OwnLine: React.FC<{ children: React.ReactNode }> = ({ children }) => <span className="block sm:inline">{children}</span>;
