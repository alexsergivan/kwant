/**
 * deleted-bot-says-so (#1814): a bot deleted in another tab (or by the API) while its chat is open here.
 *
 * The server pushes `bot_removed {kwant_id, name, space_id}` to every tab of the bot's space, and a send that still
 * reaches it answers 404 `{code: "bot_removed"}` with nothing saved. Either way this tab drops the bot from its lists,
 * and its open chat shows one calm line in the composer's place ("Ava was deleted") with the composer read-only: the
 * typed text stays in it so it can be copied, and nothing claims the message went or that the bot replied.
 */

export interface RemovedBot {
  id: string;
  name: string;
}

/** The deleted bot a `bot_removed` event names, or null for any other event. */
export function removedBotOf(type: string, data: unknown): RemovedBot | null {
  if (type !== 'bot_removed' && type !== 'BotRemoved') return null;
  const d = data && typeof data === 'object' ? (data as Record<string, unknown>) : null;
  const id = typeof d?.kwant_id === 'string' ? d.kwant_id : '';
  if (!id) return null;
  const name = typeof d?.name === 'string' && d.name.trim() ? d.name.trim() : 'This bot';
  return { id, name };
}

/** A failed send whose bot no longer exists (404 `bot_removed`): the chat shows it as removed, not "Not sent". */
export function sendFoundBotGone(err: unknown): boolean {
  const e = err && typeof err === 'object' ? (err as { status?: unknown; code?: unknown }) : null;
  return e?.status === 404 && e?.code === 'bot_removed';
}

/** The removed chat's one line (kit `.kw-msg`, tone info: nothing to fix, nothing kwant will retry). */
export function removedWords(name: string, textKept: boolean): { head: string; why: string } {
  return {
    head: `${name} was deleted`,
    why: textKept ? 'It can’t get messages any more. Your text is still in the box, so you can copy it.' : 'It can’t get messages any more.',
  };
}

/**
 * What the screen reader hears when a turn's live row goes (36d): "Ava stopped." after the composer's Stop,
 * "Ava replied." only once a reply has actually arrived, and nothing for a send that failed or a turn that ended
 * without a reply. `null` means "not yet": a reply saved just after the live row went still counts.
 */
export function turnEndWords(name: string, opts: { stopped: boolean; replied: boolean }): string | null {
  if (opts.stopped) return `${name} stopped.`;
  return opts.replied ? `${name} replied.` : null;
}

/** The id of the newest bot reply in a chat's messages (temp rows and the person's own are skipped). */
export function lastReplyId(messages: ReadonlyArray<{ id: string; sender_role: string }>): string | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.sender_role === 'kwant' && !m.id.startsWith('temp-')) return m.id;
  }
  return null;
}

/** How long after the live row goes a saved reply still gets "replied." said (it can land a moment later). */
export const REPLY_GRACE_MS = 15_000;
