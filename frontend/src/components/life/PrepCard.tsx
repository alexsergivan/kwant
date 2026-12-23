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
  CircleHelp,
  Hand,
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
  Sparkles,
  SquareParking,
  Stethoscope,
  TriangleAlert,
  Umbrella,
  BellOff,
  CreditCard,
  ExternalLink,
  Footprints,
  Hourglass,
  MapPin,
  MapPinOff,
  Package,
  Pencil,
  ReceiptText,
  ShieldAlert,
  Ticket,
  type LucideIcon,
} from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import { Sticker } from '../Sticker';
import { usePhoneLayout } from '../../usePhoneLayout';
import { useAfterRender } from '../../focusAfterRender';
import { KIND_DONE, KIND_HELPER, KIND_TONE, KIND_WORD, LifeError, acceptedCounts, afterYesText, asksArrival, cancelPage, lifeApi, lineBits, lineText, openQuestions, questionText, shownLines, shownQuotes, walkUrl, type LineBit } from '../../life/prepCard';
import type { NotNowUntil, PrepCard as Card, PrepLine, PrepReceipt } from '../../life/prepTypes';
import { sendIdOf, showsSend, type SendView } from '../../life/sendCard';
import { SendBlock } from './SendBlock';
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
  // F5 (renewal, return, parked)
  receipt: ReceiptText,
  'credit-card': CreditCard,
  package: Package,
  'map-pin': MapPin,
  pencil: Pencil,
  ticket: Ticket,
};

/** F5: the three L1b kinds (spec §13.3) share the person's own Done and the Not sure rules below. */
const L1B = new Set<Card['kind']>(['renewal', 'return_by', 'parked']);

export const KIND_ICON: Record<Card['kind'], Icon> = {
  trip: Plane,
  birthday_mine: Cake,
  birthday_theirs: Gift,
  appointment: Stethoscope,
  renewal: ReceiptText,
  return_by: Package,
  parked: Car,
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

/** Mira F5 fix 2/3: the native date/time picker indicator stretched invisibly over the whole field, so there is one
 *  icon (ours, on the left) and a tap anywhere opens the picker. The label around the input carries `relative`. */
export const PICKER =
  '[&::-webkit-calendar-picker-indicator]:absolute [&::-webkit-calendar-picker-indicator]:inset-0 [&::-webkit-calendar-picker-indicator]:h-full [&::-webkit-calendar-picker-indicator]:w-full [&::-webkit-calendar-picker-indicator]:cursor-pointer [&::-webkit-calendar-picker-indicator]:opacity-0';
/** While a date/time field is empty and not focused, its native "mm/dd/yyyy" / "--:--" hides behind our muted label;
 *  on focus the segments show again, so typing by keyboard is never blind. */
export const PICKER_EMPTY = '[&:not(:focus)::-webkit-datetime-edit]:opacity-0';

const UNDO_MS = 10_000;

export interface PrepCardProps {
  card: Card;
  /** The server sent a new card (after an action). */
  onChange?: (card: Card) => void;
  /** The card left Today: snoozed or never, called only after the Undo time ran out without an Undo and the server answered. */
  onGone?: (card: Card) => void;
  /** Today's one live region. When set, the card sends its announcements here and draws no aria-live of its own. */
  onAnnounce?: (text: string) => void;
  /** Noticed: "Prepare now". No spec route yet, so the button shows only when Today gives one. */
  onPrepareNow?: (card: Card) => void;
  /** 409: the card changed elsewhere; Today should reload it. */
  onStale?: (card: Card, currentVersion: number | null) => void;
  /** The person is in the middle of this card (typing, choosing, Undo still running, a send under way), or no longer. */
  onBusy?: (busy: boolean) => void;
  /** With a draft on the card, or folded with Undo: whether it waits for the person, or null when only the card's own state says so. */
  onNeedsYou?: (needs: boolean | null) => void;
  /** The draft went out while the person was here; `text` says to whom. */
  onSent?: (text: string) => void;
  /** Undo window, ms (tests shorten it). */
  undoMs?: number;
  /** G1o part 2: opens the edit form on the draft to send. No Edit button without it. */
  onEdit?: (send: SendView) => void;
  /** Opens the Google sign-in when a send needs it again. No Reconnect button without it. */
  onReconnect?: () => void;
  /** How long a new draft ignores Send, and how often a send is looked at, ms (tests shorten them). */
  sendArmMs?: number;
  sendPollMs?: number;
}

const shortTitle = (card: Card): string => card.title.replace(/ is ready$/, '');

const Tile: React.FC<{ card: Card; icon?: Icon; tone?: string }> = ({ card, icon, tone }) => {
  const I = icon ?? KIND_ICON[card.kind] ?? Sparkles;
  return (
    <span aria-hidden="true" className={`grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] ${TILE[tone ?? KIND_TONE[card.kind]] ?? TILE.accent}`}>
      <I size={20} />
    </span>
  );
};

/** Where a card was whose message went out: what it was, and who got it. Nothing to tap, and it isn't counted. */
export const SentCard: React.FC<{ card: Card; text: string }> = ({ card, text }) => (
  <article
    className="kw-life-card flex flex-wrap items-center gap-3 rounded-[var(--kw-r-lg)] bg-raised px-4 py-3 text-ink shadow-card ring-1 ring-hairline-strong"
    aria-labelledby={`sent-${card.moment_id}`}
    data-sent-card={card.moment_id}
  >
    <Tile card={card} icon={Check} tone="ok" />
    <div className="min-w-0 flex-1 basis-[4.5rem]">
      <h3 id={`sent-${card.moment_id}`} className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">
        {shortTitle(card)}
      </h3>
      <p className="text-meta text-muted [overflow-wrap:anywhere]">{text}</p>
    </div>
  </article>
);

/** "…10 December. Why am I seeing this?", with one full stop even when the quote already ends in one. */
export const whyAria = (lead: string): string => `${String(lead ?? '').trim().replace(/[.\u3002]+$/, '')}. Why am I seeing this?`;

const SourceChip: React.FC<{ card: Card; onOpen: () => void }> = ({ card, onOpen }) => {
  const chips = (card.why.chips ?? []).filter((c) => c && typeof c.label === 'string' && c.label.trim());
  if (chips.length)
    return (
      <div className="flex flex-wrap items-start gap-x-1.5">
        {chips.map((c, i) => (
          <OneChip key={i} label={c.label} aria={whyAria(`${c.label}: ${c.quote}`)} onOpen={onOpen} />
        ))}
      </div>
    );
  return <OneChip label={card.why.source} aria={whyAria(card.why.source)} onOpen={onOpen} />;
};

const OneChip: React.FC<{ label: string; aria: string; onOpen: () => void }> = ({ label, aria, onOpen }) => (
  <button
    type="button"
    onClick={onOpen}
    aria-haspopup="dialog"
    aria-label={aria}
    data-compact
    className="kw-focus relative mt-1 inline-flex min-h-6 max-w-full items-center gap-1 rounded-xl bg-sunken px-2 text-left text-meta text-ink2 hover:text-ink before:absolute before:-inset-y-2.5 before:inset-x-0 before:content-[''] md:before:hidden"
  >
    <Info size={12} aria-hidden="true" className="shrink-0 text-muted" />
    <span className="min-w-0 [overflow-wrap:anywhere]">{label}</span>
  </button>
);

// "not sure" is said once, after the line's last inline bit ("Then €9.99 a month not sure"), never inside the sentence.
const unsureAt = (bits: LineBit[]): number => {
  if (!bits.some((b) => b.t === 'fact' && b.uncertain && b.sayUnsure)) return -1;
  for (let i = bits.length - 1; i >= 0; i--) if (bits[i].t !== 'check') return i;
  return bits.length - 1;
};

const Bits: React.FC<{ bits: LineBit[] }> = ({ bits }) => {
  const at = unsureAt(bits);
  const unsure = <span className="text-meta text-muted"> not sure</span>;
  return (
    <>
      {bits.map((b, i) => (
        <React.Fragment key={i}>
          {bit(b)}
          {i === at && unsure}
        </React.Fragment>
      ))}
    </>
  );
};

const bit = (b: LineBit): React.ReactNode => {
  if (b.t === 'text') return b.text;
  if (b.t === 'fact')
    return <span className={`${b.strong ? 'font-semibold text-ink' : ''} ${b.uncertain ? 'underline decoration-warn decoration-dotted underline-offset-2' : ''}`}>{b.text}</span>;
  if (b.t === 'check')
    return (
      <span className="block text-meta text-muted">
        {b.text}
      </span>
    );
  if (b.t === 'ok')
    return (
      <span className="inline-flex items-center gap-0.5 whitespace-nowrap text-meta font-medium text-ok">
        <Check size={12} aria-hidden="true" />
        {b.text}
      </span>
    );
  if (b.t === 'pill')
    return (
      <span className={`${PILL[b.tone] ?? 'kw-chip'} align-middle`}>
        {b.text}
      </span>
    );
  return (
    // 44 px hit area on a phone (design.md engineers item 9) without moving the line: an invisible taller ::before.
    <a href={b.href} target="_blank" rel="noopener noreferrer" className="kw-focus relative whitespace-nowrap rounded-sm text-accent-ink underline underline-offset-2 before:absolute before:-inset-y-3.5 before:inset-x-0 before:content-[''] sm:before:hidden">
      {b.text}
    </a>
  );
};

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

/** Undo with a ring over the hold's own window (`total`, ms); under reduced motion the seconds show as text instead. */
const UndoButton: React.FC<{ until: number; total: number; onUndo: () => void; sending?: boolean; label?: string; btnRef?: React.Ref<HTMLButtonElement> }> = ({ until, total, onUndo, sending, label = 'Undo', btnRef }) => {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(t);
  }, []);
  const left = Math.max(0, until - now);
  const secs = Math.ceil(left / 1000);
  const pct = total > 0 ? Math.round(Math.min(1, left / total) * 100) : 0;
  const still = reduceMotion();
  return (
    // While the held action is being sent the button stays (aria-disabled, so keyboard focus stays on it) but does nothing.
    <button
      ref={btnRef}
      type="button"
      className="kw-button kw-button-quiet kw-button-edge shrink-0 aria-disabled:opacity-60"
      onClick={sending ? undefined : onUndo}
      aria-disabled={sending || undefined}
      aria-label={sending ? `${label}, sending` : `${label}, ${secs} seconds left`}
    >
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

/** What the card asks in words right now: a question, what's missing, or nothing. Typed words belong to one of these. */
const askOf = (card: Card): string => openQuestions(card)[0]?.key ?? (card.needs ? 'needs' : '');

/** Looks good and Not now are held for the Undo time, folded, before anything is sent (there is no un-accept or un-snooze route).
 *  `version` is the card the person read at the tap: new data during the wait must not turn the yes into a yes for something else. */
type Hold = { kind: 'accept'; version: number; out: string[]; at: number } | { kind: 'not_now'; until: NotNowUntil; at: number };

export const PrepCard: React.FC<PrepCardProps> = ({ card: given, onChange, onGone, onAnnounce, onPrepareNow, onStale, onBusy, onNeedsYou, onSent, undoMs = UNDO_MS, onEdit, onReconnect, sendArmMs, sendPollMs }) => {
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
  const [hold, setHold] = useState<Hold | null>(null);
  const [sending, setSending] = useState(false);
  /** The send block has a tap or a send under way. */
  const [sendBusy, setSendBusy] = useState(false);
  /** How many of the card's questions were answered here, for "2 of 4". */
  const [answered, setAnswered] = useState(0);
  /** F5: the person's Done went through (Cancelled it, Returned it, Found my car). */
  const [finished, setFinished] = useState(false);
  const doneSent = useRef(false);
  /** F5: When did it arrive? */
  const [day, setDay] = useState('');
  const titleId = useId();
  const wordsRef = useRef<HTMLInputElement>(null);
  const artRef = useRef<HTMLElement>(null);
  const undoRef = useRef<HTMLButtonElement>(null);
  const afterRender = useAfterRender();

  // Today read the card again. Words and ticks stay, unless they were for a question this card doesn't ask anymore.
  const asked = useRef(askOf(given));
  const put = useCallback((next: Card) => {
    setCard(next);
    const ask = askOf(next);
    if (ask === asked.current) return;
    asked.current = ask;
    setMode('view');
    setWords('');
  }, []);
  useEffect(() => put(given), [given, put]);

  const busyNow = !!hold || sending || sendBusy || mode === 'change' || !!words || !!day || !!sheet;
  useEffect(() => {
    if (!busyNow) return;
    onBusy?.(true);
    return () => onBusy?.(false);
  }, [busyNow, onBusy]);
  // Folded, it waits for nobody: Today's number leaves it out until Undo or a refusal brings it back.
  const holding = !!hold;
  useEffect(() => {
    if (!holding) return;
    onNeedsYou?.(false);
    return () => onNeedsYou?.(null);
  }, [holding, onNeedsYou]);

  const announce = useCallback((t: string) => (onAnnounce ? onAnnounce(t) : setSay(t)), [onAnnounce]);
  /** Focus the card itself when focus would otherwise drop to the page (it was inside the card or on body). */
  const keepFocus = useCallback(
    (target?: () => HTMLElement | null | undefined) =>
      afterRender(() => {
        const a = document.activeElement;
        const art = artRef.current;
        if (!art || (a && a !== document.body && !art.contains(a))) return;
        (target?.() ?? art).focus();
      }),
    [afterRender],
  );

  const fail = useCallback(
    (e: unknown) => {
      const msg = e instanceof LifeError && e.status === 409 ? e.message : e instanceof Error && e.message ? e.message : 'That didn’t work. Nothing changed.';
      setError(msg);
      if (onAnnounce) onAnnounce(msg);
      if (e instanceof LifeError && e.status === 409) onStale?.(card, e.currentVersion);
    },
    [card, onAnnounce, onStale],
  );

  const run = useCallback(
    async (fn: () => Promise<Card | null>, after?: (c: Card | null) => void) => {
      setBusy(true);
      setError('');
      try {
        const next = await fn();
        if (next) {
          put(next);
          onChange?.(next);
        }
        after?.(next);
      } catch (e) {
        fail(e);
      } finally {
        setBusy(false);
      }
    },
    [fail, onChange, put],
  );

  const secs = Math.round(undoMs / 1000);
  const startHold = (h: Hold, text: string) => {
    setSheet(null);
    setError('');
    setHold(h);
    announce(text);
    afterRender(() => undoRef.current?.focus());
  };
  const accept = (out: Set<string>) =>
    startHold({ kind: 'accept', version: card.version, out: [...out], at: Date.now() + undoMs }, `${KIND_WORD[card.kind]} accepted. Undo for ${secs} seconds.`);
  const notNow = (until: NotNowUntil) =>
    startHold(
      { kind: 'not_now', until, at: Date.now() + undoMs },
      until === 'never_kind' ? `${KIND_WORD[card.kind]}s turned off. Undo for ${secs} seconds.` : `Snoozed. Undo for ${secs} seconds.`,
    );
  const undoHold = () => {
    setHold(null);
    announce(hold?.kind === 'accept' ? 'Nothing was done. The card is back.' : 'Back on the list.');
    keepFocus(() => artRef.current?.querySelector<HTMLElement>('.kw-button-primary'));
  };

  // The Undo time ran out, the card left the page, or the page is hiding or closing: send the held action, once.
  // The card stays folded until the server answers, then shows the server's card; Not now then tells Today the card
  // is gone. `sent` remembers the one hold already sent, so the timer, the unmount and a page-hide flush never send
  // the same hold twice, even when two of them fire before React re-renders.
  const sent = useRef<Hold | null>(null);
  const sendHold = useCallback(
    (h: Hold, keepalive = false) => {
      if (sent.current === h) return;
      sent.current = h;
      setSending(true);
      setError('');
      const opts = keepalive ? { keepalive: true } : undefined;
      const req = h.kind === 'accept' ? lifeApi.accept(card.moment_id, h.version, h.out, opts) : lifeApi.notNow(card.moment_id, h.until, opts);
      req
        .then((next) => {
          if (next) {
            put(next);
            onChange?.(next);
          } else if (h.kind === 'accept') setCard({ ...card, state: 'accepted' });
          // A Not now with no card in the answer keeps its folded row: the card is gone either way.
          if (next || h.kind === 'accept') setHold(null);
          setSending(false);
          if (h.kind === 'not_now') onGone?.(next ?? card);
          else keepFocus();
        })
        .catch((e) => {
          setHold(null);
          setSending(false);
          fail(e);
          keepFocus();
        });
    },
    [card, fail, keepFocus, onChange, onGone, put],
  );
  useEffect(() => {
    if (!hold || sending) return;
    const t = window.setTimeout(() => sendHold(hold), Math.max(0, hold.at - Date.now()));
    return () => window.clearTimeout(t);
  }, [hold, sending, sendHold]);
  const holdRef = useRef({ hold, sending, sendHold });
  holdRef.current = { hold, sending, sendHold };
  useEffect(
    () => () => {
      const { hold: h, sending: s, sendHold: send } = holdRef.current;
      if (h && !s) send(h);
    },
    [],
  );
  // A phone closes the tab, switches app or locks without unmounting React: inside the Undo, the card has already
  // said "On it", so send the held action now with a keepalive request that outlives the page. Coming back sends
  // nothing more; the card shows the server's answer the normal way.
  useEffect(() => {
    const flush = () => {
      const { hold: h, sending: s, sendHold: send } = holdRef.current;
      if (h && !s) send(h, true);
    };
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') flush();
    };
    window.addEventListener('pagehide', flush);
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      window.removeEventListener('pagehide', flush);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, []);

  // F5: Done posts /done once (no body). It has no undo route, so it is sent at once, never twice.
  const doneNow = (say = `${KIND_DONE[card.kind] ?? 'Done'}. It’s off your list.`) => {
    if (doneSent.current) return;
    doneSent.current = true;
    setBusy(true);
    setError('');
    lifeApi
      .done(card.moment_id)
      .then((next) => {
        setBusy(false);
        setFinished(true);
        announce(say);
        onGone?.(next ?? { ...card, state: 'done' });
        keepFocus();
      })
      .catch((e) => {
        doneSent.current = false;
        setBusy(false);
        fail(e);
      });
  };
  const doneButton = (cls = '') => (
    <button type="button" className={`kw-button kw-button-quiet kw-button-edge ${cls}`} disabled={busy} onClick={() => doneNow()}>
      {KIND_DONE[card.kind] ?? 'Done'}
    </button>
  );

  const undoAll = (list: PrepReceipt[] | undefined) =>
    run(async () => {
      let last: Card | null = null;
      for (const r of [...(list ?? [])].reverse()) if (r.undo === 'undoable') last = (await lifeApi.undo(r.receipt_id)) ?? last;
      announce('Undone.');
      return last;
    });

  const lines = shownLines(card);
  const pad = 'p-4';
  const RING: Record<string, string> = { uncertain: 'ring-1 ring-warn', 'needs-you': 'ring-1 ring-warn', change: 'ring-2 ring-accent' };
  const shell = (state: string) => `kw-life-card relative rounded-[var(--kw-r-lg)] bg-raised text-ink outline-none ${RING[state] ?? 'ring-1 ring-hairline-strong'} shadow-card ${reduceMotion() ? '' : 'animate-[t-rise_140ms_ease-out]'} motion-reduce:animate-none`;
  const help = card.helper ?? KIND_HELPER[card.kind];

  const live = onAnnounce ? null : (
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
    <article ref={artRef} tabIndex={-1} className={`${shell(data)} flex flex-wrap items-center justify-end gap-3 px-4 py-3`} aria-labelledby={titleId} data-life-card={card.moment_id} data-life-state={data}>
      <Tile card={card} icon={icon} tone={tone} />
      {/* In rem, so with large text Undo moves under the words instead of squeezing them to a letter a line. */}
      <div className="min-w-0 flex-1 basis-[4.5rem]">
        <h3 id={titleId} className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">
          {title}
        </h3>
        {sub && <p className="text-meta text-muted [overflow-wrap:anywhere]">{sub}</p>}
      </div>
      {action}
      {live}
    </article>
  );

  const short = shortTitle(card);
  if (hold) {
    const undo = <UndoButton btnRef={undoRef} until={hold.at} total={undoMs} sending={sending} onUndo={undoHold} />;
    if (hold.kind === 'accept') return folded(Check, 'ok', `On it. ${short}`, acceptedCounts(card.after_yes), undo, 'accepted');
    const never = hold.until === 'never_kind';
    const word = KIND_WORD[card.kind].toLowerCase();
    return folded(
      never ? BellOff : MoonStar,
      'accent',
      never ? `I won’t prepare ${word}s anymore` : `${short} comes back ${hold.until === 'tomorrow' ? 'tomorrow' : 'next week'}`,
      never ? 'Turn it back on in Settings, Life' : 'Nothing changes until then',
      undo,
      never ? 'never' : 'snoozed',
    );
  }

  // F5: after the person's Done the card leaves Today; until Today drops it, one calm row.
  if (L1B.has(card.kind) && (finished || card.state === 'done')) return folded(Check, 'ok', KIND_DONE[card.kind] ?? 'Done', 'It’s off your list', null, 'done');

  if (card.state === 'snoozed' || card.state === 'never' || card.state === 'gone') {
    const never = card.state === 'never';
    return folded(never ? BellOff : MoonStar, 'accent', card.title, card.sub ?? '', null, card.state);
  }

  // G1o: a card with a draft to send stays open through accepted and doing, so Undo and how it ended stay in view.
  const sendId = showsSend(card) ? sendIdOf(card) : null;
  if (card.state === 'accepted' && !L1B.has(card.kind) && !sendId) return folded(Check, 'ok', card.title, acceptedCounts(card.after_yes), null, 'accepted');

  const header = (opts: { pill?: React.ReactNode; sub?: React.ReactNode; chip?: boolean; tile?: React.ReactNode; title?: string; oneLine?: boolean }) => (
    <div className="flex items-start gap-3">
      {opts.tile ?? <Tile card={card} />}
      <div className="min-w-0 flex-1">
        <h3 id={titleId} className="text-body font-semibold text-ink [overflow-wrap:anywhere]">
          {opts.title ?? card.title}
        </h3>
        {opts.sub}
        <div className={opts.oneLine ? 'flex flex-wrap items-center gap-x-2' : 'contents'}>
          {opts.pill && <div className="mt-1">{opts.pill}</div>}
          {opts.chip !== false && card.why?.source && <SourceChip card={card} onOpen={() => setSheet('why')} />}
        </div>
      </div>
    </div>
  );

  const article = (state: string, body: React.ReactNode, extra: Partial<React.HTMLAttributes<HTMLElement>> = {}) => (
    <article ref={artRef} tabIndex={-1} className={`${shell(state)} ${pad}`} aria-labelledby={titleId} data-life-card={card.moment_id} data-life-state={state} {...extra}>
      {body}
      {errLine}
      {live}
      {sheets}
    </article>
  );

  // Buttons: phone 2 columns, the first spanning both, and one below the other with large text; desktop one row. `wide`: a long first button gets its own row.
  const actions = (first: React.ReactNode, rest: React.ReactNode[], wide = false) => (
    <div className={phone ? `mt-4 grid gap-2 ${rest.length && !(wide && rest.length === 1) ? 'grid-cols-[repeat(auto-fit,minmax(min(100%,max(7rem,40%)),1fr))]' : ''}` : 'mt-4 flex flex-wrap items-center gap-2'}>
      <div className={phone && rest.length > 1 ? 'col-span-full' : phone && rest.length === 1 ? '' : ''}>{first}</div>
      {rest.map((r, i) => (
        <div key={i}>{r}</div>
      ))}
    </div>
  );

  const seeSteps = (
    <button
      type="button"
      aria-haspopup="dialog"
      data-compact
      className="kw-focus relative rounded-sm font-medium text-accent-ink underline underline-offset-2 before:absolute before:-inset-y-3.5 before:inset-x-0 before:content-[''] md:before:hidden"
      onClick={() => setSheet('steps')}
    >
      See every step
    </button>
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

  if (sendId) {
    const others = lines.filter((l) => l.send_id !== sendId);
    const also = acceptedCounts(card.after_yes);
    return article(
      'send',
      <SendBlock
        card={card}
        sendId={sendId}
        head={(pill) => header({ pill, oneLine: true })}
        lines={
          <>
            {changed}
            {others.length > 0 && (
              <ul className="mt-3 flex flex-col">
                {others.map((l) => (
                  <LineRow key={l.step} line={l} />
                ))}
              </ul>
            )}
          </>
        }
        alsoYes={
          card.state === 'ready' && also ? (
            <p className="mt-3 text-meta text-muted" data-send-also>
              Send also sets up {also}. {seeSteps}
            </p>
          ) : null
        }
        others={!!also}
        notNow={card.state === 'ready' ? <NotNowMenu card={card} disabled={busy} onPick={notNow} /> : null}
        // Only when the message is all there is: Done also takes back a card's reminders, and those were promised.
        dontSend={
          others.length || also ? null : (
            <button type="button" className="kw-button kw-button-quiet w-full sm:w-auto" disabled={busy} onClick={() => doneNow('OK, I won’t send it.')}>
              Don’t send it
            </button>
          )
        }
        actions={actions}
        keepFocus={keepFocus}
        onCard={(next) => {
          put(next);
          onChange?.(next);
        }}
        onAnnounce={onAnnounce}
        onBusy={setSendBusy}
        onNeedsYou={onNeedsYou}
        onSent={onSent}
        onEdit={onEdit}
        onReconnect={onReconnect}
        armMs={sendArmMs}
        pollMs={sendPollMs}
      />,
    );
  }

  if (card.state === 'accepted' && L1B.has(card.kind) && card.kind !== 'parked')
    return article(
      'accepted',
      <>
        <div className="flex items-start gap-3">
          <Tile card={card} icon={Check} tone="ok" />
          <div className="min-w-0 flex-1">
            <h3 id={titleId} className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">
              {card.title}
            </h3>
            <p className="text-meta text-muted [overflow-wrap:anywhere]">{card.sub ?? acceptedCounts(card.after_yes)}</p>
          </div>
        </div>
        <div className="mt-3">{doneButton(phone ? 'w-full' : '')}</div>
      </>,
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
                  {r.undo !== 'undone' && <ReceiptAction r={r} onSee={() => setSheet('steps')} say={announce} />}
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

  // F5: where I parked. The tap was the yes (spec §13.3), so the card is Your car with Walk there and Found my car,
  // or, without a pin (plain http, or the phone's location over 500 m off), the calm note-only card.
  if (card.kind === 'parked') {
    const walk = walkUrl(card);
    if (!walk)
      return article(
        'parked-note',
        <>
          <div className="flex items-start gap-3">
            <span aria-hidden="true" className="grid h-8 w-8 shrink-0 place-items-center rounded-full bg-sunken text-muted">
              <MapPinOff size={16} />
            </span>
            <div className="min-w-0 flex-1">
              <h3 id={titleId} className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">
                {card.title}
              </h3>
              {card.sub && <p className="text-meta text-muted [overflow-wrap:anywhere]">{card.sub}</p>}
            </div>
          </div>
          <div className="mt-3">{doneButton(phone ? 'w-full' : '')}</div>
        </>,
      );
    return article(
      'parked',
      <>
        {header({})}
        <ul className="mt-3 flex flex-col">
          {lines.map((l) => (
            <LineRow key={l.step} line={l} />
          ))}
        </ul>
        {actions(
          <a href={walk} target="_blank" rel="noopener noreferrer" className="kw-button kw-button-primary w-full sm:w-auto">
            <Footprints size={16} aria-hidden="true" />
            Walk there
          </a>,
          [<React.Fragment key="d">{doneButton('w-full sm:w-auto')}</React.Fragment>],
        )}
      </>,
    );
  }

  const notSure = (
    <span className="kw-chip kw-chip-warn">
      <CircleHelp size={12} aria-hidden="true" />
      Not sure
    </span>
  );

  // F5: a return date is never guessed. Without both quoted values the card only asks the day it arrived.
  if (asksArrival(card)) {
    const u = (card.uncertain ?? []).find((x) => x && x.input === 'date');
    const key = u?.key || 'order.delivered_on';
    const quotes = shownQuotes(u?.quotes);
    const save = () => {
      if (!day) return;
      void run(() => lifeApi.fact(card.moment_id, key, day), () => announce('Thanks. I’ll work out the return-by date from that day.'));
    };
    return article(
      'uncertain',
      <>
        {header({ chip: false, title: u?.question || 'When did it arrive?', pill: notSure })}
        {quotes.length > 0 && (
          <div className="mt-3 flex flex-col gap-2">
            {quotes.map((q, i) => (
              <QuoteBlock key={i} q={q} />
            ))}
          </div>
        )}
        <p className="mt-3 flex items-start gap-2 text-meta text-muted">
          <Hourglass size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
          {u?.held || 'The return-by date waits for the day it came.'}
        </p>
        <label className="relative mt-3 flex min-h-11 items-center gap-2 rounded-[var(--kw-r-md)] border border-control-edge px-3 focus-within:ring-2 focus-within:ring-focus">
          <CalendarDays size={16} aria-hidden="true" className="shrink-0 text-muted" />
          {!day && (
            <span aria-hidden="true" className="shrink-0 text-ui text-muted">
              Pick the day it arrived
            </span>
          )}
          <input
            type="date"
            value={day}
            onChange={(e) => setDay(e.target.value)}
            aria-label="Pick the day it arrived"
            className={`h-11 min-w-0 flex-1 bg-transparent text-ui focus:outline-none ${PICKER} ${day ? 'text-ink' : `text-muted ${PICKER_EMPTY}`}`}
          />
        </label>
        {actions(
          <button type="button" className="kw-button kw-button-primary w-full sm:w-auto" disabled={busy || !day} onClick={save}>
            Save
          </button>,
          [<NotNowMenu key="n" card={card} disabled={busy} onPick={notNow} />],
        )}
      </>,
    );
  }

  // ready: the unsure question, needs you, change mode or the plain ready card.
  const open = openQuestions(card);
  const unsure = open[0];
  if (unsure) {
    const quotes = shownQuotes(unsure.quotes);
    const question = questionText(unsure);
    const one = unsure.options.length === 1;
    const all = answered + open.length;
    const answer = (value: string, inWords = false) =>
      void run(
        () => lifeApi.fact(card.moment_id, unsure.key, value),
        (next) => {
          setAnswered(next && openQuestions(next).length ? answered + 1 : 0);
          setWords('');
          setMode('view');
          if (inWords) announce('Got it. I’ll show you before anything happens.');
          // The next question's first answer, or the card once every question is answered.
          keepFocus(() => artRef.current?.querySelector<HTMLElement>('[data-answers] button'));
        },
      );
    return article(
      'uncertain',
      <>
        {header({ chip: false, pill: <span className="kw-chip kw-chip-warn"><CircleHelp size={12} aria-hidden="true" />Not sure</span> })}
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
        <div className="mt-4 flex items-baseline justify-between gap-3">
          <p id={`${titleId}-q`} className="min-w-0 text-ui font-semibold text-ink [overflow-wrap:anywhere]" data-question>
            {question}
          </p>
          {all > 1 && (
            <span className="shrink-0 text-meta tabular-nums text-muted" data-question-count>
              {answered + 1} of {all}
            </span>
          )}
        </div>
        {mode === 'change' ? (
          tellField({
            hint: 'What’s the right one?',
            max: 200,
            onSend: (t) => answer(t, true),
            onCancel: () => {
              setWords('');
              setMode('view');
              keepFocus(() => artRef.current?.querySelector<HTMLElement>('[data-answers] button:last-of-type'));
            },
          })
        ) : (
          <div className="mt-2 flex flex-wrap gap-2" role="group" aria-labelledby={`${titleId}-q`} data-answers>
            {unsure.options.map((o) => (
              <button key={o} type="button" className="kw-button kw-button-quiet kw-button-edge max-w-full" disabled={busy} onClick={() => answer(o)}>
                {one ? `Yes, ${o}` : o}
              </button>
            ))}
            <button
              type="button"
              className="kw-button kw-button-quiet"
              disabled={busy}
              onClick={() => {
                setMode('change');
                afterRender(() => wordsRef.current?.focus());
              }}
            >
              {one ? 'No' : unsure.options.length > 2 ? 'None of these' : 'Neither'}
            </button>
          </div>
        )}
      </>,
    );
  }

  /** The words field. `ask`: the words answer the question above it, so they go in as that fact's value. */
  function tellField(ask?: { hint: string; max: number; onSend: (words: string) => void; onCancel: () => void }) {
    const send = () => {
      const t = words.trim();
      if (!t) return;
      if (ask) return ask.onSend(t);
      void run(
        () => lifeApi.change(card.moment_id, t),
        () => {
          setWords('');
          setMode('view');
          announce('Got it. I’ll show you before anything happens.');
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
            maxLength={ask?.max ?? 2000}
            onChange={(e) => setWords(e.target.value)}
            aria-label={ask?.hint ?? 'Say it in words'}
            placeholder={ask ? ask.hint : card.kind === 'trip' ? 'Also book a table for Friday night' : 'Say what to change'}
            className="h-11 min-w-0 flex-1 bg-transparent text-ui text-ink placeholder:text-muted focus:outline-none"
          />
          <button type="submit" aria-label="Send" disabled={busy || !words.trim()} className="kw-focus grid h-11 w-11 shrink-0 place-items-center rounded-full md:h-9 md:w-9 text-ink2 hover:bg-raised disabled:opacity-50">
            <ArrowUp size={16} aria-hidden="true" />
          </button>
        </form>
        {ask ? (
          <button type="button" className="kw-button kw-button-quiet -ml-[15px] mt-2" disabled={busy} onClick={ask.onCancel}>
            Cancel
          </button>
        ) : (
          <p className="mt-1.5 text-meta text-muted">Say it in words. I’ll add it as a line and show you before anything happens.</p>
        )}
      </div>
    );
  }

  if (card.needs) {
    const failed = card.lines.filter((l) => l.state === 'failed').map((l) => l.step);
    return article(
      'needs-you',
      <>
        {header({ pill: <span className="kw-chip kw-chip-warn"><Hand size={12} aria-hidden="true" />Needs you</span> })}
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
      {seeSteps}
    </p>
  );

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
        {header({ chip: false, title: short, sub: <p className="mt-0.5 text-meta text-muted">Changing</p> })}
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
              announce(draftOut.size ? `${draftOut.size} left out.` : 'Changes saved.');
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

  // F5: renewal and return. A sure card has its tag chip; an uncertain fact (the price or cancel page of a mail that
  // failed the check) makes it a plain Not sure card with the held line, and the cancel page is then not a link.
  if (card.kind === 'renewal' || card.kind === 'return_by') {
    const doubt = lines.some((l) => (l.facts ?? []).some((f) => f.uncertain));
    const held = (card.uncertain ?? []).filter((u) => u && !(u.options ?? []).length && !u.input && u.held).map((u) => u.held as string);
    const cancel = cancelPage(card);
    const renewal = card.kind === 'renewal';
    return article(
      doubt ? 'uncertain' : 'ready',
      <>
        {header({ pill: doubt ? notSure : card.tag ? <span className="kw-chip">{card.tag}</span> : undefined })}
        {changed}
        <ul className="mt-3 flex flex-col">
          {lines.map((l) => (
            <LineRow key={l.step} line={l} out={leftOut.has(l.step)} />
          ))}
        </ul>
        {held.map((t, i) => (
          <p key={i} className="mt-3 flex items-start gap-2 text-meta text-muted">
            <ShieldAlert size={14} aria-hidden="true" className="mt-0.5 shrink-0" />
            {t}
          </p>
        ))}
        {afterYes}
        {actions(
          <button type="button" className="kw-button kw-button-primary w-full sm:w-auto" disabled={busy} onClick={() => accept(leftOut)}>
            {renewal ? 'Remind me' : 'Looks good'}
          </button>,
          [
            renewal ? (
              cancel ? (
                <a key="x" href={cancel} target="_blank" rel="noopener noreferrer" className="kw-button kw-button-quiet kw-button-edge w-full sm:w-auto">
                  <ExternalLink size={16} aria-hidden="true" />
                  Cancel page
                </a>
              ) : null
            ) : (
              <button
                key="c"
                type="button"
                className="kw-button kw-button-quiet kw-button-edge w-full sm:w-auto"
                disabled={busy}
                onClick={() => {
                  setDraftOut(new Set(leftOut));
                  setMode('change');
                }}
              >
                Change
              </button>
            ),
            <NotNowMenu key="n" card={card} disabled={busy} onPick={notNow} />,
          ].filter(Boolean) as React.ReactNode[],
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
            className="kw-button kw-button-quiet kw-button-edge w-full sm:w-auto"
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
