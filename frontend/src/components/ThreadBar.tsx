import React, { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Archive, ArchiveRestore, ArrowLeft, ArrowRightLeft, Check, ChevronDown, HelpCircle, Loader2, MessageSquare, Pencil, Plus, RotateCw, Square } from 'lucide-react';
import { Badge, BadgeKind, Thread, TurnMap, sortThreads, threadBadge, writingBadge } from '../threads';
import { editable, useKeyboardUp } from '../keyboard';
import { leaveToIme } from '../ime';
import { useSheetSlide } from '../useSheetSlide';
import { SheetHandle } from './SheetHandle';

const BADGE_STYLE: Record<BadgeKind, string> = {
  working: 'text-sky-300 bg-sky-500/10 border-sky-500/30',
  waiting: 'text-warn bg-warn/10 border-warn/30',
  // Grey like the in-chat "In line" line: waiting its turn isn't waiting on you (0.7.7 final check, F).
  queued: 'text-zinc-300 bg-zinc-800/60 border-zinc-600',
  done: 'text-ok bg-ok/10 border-ok/30',
  failed: 'text-bad bg-bad/10 border-bad/30',
  interrupted: 'text-warn bg-warn/10 border-warn/30',
  cancelled: 'text-zinc-400 bg-zinc-800/60 border-zinc-700',
};

export const StatusBadge: React.FC<{ badge: Badge; className?: string }> = ({ badge, className = '' }) => (
  <span
    className={`inline-flex items-center gap-1 px-1.5 py-px rounded-full bg-raised text-meta font-medium whitespace-nowrap ${BADGE_STYLE[badge.kind]} ${className}`}
  >
    {badge.kind === 'working' && <Loader2 size={9} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
    {badge.kind === 'waiting' && <HelpCircle size={9} aria-hidden="true" />}
    {badge.label}
  </span>
);

export interface ThreadBarProps {
  kwantName: string;
  /** undefined while loading. */
  threads: Thread[] | undefined;
  error: string | null;
  openThreadId: string | null;
  turns: TurnMap;
  /** Turns paused on a question to the person. */
  awaiting?: ReadonlySet<string>;
  /** Badge for the direct chat itself (working / queued). */
  directBadge: Badge | null;
  /** 25a: the open conversation's reply is still being written (its live card is up), so it reads "Working". */
  openWriting?: boolean;
  showArchived: boolean;
  onToggleArchived: () => void;
  onOpenDirect: () => void;
  onOpenThread: (t: Thread) => void;
  onNewThread: () => Promise<string | void>;
  onRetry: () => void;
}

const chip =
  'flex items-center gap-1.5 shrink-0 max-w-[15rem] px-2.5 py-1 rounded-lg border text-meta transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500';
const chipIdle = 'border-zinc-800 bg-zinc-900/60 text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800/70';
const chipOpen = 'border-zinc-600 bg-zinc-800 text-zinc-100';

/**
 * An agent's conversations: the direct chat first, then delegated and user threads, each with its
 * status. Scrolls sideways, so it fits narrow screens.
 */
export const ThreadBar: React.FC<ThreadBarProps> = ({
  kwantName,
  threads,
  error,
  openThreadId,
  turns,
  awaiting,
  directBadge,
  openWriting,
  showArchived,
  onToggleArchived,
  onOpenDirect,
  onOpenThread,
  onNewThread,
  onRetry,
}) => {
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const visible = threads ? sortThreads(threads, showArchived) : [];
  const archivedCount = threads?.filter((t) => t.archived).length ?? 0;

  const create = async () => {
    setCreating(true);
    setCreateError(null);
    const err = await onNewThread();
    if (err) setCreateError(err);
    setCreating(false);
  };

  return (
    <nav aria-label={`Conversations with ${kwantName}`} className="border-b border-zinc-800/80 bg-zinc-950/60 px-3 sm:px-6 py-2">
      <ul className="flex items-center gap-1.5 overflow-x-auto pb-0.5 -mb-0.5" role="list">
        <li>
          <button
            type="button"
            onClick={onOpenDirect}
            aria-current={!openThreadId ? 'page' : undefined}
            className={`${chip} ${!openThreadId ? chipOpen : chipIdle}`}
          >
            <MessageSquare size={12} aria-hidden="true" className="shrink-0" />
            <span className="truncate">Direct chat</span>
            {directBadge && <StatusBadge badge={directBadge} />}
          </button>
        </li>

        {threads === undefined && !error && (
          <li className="flex items-center gap-1.5 px-2 text-meta text-zinc-500" aria-live="polite">
            <Loader2 size={11} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
            Loading conversations…
          </li>
        )}

        {error && (
          <li className="flex items-center gap-1.5 px-1 text-meta text-bad" role="alert">
            <span>Couldn't load conversations.</span>
            <button
              type="button"
              onClick={onRetry}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded border border-bad/30 hover:bg-bad/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-bad"
            >
              <RotateCw size={10} aria-hidden="true" /> Retry
            </button>
          </li>
        )}

        {visible.map((t) => {
          const isOpen = openThreadId === t.id;
          const badge = isOpen ? writingBadge(threadBadge(t, turns, awaiting), !!openWriting) : threadBadge(t, turns, awaiting);
          const delegated = t.kind === 'delegation';
          return (
            <li key={t.id}>
              <button
                type="button"
                onClick={() => onOpenThread(t)}
                aria-current={isOpen ? 'page' : undefined}
                title={t.title}
                className={`${chip} ${isOpen ? chipOpen : chipIdle} ${t.archived ? 'opacity-60' : ''}`}
              >
                {delegated ? (
                  <ArrowRightLeft size={12} aria-hidden="true" className="shrink-0 text-warn/90" />
                ) : (
                  <MessageSquare size={12} aria-hidden="true" className="shrink-0" />
                )}
                <span className="truncate">
                  <span className="sr-only">{delegated ? 'Delegated: ' : 'Conversation: '}</span>
                  {t.title}
                  {t.archived && <span className="sr-only"> (archived)</span>}
                </span>
                {badge && <StatusBadge badge={badge} />}
              </button>
            </li>
          );
        })}

        {threads !== undefined && visible.length === 0 && !error && (
          <li className="hidden sm:block px-1 text-meta text-zinc-500">No other conversations yet.</li>
        )}

        <li>
          <button
            type="button"
            onClick={create}
            disabled={creating}
            className={`${chip} border-dashed border-zinc-700 text-sky-300 hover:bg-sky-500/10 disabled:opacity-50`}
            title={`Start a separate conversation with ${kwantName}`}
          >
            <Plus size={12} aria-hidden="true" />
            <span>{creating ? 'Starting…' : 'New'}</span>
          </button>
        </li>

        {archivedCount > 0 && (
          <li>
            <button
              type="button"
              onClick={onToggleArchived}
              aria-pressed={showArchived}
              className={`${chip} ${chipIdle}`}
            >
              <Archive size={12} aria-hidden="true" />
              <span>{showArchived ? 'Hide archived' : `Archived (${archivedCount})`}</span>
            </button>
          </li>
        )}
      </ul>
      {createError && (
        <p role="alert" className="mt-1 text-meta text-bad">
          {createError}
        </p>
      )}
    </nav>
  );
};

/** The status dot on the phone header's second line: violet while working, amber while it waits on you, grey while queued (never holo). */
export function statusDot(badge: Badge | null): { tone: 'working' | 'waiting' | 'queued'; label: string } | null {
  if (!badge) return null;
  if (badge.kind === 'working') return { tone: 'working', label: badge.label };
  if (badge.kind === 'waiting') return { tone: 'waiting', label: badge.label };
  if (badge.kind === 'queued') return { tone: 'queued', label: badge.label };
  return null;
}

const sheetRow =
  'w-full min-h-[52px] flex items-center gap-3 px-4 text-left text-body leading-5 text-zinc-100 hover:bg-ink/[0.06] active:bg-ink/[0.06] focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent-ink';

/**
 * Phone (spec A2): the bot's conversations folded into the header. Line 2 shows the open one
 * ("Direct chat ▾" or the thread's title) with a status dot; tapping it opens the same list as the
 * desktop thread bar in a bottom sheet, "+ New thread" first.
 */
export const ThreadPicker: React.FC<ThreadBarProps> = ({
  kwantName,
  threads,
  error,
  openThreadId,
  turns,
  awaiting,
  directBadge,
  openWriting,
  showArchived,
  onToggleArchived,
  onOpenDirect,
  onOpenThread,
  onNewThread,
  onRetry,
}) => {
  const [open, setOpen] = useState(false);
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const sheetRef = useRef<HTMLDivElement>(null);
  const visible = threads ? sortThreads(threads, showArchived) : [];
  const archivedCount = threads?.filter((t) => t.archived).length ?? 0;
  const current = openThreadId ? threads?.find((t) => t.id === openThreadId) : undefined;
  const label = openThreadId ? current?.title ?? 'Conversation' : 'Direct chat';
  const badge = writingBadge(current ? threadBadge(current, turns, awaiting) : openThreadId ? null : directBadge, !!openWriting);
  const dot = statusDot(badge);

  const close = () => {
    setOpen(false);
    triggerRef.current?.focus();
  };
  const slide = useSheetSlide(sheetRef, open, close);
  useEffect(() => {
    if (!open) return;
    sheetRef.current?.querySelector<HTMLElement>('button')?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        close();
      }
    };
    document.addEventListener('keydown', onKey, true);
    return () => document.removeEventListener('keydown', onKey, true);
  }, [open]);

  const pick = (fn: () => void) => {
    fn();
    setOpen(false);
  };
  const create = async () => {
    setCreating(true);
    setCreateError(null);
    const err = await onNewThread();
    setCreating(false);
    if (err) setCreateError(err);
    else setOpen(false);
  };

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        data-compact
        data-thread-picker
        onClick={() => {
          setCreateError(null);
          setOpen(true);
        }}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`${label}${dot ? `, ${dot.label}` : ''}. Switch conversation with ${kwantName}`}
        // The line is 16 px; the ::after reaches up over the name and down to the header's edge for a thumb-sized target
        className="relative flex items-center gap-1.5 min-w-0 max-w-full text-ui leading-4 text-muted hover:text-zinc-100 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink after:absolute after:-inset-x-1 after:-top-6 after:-bottom-3 after:content-['']"
      >
        {dot && (
          <span
            data-status-dot={dot.tone}
            aria-hidden="true"
            className={`shrink-0 w-1.5 h-1.5 rounded-full ${dot.tone === 'working' ? 'bg-accent' : dot.tone === 'queued' ? 'bg-zinc-500' : 'bg-warn'}`}
          />
        )}
        <span className="truncate">{label}</span>
        <ChevronDown size={12} aria-hidden="true" className="shrink-0" />
      </button>
      {open &&
        createPortal(
          <div className="fixed inset-0 z-50 flex flex-col justify-end" data-thread-sheet>
            <button type="button" aria-label="Close" data-compact tabIndex={-1} onClick={close} className="absolute inset-0 bg-scrim cursor-default" />
            <div
              ref={sheetRef}
              role="dialog"
              aria-modal="true"
              aria-label={`Conversations with ${kwantName}`}
              className="kw-sheet relative max-h-[70vh] flex flex-col rounded-t-2xl bg-raised border-t border-ink/10 pb-[env(safe-area-inset-bottom)] shadow-2xl"
            >
              <SheetHandle slide={slide} />
              {/* The dialog's own name, shown: with the handle alone there was hardly anything to slide by. */}
              <p {...slide} aria-hidden="true" className="shrink-0 truncate px-4 pb-2 pt-3 text-meta font-semibold text-muted">
                Conversations with {kwantName}
              </p>
              <ul className="overflow-y-auto py-1" role="list">
                <li>
                  <button type="button" onClick={create} disabled={creating} className={`${sheetRow} text-accent-ink disabled:opacity-60`}>
                    {creating ? <Loader2 size={16} aria-hidden="true" className="animate-spin motion-reduce:animate-none" /> : <Plus size={16} aria-hidden="true" />}
                    <span>{creating ? 'Starting…' : 'New thread'}</span>
                  </button>
                  {createError && (
                    <p role="alert" className="px-4 pb-2 text-ui text-bad">
                      {createError}
                    </p>
                  )}
                </li>
                <li>
                  <button type="button" onClick={() => pick(onOpenDirect)} aria-current={!openThreadId ? 'page' : undefined} className={sheetRow}>
                    <MessageSquare size={16} aria-hidden="true" className="shrink-0 text-muted" />
                    <span className="min-w-0 flex-1 truncate">Direct chat</span>
                    {directBadge && <StatusBadge badge={directBadge} />}
                    {!openThreadId && <Check size={16} aria-hidden="true" className="shrink-0 text-accent-ink" />}
                  </button>
                </li>
                {threads === undefined && !error && (
                  <li className="flex items-center gap-2 px-4 min-h-[52px] text-ui text-muted" aria-live="polite">
                    <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    Loading conversations…
                  </li>
                )}
                {error && (
                  <li className="flex items-center gap-3 px-4 min-h-[52px] text-ui text-bad" role="alert">
                    <span className="flex-1">Couldn't load conversations.</span>
                    <button type="button" onClick={onRetry} className="inline-flex items-center gap-1 px-3 rounded-lg border border-bad/30 hover:bg-bad/10">
                      <RotateCw size={12} aria-hidden="true" /> Retry
                    </button>
                  </li>
                )}
                {visible.map((t) => {
                  const isOpen = openThreadId === t.id;
                  const b = isOpen ? writingBadge(threadBadge(t, turns, awaiting), !!openWriting) : threadBadge(t, turns, awaiting);
                  const delegated = t.kind === 'delegation';
                  return (
                    <li key={t.id}>
                      <button
                        type="button"
                        onClick={() => pick(() => onOpenThread(t))}
                        aria-current={isOpen ? 'page' : undefined}
                        className={`${sheetRow} ${t.archived ? 'opacity-60' : ''}`}
                      >
                        {delegated ? (
                          <ArrowRightLeft size={16} aria-hidden="true" className="shrink-0 text-warn/90" />
                        ) : (
                          <MessageSquare size={16} aria-hidden="true" className="shrink-0 text-muted" />
                        )}
                        <span className="min-w-0 flex-1 truncate">
                          <span className="sr-only">{delegated ? 'Delegated: ' : 'Conversation: '}</span>
                          {t.title}
                          {t.archived && <span className="sr-only"> (archived)</span>}
                        </span>
                        {b && <StatusBadge badge={b} />}
                        {isOpen && <Check size={16} aria-hidden="true" className="shrink-0 text-accent-ink" />}
                      </button>
                    </li>
                  );
                })}
                {archivedCount > 0 && (
                  <li>
                    <button type="button" onClick={onToggleArchived} aria-pressed={showArchived} className={`${sheetRow} text-muted`}>
                      <Archive size={16} aria-hidden="true" />
                      <span>{showArchived ? 'Hide archived' : `Archived (${archivedCount})`}</span>
                    </button>
                  </li>
                )}
              </ul>
            </div>
          </div>,
          document.body,
        )}
    </>
  );
};

export interface ThreadHeaderProps {
  thread: Thread;
  badge: Badge | null;
  /** Name of the agent that delegated it, for delegation threads. */
  delegatedBy?: string;
  onBack: () => void;
  onStop: () => Promise<string | void>;
  onArchive: (archived: boolean) => Promise<string | void>;
  /** Saves a new title (already trimmed, never blank or unchanged); returns an error line on failure. */
  onRename?: (title: string) => Promise<string | void>;
}

/** Longest title the Rename input takes: the same 120 the server's clean_title (src/db/threads.rs) cuts to. */
export const THREAD_TITLE_MAX = 120;

/** Above an open thread: what it is, its status, Rename, Stop while it runs, and Archive. On a phone it steps aside
 *  while the keyboard is up (it took 2 of a 508 px screen's rows) and comes back when the keyboard closes;
 *  it stays mounted, so a Stop in flight or its error line survive. */
export const ThreadHeader: React.FC<ThreadHeaderProps> = ({ thread, badge, delegatedBy, onBack, onStop, onArchive, onRename }) => {
  const keyboardUp = useKeyboardUp();
  const [busy, setBusy] = useState<'stop' | 'archive' | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Its own line: one tap can save a name and press Stop, and then both can fail.
  const [nameError, setNameError] = useState<string | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  // The title being saved, shown in place of the old one until the server answers (only on the thread it is for).
  const [savingFor, setSavingFor] = useState<{ id: string; title: string } | null>(null);
  const saving = savingFor?.id === thread.id ? savingFor.title : null;
  // After Enter or Escape the input unmounts; focus goes back to the pencil so keyboard users keep their place.
  const renameBtn = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  // Set once Enter, Escape or blur has closed this edit, so the blur that follows Enter/Escape doesn't save again.
  const closed = useRef(false);
  // The keyboard is measured again only a tick after the name field closes. Until another field takes the focus, a
  // keyboard that still counts as up is that field's own, and the bar stays.
  const [fieldClosed, setFieldClosed] = useState(false);
  const running = badge?.kind === 'working' || badge?.kind === 'waiting' || badge?.kind === 'queued';

  // Opening another conversation drops a half-typed title without saving it (to either conversation).
  useEffect(() => {
    closed.current = true;
    refocus.current = false;
    setDraft(null);
  }, [thread.id]);

  useEffect(() => {
    if (draft === null && refocus.current) {
      refocus.current = false;
      renameBtn.current?.focus();
    }
  }, [draft]);

  useEffect(() => {
    const onFocus = () => editable(document.activeElement) && setFieldClosed(false);
    document.addEventListener('focusin', onFocus);
    return () => document.removeEventListener('focusin', onFocus);
  }, []);

  const act = async (kind: 'stop' | 'archive', fn: () => Promise<string | void>) => {
    setBusy(kind);
    setError(null);
    setNameError(null);
    const err = await fn();
    if (err) setError(err);
    setBusy(null);
  };

  const startRename = () => {
    closed.current = false;
    setError(null);
    setNameError(null);
    setDraft(thread.title);
  };
  const finishRename = (save: boolean, returnFocus = false) => {
    if (closed.current || draft === null) return;
    closed.current = true;
    refocus.current = returnFocus;
    const next = draft.trim().slice(0, THREAD_TITLE_MAX);
    setDraft(null);
    setFieldClosed(true);
    if (!save || !onRename || !next || next === thread.title) return;
    const id = thread.id;
    setSavingFor({ id, title: next });
    void onRename(next)
      .then((err) => err && setNameError(err))
      .finally(() => setSavingFor((s) => (s?.id === id ? null : s)));
  };

  // The phone keyboard hides the header, except while its own Rename field is open: that field is what the keyboard
  // is for, and hiding it would blur it and close the edit as soon as it opened.
  const hideForKeyboard = keyboardUp && draft === null && !fieldClosed;

  return (
    <div
      hidden={hideForKeyboard}
      data-thread-header
      // A press on a button keeps the name field open until the click, so nothing moves away under the finger. The
      // click then takes the focus, which saves the name, and the button does its own work.
      onMouseDown={(e) => draft !== null && (e.target as Element).closest('button') && e.preventDefault()}
      onClickCapture={(e) => draft !== null && (e.target as Element).closest('button')?.focus({ preventScroll: true })}
      className={`${hideForKeyboard ? 'hidden' : 'flex'} px-3 sm:px-6 py-2 border-b border-zinc-800/80 bg-zinc-900/20 flex-wrap items-center gap-x-3 gap-y-1.5 text-meta`}
    >
      <button
        type="button"
        onClick={onBack}
        className="inline-flex items-center gap-1 text-zinc-400 hover:text-zinc-100 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
      >
        <ArrowLeft size={13} aria-hidden="true" />
        <span>Direct chat</span>
      </button>
      <div className="flex max-sm:flex-wrap items-center gap-2 min-w-0 flex-1 max-sm:basis-40">
        {draft !== null ? (
          <input
            type="text"
            aria-label="Conversation name"
            value={draft}
            maxLength={THREAD_TITLE_MAX}
            autoFocus
            onFocus={(e) => e.currentTarget.select()}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              // Enter that confirms an IME candidate (Japanese, Chinese, Korean) isn't a save.
              if (leaveToIme(e)) return;
              if (e.key === 'Enter') {
                e.preventDefault();
                finishRename(true, true);
              } else if (e.key === 'Escape') {
                e.preventDefault();
                e.stopPropagation();
                finishRename(false, true);
              }
            }}
            onBlur={() => finishRename(true)}
            className="min-w-0 flex-1 max-sm:basis-20 max-w-xs -my-px px-1.5 py-0 rounded-md bg-zinc-950/60 border border-sky-500/60 text-zinc-100 font-medium leading-[inherit] outline-none focus-visible:ring-2 focus-visible:ring-sky-500/40"
          />
        ) : (
          <>
            <h3 className="min-w-0 max-sm:grow max-sm:basis-16 max-sm:max-w-max truncate text-zinc-200 font-medium" title={saving ?? thread.title} aria-busy={saving !== null || undefined}>
              {saving ?? thread.title}
            </h3>
            {onRename && (
              <button
                type="button"
                ref={renameBtn}
                // While its own save runs it stays focusable (Enter/Escape just put focus here) but does nothing.
                onClick={() => saving === null && startRename()}
                disabled={busy !== null}
                aria-disabled={saving !== null || undefined}
                aria-label="Rename"
                title="Rename"
                className="relative before:absolute before:-inset-2.5 before:content-[''] shrink-0 inline-flex items-center justify-center w-6 h-6 -my-1 rounded-md text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800/80 disabled:opacity-50 aria-disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
              >
                <Pencil size={12} aria-hidden="true" />
              </button>
            )}
          </>
        )}
        <span className="text-zinc-500 shrink-0 hidden sm:inline">
          {thread.kind === 'delegation' ? `Delegated by ${delegatedBy ?? 'another bot'}` : 'Separate conversation'}
        </span>
        {badge && <StatusBadge badge={badge} />}
        {thread.archived && <span className="text-meta text-zinc-500">Archived</span>}
      </div>
      <div className="flex max-sm:basis-full max-sm:flex-wrap items-center justify-end gap-1.5">
        {running && (
          <button
            type="button"
            onClick={() => act('stop', onStop)}
            disabled={busy !== null}
            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg font-medium text-bad bg-bad-soft border border-bad/30 kw-hover-bad max-sm:min-h-[44px] disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-bad"
          >
            <Square size={10} fill="currentColor" aria-hidden="true" />
            {busy === 'stop' ? 'Stopping…' : 'Stop'}
          </button>
        )}
        <button
          type="button"
          onClick={() => act('archive', () => onArchive(!thread.archived))}
          disabled={busy !== null}
          className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg font-medium text-zinc-300 bg-zinc-800/80 border border-zinc-700/60 hover:bg-zinc-700/80 max-sm:min-h-[44px] disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
        >
          {thread.archived ? <ArchiveRestore size={12} aria-hidden="true" /> : <Archive size={12} aria-hidden="true" />}
          {thread.archived ? 'Unarchive' : 'Archive'}
        </button>
      </div>
      {[nameError, error].map(
        (line, i) =>
          line && (
            <p key={i} role="alert" className="basis-full text-meta text-bad">
              {line}
            </p>
          ),
      )}
    </div>
  );
};
