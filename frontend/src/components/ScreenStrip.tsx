// screen-control-s4b: "Mia is using your screen" with its Stop, right above the message box, and the note after Stop.
import React, { useEffect, useRef, useState } from 'react';
import { MonitorOff, Square } from 'lucide-react';
import { STOPPED_HEAD, sessionLine, stopFailedLine, stoppedLine, type ScreenSession, type ScreenUse } from '../screenSession';
import { ModernAvatar } from './ModernAvatar';

export interface StripBot {
  id: string;
  name: string;
  avatar_sprite?: string;
}
interface Props {
  use: ScreenUse;
  /** The bots this chat can show a strip for. */
  bots: ReadonlyArray<StripBot>;
  /** Resolves to true once the server says it stopped. */
  onStop: (botId: string) => Promise<boolean>;
}

const Row: React.FC<{ session: ScreenSession; bot: StripBot; onStop: Props['onStop']; onFocusedStop: () => void }> = ({ session, bot, onStop, onFocusedStop }) => {
  const [state, setState] = useState<'idle' | 'stopping' | 'failed'>('idle');
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  const busy = state === 'stopping';
  const stop = async () => {
    if (busy) return;
    setState('stopping');
    onFocusedStop();
    const ok = await onStop(bot.id);
    // The strip goes with the session; a "no" leaves it, with Stop ready again
    if (here.current) setState(ok ? 'idle' : 'failed');
  };
  return (
    <div data-screen-strip={bot.id} data-screen-strip-state={state} role="group" aria-label={`${bot.name} is using your screen`} className="rounded-xl bg-raised ring-1 ring-inset ring-sky-500/35 px-3 py-2">
      <div className="flex items-center gap-2.5">
        <ModernAvatar role={bot.avatar_sprite ?? bot.name} name={bot.name} size={24} kwantId={bot.id} modelBadge={false} face="mood" />
        <span className="shrink-0 w-2 h-2 rounded-full bg-[var(--kw-working)]" aria-hidden="true" />
        <span className="min-w-0 flex-1 text-meta leading-snug">
          <span className="block truncate font-semibold text-zinc-100">{bot.name} is using your screen</span>
          <span className="block text-zinc-400 [overflow-wrap:anywhere]" data-screen-strip-line="">
            {sessionLine(session)}
          </span>
        </span>
        <button
          type="button"
          onClick={() => void stop()}
          // aria-disabled, not disabled: a disabled button would drop keyboard focus to the page body
          aria-disabled={busy || undefined}
          aria-label={busy ? `Stopping ${bot.name}` : `Stop ${bot.name} using your screen`}
          data-screen-stop=""
          className="inline-flex shrink-0 items-center justify-center gap-1.5 min-w-[5.5rem] h-11 sm:h-9 px-3 rounded-lg border border-bad/40 bg-zinc-950 text-ui font-medium text-bad hover:bg-zinc-900 aria-disabled:cursor-default aria-disabled:opacity-60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-500"
        >
          <Square size={11} className="fill-current" aria-hidden="true" />
          {busy ? 'Stopping…' : 'Stop'}
        </button>
      </div>
      {state === 'failed' && (
        <p role="alert" className="mt-1.5 text-meta text-bad" data-screen-stop-failed="">
          {stopFailedLine(bot.name)}
        </p>
      )}
    </div>
  );
};

export const ScreenStrip: React.FC<Props> = ({ use, bots, onStop }) => {
  const note = useRef<HTMLDivElement>(null);
  // Stop was pressed with the focus on it: when the strip goes, the focus goes to the note, not to the page
  const pressed = useRef(false);
  // A bot has one strip, for the session that changed last: Stop takes the screen from the bot, whatever the turn
  const rows = bots.flatMap((bot) => {
    const session = use.sessions.filter((s) => s.botId === bot.id).pop();
    return session ? [{ bot, session }] : [];
  });
  const notes = bots.filter((b) => use.stopped[b.id] && !rows.some((r) => r.bot.id === b.id));
  useEffect(() => {
    if (!pressed.current || rows.length > 0) return;
    pressed.current = false;
    const lost = !document.activeElement || document.activeElement === document.body;
    if (lost && notes.length > 0) note.current?.focus();
  });
  if (rows.length === 0 && notes.length === 0) return null;
  return (
    <div className="max-w-chat mx-auto mb-2 flex flex-col gap-2" data-screen-use="">
      {rows.map((r) => (
        <Row key={r.bot.id} {...r} onStop={onStop} onFocusedStop={() => (pressed.current = true)} />
      ))}
      {/* There (empty) while a strip shows, so a screen reader hears the note when it comes */}
      <div ref={note} role="status" tabIndex={-1} className={notes.length ? 'flex flex-col items-center gap-1 focus:outline-none' : 'sr-only'}>
        {notes.map((b) => (
          <p key={b.id} data-screen-stopped={b.id} className="flex items-center gap-2 px-1 text-meta text-zinc-400">
            <MonitorOff size={14} className="shrink-0" aria-hidden="true" />
            <span>
              <strong className="font-semibold text-zinc-200">{STOPPED_HEAD}</strong> {stoppedLine(use.stopped[b.id], b.name)}
            </span>
          </p>
        ))}
      </div>
    </div>
  );
};
