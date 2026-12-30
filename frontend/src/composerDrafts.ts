import { useLayoutEffect, useMemo, useState, useSyncExternalStore } from 'react';
import type { PendingUpload } from './attachments';

/**
 * The unsent message of each chat (draft-stays-in-its-chat): its words and files, by space and chat. The composer
 * reads and writes its chat's entry directly, so there is nothing to save on leaving or to restore on coming back,
 * and an upload or a failed send that ends later still finds the chat it belongs to.
 *
 * In memory only. A draft is private until it is sent: never put one in localStorage, on the server or in a log.
 */
export interface ComposerDraft {
  readonly text: string;
  readonly uploads: PendingUpload[];
  /** Put back by a failed send, not typed: the box has to fit its height to it. */
  readonly back?: true;
}

type DraftId = string | symbol;
type Next<T> = T | ((now: T) => T);

const EMPTY: ComposerDraft = Object.freeze({ text: '', uploads: Object.freeze([]) as unknown as PendingUpload[] });
const drafts = new Map<DraftId, ComposerDraft>();
/** The uploads under way, so Remove can stop one that a chat no longer on the page started. */
const running = new Map<string, AbortController>();
const listeners = new Set<() => void>();
// Part of every id: what a send or a dictation from before a sign-out still writes finds no draft to land in.
let session = 0;

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
const read = (id: DraftId) => drafts.get(id) ?? EMPTY;
const write = (id: DraftId, draft: ComposerDraft) => {
  if (typeof id === 'string' && !id.startsWith(`${session} `)) return;
  if (draft.text || draft.uploads.length) drafts.set(id, draft);
  else if (!drafts.delete(id)) return;
  listeners.forEach((l) => l());
};
const settle = <T,>(next: Next<T>, now: T): T => (typeof next === 'function' ? (next as (now: T) => T)(now) : next);

/** Gives a message that didn't go out back to its chat, unless something new is there. */
const giveBack = (id: DraftId, text: string, uploads: PendingUpload[]): boolean => {
  if (drafts.has(id)) return false;
  write(id, { text, uploads, back: true });
  return true;
};

/** Changes one upload in whichever chat it was added to; one that was removed or sent meanwhile is left alone. */
export function patchDraftUpload(key: string, patch: (u: PendingUpload) => PendingUpload | null): void {
  for (const [id, draft] of drafts) {
    if (!draft.uploads.some((u) => u.key === key)) continue;
    write(id, { ...draft, uploads: draft.uploads.flatMap((u) => (u.key === key ? (patch(u) ?? []) : u)) });
    return;
  }
}

/** Marks an upload as under way; `end` when it finished or failed. */
export function trackUpload(key: string): { signal: AbortSignal; end: () => void } {
  const abort = new AbortController();
  running.set(key, abort);
  return {
    signal: abort.signal,
    end: () => {
      if (running.get(key) === abort) running.delete(key);
    },
  };
}

/** Takes an upload out of its draft, stopping it if it is still under way. */
export function dropDraftUpload(key: string): void {
  running.get(key)?.abort();
  running.delete(key);
  patchDraftUpload(key, () => null);
}

/** Signing out doesn't reload the page, so it forgets every draft here: the next person must not find one. */
export function clearComposerDrafts(): void {
  session += 1;
  running.forEach((abort) => abort.abort());
  running.clear();
  drafts.clear();
  listeners.forEach((l) => l());
}

/**
 * The draft of the chat that is open. The setters belong to that chat, not to the box: one kept by a slow send
 * still writes to the chat it was made for after the person has moved on.
 */
export function useComposerDraft(spaceId: string | undefined, contextKey: string | undefined) {
  // No chat is open yet (the first moments of a page): the words are this box's own until one opens.
  const [own] = useState(() => Symbol('no chat open'));
  const id: DraftId = spaceId && contextKey ? `${session} ${JSON.stringify([spaceId, contextKey])}` : own;
  const bound = useMemo(
    () => ({
      id,
      get: () => read(id),
      setText: (next: Next<string>) => {
        const now = read(id);
        write(id, { text: settle(next, now.text), uploads: now.uploads });
      },
      setUploads: (next: Next<PendingUpload[]>) => {
        const now = read(id);
        write(id, { ...now, uploads: settle(next, now.uploads) });
      },
      giveBack: (text: string, uploads: PendingUpload[]) => giveBack(id, text, uploads),
    }),
    [id],
  );
  const draft = useSyncExternalStore(subscribe, bound.get, bound.get);
  useLayoutEffect(() => {
    const early = drafts.get(own);
    if (id !== own && early && giveBack(id, early.text, early.uploads)) drafts.delete(own);
  }, [id, own]);
  useLayoutEffect(() => () => void drafts.delete(own), [own]);
  return { ...bound, draft };
}
