import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useUndoableDelete } from '../undoDelete';
import { UndoNotice } from './UndoNotice';
import { Bot, Check, Loader2, Pencil, Pin, PinOff, Plus, RefreshCw, Search, Trash2, User, X } from 'lucide-react';
import {
  MAX_MEMORIES,
  MAX_MEMORY,
  MAX_PINNED,
  MEMORY_FIND_FROM,
  Memory,
  continuityApi,
  findMemories,
  formatWhen,
  memoriesForDisplay,
  onContinuity,
} from '../continuity';
import { playSfx } from '../audio/chiptune';
import { editorProps } from '../escape';
import { LessonLine, missionsApi } from '../missions';
import { isPhoneLayout } from '../layout';
import { useAfterRender } from '../focusAfterRender';
import { MemoryTidyCard } from './MemoryTidyCard';
import { TeamRulesOnMemoryTab } from './TeamRules';

const btnShape =
  'inline-flex items-center gap-1 px-2 py-1 rounded-md text-meta font-medium border transition-colors disabled:opacity-50';
const smallBtn = `${btnShape} focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500`;
const quietBtn = `${smallBtn} border-zinc-700/70 bg-zinc-800/70 text-zinc-200 hover:bg-zinc-700`;
const inputClass =
  'w-full bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 text-meta text-zinc-100 placeholder-zinc-600 focus:border-sky-500 focus:outline-none transition-colors resize-none';

const SourceBadge: React.FC<{ source: Memory['source'] }> = ({ source }) =>
  source === 'agent' ? (
    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-meta font-medium bg-sky-500/10 text-info border border-sky-500/20">
      <Bot size={10} aria-hidden="true" /> Bot
    </span>
  ) : (
    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-meta font-medium bg-sky-500/10 text-sky-300 border border-sky-500/20">
      <User size={10} aria-hidden="true" /> You
    </span>
  );

export const MemoryRow: React.FC<{
  memory: Memory;
  onSave: (text: string) => Promise<string | void>;
  onDelete: (leaving?: boolean) => Promise<string | void>;
  onPin?: (pinned: boolean) => Promise<string | void>;
  /** "Not now" on "Keep this always?". Without it (or without onPin) the chip never shows. */
  onDismissPinHint?: () => Promise<string | void>;
  /** Names the bot in the chip's hint line. */
  kwantName?: string;
  /** Tests: start in the Undo window. */
  initialPending?: boolean;
  /** search-notes-and-files: reached from search; glows once (kw-flash, an outline without motion). */
  focused?: boolean;
}> = ({ memory, onSave, onDelete, onPin, onDismissPinHint, kwantName, initialPending = false, focused = false }) => {
  const [editing, setEditing] = useState(false);
  // The glow from search lasts its 2.4 s, then the class goes: under reduced motion it is a still outline,
  // and amber here also means pinned.
  const [flashing, setFlashing] = useState(focused);
  useEffect(() => {
    if (!focused) return;
    setFlashing(true);
    const t = setTimeout(() => setFlashing(false), 2400);
    return () => clearTimeout(t);
  }, [focused]);
  const [text, setText] = useState(memory.text);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Keep / Not now hide the chip at once; an error brings it back. Cleared once the server stops suggesting, so a
  // later suggestion for the same note can show again.
  const [hintGone, setHintGone] = useState(false);
  const pinRef = useRef<HTMLButtonElement>(null);
  const keepRef = useRef<HTMLButtonElement>(null);
  const notNowRef = useRef<HTMLButtonElement>(null);
  const afterRender = useAfterRender();
  const removal = useUndoableDelete(undefined, initialPending);

  useEffect(() => {
    if (!memory.suggest_pin) setHintGone(false);
  }, [memory.suggest_pin]);

  useEffect(() => {
    if (!editing) setText(memory.text);
  }, [memory.text, editing]);

  const save = async () => {
    const t = text.trim();
    if (!t || t.length > MAX_MEMORY) return;
    setBusy(true);
    const err = await onSave(t);
    setBusy(false);
    if (err) setError(err);
    else {
      setError(null);
      setEditing(false);
    }
  };

  const togglePin = async () => {
    if (!onPin) return;
    setBusy(true);
    const err = await onPin(!memory.pinned);
    setBusy(false);
    setError(err || null);
  };

  const showHint = !!memory.suggest_pin && !memory.pinned && !editing && !hintGone && !!onPin && !!onDismissPinHint;

  /** Keep pins the note (the Pin button's own call); Not now turns the suggestion off for this note. */
  const answerHint = async (keep: boolean) => {
    if (!onPin || !onDismissPinHint) return;
    setHintGone(true);
    setBusy(true);
    const err = await (keep ? onPin(true) : onDismissPinHint());
    setBusy(false);
    setError(err || null);
    if (err) setHintGone(false);
    // The chip held focus and was hidden; once the row re-renders, hand focus on (unless the person already moved
    // it): back to the button they pressed when the chip returns with an error, else to the row's Pin button.
    afterRender(() => {
      const at = document.activeElement;
      if (at && at !== document.body) return;
      (err ? (keep ? keepRef : notNowRef) : pinRef).current?.focus();
    });
  };

  const remove = () => {
    setError(null);
    removal.start(async (leaving) => {
      const err = await onDelete(leaving);
      if (err) throw new Error(err);
    });
  };

  if (removal.pending) return <UndoNotice as="li" text="Memory deleted." onUndo={removal.undo} />;

  return (
    <li
      data-memory-id={memory.id}
      className={`p-2.5 rounded-lg border space-y-1.5 scroll-mt-3 ${memory.pinned ? 'border-warn/30 bg-warn/5' : 'border-zinc-800 bg-zinc-950/60'}${
        flashing ? ' kw-flash' : ''
      }`}
    >
      <div className="flex items-center gap-2 text-meta text-zinc-500">
        <SourceBadge source={memory.source} />
        {memory.pinned && (
          <span className="inline-flex items-center gap-1 text-warn">
            <Pin size={10} aria-hidden="true" /> Pinned
          </span>
        )}
        <span title={`Added ${formatWhen(memory.created_at)}`}>
          {memory.updated_at !== memory.created_at ? 'Edited ' : ''}
          {formatWhen(memory.updated_at)}
        </span>
        <span className="ml-auto flex items-center gap-1">
          {onPin && !editing && (
            <button
              ref={pinRef}
              type="button"
              onClick={togglePin}
              disabled={busy}
              className={quietBtn}
              aria-label={memory.pinned ? 'Unpin memory' : 'Pin memory'}
              aria-pressed={!!memory.pinned}
              title={memory.pinned ? 'Unpin' : 'Pin: always load this note first'}
            >
              {memory.pinned ? <PinOff size={11} /> : <Pin size={11} />}
            </button>
          )}
          {!editing && (
            <button type="button" onClick={() => setEditing(true)} className={quietBtn} aria-label="Edit memory">
              <Pencil size={11} />
            </button>
          )}
          <button
            type="button"
            onClick={remove}
            disabled={busy}
            className={`${smallBtn} border-zinc-700/70 bg-zinc-800/70 text-zinc-300 hover:text-bad`}
            aria-label="Delete memory"
          >
            <Trash2 size={11} />
          </button>
        </span>
      </div>
      {editing ? (
        <div className="space-y-1.5" {...editorProps(text !== memory.text, () => setEditing(false))}>
          <textarea
            value={text}
            onChange={(e) => setText(e.target.value)}
            rows={3}
            autoFocus
            aria-label="Memory text"
            onKeyDown={(e) => {
              if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) save();
            }}
            className={inputClass}
          />
          <div className="flex items-center gap-1.5">
            <span className={`text-meta font-mono ${text.length > MAX_MEMORY ? 'text-bad' : 'text-zinc-500'}`}>
              {text.length}/{MAX_MEMORY}
            </span>
            <button
              type="button"
              onClick={() => {
                setText(memory.text);
                setEditing(false);
              }}
              className={`${quietBtn} ml-auto`}
            >
              <X size={11} /> Cancel
            </button>
            <button
              type="button"
              onClick={save}
              disabled={busy || !text.trim() || text.length > MAX_MEMORY}
              className={`${btnShape} kw-focus border-sky-500/50 bg-sky-600 text-white hover:bg-sky-700`}
            >
              <Check size={11} /> Save
            </button>
          </div>
        </div>
      ) : (
        <p className="text-meta text-zinc-200 whitespace-pre-wrap break-words">{memory.text}</p>
      )}
      {showHint && (
        <div
          role="group"
          aria-labelledby={`pin-hint-${memory.id}`}
          className="flex flex-wrap items-center gap-x-2 gap-y-1.5 rounded-md border border-warn/25 bg-warn/5 px-2 py-1.5"
          data-pin-hint
        >
          <span id={`pin-hint-${memory.id}`} className="inline-flex items-center gap-1 text-meta font-medium text-warn">
            <Pin size={11} aria-hidden="true" /> Keep this always?
          </span>
          <span className="ml-auto flex items-center gap-1.5">
            <button
              ref={keepRef}
              type="button"
              onClick={() => answerHint(true)}
              disabled={busy}
              className={`${smallBtn} max-sm:min-h-[44px] max-sm:px-3.5 border-warn/40 bg-warn/15 text-warn hover:bg-warn/25`}
            >
              Keep
            </button>
            <button ref={notNowRef} type="button" onClick={() => answerHint(false)} disabled={busy} className={`${quietBtn} max-sm:min-h-[44px] max-sm:px-3.5`}>
              Not now
            </button>
          </span>
          <p className="basis-full text-meta text-zinc-400 leading-relaxed">
            {kwantName ?? 'The bot'} reads pinned notes every turn, even in a long list.
          </p>
        </div>
      )}
      {(error ?? removal.error) && (
        <p className="text-meta text-bad" role="alert">
          {error ?? `Couldn’t delete it: ${removal.error}`}
        </p>
      )}
    </li>
  );
};

/**
 * "Lessons from earlier work": the short lines a bot sees before similar work, from its last
 * 30 days. Read-only: no buttons, nothing to decide. Shows nothing when there are no lines.
 * `onOpenTask` makes the "View task" link; without it (the Mission board is off) the line is text only.
 */
export const LessonsGroup: React.FC<{ kwantName: string; lines: LessonLine[] | null; onOpenTask?: (taskId: string) => void }> = ({
  kwantName,
  lines,
  onOpenTask,
}) => {
  if (!lines || lines.length === 0) return null;
  return (
    <section aria-labelledby="lessons-h" className="space-y-1.5 pt-1" data-testid="lessons-group">
      <h3 id="lessons-h" className="text-meta font-medium text-zinc-400">
        Lessons from earlier work
      </h3>
      <p className="text-meta text-zinc-500 leading-relaxed">
        {kwantName} sees these before similar work. They come from the last 30 days and update on their own.
      </p>
      <ul className="space-y-1.5" aria-labelledby="lessons-h">
        {lines.map((l) => (
          <li key={l.key} className="p-2.5 rounded-lg border border-zinc-800 bg-zinc-950/60 space-y-1">
            <p className="text-meta text-zinc-300 break-words">{l.text}</p>
            {(l.count > 1 || (l.task_id && onOpenTask)) && (
              <div className="flex items-center gap-2 text-meta">
                {l.count > 1 && (
                  <span className="px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-300 tabular-nums" title={`Happened ${l.count} times`}>
                    <span aria-hidden="true">×{l.count}</span>
                    <span className="sr-only">{l.count} times</span>
                  </span>
                )}
                {l.task_id && onOpenTask && (
                  <button
                    type="button"
                    onClick={() => onOpenTask(l.task_id as string)}
                    aria-label={`View task for this lesson: ${l.text.length > 70 ? `${l.text.slice(0, 70)}…` : l.text}`}
                    className="rounded px-0.5 py-1.5 -my-1.5 text-sky-300 hover:underline focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
                  >
                    View task
                  </button>
                )}
              </div>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
};

/** A kwant's memory: what it keeps between chats. Refreshes live when the kwant changes it. */
export const MemoryPanel: React.FC<{
  kwantId: string;
  kwantName: string;
  onOpenTask?: (taskId: string) => void;
  /** search-notes-and-files: scroll this note into view and highlight it once it has loaded. Also a team rule's id, from its line in the chat. */
  focusNoteId?: string | null;
  /** cb1b memory-tidy-card: the Truth Ledger at a dispute (Mission board on), and Settings at the tidy switch. */
  onOpenDispute?: (disputeId: string) => void;
  onOpenTidySetting?: () => void;
  /** memory-tab-notes-off: the bot's saved memory_mode is "off", so it neither reads, adds to nor tidies its notes. */
  notesOff?: boolean;
}> = ({ kwantId, kwantName, onOpenTask, focusNoteId: focusFromProps = null, onOpenDispute, onOpenTidySetting, notesOff = false }) => {
  // "Show that note" after a refused Undo scrolls the list like search does; the newest ask wins.
  const [tidyFocus, setTidyFocus] = useState<{ id: string; seq: number } | null>(null);
  const focusNoteId = tidyFocus?.id ?? focusFromProps;
  const [memories, setMemories] = useState<Memory[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [draft, setDraft] = useState('');
  const [adding, setAdding] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);
  // Read-only extra: stays null (and hidden) while loading, when off, on an older server or on any error.
  const [lessons, setLessons] = useState<LessonLine[] | null>(null);
  const [query, setQuery] = useState('');
  const [findFocused, setFindFocused] = useState(false);
  const findRef = useRef<HTMLDivElement>(null);

  const reload = useCallback(async () => {
    try {
      setMemories(await continuityApi.memories(kwantId));
      setLoadError(null);
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : 'Could not load memories.');
    }
  }, [kwantId]);

  useEffect(() => {
    let live = true;
    setLessons(null);
    missionsApi.lessons(kwantId).then((l) => live && setLessons(l));
    return () => {
      live = false;
    };
  }, [kwantId]);

  useEffect(() => {
    setMemories(null);
    setQuery('');
    reload();
    return onContinuity('memory_changed', (d) => {
      if (d.kwant_id === kwantId) reload();
    });
  }, [kwantId, reload]);

  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    const t = draft.trim();
    if (!t || t.length > MAX_MEMORY) return;
    setAdding(true);
    try {
      await continuityApi.addMemory(kwantId, t);
      setDraft('');
      setAddError(null);
      playSfx('coin');
      await reload();
    } catch (err) {
      setAddError(err instanceof Error ? err.message : 'Could not add it.');
    } finally {
      setAdding(false);
    }
  };

  const wrap = <A extends unknown[]>(fn: (...a: A) => Promise<unknown>) => async (...a: A) => {
    try {
      await fn(...a);
      await reload();
    } catch (err) {
      return err instanceof Error ? err.message : 'That failed.';
    }
  };

  // Phone: while "Find a note" has focus, scroll the dialog so the field sits at its top, again each time the
  // keyboard changes the visible height and each time the results change, so the keyboard never covers them.
  useEffect(() => {
    if (!findFocused || !isPhoneLayout()) return;
    const lift = () => {
      const field = findRef.current;
      const box = field?.closest<HTMLElement>('.kw-dialog-panel');
      if (!field || !box) return field?.scrollIntoView?.({ block: 'start' });
      box.scrollTop += field.getBoundingClientRect().top - box.getBoundingClientRect().top - 8;
    };
    lift();
    const first = setTimeout(lift, 50);
    const vv = window.visualViewport;
    vv?.addEventListener('resize', lift);
    window.addEventListener('resize', lift);
    return () => {
      clearTimeout(first);
      vv?.removeEventListener('resize', lift);
      window.removeEventListener('resize', lift);
    };
  }, [findFocused, query]);

  // Once per note asked for: when the list has it, bring it into view (centre, so the dialog's header can't hide it).
  const focusedOnce = useRef<string | null>(null);
  const afterRender = useAfterRender();
  useEffect(() => {
    const key = tidyFocus ? `${focusNoteId}#${tidyFocus.seq}` : focusNoteId;
    if (!focusNoteId || focusedOnce.current === key || !memories?.some((m) => m.id === focusNoteId)) return;
    focusedOnce.current = key;
    const id = focusNoteId;
    afterRender(() => document.querySelector<HTMLElement>(`#memory-list [data-memory-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'center' }));
  }, [focusNoteId, tidyFocus, memories, afterRender]);

  const full = (memories?.length ?? 0) >= MAX_MEMORIES;
  const canFind = (memories?.length ?? 0) > MEMORY_FIND_FROM;
  // The search goes away with its field (8 notes or fewer), so it can't come back by itself and hide a new note.
  useEffect(() => {
    if (!canFind) setQuery('');
  }, [canFind]);
  const finding = canFind && query.trim() !== '';
  const ordered = useMemo(() => (memories ? memoriesForDisplay(memories) : []), [memories]);
  const shown = useMemo(() => (finding ? findMemories(ordered, query) : ordered), [finding, ordered, query]);

  return (
    <div className="space-y-3">
      <TeamRulesOnMemoryTab kwantId={kwantId} kwantName={kwantName} focusRuleId={focusFromProps} />
      <p className="text-meta text-zinc-500 leading-relaxed">
        {notesOff ? (
          <>
            Notes are off for {kwantName}, so it can’t see or add to these. You can still edit them. Turn Notes on in Profile,
            under More options.
          </>
        ) : (
          <>
            {kwantName} reads these at the start of every turn and can add to them itself. Pinned notes always load first; when the
            list gets long, the newest of the rest are shown and {kwantName} can search the others.
          </>
        )}
      </p>

      <MemoryTidyCard
        kwantId={kwantId}
        kwantName={kwantName}
        notes={memories}
        onShowNote={(id) => {
          setQuery('');
          setTidyFocus((f) => ({ id, seq: (f?.seq ?? 0) + 1 }));
        }}
        onOpenDispute={onOpenDispute}
        onOpenSetting={onOpenTidySetting}
        notesOff={notesOff}
      />

      <form onSubmit={add} {...editorProps(!!draft.trim())} className="space-y-1.5">
        <label htmlFor="memory-new" className="block text-meta font-medium text-zinc-400">
          Add a memory
        </label>
        <textarea
          id="memory-new"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          rows={2}
          disabled={full}
          placeholder={full ? `${MAX_MEMORIES} memories is the limit; delete one first.` : 'e.g. Prefers short answers with a code sample.'}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) add(e);
          }}
          className={inputClass}
        />
        <div className="flex items-center gap-2">
          <span className={`text-meta font-mono ${draft.length > MAX_MEMORY ? 'text-bad' : 'text-zinc-500'}`}>
            {draft.length}/{MAX_MEMORY}
          </span>
          {addError && (
            <span className="text-meta text-bad" role="alert">
              {addError}
            </span>
          )}
          <button
            type="submit"
            disabled={adding || full || !draft.trim() || draft.length > MAX_MEMORY}
            className={`${btnShape} kw-focus ml-auto border-sky-500/50 bg-sky-600 text-white hover:bg-sky-700`}
          >
            {adding ? <Loader2 size={11} className="animate-spin motion-reduce:animate-none" /> : <Plus size={11} />} Add
          </button>
        </div>
      </form>

      {loadError && (
        <div className="flex items-center justify-between gap-2 bg-bad/10 border border-bad/20 text-bad px-3 py-2 rounded-lg text-meta" role="alert">
          <span>{loadError}</span>
          <button type="button" onClick={reload} className={quietBtn}>
            <RefreshCw size={12} /> Retry
          </button>
        </div>
      )}
      {!memories && !loadError && (
        <p className="flex items-center gap-2 text-meta text-zinc-400" role="status">
          <Loader2 size={14} className="animate-spin motion-reduce:animate-none" /> Loading memories…
        </p>
      )}
      {memories && memories.length === 0 && (
        <p className="text-meta text-zinc-500 border border-dashed border-zinc-800 rounded-lg p-4 text-center">
          {notesOff ? 'Nothing remembered yet. Add something above.' : `Nothing remembered yet. Add something above, or ask ${kwantName} to remember it.`}
        </p>
      )}
      {memories && memories.length > 0 && (
        <>
          {canFind && (
            <div
              ref={findRef}
              className="flex items-center gap-1.5 px-2.5 py-0 sm:py-1.5 bg-zinc-950 border border-zinc-800 rounded-lg focus-within:border-sky-500 transition-colors scroll-mt-2"
              data-memory-find
            >
              <Search size={13} className="text-zinc-500 flex-shrink-0" aria-hidden="true" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  // Escape clears a search first; on an empty field it closes the panel as before.
                  if (e.key === 'Escape' && query) {
                    e.preventDefault();
                    e.stopPropagation();
                    setQuery('');
                  }
                }}
                onFocus={() => setFindFocused(true)}
                onBlur={() => setFindFocused(false)}
                placeholder="Find a note"
                aria-label={`Find a note in ${kwantName}'s memory`}
                aria-controls="memory-list"
                enterKeyHint="search"
                autoComplete="off"
                spellCheck={false}
                className="w-full min-w-0 bg-transparent text-zinc-100 text-body sm:text-meta focus:outline-none placeholder:text-zinc-500 [&::-webkit-search-cancel-button]:hidden"
              />
              {query && (
                <button
                  type="button"
                  onClick={() => setQuery('')}
                  className="sm:-my-1 sm:-mr-1 p-1.5 rounded-md text-zinc-400 hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
                  aria-label="Clear the search"
                >
                  <X size={13} />
                </button>
              )}
            </div>
          )}
          <p className="text-meta text-zinc-500" data-memory-count role={finding ? 'status' : undefined} aria-live={finding ? 'polite' : undefined}>
            {finding ? (
              <>
                {shown.length} of {memories.length} {shown.length === 1 ? 'notes matches' : 'notes match'}
              </>
            ) : (
              <>
                {memories.length} of {MAX_MEMORIES} · {memories.filter((m) => m.pinned).length} of {MAX_PINNED} pinned · pinned, then last
                changed first
              </>
            )}
          </p>
          {finding && shown.length === 0 && (
            <p className="text-meta text-zinc-500 border border-dashed border-zinc-800 rounded-lg p-4 text-center break-words">
              No note matches “{query.trim()}”.
            </p>
          )}
          <ul id="memory-list" className="space-y-1.5" aria-label={`${kwantName}'s memories`}>
            {shown.map((m) => (
              <MemoryRow
                key={m.id}
                memory={m}
                focused={!!focusNoteId && m.id === focusNoteId}
                onSave={(t) => wrap(() => continuityApi.updateMemory(kwantId, m.id, t))()}
                onPin={(pinned) => wrap(() => continuityApi.pinMemory(kwantId, m.id, pinned))()}
                // Notes off: the bot reads no pinned notes, so it isn't offered. Not dismissed: it is back with notes on.
                onDismissPinHint={notesOff ? undefined : () => wrap(() => continuityApi.dismissPinHint(kwantId, m.id))()}
                kwantName={kwantName}
                onDelete={wrap((leaving?: boolean) => continuityApi.removeMemory(kwantId, m.id, leaving))}
              />
            ))}
          </ul>
        </>
      )}
      <LessonsGroup kwantName={kwantName} lines={lessons} onOpenTask={onOpenTask} />
    </div>
  );
};
