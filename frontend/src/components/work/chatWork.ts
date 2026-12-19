// work-transparency slice 1: what the Work tab reads from the open chat. The running turn's live activity (SSE,
// with its plan) while a reply streams; otherwise the last bot reply's saved meta.activity (s1-contract.md).
import { type LiveActivity, parseActivityMeta } from '../../activity';
import { parseMetaObject } from '../../questions';
import { type WorkInput, parsePlan, plainLine } from './workModel';

/** The few message fields this needs (ChatView's ChatMessage has them all). */
export interface WorkMessage {
  id: string;
  sender_role: 'user' | 'kwant' | 'system';
  /** For a bot reply: the bot that wrote it (the plan's owner). */
  sender_id?: string;
  text: string;
  meta?: string | null;
  created_at?: string | null;
}

export interface ChatWorkArgs {
  messages: readonly WorkMessage[];
  live?: LiveActivity | null;
  streaming: boolean;
  /** The bot whose turn is running, when known (a 1:1 chat's bot). Its earlier plan carries over to this turn. */
  liveBotId?: string;
  /**
   * The same bot's name (ChatView's streamingSpeakerName, or the 1:1 bot's name). Saved replies may carry the bot's
   * name as `sender_id` rather than its id, so a reply matches the running bot on either (#2411 F2).
   */
  liveBotName?: string;
}

/** The job's title is the person's ask that started it, one plain line (never markdown, never a link). */
function jobOf(ask: WorkMessage | undefined, end?: WorkMessage, turnAsk?: WorkMessage) {
  if (!ask) return null;
  const title = plainLine(ask.text);
  if (!title) return null;
  // The clock is this turn's own (its ask to its reply), never counted across turns from an older ask (F12).
  const from = turnAsk ?? ask;
  return { title, startedAt: from.created_at ?? undefined, endedAt: end?.created_at ?? undefined };
}

function askBefore(messages: readonly WorkMessage[], i: number): WorkMessage | undefined {
  for (let j = i - 1; j >= 0; j--) if (messages[j].sender_role === 'user') return messages[j];
  return undefined;
}

function savedPlan(m: WorkMessage) {
  if (m.sender_role !== 'kwant' || !m.meta) return null;
  const a = parseMetaObject(m.meta)?.activity as { plan?: unknown } | undefined;
  return parsePlan(a?.plan);
}

/**
 * The plan carries over (s1-contract.md §1, §4): the server sends it only on turns that change it, and it stays the
 * bot's plan for this chat or thread until a newer one arrives. So a turn without a plan shows the same bot's newest
 * earlier plan, under the ask that started that plan. One ChatView is one scope; the bot is the reply's sender.
 */
function carriedPlan(messages: readonly WorkMessage[], before: number, who: ReadonlySet<string>) {
  if (!who.size) return null;
  for (let i = before - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.sender_role !== 'kwant' || !m.sender_id || !who.has(m.sender_id)) continue;
    const plan = savedPlan(m);
    if (!plan) continue;
    // A finished plan never carries: the next job starts empty until it sends its own plan (F12, Ada; Lin's #2412 F1).
    if (plan.done >= plan.total) return null;
    return { plan, ask: askBefore(messages, i), messageId: m.id };
  }
  return null;
}

/** The running bot's id and name, either of which a saved reply's `sender_id` may hold. */
function botKeys(...keys: (string | undefined)[]): Set<string> {
  return new Set(keys.filter((k): k is string => !!k));
}

export function chatWorkInput({ messages, live, streaming, liveBotId, liveBotName }: ChatWorkArgs): WorkInput {
  const liveBot = botKeys(liveBotId, liveBotName);
  let lastAsk = -1;
  for (let i = messages.length - 1; i >= 0; i--)
    if (messages[i].sender_role === 'user') {
      lastAsk = i;
      break;
    }
  if (streaming) {
    // A running turn, also before its first event: never the previous job's "Working" under the old ask.
    const own = parsePlan(live?.plan);
    const carried = own ? null : carriedPlan(messages, messages.length, liveBot);
    return {
      job: jobOf(carried?.ask ?? messages[lastAsk], undefined, messages[lastAsk]),
      plan: own ?? carried?.plan ?? null,
      activity: live?.steps ?? [],
      running: true,
    };
  }
  // The newest bot reply with saved activity, after the person's last ask (or the last one at all).
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.sender_role !== 'kwant' || !m.meta) continue;
    const saved = parseActivityMeta(m.meta);
    const own = savedPlan(m);
    if (!saved && !own) continue;
    // This reply's bot, by id and name when it is the running chat's bot (replies may hold either).
    const who = m.sender_id && liveBot.has(m.sender_id) ? liveBot : botKeys(m.sender_id);
    const carried = own ? null : carriedPlan(messages, i, who);
    const turnAsk = askBefore(messages, i);
    return {
      job: jobOf(carried?.ask ?? turnAsk, m, turnAsk),
      plan: own ?? carried?.plan ?? null,
      activity: saved?.steps ?? [],
      running: false,
      stopped: !!saved?.steps.some((s) => s.status === 'stopped'),
      messageId: m.id,
    };
  }
  return { job: null, plan: null, activity: [], running: streaming };
}
