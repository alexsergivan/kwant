// 22i "a Needs-attention row always shows what it needs": where a row (or its Inbox card) lands, the
// one action that resolves it, and which open asks belong in the chat on screen (the "Needs you"
// strip above the composer). Pure, so the node tests cover them without a DOM.
import { awayTarget, type AwayItem } from './away';
import { OUTAGE_STOPPED_HINT, stoppedByOutage } from './browserOutage';
import { otherSenderLabel } from './agentConnections';
import { parseAttachments } from './attachments';
import type { ChatMessage } from './components/ChatView';
import { parseInterruption, retryTargets, type RetryTarget } from './interruptions';
import { isolationCard, parseIsolationFailed } from './isolationNotice';
import { parseMetaObject } from './questions';
import { runAgainId } from './routineRunAgain';
import { phaseOf, type PrepushCard } from './dev/prepush';
import { plainError, plainLine, type PlainError } from './plainWords';
import { checkLine, needsYouRows } from './chatsTab';

/** What resolves an item. Servers with Lin's 22i part send it as `action`; older ones get it inferred. */
export type AskAction = 'retry' | 'continue' | 'ask_again' | 'answer' | 'decide' | 'browser' | 'tools' | 'run_again' | 'reply' | 'check';

/** The start of a reply that ended blocked on the person (`BLOCKED_PREFIX` in src/server/waiting.rs). */
const BLOCKED_PREFIX = /^Blocked:\s/;

/**
 * bot-remembers-minors (d): a bot's reply that ended "Blocked: …" waiting for something only the person
 * knows (opening hours, a price). The server lists it as a stop with Retry, but sending the same message
 * again only gets the same answer: the person has to write back. A restart, a stall, an expired approval,
 * a paused chain or a browser step is not one of these and keeps its own button.
 */
export function isBlockedOnPerson(item: { kind: string; retry?: unknown; human_step_id?: string | null; title?: string | null; summary?: string | null; prepush_hold?: unknown }): boolean {
  // A hold its pre-push card already shows is chosen on the card, not answered in the message box (errors-said-once B3).
  if (item.kind !== 'stopped' || item.human_step_id || item.prepush_hold) return false;
  if (item.retry && typeof item.retry === 'object' && (item.retry as { type?: unknown }).type) return false;
  return BLOCKED_PREFIX.test((item.summary ?? '').trim()) || BLOCKED_PREFIX.test((item.title ?? '').trim());
}

/** The composer's placeholder while a bot waits on the person's answer (bot-remembers-minors d). */
/** Round 2 (Mira): on a phone the strip's primary button has about 192 px at 390, so a bot name over 12 characters
 *  reads just "Answer" there (the card's header already names the bot). The aria-label keeps "Answer <bot>". */
export const REPLY_NAME_MAX_PHONE = 12;
export const replyButtonLabel = (bot: string, phone = false): string =>
  phone && bot.trim().length > REPLY_NAME_MAX_PHONE ? ACTION_LABEL.reply : actionName('reply', bot);

export const replyPlaceholder = (bot: string): string => `Answer ${bot.trim() || 'the bot'}…`;

const ACTIONS: ReadonlySet<string> = new Set(['retry', 'continue', 'ask_again', 'answer', 'decide', 'browser']);

/** The kinds an ask in a chat can be: these get a strip and land on their message. */
const ASK_KINDS: ReadonlySet<string> = new Set(['question', 'approval', 'stopped']);

export const isAsk = (item: Pick<AwayItem, 'kind'>): boolean => ASK_KINDS.has(item.kind);

/** Shown in the strip: every Needs-you item that lives in a chat, except a sign-in to redo (its fix is in the Inbox). */
export const onStrip = (item: Pick<AwayItem, 'kind'>): boolean => item.kind !== 'connection';

/**
 * The one action for an item: the server's `action` when it sends a known one, else from its kind.
 * A stopped item resumes by Ask again (an approval that expired), Continue (a paused chain), the
 * browser step it waits on, or Retry (resend the person's message).
 */
export function askAction(
  item: Pick<AwayItem, 'kind' | 'retry' | 'human_step_id'> & { action?: unknown; task_id?: string | null; status?: string; routine_id?: unknown; fix_in?: unknown; title?: string | null; summary?: string | null; prepush_hold?: unknown },
): AskAction | null {
  // errors-said-once B3: the hold is decided on its pre-push card, so the one button goes there.
  if (item.prepush_hold) return 'check';
  // 0.9.55 (#1262): a step whose fix is in Tools › MCP servers (the bot's tools for the site can't connect) opens Tools, never the browser
  if (item.kind === 'stopped' && item.human_step_id && item.fix_in === 'tools') return 'tools';
  // routine-run-again: a failed routine run that names its routine starts it again, whatever the server's `action`.
  if (typeof item.status === 'string' && runAgainId({ kind: item.kind, status: item.status, routine_id: item.routine_id })) return 'run_again';
  // Stuck work has no card to go to, though the server says `decide`: the strip says why, and Mark handled clears it.
  if (isStuck(item)) return null;
  // A failed hand-off or run retries only through its board task (#700, Ada): no task_id, no Retry,
  // whatever the server says; the person asks the bot again in the thread.
  if (isHandOff(item) && !item.task_id && (item.action === 'retry' || item.action === undefined)) return null;
  // A reply blocked on the person's answer: they answer in the chat, whatever the server's `action` says.
  if (isBlockedOnPerson(item)) return 'reply';
  if (typeof item.action === 'string' && ACTIONS.has(item.action)) return item.action as AskAction;
  // A 22i server says "nothing resolves it" with an explicit null: only Done, clear it.
  if (item.action === null) return null;
  switch (item.kind) {
    case 'question':
      return 'answer';
    case 'approval':
      return 'decide';
    case 'stopped': {
      const r = item.retry;
      if (r && r.type === 'approval' && r.approval_id) return 'ask_again';
      if (r && r.type === 'continue') return 'continue';
      if (item.human_step_id) return 'browser';
      return 'retry';
    }
  }
  return null;
}

/** A hand-off or routine run (a failed one is pinned as a rank-2 row and shown on its thread's strip). */
export const isHandOff = (item: Pick<AwayItem, 'kind'>): boolean => item.kind === 'delegation' || item.kind === 'routine_run';

/** A hand-off, or a team's change, that is stuck (never an approval, whatever the server's `action`). */
export const isStuck = (item: Pick<AwayItem, 'kind'> & { status?: string }): boolean => isHandOff(item) && item.status === 'stuck';

/** The server's words for a hand-off that is only taking long (`fallback_summary`, src/server/away.rs). A stuck change has a line of its own. */
export const STILL_RUNNING = 'Still running with no result yet';

/** The action's button words (design.md §2, final copy). */
export const ACTION_LABEL: Record<AskAction, string> = {
  retry: 'Retry',
  continue: 'Continue',
  ask_again: 'Ask again',
  answer: 'Go to the question',
  decide: 'Go to the approval',
  browser: 'Open the browser step',
  tools: 'Open Tools',
  run_again: 'Run again',
  // The strip shows "Answer <bot>" (actionName); this is the word without a name.
  reply: 'Answer',
  check: 'Open the check',
};

/** The pressed button's words while its request runs (only the actions that resolve the ask). */
export const BUSY_LABEL: Partial<Record<AskAction, string>> = { retry: 'Retrying…', continue: 'Continuing…', ask_again: 'Asking…', run_again: 'Starting…' };

/** Actions that resolve the ask (the strip waits on the server); the rest only take the person to it. */
export const RESOLVES: ReadonlySet<AskAction> = new Set(['retry', 'continue', 'ask_again', 'run_again']);

const failed = (item: Pick<AwayItem, 'status'>) => item.status === 'failed' || item.status === 'interrupted' || item.status === 'error';

/** The short line, also under a routine's row in Routines (RoutinesPanel's `RoutineRow`). */
export const CHECK_LINE = 'Check whether it went through before you run it again.';
const CHECK_WHY = 'It may have sent, posted or paid for something.';
/** The server's sentence for a routine run to check before running it again (`CHECK_FIRST`, src/server/away.rs). */
export const CHECK_FIRST = `${CHECK_LINE} ${CHECK_WHY}`;

/** Whether an item is that run: the person checks first, then runs it again (Mira's words). `incomplete` is the server's other failed status. */
export const checkFirst = (item: Pick<AwayItem, 'kind' | 'status'> & Partial<Pick<AwayItem, 'summary'>>): boolean =>
  item.kind === 'routine_run' && (failed(item) || item.status === 'incomplete') && item.summary === CHECK_FIRST;

/** The strip's kind word, the same words as the sidebar tooltip (design.md §2, §4). */
export function askKind(item: Pick<AwayItem, 'kind' | 'status'> & Partial<Pick<AwayItem, 'cause'>>, action: AskAction | null): string {
  // BR-03: a run the browser outage stopped is "Stopped", never Stuck or Failed (it reaches the strip only once it's back).
  if (stoppedByOutage(item)) return 'Stopped';
  switch (action) {
    case 'retry':
      return failed(item) ? 'Failed' : 'Stopped';
    case 'continue':
      return 'Paused';
    case 'ask_again':
      return 'Approval ran out';
    case 'answer':
      return 'Question';
    case 'decide':
      return 'Approval';
    case 'browser':
      return 'Browser step';
    case 'tools':
      return 'Tools step';
    case 'reply':
      return 'Waiting for your answer';
    case 'check':
      return 'Push on hold';
  }
  return failed(item) ? 'Failed' : 'Stuck';
}

/** Whether Retry waits for the person's own check: a step may already have gone out, and Retry would send it twice. */
export const checkBeforeRetry = (item: Partial<Pick<AwayItem, 'check_question'>>, action: AskAction | null): boolean => action === 'retry' && item.check_question === true;

/** The strip's hint under the line: what the button does, so pressing it is never a guess. */
export function askHint(item: Pick<AwayItem, 'kind' | 'status'> & Partial<Pick<AwayItem, 'cause' | 'prepush_hold' | 'summary' | 'check_question'>>, action: AskAction | null, bot: string, clearable = true): string {
  // The check comes before every other hint for a failed run, also when the browser outage stopped it.
  if (checkFirst(item)) {
    if (action === 'run_again') return `${CHECK_WHY} ${clearable ? 'If it went through, mark it handled. If not, run it again here.' : 'If it didn’t go through, run it again here.'}`;
    if (!action && clearable) return `${CHECK_WHY} If it went through, mark it handled. If not, press Run now on it in Routines.`;
  }
  if (checkBeforeRetry(item, action)) {
    return clearable ? `If it went through, mark it handled. If not, Retry sends your last message to ${bot} again.` : `If it didn’t go through, Retry sends your last message to ${bot} again.`;
  }
  // BR-03 (design 02): the browser is back and kwant didn't resume the run; Run again can work now.
  if (action === 'run_again' && stoppedByOutage(item)) return OUTAGE_STOPPED_HINT;
  // No button and nothing to clear it with: it clears on its own once handled (Mira's fix 4).
  if (!action && !clearable) return `Write to ${bot} in the chat. This clears once it’s handled.`;
  if (!action && isStuck(item) && item.summary) {
    if (item.summary === STILL_RUNNING) return `This clears by itself once ${bot} finishes. Write here to ask how it’s going.`;
    // The line may already say to write in the chat; the hint doesn't say it twice.
    return `${/\bwrite in the chat\b/i.test(item.summary) ? '' : `Write to ${bot} here to go on. `}Mark handled only hides this.`;
  }
  // design.md §2 "no action", for a hand-off: the bot is asked again where the strip shows (its thread, else its chat).
  // A failed routine run never lives in a thread, and asking the bot again doesn't re-run it (Mira, round 2).
  if (!action && item.kind === 'routine_run' && failed(item)) return 'There’s no button for this one. Press Run now on it in Routines, or mark it handled once it’s done.';
  if (!action && isHandOff(item) && failed(item)) return `There’s no button for this one. Ask ${bot} again here, or mark it handled once it’s done.`;
  switch (action) {
    case 'run_again':
      return clearable ? 'Run it again here, or mark it handled once it’s done.' : 'Run again starts the routine again now.';
    case 'retry':
      return failed(item) ? 'Retry runs it again from the start.' : `Retry sends your last message to ${bot} again.`;
    case 'continue':
      return `Continue picks up where ${bot} stopped. Nothing is sent again.`;
    case 'ask_again':
      return 'Ask again starts a new turn. Nothing runs until you say yes.';
    case 'answer':
      return 'Answer it on the card in the chat.';
    case 'decide':
      return 'Allow or Deny it on the card in the chat.';
    case 'browser':
      return `Do it in ${bot}’s browser, then press Done there.`;
    case 'tools':
      return 'Fix it in Tools, then press Done on its card in the chat.';
    case 'reply':
      return `Write it in the message box and send it. ${bot} carries on from there.`;
    case 'check':
      return holdHint(item.prepush_hold?.choices ?? null, bot);
  }
  return `There’s no button for this one. Write to ${bot}, or mark it handled once it’s done.`;
}

/** Run again while the routine is still running: nothing new started, and that is not an error (Mira's design check). */
export const RUN_AGAIN_SKIPPED = 'It’s already running, so nothing new started. Mark this handled once that run is done.';

/** The action button's accessible name: its words plus whose ask it is (design.md §5). */
export function actionName(action: AskAction, bot: string): string {
  switch (action) {
    case 'retry':
      return `Retry ${bot}’s reply`;
    case 'continue':
      return `Continue ${bot}’s reply`;
    case 'ask_again':
      return `Ask ${bot} again`;
    case 'answer':
      return `Go to ${bot}’s question`;
    case 'decide':
      return `Go to ${bot}’s approval`;
    case 'browser':
      return `Open ${bot}’s browser step`;
    case 'tools':
      return `Open Tools to fix ${bot}’s tools`;
    case 'run_again':
      return `Run ${bot}’s routine again`;
    case 'reply':
      return `Answer ${bot}`;
    case 'check':
      return `Open the check on ${bot}’s push`;
  }
}

/** A Retry that stopped on purpose, so nothing went out twice. Not a failure: pressing it again isn't the way on. */
export class RetryStopped extends Error {}

/**
 * A failed press in plain words (errors-once IR-04/IR-18): plainError() picks the headline, a server sentence written
 * for people stays as the reason, and raw text ("database is locked", HTTP codes) goes behind Show details. The
 * strip's own button is the one retry, so the words never name a second one.
 */
export function failPlain(what: AskAction | 'dismiss', err: unknown, bot: string): PlainError {
  const verb =
    what === 'dismiss' ? 'mark it handled' : what === 'continue' ? 'continue' : what === 'ask_again' ? 'ask again' : what === 'run_again' ? 'run it again' : 'retry';
  const p = plainError(err ?? '', { what: verb });
  if (what === 'dismiss' || p.tone !== 'bad' || err instanceof RetryStopped) return p;
  const tail = `If it keeps failing, write to ${bot}.`;
  return { ...p, why: p.why ? `${p.why} ${tail}` : tail };
}

/** failPlain() as one line (headline and reason), for a title or a test. */
export function failLine(what: AskAction | 'dismiss', err: unknown, bot: string): string {
  return plainLine(failPlain(what, err, bot));
}

/** The ask's full line: the item's own title, whole; its summary when the title is empty or was cut for a row. */
export function askLine(item: Pick<AwayItem, 'kind' | 'title' | 'summary' | 'question' | 'prepush_hold' | 'kwant_name' | 'check_question' | 'check_noun'>): string {
  // errors-said-once B3: the card says what holds the push; this only points there (no card id, no engine text).
  if (item.prepush_hold) return holdLine(item.kwant_name, item.prepush_hold.branch);
  const t = (s?: string | null) => (s ?? '').trim();
  const title = t(item.title);
  const summary = t(item.summary);
  if (item.kind === 'approval' && t(item.question)) return t(item.question);
  // The kind word sits right above the line, so the line doesn't say it again (Mira's fix 1).
  const bare = (x: string) => {
    const rest = x.replace(/^(Failed|Stuck|Stopped|Paused)\s*:\s*/i, '');
    return rest === x || !rest ? x : rest.charAt(0).toUpperCase() + rest.slice(1);
  };
  if (!title) return bare(summary);
  // Something to check first: the title is cut in its middle, and the row says only the question, so this says it all.
  if (checkLine(item)) return summary;
  // A title cut for one row ("The model sent nothing for 120 s, so…") gives way to the whole sentence.
  const cut = /(…|\.\.\.)$/.test(title);
  if (cut && summary && summary.length > title.length) return bare(summary);
  return bare(title);
}

/** The advice a stopped notice ends with (`src/server/stopped.rs`, `too_late` in `kept_messages.rs`), which the band's hint already gives by its button. */
const RETRY_IN_CHAT = /\s*(?:Retry in the chat sends your message again|Send it again in the chat)\.\s*$/;

/**
 * The band's line: the whole line, minus a trailing "Retry in the chat…" when the band has its own Retry (33h, minor d).
 * A run to check first says so after the routine's name; `askLine` keeps the short name for the sidebar's tooltip.
 * Stuck work says why: a change's own line names the change, a long hand-off's doesn't, so its title goes first.
 */
export function bandLine(item: Pick<AwayItem, 'kind' | 'status' | 'title' | 'summary' | 'question' | 'prepush_hold' | 'kwant_name' | 'check_question' | 'check_noun'>, action: AskAction | null): string {
  if (checkFirst(item)) {
    const name = (item.title ?? '').trim();
    return name ? `${name}: ${CHECK_LINE.charAt(0).toLowerCase()}${CHECK_LINE.slice(1)}` : CHECK_LINE;
  }
  const why = isStuck(item) ? (item.summary ?? '').trim() : '';
  if (why) {
    const name = (item.title ?? '').trim();
    return why === STILL_RUNNING && name ? `${name}: ${why.charAt(0).toLowerCase()}${why.slice(1)}` : why;
  }
  const line = askLine(item);
  if (action !== 'retry') return line;
  const cut = line.replace(RETRY_IN_CHAT, '');
  return cut ? cut : line;
}

/** The place a chat is: what the pane shows now, or where an item lives. */
export type Here = { thread: string; kwant: string } | { channel: string } | { direct: string };

/** Lookups for the message an item's card sits in, when the item doesn't name it. */
export interface OpenLookups {
  /** An open question's card message (`questions[id].message_id`). */
  questionMessage?: (questionId: string) => string | null | undefined;
  /** An open browser step's card message (`humanSteps[id].message_id`). */
  stepMessage?: (stepId: string) => string | null | undefined;
}

/** Where a row opens and what it rings there. `focus` is a message id, or an approval's card id. */
export interface OpenTarget {
  channel_id: string | null;
  kwant_id: string;
  thread_id: string | null;
  focus: string | null;
  focusKind: 'approval' | 'question' | 'browser_step' | 'message' | null;
}

/**
 * Every Needs-attention row and its Inbox card: the exact conversation (thread, channel or direct)
 * and the item's own message to scroll to and ring. Before 22i only approvals named their card.
 */
export function openTarget(item: AwayItem, look: OpenLookups = {}): OpenTarget {
  const t = awayTarget(item);
  const place = {
    channel_id: 'channel' in t ? t.channel : null,
    kwant_id: 'thread' in t ? t.kwant : 'direct' in t ? t.direct : item.kwant_id,
    thread_id: 'thread' in t ? t.thread : null,
  };
  const msg = item.message_id || null;
  if (item.kind === 'approval') return { ...place, focus: item.id, focusKind: 'approval' };
  if (item.kind === 'question') {
    const m = msg ?? look.questionMessage?.(item.id) ?? null;
    return { ...place, focus: m, focusKind: m ? 'question' : null };
  }
  if (item.kind === 'stopped') {
    const m = msg ?? (item.human_step_id ? look.stepMessage?.(item.human_step_id) : null) ?? null;
    return { ...place, focus: m, focusKind: m ? (item.human_step_id ? 'browser_step' : 'message') : null };
  }
  return { ...place, focus: msg, focusKind: msg ? 'message' : null };
}

/**
 * 22x: where to load the messages around an ask that is older than the chat's latest page. A thread
 * has its own route (it answers `around` like the chat route since 22x); a channel or direct chat
 * uses the chat route. `ctx` is the chat the window belongs to (the open thread's id, or the
 * channel's or bot's), so it shows only while that chat is on screen.
 */
export function askWindowUrl(t: Pick<OpenTarget, 'channel_id' | 'kwant_id' | 'thread_id'>, focus: string): { ctx: string; url: string } {
  const around = `around=${encodeURIComponent(focus)}`;
  if (t.thread_id) return { ctx: t.thread_id, url: `/api/threads/${encodeURIComponent(t.thread_id)}/messages?${around}` };
  const ctx = t.channel_id ?? t.kwant_id;
  return { ctx, url: `/api/channels/${encodeURIComponent(ctx)}/messages?${around}` };
}

/**
 * Loads the window around an ask's message. `null` when it can't be shown: the load failed, the
 * server said it isn't in that chat, or (an older server's thread route ignores `around`) the
 * window it sent doesn't hold the message.
 */
export async function loadAskWindow<M extends { id: string }>(
  t: Pick<OpenTarget, 'channel_id' | 'kwant_id' | 'thread_id'>,
  focus: string,
  get: (url: string) => Promise<Pick<Response, 'ok' | 'json'>> = (url) => fetch(url),
): Promise<{ ctx: string; messages: M[] } | null> {
  const { ctx, url } = askWindowUrl(t, focus);
  try {
    const res = await get(url);
    if (!res.ok) return null;
    const messages: unknown = await res.json();
    if (!Array.isArray(messages) || !messages.some((m: M) => m?.id === focus)) return null;
    return { ctx, messages: messages as M[] };
  } catch {
    return null;
  }
}

/** Whether an item lives in the chat on screen. */
export function isHere(item: Pick<AwayItem, 'kwant_id' | 'link'>, here: Here | null): boolean {
  if (!here) return false;
  const t = awayTarget(item);
  if ('thread' in here) return 'thread' in t && t.thread === here.thread;
  if ('channel' in here) return 'channel' in t && t.channel === here.channel;
  return 'direct' in t && t.direct === here.direct;
}

/** The open asks in the chat on screen, oldest first (the order the strip steps through), minus any just cleared. */
export function asksHere(waiting: AwayItem[], here: Here | null, cleared: ReadonlySet<string> = new Set()): AwayItem[] {
  const ts = (i: AwayItem) => Date.parse(i.timestamp) || 0;
  return waiting.filter((i) => onStrip(i) && !cleared.has(i.id) && isHere(i, here)).sort((a, b) => ts(a) - ts(b) || a.id.localeCompare(b.id));
}

/** The strip's eyebrow and its name: "Quant needs you" for one, "2 things need you" for more. */
export const stripHeading = (asks: Pick<AwayItem, 'kwant_name'>[]): string =>
  asks.length > 1 ? `${asks.length} things need you` : `${asks[0]?.kwant_name || 'A bot'} needs you`;

/** Which ask the strip shows after the list changed: the same id if it is still there, else the same place. */
export function stripIndex(asks: Pick<AwayItem, 'id'>[], shownId: string | null, prevIndex: number): number {
  if (!asks.length) return 0;
  const at = shownId ? asks.findIndex((a) => a.id === shownId) : -1;
  if (at >= 0) return at;
  return Math.min(Math.max(0, prevIndex), asks.length - 1);
}

/**
 * Whether the strip offers "Done, clear it": the server's `dismissable` (Lin, #700) when it sends one;
 * older servers leave it out and every ask keeps the button (its 404 says the version can't clear it).
 */
export const canClear = (item: Pick<AwayItem, 'dismissable'>): boolean => (typeof item.dismissable === 'boolean' ? item.dismissable : true);

/**
 * A dismiss refused with 409 because the ask has its own answer, which tells the bot (#700): the button
 * the strip switches to instead. Anything else is an error.
 */
export function switchFor(code: string | null | undefined, item?: { fix_in?: unknown } | null): AskAction | null {
  switch (code) {
    case 'use_question_answer':
      return 'answer';
    case 'use_approval_decide':
    case 'use_watch_decide':
      return 'decide';
    case 'use_step_decline':
      // 0.9.55: a Tools step's card is answered after fixing Tools, not in the browser
      return item?.fix_in === 'tools' ? 'tools' : 'browser';
  }
  return null;
}

/** The kind the dismiss body names (#700 takes the item's kind from /api/away; a browser step is "browser"). */
export const dismissKind = (item: Pick<AwayItem, 'kind' | 'human_step_id'>): string => (item.kind === 'stopped' && item.human_step_id ? 'browser' : item.kind);

/**
 * Where Retry goes. There is no `POST /api/waiting/:id/retry` (#700 won't add one):
 * - an approval that ran out asks again (`POST /api/approvals/:id/retry`);
 * - a failed task or routine run that names its task retries it (`POST /api/tasks/:id/retry`);
 * - a stopped turn or a reply sends the person's last message again, as the server's notice says, which
 *   closes the item with reason `person_wrote`;
 * - a failed hand-off or run with no task to retry: null (the strip says to write to the bot).
 */
export type RetryRoute = { via: 'approval'; id: string } | { via: 'task'; id: string } | { via: 'resend' };
export function retryRoute(item: Pick<AwayItem, 'kind' | 'retry' | 'task_id'>): RetryRoute | null {
  if (item.retry && item.retry.type === 'approval' && item.retry.approval_id) return { via: 'approval', id: item.retry.approval_id };
  if (item.kind === 'delegation' || item.kind === 'routine_run') return item.task_id ? { via: 'task', id: item.task_id } : null;
  return { via: 'resend' };
}

/**
 * SSE `waiting_updated` (#700): an item that closed leaves Needs attention and the strip at once,
 * without waiting for the refetch. `closedId` is the closed item's id, or null when the event isn't a
 * close (an open item: the refetch picks it up); `dropClosed` returns the same list when it has no such item.
 */
export function closedId(data: unknown): string | null {
  const item = (data as { item?: { id?: unknown; status?: unknown } } | null)?.item;
  return item && item.status === 'closed' && typeof item.id === 'string' && item.id ? item.id : null;
}
export function dropClosed<T extends { id: string }>(list: T[], id: string | null): T[] {
  if (!id || !list.some((i) => i.id === id)) return list;
  return list.filter((i) => i.id !== id);
}

/**
 * What the strip's Retry sends again for a stopped turn or a reply: the notice's
 * own Retry target when the notice is loaded (none when a step may already have gone out), else the
 * person's newest message in this chat, which is what Retry in the chat resends.
 *
 * `asksFirst`: the item asks the person to check a step (`check_question`), so the server asks before it sends
 * anything. Its notice never has a target of its own; the person's newest message before it goes again. None once they
 * wrote after it: that closed the item, so nothing would ask. A bot's message there doesn't close it.
 */
export function resendTarget(messages: ChatMessage[], noticeId: string | null | undefined, asksFirst = false): RetryTarget | null {
  const at = noticeId ? messages.findIndex((m) => m.id === noticeId) : -1;
  if (at >= 0 && !asksFirst) return retryTargets(messages).get(messages[at].id) ?? null;
  if (at >= 0 && messages.slice(at + 1).some((m) => m.sender_role === 'user' && parseMetaObject(m.meta)?.sent_by_bot !== true)) return null;
  for (let i = (at >= 0 ? at : messages.length) - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.sender_role !== 'user' || (at >= 0 && otherSenderLabel(m.meta))) continue;
    const attachments = parseAttachments(m.meta);
    if (m.text.trim() || attachments.length) return { text: m.text, attachments };
  }
  return null;
}

/**
 * 29w (Mira's UX pass 0.9.26, fix #2): the strip's asks are exactly one live approval of this chat, so all it
 * says is the approval card's own ask ("Allow or Deny it on the card in the chat"). ChatView then lets the
 * strip step aside while that card's Allow / Deny row is fully on screen; it comes back when the buttons
 * scroll off, another ask joins, or the approval runs out (a stopped item, whose Ask again is the strip's).
 */
export const onlyLiveApproval = (asks: Parameters<typeof askAction>[0][]): boolean =>
  asks.length === 1 && asks[0].kind === 'approval' && askAction(asks[0]) === 'decide';

/**
 * 29w: whether the Needs-you strip steps aside. Its one ask is the live approval and either the card's Allow / Deny
 * row is fully on screen, or the chat still follows the bottom with the card in it. The second half keeps the strip
 * aside through the first 80 px of a slow scroll up: bringing it back there would shrink the chat, the follow pin
 * would snap to the bottom and hide it again, and the reader could not leave the bottom (Rigel, QA round 1).
 */
export const stripStepsAside = (s: {
  strip: boolean;
  onlyApproval: boolean;
  cardInView: boolean;
  followingCard: boolean;
  /** errors-said-once B3 (Mira, fix 1): its one ask is a held push, and that card's button row is on screen, or followed. */
  onlyHold?: boolean;
  holdInView?: boolean;
  followingHold?: boolean;
}): boolean => s.strip && ((s.onlyApproval && (s.cardInView || s.followingCard)) || (!!s.onlyHold && (!!s.holdInView || !!s.followingHold)));

/**
 * A held push the person just let go: its card can say so a moment before its ask closes. The strip was aside for that
 * card, so it waits this long before it takes the ask over. Not longer: an ask that stays open needs the person.
 */
export const HOLD_SETTLE_MS = 1000;

/**
 * #1798 (errors-said-once): the strip's one ask is a stopped turn whose notice in this chat is a gave-up notice with
 * its own Update key and Retry. The notice says it once, where it happened, so the strip steps aside while it's loaded.
 */
export const stripOnlyGaveUpNotice = (
  asks: Array<Pick<AwayItem, 'kind'> & { message_id?: string | null }>,
  messages: ChatMessage[],
): boolean => {
  if (asks.length !== 1 || asks[0].kind !== 'stopped' || !asks[0].message_id) return false;
  const notice = messages.find((m) => m.id === asks[0].message_id);
  return !!notice && !!parseInterruption(notice)?.account;
};

/**
 * isolation-notice-once: the messages behind the strip's stopped asks whose "Claude's sealed box couldn't start" card in
 * this chat says it all and is the place to retry. ChatView leaves such an ask out of the strip while its card is on
 * screen. A card without a Retry of its own (`hasRetry`) doesn't count: the strip has the only one. Once the person has
 * written after the card it does count again, since its Retry goes because it was used.
 */
export const isolationCardAsks = (
  asks: Array<Pick<AwayItem, 'kind'> & { message_id?: string | null }>,
  messages: ChatMessage[],
  hasRetry: (messageId: string) => boolean,
): string[] =>
  asks.flatMap((a) => {
    const at = a.kind === 'stopped' && a.message_id ? messages.findIndex((m) => m.id === a.message_id) : -1;
    const meta = at < 0 ? null : parseIsolationFailed(messages[at]);
    if (!meta) return [];
    const retries = isolationCard(meta, messages[at].text).actions.includes('retry') && hasRetry(messages[at].id);
    return retries || messages.slice(at + 1).some((m) => m.sender_role === 'user') ? [messages[at].id] : [];
  });


/**
 * 30a (Mira's 29w design check, small thing b): the strip offers "Go to the approval" for a live approval of this
 * chat. `asks` are already this chat's (asksHere), so another chat's ask never counts.
 */
export const stripHasLiveApproval = (asks: Parameters<typeof askAction>[0][]): boolean =>
  asks.some((a) => a.kind === 'approval' && askAction(a) === 'decide');

/**
 * 30a: whether ChatView shows its "↓ Approval waiting" pill. It shows while a waiting card's buttons are off screen,
 * except when something else already points at that card: on a phone the working line's "Answer ↑" (0.8.1 F6), and
 * now the Needs-you strip's "Go to the approval", just as "Answer ↑" steps aside for the strip. One pointer per card.
 */
export const approvalPillShows = (s: { offscreen: boolean; waiting: number; phoneAnswerUp: boolean; stripHasApproval: boolean }): boolean =>
  s.offscreen && s.waiting > 0 && !s.phoneAnswerUp && !s.stripHasApproval;

/** errors-said-once B3: the strip's one line for an ask whose pre-push card already shows the hold. */
export const holdLine = (bot: string, branch: string): string =>
  `${bot.trim() || 'The bot'}’s push of ${branch} is waiting on its checks.`;

/** The clear button's words when the ask points at a card: "Done, clear it" read as "clear the hold" (Mira, IR-01 d). */
export const MARK_HANDLED = 'Mark handled';
/** errors-once IR-01/IR-19: every ask's clear button; `push` for a push its pre-push card holds. */
export const markHandledName = (bot: string, push = true): string => `Mark handled. Hides this, doesn’t answer ${bot}${push ? ' or push' : ''}.`;
/** The button's visible hint (its title): what pressing it does not do. */
export const markHandledHint = (bot: string, push = false): string => `Hides this. Doesn’t answer ${bot}${push ? ' or push' : ''}.`;

/**
 * errors-once IR-18: the strip here shows a failed routine run with its one Run again, so the chat notices about the
 * same failure don't add a second Retry, and its routine_failed toast isn't shown in this chat.
 */
export const stripOwnsRetry = (asks: readonly AwayItem[]): boolean => asks.some((a) => askAction(a) === 'run_again');

type HoldCard = Pick<PrepushCard, 'id' | 'kwant_id' | 'branch' | 'status' | 'updated_at' | 'needs_you' | 'no_change'> & Partial<Pick<PrepushCard, 'fixing' | 'stopped_without_push'>>;

/**
 * What the held card is doing, from its phase. prepush-bots-fix (Oleks, Dec 14): the card has no "try again" or "run the
 * checks again" any more. `fixing`: the bot owns it (P3, or P7 while kwant re-runs a check); `stuck`: kwant handed it
 * to the person (P4); `stopped`: handed over because the bot stopped without pushing a fix. The hint never asks the person to push anyway or to have the bot try again.
 */
export type HoldChoices = 'fixing' | 'stuck' | 'stopped' | null;
export const holdChoices = (c: HoldCard): HoldChoices => {
  const p = phaseOf(c as PrepushCard);
  if (p === 'P4') return c.stopped_without_push ? 'stopped' : 'stuck';
  if (p === 'P3' || p === 'P7') return 'fixing';
  return null;
};

/** The strip's hint for a held push: says what is happening, never names a button the person has to press. */
export const holdHint = (choices: HoldChoices, bot: string): string =>
  choices === 'fixing'
    ? `${bot.trim() || 'The bot'} is fixing it, and the checks run again by themselves. Nothing to do here.`
    : choices === 'stuck'
      ? 'The bots couldn’t clear it. Its check card says what is stuck.'
      : choices === 'stopped'
        ? `${bot.trim() || 'The bot'} stopped without pushing a fix. Its check card says what’s still open.`
        : 'See it on its check card.';

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/**
 * The branch as a whole name in the text (Rigel F1): "main" is not in "remains", and "feat/x" is not in "feat/x-2".
 * A trailing full stop still ends it. A branch only counts when the text is about a push at all.
 */
export const namesBranch = (text: string, branch: string): boolean =>
  branch.length >= 3 &&
  /\bpush/i.test(text) &&
  new RegExp(`(?<![\\w./-])${escapeRe(branch)}(?![\\w/-]|\\.[\\w-])`).test(text);

/**
 * errors-said-once B3 (review-runs-elsewhere brief, Oleks Dec 7): the pre-push card an ask is about, when that card is
 * holding the push (blocked or failed) and so already says it. The bot's own "Blocked: the push of <branch> is held by
 * pre-push card pp_…" is then a second copy. It matches the bot's card that the ask names by id or branch; an ask that
 * only says "pre-push" matches when the bot has exactly one held card. Newest first.
 */
export function prepushHoldFor(item: Pick<AwayItem, 'kind' | 'kwant_id' | 'title' | 'summary'>, cards: readonly HoldCard[]): { card: string; branch: string; choices: HoldChoices } | null {
  if (item.kind !== 'stopped' && item.kind !== 'question') return null;
  const held = cards
    .filter((c) => c.kwant_id === item.kwant_id && (c.status === 'blocked' || c.status === 'failed'))
    .slice()
    .sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0));
  if (!held.length) return null;
  const text = `${item.title ?? ''}\n${item.summary ?? ''}`;
  const named = held.find((c) => text.includes(c.id) || namesBranch(text, c.branch));
  const card = named ?? (held.length === 1 && /\bpre-?push\b/i.test(text) ? held[0] : null);
  return card ? { card: card.id, branch: card.branch, choices: holdChoices(card) } : null;
}

/** The one ask on the strip is a held push: its card's buttons can stand in for the strip (fix 1). */
export const onlyHeldPush = (asks: Pick<AwayItem, 'prepush_hold'>[]): string | null => (asks.length === 1 ? asks[0].prepush_hold?.card ?? null : null);

/**
 * The asks with their held pre-push card marked; the same objects when none is about one.
 * prepush-bots-fix: an ask about a card the server says the bot still owns (`fixing: true`) is dropped. The bot is
 * fixing it and kwant resumes it by itself, so it is not the person's to handle: no strip row, no Needs you.
 */
export const markHolds = (asks: AwayItem[], cards: readonly HoldCard[]): AwayItem[] => {
  let dropped = false;
  const out: AwayItem[] = [];
  for (const a of asks) {
    const hold = prepushHoldFor(a, cards);
    if (hold && cards.find((c) => c.id === hold.card)?.fixing === true) {
      dropped = true;
      continue;
    }
    out.push(hold ? { ...a, prepush_hold: hold } : a);
  }
  return dropped || out.some((a, i) => a !== asks[i]) ? out : asks;
};

/**
 * avatar-dot-matches-needs-you: the bots in the Needs you list, from the same asks the list shows (markHolds in Dev
 * mode), so a bot's face, ring and team card agree with it. A bot fixing its own held push is working, not waiting.
 */
export const needsYouListedIds = (
  asks: AwayItem[],
  cards: readonly HoldCard[],
  devOn: boolean,
  openSteps: Record<string, number>,
  kwantIds: Set<string>,
  toolsSteps: Record<string, number> = {},
): Set<string> => new Set(needsYouRows(markHolds(asks, devOn ? cards : []), openSteps, kwantIds, toolsSteps).map((r) => r.kwant_id));
