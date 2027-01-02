// "What's new in kwant X.Y.Z" (spec: next-076/whats-new, design: Mira's whatsnew.html).
// WhatsNewSheetView draws one version; WhatsNewHost decides when it opens. Settings opens it from the kwant card (VersionCard).
import React, { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ArrowRight, ChevronLeft, ExternalLink, List, X } from 'lucide-react';
import { MarkdownRenderer } from './MarkdownRenderer';
import { useEscapeLayer } from '../escape';
import { useMedia } from '../useMedia';
import { useSheetSlide } from '../useSheetSlide';
import { SheetHandle } from './SheetHandle';
import { PHONE_QUERY } from '../layout';
import type { SpaceView } from '../nav';
import {
  ICONS,
  type WhatsNewEntry,
  decideOnLoad,
  fixGroups,
  highlightView,
  markSeen,
  openRequest,
  otherDialogOpen,
  releaseUrl,
  seenVersion,
  shortDate,
  subscribeOpen,
} from '../whatsNewSheet';
import { changelogFor, latestWhatsNew, whatsNewFor } from '../whatsNewContent';
import { setFirstVersion } from '../whatsNew';

/** kwant's own pixel bot with a teal hat: the sheet's and the Settings row's mark. */
export const WhatsNewMark: React.FC<{ size: number }> = ({ size }) => {
  const r = (x: number, y: number, w = 1, h = 1, f = 'rgb(var(--kw-sky-300))') => <rect x={x} y={y} width={w} height={h} style={{ fill: f }} />;
  const eye = 'rgb(var(--kw-zinc-950))';
  return (
    <svg viewBox="0 0 10 10" width={size} height={size} aria-hidden="true" shapeRendering="crispEdges">
      {r(4, 0, 2, 1, 'var(--kw-ok)')}
      {r(2, 1, 6, 1)}
      {r(1, 2, 8, 6)}
      {r(2, 8, 6, 1)}
      {r(3, 4, 1, 2, eye)}
      {r(6, 4, 1, 2, eye)}
      {r(3, 7, 4, 1, eye)}
      {r(2, 7, 1, 1, eye)}
      {r(7, 7, 1, 1, eye)}
    </svg>
  );
};

/** A highlight's pixel icon: `#` pixels in the main lavender, `o` in the softer one. */
const WhatsNewGlyph: React.FC<{ icon: string }> = ({ icon }) => (
  <svg viewBox="0 0 9 9" width={27} height={27} aria-hidden="true" shapeRendering="crispEdges">
    {(ICONS[icon] ?? []).flatMap((row, y) =>
      [...row.matchAll(/#+|o+/g)].map((run) => (
        <rect key={`${run.index}-${y}`} x={run.index} y={y} width={run[0].length} height={1} style={{ fill: `rgb(var(--kw-sky-${run[0][0] === '#' ? 300 : 500}))` }} />
      )),
    )}
  </svg>
);

const focus = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400';

export interface SheetProps {
  entry: WhatsNewEntry;
  /** That version's CHANGELOG section; without it there's no "All changes". */
  changelog: string | null;
  phone: boolean;
  /** Opened after an update: "Updated from <from>" (or "Updated" with no earlier version known). Null when opened by hand. */
  updatedFrom: string | null | undefined;
  onClose: () => void;
  /** "Show me": open a place in the app. */
  onOpen: (view: SpaceView) => void;
  /** Start on the All changes view (screenshots). */
  initialPage?: 'main' | 'all';
  /** Only the release notes (`changelog`), for a version this app has no sheet for yet. */
  notesOnly?: boolean;
}

/** The sheet itself, without deciding when: what tests and screenshots render. */
export const WhatsNewSheetView: React.FC<SheetProps> = ({ entry, changelog, phone, updatedFrom, onClose, onOpen, initialPage = 'main', notesOnly = false }) => {
  const [page, setPage] = useState<'main' | 'all'>(notesOnly || (initialPage === 'all' && changelog) ? 'all' : 'main');
  const rootRef = useRef<HTMLDivElement>(null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const fixesId = useId();
  useEscapeLayer(rootRef, true, onClose, { modal: true });
  // On a phone, the handle and the whole header slide the sheet down to close it. The list below only scrolls.
  const slide = useSheetSlide(rootRef, phone, onClose);

  // Switching views starts at the top, with focus on the new title (as a page change would).
  const first = useRef(true);
  useEffect(() => {
    if (first.current) return void (first.current = false);
    bodyRef.current?.scrollTo?.({ top: 0 });
    titleRef.current?.focus();
  }, [page]);

  const date = shortDate(entry.date);
  const groups = fixGroups(entry);
  // The first picture sits above the list; any other stays small beside its highlight.
  const lead = entry.highlights.find((h) => h.image);
  const img = (name: string) => `/whatsnew/${entry.version}/${name}`;

  const btnH = phone ? 'h-12' : 'h-10';
  const ghost = `inline-flex ${btnH} items-center justify-center gap-1.5 rounded-xl border border-ink/[0.14] bg-ink/[0.03] px-3.5 text-ui font-medium text-zinc-200 hover:bg-ink/[0.08] hover:text-zinc-50 ${focus}`;
  const primary = `inline-flex ${btnH} min-w-[120px] items-center justify-center rounded-xl bg-accent-gradient kw-hover-deepen px-5 text-ui font-semibold text-white shadow-card ${phone ? 'flex-1' : ''} ${focus}`;
  const close = (
    <button
      type="button"
      onClick={onClose}
      aria-label="Close"
      className={`absolute ${phone ? 'right-2 top-3.5 h-11 w-11' : 'right-3 top-3 h-8 w-8'} grid place-items-center rounded-lg text-zinc-400 hover:bg-ink/[0.06] hover:text-zinc-100 ${focus}`}
    >
      <X size={15} aria-hidden="true" />
    </button>
  );
  const gotIt = (
    <button type="button" onClick={onClose} className={primary} data-whats-new-done>
      Got it
    </button>
  );

  const main = (
    <>
      <div {...slide} className={`flex shrink-0 items-center ${phone ? 'gap-3 py-3 pl-[18px] pr-[52px]' : 'gap-3.5 pb-3.5 pl-6 pr-14 pt-5'}`}>
        <span className={`grid shrink-0 place-items-center rounded-xl bg-surface-overlay ring-1 ring-inset ring-hairline ${phone ? 'h-10 w-10' : 'h-11 w-11'}`}>
          <WhatsNewMark size={phone ? 26 : 30} />
        </span>
        <div className="min-w-0">
          <p className="m-0 text-meta leading-[18px] text-zinc-400" data-whats-new-eyebrow>
            {updatedFrom !== null ? (
              <>
                <b className="font-medium text-ok">Updated</b>
                {updatedFrom ? ` from ${updatedFrom}` : ''} · {date}
              </>
            ) : (
              `Released ${date}`
            )}
          </p>
          <h2 ref={titleRef} id={titleId} tabIndex={-1} className={`m-0 font-semibold tracking-[-.005em] text-zinc-50 outline-none ${phone ? 'text-body leading-6' : 'text-title leading-[26px]'}`}>
            What’s new in kwant {entry.version}
          </h2>
        </div>
      </div>
      {close}
      {/* Focusable, so the arrow keys and Page Down scroll it. The ring is drawn inside, where nothing clips it. */}
      <div
        ref={bodyRef}
        tabIndex={0}
        role="group"
        aria-label="What’s new"
        className={`min-h-0 flex-1 overflow-y-auto overscroll-contain pb-7 outline-none focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-400 ${phone ? 'px-[18px]' : 'px-6'}`}
      >
        {lead && (
          <img
            src={img(lead.image!)}
            alt=""
            className="mb-2 block aspect-[2/1] w-full rounded-2xl bg-sunken object-cover outline outline-1 -outline-offset-1 outline-[color:var(--kw-hairline-strong)]"
          />
        )}
        <ul className="m-0 list-none p-0">
          {entry.highlights.map((h, i) => {
            const view = highlightView(h);
            return (
              <li
                key={h.id}
                className={`flex items-start ${h.icon ? (phone ? 'gap-3' : 'gap-3.5') : 'gap-2.5'} ${i > 0 ? 'border-t border-hairline py-3.5' : `pb-3.5 ${lead ? 'pt-2' : 'pt-1'}`}`}
                data-highlight={h.id}
              >
                {h.icon ? (
                  <span className={`mt-0.5 grid shrink-0 place-items-center rounded-2xl bg-surface-overlay ring-1 ring-inset ring-hairline ${phone ? 'h-10 w-10' : 'h-11 w-11'}`}>
                    <WhatsNewGlyph icon={h.icon} />
                  </span>
                ) : (
                  <span aria-hidden="true" className="mt-2 h-1.5 w-1.5 shrink-0 bg-sky-400" />
                )}
                <div className="min-w-0 flex-1">
                  <h3 className="m-0 text-body font-semibold leading-[22px] text-zinc-100">{h.title}</h3>
                  <p className={`mb-0 mt-0.5 text-pretty text-ui text-zinc-300 ${phone ? 'leading-5' : 'leading-[21px]'}`}>{h.text}</p>
                  {view && (
                    <button
                      type="button"
                      onClick={() => onOpen(view)}
                      aria-label={`Show me: ${h.title}`}
                      className={`-mb-1 -ml-2 mt-1.5 inline-flex items-center gap-1.5 rounded-lg px-2 text-ui font-semibold text-accent-ink hover:bg-sky-500/[0.14] ${phone ? 'h-11' : 'h-8'} ${focus}`}
                    >
                      Show me <ArrowRight size={14} aria-hidden="true" />
                    </button>
                  )}
                </div>
                {h.image && h !== lead && (
                  <img
                    src={img(h.image)}
                    alt=""
                    className={`mt-1 block aspect-[16/10] shrink-0 rounded-[10px] bg-sunken object-cover ${phone ? 'w-[88px]' : 'w-[120px]'}`}
                  />
                )}
              </li>
            );
          })}
        </ul>
        {groups.length > 0 && (
          <section aria-labelledby={fixesId} className="mt-2.5 border-t border-hairline-strong pt-5" data-whats-new-fixes>
            <h3 id={fixesId} className="m-0 mb-1 text-body font-semibold leading-[22px] text-zinc-100">
              Also improved
            </h3>
            {groups.map(({ area, lines }, i) => {
              const list = (
                <ul className="m-0 grid list-none gap-2 p-0">
                  {lines.map((line, n) => (
                    <li key={n} className="relative text-pretty pl-3.5 text-ui leading-5 text-zinc-300">
                      <span aria-hidden="true" className="absolute left-0 top-2 h-1 w-1 bg-zinc-600" />
                      {line}
                    </li>
                  ))}
                </ul>
              );
              if (!area) return <div key="flat" className="pt-2">{list}</div>;
              return (
                <div key={area} className={`${i > 0 ? 'border-t border-hairline' : ''} ${phone ? 'py-3.5' : 'grid grid-cols-[144px_minmax(0,1fr)] gap-x-4 py-3'}`} data-area={area}>
                  <h4 className={`m-0 text-ui font-medium leading-5 text-zinc-200 ${phone ? 'mb-2' : ''}`}>{area}</h4>
                  {list}
                </div>
              );
            })}
            {!!entry.more && changelog && (
              <p className={`mb-0 mt-1 text-ui leading-5 text-zinc-400 ${groups[0].area && !phone ? 'ml-[174px]' : 'ml-3.5'}`}>And {entry.more} more in All changes.</p>
            )}
          </section>
        )}
      </div>
      <div className={`relative flex shrink-0 items-center gap-2.5 border-t border-ink/[0.07] bg-surface-raised ${phone ? 'px-4 pb-[calc(14px+env(safe-area-inset-bottom))] pt-3' : 'px-6 pb-[18px] pt-3.5'}`}>
        <span aria-hidden="true" className="pointer-events-none absolute inset-x-0 bottom-full h-6 bg-gradient-to-t from-[var(--kw-surface-raised)] to-transparent" />
        {changelog && (
          <button type="button" onClick={() => setPage('all')} className={ghost}>
            <List size={15} aria-hidden="true" /> All changes
          </button>
        )}
        {!phone && <span className="flex-1" />}
        {gotIt}
      </div>
    </>
  );

  const all = (
    <>
      <div {...slide} className={`flex shrink-0 flex-col items-start gap-1 ${phone ? 'py-3 pl-[18px] pr-[52px]' : 'pb-3.5 pl-6 pr-14 pt-5'}`}>
        {notesOnly ? (
          <p className="m-0 text-meta leading-[18px] text-zinc-400" data-whats-new-eyebrow>
            {date ? `Released ${date}` : 'New version'}
          </p>
        ) : (
        <button
          type="button"
          onClick={() => setPage('main')}
          className={`-ml-1 inline-flex items-center gap-1 rounded-lg pl-1 pr-2 text-ui font-medium text-zinc-300 hover:bg-ink/[0.06] hover:text-zinc-100 ${phone ? 'h-11' : 'h-8'} ${focus}`}
        >
          <ChevronLeft size={15} aria-hidden="true" /> What’s new
        </button>
        )}
        <h2 ref={titleRef} id={titleId} tabIndex={-1} className={`m-0 font-semibold text-zinc-50 outline-none ${phone ? 'text-body leading-6' : 'text-title leading-[26px]'}`}>
          {notesOnly ? `What’s new in kwant ${entry.version}` : `All changes in ${entry.version}`}
        </h2>
      </div>
      {close}
      <div ref={bodyRef} className={`min-h-0 flex-1 overflow-y-auto overscroll-contain select-text text-ui text-zinc-300 ${phone ? 'px-[18px] pb-4' : 'px-6 pb-[18px]'}`} data-whats-new-all>
        <MarkdownRenderer content={changelog ?? ''} />
      </div>
      <div className={`flex shrink-0 items-center gap-2.5 border-t border-ink/[0.07] bg-surface-raised ${phone ? 'px-4 pb-[calc(14px+env(safe-area-inset-bottom))] pt-3' : 'px-6 pb-[18px] pt-3.5'}`}>
        <a href={releaseUrl(entry.version)} target="_blank" rel="noreferrer" className={ghost}>
          <ExternalLink size={15} aria-hidden="true" /> On GitHub
        </a>
        {!phone && <span className="flex-1" />}
        {gotIt}
      </div>
    </>
  );

  return (
    <div
      className={`fixed inset-0 z-[80] bg-scrim ${phone ? 'flex items-end' : 'grid place-items-center p-10'}`}
      onClick={onClose}
      data-whats-new={entry.version}
    >
      <div
        ref={rootRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onClick={(e) => e.stopPropagation()}
        className={
          phone
            ? 'relative flex max-h-[88vh] w-full flex-col overflow-hidden rounded-t-[20px] border border-b-0 border-ink/[0.14] bg-surface-raised outline-none animate-[t-sheet_200ms_ease-out] motion-reduce:animate-none'
            : 'relative flex max-h-[min(760px,calc(100vh-80px))] w-[640px] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-2xl border border-ink/[0.14] bg-surface-raised shadow-panel outline-none animate-[t-rise_180ms_ease-out] motion-reduce:animate-none'
        }
      >
        {phone && <SheetHandle slide={slide} />}
        {page === 'all' ? all : main}
      </div>
    </div>
  );
};

interface Open {
  entry: WhatsNewEntry;
  updatedFrom: string | null | undefined;
  /** Release notes only: a version with no sheet in this app (the one an update offers). */
  notes?: string;
}

/** A sheet for a version this app doesn't bundle: its release notes, nothing else. */
const notesEntry = (version: string, date: string | null | undefined): WhatsNewEntry => ({
  version,
  date: date && /^\d{4}-\d{2}-\d{2}/.test(date) ? date.slice(0, 10) : '',
  highlights: [],
  fixes: [],
});

/**
 * Opens the sheet once per device after an update, and whenever the update banner or Settings › About asks.
 * `firstVersion`: the server's record of the version this install first started at, null until the space
 * has loaded. Mounted once inside the space.
 */
export const WhatsNewHost: React.FC<{ firstVersion: string | null; onOpen: (view: SpaceView) => void; latest?: WhatsNewEntry | null }> = ({
  firstVersion,
  onOpen,
  latest = latestWhatsNew(),
}) => {
  const phone = useMedia(PHONE_QUERY);
  const [open, setOpen] = useState<Open | null>(null);
  const isOpen = !!open;

  // "New" stickers skip what this install already had (#1802). Layout effect: settled before paint, so a fresh
  // install never flashes one. Unmounted (left the space), stickers wait again until the next space says.
  useLayoutEffect(() => {
    setFirstVersion(firstVersion);
    return () => setFirstVersion(null);
  }, [firstVersion]);

  // After an update: once per version per device, never over another dialog.
  useEffect(() => {
    if (!latest || isOpen) return;
    const seen = seenVersion();
    const todo = decideOnLoad(seen, latest.version, firstVersion);
    if (todo === 'record') markSeen(latest.version);
    if (todo !== 'show') return;
    const tryOpen = () => {
      if (otherDialogOpen()) return false;
      markSeen(latest.version);
      // No stored key: someone upgrading from 0.7.5 or earlier, from a version we can't name.
      setOpen({ entry: latest, updatedFrom: seen ?? '' });
      return true;
    };
    if (tryOpen() || typeof MutationObserver === 'undefined') return;
    const watch = new MutationObserver(() => {
      if (tryOpen()) watch.disconnect();
    });
    watch.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-modal', 'role', 'open'] });
    return () => watch.disconnect();
  }, [latest, firstVersion, isOpen]);

  // Asked for by hand (banner, Settings): opens over Settings, since that's where the person is.
  const req = useSyncExternalStore(subscribeOpen, openRequest, openRequest);
  const handled = useRef(req?.seq ?? 0);
  useEffect(() => {
    if (!req || req.seq === handled.current) return;
    handled.current = req.seq;
    const entry = whatsNewFor(req.version);
    if (!entry) {
      if (req.notes?.trim()) setOpen({ entry: notesEntry(req.version, req.date), updatedFrom: null, notes: req.notes });
      return;
    }
    markSeen(entry.version);
    setOpen({ entry, updatedFrom: null });
  }, [req]);

  // The CHANGELOG section comes from its own file: "All changes" appears once it's here.
  const [notes, setNotes] = useState<{ version: string; text: string | null } | null>(null);
  useEffect(() => {
    if (!open || open.notes !== undefined) return;
    const version = open.entry.version;
    let live = true;
    void changelogFor(version).then((text) => live && setNotes({ version, text }));
    return () => {
      live = false;
    };
  }, [open]);

  if (!open) return null;
  return (
    <WhatsNewSheetView
      key={open.entry.version}
      entry={open.entry}
      changelog={open.notes ?? (notes?.version === open.entry.version ? notes.text : null)}
      notesOnly={open.notes !== undefined}
      phone={phone}
      updatedFrom={open.updatedFrom}
      onClose={() => setOpen(null)}
      onOpen={(view) => {
        setOpen(null);
        onOpen(view);
      }}
    />
  );
};

/** Whether the banner's "See what's new" has something to open for `version`. */
export const hasWhatsNew = (version: string) => !!whatsNewFor(version);
