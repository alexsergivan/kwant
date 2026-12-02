// Show me (design A.5): a ring on the real control plus a one-sentence tip, at most 3 steps, always skippable.
// Pip's answers call `showMe(screen_id, control_id)` from ../guide; this layer goes to the screen first, then looks for
// `[data-control-id]`. A control it can't find gets the "I couldn't find it" tip and no ring, never the wrong thing.
// A step with no control (Take me there) opens its screen at once: no ring, no scrim, a "You're in …" card at the bottom.
import React, { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ModernAvatar } from './ModernAvatar';
import { useEscapeLayer } from '../escape';
import { type ShowMeStep, controlSelector, currentShowMe, endShowMe, focusGuideFallback, isScreenOnly, notFoundTip, registerShowMeLayer, screenOnlyTip, subscribeShowMe } from '../guide';

/** How long a step waits for its control after navigating (Settings opens, a lazy page loads). */
const FIND_MS = 1500;

export interface ShowMeLayerProps {
  phone: boolean;
  /** Opens the step's screen (Settings page or tab, Inbox, Board, Jar); unknown ids stay where they are. */
  navigate: (screenId: string) => void;
  guideName?: string | null;
  guideId?: string | null;
}

type Found = { el: HTMLElement; rect: DOMRect } | 'missing' | 'screen' | null;

function useStepTarget(step: ShowMeStep | null, navigate: (id: string) => void, key: string): Found {
  const [found, setFound] = useState<Found>(null);
  useEffect(() => {
    setFound(null);
    if (!step) return;
    navigate(step.screen_id);
    // Screen only: nothing to look for, so no wait.
    if (isScreenOnly(step)) return setFound('screen');
    const sel = step.control_id ? controlSelector(step.control_id) : null;
    const start = Date.now();
    let timer = 0;
    const look = () => {
      const el = sel ? document.querySelector<HTMLElement>(sel) : null;
      if (el && el.getClientRects().length) {
        el.scrollIntoView({ block: 'center', inline: 'nearest' });
        // Let the scroll settle before measuring.
        timer = window.setTimeout(() => setFound({ el, rect: el.getBoundingClientRect() }), 60);
        return;
      }
      if (Date.now() - start > FIND_MS) return setFound('missing');
      timer = window.setTimeout(look, 100);
    };
    timer = window.setTimeout(look, 50);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  // Keep the ring on the control when the window or its scroller moves.
  useEffect(() => {
    if (!found || typeof found === 'string') return;
    const re = () => setFound((f) => (f && typeof f !== 'string' ? { el: f.el, rect: f.el.getBoundingClientRect() } : f));
    window.addEventListener('resize', re);
    window.addEventListener('scroll', re, true);
    return () => {
      window.removeEventListener('resize', re);
      window.removeEventListener('scroll', re, true);
    };
  }, [found && typeof found !== 'string' ? found.el : null]);
  return found;
}

const PAD = 6;

export function ShowMeLayer({ phone, navigate, guideName, guideId }: ShowMeLayerProps) {
  const req = useSyncExternalStore(subscribeShowMe, currentShowMe, currentShowMe);
  useEffect(() => registerShowMeLayer(), []);
  const [i, setI] = useState(0);
  useEffect(() => setI(0), [req?.seq]);
  const step = req ? req.steps[Math.min(i, req.steps.length - 1)] : null;
  const found = useStepTarget(step, navigate, `${req?.seq}:${i}`);
  const cardRef = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(false);
  const screenOnly = found === 'screen';
  // Screen only keeps Show me's focus and Esc rules (A.5): focus in the card, Esc closes, focus back to the button.
  // When the opener went with the panel Show me closed, focus goes to Pip, the "?" or the page heading, not <body>.
  useEscapeLayer(cardRef, !!req && found !== null, endShowMe, { modal: true, fallback: () => focusGuideFallback() });
  useLayoutEffect(() => {
    setShown(false);
    if (found === null) return;
    const r = requestAnimationFrame(() => setShown(true));
    cardRef.current?.querySelector<HTMLElement>('[data-skip], [data-got-it]')?.focus({ preventScroll: true });
    return () => cancelAnimationFrame(r);
  }, [found === null, found === 'missing', found === 'screen', i, req?.seq]);
  if (!req || !step || found === null) return null;
  const n = req.steps.length;
  const last = i >= n - 1;
  const next = () => (last ? endShowMe() : setI(i + 1));
  const rect = typeof found === 'string' ? null : found.rect;
  const cardW = phone ? 358 : 300;
  const vw = typeof window !== 'undefined' ? window.innerWidth : 1440;
  const vh = typeof window !== 'undefined' ? window.innerHeight : 900;
  // The tip sits below the control, or above it when there's no room; centred with no ring when missing.
  // Screen only: bottom-centre, 24 px up; on a phone 16 px side margins, above the safe area.
  const cardStyle: React.CSSProperties = screenOnly
    ? phone
      ? { left: 16, right: 16, bottom: 'calc(24px + env(safe-area-inset-bottom, 0px))' }
      : { left: '50%', bottom: 24, transform: 'translateX(-50%)' }
    : rect
    ? {
        left: Math.max(16, Math.min(rect.left, vw - Math.min(cardW, vw - 32) - 16)),
        ...(rect.bottom + 180 < vh ? { top: rect.bottom + PAD + 12 } : { bottom: vh - rect.top + PAD + 12 }),
      }
    : { left: '50%', top: '50%', transform: 'translate(-50%, -50%)' };
  const tip = screenOnly ? screenOnlyTip(step.path) : found === 'missing' ? notFoundTip(step.path ?? []) : step.tip;
  const mode = screenOnly ? 'screen' : found === 'missing' ? 'missing' : 'ring';
  return (
    <div className={`fixed inset-0 z-[70] ${screenOnly ? 'pointer-events-none' : ''}`} data-show-me={mode}>
      {screenOnly ? null : rect ? (
        <div
          aria-hidden="true"
          data-show-me-ring
          className={`pointer-events-none fixed rounded-[12px] ring-2 ring-sky-300 shadow-[0_0_0_9999px_rgb(0_0_0/0.6)] transition-opacity duration-[160ms] motion-reduce:transition-none ${shown ? 'opacity-100' : 'opacity-0'}`}
          style={{ left: rect.left - PAD, top: rect.top - PAD, width: rect.width + PAD * 2, height: rect.height + PAD * 2 }}
        />
      ) : (
        <div aria-hidden="true" className="fixed inset-0 bg-black/60" />
      )}
      <div
        ref={cardRef}
        role="dialog"
        aria-modal="true"
        aria-label={screenOnly ? 'Take me there' : `Show me, step ${i + 1} of ${n}`}
        tabIndex={-1}
        className={`pointer-events-auto fixed rounded-[14px] outline-none border border-sky-800 bg-surface-overlay p-3 shadow-raised transition-opacity duration-[160ms] motion-reduce:transition-none ${shown ? 'opacity-100' : 'opacity-0'}`}
        style={{ ...cardStyle, width: screenOnly && phone ? undefined : `min(${cardW}px, calc(100vw - 32px))` }}
      >
        <div className="flex items-start gap-2.5">
          <ModernAvatar role="guide" name={guideName ?? 'Pip'} kwantId={guideId ?? undefined} size={28} modelBadge={false} face="plain" />
          <p className="flex-1 text-[14px] leading-5 text-zinc-100" aria-live="polite">{tip}</p>
        </div>
        <div className="mt-3 flex items-center gap-2">
          <span className="flex-1 text-[12px] text-zinc-400">{screenOnly && n === 1 ? '' : `Step ${i + 1} of ${n}`}</span>
          {screenOnly && n === 1 ? null : <button type="button" data-skip onClick={endShowMe} className={`rounded-lg px-3 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300 text-[13px] text-zinc-300 hover:bg-white/5 ${phone ? 'min-h-[44px]' : 'h-8'}`}>
            Skip
          </button>}
          <button type="button" data-got-it onClick={next} className={`rounded-lg focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300 bg-sky-700 px-3 text-[13px] font-medium text-zinc-50 hover:bg-sky-600 ${phone ? 'min-h-[44px]' : 'h-8'}`}>
            Got it
          </button>
        </div>
      </div>
    </div>
  );
}
