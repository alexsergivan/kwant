import { useEffect, useState } from 'react';
import { Palette } from 'lucide-react';
import {
  Appearance,
  AppearanceEnv,
  TEXT_SIZES,
  TEXT_SIZE_HINT,
  TEXT_SIZE_LABEL,
  ThemeChoice,
  currentEnv,
  lightReady,
  onAppearance,
  readAppearance,
  saveAppearance,
  themeNowLine,
} from '../appearance';
import { APP_LANGS, readLang, saveLang } from '../language';

// Settings › All spaces › Appearance (new-look-foundation, plan.md D1/D2/D7). Every control saves at once, on this
// device only. Native radios, so arrow keys move inside a group and Tab leaves it.
// new-look-calm-pass (A2), Mira's S1-S4: a "Right now" line under Theme, Small / Default / Large, the six rows in one
// card with dividers, and switches that show what the system already does.

const SYSTEM_DOES_IT = 'Your system already does this.';

function Segmented<T extends string | number>({
  name,
  label,
  hint,
  value,
  options,
  onPick,
  repick = false,
}: {
  name: string;
  label: string;
  hint?: string | null;
  value: T;
  options: Array<{ value: T; label: string }>;
  onPick: (v: T) => void;
  /** Also call onPick when the already-checked option is clicked (a radio fires no change then). Theme only. */
  repick?: boolean;
}) {
  return (
    <div className="flex flex-wrap items-center gap-3 p-3" data-setting-row>
      <span className="basis-full sm:basis-auto sm:flex-1 sm:min-w-[8rem]">
        <span id={`${name}-label`} className="block text-ui font-medium text-ink">
          {label}
        </span>
        {hint && (
          <span id={`${name}-hint`} className="block text-meta text-muted" data-setting-hint>
            {hint}
          </span>
        )}
      </span>
      <div
        role="radiogroup"
        aria-labelledby={`${name}-label`}
        aria-describedby={hint ? `${name}-hint` : undefined}
        className="inline-flex rounded-lg bg-sunken p-0.5 border border-hairline"
      >
        {options.map((o) => {
          const on = o.value === value;
          return (
            <label
              key={String(o.value)}
              className={`relative cursor-pointer select-none inline-flex items-center min-h-11 sm:min-h-0 rounded-md px-3 py-1 text-ui transition-colors has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-focus ${
                on ? 'bg-overlay text-ink font-medium ring-1 ring-hairline-strong shadow-card' : 'text-muted hover:text-ink'
              }`}
            >
              <input
                type="radio"
                name={name}
                className="sr-only"
                checked={on}
                onChange={() => onPick(o.value)}
                onClick={repick && on ? () => onPick(o.value) : undefined}
              />
              {o.label}
            </label>
          );
        })}
      </div>
    </div>
  );
}

function Toggle({ id, label, hint, on, onFlip, bySystem = false }: { id: string; label: string; hint: string; on: boolean; onFlip: () => void; bySystem?: boolean }) {
  return (
    <div className="flex items-center gap-3 p-3" data-setting-row data-by-system={bySystem ? '' : undefined}>
      <span className="flex-1 min-w-0">
        <span id={`${id}-label`} className="block text-ui font-medium text-ink">
          {label}
        </span>
        <span id={`${id}-hint`} className="block text-meta text-muted">
          {bySystem ? SYSTEM_DOES_IT : hint}
        </span>
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={on}
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-hint`}
        disabled={bySystem}
        onClick={onFlip}
        className={`relative shrink-0 w-9 h-5 rounded-full before:absolute before:-inset-3 before:content-[''] transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus disabled:cursor-not-allowed disabled:opacity-60 ${on ? 'bg-accent' : 'bg-control-edge'}`}
      >
        <span className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform motion-reduce:transition-none ${on ? 'translate-x-4' : ''}`} />
      </button>
    </div>
  );
}

/** The system settings the page reflects, kept fresh while it is open (colour scheme, motion, transparency). */
function useEnv(): AppearanceEnv {
  const [env, setEnv] = useState<AppearanceEnv>(() => currentEnv());
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const again = () => setEnv(currentEnv());
    const off = onAppearance(again);
    const qs = ['(prefers-color-scheme: light)', '(prefers-reduced-motion: reduce)', '(prefers-reduced-transparency: reduce)'].map((q) => matchMedia(q));
    qs.forEach((m) => m.addEventListener?.('change', again));
    return () => {
      off();
      qs.forEach((m) => m.removeEventListener?.('change', again));
    };
  }, []);
  return env;
}

export function AppearanceSettings({ legendClass, topClass = '' }: { legendClass: string; topClass?: string }) {
  const [a, setA] = useState<Appearance>(() => readAppearance());
  useEffect(() => onAppearance(setA), []);
  const env = useEnv();
  const set = (patch: Partial<Appearance>) => saveAppearance({ ...a, ...patch });
  // theme-repick-ends-override: a Theme pick always ends this tab's ?theme= override, even of the theme already saved.
  const pickTheme = (v: ThemeChoice) => saveAppearance({ ...a, theme: v }, { themePicked: true });
  const canLight = lightReady();
  const themes: Array<{ value: ThemeChoice; label: string }> = canLight
    ? [
        { value: 'system', label: 'System' },
        { value: 'light', label: 'Light' },
        { value: 'dark', label: 'Dark' },
      ]
    : [
        { value: 'system', label: 'System' },
        { value: 'dark', label: 'Dark' },
      ];
  // A saved Light while Light is hidden reads as System (it resolves to dark either way).
  const theme: ThemeChoice = !canLight && a.theme === 'light' ? 'system' : a.theme;
  const themeHint = canLight ? themeNowLine(a, { ...env, lightReady: canLight }) : 'Light is on its way. Until then System stays dark.';

  return (
    <fieldset className={`space-y-3 ${topClass}`} data-settings-section data-appearance>
      <legend className={legendClass}>
        <Palette size={14} className="text-accent-ink" aria-hidden="true" />
        <span>Appearance</span>
      </legend>
      <div className="rounded-xl border border-hairline bg-raised divide-y divide-hairline" data-appearance-card>
        <Segmented
          name="kw-language"
          label="Language"
          hint="Menus, buttons and settings. Bots answer in the language you write in."
          value={readLang()}
          options={APP_LANGS}
          onPick={saveLang}
        />
        <Segmented name="kw-theme" label="Theme" hint={themeHint} value={theme} options={themes} onPick={pickTheme} repick />
        <Segmented
          name="kw-text-size"
          label="Text size"
          hint={TEXT_SIZE_HINT}
          value={a.textSize}
          options={TEXT_SIZES.map((n) => ({ value: n, label: TEXT_SIZE_LABEL[n] }))}
          onPick={(v) => set({ textSize: v })}
        />
        <Toggle
          id="kw-reduce-motion"
          label="Reduce motion"
          hint="Stops slides and bounces. Avatars keep their face."
          on={a.reduceMotion || env.systemReducedMotion}
          bySystem={env.systemReducedMotion}
          onFlip={() => set({ reduceMotion: !a.reduceMotion })}
        />
        <Toggle
          id="kw-blur"
          label="Blur"
          hint="Soft blur behind dialogs and sticky headers. Off makes them solid."
          on={a.blur && !env.systemReducedTransparency}
          bySystem={env.systemReducedTransparency}
          onFlip={() => set({ blur: !a.blur })}
        />
        <Toggle id="kw-shine" label="Shine" hint="Badges you earned catch the light as you move. Off keeps them still." on={a.shine} onFlip={() => set({ shine: !a.shine })} />
        <Toggle
          id="kw-more-detail"
          label="Show more detail"
          hint="Tool calls and commands open in the chat instead of behind Show details."
          on={a.moreDetail}
          onFlip={() => set({ moreDetail: !a.moreDetail })}
        />
      </div>
    </fieldset>
  );
}
