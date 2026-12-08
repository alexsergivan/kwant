// replies-never-empty (#1807): the thumbs and Copy belong to a reply with words. A Stop the person pressed
// leaves only a line (meta kind `stopped_by_person`, "Stopped. You stopped this reply."), and a reply with no
// words has nothing to rate or copy, so neither gets them. Reply and the rest of the row stay.
import { parseMetaObject } from './questions';

export const STOPPED_BY_PERSON_KIND = 'stopped_by_person';

/** Whether a bot message gets 👍/👎 and Copy: it has words and isn't the line a Stop left. */
export function replyRateable(text: string | null | undefined, meta: unknown): boolean {
  if (!(text ?? '').trim()) return false;
  return parseMetaObject(meta)?.kind !== STOPPED_BY_PERSON_KIND;
}
