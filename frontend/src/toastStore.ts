/**
 * One toast host for the whole app (errors-said-once SH-01, Dec 7 2026). App and Shell used to keep two stacks; now
 * both push here and <ToastHost> (rendered once, in Shell) draws them.
 *
 * - A toast is only for something that isn't on screen. A problem with a thing on screen shows in that thing
 *   (components/Message.tsx), never also here.
 * - Dedupe by problem key: pushing the same key again updates that toast in place and restarts its timer, it never
 *   stacks a copy.
 * - Each toast has a tone, and the icon follows it (not one amber icon for everything).
 */
import { useSyncExternalStore } from 'react';

export type ToastTone = 'bad' | 'warn' | 'info' | 'ok' | 'news';

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface Toast {
  id: number;
  title: string;
  detail?: string;
  /** One button, e.g. "Open" a chat the toast is about. */
  action?: ToastAction;
  /** Icon and colour: bad (failed), warn (kwant is handling it / needs you), info, ok (done), news (from a bot or another space). */
  tone?: ToastTone;
  /** The problem key; the same key never stacks twice. Default: position + tone + title + detail + action label. */
  key?: string;
  /** top: news from other spaces (never covers the open space's notices or the composer); bottom: the rest. */
  position?: 'top' | 'bottom';
  /** Bumped when a toast with the same key is pushed again, so its timer restarts. */
  seq?: number;
}

export type ToastInput = Omit<Toast, 'id' | 'seq'>;

/** Toasts kept per position; older ones drop off. */
export const TOASTS_PER_STACK = 3;

let toasts: Toast[] = [];
let nextId = 0;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

export const toastKeyOf = (t: Pick<Toast, 'key' | 'tone' | 'title' | 'detail' | 'position' | 'action'>): string =>
  t.key ?? `${t.position ?? 'bottom'}|${t.tone ?? 'info'}|${t.title}|${t.detail ?? ''}|${t.action?.label ?? ''}`;

/** Shows a toast, or updates the one with the same problem key in place. Returns its id. */
export function showToast(input: ToastInput): number {
  const key = toastKeyOf(input);
  const position = input.position ?? 'bottom';
  const same = toasts.find((t) => toastKeyOf(t) === key);
  if (same) {
    const updated: Toast = { ...same, ...input, key, position, id: same.id, seq: (same.seq ?? 0) + 1 };
    toasts = toasts.map((t) => (t.id === same.id ? updated : t));
    emit();
    return same.id;
  }
  const t: Toast = { ...input, key, position, id: ++nextId, seq: 0 };
  const others = toasts.filter((x) => (x.position ?? 'bottom') !== position);
  const mine = [...toasts.filter((x) => (x.position ?? 'bottom') === position), t].slice(-TOASTS_PER_STACK);
  toasts = [...others, ...mine];
  emit();
  return t.id;
}

export function dismissToast(id: number): void {
  if (!toasts.some((t) => t.id === id)) return;
  toasts = toasts.filter((t) => t.id !== id);
  emit();
}

/** Clears every toast (tests, sign-out). */
export function clearToasts(): void {
  toasts = [];
  emit();
}

export const currentToasts = (): Toast[] => toasts;

function subscribe(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

export function useToasts(): Toast[] {
  return useSyncExternalStore(subscribe, currentToasts, currentToasts);
}
