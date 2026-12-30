// 30e (autonomy/details-no-echo-reasoning/brief.md): a CLI reply saves "Executed via claude CLI · This machine
// [Effort: medium]" as its reasoning (src/drivers/cli.rs executed_via). It repeats Details' "Ran on" row and reads like
// thinking to open when there is none, so Details hides it and keeps only the effort, in words, next to Ran on.
// On kwant Cloud a reply's line is "Model: kwant-ai/everyday [Effort: low]" (src/drivers/api.rs): the same echo, with a
// name that is our own (cloud-hides-the-internal-model-name). It gets the same treatment, there only.
import { aiNameHere } from './hosted';

/** The whole of a CLI run line: one line, nothing before or after. */
const CLI_RUN_LINE = /^Executed via .+ CLI · .+ \[Effort: ([^\]]+)\]$/;
/** The whole of a kwant Cloud run line; without a key it ends in "(Unauthenticated)" and has no effort. */
const CLOUD_RUN_LINE = /^Model: kwant-ai\/\S+ (?:\[Effort: ([^\]]+)\]|\(Unauthenticated\))$/;

/** The run line, matched, when the reasoning is only that line. */
function runLine(reasoning: string | null | undefined): RegExpExecArray | null {
  const text = reasoning?.trim();
  if (!text || text.includes('\n')) return null;
  return CLI_RUN_LINE.exec(text) ?? (aiNameHere() ? CLOUD_RUN_LINE.exec(text) : null);
}

/** The run line's effort when the reasoning is only that line, else null (real reasoning, or more than one line). */
export function cliRunLineEffort(reasoning: string | null | undefined): string | null {
  return runLine(reasoning)?.[1]?.trim() ?? null;
}

/** Whether the reasoning is only the run line, so there is nothing to open. */
export const isCliRunLine = (reasoning: string | null | undefined): boolean => runLine(reasoning) !== null;

/** The effort in plain words for "Ran on": "medium effort". Null when the line didn't carry one. */
export function effortWords(reasoning: string | null | undefined): string | null {
  const effort = cliRunLineEffort(reasoning);
  return effort ? `${effort.toLowerCase()} effort` : null;
}
