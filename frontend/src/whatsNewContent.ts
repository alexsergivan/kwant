// The bundled "What's new" files and CHANGELOG sections (vite.config.ts builds the virtual module).
import { changelog, entries } from 'virtual:kwant-whatsnew';
import { sortEntries, type WhatsNewEntry } from './whatsNewSheet';

/** Every good entry, newest first. The first is the version the sheet shows after an update. */
export const WHATS_NEW: WhatsNewEntry[] = sortEntries(entries);
export const latestWhatsNew = (): WhatsNewEntry | null => WHATS_NEW[0] ?? null;
export const whatsNewFor = (version: string): WhatsNewEntry | null => WHATS_NEW.find((e) => e.version === version) ?? null;

let notes: Promise<Record<string, string | null>> | null = null;
/** A version's CHANGELOG section. A build keeps them in their own file (a URL here), fetched once, when a sheet first opens. */
export const changelogFor = async (version: string): Promise<string | null> => {
  notes ??=
    typeof changelog === 'string'
      ? fetch(changelog)
          .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
          .catch(() => {
            notes = null; // try again next time; this sheet shows without "All changes"
            return {};
          })
      : Promise.resolve(changelog);
  return (await notes)[version] ?? null;
};
