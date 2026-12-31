import React, { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { checkFirstNote, routineRunNote } from '../spendStop';
import { CHECK_LINE } from '../askHere';
import { MoveTip } from './SpaceMoveBits';
import { useHosted } from '../hosted';
import { dismissTip, moveDialog, shouldShowTip, tipRunId } from '../spaceMove';
import type { Space } from '../spaces';
import { liveWaitOf, runRowState, runWaitsNow, subscribeRunWaits, waitsFor, WAITS_LINE, type RunTone, type RunWait } from '../routineRow';
import type { NotifiedChat } from '../chatTarget';
import { useUndoableDelete } from '../undoDelete';
import { UndoNotice } from './UndoNotice';
import { AlertTriangle, CalendarClock, ChevronDown, ChevronRight, Clock, CornerDownLeft, History, Loader2, Pencil, Play, Plus, RefreshCw, Sparkles, Trash2 } from 'lucide-react';
import {
  Routine,
  RoutineInput,
  RoutineRun,
  ScheduleForm,
  WEEKDAYS,
  WORK_WEEK,
  placeLabel,
  continuityApi,
  defaultTimeZone,
  emptyScheduleForm,
  firstLine,
  formFromSchedule,
  formatWhen,
  sortMonthDays,
  onContinuity,
  sameDays,
  scheduleFromForm,
  timeZoneOptions,
  zoneLabel,
  zoneOffset,
} from '../continuity';
import { asSchedule, scheduleWords } from '../botActions';
import type { Channel, Kwant } from './Sidebar';
import { pickableChannels } from '../channels';
import { playSfx } from '../audio/chiptune';
import { SuggestedRoutines } from './SuggestedRoutines';
import { ModernAvatar } from './ModernAvatar';
import { useFocusAfterRender } from '../focusAfterRender';
import { editorProps } from '../escape';
import { useBrowserWaits } from '../browserOutageStore';
import { WAITING_FOR_BROWSER } from '../browserOutage';
import type { MessageTarget } from './DoneDetail';

const btnShape =
  'inline-flex items-center gap-1 px-2 py-1 rounded-md text-meta font-medium border transition-colors disabled:opacity-50';
const smallBtn = `${btnShape} focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500`;
const quietBtn = `${smallBtn} border-zinc-700/70 bg-zinc-800/70 text-zinc-200 hover:bg-zinc-700`;
const rowSmallBtn = smallBtn.replace('text-meta', 'text-meta sm:text-meta');
const rowQuietBtn = quietBtn.replace('text-meta', 'text-meta sm:text-meta');
const inputClass =
  'w-full bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 text-meta text-zinc-100 placeholder-zinc-600 focus:border-sky-500 focus:outline-none transition-colors';
const labelClass = 'block text-meta font-medium text-zinc-400 mb-1';

/** The "Posts in" choice that keeps a routine in the thread it was set up in. */
const IN_THREAD = '__thread__';

const REPEAT: Array<{ id: ScheduleForm['type']; label: string }> = [
  { id: 'once', label: 'Once' },
  { id: 'daily', label: 'Daily' },
  { id: 'weekly', label: 'Weekly' },
  { id: 'monthly', label: 'Monthly' },
  { id: 'interval', label: 'Every…' },
  { id: 'cron', label: 'Custom' },
];
const MONTH_DAYS = Array.from({ length: 31 }, (_, i) => i + 1);

/** Which routine to show when Space settings opens from a card, and why. */
export interface RoutineFocus {
  id: string;
  /** `run` (routine-run-again): a failed run's toast; the row comes into view with its History open. */
  /** `history` (routine-row-opens-history): a chat row's History; the same, focusing History, never Run now. */
  mode: 'edit' | 'pause' | 'run' | 'history';
  /** Changes each time a card asks, so the same routine can be opened twice. */
  nonce: number;
}

// 26d: `waiting` and `needs_you` take the amber the steps list already uses for an ask; no new colours.
const TONE: Record<RunTone, string> = {
  running: 'bg-sky-500/10 text-sky-300 border-sky-500/20',
  ok: 'bg-ok/10 text-ok border-ok/20',
  error: 'bg-bad/10 text-bad border-bad/20',
  skipped: 'bg-zinc-700/30 text-zinc-400 border-zinc-700',
  waiting: 'bg-warn/10 text-warn border-warn/20',
  needs_you: 'bg-warn/10 text-warn border-warn/20',
  // 28f: the person's own no is grey, as 28a's "You said no" mark in the chat.
  said_no: 'bg-zinc-700/30 text-zinc-300 border-zinc-500/40',
  // routine-answered-later: the person answered the run's question after it ended; calm, like "You said no".
  answered: 'bg-zinc-700/30 text-zinc-300 border-zinc-500/40',
};

/**
 * 31f: `inHistory` is a History row's badge. While that run is going the card's header badge already says "Running",
 * so the row keeps the box and spinner and says the word to screen readers only. Every other tone keeps its word.
 */
const StatusBadge: React.FC<{ status: string; error?: string | null; answeredLater?: boolean; wait?: RunWait | null; inHistory?: boolean }> = ({
  status,
  error,
  answeredLater,
  wait,
  inHistory = false,
}) => {
  const st = runRowState({ status, error, answered_later: answeredLater }, wait);
  const quiet = inHistory && st.tone === 'running';
  return (
    <span className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-meta font-medium border ${TONE[st.tone]}`} data-run-badge={st.tone}>
      {st.tone === 'running' && <Loader2 size={9} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
      {quiet ? <span className="sr-only">{st.label}</span> : st.label}
    </span>
  );
};

/** On a routine added from one kwant suggested (Automation Discovery). */
export const SuggestedBadge: React.FC = () => (
  <span
    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-meta font-medium border bg-sky-500/10 text-sky-200 border-sky-500/25"
    title="You added this from a suggestion, after you asked for it on a regular rhythm."
  >
    <Sparkles size={9} aria-hidden="true" />
    Suggested for you
  </span>
);

interface FormState {
  kwantId: string;
  channelId: string;
  name: string;
  instructions: string;
  enabled: boolean;
  schedule: ScheduleForm;
}

/** What a routine form starts from when it isn't editing a saved routine (an Accept with edits). */
export type RoutineSeed = Pick<Routine, 'kwant_id' | 'channel_id' | 'name' | 'instructions' | 'schedule'> & { thread_id?: string | null };

export const RoutineForm: React.FC<{
  initial?: Routine;
  /** Prefills a new routine; ignored with `initial`. */
  seed?: RoutineSeed;
  fixedKwantId?: string;
  kwants: Kwant[];
  channels: Channel[];
  onCancel: () => void;
  onSaved: () => void;
  /** Saves instead of creating or updating; `placeChanged` says whether the person picked another place. */
  onSubmit?: (body: RoutineInput, placeChanged: boolean) => Promise<void>;
  submitLabel?: string;
  label?: string;
  /** Hides Enabled (an accepted suggestion starts on). */
  hideEnabled?: boolean;
  /** Shown above the error and buttons. */
  children?: React.ReactNode;
  /** new-look 4b: the Routines page's add row typed this; it starts the Instructions box (ignored with `initial` or `seed`). */
  startInstructions?: string;
}> = ({ initial, seed, fixedKwantId, kwants, channels, onCancel, onSaved, onSubmit, submitLabel, label, hideEnabled = false, children, startInstructions }) => {
  const uid = useId();
  const base = initial ?? seed;
  const initialChannel = base?.thread_id ? IN_THREAD : base?.channel_id ?? '';
  const initialSchedule = base ? asSchedule(base.schedule) : null;
  const [start] = useState<FormState>(() => ({
    kwantId: base?.kwant_id ?? fixedKwantId ?? kwants[0]?.id ?? '',
    channelId: initialChannel,
    name: base?.name ?? '',
    instructions: base?.instructions ?? startInstructions ?? '',
    enabled: initial?.enabled ?? true,
    schedule: initialSchedule ? formFromSchedule(initialSchedule) : emptyScheduleForm(),
  }));
  const [f, setF] = useState<FormState>(start);
  // Escape closes an untouched form and keeps one with changes (and Settings around it) open.
  const unsaved = JSON.stringify(f) !== JSON.stringify(start);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const s = f.schedule;
  // Routines setup D: the zone shows as a city with Change; a zone Intl doesn't know starts open, so what's saved shows.
  const [tzOpen, setTzOpen] = useState(() => !s.tz.trim() || zoneOffset(s.tz) === null);
  const tzRef = useRef<HTMLInputElement>(null);
  const openTz = () => {
    setTzOpen(true);
    // Focus on a frame, not after render (kept): only Change (a click) calls this, and React renders that update before the next frame
    requestAnimationFrame(() => tzRef.current?.focus());
  };
  const setS = (patch: Partial<ScheduleForm>) => setF((prev) => ({ ...prev, schedule: { ...prev.schedule, ...patch } }));
  // 36i routine-three-fields: the bot and where it posts are one folded line; Change opens both selects in place.
  // With no bot picked the selects start open, so there is something to choose.
  const [whoOpen, setWhoOpen] = useState(() => !start.kwantId);
  const whoRef = useRef<HTMLDivElement>(null);
  const focusAfterRender = useFocusAfterRender();
  const openWho = () => {
    setWhoOpen(true);
    // The selects mount in this same update, so the first one takes focus after the render.
    focusAfterRender(() => whoRef.current?.querySelector<HTMLSelectElement>('select'));
  };
  const who = kwants.find((k) => k.id === f.kwantId);
  const placeWords =
    f.channelId === IN_THREAD
      ? 'the thread it was set up in'
      : !f.channelId
        ? 'direct chat'
        : (() => {
            const c = channels.find((ch) => ch.id === f.channelId);
            return c ? placeLabel(c) : 'a deleted channel';
          })();
  const whoWords = fixedKwantId ? `Posts in ${placeWords}` : `${who?.name ?? 'No bot picked'} · posts in ${placeWords}`;

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!f.name.trim()) return setError('Give the routine a name.');
    if (!f.instructions.trim()) return setError('Say what the bot should do.');
    if (!f.kwantId) {
      openWho();
      return setError('Pick a bot.');
    }
    const built = scheduleFromForm(s);
    if ('error' in built) return setError(built.error);
    setSaving(true);
    setError(null);
    const body = {
      kwant_id: f.kwantId,
      channel_id: f.channelId === IN_THREAD ? null : f.channelId || null,
      name: f.name.trim(),
      instructions: f.instructions.trim(),
      schedule: built.schedule,
      enabled: f.enabled,
    };
    try {
      if (onSubmit) await onSubmit(body, f.channelId !== initialChannel);
      else if (initial) {
        // Sending the place again would move a follow-up out of its thread and forget what it
        // checks back on, so it only goes when the person picked another one.
        const { channel_id, ...rest } = body;
        await continuityApi.updateRoutine(initial.id, f.channelId === initialChannel ? rest : { ...rest, channel_id });
      } else await continuityApi.createRoutine(body);
      playSfx('coin');
      onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Saving failed.');
      setSaving(false);
    }
  };

  const id = (k: string) => `${uid}-${k}`;

  return (
    <form onSubmit={submit} noValidate {...editorProps(unsaved, onCancel)} className="p-3 rounded-xl border border-sky-500/30 bg-zinc-950/70 space-y-3" aria-label={label ?? (initial ? `Edit ${initial.name}` : 'New routine')}>
      <div>
        <label htmlFor={id('name')} className={labelClass}>Name</label>
        <input id={id('name')} value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="Competitor prices" className={inputClass} autoFocus />
      </div>

      <div>
        <label htmlFor={id('instr')} className={labelClass}>What to do</label>
        <textarea
          id={id('instr')}
          rows={3}
          value={f.instructions}
          onChange={(e) => setF({ ...f, instructions: e.target.value })}
          placeholder="Check our 3 competitors' prices and tell me what changed since last time."
          className={`${inputClass} resize-y`}
        />
      </div>

      <fieldset className="space-y-2">
        <legend className={labelClass}>When</legend>
        <div className="grid grid-cols-3 sm:grid-cols-6 gap-1 p-1 bg-zinc-950 rounded-lg border border-zinc-800" role="radiogroup" aria-label="Repeat">
          {REPEAT.map((t) => (
            <button
              key={t.id}
              type="button"
              role="radio"
              aria-checked={s.type === t.id}
              onClick={() => setS({ type: t.id })}
              className={`min-h-10 sm:min-h-0 py-1.5 sm:py-1 rounded-md text-meta font-medium transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${s.type === t.id ? 'bg-sky-500/15 text-sky-200' : 'text-zinc-500 hover:text-zinc-300'}`}
            >
              {t.label}
            </button>
          ))}
        </div>

        {s.type === 'once' && (
          <div>
            <label htmlFor={id('at')} className="sr-only">Date and time</label>
            <input id={id('at')} type="datetime-local" value={s.onceAt} onChange={(e) => setS({ onceAt: e.target.value })} className={inputClass} />
            <p className="mt-1 text-meta text-zinc-500">In your time zone ({zoneLabel(defaultTimeZone())}). Turns itself off after it runs.</p>
          </div>
        )}

        {s.type === 'cron' && (
          <div>
            <label htmlFor={id('cron')} className="text-meta text-zinc-500">Rule</label>
            <input
              id={id('cron')}
              value={s.cron}
              onChange={(e) => setS({ cron: e.target.value })}
              placeholder="0 9 * * MON#2"
              spellCheck={false}
              autoCapitalize="off"
              aria-describedby={id('cron-hint')}
              className={`${inputClass} font-mono`}
            />
            <p id={id('cron-hint')} className="mt-1 text-meta text-zinc-500 leading-relaxed">
              Five parts: minute, hour, day of month, month, weekday. <span className="font-mono text-zinc-400">0 9 * * MON#2</span> is 09:00 on the
              second Monday; <span className="font-mono text-zinc-400">0 18 L * *</span> is 18:00 on the last day of the month.
            </p>
          </div>
        )}

        {(s.type === 'daily' || s.type === 'weekly' || s.type === 'monthly' || s.type === 'cron') && (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {s.type !== 'cron' && (
              <div>
                <label htmlFor={id('time')} className="text-meta text-zinc-500">At</label>
                <input id={id('time')} type="time" value={s.time} onChange={(e) => setS({ time: e.target.value })} className={inputClass} />
              </div>
            )}
            {tzOpen ? (
              <div>
                <label htmlFor={id('tz')} className="text-meta text-zinc-500">Time zone</label>
                <input ref={tzRef} id={id('tz')} list={id('tzs')} value={s.tz} onChange={(e) => setS({ tz: e.target.value })} className={inputClass} spellCheck={false} />
                <datalist id={id('tzs')}>
                  {timeZoneOptions(s.tz).map((z) => (
                    <option key={z} value={z} />
                  ))}
                </datalist>
              </div>
            ) : (
              <div>
                <span id={id('tz-label')} className="text-meta text-zinc-500">Time zone</span>
                <div className="min-h-11 sm:min-h-[34px] flex items-center gap-2 text-ui sm:text-meta" title={s.tz} role="group" aria-labelledby={id('tz-label')} data-tz-row>
                  <span className="text-zinc-100">{zoneLabel(s.tz)}</span>
                  {zoneOffset(s.tz) && <span className="text-zinc-400">{zoneOffset(s.tz)}</span>}
                  <button
                    type="button"
                    onClick={openTz}
                    aria-label={`Change time zone, now ${zoneLabel(s.tz)}`}
                    className="ml-auto rounded font-medium text-sky-300 hover:text-sky-200 kw-focus kw-hit"
                    data-tz-change
                  >
                    Change
                  </button>
                </div>
              </div>
            )}
          </div>
        )}

        {s.type === 'weekly' && (
          <div className="flex flex-col gap-1 sm:flex-row sm:flex-wrap sm:items-center" role="group" aria-label="Days">
            <div className="grid grid-cols-7 gap-1 sm:flex sm:flex-wrap">
              {WEEKDAYS.map((d) => {
                const on = s.weekdays.includes(d.id);
                return (
                  <button
                    key={d.id}
                    type="button"
                    aria-pressed={on}
                    onClick={() => setS({ weekdays: on ? s.weekdays.filter((w) => w !== d.id) : [...s.weekdays, d.id] })}
                    className={`min-h-11 sm:min-h-0 px-1 sm:px-2 py-1 rounded-md text-meta font-medium border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${
                      on ? 'border-sky-500/50 bg-sky-500/15 text-sky-200' : 'border-zinc-800 text-zinc-500 hover:text-zinc-300'
                    }`}
                  >
                    {d.label}
                  </button>
                );
              })}
            </div>
            <span className="hidden sm:block w-px h-[18px] mx-1 bg-ink/[0.14]" aria-hidden="true" />
            {(() => {
              const on = sameDays(s.weekdays, WORK_WEEK);
              return (
                <button
                  type="button"
                  aria-pressed={on}
                  aria-label="Weekdays, Monday to Friday"
                  onClick={() => !on && setS({ weekdays: [...WORK_WEEK] })}
                  className={`self-start min-h-11 sm:min-h-0 px-3.5 sm:px-2 py-1 rounded-md text-meta font-medium border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${
                    on ? 'border-sky-500/50 bg-sky-500/15 text-sky-200' : 'border-dashed border-zinc-700 text-zinc-300 hover:text-zinc-100'
                  }`}
                  data-weekdays-chip
                >
                  Weekdays<span className="sm:hidden"> (Mon–Fri)</span>
                </button>
              );
            })()}
          </div>
        )}

        {s.type === 'monthly' && (
          <div className="space-y-1">
            <div className="grid grid-cols-7 gap-1" role="group" aria-label="Days of the month">
              {MONTH_DAYS.map((d) => {
                const on = s.monthDays.includes(d);
                return (
                  <button
                    key={d}
                    type="button"
                    aria-pressed={on}
                    onClick={() => setS({ monthDays: on ? s.monthDays.filter((x) => x !== d) : sortMonthDays([...s.monthDays, d]) })}
                    className={`min-h-[32px] rounded-md text-meta font-medium border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${
                      on ? 'border-sky-500/50 bg-sky-500/15 text-sky-200' : 'border-zinc-800 text-zinc-500 hover:text-zinc-300'
                    }`}
                  >
                    {d}
                  </button>
                );
              })}
              <button
                type="button"
                aria-pressed={s.monthDays.includes('last')}
                onClick={() =>
                  setS({ monthDays: s.monthDays.includes('last') ? s.monthDays.filter((x) => x !== 'last') : sortMonthDays([...s.monthDays, 'last']) })
                }
                className={`col-span-4 min-h-[32px] rounded-md text-meta font-medium border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500 ${
                  s.monthDays.includes('last') ? 'border-sky-500/50 bg-sky-500/15 text-sky-200' : 'border-zinc-800 text-zinc-500 hover:text-zinc-300'
                }`}
              >
                Last day
              </button>
            </div>
            <p className="text-meta text-zinc-500">A day a month doesn't have, like the 31st in April, runs on that month's last day.</p>
          </div>
        )}

        {s.type === 'interval' && (
          <div className="flex items-center gap-2">
            <label htmlFor={id('every')} className="text-meta text-zinc-500 shrink-0">Every</label>
            <input
              id={id('every')}
              type="number"
              min={5}
              max={10080}
              step={5}
              value={s.everyMinutes}
              onChange={(e) => setS({ everyMinutes: e.target.value })}
              className={`${inputClass} w-24`}
            />
            <span className="text-meta text-zinc-500">minutes (5 to 10080)</span>
          </div>
        )}
      </fieldset>

      <div className="pt-3 border-t border-zinc-800" data-routine-who>
        <div className="min-h-11 sm:min-h-[34px] flex items-center gap-2 text-ui sm:text-meta" data-routine-who-line>
          {!fixedKwantId && who && <ModernAvatar role={who.avatar_sprite} name={who.name} size={20} kwantId={who.id} />}
          <span className="min-w-0 break-words text-zinc-100">{whoWords}</span>
          <button
            type="button"
            onClick={() => (whoOpen ? setWhoOpen(false) : openWho())}
            aria-expanded={whoOpen}
            aria-controls={whoOpen ? id('who') : undefined}
            aria-label={whoOpen ? 'Done choosing' : fixedKwantId ? `Change where it posts, now ${placeWords}` : `Change the bot and where it posts, now ${whoWords}`}
            className="ml-auto shrink-0 rounded font-medium text-sky-300 hover:text-sky-200 kw-focus kw-hit"
            data-routine-who-change
          >
            {whoOpen ? 'Done' : 'Change'}
          </button>
        </div>
        {whoOpen && (
          <div ref={whoRef} id={id('who')} className="mt-2 grid grid-cols-1 sm:grid-cols-2 gap-3" data-routine-who-fields>
            {!fixedKwantId && (
              <div>
                <label htmlFor={id('kwant')} className={labelClass}>Bot</label>
                <select id={id('kwant')} value={f.kwantId} onChange={(e) => setF({ ...f, kwantId: e.target.value })} className={inputClass}>
                  {kwants.map((k) => (
                    <option key={k.id} value={k.id}>{k.name}</option>
                  ))}
                </select>
              </div>
            )}
            <div>
              <label htmlFor={id('channel')} className={labelClass}>Posts in</label>
              <select id={id('channel')} value={f.channelId} onChange={(e) => setF({ ...f, channelId: e.target.value })} className={inputClass}>
                {base?.thread_id && <option value={IN_THREAD}>The thread it was set up in</option>}
                <option value="">Direct chat with the bot</option>
                {pickableChannels(channels, base?.channel_id).map((c) => (
                  <option key={c.id} value={c.id}>{placeLabel(c)}</option>
                ))}
              </select>
            </div>
          </div>
        )}
      </div>

      {!hideEnabled && (
        <label className="flex items-center gap-2 text-meta text-zinc-300">
          <input type="checkbox" checked={f.enabled} onChange={(e) => setF({ ...f, enabled: e.target.checked })} className="accent-sky-500" />
          Enabled
        </label>
      )}

      {children}

      {error && (
        <p className="text-meta text-bad flex items-center gap-1.5" role="alert">
          <AlertTriangle size={12} /> {error}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <button type="button" onClick={onCancel} className="px-3 py-1.5 rounded-lg text-meta font-medium text-zinc-300 hover:text-zinc-100 hover:bg-zinc-800 transition-colors">
          Cancel
        </button>
        <button type="submit" disabled={saving} className="px-3.5 py-1.5 rounded-lg text-meta font-medium text-white bg-sky-600 hover:bg-sky-700 transition-colors disabled:opacity-50">
          {saving ? 'Saving…' : submitLabel ?? (initial ? 'Save routine' : 'Create routine')}
        </button>
      </div>
    </form>
  );
};

/**
 * Phone: 44 px, centred, one line each, so the four buttons share one row. An icon never shrinks: where four icons and
 * four words don't fit (a row under 17.5rem, on a 320 px phone or with large text), all four icons go and the words stay.
 * The words keep 4 px to each edge, until even that doesn't fit (under 12.75rem: Edit bot on a 320 px phone, large text).
 */
const rowBtn =
  'min-h-11 sm:min-h-0 justify-center whitespace-nowrap max-sm:px-[4px] max-sm:[@container(max-width:12.75rem)]:px-0 max-sm:[&>svg]:shrink-0 max-sm:[@container(max-width:17.5rem)]:[&>svg]:hidden';

/** "Mon, Nov 9": the card's last run, date only; the time is in History. */
const lastRanDate = (iso: string | null | undefined): string | null => {
  if (!iso) return null;
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? null : d.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' });
};

/** 0.9.5 F: where a run's result message lives, for its History row's link. */
export const runResultTarget = (routine: Routine, run: RoutineRun): MessageTarget | null =>
  run.message_id ? { message_id: run.message_id, channel_id: routine.channel_id, kwant_id: routine.kwant_id, thread_id: routine.thread_id ?? null } : null;

/** 26d: a run's card, for "Open the card" on a run that waits (or waited) on it. */
export const runCardTarget = (routine: Routine, cardId: string): NotifiedChat => ({
  channel_id: routine.channel_id,
  kwant_id: routine.kwant_id,
  thread_id: routine.thread_id ?? null,
  card_id: cardId,
});

/** One run in History: badge, when, how it started, Open the card (26d), Open result and the run's note. */
/** How a run started, as History says it: a Run now press, AutoFix's own retry of a failed run
 *  (routine-retry-once: never "Run now" for a press the person didn't make), or the schedule. */
export const runTriggerLabel = (trigger: string): string =>
  trigger === 'manual' ? 'Run now' : trigger === 'retry' ? 'Retried automatically' : 'Scheduled';

export const RunRow: React.FC<{
  routine: Routine;
  run: RoutineRun;
  wait?: RunWait | null;
  onOpenRunResult?: (t: MessageTarget) => void;
  onOpenRunCard?: (t: NotifiedChat) => void;
}> = ({ routine, run: r, wait, onOpenRunResult, onOpenRunCard }) => {
  const st = runRowState(r, wait);
  const t = onOpenRunResult ? runResultTarget(routine, r) : null;
  const card = onOpenRunCard && st.cardId ? st.cardId : null;
  const note = routineRunNote(r);
  const link = 'kw-focus kw-hit inline-flex items-center gap-0.5 rounded font-semibold text-info hover:text-sky-200';
  return (
    <li className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-meta text-zinc-400" data-run-row={r.id} data-run-state={st.tone}>
      <StatusBadge status={r.status} error={r.error} answeredLater={r.answered_later} wait={wait} inHistory />
      <span>{formatWhen(r.started_at)}</span>
      <span className="text-zinc-400">{runTriggerLabel(r.trigger)}</span>
      {/* Mira re-check 6: on a phone the links always sit on their own line under the badge. */}
      {(t || card) && <span className="basis-full h-0 sm:hidden" aria-hidden="true" />}
      {card && (
        <button
          type="button"
          onClick={() => onOpenRunCard!(runCardTarget(routine, card))}
          className={link}
          aria-label={`Open the approval card the run on ${formatWhen(r.started_at)} ${st.tone === 'waiting' ? 'waits on' : 'waited on'}`}
          data-compact
          data-run-card={card}
        >
          Open the card <ChevronRight size={11} aria-hidden="true" />
        </button>
      )}
      {t && (
        <button
          type="button"
          onClick={() => onOpenRunResult!(t)}
          className={link}
          aria-label={`Open the result of the run on ${formatWhen(r.started_at)}`}
          data-compact
          data-run-result={r.id}
        >
          Open result <ChevronRight size={11} aria-hidden="true" />
        </button>
      )}
      {note && <span className={`basis-full min-w-0 [overflow-wrap:anywhere] ${note.quiet ? 'text-zinc-400' : 'text-bad/90'}`}>{note.text}</span>}
    </li>
  );
};

const RunHistory: React.FC<{
  routine: Routine;
  tick: number;
  waits: Record<string, RunWait>;
  onOpenRunResult?: (t: MessageTarget) => void;
  onOpenRunCard?: (t: NotifiedChat) => void;
  /** away-p1b-move-ui: the open space, for the one-time "keep it running" tip under P0's late-run note. */
  space?: Space | null;
}> = ({ routine, tick, waits, onOpenRunResult, onOpenRunCard, space }) => {
  const routineId = routine.id;
  const [runs, setRuns] = useState<RoutineRun[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [, setTipTick] = useState(0);
  // Starting the move from the tip dismisses it; re-read when the dialog opens or closes.
  useSyncExternalStore(moveDialog.subscribe, moveDialog.get, () => null);
  const { hosted } = useHosted();
  useEffect(() => {
    let cancelled = false;
    continuityApi.routineRuns(routineId).then(
      (r) => !cancelled && (setRuns(r), setError(null)),
      (e) => !cancelled && setError(e instanceof Error ? e.message : 'Could not load runs.'),
    );
    return () => {
      cancelled = true;
    };
  }, [routineId, tick]);
  if (error) return <p className="text-meta text-bad" role="alert">{error}</p>;
  if (!runs) return <p className="text-meta text-zinc-500" role="status">Loading runs…</p>;
  if (runs.length === 0) return <p className="text-meta text-zinc-500">No runs yet.</p>;
  const tipCandidate = space ? tipRunId(runs) : null;
  const tipId = !hosted && tipCandidate && space && shouldShowTip({ spaceId: space.id, moved: space.moved, note: runs.find((r) => r.id === tipCandidate)?.note }) ? tipCandidate : null;
  return (
    <ol className="space-y-1" aria-label="Run history">
      {runs.map((r) => (
        <React.Fragment key={r.id}>
          <RunRow routine={routine} run={r} wait={waits[r.id]} onOpenRunResult={onOpenRunResult} onOpenRunCard={onOpenRunCard} />
          {space && r.id === tipId && (
            <li className="list-none">
              <MoveTip
                space={space}
                routine={routine.name}
                note={r.note ?? ''}
                onNotNow={() => {
                  dismissTip(space.id);
                  setTipTick((n) => n + 1);
                }}
              />
            </li>
          )}
        </React.Fragment>
      ))}
    </ol>
  );
};

const NO_WAITS: Record<string, RunWait> = {};

const motionOk = () => typeof window !== 'undefined' && !!window.matchMedia && !window.matchMedia('(prefers-reduced-motion: reduce)').matches;

export const RoutineRow: React.FC<{
  routine: Routine;
  kwantName?: string;
  placeLabel: string;
  tick: number;
  /** Opened from a card's Pause: scrolls here, focuses the switch and says how to pause. */
  focusPause?: number;
  /** routine-run-again: opened from a failed run's toast: scrolls here, opens History and focuses Run now. */
  focusRun?: number;
  /** routine-row-opens-history: opened from a chat row's History: the same, but focuses the History toggle. */
  focusHistory?: number;
  onEdit: () => void;
  /** 0.9.5 F: History rows link to each run's result message. */
  onOpenRunResult?: (t: MessageTarget) => void;
  /** 26d: live waits by run id, and where "Open the card" goes. */
  waits?: Record<string, RunWait>;
  onOpenRunCard?: (t: NotifiedChat) => void;
  onChanged: () => void;
  /** Tests: start in the Undo window. */
  initialPending?: boolean;
  /** away-p1b-move-ui: the open space, for History's move tip. */
  space?: Space | null;
}> = ({ routine, kwantName, placeLabel, tick, focusPause, focusRun, focusHistory, onEdit, onOpenRunResult, waits = NO_WAITS, onOpenRunCard, onChanged, initialPending = false, space }) => {
  const rowRef = useRef<HTMLLIElement>(null);
  const switchRef = useRef<HTMLInputElement>(null);
  const [highlight, setHighlight] = useState(false);
  useEffect(() => {
    if (!focusPause) return;
    rowRef.current?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    switchRef.current?.focus({ preventScroll: true });
    setHighlight(true);
  }, [focusPause]);
  const [open, setOpen] = useState(false);
  const runRef = useRef<HTMLButtonElement>(null);
  const historyRef = useRef<HTMLButtonElement>(null);
  const focusAt = focusRun ?? focusHistory;
  useEffect(() => {
    if (!focusAt) return;
    setOpen(true);
    setHighlight(true);
    rowRef.current?.scrollIntoView?.({ block: 'center', behavior: motionOk() ? 'smooth' : 'auto' });
    // Looking back lands on History, never on a button that starts a run.
    (focusRun ? runRef : historyRef).current?.focus({ preventScroll: true });
  }, [focusAt]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const historyId = useId();
  const checkLineId = useId();
  const removal = useUndoableDelete(onChanged, initialPending);

  const act = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
      onChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'That failed.');
    } finally {
      setBusy(false);
    }
  };

  const runNow = () =>
    act(async () => {
      const run = await continuityApi.runRoutine(routine.id);
      setNotice(run.status === 'skipped' ? 'Already running; this one was skipped.' : 'Started.');
      setOpen(true);
      playSfx('click');
    });

  const what = firstLine(routine.instructions);
  // waiting-routine-says-waiting: held until its account works again. The held time counts as its last run on the
  // server, but nothing ran then, so the row leaves "last ran" out.
  const heldFor = waitsFor(routine);
  const lastRan = heldFor && routine.last_status === 'skipped' ? null : lastRanDate(routine.last_run_at);
  // Mira's 0945 pass Minor k: paused reads as paused. The pill says plain "Paused" and the last result joins the
  // "last ran" line in the existing status words. A run still going on a paused routine keeps its live badge.
  const liveWait = liveWaitOf(waits, routine.id);
  // BR-03: its last run stopped on the browser outage and waits for the browser: a calm word instead of Failed.
  const waitsNow = useBrowserWaits();
  const browserWait = waitsNow.routines.has(routine.id) && !liveWait?.waiting;
  // Mira D1 (#1846): back, and its newest run is the one the outage stopped: the strip's amber "Stopped", not Failed.
  const browserStopped = !browserWait && !liveWait?.waiting && waitsNow.stopped.has(routine.id) && routine.last_status !== 'ok' && routine.last_status !== 'running';
  const lastState = routine.last_status ? runRowState({ status: routine.last_status, error: routine.last_error ?? null, answered_later: routine.last_answered_later }, liveWait) : null;
  const goingNow = lastState?.tone === 'running' || lastState?.tone === 'waiting';
  // A held one-time routine is already switched off, so "Waiting" comes before "Paused". A run that is going now, or
  // waits for an approval, keeps its own badge.
  const waitingPill = !!heldFor && !goingNow;
  const waitLine = heldFor && routine.schedule?.type === 'once' ? WAITS_LINE[heldFor] : null;
  const pausedPill = !routine.enabled && !!lastState && !goingNow && !waitingPill;
  const pill = pausedPill || waitingPill;
  const lastWord = pill && browserStopped ? 'stopped' : pill && lastState ? (lastState.label === 'OK' ? 'OK' : lastState.label.charAt(0).toLowerCase() + lastState.label.slice(1)) : null;
  const lastResult = lastWord ? `, ${lastWord}` : '';
  // run-now-says-check-first: the last run stopped at a step to check first. The row says so with History closed too,
  // paused or not, and Run now is described by it.
  const lastFailed = routine.last_status === 'error' || routine.last_status === 'incomplete';
  const checkId = lastFailed && checkFirstNote(routine.last_error ?? '') ? checkLineId : undefined;

  if (removal.pending) return <UndoNotice as="li" text={`Deleted “${routine.name}”. It won’t run again.`} onUndo={removal.undo} />;

  return (
    <li ref={rowRef} className={`rounded-xl border bg-zinc-950/60 p-3 space-y-2 ${highlight ? 'border-sky-500/60 ring-1 ring-sky-500/30' : 'border-zinc-800'}`}>
      <div className="flex items-start gap-2.5">
        {/* Mira's 0945 pass Minor d: on a phone the switch is a 44x44 hit area around the same 28x16 track, without moving it. */}
        <label
          className="relative inline-flex shrink-0 items-center justify-center w-11 h-11 -mx-2 -mt-2.5 -mb-3.5 sm:justify-start sm:w-auto sm:h-auto sm:p-1 sm:-m-1 sm:mt-0 cursor-pointer"
          title={routine.enabled ? 'Turn off' : 'Turn on'}
        >
          <input
            type="checkbox"
            role="switch"
            ref={switchRef}
            className="sr-only peer"
            checked={routine.enabled}
            disabled={busy}
            aria-label={`${routine.name} enabled`}
            onChange={(e) => act(() => continuityApi.updateRoutine(routine.id, { enabled: e.target.checked }))}
          />
          <span className="w-7 h-4 rounded-full bg-zinc-700 peer-checked:bg-sky-600 peer-focus-visible:outline peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-sky-400 transition-colors" />
          <span className="absolute left-2.5 top-4 sm:left-1.5 sm:top-1.5 w-3 h-3 rounded-full bg-white transition-transform motion-reduce:transition-none peer-checked:translate-x-3" />
        </label>
        <div className="flex-1 min-w-0">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <span className={`text-meta font-medium break-words ${routine.enabled ? 'text-zinc-100' : 'text-zinc-400'}`}>{routine.name}</span>
            {routine.origin === 'discovery' && <SuggestedBadge />}
            {waitingPill ? (
              <span className={`inline-flex items-center px-1.5 py-0.5 rounded text-meta font-medium border ${TONE.waiting}`} data-routine-waiting={heldFor}>
                Waiting
              </span>
            ) : pausedPill ? (
              <span className="inline-flex items-center px-1.5 py-0.5 rounded text-meta font-medium border bg-zinc-700/30 text-zinc-300 border-zinc-500/40" data-routine-paused>
                Paused
              </span>
            ) : (
              browserWait ? (
                <span className="inline-flex items-center gap-1 text-meta font-medium text-warn" data-routine-browser-wait>
                  <Clock size={12} strokeWidth={2.25} aria-hidden="true" />
                  {WAITING_FOR_BROWSER}
                </span>
              ) : browserStopped ? (
                <span className="inline-flex items-center gap-1 text-meta font-medium text-warn" data-routine-browser-stopped>
                  Stopped
                </span>
              ) : (
                routine.last_status && <StatusBadge status={routine.last_status} error={routine.last_error ?? null} answeredLater={routine.last_answered_later} wait={liveWait} />
              )
            )}
          </div>
          {/* Routines setup F: what it does, then when it runs next, then the schedule, bot and place. */}
          {what.line && (
            <p className={`text-meta leading-[18px] truncate ${routine.enabled ? 'text-zinc-200' : 'text-zinc-400'}`} title={routine.instructions} data-routine-what>
              {what.line}
              {what.more ? ' …' : ''}
            </p>
          )}
          <p className="text-meta text-zinc-400" data-routine-next>
            {waitLine ? (
              <span className="text-zinc-100 font-medium">{waitLine}</span>
            ) : routine.enabled ? (
              <>
                Next <span className="text-zinc-100 font-medium">{formatWhen(routine.next_run_at)}</span>
              </>
            ) : (
              <span className="text-zinc-300 font-medium">Paused</span>
            )}
            {lastRan && <span className="hidden sm:inline"> · last ran {lastRan}{lastResult}</span>}
          </p>
          <p className="text-meta text-zinc-500 break-words">
            <span title={routine.schedule_text || undefined}>{scheduleWords(routine.schedule, routine.schedule_text)}</span>
            {kwantName ? ` · ${kwantName}` : ''} · {placeLabel}
            {lastRan && <span className="sm:hidden"> · last ran {lastRan}{lastResult}</span>}
          </p>
          {checkId && (
            <p id={checkId} className="mt-1 text-meta text-warn break-words" data-routine-check>
              {CHECK_LINE}
            </p>
          )}
        </div>
      </div>
      {/* Phone: four 44 px buttons in one row, no indent, so Delete never wraps. Each is as wide as its words need, plus
          an equal share of what is left; a line under them has no say in that. Desktop is as before. */}
      <div className="grid grid-cols-[repeat(4,auto)] max-sm:[container-type:inline-size] gap-1.5 sm:flex sm:flex-wrap sm:items-center sm:pl-9 max-sm:gap-x-1 max-sm:[&>span]:[contain:inline-size]">
        <button ref={runRef} type="button" onClick={runNow} disabled={busy} data-routine-run={routine.id} aria-describedby={checkId} className={`${rowSmallBtn} ${rowBtn} border-sky-500/40 bg-sky-500/10 text-sky-200 hover:bg-sky-500/20`}>
          <Play size={11} aria-hidden="true" /> Run now
        </button>
        <button ref={historyRef} type="button" onClick={() => setOpen((v) => !v)} aria-expanded={open} aria-controls={historyId} className={`${rowQuietBtn} ${rowBtn}`}>
          <span className="hidden sm:inline-flex" aria-hidden="true">{open ? <ChevronDown size={11} /> : <ChevronRight size={11} />}</span> <History size={11} aria-hidden="true" /> History
        </button>
        <button type="button" onClick={onEdit} className={`${rowQuietBtn} ${rowBtn}`} data-routine-edit={routine.id}>
          <Pencil size={11} aria-hidden="true" /> Edit
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => removal.start((leaving) => continuityApi.removeRoutine(routine.id, leaving))}
          className={`${rowSmallBtn} ${rowBtn} border-zinc-700/70 bg-zinc-800/70 text-zinc-300 hover:text-bad`}
        >
          <Trash2 size={11} aria-hidden="true" /> Delete
        </button>
        {notice && <span className="col-span-4 text-meta text-zinc-400" role="status">{notice}</span>}
        {highlight && !!focusPause && routine.enabled && !notice && (
          <span className="col-span-4 text-meta text-sky-200" role="status">Turn the switch off to pause it.</span>
        )}
      </div>
      {(error ?? removal.error) && <p className="pl-9 text-meta text-bad" role="alert">{error ?? `Couldn’t delete it: ${removal.error}`}</p>}
      {open && (
        <div id={historyId} className="pl-9 pt-1">
          <RunHistory routine={routine} tick={tick} waits={waits} onOpenRunResult={onOpenRunResult} onOpenRunCard={onOpenRunCard} space={space} />
        </div>
      )}
    </li>
  );
};

/** What the add box holds while the page is drawn anew: its words, and the selection if it had the focus. */
export interface AddBoxKept {
  text: string;
  selection: [number, number] | null;
}
export const emptyAddBox = (): AddBoxKept => ({ text: '', selection: null });

/**
 * Routines for one kwant (`kwantId`) or for everyone. Live: refetches on `routine_run`. The
 * everyone list also shows the routines kwant suggests (Automation Discovery) on top.
 */
export const RoutinesPanel: React.FC<{
  kwantId?: string;
  kwants: Kwant[];
  channels: Channel[];
  focus?: RoutineFocus | null;
  /** Opens app Settings, where suggestions are turned on. */
  onOpenSettings?: () => void;
  /** 0.9.5 F: a History row's Open result. */
  onOpenRunResult?: (t: MessageTarget) => void;
  /** 26d: a waiting run's "Open the card": the routine's chat at its approval card. */
  onOpenRunCard?: (t: NotifiedChat) => void;
  /** new-look 4b: the Routines page shows the add row ("Add a routine, like …, press Enter"); 'short' on the phone:
   *  just "Add a routine", which fits at every width and text size. The Enter button beside it says the rest. */
  addRow?: boolean | 'short';
  /** The add box's words, held by the app: crossing 768 px (a turned phone) draws this page in another place. */
  addBoxKept?: React.RefObject<AddBoxKept>;
  /** away-p1b-move-ui: the open space, for History's one-time move tip. */
  space?: Space | null;
}> = ({ kwantId, kwants, channels, focus, onOpenSettings, onOpenRunResult, onOpenRunCard, addBoxKept, addRow = false, space }) => {
  const [routines, setRoutines] = useState<Routine[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [editing, setEditing] = useState<Routine | 'new' | null>(null);
  // new-look 4b: the add row's words. Until a sentence can become a draft (PR 6c), Enter opens New routine with them
  // in Instructions; `addSeed` changes per Enter so the form starts fresh with the new words.
  const [addText, setAddText] = useState(() => addBoxKept?.current.text ?? '');
  const addBoxRef = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    if (addBoxKept) addBoxKept.current.text = addText;
  }, [addBoxKept, addText]);
  useLayoutEffect(() => {
    if (!addBoxKept) return;
    const was = addBoxKept.current.selection;
    if (was) {
      addBoxRef.current?.focus({ preventScroll: true });
      addBoxRef.current?.setSelectionRange(...was);
    }
    return () => {
      const box = addBoxRef.current;
      addBoxKept.current.selection = box && box === document.activeElement ? [box.selectionStart ?? 0, box.selectionEnd ?? 0] : null;
    };
  }, [addBoxKept]);
  const [addSeed, setAddSeed] = useState<{ text: string; n: number } | null>(null);
  // Which control opened New routine, so a closing form gives focus back to it (the add row or the New routine button).
  const newFrom = useRef<'add' | 'button'>('button');
  const openNew = (text?: string, from: 'add' | 'button' = 'button') => {
    // Every New routine starts from these words or none: a button press never reuses an earlier add-row seed.
    setAddSeed(text ? { text, n: Date.now() } : null);
    newFrom.current = from;
    setEditing('new');
  };
  const [tick, setTick] = useState(0);
  // 26d: which runs wait on an approval card right now, by run id. App records the live `routine_run` events even
  // while this panel is closed (routineRow.recordRunWait), so a wait that began earlier still shows.
  const waits = useSyncExternalStore(subscribeRunWaits, runWaitsNow, runWaitsNow);

  const reload = useCallback(async () => {
    try {
      const all = await continuityApi.routines();
      setRoutines(kwantId ? all.filter((r) => r.kwant_id === kwantId) : all);
      setLoadError(null);
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : 'Could not load routines.');
    }
  }, [kwantId]);

  useEffect(() => {
    reload();
    return onContinuity('routine_run', () => {
      reload();
      setTick((t) => t + 1);
    });
  }, [reload]);

  // A card's Edit opens that routine's form; Pause points at its switch.
  const [missing, setMissing] = useState(false);
  const handled = useRef<number | null>(null);
  useEffect(() => {
    if (!focus || !routines || handled.current === focus.nonce) return;
    handled.current = focus.nonce;
    const r = routines.find((x) => x.id === focus.id);
    setMissing(!r);
    if (r && focus.mode === 'edit') setEditing(r);
  }, [focus, routines]);

  const kwantName = (id: string) => kwants.find((k) => k.id === id)?.name;
  const place = (r: Routine) => {
    if (r.thread_id) return 'a thread';
    if (!r.channel_id) return 'direct chat';
    const c = channels.find((ch) => ch.id === r.channel_id);
    return c ? placeLabel(c) : 'a deleted channel';
  };
  const saved = () => {
    setEditing(null);
    if (addSeed) setAddText('');
    setAddSeed(null);
    reload();
  };
  // A form that closes (Escape, Cancel, Save) gives focus back to New routine or the routine's Edit.
  const wrapRef = useRef<HTMLDivElement>(null);
  const wasEditing = useRef<Routine | 'new' | null>(null);
  useEffect(() => {
    const was = wasEditing.current;
    wasEditing.current = editing;
    const a = document.activeElement;
    if (editing || !was || (a && a !== document.body && a.isConnected)) return;
    wrapRef.current?.querySelector<HTMLElement>(was === 'new' ? (newFrom.current === 'add' ? '[data-routine-add-row] input' : '[data-routine-new]') : `[data-routine-edit="${was.id}"]`)?.focus();
  }, [editing]);

  // The empty card only once routines loaded; a load error keeps today's rose box instead.
  const empty = !!routines && routines.length === 0 && !loadError;
  // Over a list, or after a load error (so New routine stays reachable); not while loading, so it never flickers away.
  const showTop = (!!routines && routines.length > 0) || !!loadError;

  return (
    <div ref={wrapRef} className="space-y-3">
      {/* Routines setup B: with nothing saved, the empty card below leads; the top row only shows over a list. */}
      {showTop && (
        <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
          <p className="text-meta text-zinc-500 leading-relaxed">A routine has a bot do something on a schedule. Its answer lands where you chose.</p>
          {editing !== 'new' && (
            <button
              type="button"
              onClick={() => openNew()}
              disabled={kwants.length === 0}
              data-routine-new
              className={`${btnShape} kw-focus shrink-0 justify-center min-h-11 sm:min-h-0 border-sky-500/50 bg-sky-600 text-white hover:bg-sky-700`}
            >
              <Plus size={11} aria-hidden="true" /> New routine
            </button>
          )}
        </div>
      )}

      {addRow && editing !== 'new' && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (kwants.length === 0) return;
            openNew(addText.trim() || undefined, 'add');
          }}
          className="flex min-h-11 items-center gap-2 rounded-xl border border-ink/[0.12] bg-panel px-3 focus-within:border-sky-500 transition-colors has-[input:focus-visible]:outline has-[input:focus-visible]:outline-2 has-[input:focus-visible]:outline-offset-1 has-[input:focus-visible]:outline-sky-500"
          data-routine-add-row
        >
          <Plus size={15} className="shrink-0 text-zinc-500" aria-hidden="true" />
          <input
            ref={addBoxRef}
            value={addText}
            onChange={(e) => setAddText(e.target.value)}
            disabled={kwants.length === 0}
            aria-label="Add a routine"
            placeholder={addRow === 'short' ? 'Add a routine' : 'Add a routine, like "every Monday at 9 sum up the week", press Enter'}
            className="min-w-0 flex-1 bg-transparent py-2 text-ui text-zinc-100 placeholder-zinc-500 focus:outline-none disabled:opacity-50"
          />
          {/* The keycap is the tap target on a phone: 44 px tall, the chip drawn inside. */}
          <button
            type="submit"
            disabled={kwants.length === 0}
            className="group -mr-1.5 flex min-h-11 shrink-0 items-center px-1.5 focus-visible:outline-none disabled:opacity-50"
            aria-label="Open New routine with these words"
          >
            <span className="inline-flex items-center gap-1 rounded-md border border-zinc-700 px-1.5 py-0.5 text-meta font-medium text-zinc-400 group-hover:text-zinc-200 group-focus-visible:outline group-focus-visible:outline-2 group-focus-visible:outline-sky-500">
              <CornerDownLeft size={12} aria-hidden="true" /> Enter
            </span>
          </button>
        </form>
      )}

      {editing === 'new' && (
        <RoutineForm
          key={addSeed?.n ?? 0}
          fixedKwantId={kwantId}
          kwants={kwants}
          channels={channels}
          startInstructions={addSeed?.text}
          onCancel={() => setEditing(null)}
          onSaved={saved}
        />
      )}

      {loadError && (
        <div className="flex items-center justify-between gap-2 bg-bad/10 border border-bad/20 text-bad px-3 py-2 rounded-lg text-meta" role="alert">
          <span>{loadError}</span>
          <button type="button" onClick={reload} className={quietBtn}>
            <RefreshCw size={12} /> Retry
          </button>
        </div>
      )}
      {!routines && !loadError && (
        <p className="flex items-center gap-2 text-meta text-zinc-400" role="status">
          <Loader2 size={14} className="animate-spin motion-reduce:animate-none" /> Loading routines…
        </p>
      )}
      {missing && (
        <p className="text-meta text-warn bg-warn/10 border border-warn/20 rounded-lg px-3 py-2" role="status">
          That routine no longer exists. It may have been undone or deleted.
        </p>
      )}
      {empty && editing !== 'new' && (
        <div className="rounded-2xl border border-dashed border-ink/[0.12] px-6 py-7 flex flex-col items-center text-center gap-3" data-routines-empty>
          <span className="flex h-10 w-10 items-center justify-center rounded-xl bg-accent-soft text-sky-200" aria-hidden="true">
            <CalendarClock size={20} />
          </span>
          <p className="text-ui leading-[21px] text-zinc-200 max-w-[420px]">
            A routine has a bot do something for you on a schedule, like checking competitors' prices every Monday.
          </p>
          <button
            type="button"
            onClick={() => openNew()}
            disabled={kwants.length === 0}
            data-routine-new
            className="inline-flex h-11 w-full items-center justify-center gap-1.5 rounded-xl bg-accent-gradient kw-hover-deepen px-4 text-ui font-semibold text-white disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:ring-offset-2 focus-visible:ring-offset-panel sm:h-9 sm:w-auto"
          >
            <Plus size={15} aria-hidden="true" /> New routine
          </button>
        </div>
      )}
      {routines && routines.length > 0 && (
        <ul className="space-y-2" aria-label="Routines">
          {routines.map((r) =>
            editing !== 'new' && editing?.id === r.id ? (
              <li key={r.id}>
                <RoutineForm initial={r} fixedKwantId={kwantId} kwants={kwants} channels={channels} onCancel={() => setEditing(null)} onSaved={saved} />
              </li>
            ) : (
              <RoutineRow
                key={r.id}
                routine={r}
                kwantName={kwantId ? undefined : kwantName(r.kwant_id) ?? 'deleted bot'}
                placeLabel={place(r)}
                tick={tick}
                focusPause={focus?.mode === 'pause' && focus.id === r.id ? focus.nonce : undefined}
                focusRun={focus?.mode === 'run' && focus.id === r.id ? focus.nonce : undefined}
                focusHistory={focus?.mode === 'history' && focus.id === r.id ? focus.nonce : undefined}
                onEdit={() => setEditing(r)}
                onOpenRunResult={onOpenRunResult}
                waits={waits}
                onOpenRunCard={onOpenRunCard}
                onChanged={reload}
                space={space}
              />
            ),
          )}
        </ul>
      )}

      {/* Suggestions come after what's saved (B3). */}
      {!kwantId && (
        <div className="mt-3">
          <SuggestedRoutines kwants={kwants} channels={channels} onAccepted={reload} onOpenSettings={onOpenSettings} />
        </div>
      )}
    </div>
  );
};
