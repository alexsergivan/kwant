// kwant Life G1k: step 6, "What I found" (design.md "6 What I found" and "Step 6 states"; spec §6). It asks for the
// first read once (POST /api/life/onboarding/first-read) and shows, honestly, what came back:
// - reading: "Having a look", one row per connected source with its spinner (still under reduced motion);
// - found: up to 3 Moments, each with its source chip, then "What I know about you" (change or forget each row);
// - nothing found: the calm host, why (nothing there, still reading, couldn't read, no app: foundWords) and the try chips;
//   one calm warn line per source that wasn't read fully, with Reconnect when its sign-in ran out;
// - error: the kit's red block with "Look again". Leaving is always possible: the primary never waits for the read.
import React, { useEffect, useRef, useState } from 'react';
import { ChevronRight, Contact, Link2, Mail } from 'lucide-react';
import { LifeApiError } from '../../../life/settings';
import { onboardingSource, lettermark, type AboutFact, type Tile } from '../../../life/onboarding';
import {
  CONNECT_APP,
  RECONNECT,
  KNOW_HEAD,
  KNOW_SIDE,
  READING_HEAD,
  READING_SUB,
  ERROR_SUB,
  READING_TIME,
  READ_FAILED,
  READ_FAILED_WHY,
  READ_RUNNING,
  SEE_ALL,
  TELL_ONE,
  TRY_CHIPS,
  foundMoment,
  foundWords,
  momentChip,
  parseFirstRead,
  sortAbout,
  type FirstRead,
} from '../../../life/aboutYou';
import type { PrepCard } from '../../../life/prepTypes';
import { KIND_ICON } from '../PrepCard';
import { AboutList, SourceChip, UndoToast, useForgetUndo } from '../about/AboutRows';
import { Talk } from './ui';

export interface FoundStepProps {
  spaceId: string;
  phone: boolean;
  headingRef: React.RefObject<HTMLHeadingElement | null>;
  /** The connected tiles (from the onboarding answer), one reading row each. */
  tiles: Tile[];
  /** The shell's primary: "Skip to Today" while reading, "Open Today" once there is an answer. */
  setPrimaryLabel: (label: string) => void;
  /** "See all in About you": leaves the flow for Settings › Life › About you. */
  onSeeAll?: () => void;
  /** Back to Your apps, to sign in again or connect one. */
  onApps?: () => void;
  /** A try chip: leaves the flow with the words in Today's box. */
  onTry?: (text: string) => void;
}

type Read = { kind: 'reading' } | { kind: 'ok'; r: FirstRead } | { kind: 'error'; message: string; running: boolean };

const sourceIcon = (t: Tile): React.ReactNode => {
  const mark = lettermark(t);
  if (mark) return <span className="text-ui font-bold text-ink">{mark}</span>;
  if (t.group === 'email') return <Mail size={18} aria-hidden="true" />;
  if (t.group === 'people') return <Contact size={18} aria-hidden="true" />;
  return <Link2 size={18} aria-hidden="true" />;
};

export function FoundStep({ spaceId, phone, headingRef, tiles, setPrimaryLabel, onSeeAll, onApps, onTry }: FoundStepProps) {
  const [read, setRead] = useState<Read>({ kind: 'reading' });
  const [facts, setFacts] = useState<AboutFact[] | null>(null);
  const undo = useForgetUndo();
  const asked = useRef(0);
  const first = useRef(true);

  const look = async () => {
    const n = ++asked.current;
    setRead({ kind: 'reading' });
    try {
      const r = parseFirstRead(await onboardingSource.firstRead(spaceId));
      if (n !== asked.current) return;
      setRead(r ? { kind: 'ok', r } : { kind: 'error', message: READ_FAILED, running: false });
    } catch (e) {
      if (n !== asked.current) return;
      const running = e instanceof LifeApiError && e.status === 409 && e.reason === 'running';
      setRead({ kind: 'error', message: READ_FAILED, running });
    }
  };

  useEffect(() => {
    void look();
    // The rows to change and forget come from About you itself (they carry the values an edit starts from).
    onboardingSource
      .about(spaceId)
      .then((f) => setFacts(sortAbout(f)))
      .catch(() => setFacts([]));
    return () => void (asked.current += 1);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [spaceId]);

  useEffect(() => {
    setPrimaryLabel(read.kind === 'reading' ? 'Skip to Today' : 'Open Today');
  }, [read.kind, setPrimaryLabel]);

  // The heading changes from "Having a look" to what came back: focus moves to it, so a screen reader hears it.
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    headingRef.current?.focus({ preventScroll: true });
  }, [read.kind, headingRef]);

  const connected = tiles.filter((t) => t.state === 'connected' || t.state === 'reconnect_to_send');

  if (read.kind === 'reading') {
    return (
      <>
        <Talk ref={headingRef} moment="think" phone={phone} title={READING_HEAD} sub={READING_SUB} />
        <div className="kw-ob-scan grid gap-2" role="status" aria-label="Reading your apps" data-found="reading">
          <ul className="overflow-hidden rounded-[var(--kw-r-lg)] bg-raised ring-1 ring-hairline-strong">
            {connected.map((t) => (
              <li key={t.id} className="kw-ob-rd flex items-center gap-3 border-t border-hairline px-3.5 py-3 first:border-t-0" data-reading={t.id}>
                <span className="kw-ob-lm grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-sm)] bg-sunken text-ink2" aria-hidden="true">
                  {sourceIcon(t)}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="block text-body font-semibold text-ink">{t.name}</span>
                  {t.reads ? <span className="block text-meta text-muted">{t.reads}</span> : null}
                </span>
                <span className="shrink-0 text-meta text-muted">Reading</span>
              </li>
            ))}
            <li className="kw-ob-rd flex items-center gap-3 border-t border-hairline px-3.5 py-3 first:border-t-0" data-reading="people">
              <span className="kw-ob-lm grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-sm)] bg-sunken text-ink2" aria-hidden="true">
                <Contact size={18} aria-hidden="true" />
              </span>
              <span className="min-w-0 flex-1 text-body font-semibold text-ink">Your people</span>
              <span className="shrink-0 text-meta text-muted">Reading</span>
            </li>
          </ul>
          {/* One spinner for the whole read (Mira's design-check fix 1): there is one POST, so no row finishes first. */}
          <p className="flex items-center gap-2 text-meta text-muted" data-reading-hint>
            <span className="kw-ob-spin shrink-0" aria-hidden="true" />
            {READING_TIME}
          </p>
        </div>
      </>
    );
  }

  if (read.kind === 'error') {
    return (
      <>
        <Talk ref={headingRef} moment="rest" phone={phone} title={READING_HEAD} sub={ERROR_SUB} />
        <div className="kw-msg kw-msg--bad" role="alert" data-problem="first-read" data-found="error">
          <div className="kw-msg-body">
            <p className="kw-msg-head">{read.running ? READ_RUNNING : read.message}</p>
            {read.running ? null : <p className="kw-msg-why">{READ_FAILED_WHY}</p>}
          </div>
          <button type="button" className="kw-msg-act kw-focus" onClick={() => void look()}>
            Look again
          </button>
        </div>
        <Know spaceId={spaceId} facts={facts} setFacts={setFacts} forget={undo.forget} onSeeAll={onSeeAll} />
        <UndoToast {...undo.toast} lift />
      </>
    );
  }

  const r = read.r;
  const moment = foundMoment(r);
  const empty = r.moments.length === 0;
  const words = foundWords(r);
  return (
    <>
      <Talk ref={headingRef} moment={moment} ring={moment === 'found'} phone={phone} title={words.head} sub={words.sub} />
      <div data-found={empty ? 'empty' : r.state} className="grid gap-3">
        {words.notes.map((w) => (
          <div key={w.id} className="kw-msg kw-msg--warn" role="status" data-partial={w.id}>
            <div className="kw-msg-body">
              <p className="kw-msg-head">{w.head}</p>
              <p className="kw-msg-why">{w.why}</p>
            </div>
            {w.reconnect && onApps ? (
              <button type="button" className="kw-msg-act kw-focus" onClick={onApps} aria-label={`${RECONNECT}: ${w.head}`} data-reconnect>
                {RECONNECT}
              </button>
            ) : null}
          </div>
        ))}
        {words.connect && onApps ? (
          <button type="button" className="kw-button kw-button-edge min-h-[44px] justify-self-start" onClick={onApps} data-connect-app>
            {CONNECT_APP}
          </button>
        ) : null}
        {empty ? (
          <div className="grid gap-2">
            <p className="text-ui font-semibold text-ink">{TELL_ONE}</p>
            <div className="flex flex-wrap gap-2">
              {TRY_CHIPS.map((t) => (
                <button
                  key={t}
                  type="button"
                  onClick={() => onTry?.(t)}
                  className="kw-focus inline-flex min-h-[44px] items-center rounded-full bg-sunken px-3.5 text-ui text-ink2 ring-1 ring-inset ring-hairline-strong"
                  data-try
                >
                  {t}
                </button>
              ))}
            </div>
          </div>
        ) : (
          <ul className="overflow-hidden rounded-[var(--kw-r-lg)] bg-raised ring-1 ring-hairline-strong" aria-label="Coming up">
            {r.moments.map((m) => (
              <MomentRow key={m.moment_id} card={m} />
            ))}
          </ul>
        )}
      </div>
      <Know spaceId={spaceId} facts={facts} setFacts={setFacts} forget={undo.forget} onSeeAll={onSeeAll} />
      <UndoToast {...undo.toast} lift />
    </>
  );
}

/** One Moment as found: the kind's icon, its title and one line, and where it came from. Never a send card here. */
function MomentRow({ card }: { card: PrepCard }) {
  const I = KIND_ICON[card.kind];
  const line = card.summary ?? card.sub ?? null;
  return (
    <li className="flex gap-3 border-t border-hairline px-3.5 py-3 first:border-t-0 sm:px-4" data-moment={card.moment_id}>
      <span className="grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-sm)] bg-accent-tint text-accent-ink" aria-hidden="true">
        {I ? <I size={18} /> : null}
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-body font-semibold text-ink [overflow-wrap:anywhere]">{card.title}</p>
        {line ? <p className="text-ui text-ink2 [overflow-wrap:anywhere]">{line}</p> : null}
        <div className="mt-1">
          <SourceChip text={momentChip(card)} />
        </div>
      </div>
    </li>
  );
}

function Know({
  spaceId,
  facts,
  setFacts,
  forget,
  onSeeAll,
}: {
  spaceId: string;
  facts: AboutFact[] | null;
  setFacts: React.Dispatch<React.SetStateAction<AboutFact[] | null>>;
  forget: Parameters<typeof AboutList>[0]['forget'];
  onSeeAll?: () => void;
}) {
  return (
    <section aria-labelledby="ob-know" className="grid gap-2" data-know>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3">
        <h2 id="ob-know" className="text-title font-semibold text-ink">
          {KNOW_HEAD}
        </h2>
        <p className="text-meta text-muted">{KNOW_SIDE}</p>
      </div>
      {facts === null ? (
        <p className="text-ui text-muted" role="status">
          Loading what you told me
        </p>
      ) : facts.length === 0 ? (
        <p className="rounded-[var(--kw-r-lg)] bg-raised px-4 py-3 text-ui text-ink2 ring-1 ring-hairline-strong" data-know-empty>
          Nothing yet.
        </p>
      ) : (
        <AboutList spaceId={spaceId} facts={facts} setFacts={(f) => setFacts((old) => (typeof f === 'function' ? f(old ?? []) : f))} forget={forget} data="found" />
      )}
      {onSeeAll ? (
        <button type="button" onClick={onSeeAll} className="kw-focus inline-flex min-h-[44px] items-center gap-1 justify-self-start rounded-[var(--kw-r-sm)] text-ui font-semibold text-accent-ink" data-see-all>
          {SEE_ALL}
          <ChevronRight size={16} aria-hidden="true" />
        </button>
      ) : null}
    </section>
  );
}
