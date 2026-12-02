// kg6a: plan card metas in the server's shape (docs/bot-actions.md "Plans (kg3a)"), for tests and shots.
// The bakery plan of the kwant-guide design (A.6): 3 bots, 1 team, 2 routines; plus an archive that
// asks on its own card and an OpenAI key that is the person's.

type Step = Record<string, unknown>;

const change = (step: number, target_kind: string, action: string, summary: string, status = 'pending', over: Step = {}): Step => ({
  id: `a${step}`,
  step,
  action,
  target_kind,
  target_id: status === 'pending' ? null : `t${step}`,
  summary,
  status,
  needs_confirmation: false,
  own_card: false,
  can_undo: status === 'applied',
  reason: null,
  ...over,
});

const SIX: Array<[string, string, string]> = [
  ['bot', 'bot_create', "made bot 'Orders', the lead, to sum up tomorrow's orders"],
  ['bot', 'bot_create', "made bot 'Social posts' to draft one post a week"],
  ['bot', 'bot_create', "made bot 'Suppliers' to keep the flour and butter list"],
  ['team', 'team_create', "made team '#bakery': Orders leads, the other two help"],
  ['routine', 'routine_create', "made routine 'Tomorrow's orders', every day 6:00 PM in #bakery"],
  ['routine', 'routine_create', "made routine 'The week's post', Mondays 9:00 AM, a draft for you"],
];

const archive = (status = 'pending'): Step => ({
  ...change(7, 'space', 'space_archive', "archive space 'Bakery test'", status),
  target_id: 's-test',
  needs_confirmation: status === 'pending',
  own_card: true,
  can_undo: false,
});

export const yoursStep = (status: 'yours' | 'done' | 'declined' = 'yours', step = 8): Step => ({
  id: `y${step}`,
  step,
  action: 'yours',
  target_kind: 'person',
  target_id: null,
  summary: 'add an OpenAI key',
  status,
  need: 'key',
  what: 'Add an OpenAI key, so Social posts can draw a picture for each post.',
  why: 'Pip never enters keys. They stay yours.',
  screen_id: 'settings.space.accounts',
  control_id: 'openai_api',
  note: status === 'done' ? 'Done, by you. Nothing for Pip to undo.' : null,
  needs_confirmation: false,
  own_card: false,
  can_undo: false,
  reason: null,
});

const SUMMARY = 'a team for your bakery: 3 bots, 1 team, 2 routines.';

export function planMeta(status: string, steps: Step[], over: Step = {}): Record<string, unknown> {
  const safe = steps.filter((s) => s.action !== 'yours' && !s.own_card);
  return {
    kind: 'bot_plan',
    plan_id: 'p1',
    kwant_id: 'pip',
    summary: SUMMARY,
    status,
    steps,
    done: safe.filter((s) => s.status !== 'pending').length,
    total: safe.length,
    can_apply: status === 'proposed' && safe.some((s) => s.status === 'pending'),
    can_undo: status === 'applied' && safe.some((s) => s.can_undo),
    yours_left: steps.filter((s) => s.action === 'yours' && s.status === 'yours').length,
    created_at: '2026-12-01T05:30:00Z',
    resolved_at: ['undone', 'declined'].includes(status) ? '2026-12-01T05:40:00Z' : null,
    ...over,
  };
}

const six = (status: (i: number) => string, over: (i: number) => Step = () => ({})) => SIX.map(([k, a, s], i) => change(i + 1, k, a, s, status(i), over(i)));

export const planFixtures = {
  proposed: () => planMeta('proposed', six(() => 'pending')),
  /** Setting up 4 of 6: the first 4 applied, the 5th running. */
  applying: () => planMeta('applying', six((i) => (i < 4 ? 'applied' : 'pending'))),
  applied: () => planMeta('applied', six(() => 'applied')),
  /** Suppliers didn't go through: its tool said why. */
  appliedFailed: () =>
    planMeta(
      'applied',
      six(
        (i) => (i === 2 ? 'declined' : 'applied'),
        (i) => (i === 2 ? { can_undo: false, target_id: null, reason: "a bot named 'Suppliers' already exists" } : {}),
      ),
    ),
  /** Apply declined every step (the plan still becomes applied): nothing went through. */
  appliedAllFailed: () =>
    planMeta(
      'applied',
      six(
        () => 'declined',
        (i) => ({ can_undo: false, target_id: null, reason: i < 3 ? 'this space is at its bot limit' : 'it needs the bots above' }),
      ),
    ),
  undone: () => planMeta('undone', six(() => 'undone', () => ({ can_undo: false }))),
  /** The routine run stays: it can never go back. */
  undoneStays: () =>
    planMeta(
      'undone',
      six(
        (i) => (i === 4 ? 'applied' : 'undone'),
        () => ({ can_undo: false }),
      ),
    ),
  declined: () => planMeta('declined', six(() => 'declined')),
  /** The six plus "Archive 'Bakery test'", which asks on its own card. */
  destructive: () =>
    planMeta('proposed', [...six(() => 'pending'), archive()], { summary: "a team for your bakery: 3 bots, 1 team, 2 routines. Then archive your old 'Bakery test' space." }),
  /** Applied, with the OpenAI key still the person's. */
  yoursWaiting: () => planMeta('applied', [...six(() => 'applied'), yoursStep('yours', 7)]),
  yoursDone: () => planMeta('applied', [...six(() => 'applied'), yoursStep('done', 7)]),
};
