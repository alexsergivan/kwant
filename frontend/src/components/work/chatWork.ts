// work-transparency slice 1: what the Work tab reads from the open chat. The running turn's live activity (SSE,
// with its plan) while a reply streams; otherwise the last bot reply's saved meta.activity (s1-contract.md).
import { type LiveActivity, parseActivityMeta } from '../../activity';
import { parseMetaObject } from '../../questions';
import { type WorkInput, parsePlan, plainLine } from './workModel';

/** The few message fields this needs (ChatView's ChatMessage has them all). */
export interface WorkMessage {
  id: string;
  sender_role: 'user' | 'kwant' | 'system';
  text: string;
  meta?: string | null;
  created_at?: string | null;
}

export interface ChatWorkArgs {
  messages: readonly WorkMessage[];
  live?: LiveActivity | null;
  streaming: boolean;
}

/** The job's title is the person's ask that started it, one plain line (never markdown, never a link). */
function jobOf(ask: WorkMessage | undefined, end?: WorkMessage) {
  if (!ask) return null;
  const title = plainLine(ask.text);
  if (!title) return null;
  return { title, startedAt: ask.created_at ?? undefined, endedAt: end?.created_at ?? undefined };
}

export function chatWorkInput({ messages, live, streaming }: ChatWorkArgs): WorkInput {
  let lastAsk = -1;
  for (let i = messages.length - 1; i >= 0; i--)
    if (messages[i].sender_role === 'user') {
      lastAsk = i;
      break;
    }
  if (streaming && live) {
    return {
      job: jobOf(messages[lastAsk]),
      plan: parsePlan(live.plan),
      activity: live.steps,
      running: true,
    };
  }
  // The newest bot reply with saved activity, after the person's last ask (or the last one at all).
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.sender_role !== 'kwant' || !m.meta) continue;
    const saved = parseActivityMeta(m.meta);
    const a = parseMetaObject(m.meta)?.activity as { plan?: unknown } | undefined;
    const plan = parsePlan(a?.plan);
    if (!saved && !plan) continue;
    let ask: WorkMessage | undefined;
    for (let j = i - 1; j >= 0; j--)
      if (messages[j].sender_role === 'user') {
        ask = messages[j];
        break;
      }
    return {
      job: jobOf(ask, m),
      plan,
      activity: saved?.steps ?? [],
      running: false,
      stopped: !!saved?.steps.some((s) => s.status === 'stopped'),
      messageId: m.id,
    };
  }
  return { job: null, plan: null, activity: [], running: streaming };
}
