// Laya's status, shown in App settings (it used to be the header's ROUTER pill).
import React from 'react';
import { Cpu } from 'lucide-react';
import { READ_LIMIT_MS, readWithin } from '../readWithin';

export const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

type LayaState = 'unknown' | 'external' | 'installing' | 'starting' | 'online' | 'offline' | 'failed';

interface LayaStatus {
  state: LayaState;
  detail: string;
  url: string;
  managed: boolean;
}

/** After this many checks in a row without an answer, the last known state may no longer be true: back to "Checking…". */
const MISSED_MAX = 3;

export const useLayaStatus = (readLimit = READ_LIMIT_MS): LayaStatus | null => {
  const [status, setStatus] = React.useState<LayaStatus | null>(null);
  React.useEffect(() => {
    const left = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    let missed = 0;
    const poll = async () => {
      let next: LayaStatus | null = null;
      try {
        next = await readWithin((...a) => fetch(...a), readLimit, left.signal, async (send) => {
          const res = await send('/api/laya/status');
          return res.ok ? ((await res.json()) as LayaStatus) : null;
        });
      } catch {
        // server restarting, or no answer in time
      }
      if (left.signal.aborted) return;
      missed = next ? 0 : missed + 1;
      // A short restart keeps the last known status on screen.
      if (next) setStatus(next);
      else if (missed >= MISSED_MAX) setStatus(null);
      const up = next?.state === 'online' || next?.state === 'external';
      timer = setTimeout(poll, up ? 20000 : 4000);
    };
    poll();
    return () => {
      left.abort();
      clearTimeout(timer);
    };
  }, [readLimit]);
  return status;
};

export const layaPill = (status: LayaStatus | null) => {
  const ready = 'On · picks the best bot for each message';
  switch (status?.state) {
    case 'online':
    case 'external':
      return { dot: 'bg-ok', label: ready };
    case 'installing':
      return { dot: 'bg-warn animate-pulse', label: 'Installing · picks by matching words meanwhile' };
    case 'starting':
      return { dot: 'bg-warn animate-pulse', label: 'Getting ready · picks by matching words meanwhile' };
    case 'failed':
    case 'offline':
      return { dot: 'bg-bad', label: 'Off · picks by matching words' };
    default:
      return { dot: 'bg-zinc-500 animate-pulse', label: 'Checking…' };
  }
};


/** Laya's state for App settings. */
export const LayaStatusRow: React.FC<{ readLimit?: number }> = ({ readLimit }) => {
  const laya = useLayaStatus(readLimit);
  const pill = layaPill(laya);
  return (
    <div className="flex items-start gap-3 bg-zinc-950/60 p-3 rounded-xl border border-zinc-800">
      <Cpu size={15} className="mt-0.5 text-sky-400 shrink-0" aria-hidden="true" />
      <div className="flex-1 min-w-0">
        <p className="text-meta font-medium text-zinc-200">Picking who answers</p>
        <p className="mt-0.5 flex items-center gap-1.5 text-meta text-zinc-400" role="status">
          <span className={`w-2 h-2 rounded-full shrink-0 ${pill.dot}`} aria-hidden="true" />
          <span>{pill.label}</span>
        </p>
        {laya && (
          <p className="mt-0.5 text-meta text-zinc-500 break-all">
            {laya.url}
            {laya.managed ? ' (started by the app)' : ''}
            {laya.detail ? ` · ${laya.detail}` : ''}
          </p>
        )}
      </div>
    </div>
  );
};
