import React, { useEffect, useLayoutEffect, useState } from 'react';
import { AlertCircle, ArrowRightLeft, Check, Clock, Info, X } from 'lucide-react';
import { PHONE_QUERY } from '../layout';
import { Toast, ToastTone, dismissToast, useToasts } from '../toastStore';

export type { Toast, ToastTone } from '../toastStore';

/** The icon follows the tone (SH-01): never one amber icon for success and failure alike. */
export const TOAST_ICONS: Record<ToastTone, { Icon: typeof Info; className: string }> = {
  bad: { Icon: AlertCircle, className: 'text-bad' },
  warn: { Icon: Clock, className: 'text-warn' },
  info: { Icon: Info, className: 'text-info' },
  ok: { Icon: Check, className: 'text-ok' },
  news: { Icon: ArrowRightLeft, className: 'text-info' },
};

const TOAST_MS = 7000;

const ToastItem: React.FC<{ toast: Toast; onDismiss: (id: number) => void }> = ({ toast, onDismiss }) => {
  useEffect(() => {
    const t = setTimeout(() => onDismiss(toast.id), TOAST_MS);
    return () => clearTimeout(t);
  }, [toast.id, toast.seq, onDismiss]);
  const tone = toast.tone ?? 'info';
  const { Icon, className } = TOAST_ICONS[tone];
  return (
    <div data-toast={tone} className="kw-toast pointer-events-auto flex items-start gap-2.5 w-full bg-zinc-900/95 border border-zinc-700 rounded-xl px-3 py-2.5 shadow-xl text-meta">
      <Icon size={14} className={`mt-0.5 shrink-0 ${className}`} aria-hidden="true" />
      <div className="flex-1 min-w-0">
        <p className="font-medium text-zinc-100">{toast.title}</p>
        {toast.detail && <p className="mt-0.5 text-zinc-400">{toast.detail}</p>}
        {toast.action && (
          <button
            type="button"
            onClick={() => {
              toast.action?.onClick();
              onDismiss(toast.id);
            }}
            className="mt-1.5 px-2 py-0.5 rounded-md text-meta font-medium text-sky-300 bg-sky-500/10 border border-sky-500/30 hover:bg-sky-500/20 transition-colors"
          >
            {toast.action.label}
          </button>
        )}
      </div>
      <button
        type="button"
        onClick={() => onDismiss(toast.id)}
        aria-label="Dismiss"
        // Mira, PR 1 note 3: 32 px to hit at 1440, 44 px on a phone; the negative margin keeps the toast's look.
        className="kw-focus shrink-0 inline-flex items-center justify-center w-8 h-8 -m-1.5 max-sm:w-11 max-sm:h-11 max-sm:-m-3 rounded-md text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 transition-colors"
      >
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  );
};

/** Phone layout only (below 768 px, where the chat box spans the screen): the bottom offset that keeps toasts 8 px above the chat box, or null when
 *  there's no chat box on screen or the screen is wide (then the stack keeps `bottom-4`). */
export function phoneToastBottom(): string | null {
  if (typeof window === 'undefined' || typeof document === 'undefined') return null;
  if (!(window.matchMedia?.(PHONE_QUERY).matches ?? window.innerWidth < 768)) return null;
  const r = document.querySelector('[data-composer-form]')?.getBoundingClientRect();
  if (!r || !r.height) return null;
  const h = window.visualViewport?.height ?? window.innerHeight;
  return `${Math.max(16, Math.round(h - r.top + 8))}px`;
}

/** Short notices in the corner; screen readers hear them without moving focus. News from other
 *  spaces sits at the top, so it never covers the open space's own notices or the composer.
 *  On a phone the bottom stack sits above the chat box, which it would otherwise cover. */
export const Toasts: React.FC<{
  toasts: Toast[];
  onDismiss: (id: number) => void;
  position?: 'bottom' | 'top';
  /** false inside <ToastHost>, which carries the one live region for both stacks. */
  live?: boolean;
}> = ({ toasts, onDismiss, position = 'bottom', live = true }) => {
  const [bottom, setBottom] = useState<string | null>(null);
  const showing = position === 'bottom' && toasts.length > 0;
  useLayoutEffect(() => {
    if (!showing) return undefined;
    const place = () => setBottom(phoneToastBottom());
    place();
    window.addEventListener('resize', place);
    window.visualViewport?.addEventListener?.('resize', place);
    const form = document.querySelector('[data-composer-form]');
    const ro = form && typeof ResizeObserver !== 'undefined' ? new ResizeObserver(place) : null;
    if (form) ro?.observe(form);
    return () => {
      window.removeEventListener('resize', place);
      window.visualViewport?.removeEventListener?.('resize', place);
      ro?.disconnect();
    };
  }, [showing]);
  return (
    <div
      role={live ? 'status' : undefined}
      aria-live={live ? 'polite' : undefined}
      data-toasts={position}
      style={showing && bottom ? { bottom } : undefined}
      className={`pointer-events-none fixed ${position === 'top' ? 'top-4' : 'bottom-4'} right-4 left-4 sm:left-auto z-[60] flex flex-col items-end gap-2 sm:w-80`}
    >
      {toasts.map((t) => (
        <ToastItem key={t.id} toast={t} onDismiss={onDismiss} />
      ))}
    </div>
  );
};

/** The one toast host (SH-01): both stacks, one live region, fed by toastStore. Render it once, in Shell. */
export const ToastHost: React.FC = () => {
  const all = useToasts();
  return (
    <div role="status" aria-live="polite" data-toast-host="">
      <Toasts toasts={all.filter((t) => t.position === 'top')} onDismiss={dismissToast} position="top" live={false} />
      <Toasts toasts={all.filter((t) => t.position !== 'top')} onDismiss={dismissToast} live={false} />
    </div>
  );
};
