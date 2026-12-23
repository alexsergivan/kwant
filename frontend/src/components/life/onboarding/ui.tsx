// kwant Life "Get to know you" (G1j): the pieces every step shares. The host is kwant's own pixel avatar with Lumi's
// moments (styles/lifeOnboarding.css); the talk bubble is the step's heading, so a screen reader hears it first.
// Every colour is a token class (no hex): the kit's raised/sunken surfaces, hairline rings, accent for picked.
import React, { forwardRef, useEffect, useRef, useState } from 'react';
import { ModernAvatar } from '../../ModernAvatar';
import { AvatarMood } from '../../AvatarMood';
import { CircleAlert } from 'lucide-react';

export type Moment = 'rest' | 'wave' | 'listen' | 'think' | 'happy' | 'found' | 'calm';

/** kwant, hosting. 64 px beside the bubble, 112 px centred on Hello (phone; 96 desktop). `ring` is the done ring on
 *  "Here's what I found" (G1k, Lumi's call 5): the only foil in onboarding, and only when a real thing came in. */
export function Host({ moment, size, ring }: { moment: Moment; size: number; ring?: boolean }) {
  const art = Math.round(size * 0.78);
  const mood = moment === 'think' ? 'thinking' : moment === 'found' ? 'finished' : null;
  return (
    <span
      aria-hidden="true"
      data-moment={moment}
      className={`kw-ob-buddy ${moment === 'rest' ? '' : `m-${moment}`} ${ring ? 'ring-done' : ''} relative inline-grid shrink-0 place-items-center bg-raised ring-1 ring-hairline-strong ${size >= 96 ? 'rounded-[34px]' : 'rounded-[var(--kw-r-md)]'}`}
      style={{ width: size, height: size }}
    >
      <ModernAvatar role="brand" name="kwant" size={art} mood={mood ?? 'idle'} face="mood" lineKind="none" frames modelBadge={false} />
      {mood ? <AvatarMood mood={mood} size={art} /> : null}
    </span>
  );
}

/** A moment that plays once and settles back (happy after a field, a connect or a person added). */
export function useMoment(base: Moment): [Moment, (m: Moment, ms?: number) => void] {
  const [m, setM] = useState<Moment>(base);
  const timer = useRef<number | null>(null);
  useEffect(() => setM(base), [base]);
  useEffect(() => () => (timer.current ? window.clearTimeout(timer.current) : undefined), []);
  const play = (next: Moment, ms?: number) => {
    if (timer.current) window.clearTimeout(timer.current);
    setM(next);
    if (ms) timer.current = window.setTimeout(() => setM(base), ms);
  };
  return [m, play];
}

/** The host beside a speech bubble that carries the step's question (h1, focused when the step opens). */
export const Talk = forwardRef<HTMLHeadingElement, { moment: Moment; title: string; sub?: string; center?: boolean; phone: boolean; ring?: boolean }>(function Talk(
  { moment, title, sub, center, phone, ring },
  ref,
) {
  const size = center ? (phone ? 112 : 96) : phone ? 56 : 64;
  return (
    <div className={`kw-ob-talk flex ${center ? 'center flex-col items-center gap-4 pt-4 text-center' : 'items-end gap-3.5'}`}>
      <Host moment={moment} size={size} ring={ring} />
      <div role="group" aria-label="kwant says" className={`kw-ob-say kw-ob-bubble min-w-0 flex-1 bg-raised px-3.5 py-3 ring-1 ring-inset ring-hairline-strong ${center ? 'self-stretch' : ''}`}>
        <h1 ref={ref} tabIndex={-1} className={`font-semibold text-ink outline-none [text-wrap:balance] ${phone ? 'text-title' : 'text-display'}`}>
          {title}
        </h1>
        {sub ? <p className={`mt-1 text-ink2 ${phone ? 'text-ui' : 'text-body'}`}>{sub}</p> : null}
      </div>
    </div>
  );
});

/** A pick chip (aria-pressed). 44 px on a phone, 40 on desktop. */
/** A pick chip. `radio` makes it one of a radiogroup (aria-checked, one tab stop); otherwise it toggles (aria-pressed). */
export function Chip({
  on,
  onClick,
  children,
  phone,
  icon,
  radio,
  tabStop,
  data,
}: {
  on: boolean;
  onClick: () => void;
  children: React.ReactNode;
  phone: boolean;
  icon?: React.ReactNode;
  radio?: boolean;
  tabStop?: boolean;
  data?: string;
}) {
  return (
    <button
      type="button"
      {...(radio ? { role: 'radio', 'aria-checked': on, tabIndex: tabStop ? 0 : -1 } : { 'aria-pressed': on })}
      data-focus-key={data}
      onClick={onClick}
      className={`kw-focus inline-flex items-center gap-2 rounded-full px-3.5 text-ui ${phone ? 'min-h-[44px]' : 'min-h-[40px]'} ${
        on ? 'bg-accent-tint font-semibold text-ink ring-2 ring-inset ring-accent' : 'bg-sunken text-ink2 ring-1 ring-inset ring-hairline-strong'
      }`}
    >
      {icon ? <span className={on ? 'text-accent-ink' : 'text-muted'}>{icon}</span> : null}
      {children}
    </button>
  );
}

export const inputCls =
  'h-11 w-full min-w-0 rounded-[var(--kw-r-sm)] bg-sunken px-3.5 text-body text-ink ring-1 ring-inset ring-control-edge placeholder:text-muted focus:outline-none focus:ring-2 focus:ring-focus';

/** A small line with an icon (the "you told me" note, hints with a link). */
export function Told({ icon, children, className = '' }: { icon?: React.ReactNode; children: React.ReactNode; className?: string }) {
  return (
    <p className={`flex items-start gap-2 text-meta text-muted ${className}`}>
      {icon ? <span className="mt-px shrink-0">{icon}</span> : null}
      <span className="min-w-0">{children}</span>
    </p>
  );
}

/** The kit's error block (kw-msg--bad), said once (role=alert), with one button. */
export function BadMsg({ head, why, action, onAction, data }: { head: string; why?: string; action?: string; onAction?: () => void; data?: string }) {
  return (
    <div className="kw-msg kw-msg--bad" role="alert" data-problem={data}>
      <CircleAlert className="kw-msg-icon" aria-hidden="true" />
      <div className="kw-msg-body">
        <p className="kw-msg-head">{head}</p>
        {why ? <p className="kw-msg-why">{why}</p> : null}
      </div>
      {action && onAction ? (
        <button type="button" className="kw-msg-act kw-focus" onClick={onAction}>
          {action}
        </button>
      ) : null}
    </div>
  );
}

/** The 20 px tick box drawn by a real checkbox (keyboard and screen reader get the native one). */
export function Tick({ checked, onChange, children, sub, disabled, busy, inputRef }: { checked: boolean; onChange: (v: boolean) => void; children: React.ReactNode; sub?: string; disabled?: boolean; /** Waiting for an answer: it ignores presses but keeps focus. */ busy?: boolean; inputRef?: React.Ref<HTMLInputElement> }) {
  return (
    <label className="flex min-h-[44px] cursor-pointer items-start gap-3 py-1.5 text-ui text-ink2">
      <input ref={inputRef} type="checkbox" className="peer sr-only" checked={checked} disabled={disabled} aria-disabled={busy || undefined} onChange={(e) => (busy ? undefined : onChange(e.target.checked))} />
      <span
        aria-hidden="true"
        className={`mt-0.5 grid h-5 w-5 shrink-0 place-items-center rounded-[6px] peer-focus-visible:ring-2 peer-focus-visible:ring-focus ${busy ? 'opacity-60' : ''} ${
          checked ? 'bg-accent text-on-accent' : 'bg-sunken ring-[1.5px] ring-inset ring-control-edge'
        }`}
      >
        {checked ? (
          <svg viewBox="0 0 12 12" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <path d="M2.5 6.2 5 8.5l4.5-5" />
          </svg>
        ) : null}
      </span>
      <span className="min-w-0">
        <span className="text-ink">{children}</span>
        {sub ? <small className="block text-meta text-muted">{sub}</small> : null}
      </span>
    </label>
  );
}
