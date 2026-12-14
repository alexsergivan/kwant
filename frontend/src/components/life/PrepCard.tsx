// kwant Life F2, the Prep card (spec.md §5.1-5.2, §11 F2; design/design.md, mockups 04 and 10). One card per
// Moment: noticed, preparing, ready (with changed, unsure and needs-you), accepted, doing, done, snoozed, never.
// A fact without a signal_id is never drawn (life/prepCard.ts lineBits). Nothing outward happens before Looks good,
// and Looks good sends the card's version, so a stale card gets 409 and the new one instead of a wrong yes.
import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  ArrowUp,
  Bell,
  BedDouble,
  CalendarDays,
  Cake,
  Car,
  Check,
  Circle,
  CircleDot,
  Clock,
  Gift,
  IdCard,
  Info,
  Link as LinkIcon,
  Luggage,
  Mail,
  MoonStar,
  NotebookPen,
  Plane,
  RotateCcw,
  Sparkles,
  SquareParking,
  Stethoscope,
  TriangleAlert,
  Umbrella,
  BellOff,
  type LucideIcon,
} from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import { Sticker } from '../Sticker';
import { usePhoneLayout } from '../../usePhoneLayout';
import { useAfterRender } from '../../focusAfterRender';
import { KIND_HELPER, KIND_TONE, KIND_WORD, LifeError, acceptedCounts, afterYesText, lifeApi, lineBits, lineText, shownLines, shownQuotes, type LineBit } from '../../life/prepCard';
import type { NotNowUntil, PrepCard as Card, PrepLine, PrepReceipt } from '../../life/prepTypes';
import { NotNowMenu, QuoteBlock, StepsSheet, WhySheet, reduceMotion } from './PrepSheets';

type Icon = LucideIcon;

/** Line and receipt icons by name. Names only: an emoji from the server is never drawn. */
export const LINE_ICONS: Record<string, Icon> = {
  plane: Plane,
  bed: BedDouble,
  clock: Clock,
  luggage: Luggage,
  'id-card': IdCard,
  mail: Mail,
  link: LinkIcon,
  car: Car,
  parking: SquareParking,
  gift: Gift,
  cake: Cake,
  bell: Bell,
  calendar: CalendarDays,
  notebook: NotebookPen,
  umbrella: Umbrella,
  sparkles: Sparkles,
};

const KIND_ICON: Record<Card['kind'], Icon> = {
  trip: Plane,
  birthday_mine: Cake,
  birthday_theirs: Gift,
  appointment: Stethoscope,
  renewal: RotateCcw,
  return_by: RotateCcw,
  parked: SquareParking,
};

const TILE: Record<string, string> = {
  working: 'bg-working-soft text-working',
  bad: 'bg-bad-soft text-bad',
  ok: 'bg-ok-soft text-ok',
  warn: 'bg-warn-soft text-warn',
  accent: 'bg-accent-tint text-accent-ink',
};

const PILL: Record<string, string> = {
  draft: 'kw-chip',
  later: 'kw-chip',
  ask: 'kw-chip kw-chip-warn',
  need: 'kw-chip kw-chip-warn',
  auto: 'kw-chip kw-chip-ok',
  work: 'kw-chip kw-chip-info',
  ready: 'kw-chip kw-chip-accent',
};

const UNDO_MS = 10_000;

export interface PrepCardProps {
  card: Card;
  /** The server sent a new card (after an action). */
  onChange?: (card: Card) => void;
  /** The card left Today (snoozed or never, once its Undo time is over). */
  onGone?: (card: Card) => void;
  /** Noticed: "Prepare now". No spec route yet, so the button shows only when Today gives one. */
  onPrepareNow?: (card: Card) => void;
  /** 409: the card changed elsewhere; Today should reload it. */
  onStale?: (card: Card, currentVersion: number | null) => void;
  /** Undo window, ms (tests shorten it). */
  undoMs?: number;
}

const Tile: React.FC<{ card: Card; icon?: Icon; tone?: string }> = ({ card, icon, tone }) => {
  const I = icon ?? KIND_ICON[card.kind] ?? Sparkles;
  return (
    <span aria-hidden="true" className={`grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] ${TILE[tone ?? KIND_TONE[card.kind]] ?? TILE.accent}`}>
      <I size={20} />
    </span>
  );
};

const SourceChip: React.FC<{ card: Card; onOpen: () => void }> = ({ card, onOpen }) => (
  <button
    type="button"
    onClick={onOpen}
    aria-haspopup="dialog"
    aria-label={`${card.why.source}. Why am I seeing this?`}
    className="kw-focus relative mt-1 inline-flex h-6 max-w-full items-center gap-1 rounded-full bg-sunken px-2 text-meta text-ink2 hover:text-ink before:absolute before:-inset-y-2.5 before:inset-x-0 before:content-[''] sm:before:hidden"
  >
    <Info size={12} aria-hidden="true" className="shrink-0 text-muted" />
    <span className="min-w-0 truncate">{card.why.source}</span>
    <span aria-hidden="true">…</span>
  </button>
);

const Bits: React.FC<{ bits: LineBit[] }> = ({ bits }) => (
  <>
    {bits.map((b, i) => {
      if (b.t === 'text') return <React.Fragment key={i}>{b.text}</React.Fragment>;
      if (b.t === 'fact')
        return (
          <span key={i} className={`${b.strong ? 'font-semibold text-ink' : ''} ${b.uncertain ? 'underline decoration-warn decoration-dotted underline-offset-2' : ''}`}>
            {b.text}
          </span>
        );
      if (b.t === 'ok')
        return (
          <span key={i} className="inline-flex items-center gap-0.5 whitespace-nowrap text-meta font-medium text-ok">
            <Check size={12} aria-hidden="true" />
            {b.text}
          </span>
        );
      if (b.t === 'pill')
        return (
          <span key={i} className={`${PILL[b.tone] ?? 'kw-chip'} align-middle`}>
            {b.text}
          </span>
        );
      return (
        <a key={i} href={b.href} target="_blank" rel="noopener noreferrer" className="kw-focus rounded-sm text-accent-ink underline underline-offset-2">
          {b.text}
        </a>
      );
    })}
  </>
);

const LineRow: React.FC<{ line: PrepLine; out?: boolean }> = ({ line, out }) => {
  const bits = lineBits(line);
  if (!bits) return null;
  const failed = line.state === 'failed';
  const I = failed ? TriangleAlert : LINE_ICONS[line.icon ?? ''] ?? CircleDot;
  return (
    <li className={`flex gap-2.5 py-1 text-ui text-ink2 ${out ? 'text-muted line-through' : ''}`} data-life-line={line.step}>
      <I size={16} aria-hidden="true" className={`mt-0.5 shrink-0 ${failed ? 'text-warn' : 'text-muted'}`} />
      <span className="min-w-0 [overflow-wrap:anywhere]">
        <Bits bits={bits} />
        {line.note && <span className="block text-meta text-muted no-underline">{line.note}</span>}
      </span>
    </li>
  );
};

/** Preparing and doing: one row per real step, done / now / waiting. */
const StepList: React.FC<{ lines: PrepLine[]; modes?: boolean }> = ({ lines, modes }) => (
  <ul className="mt-3 flex flex-col gap-1">
    {lines.map((l) => {
      const label = l.label || lineText(l);
      if (!label) return null;
      const st = l.state;
      const I = st === 'done' ? Check : st === 'failed' ? TriangleAlert : st === 'now' ? CircleDot : Circle;
      const tone = st === 'done' ? 'text-ok' : st === 'failed' ? 'text-warn' : st === 'now' ? 'text-working' : 'text-muted';
      const word = st === 'done' ? 'done' : st === 'failed' ? 'couldn’t finish' : st === 'now' ? 'working on it' : 'waiting';
      return (
        <li key={l.step} className={`flex items-center gap-2.5 py-0.5 text-ui ${st === 'now' ? 'font-semibold text-ink' : st === 'todo' ? 'text-muted' : 'text-ink2'}`}>
          <I size={16} aria-hidden="true" className={`shrink-0 ${tone}`} />
          <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
            {label}
            <span className="sr-only">, {word}</span>
          </span>
          {modes && (l.mode === 'ask' ? <span className="kw-chip kw-chip-warn shrink-0">asks you first</span> : <span className="kw-chip kw-chip-ok shrink-0">on its own</span>)}
        </li>
      );
    })}
  </ul>
);

const Progress: React.FC<{ done: number; total: number; label: string }> = ({ done, total, label }) => {
  const pct = total > 0 ? Math.max(0, Math.min(100, (done / total) * 100)) : 0;
  return (
    <div role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={total} aria-valuenow={done} className="mt-3 h-1.5 overflow-hidden rounded-full bg-sunken">
      <div className="h-full rounded-full bg-accent transition-[width] duration-300 motion-reduce:transition-none" style={{ width: `${pct}%` }} />
    </div>
  );
};

/** Undo with the 10 s ring; under reduced motion the seconds show as text instead. */
const UndoButton: React.FC<{ until: number; onUndo: () => void; disabled?: boolean; label?: string }> = ({ until, onUndo, disabled, label = 'Undo' }) => {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(t);
  }, []);
  const left = Math.max(0, until - now);
  const secs = Math.ceil(left / 1000);
  const pct = Math.round((left / UNDO_MS) * 100);
  const still = reduceMotion();
  return (
    <button type="button" className="kw-button kw-button-quiet kw-button-edge shrink-0" onClick={onUndo} disabled={disabled} aria-label={`${label}, ${secs} seconds left`}>
      {still ? (
        <span aria-hidden="true" className="text-meta tabular-nums text-muted">
          {secs} s
        </span>
      ) : (
        <span
          aria-hidden="true"
          className="grid h-[22px] w-[22px] place-items-center rounded-full after:block after:h-4 after:w-4 after:rounded-full after:bg-raised after:content-['']"
          style={{ background: `conic-gradient(var(--kw-accent) 0 ${pct}%, var(--kw-sunken) ${pct}% 100%)` }}
        />
      )}
      {label}
    </button>
  );
};

const Helper: React.FC<{ card: Card; size?: number; working?: boolean }> = ({ card, size = 20, working }) => {
  const h = card.helper ?? KIND_HELPER[card.kind];
  return (
    <ModernAvatar
      role={h.role ?? KIND_HELPER[card.kind].role}
      name={h.name}
      kwantId={card.helper?.kwant_id}
      size={size}
      mood={working ? 'working' : undefined}
      moodText={working ? `${h.name} is working on it` : undefined}
    />
  );
};

const receiptIcon = (r: PrepReceipt): Icon => LINE_ICONS[r.icon ?? ''] ?? Check;

const ReceiptAction: React.FC<{ r: PrepReceipt; onSee: () => void; say: (t: string) => void }> = ({ r, onSee, say }) => {
  const a = r.action;
  if (!a) return null;
  const cls = 'kw-button kw-button-quiet kw-button-sm shrink-0 text-accent-ink';
  if (a.href && /^https?:/i.test(a.href))
    return (
      <a className={cls} href={a.href} target="_blank" rel="noopener noreferrer" aria-label={`${a.label}: ${r.summary}`}>
        {a.label}
      </a>
    );
  if ((a.label === 'Share' || a.label === 'Copy') && a.text) {
    const text = a.text;
    const share = async () => {
      try {
        if (a.label === 'Share' && navigator.share) await navigator.share({ text });
        else {
          await navigator.clipboard?.writeText(text);
          say('Copied.');
        }
      } catch {
        /* closed the share sheet */
      }
    };
    return (
      <button type="button" className={cls} onClick={share} aria-label={`${a.label}: ${r.summary}`}>
        {a.label}
      </button>
    );
  }
  return (
    <button type="button" className={cls} onClick={onSee} aria-label={`${a.label}: ${r.summary}`}>
      {a.label}
    </button>
  );
};

export const PrepCard: React.FC<PrepCardProps> = ({ card: given, onChange, onGone, onPrepareNow, onStale, undoMs = UNDO_MS }) => {
  const phone = usePhoneLayout();
  const [card, setCard] = useState<Card>(given);
  const [busy, setBusy] = useState(false);
  const [say, setSay] = useState('');
  const [error, setError] = useState('');
  const [mode, setMode] = useState<'view' | 'change'>('view');
  const [leftOut, setLeftOut] = useState<Set<string>>(() => new Set());
  const [draftOut, setDraftOut] = useState<Set<string>>(() => new Set());
  const [words, setWords] = useState('');
  const [sheet, setSheet] = useState<null | 'why' | 'steps'>(null);
  // Snooze and Never wait out their Undo here before they're sent (there is no un-snooze route).
  const [pending, setPending] = useState<null | { until: NotNowUntil; at: number }>(null);
  const [acceptedAt, setAcceptedAt] = useState<number | null>(null);
  const titleId = useId();
  const wordsRef = useRef<HTMLInputElement>(null);
  const afterRender = useAfterRender();

  useEffect(() => {
    setCard(given);
    setMode('view');
  }, [given]);

  const fail = useCallback(
    (e: unknown) => {
      if (e instanceof LifeError && e.status === 409) {
        setError(e.message);
        onStale?.(card, e.currentVersion);
      } else setError(e instanceof Error && e.message ? e.message : 'That didn’t work. Nothing changed.');
    },
    [card, onStale],
  );

  const run = useCallback(
    async (fn: () => Promise<Card | null>, after?: (c: Card | null) => void) => {
      setBusy(true);
      setError('');
      try {
        const next = await fn();
        if (next) {
          setCard(next);
          onChange?.(next);
        }
        after?.(next);
      } catch (e) {
        fail(e);
      } finally {
        setBusy(false);
      }
    },
    [fail, onChange],
  );

  const accept = (out: Set<string>) =>
    run(
      () => lifeApi.accept(card.moment_id, card.version, [...out]),
      () => {
        setAcceptedAt(Date.now() + undoMs);
        setSay(`${KIND_WORD[card.kind]} accepted. Undo for ${Math.round(undoMs / 1000)} seconds.`);
      },
    );

  // Not now: the card folds at once; the request goes after the Undo time (or when the card leaves the page).
  const pendingRef = useRef(pending);
  pendingRef.current = pending;
  const sendNotNow = useCallback(
    (until: NotNowUntil) => {
      setPending(null);
      void lifeApi
        .notNow(card.moment_id, until)
        .then((next) => {
          if (next) onChange?.(next);
          onGone?.(next ?? card);
        })
        .catch(fail);
    },
    [card, fail, onChange, onGone],
  );
  useEffect(() => {
    if (!pending) return;
    const t = window.setTimeout(() => sendNotNow(pending.until), Math.max(0, pending.at - Date.now()));
    return () => window.clearTimeout(t);
  }, [pending, sendNotNow]);
  const sendRef = useRef(sendNotNow);
  sendRef.current = sendNotNow;
  useEffect(
    () => () => {
      if (pendingRef.current) sendRef.current(pendingRef.current.until);
    },
    [],
  );
  const notNow = (until: NotNowUntil) => {
    setSheet(null);
    setPending({ until, at: Date.now() + undoMs });
    setSay(until === 'never_kind' ? `${KIND_WORD[card.kind]}s turned off. Undo for ${Math.round(undoMs / 1000)} seconds.` : `Snoozed. Undo for ${Math.round(undoMs / 1000)} seconds.`);
  };

  useEffect(() => {
    if (acceptedAt === null) return;
    const t = window.setTimeout(() => setAcceptedAt(null), Math.max(0, acceptedAt - Date.now()));
    return () => window.clearTimeout(t);
  }, [acceptedAt]);

  const undoAll = (list: PrepReceipt[] | undefined) =>
    run(async () => {
      let last: Card | null = null;
      for (const r of [...(list ?? [])].reverse()) if (r.undo === 'undoable') last = (await lifeApi.undo(r.receipt_id)) ?? last;
      setAcceptedAt(null);
      setSay('Undone.');
      return last;
    });

  const lines = shownLines(card);
  const pad = 'p-4';
  const shell = `kw-life-card relative rounded-[var(--kw-r-lg)] bg-raised text-ink ring-1 ring-hairline-strong shadow-card ${reduceMotion() ? '' : 'animate-[t-rise_140ms_ease-out]'} motion-reduce:animate-none`;
  const help = card.helper ?? KIND_HELPER[card.kind];

  const live = (
    <p className="sr-only" aria-live="polite" role="status">
      {error || say}
    </p>
  );
  const errLine = error ? (
    <p className="mt-3 flex items-start gap-2 text-meta text-warn">
      <TriangleAlert size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
      {error}
    </p>
  ) : null;

  const sheets = (
    <>
      {sheet === 'why' && <WhySheet card={card} phone={phone} onClose={() => setSheet(null)} onNever={() => notNow('never_kind')} />}
      {sheet === 'steps' && <StepsSheet card={card} phone={phone} leftOut={leftOut} onClose={() => setSheet(null)} />}
    </>
  );

  // A folded row: accepted, snoozed, never, or a Not now still inside its Undo time.
  const folded = (icon: Icon, tone: string, title: string, sub: string, action: React.ReactNode, data: string) => (
    <article className={`${shell} flex items-center gap-3 px-4 py-3`} aria-labelledby={titleId} data-life-card={card.moment_id} data-life-state={data}>
      <Tile card={card} icon={icon} tone={tone} />
      <div className="min-w-0 flex-1">
        <h3 id={titleId} className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">
          {title}
        </h3>
        {sub && <p className="text-meta text-muted [overflow-wrap:anywhere]">{sub}</p>}
      </div>
      {action}
      {live}
    </article>
  );

  if (pending) {
    const never = pending.until === 'never_kind';
    const word = KIND_WORD[card.kind].toLowerCase();
    return folded(
      never ? BellOff : MoonStar,
      'accent',
      never ? `I won’t prepare ${word}s anymore` : `${card.title.replace(/ is ready$/, '')} comes back ${pending.until === 'tomorrow' ? 'tomorrow' : 'next week'}`,
      never ? 'Turn it back on in Settings, Life' : 'Nothing changes until then',
      <UndoButton
        until={pending.at}
        onUndo={() => {
          setPending(null);
          setSay('Back on the list.');
        }}
      />,
      never ? 'never' : 'snoozed',
    );
  }

  if (card.state === 'snoozed' || card.state === 'never') {
    const never = card.state === 'never';
    return folded(never ? BellOff : MoonStar, 'accent', card.title, card.sub ?? '', null, card.state);
  }

  if (card.state === 'accepted' || (acceptedAt !== null && card.state !== 'done')) {
    const undoable = (card.receipts ?? []).some((r) => r.undo === 'undoable');
    return folded(
      Check,
      'ok',
      card.state === 'accepted' ? card.title : `On it. ${card.title}`,
      acceptedCounts(card.after_yes),
      acceptedAt !== null && undoable ? <UndoButton until={acceptedAt} disabled={busy} onUndo={() => undoAll(card.receipts)} /> : null,
      'accepted',
    );
  }

  const header = (opts: { pill?: React.ReactNode; sub?: React.ReactNode; chip?: boolean; tile?: React.ReactNode }) => (
    <div className="flex items-start gap-3">
      {opts.tile ?? <Tile card={card} />}
      <div className="min-w-0 flex-1">
        <h3 id={titleId} className="text-body font-semibold text-ink [overflow-wrap:anywhere]">
          {card.title}
        </h3>
        {opts.sub}
        {opts.pill && <div className="mt-1">{opts.pill}</div>}
        {opts.chip !== false && card.why?.source && <SourceChip card={card} onOpen={() => setSheet('why')} />}
      </div>
    </div>
  );

  const article = (state: string, body: React.ReactNode, extra: Partial<React.HTMLAttributes<HTMLElement>> = {}) => (
    <article className={`${shell} ${pad}`} aria-labelledby={titleId} data-life-card={card.moment_id} data-life-state={state} {...extra}>
      {body}
      {errLine}
      {live}
      {sheets}
    </article>
  );

  // Buttons: phone 2 columns, the first spanning both; desktop one row.
  const actions = (first: React.ReactNode, rest: React.ReactNode[]) => (
    <div className={phone ? `mt-4 grid gap-2 ${rest.length ? 'grid-cols-2' : ''}` : 'mt-4 flex flex-wrap items-center gap-2'}>
      <div className={phone && rest.length > 1 ? 'col-span-2' : phone && rest.length === 1 ? '' : ''}>{first}</div>
      {rest.map((r, i) => (
        <div key={i}>{r}</div>
      ))}
    </div>
  );

  if (card.state === 'noticed') {
    return article(
      'noticed',
      <>
        {header({})}
        {card.summary && <p className="mt-3 text-ui text-ink2">{card.summary}</p>}
        {actions(
          onPrepareNow ? (
            <button type="button" className="kw-button kw-button-primary w-full sm:w-auto" disabled={busy} onClick={() => onPrepareNow(card)}>
              Prepare now
            </button>
          ) : (
            <NotNowMenu card={card} disabled={busy} onPick={notNow} />
          ),
          onPrepareNow ? [<NotNowMenu key="n" card={card} disabled={busy} onPick={notNow} />] : [],
        )}
      </>,
    );
  }

  if (card.state === 'preparing') {
    const p = card.progress ?? { done: lines.filter((l) => l.state === 'done').length, total: card.lines.length };
    return article(
      'preparing',
      <>
        {header({
          chip: false,
          sub: (
            <div className="mt-0.5 flex items-center gap-1.5 text-meta text-muted">
              <Helper card={card} size={16} working />
              <span>{help.name} is on it</span>
              <span aria-hidden="true">|</span>
              <span>
                {p.done} of {p.total} done
              </span>
            </div>
          ),
        })}
        <Progress done={p.done} total={p.total} label={`Preparing, ${p.done} of ${p.total} done`} />
        <StepList lines={card.lines.filter((l) => lineBits(l) !== null || l.label)} />
        {card.eta && <p className="mt-3 text-meta text-muted">{card.eta}</p>}
      </>,
      { 'aria-busy': true },
    );
  }

  if (card.state === 'doing') {
    const p = card.progress ?? { done: card.lines.filter((l) => l.state === 'done').length, total: card.lines.length };
    return article(
      'doing',
      <>
        {header({
          chip: false,
          sub: (
            <div className="mt-0.5 flex items-center gap-1.5 text-meta text-muted">
              <Helper card={card} size={16} working />
              <span>{help.name}</span>
              <span aria-hidden="true">|</span>
              <span>
                {p.done} of {p.total} done
              </span>
            </div>
          ),
        })}
        <Progress done={p.done} total={p.total} label={`Setting up, ${p.done} of ${p.total} done`} />
        <StepList lines={card.lines.filter((l) => lineBits(l) !== null || l.label)} modes />
      </>,
      { 'aria-busy': true },
    );
  }

  if (card.state === 'done') {
    const receipts = card.receipts ?? [];
    const canUndo = receipts.some((r) => r.undo === 'undoable');
    return article(
      'done',
      <>
        {header({
          chip: false,
          tile: <Tile card={card} icon={Check} tone="ok" />,
          sub: (
            <>
              <p className="mt-0.5 text-meta text-muted">
                {[card.done_at, card.checked ? 'every step checked' : ''].filter(Boolean).join(' | ')}
              </p>
              {card.checked && (
                <Sticker tone="holo" size="sm" icon={<Check size={10} aria-hidden="true" />} className="mt-1.5" ariaLabel="Checked: every step was checked">
                  Checked
                </Sticker>
              )}
            </>
          ),
        })}
        {receipts.length > 0 && (
          <ul className="mt-3 overflow-hidden rounded-[var(--kw-r-md)]" aria-label="What was done">
            {receipts.map((r) => {
              const I = receiptIcon(r);
              return (
                <li key={r.receipt_id} className={`flex min-h-9 items-center gap-2.5 px-2 text-ui odd:bg-sunken ${r.undo === 'undone' ? 'text-muted line-through' : 'text-ink2'}`}>
                  <I size={16} aria-hidden="true" className="shrink-0 text-ok" />
                  <span className="min-w-0 flex-1 truncate">{r.summary}</span>
                  {r.undo !== 'undone' && <ReceiptAction r={r} onSee={() => setSheet('steps')} say={setSay} />}
                </li>
              );
            })}
          </ul>
        )}
        {card.signoff && (
          <div className="mt-3 flex items-center gap-2 text-meta text-muted">
            <Helper card={card} size={24} />
            <p className="min-w-0 [overflow-wrap:anywhere]">{card.signoff}</p>
          </div>
        )}
        {canUndo && (
          <div className="mt-2 flex justify-end">
            <button type="button" className="kw-button kw-button-quiet kw-button-sm" disabled={busy} onClick={() => undoAll(receipts)}>
              Undo all
            </button>
          </div>
        )}
      </>,
    );
  }

  // ready: the unsure question, needs you, change mode or the plain ready card.
  const unsure = (card.uncertain ?? []).find((u) => Array.isArray(u.options) && u.options.length);
  if (unsure) {
    const quotes = shownQuotes(unsure.quotes);
    return article(
      'uncertain',
      <>
        {header({ chip: false, pill: <span className="kw-chip kw-chip-warn">Not sure</span> })}
        {quotes.length > 0 && (
          <div className="mt-3 flex flex-col gap-2">
            {quotes.map((q, i) => (
              <QuoteBlock key={i} q={q} />
            ))}
          </div>
        )}
        {unsure.held && (
          <p className="mt-3 flex items-start gap-2 text-meta text-muted">
            <Info size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
            {unsure.held}
          </p>
        )}
        {mode === 'change' ? (
          tellField()
        ) : (
          <div className="mt-4 flex flex-wrap gap-2" role="group" aria-label={unsure.question ?? card.title}>
            {unsure.options.map((o) => (
              <button key={o} type="button" className="kw-button kw-button-quiet kw-button-edge" disabled={busy} onClick={() => run(() => lifeApi.fact(card.moment_id, unsure.key, o))}>
                {o}
              </button>
            ))}
            <button type="button" className="kw-button kw-button-quiet" disabled={busy} onClick={() => setMode('change')}>
              Neither
            </button>
          </div>
        )}
      </>,
    );
  }

  function tellField() {
    const send = () => {
      const t = words.trim();
      if (!t) return;
      void run(
        () => lifeApi.change(card.moment_id, t),
        () => {
          setWords('');
          setMode('view');
          setSay('Got it. I’ll show you before anything happens.');
        },
      );
    };
    return (
      <div className="mt-3">
        <form
          className="flex items-center gap-2 rounded-[var(--kw-r-md)] bg-sunken px-3 ring-1 ring-hairline focus-within:ring-2 focus-within:ring-focus"
          onSubmit={(e) => {
            e.preventDefault();
            send();
          }}
        >
          <Sparkles size={16} aria-hidden="true" className="shrink-0 text-accent-ink" />
          <input
            ref={wordsRef}
            value={words}
            maxLength={2000}
            onChange={(e) => setWords(e.target.value)}
            aria-label="Say it in words"
            placeholder={card.kind === 'trip' ? 'Also book a table for Friday night' : 'Say what to change'}
            className="h-11 min-w-0 flex-1 bg-transparent text-ui text-ink placeholder:text-muted focus:outline-none"
          />
          <button type="submit" aria-label="Send" disabled={busy || !words.trim()} className="kw-focus grid h-9 w-9 shrink-0 place-items-center rounded-full text-ink2 hover:bg-raised disabled:opacity-50">
            <ArrowUp size={16} aria-hidden="true" />
          </button>
        </form>
        <p className="mt-1.5 text-meta text-muted">Say it in words. I’ll add it as a line and show you before anything happens.</p>
      </div>
    );
  }

  if (card.needs) {
    const failed = card.lines.filter((l) => l.state === 'failed').map((l) => l.step);
    return article(
      'needs-you',
      <>
        {header({ pill: <span className="kw-chip kw-chip-warn">Needs you</span> })}
        {card.summary && <p className="mt-3 text-ui text-ink2">{card.summary}</p>}
        {mode === 'change'
          ? tellField()
          : actions(
              <button
                type="button"
                className="kw-button kw-button-primary w-full sm:w-auto"
                disabled={busy}
                onClick={() => {
                  setMode('change');
                  afterRender(() => wordsRef.current?.focus());
                }}
              >
                {card.needs.primary}
              </button>,
              card.needs.secondary
                ? [
                    <button key="s" type="button" className="kw-button kw-button-quiet kw-button-edge w-full sm:w-auto" disabled={busy} onClick={() => accept(new Set(failed))}>
                      {card.needs.secondary}
                    </button>,
                  ]
                : [],
            )}
      </>,
    );
  }

  const ay = afterYesText(card.after_yes);
  const afterYes = (
    <p className="mt-3 text-meta text-muted">
      After your yes: {ay.what}. {ay.safe}{' '}
      <button type="button" aria-haspopup="dialog" className="kw-focus rounded-sm font-medium text-accent-ink underline underline-offset-2" onClick={() => setSheet('steps')}>
        See every step
      </button>
    </p>
  );
  const changed = card.changed ? (
    <p className="mt-3 flex items-center gap-2 rounded-[var(--kw-r-md)] bg-sunken px-3 py-2 text-meta text-ink2">
      <Sparkles size={14} aria-hidden="true" className="shrink-0 text-accent-ink" />
      <span className="min-w-0 flex-1">{card.changed.text}</span>
      {card.changed.receipt_id && (
        <button type="button" className="kw-button kw-button-quiet kw-button-sm" disabled={busy} onClick={() => run(() => lifeApi.undo(card.changed!.receipt_id!))}>
          Undo
        </button>
      )}
    </p>
  ) : null;

  if (mode === 'change') {
    const toggle = (step: string) =>
      setDraftOut((s) => {
        const n = new Set(s);
        if (n.has(step)) n.delete(step);
        else n.add(step);
        return n;
      });
    return article(
      'change',
      <>
        {header({ chip: false, sub: <p className="mt-0.5 text-meta text-muted">Changing</p> })}
        <ul className="mt-3 flex flex-col" aria-label="Lines to keep">
          {lines.map((l) => {
            const bits = lineBits(l)!;
            const kept = !draftOut.has(l.step);
            return (
              <li key={l.step}>
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={kept}
                  onClick={() => toggle(l.step)}
                  className="kw-focus flex min-h-11 w-full items-start gap-2.5 rounded-[var(--kw-r-sm)] py-1.5 text-left text-ui hover:bg-sunken sm:min-h-0"
                >
                  <span aria-hidden="true" className={`mt-0.5 grid h-4 w-4 shrink-0 place-items-center rounded-[4px] ${kept ? 'bg-accent text-on-accent' : 'ring-1 ring-hairline-strong'}`}>
                    {kept && <Check size={12} />}
                  </span>
                  <span className={`min-w-0 [overflow-wrap:anywhere] ${kept ? 'text-ink2' : 'text-muted line-through'}`}>
                    <Bits bits={bits.filter((b) => b.t !== 'link')} />
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
        <p className="mt-2 text-meta text-muted">Tap a line to leave it out.</p>
        {tellField()}
        {actions(
          <button
            type="button"
            className="kw-button kw-button-primary w-full sm:w-auto"
            disabled={busy}
            onClick={() => {
              setLeftOut(new Set(draftOut));
              const t = words.trim();
              if (t)
                void run(
                  () => lifeApi.change(card.moment_id, t),
                  () => {
                    setWords('');
                    setMode('view');
                  },
                );
              else setMode('view');
              setSay(draftOut.size ? `${draftOut.size} left out.` : 'Changes saved.');
            }}
          >
            Save changes
          </button>,
          [
            <button
              key="c"
              type="button"
              className="kw-button kw-button-quiet w-full sm:w-auto"
              onClick={() => {
                setDraftOut(new Set(leftOut));
                setWords('');
                setMode('view');
              }}
            >
              Cancel
            </button>,
          ],
        )}
      </>,
    );
  }

  return article(
    'ready',
    <>
      {header({})}
      {changed}
      <ul className="mt-3 flex flex-col">
        {lines.map((l) => (
          <LineRow key={l.step} line={l} out={leftOut.has(l.step)} />
        ))}
      </ul>
      {afterYes}
      {actions(
        <button type="button" className="kw-button kw-button-primary w-full sm:w-auto" disabled={busy} onClick={() => accept(leftOut)}>
          Looks good
        </button>,
        [
          <button
            key="c"
            type="button"
            className="kw-button kw-button-quiet w-full sm:w-auto"
            disabled={busy}
            onClick={() => {
              setDraftOut(new Set(leftOut));
              setMode('change');
            }}
          >
            Change
          </button>,
          <NotNowMenu key="n" card={card} disabled={busy} onPick={notNow} />,
        ],
      )}
    </>,
  );
};
