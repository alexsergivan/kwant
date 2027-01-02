// away-p1b-move-ui: "Keep {space} running", the four-step move to the person's own kwant server (Mira's p1-design
// §2, screens 03-06 and 10). Loaded lazily: only the Mac app ever opens it.
//
// P1b's interim rules (brief): keys are listed and entered again on the server (no sealing, so no segmented
// control), Move back is hidden, and Done says the honest "Open it there" lines.

import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  BookOpen,
  CalendarClock,
  Check,
  CircleAlert,
  CircleCheck,
  CircleDashed,
  Cpu,
  Folder,
  FolderLock,
  Globe,
  KeyRound,
  Laptop,
  LoaderCircle,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  X,
} from 'lucide-react';
import { useEscapeLayer } from '../escape';
import { continuityApi, type Routine } from '../continuity';
import type { Space } from '../spaces';
import type { Kwant } from './Sidebar';
import { ModernAvatar } from './ModernAvatar';
import { Sticker } from './Sticker';
import { PixelServer, openOutside } from './SpaceMoveBits';
import {
  MoveError,
  addServerErrorCopy,
  isLinkMistake,
  checkedLine,
  checklist,
  earnedChecked,
  failureCopy,
  forgetMove,
  fixableHere,
  keepsWorkingLine,
  leftToDo,
  listNames,
  moveApi,
  nextRoutine,
  rememberMove,
  problemCopy,
  serverLine,
  serverName,
  sizeLine,
  stepForState,
  timeLeft,
  whenLine,
  type ChecklistRow,
  type MovePreview,
  type MoveServer,
  type MoveStatus,
  type MoveStep,
} from '../spaceMove';

export const SELF_HOST_GUIDE_URL = 'https://kwant.si/docs/install.html';
const POLL_MS = 1000;
const ADD = '__add__';
/** Stop or Move now came a moment late: not a failure, the next status check shows where the move really is. */
const LATE_ANSWERS = ['too_late', 'not_running', 'not_waiting'];

/** In a short window the error line can start below the fold: bring it into view when it appears. */
const showLine = (el: HTMLElement | null) => el?.scrollIntoView?.({ block: 'nearest' });

interface Props {
  space: Space;
  /** The space's bots, for the crew. */
  kwants: Kwant[];
  onClose: () => void;
  /** The move finished: the app reloads its spaces so the sidebar line says "Runs on {server}". */
  onMoved: () => void;
}

const reduceMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

/** A copy line whose `backticked` parts are commands: shown as the same code chips as the help line, never raw backticks. */
const WithCode: React.FC<{ text: string }> = ({ text }) => (
  <>
    {text.split('`').map((part, i) =>
      i % 2 ? (
        <code key={i} className="whitespace-nowrap rounded bg-sunken px-1.5 py-0.5 font-mono text-meta text-ink2">
          {part}
        </code>
      ) : (
        part
      ),
    )}
  </>
);

export const MoveSpaceDialog: React.FC<Props> = ({ space, kwants, onClose, onMoved }) => {
  const [step, setStep] = useState<MoveStep | 'loading'>('loading');
  const [status, setStatus] = useState<MoveStatus | null>(null);
  const [servers, setServers] = useState<MoveServer[] | null>(null);
  const [pick, setPick] = useState<string | null>(null);
  const [link, setLink] = useState('');
  const [linkError, setLinkError] = useState<{ text: string; wrong: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<MovePreview | null>(null);
  const [stepError, setStepError] = useState<string | null>(null);
  const [newName, setNewName] = useState('');
  const [routines, setRoutines] = useState<Routine[]>([]);
  /** Step 3's buttons that wait for their answer. */
  const [asking, setAsking] = useState({ now: false, stop: false });
  /** Goes up when step 3 ends, so an answer that comes later is ignored. */
  const moveRun = useRef(0);
  const movedOnce = useRef(false);

  // Where the dialog stands: a move that is on (or just ended) brings it back at its step.
  useEffect(() => {
    let live = true;
    moveApi.status(space.id).then(
      (s) => {
        if (!live) return;
        setStatus(s);
        setStep(stepForState(s.state));
      },
      () => live && setStep(1),
    );
    moveApi.listServers().then(
      (list) => {
        if (!live) return;
        const ok = Array.isArray(list) ? list : [];
        setServers(ok);
        setPick((p) => p ?? (ok.length ? ok[0].id : ADD));
      },
      () => {
        if (!live) return;
        setServers([]);
        setPick((p) => p ?? ADD);
      },
    );
    continuityApi
      .routines()
      .then((r) => live && setRoutines(Array.isArray(r) ? r : []))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [space.id]);

  // Step 3 follows the job once a second; it ends at Done or the stopped screen.
  useEffect(() => {
    if (step !== 3) return;
    let live = true;
    const tick = () =>
      moveApi.status(space.id).then(
        (s) => {
          if (!live) return;
          setStatus(s);
          const next = stepForState(s.state);
          if (next === 1) {
            // kwant no longer knows this move (it restarted while the move waited, or the move ended over an hour ago).
            // The preview from before may be wrong now, so step 1 asks again.
            setPreview(null);
            setNewName('');
          }
          if (next !== 3) setStep(next);
        },
        () => {},
      );
    const t = window.setInterval(tick, POLL_MS);
    tick();
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [step, space.id]);

  // What Stop or Move now said belongs to step 3 only: gone before Done or the stopped screen is painted.
  useLayoutEffect(() => {
    if (step !== 3) return;
    return () => {
      moveRun.current += 1;
      setAsking({ now: false, stop: false });
      setStepError(null);
    };
  }, [step]);

  useEffect(() => {
    if (step === 4 || step === 'stopped') forgetMove(space.id);
    if (step === 4 && !movedOnce.current) {
      movedOnce.current = true;
      onMoved();
    }
  }, [step, onMoved, space.id]);

  // Done and the stopped screen reopened from a fresh launch still want "what changes" for their rows.
  const statusServerId = status?.server?.id;
  useEffect(() => {
    if (preview || (step !== 4 && step !== 'stopped') || !statusServerId) return;
    let live = true;
    moveApi.preview(space.id, statusServerId).then((p) => live && setPreview(p), () => {});
    return () => {
      live = false;
    };
  }, [step, statusServerId, preview, space.id]);

  const picked = servers?.find((s) => s.id === pick) ?? null;
  const srv = preview?.server ?? picked ?? (status?.server ? ({ ...status.server } as Partial<MoveServer>) : null);
  const words = { space: space.name, server: serverName(srv) };

  const blocking = (preview?.problems ?? []).filter((p) => !(fixableHere(p) && newName.trim() && newName.trim().toLowerCase() !== space.name.toLowerCase()));
  const clash = preview?.problems.some(fixableHere) ?? false;

  const closable = step !== 3;
  const close = useCallback(() => {
    if (closable) onClose();
  }, [closable, onClose]);
  const rootRef = useRef<HTMLDivElement>(null);
  useEscapeLayer(rootRef, true, close, { modal: true });

  const loadPreview = async (serverId: string, name?: string): Promise<MovePreview | null> => {
    try {
      const p = await moveApi.preview(space.id, serverId, name);
      setPreview(p);
      return p;
    } catch (e) {
      setStepError(e instanceof MoveError ? problemCopy({ code: e.code, error: e.message }, words) : String(e));
      return null;
    }
  };

  const onContinue = async () => {
    if (busy) return;
    setStepError(null);
    setLinkError(null);
    // a preview already answered for this server with nothing in the way: go on
    if (preview && preview.server.id === pick && preview.problems.length === 0) {
      setStep(2);
      return;
    }
    // a name clash fixed here: ask the server again with the new name, so a name it also has is caught
    const rename = clash && blocking.length === 0 && newName.trim() ? newName.trim() : undefined;
    setBusy(true);
    try {
      let id = pick;
      if (pick === ADD) {
        try {
          const added = await moveApi.addServer(link.trim());
          setServers((list) => [...(list ?? []).filter((s) => s.id !== added.id), added]);
          setPick(added.id);
          setLink('');
          id = added.id;
        } catch (e) {
          setLinkError({ text: addServerErrorCopy(e instanceof MoveError ? { code: e.code, error: e.message } : { message: String(e) }), wrong: isLinkMistake(e) });
          return;
        }
      }
      if (!id) return;
      const p = await loadPreview(id, rename);
      if (p && p.problems.length === 0) setStep(2);
    } finally {
      setBusy(false);
    }
  };

  const start = async (whenIdle: boolean) => {
    const id = preview?.server.id ?? status?.server?.id ?? pick;
    if (busy || !id || id === ADD) return;
    setBusy(true);
    setStepError(null);
    try {
      // the name typed for a clash (only shown then; cleared when the server changes), already checked by the preview
      const typed = newName.trim();
      const name = typed && typed.toLowerCase() !== space.name.toLowerCase() ? typed : undefined;
      const { move_id } = await moveApi.start(space.id, { server: id, ...(name ? { name } : {}), when_idle: whenIdle });
      rememberMove(space.id, move_id);
      setStatus((s) => (s ? { ...s, state: whenIdle && (preview?.running.length ?? 0) > 0 ? 'waiting' : 'pausing', error: null } : s));
      setStep(3);
    } catch (e) {
      if (e instanceof MoveError && e.code === 'move_running') setStep(3);
      else setStepError(e instanceof MoveError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  // Stop can take 20 s to answer. Each button waits on its own, so a pending Move now never blocks Stop.
  const ask = async (what: 'now' | 'stop') => {
    if (asking[what]) return;
    const run = moveRun.current;
    setAsking((a) => ({ ...a, [what]: true }));
    setStepError(null);
    try {
      await moveApi[what](space.id);
    } catch (e) {
      if (run !== moveRun.current || (e instanceof MoveError && LATE_ANSWERS.includes(e.code))) return;
      setStepError(e instanceof MoveError ? e.message : 'Couldn’t reach kwant.');
    } finally {
      if (run === moveRun.current) setAsking((a) => ({ ...a, [what]: false }));
    }
  };

  const title =
    step === 4 ? `${space.name} runs on ${words.server} now` : step === 'stopped' ? 'The move stopped' : step === 3 ? `Moving ${space.name} to ${words.server}` : `Keep ${space.name} running`;
  const subtitle = step === 2 && preview ? `On ${words.server}, kwant ${preview.server.version}` : null;
  const at = step === 'stopped' ? 2 : step === 'loading' ? 0 : step - 1;

  return (
    <div className="kw-dialog fixed inset-0 z-50 flex items-end justify-center bg-scrim sm:items-center sm:p-4" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div
        ref={rootRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby="move-title"
        data-move-dialog
        data-move-step={String(step)}
        className="kw-move-in flex max-h-[calc(100vh-48px)] w-full flex-col overflow-hidden rounded-t-2xl bg-surface-overlay text-ink shadow-float outline-none ring-1 ring-inset ring-hairline sm:max-w-[600px] sm:rounded-[20px]"
      >
        <div className="flex items-center gap-3 px-6 pb-1 pt-5">
          <Server size={22} aria-hidden="true" className="shrink-0 text-accent-ink" />
          <div className="min-w-0 flex-1">
            <h2 id="move-title" className="text-title font-semibold text-ink">{title}</h2>
            {subtitle && <p className="text-meta text-muted">{subtitle}</p>}
          </div>
          {closable && (
            <button type="button" onClick={close} aria-label="Close" className="kw-button kw-button-quiet kw-button-icon">
              <X size={18} aria-hidden="true" />
            </button>
          )}
        </div>
        <Stepper at={at} failed={step === 'stopped'} />
        <div className="flex min-h-0 flex-col gap-4 overflow-y-auto px-6 pb-2 pt-3">
          {step === 'loading' && <p className="py-6 text-center text-meta text-muted">Getting ready…</p>}
          {step === 1 && (
            <StepServer
              space={space}
              servers={servers}
              pick={pick}
              setPick={(id) => {
                setPick(id);
                setPreview(null);
                setNewName('');
                setStepError(null);
                setLinkError(null);
              }}
              link={link}
              setLink={(v) => {
                setLink(v);
                setLinkError(null);
              }}
              linkError={linkError}
              busy={busy}
              problems={preview && preview.server.id === pick ? preview.problems : []}
              words={words}
              newName={newName}
              setNewName={setNewName}
              stepError={stepError}
            />
          )}
          {step === 2 && preview && <StepChanges preview={preview} kwants={kwants} routines={routines} words={words} />}
          {step === 3 && status && <StepMoving status={status} kwants={kwants} preview={preview} words={words} />}
          {step === 4 && <StepDone status={status} kwants={kwants} preview={preview} routines={routines} words={words} />}
          {step === 'stopped' && status && <StepStopped status={status} kwants={kwants} preview={preview} words={words} />}
          {step === 2 && preview && preview.running.length > 0 && (
            <div className="flex flex-wrap items-center gap-2 text-meta text-ink2" data-move-running>
              <span className="min-w-0 flex-1">
                {listNames(preview.running.map((r) => r.name))} {preview.running.length === 1 ? 'is' : 'are'} working. The move starts when the task ends.
              </span>
              <button type="button" className="kw-button kw-button-quiet kw-button-sm" disabled={busy} onClick={() => start(false)}>
                Move now
              </button>
            </div>
          )}
          {stepError && step !== 1 && (
            <p ref={showLine} role="alert" className="text-meta text-bad">
              {stepError}
            </p>
          )}
        </div>
        <div className="flex items-center gap-2 px-6 pb-5 pt-4">
          {step === 1 && (
            <>
              <button type="button" className="kw-button kw-button-quiet" onClick={close}>
                Cancel
              </button>
              <span className="flex-1" />
              <button
                type="button"
                className="kw-button kw-button-primary"
                aria-disabled={!canContinue(pick, link, blocking.length, busy) || undefined}
                onClick={() => canContinue(pick, link, blocking.length, busy) && onContinue()}
                data-move-continue
              >
                {busy && <Spinner />}
                Continue <ArrowRight size={16} aria-hidden="true" />
              </button>
            </>
          )}
          {step === 2 && (
            <>
              <button type="button" className="kw-button kw-button-quiet" onClick={() => setStep(1)}>
                <ArrowLeft size={16} aria-hidden="true" /> Back
              </button>
              <span className="flex-1" />
              <button type="button" className="kw-button kw-button-primary" aria-disabled={busy || undefined} onClick={() => !busy && start(true)} data-move-start>
                {busy && <Spinner />}
                Move {space.name}
              </button>
            </>
          )}
          {step === 3 && (
            <>
              {status?.state === 'waiting' && (
                <button type="button" className="kw-button kw-button-quiet" aria-disabled={asking.now || undefined} onClick={() => ask('now')} data-move-now>
                  {asking.now && <Spinner />}
                  Move now
                </button>
              )}
              <span className="flex-1" />
              {status?.state !== 'checking' && (
                <button type="button" className="kw-button kw-button-quiet kw-button-edge" aria-disabled={asking.stop || undefined} onClick={() => ask('stop')} data-move-stop>
                  {asking.stop && <Spinner />}
                  Stop and keep it here
                </button>
              )}
            </>
          )}
          {step === 4 && (
            <>
              <span className="flex-1" />
              <button type="button" className="kw-button kw-button-primary" onClick={() => (srv?.url ? openOutside(srv.url) : onClose())} data-move-open>
                Open on {words.server}
              </button>
            </>
          )}
          {step === 'stopped' && (
            <>
              <button type="button" className="kw-button kw-button-quiet" onClick={onClose}>
                Keep it on this Mac
              </button>
              <span className="flex-1" />
              <button type="button" className="kw-button kw-button-primary" aria-disabled={busy || undefined} onClick={() => !busy && start(true)} data-move-retry>
                <RefreshCw size={16} aria-hidden="true" /> Try again
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
};

export default MoveSpaceDialog;

const canContinue = (pick: string | null, link: string, blockers: number, busy: boolean) =>
  !busy && !!pick && (pick !== ADD || !!link.trim()) && blockers === 0;

const Spinner: React.FC<{ size?: number; className?: string }> = ({ size = 16, className = '' }) =>
  reduceMotion() ? (
    <span aria-hidden="true" className={`inline-block shrink-0 rounded-full border-2 border-current opacity-60 ${className}`} style={{ width: size, height: size }} />
  ) : (
    <LoaderCircle size={size} aria-hidden="true" className={`kw-move-spin shrink-0 ${className}`} />
  );

// ---- The stepper (kit .stepper) ----

const STEPS = ['Server', 'What changes', 'Moving', 'Done'];

const Stepper: React.FC<{ at: number; failed: boolean }> = ({ at, failed }) => (
  <ol className="kw-move-stepper px-6 py-1" aria-label="Steps">
    <span className="line" aria-hidden="true">
      <i style={{ width: `${(Math.min(at, 3) / 3) * 100}%` }} />
    </span>
    {STEPS.map((n, i) => {
      const cls = i < at || at === 3 ? 'done' : i === at ? (failed ? 'wait' : 'run') : '';
      return (
        <li key={n} className={`kw-move-stp ${cls}`} aria-current={i === at ? 'step' : undefined}>
          <span className="c">
            {cls === 'done' ? <Check size={14} aria-hidden="true" /> : cls === 'wait' ? <CircleAlert size={14} aria-hidden="true" /> : <span className="text-meta">{i + 1}</span>}
          </span>
          <span className="text-meta">{n}</span>
        </li>
      );
    })}
  </ol>
);

// ---- Step 1, Server ----

const StepServer: React.FC<{
  space: Space;
  servers: MoveServer[] | null;
  pick: string | null;
  setPick: (id: string) => void;
  link: string;
  setLink: (v: string) => void;
  linkError: { text: string; wrong: boolean } | null;
  busy: boolean;
  problems: MovePreview['problems'];
  words: { space: string; server: string };
  newName: string;
  setNewName: (v: string) => void;
  stepError: string | null;
}> = ({ space, servers, pick, setPick, link, setLink, linkError, busy, problems, words, newName, setNewName, stepError }) => {
  const linkRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (pick === ADD) linkRef.current?.focus();
  }, [pick]);
  const onKeys = (e: React.KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const ids = [...(servers ?? []).map((s) => s.id), ADD];
    const i = Math.max(0, ids.indexOf(pick ?? ADD));
    const next = ids[(i + (e.key === 'ArrowDown' ? 1 : ids.length - 1)) % ids.length];
    e.preventDefault();
    setPick(next);
    (e.currentTarget.querySelector(`[data-server-id="${next}"]`) as HTMLElement | null)?.focus();
  };
  const problemFor = (id: string) => (pick === id ? problems : []);
  return (
    <>
      <p className="text-ui text-muted">
        Pick the kwant server that should run {space.name}. It needs to stay on, like a VPS, Docker, Railway, Umbrel or a spare Mac at home.
      </p>
      <div role="radiogroup" aria-label="Server" className="flex flex-col gap-2" onKeyDown={onKeys}>
        {servers === null && <p className="text-meta text-muted">Looking for servers this Mac signed in to…</p>}
        {(servers ?? []).map((s) => {
          const on = pick === s.id;
          const probs = problemFor(s.id);
          return (
            <div key={s.id} className="flex flex-col gap-1.5">
              <button
                type="button"
                role="radio"
                aria-checked={on}
                tabIndex={on ? 0 : -1}
                data-server-id={s.id}
                data-checking={on && busy ? '' : undefined}
                className="kw-move-opt"
                onClick={() => setPick(s.id)}
              >
                <span className="kw-move-radio" aria-hidden="true" />
                <Server size={18} aria-hidden="true" className="shrink-0 text-muted" />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="truncate text-ui font-medium">{serverName(s)}</span>
                  <span className="truncate text-meta text-muted">{serverLine(s)}</span>
                </span>
              </button>
              {probs.map((p) => (
                <p key={p.code} role="alert" className="pl-[26px] text-meta text-bad" data-move-problem={p.code}>
                  {problemCopy(p, words)}
                </p>
              ))}
              {on && probs.some(fixableHere) && <NameField space={space} server={words.server} value={newName} onChange={setNewName} />}
            </div>
          );
        })}
        <div
          className={`kw-move-opt flex-col !items-stretch gap-2.5 ${pick === ADD ? 'p-3' : ''}`}
          aria-checked={pick === ADD}
          role="presentation"
          data-checking={pick === ADD && busy ? '' : undefined}
        >
          <button
            type="button"
            role="radio"
            aria-checked={pick === ADD}
            tabIndex={pick === ADD ? 0 : -1}
            data-server-id={ADD}
            className="flex items-center gap-2.5 rounded-md text-left focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400"
            onClick={() => setPick(ADD)}
          >
            <span className="kw-move-radio" aria-hidden="true" />
            <Plus size={18} aria-hidden="true" className="shrink-0 text-accent-ink" />
            <span className="text-ui font-medium">Add a server</span>
          </button>
          {pick === ADD && (
            <div className="ml-[26px] flex flex-col gap-2">
              <label htmlFor="move-link" className="text-meta font-semibold text-ink">
                Paste the one-time sign-in link
              </label>
              <input
                id="move-link"
                ref={linkRef}
                type="url"
                inputMode="url"
                autoComplete="off"
                spellCheck={false}
                value={link}
                onChange={(e) => setLink(e.target.value)}
                placeholder="https://your-server/#kwnt_token=…"
                aria-invalid={linkError?.wrong || undefined}
                aria-describedby={linkError ? 'move-link-error' : 'move-link-hint'}
                className={`h-10 w-full rounded-lg bg-panel text-ui text-ink placeholder:text-muted ${linkError?.wrong ? 'border border-bad px-[11px]' : 'px-3 ring-1 ring-inset ring-control-edge focus:outline-none focus:ring-2 focus:ring-sky-400'}`}
              />
              {linkError && (
                <p id="move-link-error" role="alert" className="text-meta text-bad" data-move-link-error>
                  <WithCode text={linkError.text} />
                </p>
              )}
              {!linkError && (
                <p id="move-link-hint" className="text-meta text-muted">
                  Your server printed it, with a QR code, when it started. Lost it? On the server, run{' '}
                  <code className="whitespace-nowrap rounded bg-sunken px-1.5 py-0.5 font-mono text-meta text-ink2">kwnt signin-link</code> (Docker:{' '}
                  <code className="whitespace-nowrap rounded bg-sunken px-1.5 py-0.5 font-mono text-meta text-ink2">docker compose exec kwnt kwnt signin-link</code>).
                </p>
              )}
            </div>
          )}
        </div>
      </div>
      {stepError && (
        <p role="alert" className="text-meta text-bad">
          {stepError}
        </p>
      )}
      <div className="flex items-start gap-2.5 rounded-lg bg-sunken px-3 py-2.5 text-meta text-ink2">
        <BookOpen size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-accent-ink" />
        <span>
          No server yet?{' '}
          <a href={SELF_HOST_GUIDE_URL} target="_blank" rel="noopener noreferrer" className="kw-focus rounded font-semibold text-accent-ink hover:underline">
            Set one up
          </a>
          . It takes about 10 minutes and is free on a machine you already have.
        </span>
      </div>
    </>
  );
};

const NameField: React.FC<{ space: Space; server: string; value: string; onChange: (v: string) => void }> = ({ space, server, value, onChange }) => (
  <div className="ml-[26px] flex flex-col gap-1.5">
    <label htmlFor="move-name" className="text-meta font-semibold text-ink">
      Or give it another name on {server}
    </label>
    <input
      id="move-name"
      value={value}
      onChange={(e) => onChange(e.target.value)}
      placeholder={`${space.name} (Mac)`}
      maxLength={60}
      className="h-10 w-full rounded-lg bg-panel px-3 text-ui text-ink ring-1 ring-inset ring-control-edge placeholder:text-muted focus:outline-none focus:ring-2 focus:ring-sky-400"
    />
  </div>
);

// ---- Step 2, What changes ----

const Crew: React.FC<{ kwants: Kwant[]; size: number; max: number; mood?: 'working' | 'idle'; total?: number }> = ({ kwants, size, max, mood, total }) => {
  const shown = kwants.slice(0, max);
  const more = Math.max(0, (total ?? kwants.length) - shown.length);
  return (
    <span className="flex shrink-0 items-center gap-1.5" data-move-crew>
      {shown.map((k) => (
        <ModernAvatar key={k.id} role={k.avatar_sprite} name={k.name} size={size} mood={mood} modelBadge={false} />
      ))}
      {more > 0 && <span className="text-meta font-medium text-muted">+{more}</span>}
    </span>
  );
};

const Row: React.FC<{ icon?: React.ReactNode; title: React.ReactNode; meta?: React.ReactNode; right?: React.ReactNode; lead?: React.ReactNode }> = ({ icon, title, meta, right, lead }) => (
  <div className="flex min-h-[44px] items-center gap-3 rounded-lg bg-raised px-3 py-2">
    {lead}
    {icon}
    <span className="flex min-w-0 flex-1 flex-col">
      <span className="text-ui font-medium text-ink">{title}</span>
      {meta && <span className="text-meta text-muted">{meta}</span>}
    </span>
    {right && <span className="shrink-0 text-meta text-muted">{right}</span>}
  </div>
);

const Group: React.FC<{ icon: React.ReactNode; head: React.ReactNode; children: React.ReactNode }> = ({ icon, head, children }) => (
  <section className="flex flex-col gap-0.5">
    <h3 className="flex items-center gap-2 pb-1.5 pt-0.5 text-ui font-semibold text-ink">
      {icon}
      {head}
    </h3>
    {children}
  </section>
);

const StepChanges: React.FC<{ preview: MovePreview; kwants: Kwant[]; routines: Routine[]; words: { space: string; server: string } }> = ({ preview, kwants, routines, words }) => {
  const c = preview.header.counts;
  const lb = preview.header.left_behind;
  const next = nextRoutine(routines);
  const stays = lb.tables.llm_profiles > 0 || lb.folders.length > 0;
  const keyNames = lb.keys.map((k) => k.name);
  return (
    <>
      <Group icon={<CircleCheck size={16} aria-hidden="true" className="text-ok" />} head={`Moves to ${words.server}`}>
        <Row
          lead={<Crew kwants={kwants} size={24} max={5} total={c.bots} />}
          title={`${c.bots} ${c.bots === 1 ? 'bot' : 'bots'}, their chats and memory`}
          right={`${c.messages.toLocaleString('en-US')} ${c.messages === 1 ? 'message' : 'messages'}`}
        />
        <Row
          icon={<CalendarClock size={18} aria-hidden="true" className="shrink-0 text-muted" />}
          title={`${c.routines} ${c.routines === 1 ? 'routine' : 'routines'}`}
          meta={next?.next_run_at ? `Next: ${next.name}, ${whenLine(next.next_run_at)} your time` : null}
        />
        <Row icon={<Folder size={18} aria-hidden="true" className="shrink-0 text-muted" />} title="Skills, channels and the space's files" right={sizeLine(c.file_bytes)} />
      </Group>
      {keyNames.length > 0 && (
        <Group icon={<KeyRound size={16} aria-hidden="true" className="text-accent-ink" />} head={`${keyNames.length} saved ${keyNames.length === 1 ? 'key' : 'keys'}: ${listNames(keyNames)}`}>
          <p className="text-meta text-muted" data-move-keys>
            You'll enter {keyNames.length === 1 ? 'it' : 'them'} again on {words.server} after the move. The last step lists {keyNames.length === 1 ? 'it' : 'them'}.
          </p>
        </Group>
      )}
      {stays && (
        <Group icon={<Laptop size={16} aria-hidden="true" className="text-muted" />} head="Stays on this Mac">
          {lb.tables.llm_profiles > 0 && (
            <Row
              icon={<Cpu size={18} aria-hidden="true" className="shrink-0 text-muted" />}
              title={lb.folders.length > 0 ? 'AI accounts signed in on this Mac' : 'Engines signed in only on this Mac and folders on this Mac stay here.'}
              meta={`Sign in once on ${words.server} after the move.`}
            />
          )}
          {lb.folders.map((f) => (
            <Row
              key={f.path}
              icon={<FolderLock size={18} aria-hidden="true" className="shrink-0 text-muted" />}
              title={<span className="font-mono text-ui">{f.path}</span>}
              meta={`${f.why ? `${f.why.charAt(0).toUpperCase()}${f.why.slice(1)}. ` : ''}Bots on ${words.server} can't open it.`}
            />
          ))}
        </Group>
      )}
      <div className="flex items-start gap-2.5 rounded-lg bg-sunken px-3 py-2.5 text-meta text-ink2">
        <Globe size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-muted" />
        <span>Some sites block server addresses, like Reddit and some shops. If one turns a bot away, the bot says so in the chat.</span>
      </div>
      <p className="text-meta text-muted">This Mac keeps a paused copy, so nothing runs twice.</p>
    </>
  );
};

// ---- Step 3, Moving, and screen 10 ----

const markIcon = (m: ChecklistRow['mark']) =>
  m === 'done' ? (
    <Check size={16} aria-hidden="true" className="shrink-0 text-ok" />
  ) : m === 'working' ? (
    <Spinner className="text-working" />
  ) : m === 'failed' ? (
    <CircleAlert size={16} aria-hidden="true" className="shrink-0 text-warn" />
  ) : (
    <CircleDashed size={16} aria-hidden="true" className="shrink-0 text-muted" />
  );

const MARK_WORDS: Record<ChecklistRow['mark'], string> = { done: 'done', working: 'in progress', waiting: 'not started', failed: 'stopped' };

const Checklist: React.FC<{ rows: ChecklistRow[] }> = ({ rows }) => (
  <ul className="flex flex-col" role="list" data-move-checklist>
    {rows.map((r) => (
      <li key={r.key} className="flex min-h-[36px] items-start gap-3 py-1.5" data-mark={r.mark}>
        <span className="mt-0.5">{markIcon(r.mark)}</span>
        <span className="flex min-w-0 flex-1 flex-col">
          <span className={`text-ui ${r.mark === 'waiting' ? 'text-muted' : 'font-medium text-ink'}`}>
            {r.label}
            <span className="sr-only">, {MARK_WORDS[r.mark]}</span>
          </span>
          {r.meta && <span className="text-meta text-muted">{r.meta}</span>}
          {r.progress !== undefined && r.mark === 'working' && (
            <span
              role="progressbar"
              aria-label="Files"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(r.progress * 100)}
              className="kw-move-bar mt-1.5 block h-1.5 w-full overflow-hidden rounded-full bg-sunken"
            >
              <i className="block h-full rounded-full bg-working" style={{ width: `${Math.round(r.progress * 100)}%` }} />
            </span>
          )}
        </span>
      </li>
    ))}
  </ul>
);

const MovingHead: React.FC<{ crew: Kwant[]; mood: 'working' | 'idle'; muted: boolean }> = ({ crew, mood, muted }) => (
  <div className="flex items-center justify-center gap-4 py-1.5" data-move-head>
    <Crew kwants={crew} size={32} max={3} mood={mood} total={crew.length} />
    <ArrowRight size={20} aria-hidden="true" className={muted ? 'text-muted' : 'text-accent-ink'} />
    <PixelServer size={48} className={muted ? 'text-muted' : 'text-accent-ink'} />
  </div>
);

/** The bots the move waits for right now, else the ones busy at the preview, else the first three. */
const workingCrew = (kwants: Kwant[], preview: MovePreview | null, waitingFor: MoveStatus['waiting_for']) => {
  const ids = new Set((waitingFor.length ? waitingFor : preview?.running ?? []).map((b) => b.kwant_id));
  const busy = kwants.filter((k) => ids.has(k.id));
  return busy.length ? busy : kwants.slice(0, 3);
};

const StepMoving: React.FC<{ status: MoveStatus; kwants: Kwant[]; preview: MovePreview | null; words: { space: string; server: string } }> = ({ status, kwants, preview, words }) => {
  const rows = checklist(status, { ...words, keys: preview?.header.left_behind.keys.length ?? 0 });
  const left = timeLeft(status);
  return (
    <>
      <MovingHead crew={workingCrew(kwants, preview, status.waiting_for)} mood="working" muted={false} />
      <Checklist rows={rows} />
      <p className="text-meta text-muted" aria-live="polite">
        {left ? `${left} ` : ''}Keep this Mac awake until it's done. Your other spaces work as usual.
      </p>
    </>
  );
};

const StepStopped: React.FC<{ status: MoveStatus; kwants: Kwant[]; preview: MovePreview | null; words: { space: string; server: string } }> = ({ status, kwants, preview, words }) => {
  const rows = checklist(status, { ...words, keys: preview?.header.left_behind.keys.length ?? 0 });
  const done = rows.filter((r) => r.mark === 'done');
  const why = failureCopy(status, words);
  const failedRow: ChecklistRow = { key: rows.find((r) => r.mark === 'failed')?.key ?? 'files', label: why.title, meta: why.meta, mark: 'failed' };
  return (
    <>
      <MovingHead crew={workingCrew(kwants, preview, [])} mood="idle" muted />
      <Checklist rows={[...done, failedRow]} />
      <div className="flex items-start gap-2.5 rounded-lg bg-sunken px-3 py-2.5 text-meta text-ink2" role="status">
        <ShieldCheck size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-ok" />
        <span>
          Nothing was lost. {words.space} is still on this Mac and running again. The half copy on {words.server} was removed.
        </span>
      </div>
    </>
  );
};

// ---- Step 4, Done ----

const StepDone: React.FC<{
  status: MoveStatus | null;
  kwants: Kwant[];
  preview: MovePreview | null;
  routines: Routine[];
  words: { space: string; server: string };
}> = ({ status, kwants, preview, routines, words }) => {
  const earned = earnedChecked(status);
  const next = nextRoutine(routines);
  const todo = leftToDo(preview, words.server);
  const crewTotal = status?.counts?.bots ?? preview?.header.counts.bots ?? kwants.length;
  return (
    <>
      <div className="relative flex flex-col gap-2.5 rounded-2xl border border-hairline bg-surface-raised p-4 shadow-card" data-move-done-card>
        {earned && (
          <span className="kws-stamp absolute -top-2 right-3.5 inline-flex" data-move-checked>
            <Sticker tone="holo" tilt={-3} icon={<ShieldCheck size={12} aria-hidden="true" />}>
              Checked
            </Sticker>
          </span>
        )}
        <Crew kwants={kwants} size={32} max={7} mood="idle" total={crewTotal} />
        <p className="text-ui text-ink">{keepsWorkingLine(words)}</p>
        {earned && status?.counts && <p className="text-meta text-muted">{checkedLine(status.counts, words.server)}</p>}
      </div>
      {next?.next_run_at && (
        <div className="flex items-center gap-2.5 border-b border-hairline py-2 text-ui">
          <CalendarClock size={16} aria-hidden="true" className="shrink-0 text-muted" />
          <span className="flex-1 text-ink">Next run</span>
          <span className="text-meta text-muted">
            {next.name}, {whenLine(next.next_run_at)}
          </span>
        </div>
      )}
      {todo.length > 0 && (
        <Group icon={null} head={todo.length === 1 ? 'One thing left' : 'Left to do'}>
          {todo.map((t) => (
            <Row
              key={t.key}
              icon={t.key === 'engines' ? <Cpu size={18} aria-hidden="true" className="shrink-0 text-muted" /> : <KeyRound size={18} aria-hidden="true" className="shrink-0 text-muted" />}
              title={t.title}
              meta={t.meta}
            />
          ))}
        </Group>
      )}
    </>
  );
};
