// The language kwant's screens show: English (as written), Italian or German. Saved on this device.
// The words are swapped in the page as it renders (i18n/translate.ts), so components stay in English
// and a string missing from a dictionary simply shows in English. Bots' replies are never touched.
export type AppLang = 'en' | 'it' | 'de';
export const APP_LANGS: Array<{ value: AppLang; label: string }> = [
  { value: 'en', label: 'English' },
  { value: 'it', label: 'Italiano' },
  { value: 'de', label: 'Deutsch' },
];
const KEY = 'kwnt.language';

export function readLang(): AppLang {
  try {
    const v = localStorage.getItem(KEY);
    return v === 'it' || v === 'de' ? v : 'en';
  } catch {
    return 'en';
  }
}

/** Saves the choice and reloads, so every screen renders once in the new language. */
export function saveLang(lang: AppLang) {
  try {
    localStorage.setItem(KEY, lang);
  } catch {
    // private mode: nothing to keep
  }
  window.location.reload();
}

/** Loads the dictionary for the saved language (its own chunk) and starts translating the page. */
export async function startLanguage() {
  const lang = readLang();
  document.documentElement.lang = lang;
  if (lang === 'en') return;
  const [{ translatePage }, { dictFor }] = await Promise.all([import('./i18n/translate'), import('./i18n/words')]);
  translatePage(document, dictFor(lang));
}
