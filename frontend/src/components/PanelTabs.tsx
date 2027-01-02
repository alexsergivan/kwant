import React, { useEffect, useRef, useState } from 'react';
import { AppWindow, Archive, ArchiveRestore, ArrowRightLeft, BookmarkPlus, ChevronRight, Download, FileText, Image as ImageIcon, Loader2, MessageSquare, Plus, RotateCw, Square } from 'lucide-react';
import { attachmentUrl, formatBytes, isInlineImage } from '../attachments';
import { timeText } from '../clock';
import { keepChipLabel, openSpaceDocs } from '../keepFile';
import { isWebPage } from '../pageLook';
import { ChatFile } from '../panel';
import { Thread, sortThreads, threadBadge, writingBadge } from '../threads';
import { StatusBadge, type ThreadBarProps } from './ThreadBar';

/** The kit's pixel folder (9×7) and list (9×7), for the empty states. currentColor only. */
const FOLDER = ['###......', '#..#####.', '#.......#', '#.......#', '#.......#', '#.......#', '#########'];
const LIST = ['##.######', '.........', '##.######', '.........', '##.#####.', '.........', '##.####..'];
export const Glyph: React.FC<{ rows: string[]; name: string }> = ({ rows, name }) => (
  <svg viewBox={`0 0 ${rows[0].length} ${rows.length}`} width={36} height={28} aria-hidden="true" data-glyph={name} style={{ shapeRendering: 'crispEdges' }}>
    {rows.flatMap((row, y) => [...row].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} fill="currentColor" /> : null)))}
  </svg>
);

export const Empty: React.FC<{ glyph: React.ReactNode; title: string; line: string }> = ({ glyph, title, line }) => (
  <div className="flex flex-col items-center text-center gap-2 px-6 py-10 text-zinc-400" data-panel-empty="">
    <span className="text-zinc-500">{glyph}</span>
    <p className="text-ui font-medium text-zinc-200">{title}</p>
    <p className="text-meta leading-5 max-w-[16rem]">{line}</p>
  </div>
);

export const heading = 'flex items-center gap-2 px-4 pt-4 pb-2 text-ui font-semibold text-zinc-100';
const quiet =
  'inline-flex items-center gap-1.5 h-8 px-2.5 rounded-lg text-meta font-medium text-zinc-200 border border-hairline-strong bg-ink/[0.04] hover:bg-ink/[0.09] transition-colors motion-reduce:transition-none cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 disabled:opacity-60 disabled:cursor-default aria-disabled:opacity-60 aria-disabled:cursor-default';
const iconAction =
  'relative w-8 h-8 shrink-0 inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-ink/[0.06] transition-colors motion-reduce:transition-none cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 disabled:opacity-50 disabled:cursor-default aria-disabled:opacity-50 aria-disabled:cursor-default';

/* ------------------------------------------------------------------ Files */

export interface PanelFilesProps {
  files: ChatFile[];
  /** Whose chat it is, for "Keep files for Fay". Null in a team or channel. */
  bot: string | null;
  /** Whether Space docs can take files here (the person's own space). */
  canKeep: boolean;
  /** Opens a web page a bot shared in a window of its own. */
  onViewPage?: (file: ChatFile) => void;
}

/** Panel › Files: every file in this chat, newest first, with open and download; Keep files at the top. */
export const PanelFiles: React.FC<PanelFilesProps> = ({ files, bot, canKeep, onViewPage }) => (
  <div className="flex-1 min-h-0 overflow-y-auto" data-panel-files="">
    {canKeep && (
      <div className="px-4 pt-4">
        <button type="button" className={quiet} onClick={() => openSpaceDocs(true)} data-keep-chip="">
          <BookmarkPlus size={13} aria-hidden="true" />
          {keepChipLabel(bot)}
        </button>
      </div>
    )}
    <h3 className={heading}>
      <span>In this chat</span>
      <span className="ml-auto text-meta font-normal text-zinc-400 tabular-nums">{files.length}</span>
    </h3>
    {files.length === 0 ? (
      <Empty glyph={<Glyph rows={FOLDER} name="folder" />} title="No files here yet" line="Drop a file on the chat, or ask a bot to share one, and it shows up here." />
    ) : (
      <ul className="px-2 pb-4" aria-label={`${files.length} ${files.length === 1 ? 'file' : 'files'} in this chat`}>
        {files.map((entry) => {
          const { file, from, at } = entry;
          const when = timeText(at);
          const page = !!onViewPage && !!entry.sharedById && isWebPage(file);
          const row = 'min-w-0 flex-1 flex items-center gap-3 px-2 py-2 rounded-lg focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400';
          const inside = (
            <>
              <span className="w-8 h-8 shrink-0 rounded-lg bg-ink/[0.05] border border-hairline flex items-center justify-center text-zinc-400" aria-hidden="true">
                {isInlineImage(file.mime) ? <ImageIcon size={15} /> : page ? <AppWindow size={15} /> : <FileText size={15} />}
              </span>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-ui font-medium text-zinc-100">
                  {page && <span className="sr-only">View page </span>}
                  {file.name}
                </span>
                <span className="block truncate text-meta text-zinc-400">
                  {[page && 'Web page', formatBytes(file.size), from === 'you' ? 'from you' : `${from} made it`, when].filter(Boolean).join(' · ')}
                </span>
              </span>
            </>
          );
          return (
            <li key={file.id} className="flex items-center gap-1 rounded-lg hover:bg-ink/[0.04]" data-panel-file={file.id}>
              {page ? (
                // A web page a bot shared opens in its own window; as a link it would only download.
                <button type="button" aria-haspopup="dialog" title={`View page ${file.name}`} onClick={() => onViewPage(entry)} data-view-page={file.id} className={`${row} text-left`}>
                  {inside}
                </button>
              ) : (
                <a href={attachmentUrl(file.id)} target="_blank" rel="noopener noreferrer" title={`Open ${file.name}`} className={row}>
                  {inside}
                </a>
              )}
              <a href={attachmentUrl(file.id, true)} download={file.name} aria-label={`Download ${file.name}`} title="Download" className={`${iconAction} mr-1`} data-download="">
                <Download size={15} aria-hidden="true" />
              </a>
            </li>
          );
        })}
      </ul>
    )}
  </div>
);

/* ------------------------------------------------------------- Side tasks */

export interface PanelSideTasksProps extends ThreadBarProps {
  onStop: (t: Thread) => Promise<string | void>;
  onArchive: (t: Thread, archived: boolean) => Promise<string | void>;
}

/** Nothing has focus: the focused control was removed (or never had it). Only then does a row move focus. */
const focusLost = () => !document.activeElement || document.activeElement === document.body;

const SideTaskRow: React.FC<{
  t: Thread;
  props: PanelSideTasksProps;
  /** Archive was pressed on this row: the list moves focus once the row leaves it (Rigel S1). */
  onArchiveStart: (t: Thread) => void;
  onArchiveFailed: () => void;
}> = ({ t, props, onArchiveStart, onArchiveFailed }) => {
  const [busy, setBusy] = useState<'stop' | 'archive' | null>(null);
  const archiveRef = useRef<HTMLButtonElement>(null);
  const stopPressed = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const isOpen = props.openThreadId === t.id;
  const raw = threadBadge(t, props.turns, props.awaiting);
  const badge = isOpen ? writingBadge(raw, !!props.openWriting) : raw;
  // Same rule as the thread header's Stop
  const running = badge?.kind === 'working' || badge?.kind === 'waiting' || badge?.kind === 'queued';
  // Stop goes away once the work stops: focus moves on to Archive on the same row, not to the page (Rigel S1)
  useEffect(() => {
    if (running || !stopPressed.current) return;
    stopPressed.current = false;
    if (focusLost()) archiveRef.current?.focus();
  }, [running]);
  // Busy buttons stay focusable (aria-disabled, not disabled), so focus is never dropped while one waits
  const act = async (kind: 'stop' | 'archive', fn: () => Promise<string | void>) => {
    if (busy) return;
    setBusy(kind);
    setError(null);
    if (kind === 'stop') stopPressed.current = true;
    else onArchiveStart(t);
    const err = await fn();
    if (err) {
      setError(err);
      if (kind === 'stop') stopPressed.current = false;
      else onArchiveFailed();
    }
    setBusy(null);
  };
  return (
    <li
      className={`rounded-xl border ${isOpen ? 'border-sky-400/40 bg-sky-400/[0.06]' : 'border-hairline bg-surface-raised'} ${t.archived ? 'opacity-70' : ''}`}
      data-side-task={t.id}
    >
      <div className="flex items-start gap-1 p-1">
        <button
          type="button"
          onClick={() => props.onOpenThread(t)}
          aria-current={isOpen ? 'page' : undefined}
          data-side-task-open=""
          title={t.title}
          className="min-w-0 flex-1 text-left px-2.5 py-2 rounded-lg focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 cursor-pointer"
        >
          <span className="flex items-center gap-1.5 min-w-0">
            {t.kind === 'delegation' ? (
              <ArrowRightLeft size={13} aria-hidden="true" className="shrink-0 text-warn" />
            ) : (
              <MessageSquare size={13} aria-hidden="true" className="shrink-0 text-zinc-400" />
            )}
            <span className="truncate text-ui font-medium text-zinc-100">{t.title}</span>
            {t.archived && <span className="sr-only"> (archived)</span>}
          </span>
          <span className="mt-1 flex items-center gap-1.5 min-w-0 text-meta text-zinc-400">
            {badge && <StatusBadge badge={badge} />}
            <span className="truncate">{t.kind === 'delegation' ? 'Handed over by another bot' : 'Side task'}</span>
          </span>
        </button>
        <div className="flex items-center gap-0.5 pt-1">
          {running && (
            <button
              type="button"
              className={`${iconAction} text-bad hover:text-bad hover:bg-bad/10`}
              aria-label={busy === 'stop' ? `Stopping ${t.title}` : `Stop ${t.title}`}
              title="Stop"
              aria-disabled={busy !== null || undefined}
              onClick={() => act('stop', () => props.onStop(t))}
              data-side-task-stop=""
            >
              {busy === 'stop' ? <Loader2 size={14} aria-hidden="true" className="animate-spin motion-reduce:animate-none" /> : <Square size={12} fill="currentColor" aria-hidden="true" />}
            </button>
          )}
          <button
            ref={archiveRef}
            type="button"
            className={iconAction}
            aria-label={`${t.archived ? 'Unarchive' : 'Archive'} ${t.title}`}
            title={t.archived ? 'Unarchive' : 'Archive'}
            aria-disabled={busy !== null || undefined}
            onClick={() => act('archive', () => props.onArchive(t, !t.archived))}
            data-side-task-archive=""
          >
            {busy === 'archive' ? (
              <Loader2 size={14} aria-hidden="true" className="animate-spin motion-reduce:animate-none" />
            ) : t.archived ? (
              <ArchiveRestore size={15} aria-hidden="true" />
            ) : (
              <Archive size={15} aria-hidden="true" />
            )}
          </button>
        </div>
      </div>
      {error && (
        <p role="alert" className="px-3.5 pb-2 text-meta text-bad">
          {error}
        </p>
      )}
    </li>
  );
};

/**
 * Panel › Side tasks: what the thread bar above the chat held (Direct chat, each thread with its state, New,
 * Archived), plus Stop and Archive on each row, the same handlers as the thread header's.
 */
export const PanelSideTasks: React.FC<PanelSideTasksProps> = (props) => {
  const { kwantName, threads, error, openThreadId, directBadge, showArchived, onToggleArchived, onOpenDirect, onNewThread, onRetry } = props;
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const active = threads ? sortThreads(threads, false) : [];
  const archived = threads ? sortThreads(threads, true).filter((t) => t.archived) : [];
  // Rigel S1: Archive (or Unarchive) takes the row out of its list. Focus goes to the row that took its place,
  // else the one before it, else the Archived disclosure, else Direct chat; never to the page.
  const rootRef = useRef<HTMLDivElement>(null);
  const leaving = useRef<{ id: string; list: 'active' | 'archived'; index: number } | null>(null);
  const onArchiveStart = (t: Thread) => {
    const list = t.archived ? archived : active;
    leaving.current = { id: t.id, list: t.archived ? 'archived' : 'active', index: list.findIndex((x) => x.id === t.id) };
  };
  const onArchiveFailed = () => {
    leaving.current = null;
  };
  useEffect(() => {
    const was = leaving.current;
    if (!was) return;
    const list = was.list === 'active' ? active : archived;
    if (list.some((x) => x.id === was.id)) return;
    leaving.current = null;
    if (!focusLost()) return;
    const root = rootRef.current;
    const next = list[was.index] ?? list[was.index - 1];
    const target =
      (next && [...(root?.querySelectorAll<HTMLElement>('[data-side-task]') ?? [])].find((r) => r.dataset.sideTask === next.id)?.querySelector<HTMLElement>('[data-side-task-open]')) ||
      root?.querySelector<HTMLElement>('[data-side-task-archived]') ||
      root?.querySelector<HTMLElement>('[data-side-task-direct]');
    target?.focus();
  });
  const create = async () => {
    if (creating) return;
    setCreating(true);
    setCreateError(null);
    const err = await onNewThread();
    if (err) setCreateError(err);
    setCreating(false);
  };
  return (
    <div ref={rootRef} className="flex-1 min-h-0 overflow-y-auto" data-panel-sidetasks="">
      <div className="flex items-start gap-3 px-4 pt-4 pb-3">
        <p className="min-w-0 flex-1 text-meta leading-5 text-zinc-400">Separate conversations with {kwantName} that run next to this one.</p>
        <button
          type="button"
          onClick={create}
          aria-disabled={creating || undefined}
          className="shrink-0 inline-flex items-center gap-1.5 h-8 px-3 rounded-lg text-meta font-semibold text-on-accent bg-accent hover:bg-accent-hover transition-colors motion-reduce:transition-none cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 aria-disabled:opacity-60 aria-disabled:cursor-default"
          data-side-task-new=""
        >
          {creating ? <Loader2 size={13} aria-hidden="true" className="animate-spin motion-reduce:animate-none" /> : <Plus size={13} aria-hidden="true" />}
          {creating ? 'Starting…' : 'New side task'}
        </button>
      </div>
      {createError && (
        <p role="alert" className="px-4 pb-2 text-meta text-bad">
          {createError}
        </p>
      )}
      <ul className="flex flex-col gap-2 px-4 pb-4" aria-label={`Conversations with ${kwantName}`}>
        <li className={`rounded-xl border ${!openThreadId ? 'border-sky-400/40 bg-sky-400/[0.06]' : 'border-hairline bg-surface-raised'}`}>
          <button
            type="button"
            onClick={onOpenDirect}
            aria-current={!openThreadId ? 'page' : undefined}
            className="w-full flex items-center gap-1.5 px-3.5 py-2.5 text-left rounded-xl focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 cursor-pointer"
            data-side-task-direct=""
          >
            <MessageSquare size={13} aria-hidden="true" className="shrink-0 text-zinc-400" />
            <span className="min-w-0 flex-1 truncate text-ui font-medium text-zinc-100">Direct chat</span>
            {directBadge && <StatusBadge badge={directBadge} />}
          </button>
        </li>
        {threads === undefined && !error && (
          <li className="flex items-center gap-2 px-1 py-2 text-meta text-zinc-400" aria-live="polite">
            <Loader2 size={13} aria-hidden="true" className="animate-spin motion-reduce:animate-none" />
            Loading side tasks…
          </li>
        )}
        {error && (
          <li className="flex items-center gap-2 px-1 py-2 text-meta text-bad" role="alert">
            <span>Couldn't load side tasks.</span>
            <button type="button" onClick={onRetry} className={quiet}>
              <RotateCw size={12} aria-hidden="true" /> Retry
            </button>
          </li>
        )}
        {active.map((t) => (
          <SideTaskRow key={t.id} t={t} props={props} onArchiveStart={onArchiveStart} onArchiveFailed={onArchiveFailed} />
        ))}
      </ul>
      {threads !== undefined && !error && active.length === 0 && archived.length === 0 && (
        <Empty glyph={<Glyph rows={LIST} name="list" />} title="No side tasks yet" line={`Start one to ask ${kwantName} something else without leaving this chat.`} />
      )}
      {archived.length > 0 && (
        <div className="px-4 pb-4">
          <button
            type="button"
            onClick={onToggleArchived}
            aria-expanded={showArchived}
            className="w-full flex items-center gap-1.5 h-9 px-1 rounded-lg text-ui text-zinc-300 hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 cursor-pointer"
            data-side-task-archived=""
          >
            <ChevronRight size={14} aria-hidden="true" className={`transition-transform motion-reduce:transition-none ${showArchived ? 'rotate-90' : ''}`} />
            <span className="flex-1 text-left">Archived</span>
            <span className="text-meta text-zinc-400 tabular-nums">{archived.length}</span>
          </button>
          {showArchived && (
            <ul className="mt-1 flex flex-col gap-2" aria-label="Archived side tasks">
              {archived.map((t) => (
                <SideTaskRow key={t.id} t={t} props={props} onArchiveStart={onArchiveStart} onArchiveFailed={onArchiveFailed} />
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
};
