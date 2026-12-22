// work-transparency slice 1 (design.md §2-3, Mira; decisions.md, Ada): the Work tab's data.
// Plan items come from the bot's own plan tool (Claude TodoWrite, Codex update_plan / todo_list), kept by the server
// in bot_plan_items (lin-data.md §3a). They are the model's own words: untrusted, plain text, never links.
import type { WorkLiveLine } from './liveLines';

export type PlanStatus = 'pending' | 'in_progress' | 'completed' | 'dropped';

/** One plan item as the server sends it (redacted, at most 160 characters). */
export interface WorkPlanItem {
  id: string;
  /** First-seen order within the job. */
  n: number;
  text: string;
  status: PlanStatus;
  /** Present tense for the Now row ("Pushing to origin"), when the engine gave one. */
  active_text?: string;
  updated_at?: string;
  /** The reply this item's turn made, when known: Enter on the step shows it in the chat. */
  message_id?: string;
}

/** The plan object of Lin's contract v1 (s1-contract.md). Items stay in the order given; dropped ones are kept here. */
export interface WorkPlan {
  v: 1;
  source?: string;
  updatedAt?: string;
  /** Non-dropped items. */
  total: number;
  done: number;
  /** Id of the in-progress item, or null (Codex todo_list never names one). */
  current: string | null;
  truncated: number;
  items: WorkPlanItem[];
}

/** "Step N of M" for the header and the strip. `n` 0 with nothing started reads "M steps planned". */
export interface WorkCounts {
  n: number;
  m: number;
  next: string | null;
}

/**
 * How one step reads on the path (s1-frontend-seam.md, final seam; Iris's WorkPath reads exactly these). `done` is the
 * bot's own word (a light tick) unless `checked` (kwant's check, a solid tick; never set in slice 1). Steps left after the
 * person stopped the job stay `next` and WorkPath's `stopped` prop reads them "Not started".
 */
export type WorkStepStatus = 'done' | 'now' | 'next' | 'failed';

export interface WorkStep {
  id: string;
  /** The bot's own words: untrusted, always drawn as plain text. */
  text: string;
  status: WorkStepStatus;
  /** Solid tick: kwant checked it (slice 3). */
  checked?: boolean;
  /** When the Now step started, ISO. */
  startedAt?: string;
  /** One plain line under the text ("kwant ran them: 2 of 14 failed"). */
  note?: string;
  /** Enter on the step shows this reply in the chat. */
  messageId?: string;
}

/**
 * The whole tab's state (04-states). `working` is a job with a plan and a turn running now; `paused` is one whose
 * turn ended with plan items left (a question, a limit, or it just stopped there); `no_plan` is one whose engine
 * shared none.
 */
export type WorkState = 'empty' | 'loading' | 'error' | 'working' | 'paused' | 'no_plan' | 'stopped' | 'failed' | 'finished';

export interface WorkJob {
  title: string;
  /** Dev mode: the ticket key ("SHOP-212"). */
  key?: string;
  startedAt?: string;
  endedAt?: string;
  /** Finished jobs only: kwant's landed check passed. The one place the Work tab may show holo. */
  checked?: boolean;
}

export interface WorkView {
  state: WorkState;
  job?: WorkJob;
  steps: WorkStep[];
  /** The Now step's last live lines (at most two), plain text. */
  live?: WorkLiveLine[];
  /** A turn is running now (the status chip reads Working). */
  running?: boolean;
  /** Step N of M from the plan's own numbers; absent without a plan. */
  counts?: WorkCounts;
  /** When the bot last changed its plan, ISO. */
  planUpdatedAt?: string;
  /** Error state only: what failed, for the details fold. */
  error?: { request: string; status: string };
}
