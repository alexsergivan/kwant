// Slice 1 work transparency (Iris): the Now step's live lines ("Editing checkout/promo.ts", "Running the tests"),
// read from the running turn's activity steps. They use the same safe words as the strip and the working scene
// (workingLabel): a shell step says what it does (plainShellTitle), never the raw command, which can carry a URL's
// query or a token. Plain text only; `code` is drawn mono, never as a link.
import { type ActivityStep, isOpenStep, plainTitle } from '../../activity';
import { plainShellTitle, readableStepTitle } from '../../toolLabel';

export type WorkLiveIcon = 'edit' | 'run' | 'read' | 'web' | 'other';

export interface WorkLiveLine {
  id: string;
  icon: WorkLiveIcon;
  /** The words before the code part, or the whole line when there is none. */
  verb: string;
  /** A file name or a backticked part of the title, drawn mono. */
  code?: string;
}

const FILE_VERB = /^(Editing|Writing|Reading|Creating) (\S.*)$/;

function iconOf(step: ActivityStep, verb: string, shell: boolean): WorkLiveIcon {
  if (shell) return 'run';
  if (/^(Editing|Writing|Creating)\b/.test(verb)) return 'edit';
  if (/^(Reading|Searching files)\b/.test(verb)) return 'read';
  if (/^(Searching the web|Opening|Fetching|Reading the browser)\b/.test(verb)) return 'web';
  return step.tool && /bash|shell|exec/i.test(step.tool) ? 'run' : 'other';
}

/** One step as a live line, or null for a step that says nothing useful (thinking, notes, an empty title). */
export function liveLineOf(step: ActivityStep): WorkLiveLine | null {
  if (step.kind !== 'tool') return null;
  const shell = plainShellTitle(step);
  const text = (shell?.text ?? readableStepTitle(step.title.trim(), step.status)).trim();
  if (!text) return null;
  // "Running `npm test`" style titles: the backticked part is the code. Shell steps never get here with a command.
  const tick = /^([^`]*?)\s*`([^`]+)`\s*$/.exec(text);
  if (tick && !shell) return { id: step.id, icon: iconOf(step, tick[1], false), verb: tick[1], code: tick[2] };
  const file = shell ? null : FILE_VERB.exec(plainTitle(text));
  if (file && !/\s/.test(file[2]) && file[2].length <= 120) return { id: step.id, icon: iconOf(step, file[1], false), verb: file[1], code: file[2] };
  const words = plainTitle(text);
  return { id: step.id, icon: iconOf(step, words, !!shell), verb: words };
}

/**
 * The newest `max` lines of the running turn, oldest first: open steps first, then the most recent finished ones.
 * Null activity or a turn with no tool steps gives [].
 */
export function liveLines(activity: { steps?: readonly ActivityStep[] } | readonly ActivityStep[] | null | undefined, max = 2): WorkLiveLine[] {
  const steps: readonly ActivityStep[] = (Array.isArray(activity) ? activity : (activity as { steps?: readonly ActivityStep[] } | null | undefined)?.steps) ?? [];
  const open = steps.filter(isOpenStep);
  const rest = steps.filter((s) => !isOpenStep(s));
  const picked: WorkLiveLine[] = [];
  for (const s of [...open].reverse().concat([...rest].reverse())) {
    if (picked.length >= max) break;
    const line = liveLineOf(s);
    if (line) picked.push(line);
  }
  // Keep the order they happened in.
  const order = new Map(steps.map((s, i) => [s.id, i]));
  return picked.sort((a, b) => (order.get(a.id) ?? 0) - (order.get(b.id) ?? 0));
}

/** The line as plain words ("Editing parser.rs"), for a Now title made from it when the plan names no current item. */
export function lineText(l: WorkLiveLine): string {
  return l.code ? `${l.verb} ${l.code}` : l.verb;
}
