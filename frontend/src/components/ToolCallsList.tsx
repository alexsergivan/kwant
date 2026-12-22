import React from 'react';
import { CheckCircle2, AlertCircle, Ban, ShieldCheck, ChevronRight, Wrench, Copy, Check } from 'lucide-react';
import { RecordedToolCall, formatArgs, humanizeToolName, parseToolCalls } from '../mcp';
import { isOwnServer, noteCallTitle } from '../toolLabel';
import { useMoreDetail } from '../moreDetail';
import { copyText } from '../copyText';
import { formatToolDuration, toolCallsSummary } from '../toolCallsSummary';
import { ToolTime } from './SaidAs';

/** How long the check stays after a copy. */
export const COPIED_MS = 1500;

/** tool-calls-borrowed item 3: a quiet copy icon beside a block's label. A check (or a red icon when the clipboard
 *  refused) for COPIED_MS, said once to a screen reader. 44 px to tap on a phone, the label row keeps its height. */
const CopyBlockButton: React.FC<{ text: string; label: string }> = ({ text, label }) => {
  const [copied, setCopied] = React.useState<'ok' | 'failed' | null>(null);
  const timer = React.useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  React.useEffect(() => () => clearTimeout(timer.current), []);
  const onCopy = async () => {
    const ok = await copyText(text);
    setCopied(ok ? 'ok' : 'failed');
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(null), COPIED_MS);
  };
  return (
    <>
      <button
        type="button"
        onClick={onCopy}
        aria-label={label}
        title={label}
        data-copy-block=""
        className="group/copy -my-3.5 -mr-2.5 sm:-my-1 sm:-mr-1 inline-flex h-11 w-11 sm:h-6 sm:w-6 flex-shrink-0 items-center justify-center text-zinc-500 focus-visible:outline-none cursor-pointer"
      >
        {/* Mira round 1: the ring and the hover fill sit inside a 20 px square (inset, Mira round 2); the 44 px tap area stays invisible. */}
        <span className="inline-flex h-5 w-5 items-center justify-center rounded-md group-hover/copy:bg-zinc-800 group-hover/copy:text-zinc-100 group-focus-visible/copy:ring-2 group-focus-visible/copy:ring-inset group-focus-visible/copy:ring-sky-400 transition-colors duration-[120ms] motion-reduce:transition-none" data-copy-face="">
          {copied === 'ok' ? (
            <Check size={12} className="text-ok" aria-hidden="true" />
          ) : (
            <Copy size={12} className={copied === 'failed' ? 'text-bad' : undefined} aria-hidden="true" />
          )}
        </span>
      </button>
      <span className="sr-only" aria-live="polite">
        {copied === 'ok' ? 'Copied' : copied === 'failed' ? 'Couldn’t copy' : ''}
      </span>
    </>
  );
};

const Block: React.FC<{ title: 'Input' | 'Result'; text: string }> = ({ title, text }) => (
  <div>
    <div className="flex items-center justify-between gap-2 mb-0.5">
      <p className="text-meta text-zinc-500">{title}</p>
      <CopyBlockButton text={text} label={`Copy ${title.toLowerCase()}`} />
    </div>
    <pre className="font-mono text-meta text-zinc-300 bg-zinc-950/80 border border-zinc-800 rounded-md p-2 whitespace-pre-wrap break-all max-h-40 overflow-y-auto">{text}</pre>
  </div>
);

const STATUS: Record<string, { icon: React.ReactNode; label: string; cls: string }> = {
  ok: { icon: <CheckCircle2 size={12} />, label: 'Done', cls: 'text-ok' },
  allowed: { icon: <ShieldCheck size={12} />, label: 'Allowed', cls: 'text-ok' },
  error: { icon: <AlertCircle size={12} />, label: 'Failed', cls: 'text-bad' },
  denied: { icon: <Ban size={12} />, label: 'Denied', cls: 'text-zinc-400' },
};

const ToolCallRow: React.FC<{ call: RecordedToolCall; open: boolean }> = ({ call, open }) => {
  const status = STATUS[call.status ?? ''] ?? { icon: <Wrench size={12} />, label: call.status ?? '', cls: 'text-zinc-400' };
  const args = formatArgs(call.arguments);
  const hasDetail = !!args || !!call.result;
  const duration = typeof call.duration_ms === 'number' && formatToolDuration(call.duration_ms) !== null ? call.duration_ms : null;
  // bot-remembers-minors: a saved note says what was saved, on as many lines as it needs (never cut at 390 px).
  const note = noteCallTitle(call.tool ?? call.name, call.server, call.arguments, call.status);
  const head = (
    <>
      <span className={`flex-shrink-0 ${status.cls}`} title={status.label}>
        {status.icon}
      </span>
      {note ? (
        <span className="text-zinc-200 font-medium min-w-0 break-words [overflow-wrap:anywhere]" data-note-call>
          {note}
        </span>
      ) : (
        <span className="text-zinc-200 font-medium truncate">{humanizeToolName(call.tool ?? call.name)}</span>
      )}
      {call.server && !note && !isOwnServer(call.server) && <span className="text-zinc-500 truncate">· {call.server}</span>}
      <span className="ml-auto flex items-center gap-2 flex-shrink-0 text-meta text-zinc-500">
        <span className={status.cls}>{status.label}</span>
        {duration !== null && <span className="font-mono"><ToolTime ms={duration} /></span>}
        {hasDetail && <ChevronRight size={12} className="transition-transform group-open:rotate-90" />}
      </span>
    </>
  );

  if (!hasDetail) return <li className="flex items-center gap-2 px-3 py-1.5 text-meta">{head}</li>;
  return (
    <li>
      {/* C1: starts open with Show more detail; after that the person's own toggle holds (React sets `open` once). */}
      <details className="group" open={open || undefined}>
        <summary className="flex items-center gap-2 px-3 py-1.5 text-meta cursor-pointer list-none hover:bg-zinc-900/60 [&::-webkit-details-marker]:hidden">
          {head}
        </summary>
        <div className="px-3 pb-2.5 space-y-1.5">
          {args && <Block title="Input" text={args} />}
          {call.result && <Block title="Result" text={call.result} />}
        </div>
      </details>
    </li>
  );
};

/** The MCP tools a reply used, recorded in the message's `tool_calls`. */
export const ToolCallsList: React.FC<{ raw: unknown }> = ({ raw }) => {
  const calls = parseToolCalls(raw);
  // Read once per list: the rows start the way the setting was when they appeared.
  const more = useMoreDetail();
  const [startOpen] = React.useState(more);
  if (calls.length === 0) return null;
  // Mira M1: the list itself folds to its one header line at the default. A failed or denied call is never hidden
  // behind the fold, so that list starts open.
  const sum = toolCallsSummary(calls);
  const anyProblem = sum.failed > 0 || sum.denied > 0;
  return (
    <details
      className="group/list mt-2 w-full max-w-2xl rounded-xl border border-zinc-800 bg-zinc-950/50 overflow-hidden"
      open={startOpen || anyProblem || undefined}
      data-tool-calls=""
    >
      <summary className="flex items-center gap-2 px-3 py-1.5 min-h-11 sm:min-h-0 text-meta text-zinc-400 cursor-pointer list-none hover:bg-zinc-900/60 [&::-webkit-details-marker]:hidden focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-400">
        <Wrench size={11} className="text-sky-400/80" aria-hidden="true" />
        <span className="min-w-0" data-tool-calls-summary="">
          <span className="font-medium">{sum.used}</span>
          {sum.ms !== null && sum.time && <span className="text-zinc-500"> · <ToolTime ms={sum.ms} /></span>}
          {sum.failed > 0 && <span className={STATUS.error.cls}> · {sum.failed} failed</span>}
          {sum.denied > 0 && <span className={STATUS.denied.cls}> · {sum.denied} denied</span>}
        </span>
        <ChevronRight
          size={12}
          aria-hidden="true"
          className="ml-auto transition-transform duration-150 motion-reduce:transition-none group-open/list:rotate-90"
        />
      </summary>
      <ul className="divide-y divide-zinc-800/70 border-t border-zinc-800/70">
        {calls.map((call, i) => (
          <ToolCallRow key={call.id ?? i} call={call} open={startOpen} />
        ))}
      </ul>
    </details>
  );
};
