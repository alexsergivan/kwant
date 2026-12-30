// Replies that ended without an answer: cut off by a restart (system note with
// `turn_interrupted` meta), stopped by the stall watchdog (the bot's own message with
// `turn_stalled` meta) or failed (the bot's own message with `turn_failed` meta, 0.9.5). Each gets
// a notice with Retry, which resends the person's message.
import type { ChatMessage } from './components/ChatView';
import { AttachmentRef, parseAttachments } from './attachments';
import { parseMetaObject } from './questions';
import { isIsolationNotice } from './isolationNotice';

export interface Interruption {
  kind: 'restart' | 'stall' | 'failed';
  botName: string;
  /** Seconds of silence before the watchdog stopped the reply (stall only). */
  secs?: number;
  /** What went wrong, in the saved message's own words without its "⚠️ [Bot]" tag (failed, and a restart mid outward step). */
  detail?: string;
  /**
   * 0.9.5: the restart cut off a step that reaches outside (a send, a post, a push, a payment). It may
   * already have gone out, so there's no Retry (that resends the whole request): the notice asks the
   * person to tell the bot in the chat whether to do it again.
   */
  outwardStep?: string;
  /** #1798: every account kwant tried gave up, and the last one needs a new key or a sign-in. The notice's
   * main action fixes that account (Apps & accounts, at it); Retry comes second. */
  account?: GaveUpAccount;
  /** The turn lost its sign-in before it did anything, and kwnt keeps the person's message (see {@link keptMessage}). */
  kept?: KeptMessage;
  /** What else that message waits for (see {@link keptHold}). */
  hold?: KeptHold;
}

/** What became of a message that met a signed-out account (`parked` in its card's meta, from
 * src/server/kept_messages.rs): `waiting` for a sign-in, or `ran` once its own turn started. */
export type KeptMessage = 'waiting' | 'ran';

/** `undefined`: nothing answers the message by itself, so the person can send it again. */
export const keptMessage = (m: Record<string, unknown> | null | undefined): KeptMessage | undefined =>
  m?.parked === 'waiting' || m?.parked === 'ran' ? m.parked : undefined;

/** What a waiting message waits for besides an account that works (`parked_for`, from the same place),
 * as the end of "answers your message when …". */
export const HELD_UNTIL = {
  spend_stopped: "today's spending stop lifts",
  bot_budget: 'you raise its monthly budget or press Continue this month',
  space_moving: "this space's move is over, if the space still runs here",
  space_moved: 'this space is back on this computer',
} as const;
export type KeptHold = keyof typeof HELD_UNTIL;

export const keptHold = (m: Record<string, unknown> | null | undefined): KeptHold | undefined =>
  keptMessage(m) === 'waiting' && typeof m?.parked_for === 'string' && Object.prototype.hasOwnProperty.call(HELD_UNTIL, m.parked_for)
    ? (m.parked_for as KeptHold)
    : undefined;

export interface GaveUpAccount {
  profileId: string;
  name: string;
  fix: 'update_key' | 'sign_in';
}

/** The account a gave-up reply's meta names (`gave_up: true, account: {profile_id, name, fix}`), or undefined. */
export function gaveUpAccount(m: Record<string, unknown> | null | undefined): GaveUpAccount | undefined {
  return m?.gave_up === true ? namedAccount(m.account) : undefined;
}

/** A saved `account: {profile_id, name, fix}`, or undefined when it names none. */
export function namedAccount(raw: unknown): GaveUpAccount | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const a = raw as Record<string, unknown>;
  if (typeof a.profile_id !== 'string' || !a.profile_id) return undefined;
  return {
    profileId: a.profile_id,
    name: typeof a.name === 'string' ? a.name : '',
    fix: a.fix === 'sign_in' ? 'sign_in' : 'update_key',
  };
}

/** The gave-up notice's main button: what fixes the account. */
export const fixAccountLabel = (a: GaveUpAccount): string => (a.fix === 'sign_in' ? 'Sign in again' : 'Update key');

/** A failed reply's text without its leading "⚠️ [Bot] " tag. */
export function failedDetail(text: string, botName: string): string {
  const t = text.trim().replace(/^⚠️\s*/u, '');
  const tag = `[${botName}] `;
  return (t.startsWith(tag) ? t.slice(tag.length) : t.replace(/^\[[^\]\n]{1,80}\] /, '')).trim();
}

// Rows saved before the watchdog tagged its message with `turn_stalled` meta carry only this text.
const STALL_RE = /^⚠️ \[(.+?)\] The model sent nothing for (\d+) s, so this reply was stopped\./;

export function parseInterruption(msg: ChatMessage): Interruption | null {
  if (msg.sender_role === 'system') {
    const m = parseMetaObject(msg.meta);
    if (m?.kind !== 'turn_interrupted' || m.interrupted !== true) return null;
    const name = typeof m.kwant_name === 'string' && m.kwant_name.trim() ? m.kwant_name : 'The bot';
    if (typeof m.outward_step === 'string' && m.outward_step) {
      return { kind: 'restart', botName: name, outwardStep: m.outward_step, detail: msg.text.trim() || undefined };
    }
    return { kind: 'restart', botName: name };
  }
  if (msg.sender_role === 'kwant') {
    const m = parseMetaObject(msg.meta);
    if (m?.kind === 'turn_stalled') {
      if (m.stalled !== true) return null;
      const name = typeof m.kwant_name === 'string' && m.kwant_name.trim() ? m.kwant_name : msg.sender_id || 'The bot';
      const secs = typeof m.stall_secs === 'number' && m.stall_secs > 0 ? m.stall_secs : undefined;
      return { kind: 'stall', botName: name, secs };
    }
    // 0.9.5: a reply that failed (a driver error, the model gave up): Retry like the others
    if (m?.kind === 'turn_failed') {
      const name = typeof m.kwant_name === 'string' && m.kwant_name.trim() ? m.kwant_name : msg.sender_id || 'The bot';
      const detail = failedDetail(msg.text, name);
      const account = gaveUpAccount(m);
      const kept = keptMessage(m);
      const hold = keptHold(m);
      return { kind: 'failed', botName: name, detail: detail || undefined, ...(account ? { account } : {}), ...(kept ? { kept } : {}), ...(hold ? { hold } : {}) };
    }
    const s = STALL_RE.exec(msg.text.trim());
    if (s) return { kind: 'stall', botName: s[1], secs: Number(s[2]) };
  }
  return null;
}

export function interruptionText(i: Interruption): string {
  if (i.kind === 'failed') {
    if (i.kept === 'ran') return `${pickedUp(i.botName)}. ${WAITED}`;
    const what = i.detail || `${i.botName} couldn't finish this reply.`;
    return i.kept ? `${what} Your message is kept. ${i.botName} answers it when an account works again${i.hold ? ` and ${HELD_UNTIL[i.hold]}` : ''}.` : what;
  }
  if (i.outwardStep) return i.detail || `${i.botName}'s reply was cut off when the app restarted, in the middle of a step that may already have gone out. Tell ${i.botName} in the chat whether to do it again.`;
  return i.kind === 'restart'
    ? `${i.botName}'s reply was cut off when the app restarted.`
    : i.secs
      ? `${i.botName} sent nothing for ${i.secs} s, so the reply was stopped.`
      : `${i.botName} went quiet, so the reply was stopped.`;
}

/** A kept message whose own turn started (`ran`), on the sign-in card and on the failed reply. */
export const pickedUp = (botName: string): string => `${botName} picked up your message`;
export const WAITED = 'It waited until an account worked again.';

export interface RetryTarget {
  text: string;
  attachments: AttachmentRef[];
}

/**
 * The message Retry would resend, keyed by notice id. Only the newest notice gets one, and only
 * while the person hasn't written since: after that it was already retried or moved past. None for a
 * message kwnt keeps or already answered ({@link keptMessage}), or one the bot replied to since.
 */
export function retryTargets(messages: ChatMessage[]): Map<string, RetryTarget> {
  const out = new Map<string, RetryTarget>();
  const replied = new Set<string>();
  for (let i = messages.length - 1; i >= 0; i--) {
    const msg = messages[i];
    if (msg.sender_role === 'user') return out;
    // Isolation refusals and the request limit end a reply too (agents-in-vm notices 1–7).
    const parsed = parseInterruption(msg);
    // #1798: a "can't answer yet" setup card sends the message again too, once an account works.
    const meta = msg.sender_role === 'kwant' ? parseMetaObject(msg.meta) : null;
    const setup = meta?.kind === 'setup_needed';
    if (!parsed && !setup && !isIsolationNotice(msg)) {
      if (msg.sender_role === 'kwant') replied.add(msg.sender_id);
      continue;
    }
    if (keptMessage(meta) || (setup && replied.has(msg.sender_id))) return out;
    // A step that may already have gone out is never resent blindly: no Retry (0.9.5)
    if (parsed?.outwardStep) return out;
    for (let j = i - 1; j >= 0; j--) {
      const prev = messages[j];
      if (prev.sender_role !== 'user') continue;
      const attachments = parseAttachments(prev.meta);
      if (prev.text.trim() || attachments.length) out.set(msg.id, { text: prev.text, attachments });
      break;
    }
    return out;
  }
  return out;
}

export type RetryState = 'idle' | 'sending' | 'sent';

/**
 * One Retry click: sends only from `idle`, holds `sending` until the send settles, then `sent`,
 * or back to `idle` if it failed so the person can try again. Returns whether it sent.
 */
export async function runRetryOnce(
  lock: { current: RetryState },
  target: RetryTarget,
  send: (target: RetryTarget) => void | Promise<unknown>,
  setState: (s: RetryState) => void,
): Promise<boolean> {
  if (lock.current !== 'idle') return false;
  lock.current = 'sending';
  setState('sending');
  try {
    await send(target);
    lock.current = 'sent';
    setState('sent');
    return true;
  } catch {
    lock.current = 'idle';
    setState('idle');
    return false;
  }
}

/** 0.9.5: an approval card that expired unanswered, so its step didn't run; Retry asks again. */
export interface ExpiredApproval {
  approvalId: string;
  botName: string;
  toolName: string | null;
}

export function parseExpiredApproval(msg: ChatMessage): ExpiredApproval | null {
  if (msg.sender_role !== 'system') return null;
  const m = parseMetaObject(msg.meta);
  if (m?.kind !== 'approval_expired' || typeof m.approval_id !== 'string' || !m.approval_id) return null;
  const name = typeof m.kwant_name === 'string' && m.kwant_name.trim() ? m.kwant_name : 'The bot';
  return { approvalId: m.approval_id, botName: name, toolName: typeof m.tool_name === 'string' ? m.tool_name : null };
}

/** kwnt's own notes (sender "system"): drawn as a notice line, never as a bot's reply. */
export const isSystemNotice = (msg: ChatMessage) => msg.sender_role === 'system';
