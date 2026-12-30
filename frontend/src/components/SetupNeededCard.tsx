import React, { useEffect, useRef, useState } from 'react';
import { AlertTriangle, Check, CheckCircle2, KeyRound, Loader2, RefreshCw, RotateCcw } from 'lucide-react';
import { parseMetaObject } from '../questions';
import { GaveUpAccount, HELD_UNTIL, KeptHold, KeptMessage, RetryState, RetryTarget, WAITED, fixAccountLabel, keptHold, keptMessage, namedAccount, pickedUp, runRetryOnce } from '../interruptions';

/** A turn nothing could run (message meta kind `setup_needed`, from src/drivers/engines.rs).
 *  `ollama_down`: the bot is pinned to Ollama and Ollama isn't answering at `url`.
 *  `signed_out`: `account` worked until its sign-in or key was refused; `line` says so in the
 *  server's words (src/server/profile_turn.rs signed_out_notice). */
export interface SetupMeta {
  reason: 'no_account' | 'host_off' | 'ollama_down' | 'signed_out';
  url?: string;
  line?: string;
  account?: GaveUpAccount;
  /** `signed_out`: the bot answers the person's message by itself after the sign-in, or did. */
  kept?: KeptMessage;
  /** What else that message waits for: an account that works isn't enough. */
  hold?: KeptHold;
}

export function parseSetupMeta(raw: unknown): SetupMeta | null {
  const m = parseMetaObject(raw);
  if (!m || m.kind !== 'setup_needed') return null;
  if (m.reason === 'ollama_down') return { reason: 'ollama_down', url: typeof m.url === 'string' && m.url ? m.url : undefined };
  if (m.reason === 'signed_out') {
    const account = namedAccount(m.account);
    if (account && typeof m.line === 'string' && m.line) {
      const kept = keptMessage(m);
      const hold = keptHold(m);
      return { reason: 'signed_out', line: m.line, account, ...(kept ? { kept } : {}), ...(hold ? { hold } : {}) };
    }
  }
  return { reason: m.reason === 'host_off' ? 'host_off' : 'no_account' };
}

/** The newest setup card's message id: a chat shows only that one, since every failed turn adds the same card. */
export function newestSetupId(messages: ReadonlyArray<{ id: string; meta?: unknown }>): string | null {
  for (let i = messages.length - 1; i >= 0; i--) if (messages[i].meta && parseSetupMeta(messages[i].meta)) return messages[i].id;
  return null;
}

/** The `ollama_down` detail line; `stillDown` once a Re-check has found Ollama still not answering. */
export function ollamaDownDetail(url: string | undefined, stillDown: boolean): string {
  return `Ollama ${stillDown ? 'still ' : ''}isn't answering at ${url ?? 'the address in Settings'}. Start it, then try again.`;
}

/** When `botName` answers a message that something else holds too. */
const heldUntil = (botName: string, hold: KeptHold): string => `${botName} answers your message when ${HELD_UNTIL[hold]}.`;

/** The `signed_out` detail line: what happened, then what puts it right. */
export const signedOutDetail = (line: string | undefined, account: GaveUpAccount, keptFor?: string, hold?: KeptHold): string => {
  const fix = account.fix === 'sign_in' ? 'Sign in again' : 'Update it';
  const then = keptFor && hold ? `. ${heldUntil(keptFor, hold)}` : ` and ${keptFor ? `${keptFor} answers your message` : 'your bots carry on'}.`;
  return `${line ?? ''} ${fix}${then}`.trim();
};

/** The same card once an account works, for a message the bot answers by itself. */
export const keptDetail = (kept: KeptMessage, botName: string, spaceName: string, hold?: KeptHold): string =>
  kept === 'waiting' ? `An account works in ${spaceName} now. ${hold ? heldUntil(botName, hold) : `${botName} answers your message next.`}` : WAITED;

interface Props {
  meta: SetupMeta;
  botName: string;
  spaceName: string;
  /** Whether something can run now; once it can, the card says to send the message again. */
  canRun: boolean | null;
  /** Opens Apps & accounts, at `profileId` when the card names an account. */
  onOpenAccounts: (profileId?: string) => void;
  /** Whether Ollama answers now (null while unknown): an `ollama_down` card is fixed only by Ollama. */
  ollamaReady?: boolean | null;
  /** Checks the engines again (an `ollama_down` card's button). An `ollama_down` card never offers
   *  Accounts: an account can't start Ollama. */
  onRecheck?: () => void;
  rechecking?: boolean;
  /** #1798: the person's message this card stands in for (none: it isn't the newest stop). Once fixed, Send again resends it. */
  retry?: RetryTarget | null;
  onSendAgain?: (target: RetryTarget) => void | Promise<unknown>;
  flash?: boolean;
}

/** Shown in place of the bot's reply when no account could run its turn, with a way to fix it. */
export const SetupNeededCard: React.FC<Props> = ({ meta, botName, spaceName, canRun, onOpenAccounts, ollamaReady, onRecheck, rechecking, retry, onSendAgain, flash }) => {
  const ollama = meta.reason === 'ollama_down';
  const signedOut = meta.reason === 'signed_out' ? meta.account : undefined;
  const kept = signedOut ? meta.kept : undefined;
  const works = ollama ? ollamaReady === true : kept === 'ran' || canRun === true;
  // An account works, but the message waits for something else too: nothing to press here
  const held = works && kept ? meta.hold : undefined;
  const fixed = works && !held;
  const [sendState, setSendState] = useState<RetryState>('idle');
  // Set synchronously, so a second click before the re-render can't send twice.
  const sendLock = useRef<RetryState>('idle');
  const canSend = fixed && !kept && !!retry && !!onSendAgain;
  const sendAgain = () => {
    if (retry && onSendAgain) void runRetryOnce(sendLock, retry, onSendAgain, setSendState);
  };
  // A Re-check that ends with Ollama still down says so, or the press looks like it did nothing.
  const [stillDown, setStillDown] = useState(false);
  const wasRechecking = useRef(rechecking);
  useEffect(() => {
    if (wasRechecking.current && !rechecking && ollamaReady !== true) setStillDown(true);
    wasRechecking.current = rechecking;
  }, [rechecking, ollamaReady]);
  const detail = works
    ? kept
      ? keptDetail(kept, botName, spaceName, held)
      : canSend
      ? ollama
        ? 'Ollama is answering now.'
        : `An account works in ${spaceName} now.`
      : ollama
        ? 'Ollama is answering now. Send your message again to get a reply.'
        : `An account works in ${spaceName} now. Send your message again to get a reply.`
    : ollama
      ? ollamaDownDetail(meta.url, stillDown)
      : signedOut
        ? signedOutDetail(meta.line, signedOut, kept && botName, meta.hold)
        : meta.reason === 'host_off'
          ? `This computer's AI accounts are off in ${spaceName} and no other account is on. Turn one on, or add an account.`
          : `No account can run bots in ${spaceName} yet. Sign in with Claude, ChatGPT or Grok, or add an API key.`;
  const recheck = ollama && !!onRecheck;
  return (
    <div className={`flex items-start gap-3.5 w-full max-w-5xl rounded-xl ${flash ? 'kw-flash' : ''}`} data-setup-card={meta.reason}>
      <div
        className={`w-[34px] h-[34px] flex-shrink-0 rounded-full flex items-center justify-center border ${
          fixed ? 'bg-ok/10 border-ok/40' : 'bg-warn/10 border-warn/40'
        }`}
        aria-hidden="true"
      >
        {fixed ? <CheckCircle2 size={16} className="text-ok" /> : <AlertTriangle size={16} className="text-warn" />}
      </div>
      <div
        role="status"
        className={`min-w-0 flex-1 max-w-xl rounded-2xl rounded-tl-sm border p-4 ${
          fixed ? 'border-zinc-800 bg-zinc-900/60' : 'border-warn/30 bg-warn/5'
        }`}
      >
        <p className="text-ui font-medium text-zinc-100">{kept === 'ran' ? pickedUp(botName) : fixed ? `${botName} can answer now` : `${botName} can't answer ${signedOut && !held ? 'right now' : 'yet'}`}</p>
        <p className="mt-1 text-meta text-zinc-400 leading-relaxed text-pretty">{detail}</p>
        {!fixed && recheck && (
          <button
            type="button"
            onClick={onRecheck}
            disabled={rechecking}
            data-setup-recheck
            className="mt-3 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-meta font-medium text-white bg-sky-600 hover:bg-sky-700 disabled:opacity-60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300"
          >
            <RefreshCw size={13} aria-hidden="true" className={rechecking ? 'animate-spin motion-reduce:animate-none' : undefined} />
            {rechecking ? 'Checking…' : 'Re-check'}
          </button>
        )}
        {canSend && (
          <button
            type="button"
            onClick={sendAgain}
            disabled={sendState !== 'idle'}
            data-setup-send-again
            className="mt-3 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-meta font-medium text-white bg-sky-600 hover:bg-sky-700 disabled:opacity-60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300"
          >
            {sendState === 'sending' ? (
              <Loader2 size={13} aria-hidden="true" className="animate-spin motion-reduce:animate-none" />
            ) : sendState === 'sent' ? (
              <Check size={13} aria-hidden="true" />
            ) : (
              <RotateCcw size={13} aria-hidden="true" />
            )}
            {sendState === 'sending' ? 'Sending…' : sendState === 'sent' ? 'Sent again' : 'Send again'}
          </button>
        )}
        {!works && !ollama && (
          <button
            type="button"
            onClick={() => (signedOut ? onOpenAccounts(signedOut.profileId) : onOpenAccounts())}
            data-setup-accounts
            className="mt-3 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-meta font-medium text-white bg-sky-600 hover:bg-sky-700 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300"
          >
            <KeyRound size={13} aria-hidden="true" />
            {signedOut ? fixAccountLabel(signedOut) : 'Add an account'}
          </button>
        )}
      </div>
    </div>
  );
};
