// Slice 1 work transparency (Iris): how many steps a saved reply planned, for its meta line "7 steps planned  See plan".
// Lin's contract v1 (work-transparency/s1-contract.md section 1 and 3): the turn's last plan rides on
// `meta.activity.plan`, and the line's number is its `total` (items not dropped). A plan whose `v` isn't 1 is ignored.
import { parseMetaObject } from '../../questions';

const MAX_ITEMS = 50; // the server stores at most 50 items per scope

export function savedPlanCount(meta: unknown): number {
  const activity = parseMetaObject(meta)?.activity as { plan?: unknown } | undefined;
  const plan = activity && typeof activity === 'object' ? (activity.plan as { v?: unknown; total?: unknown } | undefined) : undefined;
  if (!plan || typeof plan !== 'object' || plan.v !== 1) return 0;
  const total = plan.total;
  return typeof total === 'number' && Number.isInteger(total) && total > 0 && total <= MAX_ITEMS ? total : 0;
}
