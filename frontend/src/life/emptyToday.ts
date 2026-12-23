// kwant Life, Today with nothing on it (life-today-small-fixes): what kwant is really watching, and whom to greet.
// Only a page with nothing to show asks for this, so a normal Today makes no extra call.

import { onboardingSource } from './onboarding';
import { lifeSettingsSource, type LifeSource } from './settings';
import type { LifeToday } from './types';

export interface EmptyFacts {
  name: string | null;
  /** `none`: nothing is connected. `unknown`: the answer didn't come, so the page claims neither. */
  connected: 'some' | 'none' | 'unknown';
  /** The connected apps kwant can read right now, as a sentence names them ("your calendar", "Gmail"). */
  watching: string[];
}

const TODOIST = 'Todoist';
/** Source kinds kwant looks at again and again. A contacts file or typed people aren't watched. */
const WATCHED: Record<string, string> = {
  composio_calendar: 'your calendar',
  composio_outlook_calendar: 'your calendar',
  ics: 'your calendar',
  composio_gmail: 'Gmail',
  composio_outlook_mail: 'Outlook',
  mailbox: 'your mailbox',
  composio_notion: 'Notion',
  notion_token: 'Notion',
};
const ORDER = ['your calendar', 'Gmail', 'Outlook', 'your mailbox', 'Notion', TODOIST];

const nameOf = (s: LifeSource): string | undefined => (s.kind === 'ics' && s.label === TODOIST ? TODOIST : WATCHED[s.kind]);

/** An app like this isn't looked at now: its sign-in ran out, it didn't answer, or its reads are used up for now. */
const NOT_READ = ['reconnect', 'error', 'waiting'];

/** The server lists every app that was ever connected; only the ones kwant can read now are watched. */
export function watchedApps(sources: LifeSource[]): Pick<EmptyFacts, 'connected' | 'watching'> {
  const apps = sources.filter((s) => s.enabled !== false && nameOf(s));
  const names = new Set(apps.filter((s) => !NOT_READ.includes(s.last_status ?? '')).map(nameOf));
  return { connected: apps.length ? 'some' : 'none', watching: ORDER.filter((n) => names.has(n)) };
}

const list = (names: string[]) => (names.length < 2 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`);

/** The two sentences of an empty Today. `tells`: the text box is there. `resuming`: the Finish later chip already invites the apps. */
export function emptyWords(f: EmptyFacts, { tells, resuming = false }: { tells: boolean; resuming?: boolean }): { head: string; line: string } {
  const hi = f.name ? `Hi ${f.name}.` : 'Hi.';
  const comma = f.name ? `, ${f.name}` : '';
  if (f.connected === 'some' && !f.watching.length) {
    return { head: `${hi} What’s coming up?`, line: ['I can’t read your apps right now. You can check them in Life settings.', tells ? 'Or tell me one thing.' : ''].filter(Boolean).join(' ') };
  }
  if (f.connected !== 'none') {
    const watch = f.watching.length ? `I’m watching ${list(f.watching)}.` : '';
    const tell = !tells ? '' : watch ? 'Tell me one thing if it’s not there.' : 'Tell me one thing that’s coming up.';
    return { head: `Nothing needs you${comma}`, line: [watch, tell].filter(Boolean).join(' ') };
  }
  if (!tells) return { head: `${hi} Nothing coming up yet.`, line: resuming ? '' : 'Connect your calendar and I’ll show you what’s coming up.' };
  return { head: `${hi} What’s coming up?`, line: resuming ? 'Tell me one thing that’s coming up.' : 'Tell me one thing, or connect your calendar.' };
}

export async function readEmptyFacts(space: string, today: LifeToday): Promise<EmptyFacts> {
  const told = (today.hello.name ?? '').trim();
  const [name, apps] = await Promise.all([
    told ||
      onboardingSource.about(space).then(
        (facts) => {
          const v = facts.find((x) => x.key === 'name')?.value;
          return typeof v === 'string' ? v.trim() : '';
        },
        () => '',
      ),
    // A new person has no sources at all: the server says so itself.
    today.hello.first_time
      ? watchedApps([])
      : lifeSettingsSource.sources(space).then(watchedApps, () => ({ connected: 'unknown' as const, watching: [] })),
  ]);
  return { name: name || null, ...apps };
}
