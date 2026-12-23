// kwant Life G1k (design.md "What I know about you (10)"): the rows step 6 and Settings › Life › About you share. Each
// row is the fact in plain words, its source chip, Change (pencil: an inline edit row with Save and Cancel) and Forget
// (trash: gone at once, a 6 s Undo toast, then the DELETE). Every colour is a token class; icon buttons carry names.
import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { Info, Pencil, Trash2 } from 'lucide-react';
import {
  FOCUS,
  HOME_MAX,
  MONTH_NAMES,
  NAME_MAX,
  birthdayOf,
  cleanText,
  onboardingSource,
  parseWorkHours,
  workHoursBody,
  type AboutFact,
  type AboutPatch,
  type Focus,
  type Person,
  type PersonPatch,
  type SendOptions,
} from '../../../life/onboarding';
import { useFocusAfterRender } from '../../../focusAfterRender';
import { LifeApiError } from '../../../life/settings';
import { UNDO_MS, aboutText, chipText, editKind, forgotToast } from '../../../life/aboutYou';

export const fieldCls =
  'h-11 w-full min-w-0 rounded-[var(--kw-r-sm)] bg-sunken px-3.5 text-body text-ink ring-1 ring-inset ring-control-edge placeholder:text-muted focus:outline-none focus:ring-2 focus:ring-focus';
const iconBtn = 'kw-focus grid h-11 w-11 shrink-0 place-items-center rounded-[var(--kw-r-sm)] text-muted hover:bg-sunken hover:text-ink';

/** The source chip: where kwant learned it ("You told me", "From your calendar"). Words, never a guess. */
export function SourceChip({ text, why = true }: { text: string; why?: boolean }) {
  return (
    <span className="inline-flex max-w-full items-center gap-1.5 rounded-[12px] bg-sunken text-left px-2.5 py-0.5 text-meta text-ink2 ring-1 ring-inset ring-hairline" data-source-chip>
      <Info size={12} aria-hidden="true" className="shrink-0 text-muted" />
      {why ? <span className="sr-only">Why do I know this? </span> : null}
      <span className="min-w-0 [overflow-wrap:anywhere]">{text}</span>
    </span>
  );
}

/** One row: words, chip, and its two icon buttons (each named after the row, so a screen reader hears which). */
export function RowShell({
  text,
  chip,
  lead,
  onChange,
  onForget,
  changeLabel,
  forgetLabel,
  editor,
  data,
}: {
  text: React.ReactNode;
  chip?: string;
  lead?: React.ReactNode;
  onChange?: () => void;
  onForget?: () => void;
  changeLabel: string;
  forgetLabel: string;
  editor?: React.ReactNode;
  data?: string;
}) {
  return (
    <li className="border-t border-hairline px-3.5 py-2.5 first:border-t-0 sm:px-4" data-about-row={data}>
      {/* The words keep a width that grows with the text size, so at 200% the icons take their own line (Mira 12). */}
      <div className="flex flex-wrap items-center gap-3">
        <div className="flex min-w-[min(100%,10rem)] flex-1 items-center gap-3">
          {lead}
          <div className="min-w-0 flex-1">
            <p className="text-body text-ink [overflow-wrap:anywhere]">{text}</p>
            {chip ? (
              <div className="mt-1">
                <SourceChip text={chip} />
              </div>
            ) : null}
          </div>
        </div>
        {(onChange || onForget) && !editor ? (
          <div className="ml-auto flex shrink-0 items-center gap-3">
            {onChange ? (
              <button type="button" className={iconBtn} aria-label={changeLabel} onClick={onChange} data-row-change>
                <Pencil size={18} aria-hidden="true" />
              </button>
            ) : null}
            {onForget ? (
              <button type="button" className={iconBtn} aria-label={forgetLabel} onClick={onForget} data-row-forget>
                <Trash2 size={18} aria-hidden="true" />
              </button>
            ) : null}
          </div>
        ) : null}
      </div>
      {editor ? <div className="mt-2">{editor}</div> : null}
    </li>
  );
}

/** Save (secondary) and Cancel (quiet), with the server's refusal said once. */
function EditActions({ busy, err, onCancel, saveLabel = 'Save' }: { busy: boolean; err: string | null; onCancel: () => void; saveLabel?: string }) {
  return (
    <>
      {err ? (
        <p role="alert" className="text-meta text-bad" data-edit-error>
          {err}
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <button type="submit" className="kw-button kw-button-edge min-h-[44px]" disabled={busy} aria-busy={busy || undefined} data-edit-save>
          {saveLabel}
        </button>
        <button type="button" className="kw-button kw-button-quiet min-h-[44px]" disabled={busy} onClick={onCancel} data-edit-cancel>
          Cancel
        </button>
      </div>
    </>
  );
}

const errText = (e: unknown) => (e instanceof Error && e.message ? e.message : 'That didn’t save. Try again in a moment.');

/** Day and month pickers, no year (G1b keeps "MM-DD" only). */
function DayMonth({ idBase, value, onChange }: { idBase: string; value: { day: string; month: string }; onChange: (v: { day: string; month: string }) => void }) {
  return (
    <div className="flex gap-2">
      <label className="sr-only" htmlFor={`${idBase}-d`}>
        Day
      </label>
      <select id={`${idBase}-d`} className={`${fieldCls} w-24`} value={value.day} onChange={(e) => onChange({ ...value, day: e.target.value })}>
        <option value="">Day</option>
        {Array.from({ length: 31 }, (_, i) => String(i + 1)).map((d) => (
          <option key={d} value={d}>
            {d}
          </option>
        ))}
      </select>
      <label className="sr-only" htmlFor={`${idBase}-m`}>
        Month
      </label>
      <select id={`${idBase}-m`} className={fieldCls} value={value.month} onChange={(e) => onChange({ ...value, month: e.target.value })}>
        <option value="">Month</option>
        {MONTH_NAMES.map((m, i) => (
          <option key={m} value={String(i + 1)}>
            {m}
          </option>
        ))}
      </select>
    </div>
  );
}

const splitBirthday = (b: unknown): { day: string; month: string } => {
  const m = typeof b === 'string' ? /^(\d{2})-(\d{2})$/.exec(b) : null;
  return m ? { month: String(Number(m[1])), day: String(Number(m[2])) } : { day: '', month: '' };
};

/** The inline editor for one About key. Returns the patch to PUT, or an error to say. */
export function AboutEditor({
  spaceId,
  fact,
  onSaved,
  onCancel,
}: {
  spaceId: string;
  fact: AboutFact;
  onSaved: (facts: AboutFact[]) => void;
  onCancel: () => void;
}) {
  const id = useId();
  const kind = editKind(fact.key);
  const [text, setText] = useState(typeof fact.value === 'string' ? fact.value : '');
  const [focus, setFocus] = useState<Focus | null>(typeof fact.value === 'string' ? (fact.value as Focus) : null);
  const [bday, setBday] = useState(splitBirthday(fact.value));
  const wh = parseWorkHours(fact.value);
  const [from, setFrom] = useState(wh?.from ?? '09:00');
  const [to, setTo] = useState(wh?.to ?? '18:00');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [ask, setAsk] = useState<string | null>(null);
  const box = useRef<HTMLFormElement>(null);
  // The editor's first field takes focus (a radio group's first chip, the day select, or the input).
  useEffect(() => box.current?.querySelector<HTMLElement>('input, select, button')?.focus(), []);

  const patchOf = (): AboutPatch | Record<string, unknown> | string => {
    switch (kind) {
      case 'text': {
        const v = cleanText(text, fact.key === 'name' ? NAME_MAX : HOME_MAX);
        if (!v) return fact.key === 'name' ? 'Type a name, or use Forget.' : 'Type a city, or use Forget.';
        return { [fact.key]: v };
      }
      case 'focus':
        return focus ? { focus } : 'Pick one, or use Forget.';
      case 'birthday': {
        const b = birthdayOf(bday.month, bday.day);
        return b ? { birthday: b } : 'Pick a day and a month that exist.';
      }
      case 'work_hours':
        if (!/^\d{2}:\d{2}$/.test(from) || !/^\d{2}:\d{2}$/.test(to) || from >= to) return 'Pick a start before the end.';
        return { work_hours: workHoursBody({ from, to, days: wh?.days ?? ['mon', 'tue', 'wed', 'thu', 'fri'] }) };
      default:
        return 'This one can only be forgotten here.';
    }
  };

  const send = async (patch: Record<string, unknown>) => {
    setBusy(true);
    setErr(null);
    try {
      const r = await onboardingSource.putAbout(spaceId, patch as AboutPatch);
      if (r.location_differs && patch.apply_everywhere === undefined) {
        setAsk(r.location_differs);
        return;
      }
      onSaved(await onboardingSource.about(spaceId));
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const p = patchOf();
    if (typeof p === 'string') {
      setErr(p);
      return;
    }
    void send(p as Record<string, unknown>);
  };
  const cancel = () => onCancel();

  const label = fact.key === 'name' ? 'What should I call you?' : fact.key === 'home' ? 'Where’s home?' : aboutText(fact);
  return (
    <form ref={box} onSubmit={submit} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), cancel())} className="grid gap-2" aria-label={`Change: ${aboutText(fact)}`} data-about-editor={fact.key}>
      {kind === 'text' ? (
        <>
          <label htmlFor={`${id}-t`} className="text-ui font-semibold text-ink">
            {label}
          </label>
          <input
            id={`${id}-t`}
            className={fieldCls}
            value={text}
            maxLength={fact.key === 'name' ? NAME_MAX : HOME_MAX}
            autoComplete="off"
            onChange={(e) => setText(e.target.value)}
          />
        </>
      ) : kind === 'focus' ? (
        <div role="radiogroup" aria-label="What should I get ready first?" className="flex flex-wrap gap-2">
          {[...FOCUS, { key: 'everything', label: 'Everything' } as const].map((f) => (
            <button
              key={f.key}
              type="button"
              role="radio"
              aria-checked={focus === f.key}
              onClick={() => setFocus(f.key as Focus)}
              className={`kw-focus inline-flex min-h-[44px] items-center rounded-full px-3.5 text-ui ${
                focus === f.key ? 'bg-accent-tint font-semibold text-ink ring-2 ring-inset ring-accent' : 'bg-sunken text-ink2 ring-1 ring-inset ring-hairline-strong'
              }`}
            >
              {f.label}
            </button>
          ))}
        </div>
      ) : kind === 'birthday' ? (
        <DayMonth idBase={id} value={bday} onChange={setBday} />
      ) : kind === 'work_hours' ? (
        <div className="flex flex-wrap items-center gap-2">
          <label htmlFor={`${id}-f`} className="text-ui text-ink2">
            From
          </label>
          <input id={`${id}-f`} type="time" className={`${fieldCls} w-32`} value={from} onChange={(e) => setFrom(e.target.value)} />
          <label htmlFor={`${id}-to`} className="text-ui text-ink2">
            to
          </label>
          <input id={`${id}-to`} type="time" className={`${fieldCls} w-32`} value={to} onChange={(e) => setTo(e.target.value)} />
        </div>
      ) : null}
      {ask ? (
        <div role="group" aria-label={`Use ${cleanText(text, HOME_MAX)} everywhere?`} data-ob-ask="location" className="grid gap-2 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline-strong">
          <p className="text-ui font-semibold text-ink" role="status">
            Use {cleanText(text, HOME_MAX)} everywhere?
          </p>
          <p className="text-ui text-ink2">
            Your bots and the weather use {ask} now. I can switch them to {cleanText(text, HOME_MAX)} too.
          </p>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="kw-button kw-button-primary min-h-[44px]" disabled={busy} onClick={() => void send({ home: cleanText(text, HOME_MAX), apply_everywhere: true })}>
              Use {cleanText(text, HOME_MAX)} everywhere
            </button>
            <button type="button" className="kw-button kw-button-quiet kw-button-edge min-h-[44px]" disabled={busy} onClick={() => void send({ home: cleanText(text, HOME_MAX), apply_everywhere: false })}>
              Only for Life
            </button>
          </div>
        </div>
      ) : (
        <EditActions busy={busy} err={err} onCancel={cancel} />
      )}
    </form>
  );
}

/** A plain email check before the server's own (G1d refuses newlines and lists too). */
export const emailOk = (v: string): boolean => /^[^\s@,;<>"]+@[^\s@,;<>"]+\.[^\s@,;<>"]+$/.test(v) && v.length <= 254;

/** Change a person: name, birthday (day and month) and the email kwant may write to after your tap. */
export function PersonEditor({ spaceId, person, onSaved, onCancel }: { spaceId: string; person: Person; onSaved: (p: Person) => void; onCancel: () => void }) {
  const id = useId();
  const [name, setName] = useState(person.name);
  const [email, setEmail] = useState(person.email ?? '');
  const [bday, setBday] = useState(splitBirthday(person.birthday));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => first.current?.focus(), []);
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const n = cleanText(name, NAME_MAX);
    if (!n) return setErr('Type a name, or use Forget.');
    const mail = email.trim();
    if (mail && !emailOk(mail)) return setErr('That doesn’t look like one email address.');
    const b = bday.day || bday.month ? birthdayOf(bday.month, bday.day) : null;
    if ((bday.day || bday.month) && !b) return setErr('Pick a day and a month that exist.');
    const patch: PersonPatch = {};
    if (n !== person.name) patch.name = n;
    if ((mail || null) !== (person.email ?? null)) patch.email = mail || null;
    if ((b ?? null) !== (person.birthday ?? null)) patch.birthday = b;
    if (!Object.keys(patch).length) return onCancel();
    setBusy(true);
    setErr(null);
    try {
      onSaved(await onboardingSource.patchPerson(spaceId, person.id, patch));
    } catch (e) {
      setErr(e instanceof LifeApiError && e.reason === 'sending' ? 'A message to them is on its way. Wait for it to go, then change this.' : errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form onSubmit={(e) => void submit(e)} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), onCancel())} className="grid gap-2" aria-label={`Change ${person.name}`} data-person-editor={person.id}>
      <label htmlFor={`${id}-n`} className="text-ui font-semibold text-ink">
        Name
      </label>
      <input id={`${id}-n`} ref={first} className={fieldCls} value={name} maxLength={NAME_MAX} autoComplete="off" onChange={(e) => setName(e.target.value)} />
      <span className="text-ui font-semibold text-ink">
        Birthday <span className="font-normal text-muted">(optional)</span>
      </span>
      <DayMonth idBase={id} value={bday} onChange={setBday} />
      <label htmlFor={`${id}-e`} className="text-ui font-semibold text-ink">
        Email <span className="font-normal text-muted">(optional)</span>
      </label>
      <input id={`${id}-e`} type="email" inputMode="email" className={fieldCls} value={email} autoComplete="off" onChange={(e) => setEmail(e.target.value)} aria-describedby={`${id}-eh`} />
      <p id={`${id}-eh`} className="text-meta text-muted">
        Only for a wish you send yourself, after your tap. They never hear from me otherwise.
      </p>
      <EditActions busy={busy} err={err} onCancel={onCancel} />
    </form>
  );
}

// ---------------------------------------------------------------------------
// Forget with Undo

export interface Forgetting {
  key: string;
  label: string;
  /** Sends the DELETE; on the way out with `keepalive`. Going elsewhere or reloading sends it; closing the tab in WebKit may not. */
  commit: (opts?: SendOptions) => Promise<void>;
  /** Puts the row back (Undo, or the DELETE was refused). */
  restore: () => void;
}

/** The section heading a forgotten row sat under: where focus goes when both the row and its Undo are gone. */
const headingOf = (row: Element | null): HTMLElement | null => {
  const id = row?.closest('section[aria-labelledby]')?.getAttribute('aria-labelledby');
  return id ? document.getElementById(id) : null;
};
const rowOf = (key: string): Element | null => document.querySelector(`[data-about-row="${CSS.escape(key.replace(/^about:/, ''))}"]`);

type Hold = 'focus' | 'pointer';

/**
 * Forget is instant on screen and waits 6 s before the DELETE, so Undo never needs a server call. A second forget
 * sends the first at once; leaving the page sends what is still waiting. A refused DELETE puts the row back and says
 * why (role=alert). Focus goes from the row that left to Undo, and the 6 s stand still while Undo has keyboard focus or
 * the pointer (Mira 11); a tap or a scroll anywhere else starts them again, so on a phone the toast never stays for good.
 * After a mouse or touch Forget they keep running: someone who then closes the page has already seen it go.
 */
export function useForgetUndo(ms = UNDO_MS) {
  const [shown, setShown] = useState<Forgetting | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const pending = useRef<Forgetting | null>(null);
  const timer = useRef<number | null>(null);
  const left = useRef(ms);
  const since = useRef(0);
  const held = useRef(new Set<Hold>());
  const btn = useRef<HTMLButtonElement>(null);
  const home = useRef<HTMLElement | null>(null);
  const focusAfter = useFocusAfterRender();

  const send = useCallback(async (f: Forgetting, opts?: SendOptions) => {
    try {
      await f.commit(opts);
    } catch (e) {
      f.restore();
      setErr(e instanceof LifeApiError && e.reason === 'sending' ? `A message is on its way, so “${f.label}” stays for now.` : `“${f.label}” is still here. ${errText(e)}`);
    }
  }, []);

  const stop = useCallback(() => {
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = null;
  }, []);

  /** Takes what waits off the screen and hands it back. */
  const take = useCallback((): Forgetting | null => {
    stop();
    held.current.clear();
    const f = pending.current;
    pending.current = null;
    setShown(null);
    return f;
  }, [stop]);

  /** Sends what waits now. Resolves once the server answered (at once when nothing waits). */
  const flush = useCallback(async (opts?: SendOptions): Promise<void> => {
    // The toast goes with focus on its button: hand focus to the section the row was in, never to <body>.
    const had = !!btn.current && document.activeElement === btn.current;
    const f = take();
    const to = home.current;
    if (had && to?.isConnected) {
      to.tabIndex = -1;
      to.style.outline = 'none';
      to.focus({ preventScroll: true });
    }
    if (f) await send(f, opts);
  }, [send, take]);

  const run = useCallback(() => {
    stop();
    since.current = Date.now();
    timer.current = window.setTimeout(() => void flush(), left.current);
  }, [flush, stop]);

  const hold = useCallback(
    (by: Hold) => {
      if (!pending.current) return;
      held.current.add(by);
      if (!timer.current) return;
      stop();
      left.current = Math.max(0, left.current - (Date.now() - since.current));
    },
    [stop],
  );
  const release = useCallback(
    (by: Hold) => {
      if (!held.current.delete(by) || held.current.size || !pending.current) return;
      run();
    },
    [run],
  );

  const forget = useCallback(
    (f: Forgetting) => {
      const row = rowOf(f.key);
      void flush();
      setErr(null);
      home.current = headingOf(row);
      pending.current = f;
      left.current = ms;
      setShown(f);
      run();
      focusAfter(() => btn.current, { preventScroll: true });
    },
    [flush, focusAfter, ms, run],
  );

  const undo = useCallback(() => {
    const f = take();
    if (!f) return;
    f.restore();
    focusAfter(() => rowOf(f.key)?.querySelector<HTMLElement>('[data-row-forget]') ?? home.current);
  }, [focusAfter, take]);

  useEffect(() => {
    // Carrying on with the page: a phone's tap or scroll doesn't always take focus off the button.
    const onDown = (e: PointerEvent) => {
      if (!btn.current?.contains(e.target as Node)) release('focus');
    };
    // Leaving the page, or switching tab or app, inside the Undo: what was forgotten is sent now, with `keepalive`.
    // Going elsewhere or reloading sends it; closing the tab in WebKit may not, and then the row is back next time.
    const onHide = () => void flush({ keepalive: true });
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') onHide();
    };
    document.addEventListener('pointerdown', onDown);
    window.addEventListener('pagehide', onHide);
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      document.removeEventListener('pointerdown', onDown);
      window.removeEventListener('pagehide', onHide);
      document.removeEventListener('visibilitychange', onVisibility);
      onHide();
    };
  }, [flush, release]);
  return { shown, err, forget, undo, flush, toast: { shown, err, onUndo: undo, btn, onHold: hold, onRelease: release } };
}

export interface UndoToastProps {
  shown: Forgetting | null;
  err: string | null;
  onUndo: () => void;
  btn?: React.Ref<HTMLButtonElement>;
  onHold?: (by: Hold) => void;
  onRelease?: (by: Hold) => void;
  /** In the onboarding step the toast sits above the step footer (about 77 px), so it never covers Open Today. */
  lift?: boolean;
}

/** The toast: Forgot “Flies TAP” · Undo. role=status, so the words are heard as focus lands on Undo. */
export function UndoToast({ shown, err, onUndo, btn, onHold, onRelease, lift = false }: UndoToastProps) {
  return (
    <div className={`pointer-events-none fixed inset-x-0 z-50 flex justify-center px-4 ${lift ? 'bottom-24' : 'bottom-4'}`} data-undo-lift={lift || undefined}>
      <div role="status" aria-live="polite" className="contents">
        {shown ? (
          <div className="pointer-events-auto flex max-w-[min(100%,480px)] items-center gap-3 rounded-[var(--kw-r-md)] bg-raised px-4 py-2.5 text-ui text-ink shadow-lg ring-1 ring-hairline-strong" data-undo-toast>
            <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{forgotToast(shown.label)}</span>
            <button
              ref={btn}
              type="button"
              className="kw-button kw-button-quiet min-h-[44px] shrink-0 font-semibold text-accent-ink"
              onClick={onUndo}
              onFocus={(e) => {
                // Focus also lands here after a mouse Forget. Only a keyboard person needs the time to stand still.
                if (e.currentTarget.matches(':focus-visible')) onHold?.('focus');
              }}
              onBlur={() => onRelease?.('focus')}
              onPointerEnter={(e) => (e.pointerType === 'touch' ? undefined : onHold?.('pointer'))}
              onPointerLeave={() => onRelease?.('pointer')}
              data-undo
            >
              Undo
            </button>
          </div>
        ) : null}
      </div>
      {err ? (
        <div role="alert" className="kw-msg kw-msg--bad pointer-events-auto max-w-[min(100%,480px)]" data-problem="forget">
          <div className="kw-msg-body">
            <p className="kw-msg-head">{err}</p>
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** The About rows with change and forget, for step 6 and the You group. */
export function AboutList({
  spaceId,
  facts,
  setFacts,
  forget,
  data,
}: {
  spaceId: string;
  facts: AboutFact[];
  setFacts: (f: AboutFact[] | ((old: AboutFact[]) => AboutFact[])) => void;
  forget: (f: Forgetting) => void;
  data?: string;
}) {
  const [editing, setEditing] = useState<string | null>(null);
  const back = useRef<string | null>(null);
  // After Save or Cancel, focus returns to the row's own pencil.
  useEffect(() => {
    if (editing || !back.current) return;
    const k = back.current;
    back.current = null;
    (document.querySelector(`[data-about-list="${data ?? ''}"] [data-about-row="${CSS.escape(k)}"] [data-row-change]`) as HTMLElement | null)?.focus();
  }, [editing, data]);
  return (
    <ul className="overflow-hidden rounded-[var(--kw-r-lg)] bg-raised ring-1 ring-hairline-strong" data-about-list={data ?? ''}>
      {facts.map((f) => {
        const text = aboutText(f);
        const can = editKind(f.key) !== null;
        return (
          <RowShell
            key={f.key}
            data={f.key}
            text={text}
            chip={chipText(f.source)}
            changeLabel={`Change: ${text}`}
            forgetLabel={`Forget: ${text}`}
            onChange={can ? () => setEditing(f.key) : undefined}
            onForget={() => {
              const at = facts.findIndex((x) => x.key === f.key);
              setFacts((old) => old.filter((x) => x.key !== f.key));
              forget({
                key: `about:${f.key}`,
                label: text,
                commit: async (opts) => void (await onboardingSource.forgetAbout(spaceId, f.key, opts)),
                restore: () => setFacts((old) => (old.some((x) => x.key === f.key) ? old : [...old.slice(0, at), f, ...old.slice(at)])),
              });
            }}
            editor={
              editing === f.key ? (
                <AboutEditor
                  spaceId={spaceId}
                  fact={f}
                  onCancel={() => {
                    back.current = f.key;
                    setEditing(null);
                  }}
                  onSaved={(next) => {
                    back.current = f.key;
                    setFacts(next);
                    setEditing(null);
                  }}
                />
              ) : undefined
            }
          />
        );
      })}
    </ul>
  );
}
