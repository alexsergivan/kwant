// Slice 1 work transparency (Iris): the strip's second line and the reply's meta line, from the plan's counts.
// The counts come from workModel's stepCounts (Pixel); nothing here computes a new number, it only puts words round them.

export interface StripPlan {
  /** The Now step's place in the plan, 1-based; 0 when nothing has started (s1-contract.md section 3). */
  step: number;
  total: number;
  /** The next step's text (the bot's words, plain text). */
  next?: string;
}

const lowerFirst = (t: string) => (t && !/^[A-Z]{2}/.test(t) ? t.charAt(0).toLowerCase() + t.slice(1) : t);

/** A plan worth a line: at least one step, and a place inside it (0 = not started yet). */
export function validStripPlan(p: StripPlan | null | undefined): p is StripPlan {
  return !!p && Number.isInteger(p.step) && Number.isInteger(p.total) && p.total > 0 && p.step >= 0 && p.step <= p.total;
}

/**
 * ["Step 4 of 7", "Next: run the checkout tests"]; the second part only when a next step is known. Nothing started
 * yet reads "7 steps planned" instead of "Step 0 of 7" (s1-contract.md section 3).
 */
export function stripPlanParts(p: StripPlan): [string, string | null] {
  const next = p.next?.replace(/\s+/g, ' ').trim();
  const where = p.step === 0 ? plannedLabel(p.total) ?? '' : `Step ${p.step} of ${p.total}`;
  return [where, next ? `Next: ${lowerFirst(next)}` : null];
}

/** "7 steps planned", "1 step planned"; null for no steps. */
export function plannedLabel(count: number): string | null {
  if (!Number.isInteger(count) || count < 1) return null;
  return `${count} ${count === 1 ? 'step' : 'steps'} planned`;
}
