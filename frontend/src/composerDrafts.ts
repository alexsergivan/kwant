import { useLayoutEffect, useMemo, useState, useSyncExternalStore } from 'react';
import type { PendingUpload } from './attachments';
import type { ChatMessage } from './components/ChatView';
import type { FirstSend } from './sendOnce';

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
  /** What a failed send went out with, so the next try is the same message. Any change to the words or files drops it. */
  readonly sent?: FirstSend;
}

/** A failed send whose chat's box already holds another one: it comes into the box once that one has left. */
export interface WaitingSend {
  readonly text: string;
  readonly uploads: PendingUpload[];
  readonly sent: FirstSend;
  readonly replyTo: ChatMessage | null;
  readonly stepsPath?: 'all' | 'fewer';
}

type DraftId = string | symbol;
type Next<T> = T | ((now: T) => T);

const EMPTY: ComposerDraft = Object.freeze({ text: '', uploads: Object.freeze([]) as unknown as PendingUpload[] });
const drafts = new Map<DraftId, ComposerDraft>();
const waiting = new Map<DraftId, WaitingSend[]>();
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

/** The first send still counts for a draft whose words and files are the ones it went out with. */
const sameSend = (now: ComposerDraft, text: string, uploads: PendingUpload[]): Pick<ComposerDraft, 'sent'> =>
  now.sent && text === now.text && uploads.length === now.uploads.length && uploads.every((u, i) => u.key === now.uploads[i].key) ? { sent: now.sent } : {};

/** Gives a message that didn't go out back to its chat, unless something new is there. */
const giveBack = (id: DraftId, text: string, uploads: PendingUpload[], sent?: FirstSend): boolean => {
  if (drafts.has(id)) return false;
  write(id, { text, uploads, back: true, ...(sent ? { sent } : {}) });
  return true;
};

/** Whether the failed send with this id waits for its chat's box, so its "Not sent" line has to outlive the next send. */
export const waitsForBox = (sendId: string): boolean => [...waiting.values()].some((list) => list.some((w) => w.sent.id === sendId));

/** Changes one upload in whichever chat it was added to; one that was removed or sent meanwhile is left alone. */
export function patchDraftUpload(key: string, patch: (u: PendingUpload) => PendingUpload | null): void {
  for (const [id, draft] of drafts) {
    if (!draft.uploads.some((u) => u.key === key)) continue;
    const uploads = draft.uploads.flatMap((u) => (u.key === key ? (patch(u) ?? []) : u));
    write(id, { ...draft, uploads, sent: sameSend(draft, draft.text, uploads).sent });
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
  waiting.clear();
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
        const text = settle(next, now.text);
        write(id, { text, uploads: now.uploads, ...sameSend(now, text, now.uploads) });
      },
      setUploads: (next: Next<PendingUpload[]>) => {
        const now = read(id);
        const uploads = settle(next, now.uploads);
        write(id, { ...now, uploads, sent: sameSend(now, now.text, uploads).sent });
      },
      giveBack: (text: string, uploads: PendingUpload[], sent: FirstSend) => giveBack(id, text, uploads, sent),
      /** The person changed what it replies to: what is in the box is a new message. */
      changed: () => {
        const now = read(id);
        if (now.sent) write(id, { ...now, sent: undefined });
      },
      /** Keeps a second failed send behind the one in the box. Not behind words the person typed: those took its place. */
      wait: (send: WaitingSend): boolean => {
        if (!read(id).sent) return false;
        waiting.set(id, [...(waiting.get(id) ?? []), send]);
        return true;
      },
      /** Puts the next waiting send into the box, if the box is empty. */
      takeNext: (): WaitingSend | null => {
        const [next, ...rest] = waiting.get(id) ?? [];
        if (!next || !giveBack(id, next.text, next.uploads, next.sent)) return null;
        if (rest.length) waiting.set(id, rest);
        else waiting.delete(id);
        return next;
      },
    }),
    [id],
  );
  const draft = useSyncExternalStore(subscribe, bound.get, bound.get);
  useLayoutEffect(() => {
    const early = drafts.get(own);
    if (id !== own && early && giveBack(id, early.text, early.uploads, early.sent)) drafts.delete(own);
  }, [id, own]);
  useLayoutEffect(() => () => void drafts.delete(own), [own]);
  return { ...bound, draft };
}
