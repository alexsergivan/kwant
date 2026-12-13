import React, { useLayoutEffect, useRef, useState } from 'react';
import { Copy, Check, ChevronDown, Terminal } from 'lucide-react';
import { playSfx } from '../audio/chiptune';
import { copyText } from '../copyText';

export interface CodeBlockProps {
  language?: string;
  value: string;
  /** The header's icon and label; the language and a terminal by default. */
  icon?: React.ReactNode;
  label?: string;
  /** One quiet line under the header (a diagram that couldn't be drawn). */
  note?: string;
  /** Header buttons before Copy. */
  actions?: React.ReactNode;
  /** Shown instead of the source (a drawn diagram). Copy still copies the source. */
  children?: React.ReactNode;
  /** The Copy button's tooltip. */
  copyTitle?: string;
}

/** A block over FOLD_AFTER lines shows its first 16 (max-h-80: 320 px at text-meta leading-relaxed) until opened. */
const FOLD_AFTER = 20;

export const CodeBlock: React.FC<CodeBlockProps> = ({ language, value, icon, label, note, actions, children, copyTitle = 'Copy code' }) => {
  const [copied, setCopied] = useState(false);
  const [open, setOpen] = useState(false);
  const lineCount = value.split('\n').length;
  const long = !children && lineCount > FOLD_AFTER;
  const folded = long && !open;
  // Folding a log you read to its end removes ~1,000 px above the toggle; bring the toggle back into view.
  const toggleRef = useRef<HTMLButtonElement>(null);
  const folding = useRef(false);
  useLayoutEffect(() => {
    if (!folding.current) return;
    folding.current = false;
    toggleRef.current?.scrollIntoView?.({ block: 'nearest' });
  }, [open]);

  // 31s: "copied" is the 2 s result window; copyFailed says the clipboard refused (or there is none).
  const [copyFailed, setCopyFailed] = useState(false);
  // 31u: one 2 s window per block. A new click restarts it, and unmount clears it.
  const copyTimer = React.useRef<ReturnType<typeof setTimeout>>();
  React.useEffect(() => () => clearTimeout(copyTimer.current), []);
  const handleCopy = async () => {
    const ok = await copyText(value);
    setCopyFailed(!ok);
    setCopied(true);
    if (ok) playSfx('click');
    clearTimeout(copyTimer.current);
    copyTimer.current = setTimeout(() => setCopied(false), 2000);
  };

  // chat-column-760: kw-wide lets a bot reply's code grow past the chat column on a wide window (modern.css)
  return (
    <div className="kw-wide my-3.5">
      <div dir="ltr" className="rounded-xl border border-zinc-800 bg-zinc-950 overflow-hidden shadow-md">
        <div className="flex items-center justify-between px-3.5 py-1.5 bg-zinc-900/90 border-b border-zinc-800 text-meta font-mono text-zinc-400 select-none">
          <div className="flex items-center gap-1.5">
            {icon ?? <Terminal size={12} className="text-zinc-500" />}
            <span>{label ?? (language || 'text')}</span>
          </div>
          <div className="flex items-center gap-1">
          {actions}
          <button
            type="button"
            onClick={handleCopy}
            className="flex items-center gap-1 px-2 py-0.5 sm:py-1.5 sm:-my-1 rounded text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400 cursor-pointer"
            title={copyTitle}
          >
            {copied && !copyFailed ? (
              <>
                <Check size={12} className="text-ok" />
                <span className="text-ok">Copied</span>
              </>
            ) : copied ? (
              <>
                <Copy size={12} className="text-bad" />
                <span className="text-bad">Couldn’t copy</span>
              </>
            ) : (
              <>
                <Copy size={12} />
                <span>Copy</span>
              </>
            )}
          </button>
          </div>
          <span className="sr-only" aria-live="polite">
            {copied ? (copyFailed ? 'Couldn’t copy' : 'Copied') : ''}
          </span>
        </div>
        {note && <div data-code-note="" className="px-3.5 py-1.5 text-meta text-muted border-b border-zinc-800">{note}</div>}
        {children ?? (
        <div className="relative">
          <pre
            tabIndex={0}
            role="region"
            aria-label={`Code, ${lineCount} line${lineCount === 1 ? '' : 's'}`}
            className={`p-3.5 overflow-x-auto text-meta font-mono text-zinc-200 leading-relaxed focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400${folded ? ' max-h-80 overflow-y-hidden' : ''}`}
          >
            <code>{value}</code>
          </pre>
          {folded && (
            <div aria-hidden="true" className="pointer-events-none absolute inset-x-0 bottom-0 h-10 bg-gradient-to-t from-zinc-950" />
          )}
        </div>
        )}
        {long && (
          <button
            type="button"
            ref={toggleRef}
            aria-expanded={open}
            onClick={() => {
              folding.current = open;
              setOpen(!open);
            }}
            className="flex w-full min-h-[44px] sm:min-h-[32px] items-center justify-center gap-1.5 border-t border-zinc-800 text-meta font-mono text-zinc-300 hover:bg-zinc-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-sky-400"
          >
            <ChevronDown size={12} aria-hidden="true" className={open ? 'rotate-180' : undefined} />
            {open ? 'Show less' : `Show all ${lineCount} lines`}
          </button>
        )}
      </div>
    </div>
  );
};
