/**
 * a-message-sent-again-arrives-once: the id a written message goes out with (`client_message_id`). When the answer to
 * a send is lost, the app can't know whether the message arrived. The same id on the next try lets the server say it
 * already has it, and lets the app find its message when the chat is read again.
 */
import type { H4Status } from './h4Status';
import { newIdempotencyKey } from './missions';
import type { ActiveTurn } from './threads';

/** What a message was first sent with: its id, and the message it replied to. Both hold only while nothing is changed. */
export interface FirstSend {
  readonly id: string;
  readonly replyTo?: string;
}

export const newSendId = newIdempotencyKey;

interface Sent {
  id: string;
  sender_role: string;
  meta?: string | null;
  client_message_id?: string | null;
  created_at?: string | null;
  thread_id?: string | null;
  channel_id?: string | null;
  direct_kwant_id?: string | null;
}

const idOf = (meta: string): unknown => {
  try {
    return (JSON.parse(meta) as { client_message_id?: unknown } | null)?.client_message_id;
  } catch {
    return undefined;
  }
};

const refused = new Set<string>();

/**
 * Notes a send that kwant itself answered with an error. Its message can be saved all the same, but then nobody
 * started on it: the next try with this id does that, so finding it in the chat doesn't make it sent. A gateway's
 * answer (502 to 504, 520 to 524) says nothing about the message, so it counts as a lost one.
 */
export function noteRefused(id: string, err: unknown): void {
  const status = (err as { status?: unknown } | null)?.status;
  if (typeof status === 'number' && !(status >= 502 && status <= 504) && !(status >= 520 && status <= 524)) refused.add(id);
}

/** The next try with this id is on its way: what an earlier one was answered no longer counts. */
export const noteTrying = (id: string): void => void refused.delete(id);

/**
 * Whether the message with this id arrived and someone took it up: a bot or kwant wrote after it, a turn began in its
 * chat since, or kwant holds it for its bot. In the chat alone isn't enough: kwant can stop right after saving it, and
 * then only the next try with the same id starts it. Never on a server that doesn't keep the id.
 */
export function tookUpSend(messages: readonly Sent[], id: string, turns: Readonly<Record<string, ActiveTurn>>, bots: Readonly<Record<string, H4Status>> | null): boolean {
  if (refused.has(id)) return false;
  const at = messages.findIndex((m) => m.sender_role === 'user' && (m.client_message_id === id || (!!m.meta?.includes(id) && idOf(m.meta) === id)));
  if (at < 0) return false;
  const m = messages[at];
  if (messages.slice(at + 1).some((later) => later.sender_role !== 'user')) return true;
  if (Object.values(bots ?? {}).some((b) => b.held.some((h) => h.kind === 'message' && h.id === m.id))) return true;
  // A turn doesn't name its message, so one that already ran when this was saved doesn't count. An audit is other work.
  const chat = m.thread_id || m.channel_id || m.direct_kwant_id;
  const saved = Date.parse(m.created_at ?? '');
  return Object.values(turns).some((t) => t.context_id === chat && !t.audit && Date.parse(t.since ?? '') >= saved);
}

/** `/api/chat/send` answered that an earlier try already brought the message: the saved message's id. */
export function deliveredBefore(reply: unknown): { messageId: string | null; pending: boolean } | null {
  const r = reply as { status?: unknown; user_message_id?: unknown; pending?: unknown } | null;
  if (r?.status !== 'already_delivered') return null;
  return { messageId: typeof r.user_message_id === 'string' ? r.user_message_id : null, pending: r.pending === true };
}
