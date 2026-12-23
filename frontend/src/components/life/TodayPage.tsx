// kwant Life F1: the Today screen (design.md 01-today, 02-empty, 03-caught-up; spec §5.1, §11 F1).
// Order: greeting, Live strip (within 2 hours), Ready for you, Coming up, Done quietly, and the Tell box pinned below.
// Empty sections are left out. Phone first; from `phone === false` Ready sits left and Coming up + Done quietly right.
// Copy rules: drive times are estimates ("about 18 min by car"), Go hands off to Maps, and nothing says Life sends,
// pays or books by itself.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { ArrowUp, CalendarPlus, Cake, Car, Check, ChevronDown, CircleCheck, CloudRain, MapPin, Menu, Navigation, Package, Plane, Receipt, SlidersHorizontal, Sparkles, SquareParking } from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import { SentCard } from './PrepCard';
import { PrepCardSlot } from './PrepCardSlot';
import { useFocusAfterRender } from '../../focusAfterRender';
import { todaySource, useLifeEvents } from '../../life/lifeStore';
import { lifeApi } from '../../life/prepCard';
import type { ComingItem, DoneQuietly, LifeToday, LiveItem, PrepCard } from '../../life/types';
import {
  LIFE_EXAMPLES,
  LIFE_KINDS,
  LIFE_PROMISE,
  WEATHER_CREDIT,
  comingByMonth,
  dateLine,
  dayOf,
  doneCount,
  driveText,
  greeting,
  liveShown,
  mergeCards,
  minutesToLeave,
  nextLine,
  onToday,
  parkingText,
  readyLine,
  shortDate,
  todayCards,
  todayMode,
  waits,
  weatherText,
  withSent,
  type SentRow,
} from '../../life/today';
import { onboardingSource, showResume, showStart, type Onboarding } from '../../life/onboarding';
import { GetToKnowYou } from './onboarding/GetToKnowYou';
import { FoundStep } from './onboarding/FoundStep';
import { openAboutYouNext } from '../../life/aboutYou';
import { ResumeChip, StartCard, hideResume, resumeHidden } from './onboarding/Entry';

export interface TodayPageProps {
  spaceId: string;
  phone: boolean;
  /** Phone header: opens the side list. */
  onOpenMenu?: () => void;
  /** Phone header: opens Settings (Life lives under Settings › Life). */
  onOpenSettings?: () => void;
  /** The Tell box. Until the tell route exists (spec §5.2) the app passes nothing and the box keeps the words. */
  onTell?: (text: string) => Promise<void> | void;
  /** The empty state's Connect a calendar button, when Get to know you can't load (older server). */
  onConnectCalendar?: () => void;
}

type Load = { kind: 'loading' } | { kind: 'error' } | { kind: 'ok'; today: LifeToday; at: number };

/** Nothing shows for the first 300 ms of a load, so a quick answer doesn't flash shells (design.md "Loading"). */
const SHELL_DELAY_MS = 300;

export function TodayPage({ spaceId, phone, onOpenMenu, onOpenSettings, onTell, onConnectCalendar }: TodayPageProps) {
  const [load, setLoad] = useState<Load>({ kind: 'loading' });
  const [showShells, setShowShells] = useState(false);
  const [draft, setDraft] = useState('');
  const [tellNote, setTellNote] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const seq = useRef(0);
  const composer = useRef<HTMLInputElement>(null);
  // Get to know you (G1j): the start card on an empty Today, the resume chip after Later, or the flow itself.
  const [ob, setOb] = useState<Onboarding | null>(null);
  const [flow, setFlow] = useState<null | 'all' | { from: string }>(null);
  // What step 6 asked for on its way out (a try chip into the box, or Settings › Life › About you).
  const afterFlow = useRef<(() => void) | null>(null);
  const [chipHidden, setChipHidden] = useState(() => resumeHidden(spaceId));
  useEffect(() => {
    let live = true;
    onboardingSource.get(spaceId).then(
      (o) => live && setOb(o),
      () => live && setOb(null),
    );
    return () => {
      live = false;
    };
  }, [spaceId]);

  // The cards on screen. They live here and not in `load`: a tap changes one at once, and new data never closes a card
  // the person is in the middle of (`busy`), even when the server doesn't list it anymore (`listed`).
  const [cards, setCards] = useState<PrepCard[]>([]);
  const shown = useRef<PrepCard[]>([]);
  const busy = useRef(new Set<string>());
  const listed = useRef(new Set<string>());
  /** What a card's own draft says about waiting: newer than Today's copy of the card while a send is under way. */
  const asks = useRef(new Map<string, boolean>());
  const needs = useCallback((c: PrepCard) => asks.current.get(c.moment_id) ?? waits(c), []);
  /** What went out since Today was opened: one row each, where the card was. */
  const [sent, setSent] = useState<SentRow[]>([]);
  /** The number the person last heard or saw change by their own tap. */
  const counted = useRef(0);
  /** What a card said last. The number of cards takes the line back when new data changes it. */
  const [said, setSaid] = useState<string | null>(null);
  const put = useCallback((next: PrepCard[]) => {
    shown.current = next;
    setCards(next);
  }, []);
  // The same words twice in a row still have to be read out twice.
  const announce = useCallback((text: string) => setSaid((was) => (was === text ? `${text}\u00a0` : text)), []);

  const fetchToday = useCallback(
    (quiet: boolean) => {
      const n = ++seq.current;
      if (!quiet) {
        setLoad({ kind: 'loading' });
        setSaid(null);
        busy.current.clear();
        setSent([]);
        put([]);
      }
      todaySource.get(spaceId).then(
        (r) => {
          if (n !== seq.current) return;
          // Life switched off while open: the app hides the tab; here just show nothing.
          if (r.on === false) setLoad({ kind: 'error' });
          else {
            const fresh = todayCards(r);
            listed.current = new Set(fresh.map((c) => c.moment_id));
            const next = mergeCards(shown.current, fresh, busy.current);
            const count = next.filter(needs).length;
            if (count !== counted.current && !busy.current.size) setSaid(null);
            counted.current = count;
            put(next);
            setLoad({ kind: 'ok', today: r, at: Date.now() });
          }
        },
        () => {
          if (n === seq.current && !quiet) setLoad({ kind: 'error' });
        },
      );
    },
    [spaceId, put, needs],
  );

  // ── What a card tells Today ─────────────────────────────────────────────────────────────────
  const leave = useCallback(
    (id: string) => {
      listed.current.delete(id);
      const next = shown.current.filter((c) => c.moment_id !== id);
      counted.current = next.filter(needs).length;
      put(next);
    },
    [put, needs],
  );
  const onCard = useCallback(
    (next: PrepCard) => {
      const id = next.moment_id;
      if (!onToday(next)) leave(id);
      else if (shown.current.some((c) => c.moment_id === id)) {
        listed.current.add(id);
        const list = shown.current.map((c) => (c.moment_id === id ? next : c));
        counted.current = list.filter(needs).length;
        put(list);
      }
      // Coming up and Done quietly follow, and an answer from before this tap counts for nothing.
      fetchToday(true);
    },
    [fetchToday, leave, put, needs],
  );
  const onGone = useCallback(
    (card: PrepCard) => {
      leave(card.moment_id);
      fetchToday(true);
    },
    [fetchToday, leave],
  );
  const onStale = useCallback(
    (card: PrepCard) => {
      lifeApi.read(card.moment_id).then(
        (next) => (next ? onCard(next) : fetchToday(true)),
        () => fetchToday(true),
      );
    },
    [fetchToday, onCard],
  );
  const onBusy = useCallback(
    (id: string, on: boolean) => {
      if (on) busy.current.add(id);
      // It only stayed for the person: the server had let it go already.
      else if (busy.current.delete(id) && !listed.current.has(id)) leave(id);
    },
    [leave],
  );

  const onNeedsYou = useCallback(
    (id: string, on: boolean | null) => {
      if ((asks.current.get(id) ?? null) === on) return;
      if (on === null) asks.current.delete(id);
      else asks.current.set(id, on);
      counted.current = shown.current.filter(needs).length;
      put([...shown.current]);
    },
    [put, needs],
  );
  const onSent = useCallback((card: PrepCard, text: string) => {
    const cardsNow = shown.current;
    setSent((was) => {
      const rows = was.filter((r) => r.card.moment_id !== card.moment_id);
      const ids = withSent(cardsNow, rows).map((x) => x.id);
      const at = ids.indexOf(card.moment_id);
      return at < 0 ? was : [...rows, { card, text, above: ids.slice(0, at), below: ids.slice(at + 1) }];
    });
  }, []);

  // A card that leaves with the focus in it hands it to the card that takes its place, else to the page's heading.
  const h1 = useRef<HTMLHeadingElement>(null);
  const focusAfter = useFocusAfterRender();
  const cardEl = (id: string) => document.querySelector<HTMLElement>(`[data-prep-card="${CSS.escape(id)}"] [data-life-card]`);
  const touched = useRef<string | null>(null);
  const order = useRef<string[]>([]);
  useLayoutEffect(() => {
    const was = order.current;
    const ids = cards.map((c) => c.moment_id);
    order.current = ids;
    const id = touched.current;
    if (!id || ids.includes(id)) return;
    touched.current = null;
    if (document.activeElement && document.activeElement !== document.body) return;
    const after = was.slice(was.indexOf(id) + 1).find((x) => ids.includes(x)) ?? ids[ids.length - 1];
    ((after && cardEl(after)) || h1.current)?.focus();
  }, [cards]);

  useEffect(() => fetchToday(false), [fetchToday]);
  // The SSE hook: any `life` event in this space refreshes Today in place.
  useLifeEvents(spaceId, () => fetchToday(true));

  useEffect(() => {
    if (load.kind !== 'loading') return setShowShells(false);
    const t = window.setTimeout(() => setShowShells(true), SHELL_DELAY_MS);
    return () => window.clearTimeout(t);
  }, [load.kind]);

  // The countdown moves with the clock, from the server's `now`.
  useEffect(() => {
    const t = window.setInterval(() => setTick((n) => n + 1), 30_000);
    return () => window.clearInterval(t);
  }, []);

  const fill = (text: string) => {
    setDraft(text);
    setTellNote(null);
    composer.current?.focus();
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const text = draft.trim();
    if (!text) return;
    if (!onTell) {
      setTellNote('I can’t take notes here yet. Your words stay in the box.');
      return;
    }
    try {
      await onTell(text);
      setDraft('');
      setTellNote('Got it. I’ll prepare it and show you here.');
    } catch {
      setTellNote('That didn’t go through. Try again.');
    }
  };

  const today = load.kind === 'ok' ? load.today : null;
  const now = today ? new Date(Date.parse(today.now) + (Date.now() - (load.kind === 'ok' ? load.at : 0))).toISOString() : '';
  void tick;
  const mode = today ? todayMode(today) : null;
  const live = today ? today.live.filter((l) => liveShown(l, now)) : [];
  const ready = cards.filter(needs).length;
  const items = withSent(cards, sent);
  const status = load.kind === 'loading' ? 'Loading Today' : load.kind === 'error' ? 'Today didn’t load.' : (said ?? readyLine(ready).bold);

  const pad = phone ? 'px-4' : 'px-8';
  const startFlow = ob && ob.step !== 'done' ? () => setFlow('all') : undefined;
  const resume =
    ob && showResume(ob) && !chipHidden ? (
      <ResumeChip
        ob={ob}
        onContinue={() => setFlow('all')}
        onHide={() => {
          hideResume(spaceId);
          setChipHidden(true);
        }}
      />
    ) : null;
  const page = (
    <div
      data-life-today
      className={`h-full min-h-0 flex-col bg-canvas text-ink ${flow && ob ? 'hidden' : 'flex'}`}
      onFocusCapture={(e) => {
        touched.current = (e.target as HTMLElement).closest<HTMLElement>('[data-prep-card]')?.dataset.prepCard ?? null;
      }}
    >
      {phone ? (
        <header className="flex h-14 shrink-0 items-center gap-1 border-b border-hairline px-1">
          <button type="button" aria-label="Menu" onClick={onOpenMenu} className="kw-focus grid h-11 w-11 place-items-center rounded-2xl text-muted">
            <Menu size={20} aria-hidden />
          </button>
          <h1 ref={h1} tabIndex={-1} className="flex-1 pl-1 text-ui font-semibold outline-none">
            Today
          </h1>
          <button type="button" aria-label="Settings" onClick={onOpenSettings} className="kw-focus grid h-11 w-11 place-items-center rounded-2xl text-muted">
            <SlidersHorizontal size={20} aria-hidden />
          </button>
        </header>
      ) : (
        <header className="flex h-16 shrink-0 items-center border-b border-hairline px-8">
          <h1 ref={h1} tabIndex={-1} className="flex-1 text-title font-semibold outline-none">
            Today
          </h1>
          {onOpenSettings ? (
            <button type="button" onClick={onOpenSettings} className="kw-focus inline-flex h-10 items-center gap-2 rounded-2xl px-3 text-ui text-ink2">
              <SlidersHorizontal size={18} aria-hidden />
              Life settings
            </button>
          ) : null}
        </header>
      )}
      <p className="sr-only" aria-live="polite" role="status">
        {status}
      </p>
      <div className={`min-h-0 flex-1 overflow-y-auto ${pad} ${phone ? 'pb-28 pt-5' : 'pb-32 pt-8'}`}>
        <div className={phone ? '' : 'mx-auto max-w-[1180px]'}>
          {load.kind === 'ok' ? resume : null}
          {load.kind === 'loading' ? (
            showShells ? <Shells phone={phone} /> : null
          ) : load.kind === 'error' || !today ? (
            <ErrorCard onRetry={() => fetchToday(false)} />
          ) : mode === 'empty' && !items.length ? (
            <EmptyToday today={today} phone={phone} onExample={fill} onConnectCalendar={onConnectCalendar} onStart={ob && showStart(ob) ? startFlow : undefined} resuming={!!resume} />
          ) : (
            <>
              <Greeting today={today} phone={phone} ready={ready} />
              {live.map((l) => (
                <LiveStrip key={l.moment_id} item={l} now={now} tz={today.tz} phone={phone} onRunningLate={() => fill(`I’m running late for ${l.title}`)} />
              ))}
              <div className={phone ? 'mt-6 space-y-8' : 'mt-8 grid grid-cols-[minmax(0,1fr)_380px] items-start gap-6'}>
                <div className="space-y-8">
                  {cards.length ? (
                    <section aria-labelledby="life-ready">
                      <SectionHead id="life-ready" title="Ready for you" count={ready} right={ready ? 'You just say yes' : undefined} />
                      <div className="space-y-3">
                        {items.map((x) =>
                          x.sent ? (
                            <SentCard key={x.id} card={x.card} text={x.sent} />
                          ) : (
                            <PrepCardSlot
                              key={x.id}
                              card={x.card}
                              onChange={onCard}
                              onGone={onGone}
                              onStale={onStale}
                              onAnnounce={announce}
                              onBusy={onBusy}
                              onNeedsYou={onNeedsYou}
                              onSent={onSent}
                              onReconnect={ob ? (from) => setFlow({ from }) : undefined}
                            />
                          ),
                        )}
                      </div>
                    </section>
                  ) : (
                    <div className="space-y-3">
                      {items.map((x) => (x.sent ? <SentCard key={x.id} card={x.card} text={x.sent} /> : null))}
                      <CaughtUp today={today} />
                    </div>
                  )}
                </div>
                <div className="space-y-8">
                  {today.coming.length ? <ComingUp items={today.coming} /> : null}
                  {today.done_quietly.length ? <DoneQuietlyList items={today.done_quietly} open={!phone} /> : null}
                </div>
              </div>
            </>
          )}
        </div>
      </div>
      <form onSubmit={submit} className={`shrink-0 ${pad} pb-4 pt-2`} aria-label="Tell kwant what’s coming">
        <div className={phone ? '' : 'mx-auto max-w-[720px]'}>
          {tellNote ? (
            <p className="mb-2 text-meta text-muted" data-tell-note>
              {tellNote}
            </p>
          ) : null}
          <label className="flex h-[52px] items-center gap-2 rounded-3xl bg-surface-raised pl-4 pr-1.5 ring-1 ring-hairline focus-within:ring-2 focus-within:ring-focus">
            <Sparkles size={18} aria-hidden className="shrink-0 text-accent-ink" />
            <span className="sr-only">Tell kwant what’s coming</span>
            <input
              ref={composer}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder="Tell kwant what’s coming"
              className="min-w-0 flex-1 bg-transparent text-body text-ink placeholder:text-muted focus:outline-none"
            />
            <button
              type="submit"
              aria-label="Tell kwant"
              disabled={!draft.trim()}
              className={`kw-focus grid shrink-0 place-items-center rounded-2xl bg-accent-soft text-accent-ink disabled:opacity-50 ${phone ? 'h-11 w-11' : 'h-10 w-10'}`}
            >
              <ArrowUp size={18} aria-hidden />
            </button>
          </label>
        </div>
      </form>
    </div>
  );
  // Today stays as it is under Get to know you: a card that counts down or holds typed words is still there afterwards.
  return (
    <>
      {page}
      {flow && ob ? (
        <GetToKnowYou
          spaceId={spaceId}
          phone={phone}
          start={ob}
          defaultName={today?.hello.name ?? undefined}
          only={flow === 'all' ? undefined : 'apps'}
          onClose={(o) => {
            const from = flow === 'all' ? null : flow.from;
            setOb(o);
            setFlow(null);
            focusAfter(() => (from && cardEl(from)) || h1.current, { preventScroll: !from });
            fetchToday(true);
            if (afterFlow.current) {
              const then = afterFlow.current;
              afterFlow.current = null;
              window.setTimeout(then, 0);
            }
          }}
          renderFound={({ onDone, headingRef, ob: shown, setPrimaryLabel }) => (
            <FoundStep
              spaceId={spaceId}
              phone={phone}
              headingRef={headingRef}
              tiles={shown.tiles}
              setPrimaryLabel={setPrimaryLabel}
              onSeeAll={
                onOpenSettings
                  ? () => {
                      openAboutYouNext();
                      afterFlow.current = onOpenSettings;
                      onDone();
                    }
                  : undefined
              }
              onTry={(text) => {
                afterFlow.current = () => fill(text);
                onDone();
              }}
            />
          )}
        />
      ) : null}
    </>
  );
}

// ---------------------------------------------------------------------------
// The pixel star and moon on the buddy tile (the mockup's glyphs; AvatarMood has neither yet)

export function PixelStar({ size = 14 }: { size?: number }) {
  const rows: [number, number, number][] = [[4, 0, 1], [3, 1, 3], [0, 2, 9], [1, 3, 7], [2, 4, 5], [2, 5, 2], [5, 5, 2], [1, 6, 2], [6, 6, 2]];
  return (
    <svg data-mood-glyph="star" viewBox="0 0 9 8" width={size} height={(size * 8) / 9} aria-hidden shapeRendering="crispEdges" className="fill-[var(--kw-bot-yellow)]">
      {rows.map(([x, y, w]) => (
        <rect key={`${x}-${y}`} x={x} y={y} width={w} height={1} />
      ))}
    </svg>
  );
}

export function PixelMoon({ size = 14 }: { size?: number }) {
  const rows: [number, number, number][] = [[3, 0, 4], [2, 1, 2], [1, 2, 2], [1, 3, 2], [1, 4, 2], [1, 5, 2], [2, 6, 2], [7, 6, 1], [3, 7, 5]];
  return (
    <svg data-mood-glyph="moon" viewBox="0 0 9 9" width={size} height={size} aria-hidden shapeRendering="crispEdges" className="fill-[var(--kw-bot-yellow)]">
      {rows.map(([x, y, w]) => (
        <rect key={`${x}-${y}`} x={x} y={y} width={w} height={1} />
      ))}
    </svg>
  );
}

function Buddy({ size, glyph }: { size: number; glyph: 'star' | 'moon' }) {
  return (
    <span className="relative inline-grid shrink-0 place-items-center rounded-[var(--kw-r-md)] bg-surface-raised ring-1 ring-hairline" style={{ width: size, height: size }}>
      <ModernAvatar role="brand" name="kwant" size={Math.round(size * 0.78)} mood={glyph === 'star' ? 'finished' : 'idle'} face="mood" lineKind="none" />
      <span className="absolute -right-1 -top-1">{glyph === 'star' ? <PixelStar /> : <PixelMoon />}</span>
    </span>
  );
}

// ---------------------------------------------------------------------------

function Greeting({ today, phone, ready }: { today: LifeToday; phone: boolean; ready: number }) {
  const r = readyLine(ready);
  const caught = ready === 0;
  return (
    <section aria-label="Greeting" className="flex items-start gap-4">
      <Buddy size={phone ? 56 : 64} glyph={caught ? 'moon' : 'star'} />
      <div className="min-w-0">
        <h2 className={`font-semibold [text-wrap:balance] [overflow-wrap:anywhere] ${phone ? 'text-title' : 'text-display'}`}>
          {greeting(today.now, today.tz, today.hello.name)}
        </h2>
        <p className="mt-1 flex flex-wrap items-baseline gap-x-1.5 text-ui text-muted" data-date-line>
          <span className="whitespace-nowrap">{dateLine(today.now, today.tz)}</span>{' '}
          {/* The bar rides with the count, so on a phone it leads line 2 instead of dangling at the end of line 1. */}
          <span className="min-w-0 whitespace-nowrap">
            <span aria-hidden>|</span>{' '}
            {/* With large text the words wrap, or this line pushes the cards off the screen. */}
            <span className="whitespace-normal">
              <strong className="font-semibold text-ink">{r.bold}</strong>
              {r.rest}
            </span>
          </span>
        </p>
        {today.hello.brag && !caught ? (
          <p className="mt-2 flex items-start gap-1.5 text-ui text-ink2">
            <Sparkles size={15} aria-hidden className="mt-0.5 shrink-0 text-[var(--kw-bot-yellow)]" />
            <span>{today.hello.brag}</span>
          </p>
        ) : null}
      </div>
    </section>
  );
}

/** Map links come from the server; only https ones become links (never javascript: or other schemes). */
const safeHref = (u: string | undefined) => (u && /^https:\/\//i.test(u) ? u : undefined);

const FIND_LINK = 'kw-focus inline-flex min-h-[44px] flex-1 items-center justify-center whitespace-nowrap rounded-full bg-surface-raised px-3 font-semibold text-ink no-underline ring-1 ring-hairline';

function LiveStrip({ item, now, tz, phone, onRunningLate }: { item: LiveItem; now: string; tz: string; phone: boolean; onRunningLate: () => void }) {
  const mins = minutesToLeave(now, tz, item.leave_by);
  const drive = driveText(item.drive_min);
  const park = parkingText(item.parking);
  const weather = weatherText(item.weather);
  const amber = !!item.changed;
  const find = item.parking && item.parking.status === 'none' ? item.parking.find : undefined;
  const tone = amber ? 'bg-warn-soft ring-warn/35' : 'bg-working-soft ring-working/35';
  const ink = amber ? 'text-warn' : 'text-working';
  const buttons = (
    <div className={`flex gap-2 ${phone ? 'mt-3' : 'shrink-0'}`}>
      <a
        href={safeHref(item.go.google)}
        target="_blank"
        rel="noreferrer"
        className={`kw-focus inline-flex items-center justify-center gap-1.5 rounded-2xl bg-ok px-4 text-ui font-semibold text-canvas ${phone ? 'h-11 flex-1' : 'h-10'}`}
      >
        <Navigation size={16} aria-hidden />
        Go
      </a>
      <button
        type="button"
        onClick={onRunningLate}
        className={`kw-focus inline-flex items-center justify-center rounded-2xl bg-surface-raised px-4 text-ui font-semibold text-ink ring-1 ring-hairline ${phone ? 'h-11 flex-1' : 'h-10'}`}
      >
        Running late
      </button>
    </div>
  );
  return (
    <section data-live-strip={item.moment_id} aria-label={`${item.title}. Leave by ${item.leave_by}`} className={`mt-6 rounded-[var(--kw-r-lg)] p-3 ring-1 ${tone}`}>
      <div className={`flex gap-3 ${phone ? 'items-start' : 'min-h-[52px] items-center'}`}>
        {mins != null ? (
          <div className="grid h-14 w-14 shrink-0 place-items-center rounded-[var(--kw-r-md)] bg-surface-raised text-center leading-none">
            <span className={`text-display font-semibold tabular-nums ${ink}`}>{mins}</span>
            <span className={`-mt-2 text-meta ${ink}`}>min</span>
          </div>
        ) : null}
        <div className="min-w-0 flex-1">
          <p className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">
            {item.title}. Leave by <span className={ink}>{item.leave_by}</span>
          </p>
          {item.changed ? <p className="text-meta text-warn">{item.changed}</p> : null}
          <ul className="mt-1 flex flex-wrap gap-x-3 gap-y-1 text-meta text-ink2">
            {drive ? (
              <li className="inline-flex items-center gap-1">
                <Car size={14} aria-hidden className="text-muted" />
                {drive}
              </li>
            ) : null}
            {park ? (
              <li className="inline-flex items-center gap-1" data-parking={park.kind}>
                <SquareParking size={14} aria-hidden className="text-muted" />
                {park.text}
              </li>
            ) : null}
            {find ? (
              <li className="w-full" data-find-parking>
                <span>Find parking</span>
                <span className="mt-1 flex gap-2">
                  <a className={FIND_LINK} href={safeHref(find.google)} target="_blank" rel="noreferrer">
                    Google Maps
                  </a>
                  <a className={FIND_LINK} href={safeHref(find.apple)} target="_blank" rel="noreferrer">
                    Apple Maps
                  </a>
                </span>
              </li>
            ) : null}
            {weather ? (
              <li className="inline-flex items-center gap-1">
                <CloudRain size={14} aria-hidden className="text-muted" />
                {weather}
                <span className="text-muted">· {WEATHER_CREDIT}</span>
              </li>
            ) : null}
          </ul>
        </div>
        {phone ? null : buttons}
      </div>
      {phone ? buttons : null}
    </section>
  );
}

function SectionHead({ id, title, count, right }: { id: string; title: string; count?: number; right?: string }) {
  return (
    <div className="mb-3 flex items-center gap-2">
      <h2 id={id} className="text-title font-semibold">
        {title}
      </h2>
      {count ? <span className="rounded-full bg-accent-tint px-2 py-0.5 text-meta font-semibold text-accent-ink">{count}</span> : null}
      {right ? <span className="ml-auto text-meta text-muted">{right}</span> : null}
    </div>
  );
}

const LETTER_COLOUR: Record<string, string> = {
  A: 'bg-[var(--kw-bot-coral)]',
  M: 'bg-[var(--kw-bot-cyan)]',
  O: 'bg-[var(--kw-bot-blue)]',
  L: 'bg-[var(--kw-bot-mint)]',
  K: 'bg-[var(--kw-bot-yellow)]',
  S: 'bg-[var(--kw-bot-violet)]',
};
const LETTER_FALLBACK = ['bg-[var(--kw-bot-coral)]', 'bg-[var(--kw-bot-cyan)]', 'bg-[var(--kw-bot-blue)]', 'bg-[var(--kw-bot-mint)]', 'bg-[var(--kw-bot-yellow)]', 'bg-[var(--kw-bot-violet)]'];
const letterColour = (l: string) => LETTER_COLOUR[l.toUpperCase()] ?? LETTER_FALLBACK[(l.toUpperCase().charCodeAt(0) || 0) % LETTER_FALLBACK.length];

function ComingRow({ it }: { it: ComingItem }) {
  const first = it.people[0];
  const more = it.people.length - 1;
  const later = shortDate(it.ready_on);
  return (
    <li data-coming={it.moment_id} className="flex items-center gap-3 px-4 py-3">
      <span className="w-7 shrink-0 text-center text-title font-semibold tabular-nums">{dayOf(it.date)}</span>
      {first ? (
        <span className="relative shrink-0">
          <span aria-hidden className={`grid h-6 w-6 place-items-center rounded-[var(--kw-r-avatar)] text-meta font-bold text-[var(--kw-bot-face-ink)] ${letterColour(first)}`}>
            {first}
          </span>
          {more > 0 ? (
            <span className="absolute -bottom-1.5 -left-2 grid h-[18px] min-w-[18px] place-items-center rounded-full bg-sunken px-1 text-meta font-semibold text-ink2 ring-2 ring-[rgb(var(--kw-raised-rgb))]">
              +{more}
            </span>
          ) : null}
        </span>
      ) : null}
      <div className="min-w-0 flex-1">
        <p className="text-ui font-semibold [text-wrap:balance] [overflow-wrap:anywhere]">{it.title}</p>
        {it.note ? <p className="text-meta text-muted">{it.note}</p> : null}
      </div>
      {it.state === 'preparing' ? (
        <span className="shrink-0 rounded-full bg-working-soft px-2 py-0.5 text-meta font-semibold text-working">preparing</span>
      ) : it.state === 'ready' ? (
        <span className="inline-flex shrink-0 items-center gap-1 text-meta font-semibold text-ok">
          <Check size={14} aria-hidden />
          ready
        </span>
      ) : later ? (
        <span className="shrink-0 text-meta text-muted">{later}</span>
      ) : null}
    </li>
  );
}

function ComingUp({ items }: { items: ComingItem[] }) {
  const groups = comingByMonth(items);
  return (
    <section aria-labelledby="life-coming">
      <SectionHead id="life-coming" title="Coming up" right="Next 90 days" />
      <div className="overflow-hidden rounded-[var(--kw-r-lg)] bg-surface-raised ring-1 ring-hairline">
        {groups.map((g) => (
          <div key={g.key} data-month={g.key}>
            <p className="px-4 pb-1 pt-3 text-meta font-semibold text-muted">{g.month}</p>
            <ul>
              {g.items.map((it) => (
                <ComingRow key={it.moment_id} it={it} />
              ))}
            </ul>
          </div>
        ))}
      </div>
    </section>
  );
}

function DoneQuietlyList({ items, open }: { items: DoneQuietly[]; open: boolean }) {
  return (
    <details data-done-quietly open={open} className="group rounded-[var(--kw-r-lg)] bg-surface-raised ring-1 ring-hairline">
      <summary className="kw-focus flex min-h-[44px] cursor-pointer list-none items-center gap-2 rounded-[var(--kw-r-lg)] px-4 py-3 [&::-webkit-details-marker]:hidden">
        <CircleCheck size={16} aria-hidden className="text-ok" />
        <span className="text-ui font-semibold">Done quietly</span>
        <span className="ml-auto text-meta text-muted">{doneCount(items.length)}</span>
        <ChevronDown size={16} aria-hidden className="text-muted transition-transform duration-[var(--kw-dur-quick)] group-open:rotate-180" />
      </summary>
      <ul className="space-y-3 px-4 pb-4">
        {items.map((d) => (
          <li key={d.receipt_id} className="flex gap-2">
            <Check size={14} aria-hidden className="mt-1 shrink-0 text-ok" />
            <div className="min-w-0">
              <p className="text-ui text-ink">{d.summary}</p>
              {d.detail ? <p className="text-meta text-muted">{d.detail}</p> : null}
            </div>
          </li>
        ))}
      </ul>
    </details>
  );
}

function CaughtUp({ today }: { today: LifeToday }) {
  return (
    <section data-caught-up aria-labelledby="life-caught-up" className="rounded-[var(--kw-r-lg)] bg-surface-raised p-4 ring-1 ring-hairline">
      <div className="flex items-start gap-3">
        <span aria-hidden className="grid h-8 w-8 shrink-0 place-items-center rounded-full bg-accent-tint text-accent-ink">
          <PixelMoon size={14} />
        </span>
        <div className="min-w-0">
          <h2 id="life-caught-up" className="text-ui font-semibold">
            All caught up
          </h2>
          <p className="mt-0.5 text-meta text-muted">{nextLine(today.hello.next)}</p>
        </div>
      </div>
      <div className="mt-4 flex items-center gap-2">
        <span className="flex gap-1">
          <ModernAvatar role="research" name="Nomad" size={24} mood="resting" />
          <ModernAvatar role="designer" name="Confetti" size={24} mood="resting" />
          <ModernAvatar role="tech_lead" name="Tempo" size={24} mood="resting" />
        </span>
        <span className="text-meta text-muted">Your helpers are resting.</span>
      </div>
    </section>
  );
}

const KIND_TILE: Record<string, { Icon: typeof Plane; tone: string }> = {
  trip: { Icon: Plane, tone: 'bg-working-soft text-working' },
  birthday: { Icon: Cake, tone: 'bg-bad-soft text-bad' },
  appointment: { Icon: MapPin, tone: 'bg-ok-soft text-ok' },
  renewal: { Icon: Receipt, tone: 'bg-accent-tint text-accent-ink' },
  return_by: { Icon: Package, tone: 'bg-working-soft text-working' },
  parked: { Icon: SquareParking, tone: 'bg-ok-soft text-ok' },
};

function KindTile({ kind }: { kind: string }) {
  const t = KIND_TILE[kind];
  if (!t) return null;
  return (
    <span aria-hidden className={`grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] ${t.tone}`}>
      <t.Icon size={18} />
    </span>
  );
}

function EmptyToday({
  today,
  phone,
  onExample,
  onConnectCalendar,
  onStart,
  resuming = false,
}: {
  today: LifeToday;
  phone: boolean;
  onExample: (t: string) => void;
  onConnectCalendar?: () => void;
  /** Get to know you never started: the start card takes the place of Connect a calendar (design 11). */
  onStart?: () => void;
  /** The Finish later chip is up: it already invites the apps, so the sub-line doesn't repeat it (Mira, #2481 must-fix B). */
  resuming?: boolean;
}) {
  const name = (today.hello.name ?? '').trim();
  return (
    <section data-life-empty aria-labelledby={onStart ? 'ob-start' : 'life-empty'} className="flex flex-col items-center text-center">
      {onStart ? (
        <>
          <StartCard phone={phone} onStart={onStart} />
          <p className="mt-5 text-ui text-ink2">Or tell me one thing that’s coming up.</p>
        </>
      ) : (
        <>
          <Buddy size={phone ? 72 : 88} glyph="star" />
          <h2 id="life-empty" className={`mt-4 font-semibold [text-wrap:balance] ${phone ? 'text-title' : 'text-display'}`}>
            {name ? `Hi ${name}. What’s coming up?` : 'Hi. What’s coming up?'}
          </h2>
          <p className="mt-2 max-w-[520px] text-body text-ink2">
            {resuming ? 'Tell me one thing. I’ll prepare it and you just say yes.' : 'Tell me one thing, or connect your calendar. I’ll prepare it and you just say yes.'}
          </p>
        </>
      )}
      {onConnectCalendar && !onStart ? (
        <button type="button" onClick={onConnectCalendar} className="kw-button kw-button-primary mt-4 min-h-[44px] w-auto self-center">
          <CalendarPlus size={16} aria-hidden />
          Connect a calendar
        </button>
      ) : null}
      {/* The start card's flow ends with these examples, so they aren't here as well (Mira, "One voice"). */}
      {onStart ? null : (
        <div className="mt-4 flex flex-wrap justify-center gap-2">
          {LIFE_EXAMPLES.map((ex) => (
            <button key={ex} type="button" onClick={() => onExample(ex)} className="kw-focus inline-flex min-h-[44px] items-center gap-1.5 rounded-full bg-surface-raised px-4 text-ui text-ink ring-1 ring-hairline">
              <Sparkles size={14} aria-hidden className="text-accent-ink" />
              {ex}
            </button>
          ))}
        </div>
      )}
      <ul className={`mt-6 grid w-full gap-3 text-left ${phone ? 'grid-cols-1' : 'max-w-[860px] grid-cols-3'}`}>
        {LIFE_KINDS.map((k) => (
          <li key={k.key} data-kind={k.key} className="flex items-start gap-3 rounded-[var(--kw-r-lg)] bg-surface-raised p-4 ring-1 ring-hairline">
            <KindTile kind={k.key} />
            <div className="min-w-0">
              <p className="text-ui font-semibold">{k.name}</p>
              <p className="mt-0.5 text-meta text-muted">{k.line}</p>
            </div>
          </li>
        ))}
      </ul>
      <p className="mt-6 text-meta text-muted">{LIFE_PROMISE}</p>
    </section>
  );
}

function Shells({ phone }: { phone: boolean }) {
  return (
    <div aria-hidden data-life-loading className={phone ? 'space-y-8' : 'grid grid-cols-[minmax(0,1fr)_380px] gap-6'}>
      <div>
        <SectionHead id="life-ready-shell" title="Ready for you" />
        <div className="space-y-3">
          <div className="h-[120px] rounded-[var(--kw-r-lg)] bg-sunken" />
          <div className="h-[120px] rounded-[var(--kw-r-lg)] bg-sunken" />
        </div>
      </div>
      <div>
        <SectionHead id="life-coming-shell" title="Coming up" />
        <div className="h-[120px] rounded-[var(--kw-r-lg)] bg-sunken" />
      </div>
    </div>
  );
}

function ErrorCard({ onRetry }: { onRetry: () => void }) {
  return (
    <section data-life-error className="rounded-[var(--kw-r-lg)] bg-surface-raised p-5 ring-1 ring-hairline">
      <p className="text-ui font-semibold">Today didn’t load.</p>
      <button type="button" onClick={onRetry} className="kw-button kw-button-quiet kw-button-edge mt-3 min-h-[44px]">
        Try again
      </button>
    </section>
  );
}
