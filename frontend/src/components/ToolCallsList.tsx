import React from 'react';
import { CheckCircle2, AlertCircle, Ban, ShieldCheck, ChevronRight, Wrench } from 'lucide-react';
import { RecordedToolCall, formatArgs, humanizeToolName, parseToolCalls } from '../mcp';
import { isOwnServer, noteCallTitle } from '../toolLabel';
import { useMoreDetail } from '../moreDetail';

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
        {typeof call.duration_ms === 'number' && <span className="font-mono">{call.duration_ms} ms</span>}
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
          {args && (
            <div>
              <p className="text-meta text-zinc-500 mb-0.5">Input</p>
              <pre className="font-mono text-meta text-zinc-300 bg-zinc-950/80 border border-zinc-800 rounded-md p-2 whitespace-pre-wrap break-all max-h-40 overflow-y-auto">{args}</pre>
            </div>
          )}
          {call.result && (
            <div>
              <p className="text-meta text-zinc-500 mb-0.5">Result</p>
              <pre className="font-mono text-meta text-zinc-300 bg-zinc-950/80 border border-zinc-800 rounded-md p-2 whitespace-pre-wrap break-all max-h-40 overflow-y-auto">{call.result}</pre>
            </div>
          )}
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
  const anyProblem = calls.some((c) => c.status === 'error' || c.status === 'denied');
  return (
    <details
      className="group/list mt-2 w-full max-w-2xl rounded-xl border border-zinc-800 bg-zinc-950/50 overflow-hidden"
      open={startOpen || anyProblem || undefined}
      data-tool-calls=""
    >
      <summary className="flex items-center gap-2 px-3 py-1.5 min-h-11 sm:min-h-0 text-meta text-zinc-400 cursor-pointer list-none hover:bg-zinc-900/60 [&::-webkit-details-marker]:hidden focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-400">
        <Wrench size={11} className="text-sky-400/80" aria-hidden="true" />
        <span className="font-medium">
          Used {calls.length} {calls.length === 1 ? 'tool' : 'tools'}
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
