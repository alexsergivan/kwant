// steps-path-chip (df6c frontend half, Iris): the words and rules of the composer chip "{Framework} · Lead picks ▾".
// Design: autonomy/frameworks-design/design.md §6. Server half: Juno (`steps_path` on POST /api/chat/send).

import { Framework, TeamFrameworkFields, stepLine, teamFrameworkId } from './frameworks';

/** What the person picked for their next message. `lead` sends nothing: the lead chooses. */
export type StepsPath = 'lead' | 'all' | 'fewer';
export const STEPS_PATHS: StepsPath[] = ['lead', 'all', 'fewer'];

export const STEPS_TITLE = 'Steps for your next message';

const PICK_WORD: Record<StepsPath, string> = { lead: 'Lead picks', all: 'All steps', fewer: 'Fewer steps' };

/** The team's Framework when it has two paths (short_steps non-null and available), else null: no chip. */
export function twoPathFramework(list: Framework[] | null, team: TeamFrameworkFields | null | undefined): Framework | null {
  if (!list || !team) return null;
  const f = list.find((x) => x.id === teamFrameworkId(team));
  return f && f.available && Array.isArray(f.short_steps) && f.short_steps.length > 0 ? f : null;
}

/** "BMad Method · Lead picks" on desktop; "Lead picks" on the phone (design §6). */
export const stepsChipLabel = (frameworkName: string, path: StepsPath, phone: boolean): string =>
  phone ? PICK_WORD[path] : `${frameworkName} · ${PICK_WORD[path]}`;

/** "Steps: Lead picks. BMad Method." */
export const stepsChipAria = (frameworkName: string, path: StepsPath): string => `Steps: ${PICK_WORD[path]}. ${frameworkName}.`;

export interface StepsRow {
  path: StepsPath;
  title: string;
  body: string;
}

/** The three menu rows, in order. */
export function stepsRows(f: Framework, leadName: string | null | undefined): StepsRow[] {
  return [
    { path: 'lead', title: PICK_WORD.lead, body: `${leadName || 'The lead'} chooses by the size of the change and says which in the plan.` },
    { path: 'all', title: PICK_WORD.all, body: `${stepLine(f)}.` },
    { path: 'fewer', title: PICK_WORD.fewer, body: `${stepLine(f, f.short_steps)}. For small fixes.` },
  ];
}

/** What the pick adds to the /api/chat/send body: nothing for Lead picks. */
export const stepsBody = (path: StepsPath | null | undefined): { steps_path?: 'all' | 'fewer' } =>
  path === 'all' || path === 'fewer' ? { steps_path: path } : {};
