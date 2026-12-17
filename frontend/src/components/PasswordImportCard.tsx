// "Import from a browser" in the Logins panel (cb7, Mira's design.md). The person picks the CSV file
// their browser exported; it is read and parsed on this page (passwordImport.ts), the preview shows
// sites and usernames only, and Import sends the new logins in one person-only call. The file's text
// is never kept: only the parsed plan lives in this component's state, and Cancel, Close, Esc, Done,
// "Choose another" and unmounting drop it. Nothing here logs or touches Web Storage.

import React, { useEffect, useId, useRef, useState } from 'react';
import { AlertTriangle, ChevronDown, CircleSlash, CopyCheck, FileText, FileUp, Import, Info, KeyRound, Loader2, Lock, LockOpen, Trash2, X } from 'lucide-react';
import { playSfx } from '../audio/chiptune';
import { PROBLEM_TEXT, PasswordsError, originLabel, passwordsApi } from '../savedPasswords';
import {
  IMPORT_MAX,
  IMPORT_PROBLEM_TEXT,
  ImportFileError,
  ImportOutcome,
  ImportPlan,
  ImportProblem,
  UNUSABLE_TEXT,
  importLogins,
  planImport,
  readExportFile,
} from '../passwordImport';

// ---------------------------------------------------------------- kit pixel glyphs (own art, currentColor)

const PX = {
  key: ['.###.....', '#...#....', '#.#.#####', '#...#..##', '.###...#.'],
  file: ['#####..', '#...##.', '#...###', '#.....#', '#.###.#', '#.....#', '#.###.#', '#.....#', '#######'],
  tray: ['#.......#', '#.......#', '#.......#', '###...###', '#.#####.#', '#.......#', '#########'],
  check: ['.......##', '......##.', '#....##..', '##..##...', '.####....', '..##.....'],
} as const;

export const PixelGlyph: React.FC<{ name: keyof typeof PX; size: number; className?: string }> = ({ name, size, className }) => {
  const rows = PX[name];
  const w = Math.max(...rows.map((r) => r.length));
  const rects: React.ReactNode[] = [];
  rows.forEach((row, y) => {
    for (const m of row.matchAll(/#+/g)) rects.push(<rect key={`${y}-${m.index}`} x={m.index} y={y} width={m[0].length} height={1} />);
  });
  return (
    <svg width={size} height={size} viewBox={`0 0 ${w} ${rows.length}`} shapeRendering="crispEdges" fill="currentColor" aria-hidden="true" className={className}>
      {rects}
    </svg>
  );
};

// ---------------------------------------------------------------- helpers

const nf = new Intl.NumberFormat();
const num = (n: number) => nf.format(n);
const logins = (n: number) => `${num(n)} ${n === 1 ? 'login' : 'logins'}`;
const FORMAT_NAME = { chrome: 'Chrome format', firefox: 'Firefox format', safari: 'Safari format' } as const;

const btnGhost = 'inline-flex items-center justify-center gap-1.5 h-7 max-sm:h-11 max-sm:flex-1 px-2.5 rounded-md text-meta font-medium bg-zinc-800 hover:bg-zinc-700 text-zinc-300 disabled:opacity-50';
const btnPrimary = 'inline-flex items-center justify-center gap-1.5 h-7 max-sm:h-11 max-sm:flex-1 px-3 rounded-md text-meta font-semibold bg-sky-500 hover:bg-sky-400 text-zinc-950 disabled:opacity-50';
const btnLink = 'text-meta text-sky-400 font-medium hover:text-sky-300 max-sm:min-h-11 shrink-0';
const summary = 'flex items-center gap-1.5 cursor-pointer list-none select-none max-sm:min-h-11 text-meta [&::-webkit-details-marker]:hidden';
const chevron = 'ml-auto text-zinc-400 transition-transform duration-[140ms] motion-reduce:transition-none group-open:rotate-180';

type Stage = 'pick' | 'preview' | 'importing' | 'result';
/** `maybeAdded`: the call may have saved some logins before it failed (a dropped connection, a 5xx). */
type SendError = { kind: 'locked' | 'error'; message: string; maybeAdded?: boolean };

/** A full sentence: capital first letter, ends in . ! or ?. */
const sentence = (raw: string) => {
  const t = raw.trim();
  if (!t) return t;
  const cap = t[0].toUpperCase() + t.slice(1);
  return /[.!?]$/.test(cap) ? cap : `${cap}.`;
};

/** What failed, in the server's own sentence when it sent one; never the list's load text or a raw fetch error. */
export function sendErrorText(cause: unknown): string {
  if (cause instanceof PasswordsError && cause.message && !(cause.problem === 'error' && cause.message === PROBLEM_TEXT.error)) return sentence(cause.message);
  return 'The server didn’t answer.';
}

/** The server's reason for a login that didn't save, as a sentence the person can act on. */
const WHY_TEXT: Record<string, string> = {
  'no password': 'No password',
  'not an http(s) address': 'No web address',
  'the password vault is locked': 'Bitwarden is locked. Unlock it and import again.',
  'Bitwarden refused it': 'Bitwarden didn’t accept it. Add it by hand.',
  'couldn’t be saved': 'Couldn’t save it. Import again, or add it by hand.',
  "couldn't be saved": 'Couldn’t save it. Import again, or add it by hand.',
};
export const whyText = (why: string) => WHY_TEXT[why.trim()] ?? sentence(why);

export interface PasswordImportCardProps {
  sandboxId: string;
  /** What's saved already (origin + username), so the preview can say what will be skipped. */
  saved: ReadonlyArray<{ origin: string; username: string }>;
  bitwarden: boolean;
  /** Bitwarden's lock state: when it turns unlocked after a "locked" answer, the preview offers Import again. */
  locked?: boolean;
  /** Closed: `imported` when anything was added, so the list reloads. */
  onClose: (imported: boolean) => void;
  /** Opens the panel's Bitwarden unlock dialog. */
  onUnlock?: () => void;
  /** While the one import call runs: the panel greys the store bar. */
  onBusy?: (busy: boolean) => void;
  /** Tests start in a stage. */
  initial?: {
    stage?: Stage;
    fileName?: string;
    plan?: ImportPlan;
    pickError?: ImportProblem;
    sendError?: SendError;
    outcome?: ImportOutcome;
    dragOver?: boolean;
  };
  /** Tests swap the call. */
  send?: (sandboxId: string, batch: { origin: string; username: string; password: string }[]) => Promise<unknown>;
}

/** The card that replaces the search row, the list and the footer while an import is open. */
export const PasswordImportCard: React.FC<PasswordImportCardProps> = ({ sandboxId, saved, bitwarden, locked, onClose, onUnlock, onBusy, initial = {}, send = passwordsApi.importBatch }) => {
  const [stage, setStage] = useState<Stage>(initial.stage ?? 'pick');
  const [fileName, setFileName] = useState(initial.fileName ?? '');
  const [plan, setPlan] = useState<ImportPlan | null>(initial.plan ?? null);
  const [pickError, setPickError] = useState<ImportProblem | null>(initial.pickError ?? null);
  const [sendError, setSendError] = useState<SendError | null>(initial.sendError ?? null);
  const [outcome, setOutcome] = useState<ImportOutcome | null>(initial.outcome ?? null);
  const [reading, setReading] = useState(false);
  const [dragOver, setDragOver] = useState(initial.dragOver ?? false);
  const [progress, setProgress] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const chooseRef = useRef<HTMLButtonElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const doneRef = useRef<HTMLButtonElement>(null);
  const headingId = useId();
  const busy = stage === 'importing';
  const added = useRef(false);

  useEffect(() => {
    if (locked === false) setSendError((e) => (e?.kind === 'locked' ? null : e));
  }, [locked]);
  // Unmounting drops the plan with the component; say we're not busy any more.
  useEffect(() => () => onBusy?.(false), [onBusy]);
  useEffect(() => {
    if (stage === 'pick') chooseRef.current?.focus();
    else if (stage === 'preview') headingRef.current?.focus();
    else if (stage === 'result') doneRef.current?.focus();
  }, [stage]);

  const reset = () => {
    setPlan(null);
    setOutcome(null);
    setSendError(null);
    setFileName('');
    setStage('pick');
  };
  const close = () => {
    if (busy) return;
    setPlan(null);
    setOutcome(null);
    onClose(added.current);
  };

  const readFile = async (file: File | undefined | null) => {
    if (!file) return;
    setPickError(null);
    const slow = setTimeout(() => setReading(true), 150);
    try {
      // The text lives only in this call: it's parsed and dropped here.
      const next = planImport(await readExportFile(file), saved);
      setFileName(file.name);
      setPlan(next);
      setSendError(null);
      setStage('preview');
    } catch (e) {
      setPickError(e instanceof ImportFileError ? e.problem : 'unreadable');
    } finally {
      clearTimeout(slow);
      setReading(false);
      if (inputRef.current) inputRef.current.value = '';
    }
  };

  const toSend = plan ? plan.toAdd.slice(0, IMPORT_MAX) : [];
  const doImport = async () => {
    if (!plan || !toSend.length) return;
    setStage('importing');
    setSendError(null);
    setProgress(0);
    onBusy?.(true);
    const out = await importLogins(sandboxId, toSend, send, (done) => setProgress(done));
    onBusy?.(false);
    if (out.error && out.notSent === toSend.length) {
      // No call came back. A refusal the server explained (4xx) saved nothing; anything else may have
      // saved part of the batch before it broke. Trying again is safe either way: saved ones are skipped.
      const cause = out.cause;
      const locked = cause instanceof PasswordsError && cause.problem === 'locked';
      const refused = cause instanceof PasswordsError && cause.status >= 400 && cause.status < 500;
      setSendError({ kind: locked ? 'locked' : 'error', message: sendErrorText(cause), maybeAdded: !locked && !refused });
      setStage('preview');
      return;
    }
    // Done with the passwords: only counts and sites stay for the result.
    setPlan((p) => p && { ...p, toAdd: [] });
    if (out.added > 0) {
      added.current = true;
      playSfx('coin');
    }
    setOutcome(out);
    setStage('result');
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape' && !busy) {
      e.stopPropagation();
      close();
    }
  };

  return (
    <section
      aria-labelledby={headingId}
      aria-busy={busy || undefined}
      onKeyDown={onKeyDown}
      data-password-import={stage}
      className="flex-1 min-h-0 flex flex-col bg-zinc-900/90 border border-sky-500/30 rounded-xl text-meta kws-strip"
    >
      <div className="flex items-center gap-1.5 px-3 pt-2.5">
        <Import size={12} className="text-sky-400" aria-hidden="true" />
        <h3 ref={headingRef} id={headingId} tabIndex={-1} className="flex-1 text-meta font-semibold text-sky-400 focus:outline-none">
          Import from a browser
        </h3>
        <button type="button" onClick={close} disabled={busy} aria-label="Close import" className="inline-flex items-center justify-center w-7 h-7 max-sm:w-11 max-sm:h-11 rounded-md text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 disabled:opacity-50">
          <X size={14} aria-hidden="true" />
        </button>
      </div>

      <div className={`flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-3 [&>*]:shrink-0 ${busy ? 'opacity-60' : ''}`}>
        {stage === 'pick' && (
          <PickStep
            pickError={pickError}
            reading={reading}
            dragOver={dragOver}
            chooseRef={chooseRef}
            onChoose={() => inputRef.current?.click()}
            onDrag={setDragOver}
            onFile={readFile}
          />
        )}
        {(stage === 'preview' || stage === 'importing') && plan && (
          <PreviewStep plan={plan} fileName={fileName} sendError={sendError} onChooseAnother={reset} />
        )}
        {stage === 'result' && outcome && plan && <ResultStep plan={plan} outcome={outcome} fileName={fileName} bitwarden={bitwarden} />}
      </div>

      <input ref={inputRef} type="file" accept=".csv,text/csv" className="hidden" tabIndex={-1} aria-hidden="true" onChange={(e) => readFile(e.target.files?.[0])} />

      <div className="border-t border-hairline-strong px-3 py-2.5 flex items-center justify-end gap-1.5">
        {stage === 'pick' && (
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
        )}
        {stage === 'preview' && plan && (
          <PreviewActions
            plan={plan}
            count={toSend.length}
            sendError={sendError}
            onCancel={close}
            onImport={doImport}
            onChooseAnother={reset}
            onUnlock={onUnlock}
          />
        )}
        {stage === 'importing' && (
          <>
            <p role="status" className="mr-auto flex items-center gap-1.5 text-zinc-300 max-sm:hidden">
              <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />{' '}
              {progress > 0 ? `Adding ${num(progress)} of ${logins(toSend.length)}…` : `Adding ${logins(toSend.length)}…`}
            </p>
            <button type="button" disabled className={btnGhost}>
              Cancel
            </button>
            <button type="button" disabled className={btnPrimary}>
              <Loader2 size={14} className="sm:hidden animate-spin motion-reduce:animate-none" aria-hidden="true" />
              <span className="max-sm:hidden">Importing…</span>
              <span className="sm:hidden">Importing {num(toSend.length)}…</span>
            </button>
          </>
        )}
        {stage === 'result' && (
          <button ref={doneRef} type="button" onClick={close} className={btnPrimary}>
            Done
          </button>
        )}
      </div>
    </section>
  );
};

// ---------------------------------------------------------------- 2. choose the file

const PickStep: React.FC<{
  pickError: ImportProblem | null;
  reading: boolean;
  dragOver: boolean;
  chooseRef: React.RefObject<HTMLButtonElement | null>;
  onChoose: () => void;
  onDrag: (over: boolean) => void;
  onFile: (f: File | undefined) => void;
}> = ({ pickError, reading, dragOver, chooseRef, onChoose, onDrag, onFile }) => (
  <>
    {pickError ? (
      <PickError problem={pickError} />
    ) : (
      <p className="text-meta text-zinc-300 leading-[18px]">
        Export your passwords from the browser as a CSV file, then choose it here. The file is read on this page and never uploaded. Only the logins you import are saved.
      </p>
    )}
    <div
      data-drop-zone={dragOver ? 'over' : undefined}
      onDragOver={(e) => {
        e.preventDefault();
        onDrag(true);
      }}
      onDragLeave={() => onDrag(false)}
      onDrop={(e) => {
        e.preventDefault();
        onDrag(false);
        onFile(e.dataTransfer.files?.[0]);
      }}
      className={`border-[1.5px] border-dashed rounded-[10px] px-3 py-4 flex flex-col items-center gap-2.5 transition-colors ${
        dragOver ? 'border-sky-500 bg-sky-500/[.06]' : 'border-zinc-700'
      }`}
    >
      <PixelGlyph name="file" size={28} className="text-sky-400" />
      <button ref={chooseRef} type="button" onClick={onChoose} disabled={reading} className={`${btnPrimary} max-sm:flex-none`}>
        {reading ? <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <FileUp size={14} aria-hidden="true" />}
        {reading ? 'Reading…' : pickError ? 'Choose another file' : 'Choose the export file'}
      </button>
      <span className="text-zinc-400 max-sm:hidden">{dragOver ? 'Drop it to read it' : 'or drop it here'}</span>
    </div>
    {!pickError && <p className="text-zinc-400">Reads exports from Chrome, Edge, Brave, Opera, Vivaldi, Firefox and Safari.</p>}
    <p className="text-zinc-400 sm:hidden">The export is made on the computer where the browser is, so importing there is easiest.</p>
    <details open={!pickError} className="group">
      <summary className={`${summary} text-sky-400 font-medium`}>
        How do I export them?
        <ChevronDown size={14} className={chevron} aria-hidden="true" />
      </summary>
      <ol className="mt-2 space-y-1.5 list-decimal pl-5 text-zinc-300 leading-[18px]">
        <li>
          <b className="text-zinc-100">Chrome, Edge, Brave, Opera, Vivaldi:</b> open the browser’s password manager, then its settings, and choose <b className="text-zinc-100">Export passwords</b>.
        </li>
        <li>
          <b className="text-zinc-100">Firefox:</b> open <b className="text-zinc-100">Passwords</b> from the menu, then the three-dot menu, and choose <b className="text-zinc-100">Export passwords</b>.
        </li>
        <li>
          <b className="text-zinc-100">Safari or the Passwords app on a Mac:</b> choose <b className="text-zinc-100">File</b>, then <b className="text-zinc-100">Export</b>, then <b className="text-zinc-100">Passwords</b>.
        </li>
      </ol>
    </details>
  </>
);

const PickError: React.FC<{ problem: ImportProblem }> = ({ problem }) => {
  const [lead, rest] = IMPORT_PROBLEM_TEXT[problem];
  if (problem === 'empty') {
    return (
      <div role="alert" data-import-problem={problem} className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-2.5 flex gap-2">
        <PixelGlyph name="tray" size={18} className="text-sky-400 shrink-0 mt-px" />
        <p className="text-zinc-300 leading-[18px]">
          <b className="text-zinc-100">{lead}</b> {rest}
        </p>
      </div>
    );
  }
  return (
    <div role="alert" data-import-problem={problem} className="rounded-lg border border-bad/30 bg-bad/[.06] p-2.5 flex gap-2">
      <AlertTriangle size={14} className="text-bad shrink-0 mt-0.5" aria-hidden="true" />
      <div className="min-w-0 space-y-1.5">
        <p className="text-zinc-300 leading-[18px]">
          <b className="text-zinc-100">{lead}</b> {rest}
        </p>
        {problem === 'unknown-format' && (
          <details className="group">
            <summary className={`${summary} text-zinc-300 font-medium`}>
              Headers that work
              <ChevronDown size={14} className={`${chevron} ml-1`} aria-hidden="true" />
            </summary>
            <ul className="mt-1.5 space-y-0.5 font-mono text-zinc-400 break-all">
              <li>name,url,username,password</li>
              <li>"url","username","password",…</li>
              <li>Title,URL,Username,Password,…</li>
            </ul>
          </details>
        )}
      </div>
    </div>
  );
};

// ---------------------------------------------------------------- 4. preview

const Chip: React.FC<{ n: number; tone: 'warn' | 'neutral' | 'sky' }> = ({ n, tone }) => (
  <span
    className={`inline-flex items-center rounded-full px-1.5 h-[18px] text-meta font-semibold ${
      tone === 'warn' ? 'bg-warn-soft text-warn' : tone === 'sky' ? 'bg-sky-500/15 text-sky-400' : 'bg-zinc-800 text-zinc-300'
    }`}
  >
    {num(n)}
  </span>
);

const NoUser: React.FC = () => <span className="font-sans">No username</span>;

const RowsWhy: React.FC<{ label: string; rows: { site: string; username: string; why: string }[] }> = ({ label, rows }) => (
  <ul aria-label={label} className="mt-2 rounded-lg border border-zinc-800 divide-y divide-hairline">
    {rows.map((r, i) => (
      <li key={i} className="px-2 py-1.5">
        <div className="flex gap-2 min-w-0">
          <span className="text-zinc-100 font-medium truncate max-w-[55%]">{r.site || 'No web address'}</span>
          <span className="ml-auto font-mono text-zinc-400 truncate text-right">{r.username || <NoUser />}</span>
        </div>
        <span className="text-zinc-400">{r.why}</span>
      </li>
    ))}
  </ul>
);

const PreviewStep: React.FC<{ plan: ImportPlan; fileName: string; sendError: SendError | null; onChooseAnother: () => void }> = ({ plan, fileName, sendError, onChooseAnother }) => {
  const add = plan.toAdd.length;
  const already = plan.duplicates.length;
  const cant = plan.unusable.length;
  const tilesLabel = `${num(add)} to add, ${num(already)} already saved, ${num(cant)} can’t use`;
  const over = add - IMPORT_MAX;
  return (
    <>
      <div className="rounded-lg bg-zinc-950/70 border border-zinc-800/60 p-2 flex items-center gap-2">
        <FileText size={16} className="text-zinc-400 shrink-0" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <p className="font-mono text-zinc-100 truncate">{fileName}</p>
          <p className="text-zinc-400">
            {FORMAT_NAME[plan.format]}, {num(plan.rows)} {plan.rows === 1 ? 'row' : 'rows'}
          </p>
        </div>
        <button type="button" onClick={onChooseAnother} className={btnLink}>
          Choose another
        </button>
      </div>

      <div role="group" aria-label={tilesLabel} className="grid grid-cols-3 gap-1.5">
        <Tile n={add} label="to add" tone="sky" />
        <Tile n={already} label="already saved" />
        <Tile n={cant} label="can’t use" tone={cant > 0 ? 'warn' : undefined} />
      </div>
      <p className="sr-only" aria-live="polite">
        {tilesLabel}
      </p>

      {sendError ? (
        <div role="alert" data-import-send-error={sendError.kind} className="rounded-lg border border-bad/30 bg-bad/[.06] p-2.5 flex gap-2">
          {sendError.kind === 'locked' ? <Lock size={14} className="text-bad shrink-0 mt-0.5" aria-hidden="true" /> : <AlertTriangle size={14} className="text-bad shrink-0 mt-0.5" aria-hidden="true" />}
          <p className="text-zinc-300 leading-[18px]">
            {sendError.kind === 'locked' ? (
              <>
                <b className="text-zinc-100">Bitwarden is locked.</b> Unlock it, then the import carries on from here. Nothing was added yet.
              </>
            ) : sendError.maybeAdded ? (
              <>
                <b className="text-zinc-100">Couldn’t finish the import.</b> {sendError.message} Some logins may have been added. Try again: those are skipped, never added twice.
              </>
            ) : (
              <>
                <b className="text-zinc-100">Couldn’t import. Nothing was added.</b> {sendError.message} The list is kept here, so you can try again.
              </>
            )}
          </p>
        </div>
      ) : add > 0 ? (
        <p className="flex items-start gap-2 text-zinc-300 leading-[18px]">
          <KeyRound size={14} className="text-sky-400 shrink-0 mt-0.5" aria-hidden="true" />
          Bots using this browser can sign in with these, each one only on the exact address it was saved for.
        </p>
      ) : null}

      {over > 0 && (
        <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-2.5 flex gap-2">
          <Info size={14} className="text-zinc-400 shrink-0 mt-0.5" aria-hidden="true" />
          <p className="text-zinc-300 leading-[18px]">
            <b className="text-zinc-100">
              {num(add)} logins are new; {num(IMPORT_MAX)} is the most per import.
            </b>{' '}
            The first {num(IMPORT_MAX)} are added now. Import the same file again for the other {num(over)}: the ones already added are skipped.
          </p>
        </div>
      )}

      {cant > 0 && (
        <details open={add === 0 && already === 0} className="group">
          <summary className={`${summary} text-zinc-200 font-medium`}>
            Can’t use <Chip n={cant} tone="warn" />
            <ChevronDown size={14} className={chevron} aria-hidden="true" />
          </summary>
          <RowsWhy label="Can’t use" rows={plan.unusable.map((u) => ({ site: u.site, username: u.username, why: UNUSABLE_TEXT[u.reason] }))} />
        </details>
      )}
      {already > 0 && (
        <details className="group">
          <summary className={`${summary} text-zinc-200 font-medium`}>
            Skipped, already saved <Chip n={already} tone="neutral" />
            <ChevronDown size={14} className={chevron} aria-hidden="true" />
          </summary>
          <RowsWhy label="Skipped" rows={plan.duplicates.map((d) => ({ site: d.site, username: d.username, why: d.where === 'saved' ? 'Already saved' : 'Twice in this file' }))} />
        </details>
      )}

      {add > 0 && (
        <div>
          <p className="flex items-center gap-1.5 font-semibold text-zinc-200">
            Will add <Chip n={Math.min(add, IMPORT_MAX)} tone="sky" />
          </p>
          <ul aria-label="Logins to add" className="mt-2 rounded-lg border border-zinc-800 divide-y divide-hairline">
            {plan.toAdd.slice(0, IMPORT_MAX).map((l, i) => (
              <li key={i} className="min-h-8 px-2 py-1.5 flex items-center gap-2">
                <span className="text-zinc-100 font-medium truncate max-w-[55%]">{originLabel(l.origin)}</span>
                <span className="ml-auto font-mono text-zinc-400 truncate text-right">{l.username || <NoUser />}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
};

const Tile: React.FC<{ n: number; label: string; tone?: 'sky' | 'warn' }> = ({ n, label, tone }) => (
  <div className={`rounded-lg border bg-zinc-950/60 p-2 ${tone === 'sky' ? 'border-sky-500/35' : 'border-zinc-800'}`}>
    <p className={`text-title font-semibold tracking-tight ${tone === 'sky' ? 'text-sky-400' : tone === 'warn' ? 'text-warn' : 'text-zinc-100'}`}>{num(n)}</p>
    <p className="text-meta text-zinc-400">{label}</p>
  </div>
);

const PreviewActions: React.FC<{
  plan: ImportPlan;
  count: number;
  sendError: SendError | null;
  onCancel: () => void;
  onImport: () => void;
  onChooseAnother: () => void;
  onUnlock?: () => void;
}> = ({ plan, count, sendError, onCancel, onImport, onChooseAnother, onUnlock }) => {
  if (plan.toAdd.length === 0 && plan.duplicates.length > 0) {
    return (
      <button type="button" onClick={onCancel} className={btnPrimary}>
        Done
      </button>
    );
  }
  if (plan.toAdd.length === 0) {
    return (
      <>
        <button type="button" onClick={onChooseAnother} className={btnGhost}>
          Choose another
        </button>
        <button type="button" disabled className={btnPrimary}>
          Nothing to import
        </button>
      </>
    );
  }
  return (
    <>
      <button type="button" onClick={onCancel} className={btnGhost}>
        Cancel
      </button>
      {sendError?.kind === 'locked' && onUnlock ? (
        <button type="button" onClick={onUnlock} className={btnPrimary}>
          <LockOpen size={12} aria-hidden="true" /> Unlock Bitwarden
        </button>
      ) : (
        <button type="button" onClick={onImport} className={btnPrimary}>
          {sendError ? 'Try again' : `Import ${logins(count)}`}
        </button>
      )}
    </>
  );
};

// ---------------------------------------------------------------- 6. result

const ResultStep: React.FC<{ plan: ImportPlan; outcome: ImportOutcome; fileName: string; bitwarden: boolean }> = ({ plan, outcome, fileName, bitwarden }) => {
  const none = outcome.added === 0;
  const skipped = plan.duplicates.length + outcome.skipped_duplicates;
  const leftOut = plan.unusable.length;
  return (
    <div data-import-result className="flex flex-col gap-3 [&>*]:shrink-0 kws-strip">
      <div role="status" className="flex items-center gap-2.5">
        <span className={`w-9 h-9 rounded-[10px] flex items-center justify-center shrink-0 ${none ? 'bg-bad-soft text-bad' : 'bg-ok-soft text-ok'}`}>
          {none ? <AlertTriangle size={18} aria-hidden="true" /> : <PixelGlyph name="check" size={18} />}
        </span>
        <div>
          <p className="text-ui font-semibold text-zinc-100">{none ? 'Nothing was added' : `${logins(outcome.added)} added`}</p>
          {!none && <p className="text-zinc-400">{bitwarden ? 'to your Bitwarden, ready for the bots' : 'to this server, ready for the bots'}</p>}
        </div>
      </div>

      <div className="rounded-lg border border-warn/30 bg-warn-soft p-2.5 flex gap-2">
        <Trash2 size={14} className="text-warn shrink-0 mt-0.5" aria-hidden="true" />
        <p className="text-zinc-300 leading-[18px]">
          <b className="text-zinc-100">Now delete {fileName || 'the export file'} from your computer,</b> then empty the Trash. Anyone who opens it can read every password in it.
        </p>
      </div>

      {outcome.error && (
        <div role="alert" data-import-stopped className="rounded-lg border border-bad/30 bg-bad/[.06] p-2.5 flex gap-2">
          <AlertTriangle size={14} className="text-bad shrink-0 mt-0.5" aria-hidden="true" />
          <p className="text-zinc-300 leading-[18px]">
            <b className="text-zinc-100">The import stopped before the end.</b> {sendErrorText(outcome.cause)} Import the same file again for the rest: the ones already added are skipped.
          </p>
        </div>
      )}

      {(skipped > 0 || leftOut > 0) && (
        <ul className="space-y-1 text-zinc-300">
          {skipped > 0 && (
            <li className="flex items-center gap-1.5">
              <CopyCheck size={14} className="text-zinc-400" aria-hidden="true" /> {num(skipped)} skipped, already saved
            </li>
          )}
          {leftOut > 0 && (
            <li className="flex items-center gap-1.5">
              <CircleSlash size={14} className="text-zinc-400" aria-hidden="true" /> {num(leftOut)} left out, they can’t be used
            </li>
          )}
        </ul>
      )}

      {outcome.failed.length > 0 && (
        <div>
          <p className="flex items-center gap-1.5 text-bad font-medium">
            <AlertTriangle size={14} aria-hidden="true" /> {num(outcome.failed.length)} didn’t save
          </p>
          <RowsWhy label="Didn’t save" rows={outcome.failed.map((f) => ({ site: siteLabel(f.origin), username: f.username, why: whyText(f.why) }))} />
        </div>
      )}
    </div>
  );
};

const siteLabel = (origin: string) => (/^https?:\/\//i.test(origin) ? originLabel(origin) : origin);
