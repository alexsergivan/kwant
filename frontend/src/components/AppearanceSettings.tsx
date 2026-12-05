import { useEffect, useState } from 'react';
import { Palette } from 'lucide-react';
import { Appearance, TEXT_SIZES, ThemeChoice, lightReady, onAppearance, readAppearance, saveAppearance } from '../appearance';

// Settings › All spaces › Appearance (new-look-foundation, plan.md D1/D2/D7). Every control saves at once, on this
// device only. Native radios, so arrow keys move inside a group and Tab leaves it.

function Segmented<T extends string | number>({
  name,
  label,
  value,
  options,
  onPick,
}: {
  name: string;
  label: string;
  value: T;
  options: Array<{ value: T; label: string }>;
  onPick: (v: T) => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-3 bg-raised p-3 rounded-xl border border-hairline" data-setting-row>
      <span id={`${name}-label`} className="flex-1 min-w-[8rem] text-sm font-medium text-ink">
        {label}
      </span>
      <div role="radiogroup" aria-labelledby={`${name}-label`} className="inline-flex rounded-lg bg-sunken p-0.5 border border-hairline">
        {options.map((o) => {
          const on = o.value === value;
          return (
            <label
              key={String(o.value)}
              className={`relative cursor-pointer select-none inline-flex items-center min-h-11 sm:min-h-0 rounded-md px-3 py-1 text-sm transition-colors has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-focus ${
                on ? 'bg-overlay text-ink font-medium ring-1 ring-hairline-strong shadow-card' : 'text-muted hover:text-ink'
              }`}
            >
              <input type="radio" name={name} className="sr-only" checked={on} onChange={() => onPick(o.value)} />
              {o.label}
            </label>
          );
        })}
      </div>
    </div>
  );
}

function Toggle({ id, label, hint, on, onFlip }: { id: string; label: string; hint: string; on: boolean; onFlip: () => void }) {
  return (
    <div className="flex items-center gap-3 bg-raised p-3 rounded-xl border border-hairline" data-setting-row>
      <span className="flex-1 min-w-0">
        <span id={`${id}-label`} className="block text-sm font-medium text-ink">
          {label}
        </span>
        <span id={`${id}-hint`} className="block text-xs text-muted">
          {hint}
        </span>
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={on}
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-hint`}
        onClick={onFlip}
        className={`relative shrink-0 w-9 h-5 rounded-full before:absolute before:-inset-3 before:content-[''] transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${on ? 'bg-accent' : 'bg-control-edge'}`}
      >
        <span className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform motion-reduce:transition-none ${on ? 'translate-x-4' : ''}`} />
      </button>
    </div>
  );
}

export function AppearanceSettings({ legendClass, topClass = '' }: { legendClass: string; topClass?: string }) {
  const [a, setA] = useState<Appearance>(() => readAppearance());
  useEffect(() => onAppearance(setA), []);
  const set = (patch: Partial<Appearance>) => saveAppearance({ ...a, ...patch });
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

  return (
    <fieldset className={`space-y-3 ${topClass}`} data-settings-section data-appearance>
      <legend className={legendClass}>
        <Palette size={14} className="text-accent-ink" aria-hidden="true" />
        <span>Appearance</span>
      </legend>
      <Segmented name="kw-theme" label="Theme" value={theme} options={themes} onPick={(v) => set({ theme: v })} />
      {!canLight && (
        <p className="text-xs text-muted px-1" data-light-soon>
          Light is on its way. Until then System stays dark.
        </p>
      )}
      <Segmented
        name="kw-text-size"
        label="Text size"
        value={a.textSize}
        options={TEXT_SIZES.map((n) => ({ value: n, label: `${n}%` }))}
        onPick={(v) => set({ textSize: v })}
      />
      <Toggle id="kw-reduce-motion" label="Reduce motion" hint="Stops slides and bounces. Avatars keep their face." on={a.reduceMotion} onFlip={() => set({ reduceMotion: !a.reduceMotion })} />
      <Toggle id="kw-blur" label="Blur" hint="Soft blur behind dialogs and sticky headers. Off makes them solid." on={a.blur} onFlip={() => set({ blur: !a.blur })} />
      <Toggle id="kw-shine" label="Shine" hint="The moving holo on things you earned. Off keeps a quiet still foil." on={a.shine} onFlip={() => set({ shine: !a.shine })} />
      <Toggle
        id="kw-more-detail"
        label="Show more detail"
        hint="Tool calls and commands open in the chat instead of behind Show details."
        on={a.moreDetail}
        onFlip={() => set({ moreDetail: !a.moreDetail })}
      />
    </fieldset>
  );
}
