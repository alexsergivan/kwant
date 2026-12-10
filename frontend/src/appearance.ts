// Settings › All spaces › Appearance (new-look-foundation, plan.md D1, D2, D7). Saved on this device only, under one
// key; index.html's inline script reads the same key before React mounts, so the first paint is already in the right
// theme. resolveAppearance below is the same rule as that script (tests/appearance.test.mjs runs both and compares).
//
// D7: until the light coverage check passes on all 5 core screens, index.html sets data-light-ready="0": the Light
// choice is hidden and System resolves to dark. `?theme=light` (or dark) always works and holds for the tab
// (sessionStorage); `?theme=system` clears it.

export type ThemeChoice = 'system' | 'light' | 'dark';
export type TextSize = 90 | 100 | 115;

export interface Appearance {
  theme: ThemeChoice;
  textSize: TextSize;
  reduceMotion: boolean;
  blur: boolean;
  shine: boolean;
  /** Show tool calls, reasoning and commands in the chat instead of behind "Show details". Stored now; the stream obeys it in PR C. */
  moreDetail: boolean;
}

export interface AppearanceEnv {
  lightReady: boolean;
  systemLight: boolean;
  systemReducedMotion: boolean;
  systemReducedTransparency: boolean;
  /** `?theme=` for this tab, if any. */
  override: 'light' | 'dark' | null;
}

export interface Resolved {
  theme: 'light' | 'dark';
  motion: 'full' | 'reduce';
  blur: 'on' | 'off';
  shine: 'on' | 'off';
  textSize: '90' | '100' | '115';
  detail: 'less' | 'more';
}

export const APPEARANCE_KEY = 'kwant:appearance';
export const THEME_OVERRIDE_KEY = 'kwant:theme-override';
export const DEFAULT_APPEARANCE: Appearance = { theme: 'system', textSize: 100, reduceMotion: false, blur: true, shine: true, moreDetail: false };
export const TEXT_SIZES: TextSize[] = [90, 100, 115];
/** The browser bar / phone status bar colour per theme: tokens.json canvas. */
export const THEME_COLOR = { dark: '#0c0a1c', light: '#f3f1f9' } as const;

/** Whatever was saved, made safe: unknown or missing fields take the default. */
export function normalizeAppearance(raw: unknown): Appearance {
  const o = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
  const bool = (v: unknown, d: boolean) => (typeof v === 'boolean' ? v : d);
  return {
    theme: o.theme === 'light' || o.theme === 'dark' || o.theme === 'system' ? o.theme : DEFAULT_APPEARANCE.theme,
    textSize: TEXT_SIZES.includes(o.textSize as TextSize) ? (o.textSize as TextSize) : DEFAULT_APPEARANCE.textSize,
    reduceMotion: bool(o.reduceMotion, DEFAULT_APPEARANCE.reduceMotion),
    blur: bool(o.blur, DEFAULT_APPEARANCE.blur),
    shine: bool(o.shine, DEFAULT_APPEARANCE.shine),
    moreDetail: bool(o.moreDetail, DEFAULT_APPEARANCE.moreDetail),
  };
}

/** The one rule (index.html's script does the same before React mounts). */
export function resolveAppearance(a: Appearance, env: AppearanceEnv): Resolved {
  let theme: 'light' | 'dark';
  if (env.override) theme = env.override;
  else if (!env.lightReady) theme = 'dark';
  else if (a.theme === 'system') theme = env.systemLight ? 'light' : 'dark';
  else theme = a.theme;
  return {
    theme,
    motion: a.reduceMotion || env.systemReducedMotion ? 'reduce' : 'full',
    blur: a.blur && !env.systemReducedTransparency ? 'on' : 'off',
    shine: a.shine ? 'on' : 'off',
    textSize: String(a.textSize) as Resolved['textSize'],
    detail: a.moreDetail ? 'more' : 'less',
  };
}

/** S1 (Mira, new-look-foundation design-check): the "Right now" line under Theme. Null while Light isn't ready (the
 *  "Light is on its way" line says it). */
export function themeNowLine(a: Appearance, env: AppearanceEnv): string | null {
  if (!env.lightReady && !env.override) return null;
  const now = resolveAppearance(a, env).theme === 'light' ? 'Light' : 'Dark';
  if (env.override) return `Now ${now}, because this tab's address asks for it.`;
  if (a.theme === 'system') return `Now ${now}, because your computer is set to ${now.toLowerCase()}.`;
  return `Now ${now}, because you picked it.`;
}

/** S2: Text size words; the hint carries the percentages. */
export const TEXT_SIZE_LABEL: Record<TextSize, string> = { 90: 'Small', 100: 'Default', 115: 'Large' };
export const TEXT_SIZE_HINT = 'Small 90%, Default 100%, Large 115%.';

const media = (q: string) => {
  try {
    return typeof matchMedia === 'function' && matchMedia(q).matches;
  } catch {
    return false;
  }
};

export function readAppearance(): Appearance {
  try {
    return normalizeAppearance(JSON.parse(localStorage.getItem(APPEARANCE_KEY) || '{}'));
  } catch {
    return { ...DEFAULT_APPEARANCE };
  }
}

function readOverride(): 'light' | 'dark' | null {
  try {
    const v = sessionStorage.getItem(THEME_OVERRIDE_KEY);
    return v === 'light' || v === 'dark' ? v : null;
  } catch {
    return null;
  }
}

/** Whether Light may be picked: index.html's flag (D7). */
export function lightReady(): boolean {
  return typeof document !== 'undefined' && document.documentElement.dataset.lightReady === '1';
}

export function currentEnv(): AppearanceEnv {
  return {
    lightReady: lightReady(),
    systemLight: media('(prefers-color-scheme: light)'),
    systemReducedMotion: media('(prefers-reduced-motion: reduce)'),
    systemReducedTransparency: media('(prefers-reduced-transparency: reduce)'),
    override: readOverride(),
  };
}

/** Writes the resolved look onto <html> (and the theme-color meta). */
export function applyAppearance(a: Appearance = readAppearance(), env: AppearanceEnv = currentEnv()): Resolved {
  const r = resolveAppearance(a, env);
  if (typeof document === 'undefined') return r;
  const d = document.documentElement;
  d.dataset.theme = r.theme;
  d.dataset.motion = r.motion;
  d.dataset.blur = r.blur;
  d.dataset.shine = r.shine;
  d.dataset.textSize = r.textSize;
  d.dataset.detail = r.detail;
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', THEME_COLOR[r.theme]);
  return r;
}

const listeners = new Set<(a: Appearance) => void>();

export function saveAppearance(next: Appearance, opts: { themePicked?: boolean } = {}): void {
  // Picking a theme ends this tab's ?theme= override (Mira design-check S-1): the pick is what the person sees now.
  // themePicked: the Theme row's pick, even of the theme already saved (theme-repick-ends-override). Other saves (text
  // size, switches) keep the override unless they change the theme.
  if (opts.themePicked || next.theme !== readAppearance().theme) {
    try {
      sessionStorage.removeItem(THEME_OVERRIDE_KEY);
    } catch {
      /* no session storage: nothing to clear */
    }
  }
  try {
    localStorage.setItem(APPEARANCE_KEY, JSON.stringify(next));
  } catch {
    /* private mode: the look still applies for this visit */
  }
  applyAppearance(next);
  listeners.forEach((l) => l(next));
}

export function onAppearance(l: (a: Appearance) => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

let watching = false;
/** Follows the system (colour scheme, reduced motion, reduced transparency) and other tabs' changes. Once, from main.tsx. */
export function watchAppearance(): void {
  if (watching || typeof window === 'undefined') return;
  watching = true;
  const again = () => applyAppearance();
  for (const q of ['(prefers-color-scheme: light)', '(prefers-reduced-motion: reduce)', '(prefers-reduced-transparency: reduce)']) {
    try {
      matchMedia(q).addEventListener('change', again);
    } catch {
      /* old engines */
    }
  }
  window.addEventListener('storage', (e) => {
    if (e.key !== APPEARANCE_KEY) return;
    const a = readAppearance();
    applyAppearance(a);
    listeners.forEach((l) => l(a));
  });
  again();
}
