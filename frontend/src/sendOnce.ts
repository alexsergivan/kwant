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

/** Whether the chat shows that the message with this id arrived. Never on a server that doesn't keep the id. */
export const holdsSend = (messages: readonly Sent[], id: string): boolean =>
  !refused.has(id) && messages.some((m) => m.sender_role === 'user' && (m.client_message_id === id || (!!m.meta?.includes(id) && idOf(m.meta) === id)));

/** `/api/chat/send` answered that an earlier try already brought the message: the saved message's id. */
export function deliveredBefore(reply: unknown): { messageId: string | null; pending: boolean } | null {
  const r = reply as { status?: unknown; user_message_id?: unknown; pending?: unknown } | null;
  if (r?.status !== 'already_delivered') return null;
  return { messageId: typeof r.user_message_id === 'string' ? r.user_message_id : null, pending: r.pending === true };
}
