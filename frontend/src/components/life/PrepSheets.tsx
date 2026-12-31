// kwant Life F2: the Prep card's two sheets (Why am I seeing this, Every step after Looks good; mockup 10) and the
// Not now menu. Phone: a bottom sheet with a grab bar. Desktop: a 440 px drawer on the right. Escape closes,
// focus stays inside and goes back to the opener (useEscapeLayer modal).
import React, { useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { BellOff, CalendarDays, ChevronDown, Info, Lock, MailCheck, Route, Sparkles, Sunrise, X } from 'lucide-react';
import { useAfterRender } from '../../focusAfterRender';
import { useEscapeLayer } from '../../escape';
import { resolveBlock } from '../results/registry';
import { KIND_NEVER, lineBits, shownLines, shownQuotes } from '../../life/prepCard';
import type { NotNowUntil, PrepCard, PrepQuote, PrepStepRow } from '../../life/prepTypes';
import { useSheetSlide } from '../../useSheetSlide';
import { SheetHandle } from '../SheetHandle';

export const reduceMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

const Sheet: React.FC<{ phone: boolean; title: string; sub?: string; onClose: () => void; data: string; children: React.ReactNode; footer?: React.ReactNode }> = ({
  phone,
  title,
  sub,
  onClose,
  data,
  children,
  footer,
}) => {
  const root = useRef<HTMLDivElement>(null);
  const titleId = useId();
  useEscapeLayer(root, true, onClose, { modal: true });
  const slide = useSheetSlide(root, phone, onClose);
  const still = reduceMotion();
  return createPortal(
    <div className="fixed inset-0 z-[80] bg-scrim" onClick={onClose} data-life-scrim>
      <div
        ref={root}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        data-life-sheet={data}
        onClick={(e) => e.stopPropagation()}
        className={`flex flex-col bg-raised text-ink outline-none ring-1 ring-hairline-strong shadow-float ${still ? '' : phone ? 'animate-[t-sheet_200ms_ease-out]' : 'animate-[t-rise_180ms_ease-out]'} motion-reduce:animate-none ${
          phone ? 'absolute inset-x-0 bottom-0 max-h-[88%] rounded-t-[24px]' : 'absolute bottom-2 right-2 top-2 w-[440px] max-w-[calc(100vw-16px)] rounded-[var(--kw-r-lg)]'
        }`}
      >
        {phone && <SheetHandle slide={slide} />}
        <div {...slide} className="flex items-start gap-3 px-5 pb-2 pt-4">
          <div className="min-w-0 flex-1">
            <h2 id={titleId} className="text-body font-semibold text-ink">
              {title}
            </h2>
            {sub && <p className="mt-0.5 text-meta text-muted">{sub}</p>}
          </div>
          <button type="button" aria-label="Close" onClick={onClose} className="-mr-2 -mt-1 grid h-11 w-11 shrink-0 place-items-center rounded-[var(--kw-r-md)] text-ink2 hover:bg-sunken kw-focus">
            <X size={20} aria-hidden="true" />
          </button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">{children}</div>
        {footer && <div className="border-t border-hairline px-5 py-3">{footer}</div>}
      </div>
    </div>,
    document.body,
  );
};

/** A quote with its unsure words marked (React text only, never HTML). */
export const QuoteText: React.FC<{ q: PrepQuote }> = ({ q }) => {
  const at = q.mark ? q.text.indexOf(q.mark) : -1;
  if (!q.mark || at < 0) return <>{`“${q.text}”`}</>;
  return (
    <>
      “{q.text.slice(0, at)}
      <mark className="rounded-sm bg-warn-soft px-0.5 text-ink">{q.mark}</mark>
      {q.text.slice(at + q.mark.length)}”
    </>
  );
};

export const QuoteBlock: React.FC<{ q: PrepQuote }> = ({ q }) => (
  <blockquote className="rounded-[var(--kw-r-md)] border-l-2 border-accent bg-sunken px-3 py-2">
    <p className="text-ui text-ink [overflow-wrap:anywhere]">
      <QuoteText q={q} />
    </p>
    <cite className="mt-1 block text-meta not-italic text-muted">{q.source}</cite>
  </blockquote>
);

const NOTE_ICON = [MailCheck, Route, Info];

export const WhySheet: React.FC<{ card: PrepCard; phone: boolean; onClose: () => void; onNever: () => void }> = ({ card, phone, onClose, onNever }) => {
  const quotes = shownQuotes(card.why.quotes);
  const list: PrepQuote[] = quotes.length ? quotes : card.why.quote ? [{ text: card.why.quote, source: card.why.source }] : [];
  const notes = [card.why.rule, ...(card.why.notes ?? [])].filter((n) => typeof n === 'string' && n.trim());
  return (
    <Sheet phone={phone} title="Why am I seeing this?" sub={card.title} onClose={onClose} data="why">
      {list.length > 0 && (
        <section aria-labelledby="life-why-src" className="mt-2">
          <h3 id="life-why-src" className="mb-2 text-meta font-semibold text-ink2">
            Where it came from
          </h3>
          <div className="flex flex-col gap-2">
            {list.map((q, i) => (
              <QuoteBlock key={i} q={q} />
            ))}
          </div>
        </section>
      )}
      {notes.length > 0 && (
        <section aria-labelledby="life-why-now" className="mt-4">
          <h3 id="life-why-now" className="mb-2 text-meta font-semibold text-ink2">
            Why now
          </h3>
          <ul className="flex flex-col gap-2">
            {notes.map((n, i) => {
              const Icon = i === 0 ? Sparkles : NOTE_ICON[(i - 1) % NOTE_ICON.length];
              return (
                <li key={i} className="flex gap-2 text-ui text-ink2">
                  <Icon size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-muted" />
                  <span className="min-w-0 [overflow-wrap:anywhere]">{n}</span>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <div className="mt-5 flex flex-wrap gap-2">
        <button type="button" className={`kw-button kw-button-quiet kw-button-edge ${phone ? 'h-11 w-full' : ''}`} onClick={onNever}>
          <BellOff size={16} aria-hidden="true" />
          {KIND_NEVER[card.kind] ?? 'Never prepare these'}
        </button>
      </div>
    </Sheet>
  );
};

const ModePill: React.FC<{ mode: 'auto' | 'ask' }> = ({ mode }) =>
  mode === 'ask' ? <span className="kw-chip kw-chip-warn shrink-0">asks you first</span> : <span className="kw-chip kw-chip-ok shrink-0">on its own</span>;

/** The rows for See every step: the card's own list, or one row per line that will run. */
export function stepRows(card: PrepCard, leftOut: ReadonlySet<string> = new Set()): PrepStepRow[] {
  if (Array.isArray(card.steps) && card.steps.length) return card.steps.filter((r) => !r.step || !leftOut.has(r.step));
  return shownLines(card)
    .filter((l) => !leftOut.has(l.step))
    .map((l) => ({ title: l.label || (lineBits(l) ?? []).map((b) => b.text).join(''), mode: l.mode }));
}

export const StepsSheet: React.FC<{ card: PrepCard; phone: boolean; leftOut: ReadonlySet<string>; onClose: () => void }> = ({ card, phone, leftOut, onClose }) => {
  const rows = stepRows(card, leftOut);
  const auto = rows.filter((r) => r.mode === 'auto').length;
  const sub = card.steps_sub || `${auto} run on their own, ${rows.length - auto} ask you first.`;
  // What the prepare steps already made, drawn by the smart-result renderers (only for lines the card shows).
  const blocks = shownLines(card)
    .filter((l) => !leftOut.has(l.step) && l.block)
    .map((l) => ({ step: l.step, hit: resolveBlock(l.block, null) }))
    .filter((b): b is { step: string; hit: NonNullable<ReturnType<typeof resolveBlock>> } => !!b.hit);
  return (
    <Sheet
      phone={phone}
      title="Every step after “Looks good”"
      sub={sub}
      onClose={onClose}
      data="steps"
      footer={
        <p className="flex items-center gap-2 text-meta text-muted">
          <Lock size={14} aria-hidden="true" className="shrink-0" />
          Nothing is sent or bought without your yes.
        </p>
      }
    >
      <ol className="mt-2 flex flex-col">
        {rows.map((r, i) => (
          <li key={i} className="flex items-start gap-3 border-b border-hairline py-3 last:border-b-0">
            <span aria-hidden="true" className="grid h-6 w-6 shrink-0 place-items-center rounded-full bg-sunken text-meta font-semibold text-ink2">
              {i + 1}
            </span>
            <div className="min-w-0 flex-1">
              <p className="text-ui font-medium text-ink [overflow-wrap:anywhere]">{r.title}</p>
              {r.reason && <p className="mt-0.5 text-meta text-muted [overflow-wrap:anywhere]">{r.reason}</p>}
            </div>
            <ModePill mode={r.mode} />
          </li>
        ))}
      </ol>
      {blocks.length > 0 && (
        <section aria-label="Already prepared" className="mt-4">
          <h3 className="text-meta font-semibold text-ink2">Already prepared</h3>
          {blocks.map(({ step, hit }) => {
            const C = hit.renderer.Component;
            return <C key={step} block={hit.block} messageId={`life-${card.moment_id}`} reply={null} ask={() => {}} />;
          })}
        </section>
      )}
    </Sheet>
  );
};

/** Not now ⌄: Tomorrow, Next week, then Never for this kind. Arrow keys move, Escape closes. */
export const NotNowMenu: React.FC<{ card: PrepCard; disabled?: boolean; onPick: (u: NotNowUntil) => void; className?: string }> = ({ card, disabled, onPick, className = '' }) => {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const id = useId();
  const afterRender = useAfterRender();
  // Escape hands focus back to Not now; a pick or an outside click doesn't (the card decides where focus goes).
  useEscapeLayer(menu, open, () => {
    setOpen(false);
    afterRender(() => trigger.current?.focus());
  });
  useEffect(() => {
    if (!open) return;
    menu.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
    const away = (e: PointerEvent) => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [open]);
  const move = (e: React.KeyboardEvent) => {
    const items = [...(menu.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const go = (i: number) => items[(i + items.length) % items.length]?.focus();
    if (e.key === 'ArrowDown') (e.preventDefault(), go(at + 1));
    else if (e.key === 'ArrowUp') (e.preventDefault(), go(at - 1));
    else if (e.key === 'Home') (e.preventDefault(), go(0));
    else if (e.key === 'End') (e.preventDefault(), go(items.length - 1));
    else if (e.key === 'Tab') setOpen(false);
  };
  const pick = (u: NotNowUntil) => {
    setOpen(false);
    onPick(u);
  };
  const item = 'flex min-h-11 w-full items-center gap-2.5 rounded-[var(--kw-r-sm)] px-3 text-left text-ui text-ink hover:bg-sunken focus-visible:bg-sunken focus-visible:-outline-offset-2 sm:min-h-9';
  return (
    <div ref={wrap} className={`relative ${className}`}>
      <button
        ref={trigger}
        type="button"
        className="kw-button kw-button-quiet w-full"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        disabled={disabled}
        onClick={() => setOpen((o) => !o)}
      >
        Not now
        <ChevronDown size={16} aria-hidden="true" />
      </button>
      {open && (
        <div
          ref={menu}
          id={id}
          role="menu"
          aria-label="Not now"
          onKeyDown={move}
          className="absolute bottom-full right-0 z-30 mb-1 w-56 rounded-[var(--kw-r-md)] bg-raised p-1 ring-1 ring-hairline-strong shadow-float"
        >
          <button type="button" role="menuitem" tabIndex={-1} className={item} onClick={() => pick('tomorrow')}>
            <Sunrise size={16} aria-hidden="true" className="shrink-0 text-muted" />
            Tomorrow
          </button>
          <button type="button" role="menuitem" tabIndex={-1} className={item} onClick={() => pick('next_week')}>
            <CalendarDays size={16} aria-hidden="true" className="shrink-0 text-muted" />
            Next week
          </button>
          <div role="separator" className="my-1 h-px bg-[var(--kw-hairline)]" />
          <button type="button" role="menuitem" tabIndex={-1} className={item} onClick={() => pick('never_kind')}>
            <BellOff size={16} aria-hidden="true" className="shrink-0 text-muted" />
            {KIND_NEVER[card.kind] ?? 'Never prepare these'}
          </button>
        </div>
      )}
    </div>
  );
};
