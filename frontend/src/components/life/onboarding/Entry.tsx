// kwant Life "Get to know you" (G1j): the ways in from Today (design.md 11). An empty Today shows the start card in
// place of "Connect a calendar"; a flow left halfway shows the resume chip until it's finished or hidden. Hidden means
// hidden: the flow still lives in Settings › Life. No badge, no push, no repeat nag.
import { Sparkles, X } from 'lucide-react';
import { Host } from './ui';
import { stepsLeft, type Onboarding } from '../../../life/onboarding';

export const RESUME_HIDDEN_KEY = 'kwnt.life.resume.hidden';

export function resumeHidden(spaceId: string): boolean {
  try {
    return localStorage.getItem(`${RESUME_HIDDEN_KEY}.${spaceId}`) === '1';
  } catch {
    return false;
  }
}
export function hideResume(spaceId: string): void {
  try {
    localStorage.setItem(`${RESUME_HIDDEN_KEY}.${spaceId}`, '1');
  } catch {
    /* private mode: hidden for this visit only */
  }
}

export function StartCard({ phone, onStart }: { phone: boolean; onStart: () => void }) {
  return (
    <section data-ob-start aria-labelledby="ob-start" className="flex w-full max-w-[520px] flex-col items-center gap-3 rounded-[var(--kw-r-lg)] bg-raised px-5 py-6 text-center ring-1 ring-inset ring-hairline-strong">
      <Host moment="wave" size={phone ? 72 : 88} />
      <h2 id="ob-start" className={`font-semibold [text-wrap:balance] ${phone ? 'text-title' : 'text-display'}`}>
        Let’s get to know each other
      </h2>
      <p className="text-body text-ink2">Two minutes: you, your people and the apps you use. Then I’ll show you what I found.</p>
      <button type="button" onClick={onStart} className={`kw-button kw-button-primary ${phone ? 'min-h-[48px] w-full' : 'min-h-[44px] px-6'}`}>
        Start
      </button>
    </section>
  );
}

export function ResumeChip({ ob, onContinue, onHide }: { ob: Onboarding; onContinue: () => void; onHide: () => void }) {
  const left = stepsLeft(ob.step);
  return (
    <div role="status" data-ob-resume className="mb-5 flex flex-wrap items-center gap-x-2 rounded-[var(--kw-r-lg)] bg-raised py-1 pl-3.5 pr-1 text-ui text-ink2 ring-1 ring-inset ring-hairline-strong">
      <Sparkles size={16} aria-hidden="true" className="shrink-0 text-accent-ink" />
      {/* Room for the words: with large text the buttons go under them. */}
      <span className="min-w-[min(100%-1.75rem,9rem)] flex-1">
        <b className="font-semibold text-ink">Finish setting up</b>, {left} {left === 1 ? 'step' : 'steps'} left
      </span>
      <button type="button" onClick={onContinue} className="kw-button kw-button-quiet kw-button-edge kw-button-sm min-h-[44px] rounded-full sm:min-h-[36px]">
        Continue
      </button>
      <button type="button" onClick={onHide} aria-label="Hide until I open Settings › Life" className="kw-focus grid h-11 w-11 shrink-0 place-items-center rounded-full text-muted">
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  );
}
