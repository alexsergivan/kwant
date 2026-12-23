// Settings › For every space › General: "Export everything" and its dialog. The person chooses a passphrase (or says
// they want the file without one), kwant prepares the file, it downloads, and the dialog says how to open it on
// another computer. The passphrase lives in this dialog's state only, and goes when the file is saved or it closes.
import React, { useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { AlertTriangle, Check, Copy, Eye, EyeOff, Loader2, X } from 'lucide-react';
import { copyText } from '../copyText';
import { useEscapeLayer } from '../escape';
import { ExportEverythingError, EXPORT_TEXT, PASSPHRASE_TEXT, START_COMMAND, exportEverything, passphraseProblem, restoreCommand, samePassphrase } from '../exportEverything';
import { sizeLine } from '../spaceMove';
import { PixelGlyph } from './PasswordImportCard';

const NO_ONE_ELSE = 'Without it nobody can open the file, and kwant doesn’t keep it.';
const ANYONE = 'Anyone who has the file has every password saved in kwant.';

export const ExportEverythingRow: React.FC = () => {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  return (
    <>
      <div data-setting-row data-hosted-hidden>
        <div className="flex flex-wrap items-center gap-3 rounded-xl border border-zinc-800 bg-zinc-950/60 p-3" data-control-id="export-everything">
          <div className="min-w-0 flex-1 basis-52">
            <h4 id="export-everything-label" className="m-0 text-meta font-medium text-zinc-200">
              Export everything
            </h4>
            <p id="export-everything-hint" className="text-meta text-zinc-500">
              Your spaces, chats, files and passwords in one file, as a backup or for another computer.
            </p>
          </div>
          <button
            ref={button}
            type="button"
            aria-haspopup="dialog"
            aria-labelledby="export-everything-label"
            aria-describedby="export-everything-hint"
            onClick={() => setOpen(true)}
            className="kw-button kw-button-quiet kw-button-edge kw-button-sm shrink-0"
          >
            Export…
          </button>
        </div>
      </div>
      {open && createPortal(<ExportEverythingDialog onClose={() => setOpen(false)} opener={() => button.current} />, document.body)}
    </>
  );
};

type Step = { at: 'passphrase' } | { at: 'open' } | { at: 'working'; locked: boolean; received: string | null } | { at: 'saved'; name: string; locked: boolean };

const ExportEverythingDialog: React.FC<{ onClose: () => void; opener: () => HTMLElement | null }> = ({ onClose, opener }) => {
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const fields = [useRef<HTMLInputElement>(null), useRef<HTMLInputElement>(null)];
  const [step, setStep] = useState<Step>({ at: 'passphrase' });
  const [first, setFirst] = useState('');
  const [again, setAgain] = useState('');
  const [visible, setVisible] = useState(false);
  /** Problems show from the first press on, and then go away as they are fixed. */
  const [pressed, setPressed] = useState(false);
  /** A paste of several lines each field refused: it holds that field up until the field changes, and no other. */
  const [refused, setRefused] = useState<readonly boolean[]>([false, false]);
  const [error, setError] = useState<string | null>(null);
  const [stopped, setStopped] = useState(false);
  const running = useRef<AbortController | null>(null);
  const working = step.at === 'working';

  useEscapeLayer(root, true, onClose, {
    modal: true,
    unsaved: working,
    fallback: opener,
  });
  // Leaving Settings another way stops it as well
  useEffect(() => () => running.current?.abort(), []);
  // The pressed button is gone in the next step: focus waits on the heading, not on a button a held Enter would press
  const shown = useRef(step.at);
  useEffect(() => {
    if (shown.current !== step.at) title.current?.focus();
    shown.current = step.at;
  }, [step.at]);

  const problem = passphraseProblem(first);
  const mismatch = !problem && !samePassphrase(first, again) ? PASSPHRASE_TEXT.different : null;

  const start = async (passphrase: string | null) => {
    const run = new AbortController();
    const locked = passphrase !== null;
    running.current = run;
    setError(null);
    setStopped(false);
    setStep({ at: 'working', locked, received: null });
    try {
      const name = await exportEverything(passphrase, run.signal, (bytes) => {
        if (run.signal.aborted) return;
        const received = bytes === null ? null : bytes ? sizeLine(bytes) : '';
        // Pieces come by the thousand; the line changes only now and then
        setStep((s) => (s.at === 'working' && s.received === received ? s : { at: 'working', locked, received }));
      });
      setFirst('');
      setAgain('');
      setStep({ at: 'saved', name, locked });
    } catch (e) {
      if (run.signal.aborted) return;
      setError(e instanceof ExportEverythingError ? e.message : EXPORT_TEXT.failed);
      setStep({ at: locked ? 'passphrase' : 'open' });
    }
  };

  const stop = () => {
    running.current?.abort();
    setStopped(true);
    setStep({ at: working && step.locked ? 'passphrase' : 'open' });
  };

  const turnTo = (at: 'passphrase' | 'open') => {
    setError(null);
    setStopped(false);
    setStep({ at });
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    setPressed(true);
    if (refused[0] || problem) fields[0].current?.focus();
    else if (refused[1] || mismatch) fields[1].current?.focus();
    else void start(first);
  };

  const field = (n: 0 | 1, label: string, value: string, set: (v: string) => void, wrong: string | null, hint?: string) => {
    const said = refused[n] ? PASSPHRASE_TEXT.oneLine : pressed ? wrong : null;
    const refuse = (yes: boolean) => setRefused((was) => was.map((r, i) => (i === n ? yes : r)));
    return (
      <div className="space-y-1">
        <label htmlFor={`${id}-${n}`} className="block text-meta font-medium text-zinc-300">
          {label}
        </label>
        <input
          ref={fields[n]}
          id={`${id}-${n}`}
          type={visible ? 'text' : 'password'}
          value={value}
          onChange={(e) => {
            set(e.target.value);
            refuse(false);
          }}
          onPaste={(e) => {
            // A field joins pasted lines without a word, and `kwnt restore` would later get another passphrase
            if (!/[\r\n]/.test(e.clipboardData.getData('text').replace(/[\r\n]+$/, ''))) return;
            e.preventDefault();
            refuse(true);
          }}
          autoComplete="new-password"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          aria-invalid={!!said}
          aria-describedby={said ? `${id}-${n}-bad` : hint ? `${id}-${n}-hint` : undefined}
          className={`w-full min-h-[36px] max-sm:min-h-[44px] rounded-lg border bg-zinc-950 px-3 text-ui text-zinc-100 focus:outline-none focus-visible:border-sky-500 ${said ? 'border-bad/60' : 'border-zinc-800'}`}
        />
        {said ? (
          <p id={`${id}-${n}-bad`} role="alert" className="text-meta text-bad">
            {said}
          </p>
        ) : (
          hint && (
            <p id={`${id}-${n}-hint`} className="text-meta text-zinc-500">
              {hint}
            </p>
          )
        )}
      </div>
    );
  };

  const notice = (
    <>
      {error && (
        <p role="alert" data-export-error className="flex items-start gap-1.5 rounded-lg border border-bad/30 bg-bad-soft px-2.5 py-1.5 text-meta text-bad">
          <AlertTriangle size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
          <span className="min-w-0 select-text whitespace-pre-wrap [overflow-wrap:anywhere]">{error}</span>
        </p>
      )}
      {stopped && (
        <p role="status" className="text-meta text-zinc-300">
          Stopped. Nothing was saved.
        </p>
      )}
    </>
  );

  return (
    <div className="kw-dialog fixed inset-0 z-[60] flex items-center justify-center bg-scrim p-4 font-sans backdrop-blur-sm">
      <div
        ref={root}
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        data-export-everything={step.at}
        className="kw-dialog-panel max-h-[92vh] w-full max-w-md space-y-4 overflow-y-auto rounded-2xl border border-zinc-800 bg-zinc-900 p-4 text-zinc-100 shadow-2xl focus:outline-none sm:p-5"
      >
        <div className="flex items-start gap-3 max-sm:min-h-[44px]">
          {/* A new tile per step: in one it reuses, Chromium can paint the tick in the old icon's colour for a moment */}
          <div key={step.at} className={`flex h-9 w-9 shrink-0 max-sm:mt-1 items-center justify-center rounded-lg ${step.at === 'saved' ? 'bg-ok/10 text-ok' : 'bg-accent-tint text-accent-ink'}`}>
            <PixelGlyph name={step.at === 'saved' ? 'check' : step.at === 'passphrase' ? 'key' : step.at === 'open' ? 'file' : 'tray'} size={20} />
          </div>
          <h2 ref={title} id={`${id}-title`} tabIndex={-1} className="min-w-0 flex-1 self-center text-title font-semibold focus:outline-none">
            {step.at === 'saved' ? 'Your file is saved' : step.at === 'open' ? 'Export without a passphrase?' : working ? 'Exporting everything' : 'Export everything'}
          </h2>
          {!working && (
            <button type="button" onClick={onClose} aria-label="Close" className="kw-button kw-button-quiet kw-button-sm kw-button-icon shrink-0">
              <X size={16} aria-hidden="true" />
            </button>
          )}
        </div>

        {step.at === 'passphrase' && (
          <form onSubmit={submit} noValidate className="space-y-4">
            <div className="space-y-1.5 text-meta text-zinc-400">
              <p>One file with every space, chat, file and saved password.</p>
              <p>Not in it: folders you connected from elsewhere on the computer, and the sign-ins of Claude Code and other AI apps.</p>
            </div>
            <div className="space-y-3">
              {field(0, 'Passphrase', first, setFirst, problem, 'At least 8 characters.')}
              {field(1, 'The same passphrase again', again, setAgain, mismatch)}
              <div className="flex items-start justify-between gap-3">
                <p className="min-w-0 text-meta text-zinc-300">{NO_ONE_ELSE}</p>
                <button type="button" aria-pressed={visible} aria-label="Show the passphrase" onClick={() => setVisible(!visible)} className="kw-button kw-button-quiet kw-button-sm shrink-0">
                  {visible ? <EyeOff size={14} aria-hidden="true" /> : <Eye size={14} aria-hidden="true" />}
                  {visible ? 'Hide' : 'Show'}
                </button>
              </div>
            </div>
            {notice}
            <div className="flex flex-wrap-reverse items-center justify-between gap-2">
              <button
                type="button"
                onClick={() => turnTo('open')}
                className="kw-button kw-button-quiet max-sm:w-full"
              >
                Export without a passphrase
              </button>
              <button type="submit" className="kw-button kw-button-primary max-sm:w-full">
                Export
              </button>
            </div>
          </form>
        )}

        {step.at === 'open' && (
          <>
            <p className="flex items-start gap-2 text-ui text-zinc-200">
              <AlertTriangle size={16} className="mt-0.5 shrink-0 text-warn" aria-hidden="true" />
              {ANYONE}
            </p>
            {notice}
            <div className="flex flex-wrap-reverse items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => turnTo('passphrase')}
                className="kw-button kw-button-quiet max-sm:w-full"
              >
                Use a passphrase
              </button>
              <button type="button" onClick={() => void start(null)} className="kw-button kw-button-danger max-sm:w-full">
                Export without a passphrase
              </button>
            </div>
          </>
        )}

        {step.at === 'working' && (
          <>
            <div className="flex items-center gap-2.5 rounded-xl border border-zinc-800 bg-zinc-950/60 p-3">
              <Loader2 size={16} className="shrink-0 animate-spin text-accent-ink motion-reduce:animate-none" aria-hidden="true" />
              {/* The amount stays out of the live line, or a screen reader would read out every megabyte */}
              <p role="status" className="min-w-0 flex-1 text-ui text-zinc-200">
                {step.received === null ? 'Preparing your file…' : 'Downloading…'}
              </p>
              {step.received && (
                <p data-export-received className="shrink-0 text-meta tabular-nums text-zinc-400">
                  {step.received} so far
                </p>
              )}
            </div>
            <p className="text-meta text-zinc-400">This can take a few minutes. Keep this page open.</p>
            <div className="flex justify-end">
              <button type="button" onClick={stop} className="kw-button kw-button-quiet kw-button-edge max-sm:w-full">
                Stop
              </button>
            </div>
          </>
        )}

        {step.at === 'saved' && <Saved name={step.name} locked={step.locked} onClose={onClose} />}
      </div>
    </div>
  );
};

const COMMAND = 'm-0 whitespace-pre-wrap rounded-lg bg-sunken px-2.5 py-2 font-mono text-meta text-zinc-100 [overflow-wrap:anywhere]';

const Saved: React.FC<{ name: string; locked: boolean; onClose: () => void }> = ({ name, locked, onClose }) => {
  const [copied, setCopied] = useState<boolean | null>(null);
  const command = restoreCommand(name);
  return (
    <>
      <div className="space-y-1.5">
        <p role="status" className="text-ui text-zinc-200">
          Look in your downloads for this file: <span className="block select-text font-medium [overflow-wrap:anywhere]">{name}</span>
        </p>
        <p className="text-meta text-zinc-400">Not there? Export again.</p>
        <p className="text-meta text-zinc-400">{locked ? `Keep the passphrase safe. ${NO_ONE_ELSE}` : `Keep the file safe. ${ANYONE}`}</p>
      </div>
      <section aria-label="Open it on another computer" className="space-y-2 rounded-xl border border-zinc-800 bg-zinc-950/60 p-3">
        <h3 className="text-meta font-semibold text-zinc-200">Open it on another computer</h3>
        <p className="text-meta text-zinc-400">
          Install kwant there. On a Mac or Linux, open a terminal in the folder with the file and run this. Put the path of a new folder, like ~/restored, in place of{' '}
          {'<empty folder>'}
          {locked ? '. It asks for the passphrase.' : '.'}
        </p>
        <pre className={`${COMMAND} select-text`}>{command}</pre>
        <button type="button" onClick={() => void copyText(command).then(setCopied)} className="kw-button kw-button-quiet kw-button-edge kw-button-sm">
          {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
          <span aria-live="polite">{copied === null ? 'Copy the command' : copied ? 'Copied' : 'Couldn’t copy'}</span>
        </button>
        <p className="text-meta text-zinc-400">Then start it with the same folder, or it opens empty:</p>
        <pre className={`${COMMAND} select-all`}>{START_COMMAND}</pre>
        <p className="text-meta text-zinc-400">Run it on only one of the two computers, or your routines run twice.</p>
      </section>
      <div className="flex justify-end">
        <button type="button" onClick={onClose} className="kw-button kw-button-primary max-sm:w-full">
          Done
        </button>
      </div>
    </>
  );
};
