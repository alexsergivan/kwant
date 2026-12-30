/**
 * a-message-sent-again-arrives-once: the id a written message goes out with (`client_message_id`). When the answer to
 * a send is lost, the app can't know whether the message arrived. The same id on the next try lets the server say it
 * already has it, and lets the app find its message when the chat is read again.
 */
import { newIdempotencyKey } from './missions';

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
}

const idOf = (meta: string): unknown => {
  try {
    return (JSON.parse(meta) as { client_message_id?: unknown } | null)?.client_message_id;
  } catch {
    return undefined;
  }
};

/** Whether the chat holds the person's message that went out with this id. Never on a server that doesn't keep the id. */
export const holdsSend = (messages: readonly Sent[], id: string): boolean =>
  messages.some((m) => m.sender_role === 'user' && (m.client_message_id === id || (!!m.meta?.includes(id) && idOf(m.meta) === id)));

/** `/api/chat/send` answered that an earlier try already brought the message: the saved message's id. */
export function deliveredBefore(reply: unknown): { messageId: string | null; pending: boolean } | null {
  const r = reply as { status?: unknown; user_message_id?: unknown; pending?: unknown } | null;
  if (r?.status !== 'already_delivered') return null;
  return { messageId: typeof r.user_message_id === 'string' ? r.user_message_id : null, pending: r.pending === true };
}
