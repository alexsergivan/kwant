// kwant Life: one Get to know you step opened again on its own (Mira 8). About you's "Add a person" and "Add an app" use
// it, so adding later looks and works exactly like the first time. It never moves the flow: no Back, no Skip, no step
// saved, just Done.
import { useCallback, useEffect, useRef, useState } from 'react';
import { onboardingSource, type Onboarding } from '../../../life/onboarding';
import { BadMsg } from './ui';
import { PeopleStep, type StepProps } from './Steps';
import { AppsStep } from './AppsStep';

export interface StepAgainProps {
  spaceId: string;
  phone: boolean;
  step: 'people' | 'apps';
  /** Done. The caller reloads its lists and puts focus back on the button that opened this. */
  onClose: () => void;
}

const none = () => undefined;

export function StepAgain({ spaceId, phone, step, onClose }: StepAgainProps) {
  const [ob, setOb] = useState<Onboarding | null>(null);
  const [bad, setBad] = useState(false);
  const h1 = useRef<HTMLHeadingElement>(null);
  const seq = useRef(0);
  // Only the apps step needs the tiles; people load themselves.
  const ready = step === 'people' || !!ob;
  const load = useCallback(() => {
    if (step !== 'apps') return;
    const n = ++seq.current;
    setBad(false);
    onboardingSource.get(spaceId).then(
      (o) => n === seq.current && setOb(o),
      () => n === seq.current && setBad(true),
    );
  }, [spaceId, step]);
  useEffect(() => {
    load();
    return () => {
      seq.current++;
    };
  }, [load]);
  useEffect(() => {
    if (ready) h1.current?.focus({ preventScroll: true });
  }, [ready]);

  const props: StepProps = { spaceId, phone, headingRef: h1, setSaver: none, advance: none };
  const body =
    step === 'people' ? (
      <PeopleStep {...props} />
    ) : ob ? (
      <AppsStep {...props} ob={ob} setOb={setOb} />
    ) : bad ? (
      <BadMsg head="Your apps didn’t load" why="Nothing changed. Try again in a moment." action="Try again" onAction={load} data="load" />
    ) : (
      <p role="status" className="text-ui text-muted">
        Loading your apps…
      </p>
    );
  return (
    <div data-life-onboarding={step} data-ob-again className="flex h-full min-h-0 flex-col bg-canvas text-ink">
      <main className={`min-h-0 flex-1 overflow-y-auto ${phone ? 'px-4 pb-6 pt-4' : 'px-10 py-8'}`}>
        <div className={`grid grid-cols-[minmax(0,1fr)] ${phone ? 'gap-5' : 'mx-auto max-w-[640px] gap-6'}`}>{body}</div>
      </main>
      <footer className={`shrink-0 border-t border-hairline bg-canvas ${phone ? 'px-4 pb-4 pt-3' : 'px-10 py-4'}`}>
        <div className={phone ? 'grid' : 'mx-auto flex max-w-[640px] justify-end'}>
          <button type="button" className={`kw-button kw-button-primary ${phone ? 'min-h-[48px] w-full text-body' : 'min-h-[44px]'}`} onClick={onClose}>
            Done
          </button>
        </div>
      </footer>
    </div>
  );
}
