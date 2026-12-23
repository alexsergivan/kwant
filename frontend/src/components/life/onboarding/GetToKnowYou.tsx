// kwant Life "Get to know you" (G1j): the flow's frame (design.md "Layout"). Phone: a 56 px header with Back or Close,
// the six-segment bar and "n of 6", a pinned 48 px primary. Desktop: "Get to know you" + "Finish later", a 264 px step
// list and one 640 px column with the actions bottom right. Steps 1–5 are here; step 6 "What I found" is Iris's (G1k)
// and arrives as `renderFound`.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Check, ChevronLeft, X } from 'lucide-react';
import { STEP_LABELS, SHOWN_STEPS, nextStep, onboardingSource, prevStep, stepNumber, type Onboarding, type ShownStep, type Step } from '../../../life/onboarding';
import { BadMsg, Talk } from './ui';
import { HelloStep, NudgesStep, PeopleStep, Stays, YouStep } from './Steps';
import { AppsStep } from './AppsStep';

export interface GetToKnowYouProps {
  spaceId: string;
  phone: boolean;
  start: Onboarding;
  /** Leaves the flow (Later, Finish later, Close, or done); hands back where it ended. */
  onClose: (o: Onboarding) => void;
  /** Step 6 (G1k). Without it a small stand-in says the first read runs in the background. */
  renderFound?: (p: {
    onDone: () => void;
    headingRef: React.RefObject<HTMLHeadingElement | null>;
    ob: Onboarding;
    /** Step 6 names the primary itself: "Skip to Today" while reading, "Open Today" after. */
    setPrimaryLabel: (label: string) => void;
  }) => React.ReactNode;
  /** The account's name, for "What should I call you?". */
  defaultName?: string;
  /** Only this step, opened from somewhere else (Reconnect on a card): no steps, no Skip, one way back. */
  only?: 'apps';
}

const PRIMARY: Record<ShownStep, string> = {
  hello: 'Let’s go',
  you: 'Next',
  people: 'Next',
  apps: 'Next',
  nudge: 'Show me what you found',
  found: 'Open Today',
};
const QUIET: Partial<Record<ShownStep, [phone: string, desktop: string]>> = {
  hello: ['Later', 'Later'],
  you: ['Skip', 'Skip'],
  people: ['Skip', 'Skip'],
  apps: ['Skip', 'Skip for now'],
  nudge: ['Skip', 'Skip'],
};
const NOTE: Partial<Record<ShownStep, string>> = {
  apps: 'Two apps are plenty to start. Add more later in Settings › Life.',
};

export function GetToKnowYou({ spaceId, phone, start, onClose, renderFound, defaultName, only }: GetToKnowYouProps) {
  const [ob, setOb] = useState<Onboarding>(start);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const saver = useRef<(() => Promise<boolean>) | null>(null);
  const setSaver = useCallback((fn: (() => Promise<boolean>) | null) => {
    saver.current = fn;
  }, []);
  const h1 = useRef<HTMLHeadingElement>(null);
  const [foundLabel, setFoundLabel] = useState('Skip to Today');
  const step: ShownStep = only ?? (ob.step === 'done' ? 'found' : ob.step);
  const n = stepNumber(step);

  // The step's question is its heading: focus moves there, so a screen reader hears the new step first.
  useEffect(() => {
    h1.current?.focus({ preventScroll: true });
    setErr(null);
  }, [step]);

  const change = async (c: Parameters<typeof onboardingSource.put>[1], leave = false): Promise<boolean> => {
    setBusy(true);
    setErr(null);
    try {
      const o = await onboardingSource.put(spaceId, c);
      setOb(o);
      if (leave || o.step === 'done') onClose(o);
      return true;
    } catch {
      setErr('That didn’t save');
      return false;
    } finally {
      setBusy(false);
    }
  };

  const primary = async () => {
    if (busy) return;
    if (saver.current) {
      setBusy(true);
      setErr(null);
      try {
        const go = await saver.current();
        if (!go) {
          setBusy(false);
          return;
        }
      } catch {
        setErr('That didn’t save');
        setBusy(false);
        return;
      }
    }
    await change({ step: nextStep(step) });
  };

  const quiet = async () => {
    if (busy) return;
    if (step === 'hello') {
      await change({ later: true }, true);
      return;
    }
    if (step === 'apps') {
      // The step's Skip covers the tiles: each one not connected says "Skipped" from now on (design.md open call 3).
      for (const t of ob.tiles) {
        if (t.group === 'people' || t.state === 'connected' || t.state === 'reconnect_to_send' || t.state === 'skipped') continue;
        try {
          await onboardingSource.put(spaceId, { skip_tile: t.id });
        } catch {
          /* the step skip below still counts */
        }
      }
    }
    await change({ skip: true });
  };

  const back = (to?: Step) => {
    const p = to ?? prevStep(step);
    if (p && !busy) void change({ step: p, back: true });
  };
  const later = () => void change({ later: true }, true);
  const advance = () => void change({ step: nextStep(step) });

  const props = { spaceId, phone, headingRef: h1, setSaver, advance };
  const body = (() => {
    switch (step) {
      case 'hello':
        return <HelloStep phone={phone} headingRef={h1} />;
      case 'you':
        return <YouStep {...props} defaultName={defaultName} />;
      case 'people':
        return <PeopleStep {...props} />;
      case 'apps':
        return <AppsStep {...props} ob={ob} setOb={setOb} only={!!only} />;
      case 'nudge':
        return <NudgesStep {...props} />;
      case 'found':
        return renderFound ? (
          renderFound({ onDone: () => void change({ step: 'done' }), headingRef: h1, ob, setPrimaryLabel: setFoundLabel })
        ) : (
          <>
            <Talk ref={h1} moment="think" phone={phone} title="Having a look" sub="Reading what you connected. Only you see what I find. You can leave; I’ll finish in the background." />
          </>
        );
    }
  })();

  if (only) {
    const leave = () => onClose(ob);
    return (
      <div data-life-onboarding={step} data-ob-only className="flex h-full min-h-0 w-full min-w-0 flex-1 flex-col bg-canvas text-ink">
        <header className={`flex shrink-0 items-center border-b border-hairline ${phone ? 'h-14 px-1' : 'h-16 px-6'}`}>
          <button type="button" onClick={leave} className="kw-button kw-button-quiet min-h-[44px]" data-ob-back>
            <ChevronLeft size={20} aria-hidden="true" />
            Back to Today
          </button>
        </header>
        <main className={`min-h-0 flex-1 overflow-y-auto ${phone ? 'px-4 pb-6 pt-4' : 'px-10 py-8'}`}>
          <div className={phone ? 'grid gap-5' : 'mx-auto grid max-w-[640px] gap-6'}>{body}</div>
        </main>
      </div>
    );
  }

  const quietLabel = QUIET[step]?.[phone ? 0 : 1];
  const note = NOTE[step];
  // G1k: while step 6 still reads, skipping is a quiet button, never the loudest thing on screen (design-check fix 6).
  const skipping = step === 'found' && !!renderFound && foundLabel === 'Skip to Today';
  const primaryBtn = (
    <button
      type="button"
      className={`kw-button ${skipping ? 'kw-button-quiet kw-button-edge text-accent-ink' : 'kw-button-primary'} ${phone ? 'min-h-[48px] w-full text-body' : 'min-h-[44px]'}`}
      disabled={busy}
      aria-busy={busy || undefined}
      onClick={step === 'found' ? () => void change({ step: 'done' }) : primary}
      data-ob-primary
    >
      {step === 'found' ? (renderFound ? foundLabel : 'Skip to Today') : PRIMARY[step]}
    </button>
  );
  const problem = err ? <BadMsg head={err} why="Your answers are still here. Try again in a moment." action="Try again" onAction={primary} data="save" /> : null;

  if (phone) {
    return (
      <div data-life-onboarding={step} className="flex h-full min-h-0 w-full min-w-0 flex-1 flex-col bg-canvas text-ink">
        <header className="flex min-h-[56px] shrink-0 items-center gap-1 px-1">
          {step === 'hello' ? (
            <button type="button" aria-label="Finish later" onClick={later} disabled={busy} className="kw-focus grid h-[44px] w-[44px] shrink-0 place-items-center rounded-[var(--kw-r-md)] text-ink2">
              <X size={20} aria-hidden="true" />
            </button>
          ) : (
            <button type="button" aria-label={`Back to ${STEP_LABELS[prevStep(step) as ShownStep] ?? 'the last step'}`} onClick={() => back()} disabled={busy} className="kw-focus grid h-[44px] w-[44px] shrink-0 place-items-center rounded-[var(--kw-r-md)] text-ink2">
              <ChevronLeft size={22} aria-hidden="true" />
            </button>
          )}
          <div className="flex min-w-0 flex-1 items-center gap-2 px-1">
            <span aria-hidden="true" className="flex min-w-0 flex-1 gap-1">
              {SHOWN_STEPS.map((s, i) => (
                <span key={s} className={`h-1 flex-1 rounded-full ${i + 1 < n ? 'bg-accent-ink' : i + 1 === n ? 'bg-accent' : 'bg-[var(--kw-hairline-strong)]'}`} />
              ))}
            </span>
            <span className="shrink-0 text-meta tabular-nums text-muted">{`${n} of ${SHOWN_STEPS.length}`}</span>
          </div>
          {quietLabel && step !== 'hello' ? (
            <button type="button" onClick={quiet} disabled={busy} className="kw-button kw-button-quiet min-h-[44px]" data-ob-quiet>
              {quietLabel}
            </button>
          ) : null}
          {step !== 'hello' ? (
            <button type="button" aria-label="Finish later" onClick={later} disabled={busy} className="kw-focus grid h-[44px] w-[44px] shrink-0 place-items-center rounded-[var(--kw-r-md)] text-ink2">
              <X size={20} aria-hidden="true" />
            </button>
          ) : null}
        </header>
        <main className="min-h-0 flex-1 overflow-y-auto px-4 pb-6 pt-2">
          <div className="grid grid-cols-[minmax(0,1fr)] gap-5">{body}</div>
        </main>
        <footer className="grid shrink-0 gap-2 border-t border-hairline bg-canvas px-4 pb-4 pt-3">
          {problem}
          {note ? <p className="text-meta text-muted">{note}</p> : null}
          {primaryBtn}
          {step === 'hello' ? (
            <>
              <button type="button" onClick={quiet} disabled={busy} className="kw-button kw-button-quiet min-h-[44px] w-full" data-ob-quiet>
                Later
              </button>
              <Stays className="justify-center text-center" />
            </>
          ) : null}
        </footer>
      </div>
    );
  }

  return (
    <div data-life-onboarding={step} className="flex h-full min-h-0 w-full min-w-0 flex-1 flex-col bg-canvas text-ink">
      <header className="flex h-16 shrink-0 items-center border-b border-hairline px-8">
        <p className="flex-1 text-title font-semibold">Get to know you</p>
        <button type="button" onClick={later} disabled={busy} className="kw-button kw-button-quiet">
          Finish later
        </button>
      </header>
      <div className="flex min-h-0 flex-1">
        <nav aria-label="Get to know you steps" className="flex w-[264px] shrink-0 flex-col gap-1 border-r border-hairline px-5 py-6">
          <ol className="grid gap-1">
            {SHOWN_STEPS.map((s, i) => {
              const k = i + 1;
              const done = k < n;
              const now = k === n;
              const dot = (
                <span
                  aria-hidden="true"
                  className={`grid h-7 w-7 shrink-0 place-items-center rounded-full text-meta font-bold ${
                    done ? 'bg-accent-tint text-accent-ink' : now ? 'bg-accent text-on-accent' : 'text-muted ring-[1.5px] ring-inset ring-[var(--kw-hairline-strong)]'
                  }`}
                >
                  {done ? <Check size={14} /> : k}
                </span>
              );
              const label = <span className={now ? 'font-semibold text-ink' : done ? 'text-ink2' : 'text-muted'}>{STEP_LABELS[s]}</span>;
              return (
                <li key={s}>
                  {done && step !== 'found' ? (
                    <button type="button" onClick={() => back(s)} disabled={busy} className="kw-focus flex min-h-[44px] w-full items-center gap-3 rounded-[var(--kw-r-md)] px-2 text-left text-ui hover:bg-sunken">
                      {dot}
                      {label}
                      <span className="sr-only">, done. Go back to it</span>
                    </button>
                  ) : (
                    <span aria-current={now ? 'step' : undefined} className={`flex min-h-[44px] items-center gap-3 rounded-[var(--kw-r-md)] px-2 text-ui ${now ? 'bg-sunken' : ''}`}>
                      {dot}
                      {label}
                      {done ? <span className="sr-only">, done</span> : null}
                    </span>
                  )}
                </li>
              );
            })}
          </ol>
          <Stays className="mt-auto px-2" />
        </nav>
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <main className="min-h-0 flex-1 overflow-y-auto px-10 py-8">
            <div className="mx-auto grid max-w-[640px] gap-6">{body}</div>
          </main>
          <footer className="shrink-0 border-t border-hairline px-10 py-4">
            <div className="mx-auto grid max-w-[640px] gap-3">
              {problem}
              <div className="flex items-center gap-3">
                <p className="min-w-0 flex-1 text-meta text-muted">{note ?? ''}</p>
                {quietLabel ? (
                  <button type="button" onClick={quiet} disabled={busy} className="kw-button kw-button-quiet min-h-[44px]" data-ob-quiet>
                    {quietLabel}
                  </button>
                ) : null}
                {primaryBtn}
              </div>
            </div>
          </footer>
        </div>
      </div>
    </div>
  );
}
