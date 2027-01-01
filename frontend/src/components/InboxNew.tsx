// 0.9.0 V1: Inbox › New. Two panes at ≥1024 px (the queue is 392 px, the item pane takes the rest); below
// that the queue is the page and an item opens as a full page. The queue keeps H5's order and adds
// To review between Failed or stuck and Finished. Questions, approvals and finished work behave as they
// did on the old page; review items and the Low-risk card open in the item pane.
import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronLeft,
  CircleDashed,
  Eye,
  EyeOff,
  Hand,
  Info,
  Layers,
  List,
  Loader2,
  MinusCircle,
  Plug,
  RefreshCw,
  RotateCcw,
  XCircle,
} from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { Message, MessageChip } from './Message';
import { plainError } from '../plainWords';
import { buttonClass } from './Button';
import { Sticker } from './Sticker';
import { SpaceGlyph } from './Spaces';
import { SPACE_PIXEL_ICONS } from '../spaceIcons';
import { ModernApprovalCard } from './ModernApprovalCard';
import { ReviewDone, VERDICT_STYLE } from './ReviewItemStub';
import { ReviewItemView } from './ReviewItemView';
import { type DoneApi, type DoneDetailData, type MessageTarget, DoneChipsAndCheck, DoneItemView, DoneSections, defaultDoneApi, useDoneDetail } from './DoneDetail';
import { DONE_EMPTY, DONE_FOOTER, changedState, needsYouTotal, olderCount, workedLaterLine, doneTitle, foldedLine, isDoneGroup, isRoutineItem, isUnread, metaLine, rowKicker, sectionItems, teamSize, unreadLine } from '../doneAway';
import { knownChecked, listsCriteria } from '../doneCheck';
import { CheckMarker, DoneCheck } from './DoneCheck';
import { usePhoneLayout } from '../usePhoneLayout';
import { approvalFromAway, awayTitle, lateAnswerText } from '../approvals';
import { type HumanStep, toolsFixOf } from '../humanSteps';
import { ApprovalDecision, AwayItem, awayApi, failureNotice, resolveFromList, awaySummary, itemLabel, questionJob, stoppedAction, windowLabel, handOffRetryTask, handOffRetryError, handOffRetryFinal, HAND_OFF_RETRY_HINT } from '../away';
import { NOT_NOW } from '../checkFirst';
import { useFocusAfterRender } from '../focusAfterRender';
import { type FoldedHandoff, InboxItem, ReviewItem, isBeingChecked, isRechecking, isReview, opensInPane, pendingHeld, reviewWord, wallNext } from '../api/inbox';
import { pocketApi, wallPhotoUrl } from '../pocketApi';
import {
  BatchRow,
  Crumb,
  Lookup,
  approveAll,
  approveOne,
  arriveInbox,
  askFor,
  batchItems,
  clearBatch,
  inboxOnScreen,
  loadInbox,
  loadOlder,
  lookAgain,
  openedFromAddress,
  refreshInbox,
  retryBatch,
  showMoreOlder,
  toggleOlder,
  leaveInbox, nextAfter,
  resolvePending,
  select,
  setCrumb,
  comeBack,
  settleLocal,
  markHeld,
  findItem,
  setNotice,
  stopAfterThisOne,
  useInbox,
  inboxStore,
} from '../inboxStore';
import { atClock, localClock } from '../clock';
import { checkFirst, isStuck } from '../askHere';
import { runAgain, runAgainId } from '../routineRunAgain';
import { fixLabel } from '../toolFailures';
import { winVerb } from '../winVerb';
import { OlderResults } from './OlderResults';
import { type DeskChatLink, type DeskItem, DeskNeedsRow, openDeskItems, useDeskAnswers, useDeskItems, withoutDeskItems } from './results/PocketDesk';

export const WIDE_QUERY = '(min-width: 1024px)';

export function useWide(): boolean {
  const get = () => typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia(WIDE_QUERY).matches;
  const [wide, setWide] = useState(get);
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return;
    const m = window.matchMedia(WIDE_QUERY);
    const on = () => setWide(m.matches);
    m.addEventListener?.('change', on);
    return () => m.removeEventListener?.('change', on);
  }, []);
  return wide;
}

const CRUMB_LABEL: Record<'board' | 'dev', string> = { board: 'Mission board', dev: 'Dev desk' };

/** 0.9.5 F: the queue's two sections (Mira's mockup 2). Rows keep their own group's tint. */
const SECTION: Record<
  'needs' | 'done',
  {
    label: string;
    short: string;
    head: string;
    icon: React.ReactNode;
    empty: string;
  }
> = {
  needs: {
    label: 'Needs you',
    short: 'Needs you',
    head: 'text-warn',
    icon: <Hand size={13} aria-hidden="true" />,
    empty: 'Nothing needs you right now.',
  },
  done: {
    label: 'Done while you were away',
    short: 'Done',
    head: 'text-ok',
    icon: <CheckCircle2 size={13} aria-hidden="true" />,
    empty: DONE_EMPTY,
  },
};

/** new-look-needs-you (E1): every row is a Lantern card; the picked one wears the accent edge. Status colour lives in the
 *  row's status line and chips, never in the card's fill (direction.md §6: Needs you stays plain, no holo). */
export const rowCard = (selected: boolean): string => `relative kw-card transition-colors ${selected ? 'border-sky-400/70 bg-accent-soft' : ''}`;

// new-look-needs-you (E1): A2's one button. The row's main action is primary; the rest are quiet with an edge.
const rowBtn = (wide: boolean, variant: 'primary' | 'quiet' = 'quiet') => buttonClass({ variant, size: wide ? 'sm' : 'md', edge: variant === 'quiet' });
const okBtn = buttonClass({ variant: 'primary' });
const plainBtn = buttonClass({ variant: 'quiet', edge: true });

/** "2:08 PM" today, "Nov 11, 2:08 PM" another day: the app's one rule, in the device's own format, so the row
 *  reads the same moment the way the card inside it and chat do. */
export function clock(ts: string, now: number = Date.now()): string {
  return localClock(ts, now) ?? '';
}

/**
 * A row's title: an approve that came back says so. An approval shows its own question when the
 * server sent one (0.9.5 part B), else the card's action in words; `title` is always present, so
 * it is never the test.
 */
export function rowTitle(i: InboxItem): string {
  // approve-clears-itself part B 1: a refused approve (files changed) is said in the pane, once; the row keeps its title.
  if (isReview(i) && i.approve_error) return `Couldn’t approve: ${i.title}`;
  if (isDoneGroup(i.group) && isRoutineItem(i)) return doneTitle(i);
  if (i.kind === 'approval' && typeof i.question === 'string' && i.question.trim()) return i.question;
  return isReview(i) ? i.title : awayTitle(i as AwayItem);
}

/** The row's short line after a refused approve; the paths are named in the pane (part B 1 and 3). */
export function staleLine(item: Pick<ReviewItem, 'stale'> & { rechecking?: unknown }): string {
  return isRechecking(item) ? 'Checking again' : 'Needs a fresh check';
}

const names = (xs: string[]): string => {
  const u = [...new Set(xs)];
  return u.length <= 1 ? u.join('') : `${u.slice(0, -1).join(', ')} and ${u[u.length - 1]}`;
};

// ---------- Rows ----------

/** D7 "Being checked": the verifier holds it and there is no verdict yet. */
const BEING_CHECKED_STYLE = { icon: Eye, text: 'text-zinc-200' } as const;

/**
 * needs-you-fyi-leaves (Mira §1): an FYI review in Needs you asks nothing and moves to Done by itself, so the verdict
 * word and its chips give way to one line: "For your information · moves to Done at 11:00 AM" (or "Pass · …" when the
 * verifier passed it). Only from the server's `fyi_until`. Below md the tail takes its own line so the time is never cut.
 */
const FyiSubline: React.FC<{ item: ReviewItem; until: string; now?: number }> = ({ item, until, now }) => {
  const pass = item.verdict.result === 'pass';
  const v = pass ? VERDICT_STYLE.pass : { icon: Info, text: 'text-zinc-300' };
  const Icon = v.icon;
  const at = atClock(until, now);
  return (
    <span className="flex flex-wrap md:flex-nowrap items-center gap-x-1 min-w-0" data-fyi-line>
      <span className={`shrink-0 inline-flex items-center gap-1 font-semibold ${v.text}`} data-verdict-word={pass ? 'pass' : 'fyi'}>
        <Icon size={12} aria-hidden="true" />
        {pass ? 'Pass' : 'For your information'}
      </span>
      {at && (
        <>
          {' '}
          <span className="hidden md:inline text-zinc-400" aria-hidden="true">·</span>{' '}
          <span className="basis-full md:basis-auto pl-4 md:pl-0 min-w-0 md:truncate text-zinc-400" data-fyi-until>
            moves to Done {at}
          </span>
        </>
      )}
    </span>
  );
};

/** needs-you-fyi-leaves (Mira §2): a finished FYI review in Done, calm ok-green like "Routine ran", never "Not checked yet". */
const FyiDoneLine: React.FC = () => (
  <span className="flex items-center gap-1 min-w-0" data-fyi-done>
    <span className="shrink-0 inline-flex items-center gap-1 font-semibold text-ok" data-status-word>
      <Check size={12} strokeWidth={2.25} aria-hidden="true" />
      Finished
    </span>{' '}
    <span className="min-w-0 truncate text-zinc-400">· for your information</span>
  </span>
);

const ReviewSubline: React.FC<{ item: ReviewItem; now?: number }> = ({ item, now }) => {
  if (isRechecking(item))
    return (
      <span className="inline-flex items-center gap-1 text-zinc-300" data-row-rechecking>
        <Eye size={12} aria-hidden="true" />
        {staleLine(item)}
      </span>
    );
  if (item.stale)
    return (
      <span className="text-warn" data-row-stale>
        {staleLine(item)}
      </span>
    );
  if (item.approve_error) return <span className="text-bad">{item.approve_error.message}</span>;
  if (item.fyi_until) return <FyiSubline item={item} until={item.fyi_until} now={now} />;
  const checking = isBeingChecked(item);
  const v = checking ? BEING_CHECKED_STYLE : VERDICT_STYLE[item.verdict.result];
  const Icon = v.icon;
  // V1-3: only held actions still waiting count; a denied or allowed one is done.
  const heldOpen = pendingHeld(item).length;
  const lastRoundFail = item.verdict.result === 'fail' && item.round.n >= item.round.max;
  return (
    <span className="flex flex-wrap items-center gap-x-1.5 gap-y-1">
      {/* N2 (Mira, E2): a last-round fail says the round once, in "round N of M · your call", so no chip. */}
      {item.round.n > 1 && !lastRoundFail && (
        <span className="px-1.5 rounded-md border border-sky-400/40 bg-sky-500/10 text-sky-200 text-meta" data-round-chip>
          Round {item.round.n}
        </span>
      )}
      <span className={`inline-flex items-center gap-1 font-semibold ${v.text}`} data-verdict-word={checking ? 'being_checked' : item.verdict.result}>
        <Icon size={12} aria-hidden="true" />
        {reviewWord(item)}
      </span>
      {item.verdict.confidence && <span className="text-zinc-400">· {item.verdict.confidence}</span>}
      {lastRoundFail && (
        <span className="text-zinc-400">
          · round {item.round.n} of {item.round.max} · <span className="text-zinc-300">your call</span>
        </span>
      )}
      {item.risk.level === 'high' && <span className="px-1.5 rounded-md border border-warn/40 bg-warn/10 text-warn text-meta">High risk</span>}
      {item.risk.level === 'low' && <span className="px-1.5 rounded-md border border-zinc-600 text-zinc-300 text-meta">Low risk</span>}
      {heldOpen > 0 && <span className="text-zinc-400" data-held-count>{heldOpen} held</span>}
    </span>
  );
};

const AwaySubline: React.FC<{ item: InboxItem }> = ({ item }) => {
  // party-card-and-results: a Photo Wall row is no away kind; it says what waits.
  const { label, tone } = item.kind === 'pocket_wall' ? { label: 'Photos to check', tone: 'amber' } : itemLabel(item as AwayItem);
  const toneText = tone === 'amber' ? 'text-warn' : tone === 'rose' ? 'text-bad' : tone === 'emerald' ? 'text-ok' : tone === 'sky' ? 'text-sky-300' : 'text-zinc-400';
  const sum = awaySummary(item as AwayItem);
  // 33m: a stopped row titled with the person's request shows its reason here; titled with the reason, it doesn't say it twice.
  const stoppedWhy = item.kind === 'stopped' && (item as AwayItem).title_is_request === true;
  const showSum = sum && item.kind !== 'approval' && (item.kind !== 'stopped' || stoppedWhy) && !(item.kind === 'question' && item.choices?.length);
  // F6: an approval titled with its own question still says what the bot wants to use: "Needs approval · use gmail".
  const asked = item.kind === 'approval' && typeof item.question === 'string' && !!item.question.trim();
  const use = asked ? awayTitle(item as AwayItem) : '';
  const Icon = tone === 'amber' ? Hand : tone === 'rose' ? AlertTriangle : tone === 'emerald' ? Check : tone === 'sky' ? Eye : CircleDashed;
  const word = (
    <span className={`shrink-0 inline-flex items-center gap-1 font-semibold ${toneText}`} data-status-word>
      <Icon size={12} strokeWidth={2.25} aria-hidden="true" />
      {label}
    </span>
  );
  // A routine run to check first: the sentence gets its own two lines, so what to check isn't cut away next to Run again.
  if (checkFirst(item as AwayItem)) {
    return (
      <>
        {word}
        <span className="mt-0.5 line-clamp-2 text-zinc-400" data-check-first>
          {sum}
        </span>
      </>
    );
  }
  // Stuck work: a line that doesn't fit beside the word gets three of its own below it, so the reason isn't cut away. A
  // change's line names the change, which is the row's title right below, so the row leaves the name out.
  if (showSum && isStuck(item as AwayItem)) {
    return (
      <span className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 min-w-0">
        {word}
        <span className="min-w-0 line-clamp-3 text-zinc-400" data-stuck-why>
          {sum.replace(` of “${item.title}”`, '')}
        </span>
      </span>
    );
  }
  return (
    <span className="flex items-center gap-1.5 min-w-0">
      {word}
      {showSum && (
        <span className="min-w-0 truncate text-zinc-400" data-stopped-why={stoppedWhy ? '' : undefined}>
          {stoppedWhy ? `· ${sum}` : sum}
        </span>
      )}
      {use && (
        <span className="min-w-0 truncate text-zinc-400" data-approval-use>
          · {use.charAt(0).toLowerCase() + use.slice(1)}
        </span>
      )}
    </span>
  );
};

interface RowProps {
  item: InboxItem;
  selected: boolean;
  focusable: boolean;
  wide: boolean;
  busy: string | null;
  onPick: (i: InboxItem) => void;
  onAnswer: (i: InboxItem, choice: number) => void;
  onResolve: (i: InboxItem, d: ApprovalDecision, withoutBackup?: boolean, reason?: string) => void;
  /** 0.9.5: Retry on a stopped item whose approval expired unanswered. */
  onRetry?: (i: InboxItem, approvalId: string) => void;
  /** routine-run-again: Run again on a failed routine run that names its routine. */
  onRunAgain?: (i: InboxItem) => void;
  /** party-card-and-results: Approve / Hide on a Photo Wall row's next photo (the wall's own host actions). */
  onWall?: (i: InboxItem, action: 'approve' | 'hide') => void;
  /** A routine's review task in Done: its run's first line, as the run's own row would show it. */
  doneSummary?: string | null;
  /** The conversation it happened in ("@Spring launch"), said before the bot's name like the mockup. */
  place?: string | null;
  /** 0.9.5: a connection row's button opens Settings › Connections; 34h: on that connection's row. */
  onOpenConnections?: (connectionId?: string) => void;
  /** 0.9.55 (#1262): a Tools step's "Open Tools": Tools › MCP servers on that server's row. */
  onOpenTools?: (serverId: string | null, serverName: string | null) => void;
  /** Open steps by id, for a Tools step whose item doesn't carry the marker itself. */
  steps?: Record<string, HumanStep>;
  /** failed-handoff-retry: Retry on a failed hand-off that names its board task (the result goes back to the lead). */
  onRetryTask?: (i: InboxItem, taskId: string) => void;
  /** That Retry's outcome on this row: sent (until the row leaves the list) or the error line. */
  retried?: { sent: true } | { error: string; final?: boolean } | null;
  /** The Inbox's clock, so "Worked later" names the day the same way the rest of the page does. */
  now?: number;
}

/** pa4c: a finished quiz's Done meta, "24 players". The end time sits on the row's top line, like every Done row.
 * queue-end-summary: a kit's own line wins when the server sends one ("1 day · 3 served · average 1 min"). */
export function pocketMeta(i: Pick<InboxItem, 'meta'>): string {
  const line = i.meta?.summary;
  if (typeof line === 'string' && line.trim()) return line.trim();
  const n = i.meta?.players;
  return typeof n === 'number' ? `${n} ${n === 1 ? 'player' : 'players'}` : '';
}

/** pa4c: when the quiz ended (falls back to the item's time). */
export const pocketEndedAt = (i: Pick<InboxItem, 'meta' | 'timestamp'>): string => i.meta?.ended_at || i.timestamp;

/** The winner's verb. The row knows no teams, but the server calls a single player "Player 1" (quiz_kit.rs results), and
 * its title already says "wins" for a vote's one option. */
export const pocketWinVerb = (i: Pick<InboxItem, 'title' | 'winner'>): 'win' | 'wins' =>
  i.winner?.name === 'Player 1' || (!!i.winner && i.title.endsWith(`: ${i.winner.name} wins`)) ? winVerb(1, false) : winVerb(1, true);

/** pa4c: the Done row for a finished pocket quiz. Opens its chat at the results card. */
const PocketRow: React.FC<{ item: InboxItem; selected: boolean; focusable: boolean; onPick: (i: InboxItem) => void }> = ({ item, selected, focusable, onPick }) => {
  const unread = isUnread(item);
  const endedAt = pocketEndedAt(item);
  const meta = pocketMeta(item);
  return (
    <li role="presentation" className={rowCard(selected)} data-row={item.id} data-group={item.group} data-pocket-row>
      <div
        role="option"
        id={`inbox-opt-${item.id}`}
        aria-selected={selected}
        tabIndex={focusable ? 0 : -1}
        data-option={item.id}
        onClick={() => onPick(item)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onPick(item);
          }
        }}
        className="kw-focus flex items-start gap-3 p-4 rounded-2xl cursor-pointer"
      >
        <ModernAvatar role={item.kwant_name} name={item.kwant_name} size={32} kwantId={item.kwant_id} />
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-2 text-meta">
            <span className="min-w-0 font-semibold text-zinc-300 truncate">
              <span className="font-normal text-zinc-400" data-kicker>
                Pocket app ·{' '}
              </span>
              {item.kwant_name}
            </span>
            {unread && (
              <span className="ml-auto shrink-0 inline-flex items-center" data-unread>
                <span className="block w-2 h-2 rounded-full bg-sky-400" aria-hidden="true" />
                <span className="sr-only">New</span>
              </span>
            )}
            <time dateTime={endedAt} className={`${unread ? '' : 'ml-auto '}shrink-0 whitespace-nowrap tabular-nums text-zinc-400`}>
              {clock(endedAt)}
            </time>
          </span>
          <span className="mt-0.5 text-ui font-semibold text-zinc-100 break-words line-clamp-2" data-pocket-title>
            {item.title}
          </span>
          <span className="block mt-1 text-meta text-zinc-400">
            {meta && (
              <span className="whitespace-nowrap tabular-nums align-middle" data-pocket-meta>
                {meta}
              </span>
            )}
            {item.winner && (
              <span className={`${meta ? 'ml-2 ' : ''}inline-block align-middle`} title={`${item.winner.name} ${pocketWinVerb(item)}`}>
                <Sticker tone="holo" size="sm" ariaLabel={`Winners: ${item.winner.name}`}>
                  Winners
                </Sticker>
              </span>
            )}
          </span>
        </span>
      </div>
    </li>
  );
};

const QueueRow: React.FC<RowProps> = (props) => (props.item.kind === 'pocket' ? <PocketRow item={props.item} selected={props.selected} focusable={props.focusable} onPick={props.onPick} /> : <AnyRow {...props} />);

const AnyRow: React.FC<RowProps> = ({ item: raw, selected, focusable, wide, busy, onPick, onAnswer, onResolve, onRetry, onRunAgain, onWall, doneSummary, place, onOpenConnections, onOpenTools, steps, onRetryTask, retried, now }) => {
  // 0.9.55 (#1262): a step fixed in Tools › MCP servers says so, from the item or else from the step's own record
  const stepId = raw.kind === 'stopped' ? (raw as AwayItem).human_step_id : null;
  const toolsFix = stepId ? toolsFixOf(raw as AwayItem) ?? toolsFixOf(steps?.[stepId]) : null;
  const item: InboxItem = toolsFix && (raw as AwayItem).fix_in !== 'tools' ? ({ ...raw, fix_in: 'tools', tools_server: toolsFix.server, tools_server_id: toolsFix.serverId } as InboxItem) : raw;
  const stopped = isReview(item) ? null : stoppedAction(item as AwayItem);
  const runId = isReview(item) || !onRunAgain ? null : runAgainId(item as AwayItem);
  const handOffTask = isReview(item) || !onRetryTask || (isDoneGroup(item.group) && item.worked_later) ? null : handOffRetryTask(item as AwayItem);
  const sentAgain = !!retried && 'sent' in retried;
  const retryError = retried && 'error' in retried ? retried.error : null;
  // A 409 or 404 can only repeat itself, so the row keeps the line and drops the button.
  const retryFinal = !!retried && 'error' in retried && !!retried.final;
  const review = isReview(item) ? item : null;
  const title = rowTitle(item);
  // The server decides one_tap; an item with no verdict (Not checked yet, Being checked) never gets inline Approve.
  const oneTap = !!review && review.one_tap && !review.stale && !review.approve_error && review.verdict.result !== 'none' && !isBeingChecked(review) && !isRechecking(review);
  const disabled = busy !== null;
  const kicker = (isDoneGroup(item.group) ? rowKicker(item) : null) ?? place ?? null;
  // A team job names the team's size where a row names its bot: "@Spring launch · 3 bots" (Needs B 2).
  const who = (item.kind === 'team_job' ? teamSize(item) : null) ?? item.kwant_name;
  const unread = isUnread(item);
  const doneRow = !review && isDoneGroup(item.group) && opensInPane(item);
  // done-check: one word before the summary on done rows whose item says how it was checked.
  const check = isDoneGroup(item.group) ? knownChecked(item.checked) : null;
  // m8: which job a teammate's question belongs to, "for Compare three caterers · Planner"
  const job = questionJob(item);
  const wall = wallNext(item);
  // needs-you-one-count R4: a failed hand-off a later run finished reads "Worked later", calm, no Retry.
  const worked = isDoneGroup(item.group) ? workedLaterLine(item, now) : null;
  // Mira's design check fix 3: only the tapped wall button shows it is working; both stay disabled.
  const [wallTap, setWallTap] = useState<'approve' | 'hide' | null>(null);
  const wallBusy = busy === item.id ? wallTap : null;
  const doneFirst = item.group === 'finished'; // E1: Done rows lead with what was made; Needs rows (a review too) with the status
  const statusLine = (
    <span className="block mt-0.5 text-meta" data-row-status>
      {worked ? (
        <span className="block" data-worked-later>
          <span className="inline-flex items-center gap-1 font-medium text-ok">
            <CheckCircle2 size={13} aria-hidden="true" />
            Worked later
          </span>
          <span className="block text-muted line-clamp-2" title={worked} data-worked-later-line>{worked}</span>
        </span>
      ) : review && (doneSummary || check) ? (
        <span className="block text-zinc-400 max-md:line-clamp-2 md:truncate" data-done-summary>
          {check ? <CheckMarker state={check.state} summary={doneSummary || item.summary || null} /> : doneSummary}
        </span>
      ) : review && review.group === 'finished' ? (
        <FyiDoneLine />
      ) : review ? (
        <ReviewSubline item={review} now={now} />
      ) : doneRow && (item.summary || check) ? (
        <span className="block text-zinc-400 max-md:line-clamp-2 md:truncate" data-done-summary>
          {check ? <CheckMarker state={check.state} summary={item.summary || null} /> : item.summary}
        </span>
      ) : (
        <AwaySubline item={item} />
      )}
    </span>
  );
  return (
    <li role="presentation" className={rowCard(selected)} data-row={item.id} data-group={item.group}>
      <div
        role="option"
        id={`inbox-opt-${item.id}`}
        aria-selected={selected}
        tabIndex={focusable ? 0 : -1}
        data-option={item.id}
        data-review={review ? '' : undefined}
        data-done={doneRow ? '' : undefined}
        onClick={() => onPick(item)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onPick(item);
          }
        }}
        className={`kw-focus flex items-start gap-3 p-4 rounded-2xl cursor-pointer ${oneTap ? (wide ? 'pr-[118px]' : 'pr-[132px]') : ''}`}
      >
        <ModernAvatar role={item.kwant_name} name={item.kwant_name} size={32} kwantId={item.kwant_id} />
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-2 text-meta">
            <span className="min-w-0 font-semibold text-zinc-300 truncate">
              {kicker && (
                <span className="font-normal text-zinc-400" data-kicker>
                  {kicker} ·{' '}
                </span>
              )}
              {who}
            </span>
            {unread && (
              <span className="ml-auto shrink-0 inline-flex items-center" data-unread>
                <span className="block w-2 h-2 rounded-full bg-sky-400" aria-hidden="true" />
                <span className="sr-only">New</span>
              </span>
            )}
            <time dateTime={item.timestamp} className={`${unread ? '' : 'ml-auto '}shrink-0 whitespace-nowrap tabular-nums text-zinc-400`}>
              {clock(item.timestamp)}
            </time>
          </span>
          {/* new-look-needs-you (E1): a waiting row reads name, status line, then the one sentence of what it needs; a done
              row reads its sentence first, then what came of it. */}
          {doneFirst ? null : statusLine}
          <span className="block mt-1.5 text-ui text-zinc-100 break-words line-clamp-3" data-row-sentence>
            {title}
          </span>
          {job && (
            <span className="block mt-0.5 text-meta text-zinc-400 truncate" title={job} data-question-job>
              {job}
            </span>
          )}
          {doneFirst ? statusLine : null}
        </span>
      </div>

      {oneTap && (
        <button
          type="button"
          disabled={disabled}
          onClick={() => approveOne(item)}
          className={`${rowBtn(wide, 'primary')} absolute right-4 top-4 ${wide ? '' : 'min-w-[104px]'}`}
          aria-label={`Approve “${item.title}”`}
          data-inline-approve={item.id}
        >
          {busy === item.id ? <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <Check size={13} aria-hidden="true" />}
          {busy === item.id ? 'Approving…' : 'Approve'}
        </button>
      )}


      {item.kind === 'question' && (item.choices?.length ?? 0) > 0 && (
        <div role="group" aria-label={`Answer: ${title}`} className="px-4 pb-4 sm:pl-[60px] flex flex-wrap gap-2">
          {item.choices!.map((c, n) => (
            <button key={n} type="button" disabled={disabled} onClick={() => onAnswer(item, n)} className={rowBtn(wide)}>
              {c}
            </button>
          ))}
        </div>
      )}

      {stopped?.kind === 'retry_approval' && onRetry && (
        <div className="px-4 pb-4 sm:pl-[60px]">
          <button
            type="button"
            disabled={disabled}
            onClick={() => onRetry(item, stopped.approvalId)}
            className={rowBtn(wide)}
            data-stopped-retry={item.id}
          >
            <RotateCcw size={12} aria-hidden="true" />
            Retry
          </button>
        </div>
      )}

      {handOffTask && onRetryTask && (
        <div className="px-4 pb-4 sm:pl-[60px]" data-handoff-retry-wrap={item.id}>
          {!retryFinal && (
            <button
              type="button"
              disabled={disabled || sentAgain}
              aria-describedby={`handoff-retry-${item.id}`}
              onClick={() => onRetryTask(item, handOffTask)}
              className={rowBtn(wide)}
              data-handoff-retry={item.id}
            >
              {sentAgain ? <Check size={12} aria-hidden="true" /> : <RotateCcw size={12} aria-hidden="true" />}
              {sentAgain ? 'Sent again' : 'Retry'}
            </button>
          )}
          <p
            id={`handoff-retry-${item.id}`}
            role={retryError ? 'alert' : undefined}
            className={`${retryFinal ? '' : 'mt-1.5 '}text-meta ${retryError ? 'text-bad' : 'text-zinc-400'}`}
            data-handoff-retry-hint
          >
            {retryError ?? HAND_OFF_RETRY_HINT}
          </p>
        </div>
      )}

      {runId && onRunAgain && (
        <div className="px-4 pb-4 sm:pl-[60px]">
          <button
            type="button"
            disabled={disabled}
            aria-busy={busy === item.id || undefined}
            aria-label={`Run “${title}” again`}
            onClick={() => onRunAgain(item)}
            className={rowBtn(wide)}
            data-run-again={item.id}
          >
            {busy === item.id ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <RotateCcw size={12} aria-hidden="true" />}
            Run again
          </button>
        </div>
      )}

      {item.kind === 'approval' && (
        <div className="px-4 pb-2 sm:pl-[60px] [&>div]:my-0 [&>div]:mb-2">
          <ModernApprovalCard approval={approvalFromAway(item as AwayItem)} disabled={disabled} stackWhy onResolve={(_, d, opts) => onResolve(item, d as ApprovalDecision, opts?.withoutBackup, opts?.reason)} />
        </div>
      )}

      {toolsFix && onOpenTools && (
        <div className="px-4 pb-4 sm:pl-[60px]">
          <button type="button" onClick={() => onOpenTools(toolsFix.serverId, toolsFix.server)} className={rowBtn(wide)} data-open-tools={item.id}>
            <Plug size={12} aria-hidden="true" />
            Open Tools
          </button>
        </div>
      )}

      {wall && onWall && (
        <div role="group" aria-label={`Next photo: ${title}`} className="px-4 pb-4 sm:pl-[60px] flex items-center gap-2" data-wall-row={item.id}>
          <img
            src={wallPhotoUrl(wall.code, wall.id)}
            alt={wall.by ? `Photo from ${wall.by}` : 'Waiting photo'}
            loading="lazy"
            className="w-12 h-12 shrink-0 rounded-md object-cover bg-zinc-800"
            data-wall-thumb={wall.id}
          />
          <button
            type="button"
            disabled={disabled}
            onClick={() => (setWallTap('approve'), onWall(item, 'approve'))}
            className={rowBtn(wide, 'primary')}
            aria-busy={wallBusy === 'approve' || undefined}
            data-wall-approve={wall.id}
          >
            {wallBusy === 'approve' ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <Check size={12} aria-hidden="true" />}
            {wallBusy === 'approve' ? 'Approving…' : 'Approve'}
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={() => (setWallTap('hide'), onWall(item, 'hide'))}
            className={rowBtn(wide)}
            aria-busy={wallBusy === 'hide' || undefined}
            data-wall-hide={wall.id}
          >
            {wallBusy === 'hide' ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <EyeOff size={12} aria-hidden="true" />}
            {wallBusy === 'hide' ? 'Hiding…' : 'Hide'}
          </button>
        </div>
      )}

      {item.kind === 'connection' && onOpenConnections && (
        <div className="px-4 pb-4 sm:pl-[60px]">
          <button type="button" onClick={() => onOpenConnections(item.fix?.connection_id ?? undefined)} className={rowBtn(wide)} data-reconnect={item.id}>
            <Plug size={12} aria-hidden="true" />
            {fixLabel(item.cause, item.fix?.label)}
          </button>
        </div>
      )}

      {busy === item.id && !review && !(wall && onWall) && (
        <p className="px-4 pb-4 sm:pl-[60px] inline-flex items-center gap-1.5 text-meta text-zinc-400">
          <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> {runId ? 'Starting…' : 'Sending…'}
        </p>
      )}
    </li>
  );
};

/** Progress of a run, for the card and the pane. */
export function batchProgress(rows: BatchRow[]) {
  const done = rows.filter((r) => r.status === 'approved' || r.status === 'came_back' || r.status === 'error').length;
  return {
    done,
    total: rows.length,
    approved: rows.filter((r) => r.status === 'approved').length,
    back: rows.filter((r) => r.status === 'came_back').length,
    failed: rows.filter((r) => r.status === 'error').length,
    current: rows.findIndex((r) => r.status === 'approving'),
  };
}

/**
 * IN-08: the one summary of a finished Approve all that didn't approve everything (mockup 04). Null when nothing
 * failed. The cause comes from the plain-words map, raw text goes behind Show details, grouped ("… (5 times)").
 */
export function batchSummary(rows: BatchRow[], halted: string | null = null): { head: string; why: string; details: string[]; retry: number; tone: 'bad' | 'warn' } | null {
  const failedRows = rows.filter((r) => r.status === 'error');
  const left = rows.filter((r) => r.status === 'stopped').length;
  if (!failedRows.length && !halted) return null;
  const total = rows.length;
  const ok = rows.filter((r) => r.status === 'approved').length;
  const retry = failedRows.length + left;
  const counts = new Map<string, number>();
  for (const r of failedRows) if (r.raw) counts.set(r.raw, (counts.get(r.raw) ?? 0) + 1);
  const details = [...counts].map(([raw, n]) => (n > 1 ? `${raw} (${n} times)` : raw));
  const p = failedRows.length ? plainError(failedRows[0].raw ?? '', { what: 'approve' }) : null;
  const cause = p?.why ?? null;
  const head = ok === 0 ? `None of the ${total} were approved` : `${retry} of ${total} ${retry === 1 ? 'wasn’t' : 'weren’t'} approved`;
  const still = retry === 1 ? 'It is still waiting here.' : `${ok === 0 && retry === total ? 'All ' : ''}${retry} are still waiting here.`;
  const first = cause ? cause.split(/(?<=[.!?])\s/)[0].replace(/[.!?]$/, '') : null;
  const why = halted ? `${halted} ${still}` : first ? `${first}, so ${ok === 0 ? 'nothing changed' : retry === 1 ? 'it didn’t change' : 'they didn’t change'}. ${still}` : still;
  return { head, why, details, retry, tone: p?.kind === 'restarting' ? 'warn' : 'bad' };
}

export function progressText(rows: BatchRow[]): string {
  const p = batchProgress(rows);
  const parts = [`${p.done} of ${p.total} done`, `${p.approved} approved`];
  if (p.back) parts.push(`${p.back} came back`);
  if (p.failed) parts.push(`${p.failed} couldn’t be approved`);
  return parts.join(' · ');
}

const ProgressBar: React.FC<{ rows: BatchRow[] }> = ({ rows }) => {
  const p = batchProgress(rows);
  return (
    <div className="h-1.5 rounded-full bg-zinc-800 overflow-hidden" role="progressbar" aria-valuemin={0} aria-valuemax={p.total} aria-valuenow={p.done} aria-label="Approve all">
      <div
        className="h-full w-full origin-left rounded-full bg-sky-400 transition-transform duration-300 motion-reduce:transition-none"
        style={{ transform: `scaleX(${p.total ? p.done / p.total : 0})` }}
      />
    </div>
  );
};

const BatchCard: React.FC<{ items: InboxItem[]; selected: boolean; focusable: boolean; wide: boolean; onPick: () => void; hadFocus: React.MutableRefObject<boolean> }> = ({ items, selected, focusable, wide, onPick, hadFocus }) => {
  const { batch, busy } = useInbox();
  const card = useRef<HTMLLIElement>(null);
  // Tells the page when the card leaves with the focus in it. Chrome drops the focus as soon as the pressed button is
  // disabled, so the last place that had it counts while nothing else has taken it.
  useLayoutEffect(() => {
    const el = card.current;
    let last = false;
    const onFocus = (e: FocusEvent) => {
      last = !!el?.contains(e.target as Node);
    };
    document.addEventListener('focusin', onFocus);
    return () => {
      document.removeEventListener('focusin', onFocus);
      const at = document.activeElement;
      if (last && (!at || at === document.body || el?.contains(at))) hadFocus.current = true;
    };
  }, [hadFocus]);
  const running = !!batch?.running;
  const n = running ? batch!.rows.length : items.length;
  const people = running ? batch!.rows : items;
  return (
    <li ref={card} role="presentation" className={rowCard(selected)} data-batch-card>
      <div
        role="option"
        id="inbox-opt-batch"
        aria-selected={selected}
        tabIndex={focusable ? 0 : -1}
        data-option="batch"
        onClick={onPick}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onPick();
          }
        }}
        className="kw-focus block p-4 rounded-2xl cursor-pointer"
      >
        <span className="flex items-center gap-1.5 text-ui font-semibold text-zinc-100">
          <Layers size={15} className="text-zinc-300" aria-hidden="true" /> Low risk, checks passed · {n}
        </span>
        <span className="block mt-1 text-meta text-zinc-400">
          Each one passed every required check and the checker passed it with high confidence. Nothing held, nothing it couldn’t check.
        </span>
        {running && (
          <span className="block mt-2 space-y-1">
            <ProgressBar rows={batch!.rows} />
            <span className="block text-meta text-zinc-400" data-batch-card-progress>
              {progressText(batch!.rows)}
            </span>
          </span>
        )}
      </div>
      <div className="px-4 pb-4 flex items-center gap-2">
        <span className="flex -space-x-1.5 shrink-0" aria-hidden="true">
          {people.slice(0, 5).map((p) => (
            <span key={p.id} className="rounded-full ring-2 ring-zinc-950">
              <ModernAvatar role={p.kwant_name} name={p.kwant_name} size={20} kwantId={p.kwant_id} />
            </span>
          ))}
        </span>
        <span className="min-w-0 flex-1 truncate text-meta text-zinc-400">{names(people.map((p) => p.kwant_name))}</span>
        <button
          type="button"
          disabled={running || busy !== null}
          onClick={() => {
            onPick();
            void approveAll();
          }}
          className={rowBtn(wide, 'primary')}
          data-approve-all
        >
          {running ? <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <Check size={13} aria-hidden="true" />}
          {running ? `Approving ${Math.max(1, batchProgress(batch!.rows).current + 1)} of ${n}…` : `Approve all ${n}`}
        </button>
      </div>
    </li>
  );
};

// ---------- Panes ----------

const ROW_STATUS: Record<BatchRow['status'], { word: string; tone: string; icon: React.ReactNode }> = {
  approved: { word: 'Approved', tone: 'text-ok', icon: <Check size={14} className="text-ok" aria-hidden="true" /> },
  came_back: { word: 'Came back', tone: 'text-bad', icon: <XCircle size={14} className="text-bad" aria-hidden="true" /> },
  approving: { word: 'Approving…', tone: 'text-sky-200', icon: <Loader2 size={14} className="text-sky-200 animate-spin motion-reduce:animate-none" aria-hidden="true" /> },
  waiting: { word: 'Waiting', tone: 'text-zinc-400', icon: <CircleDashed size={14} className="text-zinc-500" aria-hidden="true" /> },
  // IN-08 (mockup 04): the "Not approved" chip is the row's one red mark, so no red icon beside it; a 14 px space keeps the avatars lined up.
  error: { word: 'Not approved', tone: 'text-bad', icon: <span className="w-[14px] shrink-0" aria-hidden="true" /> },
  stopped: { word: 'Left in To review', tone: 'text-zinc-400', icon: <MinusCircle size={14} className="text-zinc-500" aria-hidden="true" /> },
};

export const BatchPane: React.FC<{ wide: boolean; onOpenItem: (id: string) => void }> = ({ wide, onOpenItem }) => {
  const { data, batch, busy } = useInbox();
  const items = batchItems(data);
  const rows: BatchRow[] =
    batch?.rows ?? items.map((i) => ({ id: i.id, task_id: i.task_id ?? '', title: i.title, kwant_id: i.kwant_id, kwant_name: i.kwant_name, status: 'waiting' as const }));
  const running = !!batch?.running;
  const finished = !!batch && !running;
  const p = batchProgress(rows);
  const summary = finished ? batchSummary(rows, batch!.halted) : null;
  return (
    <div className="flex flex-col min-h-full" data-batch-pane>
      <div className="flex-1 space-y-4">
        <header className="flex items-start gap-3">
          <span className="shrink-0 w-[34px] h-[34px] rounded-lg bg-ok/10 border border-ok/25 grid place-items-center text-ok">
            <Layers size={17} aria-hidden="true" />
          </span>
          <span className="min-w-0">
            <h2 className="text-body font-semibold text-zinc-100">Low risk, checks passed</h2>
            <p className="text-meta text-zinc-400">
              {rows.length} items from {names(rows.map((r) => r.kwant_name))}
            </p>
          </span>
        </header>

        {summary ? (
          /* IN-08: one summary, the only retry; rows get a chip, never the sentence again. */
          <Message
            tone={summary.tone}
            problem="approve-all"
            head={summary.head}
            why={summary.why}
            details={summary.details}
            action={{ label: summary.retry === 1 ? 'Try again' : `Try all ${summary.retry} again`, busy: busy !== null, busyLabel: 'Approving…', onClick: () => void retryBatch() }}
          />
        ) : (
        <section className="rounded-xl border border-ok/25 bg-ok/5 p-3 space-y-2">
          <p className="flex items-center gap-1.5 text-ui font-semibold text-zinc-100">
            <Layers size={15} className="text-ok" aria-hidden="true" />
            {running ? `Approving ${rows.length} low-risk items, one at a time` : finished ? (rows.some((r) => r.status === 'stopped') ? 'Approve all stopped' : 'Approve all finished') : `Approve ${rows.length} low-risk items, one at a time`}
          </p>
          <p className="text-meta text-zinc-300">
            Before each one, the app checks that its files haven’t changed since the checker looked. One that changed goes back to the queue on its own; the rest carry on.
          </p>
          <ProgressBar rows={rows} />
          <p className="text-meta text-zinc-400" data-batch-progress>
            {progressText(rows)}
          </p>
        </section>
        )}

        <section aria-labelledby="batch-rows">
          <h3 id="batch-rows" className="mb-2 flex items-center gap-1.5 text-meta font-semibold text-zinc-400">
            <List size={13} aria-hidden="true" /> In this batch <span className="font-normal">{rows.length}</span>
          </h3>
          <ul className="rounded-xl border border-zinc-800 divide-y divide-zinc-800 overflow-hidden">
            {rows.map((r) => {
              const s = ROW_STATUS[r.status];
              const back = r.status === 'came_back';
              return (
                <li key={r.id} className={back ? 'bg-bad-soft/20' : ''} data-batch-row={r.id} data-status={r.status}>
                  <button
                    type="button"
                    onClick={() => onOpenItem(r.id)}
                    className={`kw-focus w-full flex items-center gap-2.5 px-3 text-left ${wide ? 'min-h-[40px] py-1.5' : 'min-h-[52px] py-2'}`}
                  >
                    {s.icon}
                    <ModernAvatar role={r.kwant_name} name={r.kwant_name} size={20} kwantId={r.kwant_id} />
                    <span className="min-w-0 flex-1">
                      <span className="text-ui font-semibold text-zinc-100">{r.title}</span>
                      <span className="text-meta text-zinc-400"> · {r.kwant_name}{r.status !== 'came_back' && r.status !== 'error' ? ' · pass, high' : ''}</span>
                      {r.note && r.status === 'came_back' && <span className="block text-meta text-bad">{r.note}</span>}
                    </span>
                    {/* IN-08: an error row says "Not approved" as a chip; the cause is in the summary above, once. */}
                    {r.status === 'error' ? (
                      <MessageChip tone="bad" className="shrink-0">Not approved</MessageChip>
                    ) : (
                      <span className={`shrink-0 text-meta ${s.tone}`} data-batch-word>{s.word}</span>
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
        </section>

        {/* Mira D1: only while it runs; a finished batch has stopped, so "keeps going" would be false under its summary. */}
        {!finished && (
          <p className="flex items-start gap-1.5 rounded-xl border border-zinc-800 bg-zinc-900/60 p-3 text-meta text-zinc-300" data-batch-leave>
            <Info size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
            You can leave this page. The batch keeps going, and the Inbox shows what came back.
          </p>
        )}
      </div>

      <div className="sticky bottom-0 mt-4 -mx-4 sm:-mx-6 px-4 sm:px-6 py-3 border-t border-zinc-800 bg-zinc-950/95 flex flex-wrap gap-2">
        {running ? (
          <>
            <button type="button" disabled className={plainBtn} data-batch-running>
              <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
              Approving {Math.max(1, p.current + 1)} of {rows.length}…
            </button>
            <button type="button" disabled={batch!.stopRequested} onClick={stopAfterThisOne} className={plainBtn} data-stop-after>
              {batch!.stopRequested ? 'Stopping after this one…' : 'Stop after this one'}
            </button>
          </>
        ) : finished ? (
          <button type="button" onClick={clearBatch} className={plainBtn} data-batch-done>
            {summary ? 'Close' : 'Done'}
          </button>
        ) : (
          <button type="button" disabled={rows.length < 2 || busy !== null} onClick={() => void approveAll()} className={okBtn} data-approve-all-pane>
            <Check size={14} aria-hidden="true" /> Approve all {rows.length}
          </button>
        )}
      </div>
    </div>
  );
};

const EmptyQueue: React.FC = () => (
  <div className="py-16 flex flex-col items-center text-center gap-2 [[data-needs-you]~&]:hidden" data-all-clear>
    <span className="inline-flex items-center justify-center w-14 h-14 rounded-2xl bg-ok-soft ring-1 ring-inset ring-ok/30 mb-1" aria-hidden="true">
      <SpaceGlyph rows={SPACE_PIXEL_ICONS['⭐'].rows} px={30} colour="rgb(var(--kw-ok-rgb))" />
    </span>
    <p className="text-ui font-semibold text-zinc-100">You’re all caught up</p>
    <p className="text-meta text-zinc-400 max-w-xs">Nothing waits on you and nothing is left to review. Questions, approvals and finished work will show up here.</p>
  </div>
);

const Skeleton: React.FC = () => (
  <ul className="space-y-2" aria-hidden="true" data-skeleton>
    {[0, 1, 2].map((n) => (
      <li key={n} className="h-[96px] kw-card animate-pulse motion-reduce:animate-none" />
    ))}
  </ul>
);

// ---------- The item pane ----------

/**
 * A review opens in ReviewItemView. A routine's review task in Done gets the done layout inside it (meta line,
 * chips, answer, trail, Why above Looks good and Ask to redo); a finished item with no review task opens in
 * DoneItemView.
 */
const ItemPane: React.FC<{
  item: InboxItem;
  runItem: InboxItem | null;
  entry: Exclude<Crumb, null> | 'inbox';
  onDone: (r: ReviewDone) => void;
  onHeldResolved: (approvalId: string, status: 'allowed' | 'denied' | 'expired') => void;
  onOpenItemChat: (i: InboxItem) => void;
  onOpenMessage?: (t: MessageTarget) => void;
  onEditRoutine?: (routineId: string) => void;
  placeName?: (channelId: string | null) => string | null;
  api?: DoneApi;
  initial?: DoneDetailData;
  /** The Inbox's clock, so the meta line says the day for an item from another day. */
  now?: number;
}> = ({ item, runItem, entry, onDone, onHeldResolved, onOpenItemChat, onOpenMessage, onEditRoutine, placeName, api, initial, now }) => {
  const phone = usePhoneLayout();
  const d = useDoneDetail(item, runItem, api ?? defaultDoneApi, initial);
  const doneLayout = isDoneGroup(item.group) && (!isReview(item) || isRoutineItem(item));
  if (isReview(item) && !doneLayout) {
    // done-check: a to-review task in Done keeps the full review layout and gets the check box above the verdict.
    const checked = isDoneGroup(item.group) ? knownChecked(item.checked) : null;
    return <ReviewItemView item={item} entry={entry} onDone={onDone} onHeldResolved={onHeldResolved} checkBox={checked ? <DoneCheck key={item.id} checked={checked} /> : undefined} />;
  }
  const target = d.target ?? servedTarget(item);
  const openChat = () => (target && onOpenMessage ? onOpenMessage(target) : onOpenItemChat(runItem ?? item));
  // Part B's result_link names where the answer is when the routine isn't loaded (and for team jobs).
  const placeId = d.routine?.channel_id ?? item.result_link?.channel_id ?? null;
  const place = placeId ? (placeName?.(placeId) ?? null) : null;
  const routineId = d.routine?.id;
  const edit = onEditRoutine && routineId ? () => onEditRoutine(routineId) : undefined;
  // done-rows-fold-handoffs: a folded hand-off opens its thread, as its own Done row did
  const openFolded = (f: FoldedHandoff) =>
    onOpenItemChat({
      kind: 'delegation',
      id: f.delegation_id,
      kwant_id: f.kwant_id,
      kwant_name: f.kwant_name,
      title: f.title,
      summary: '',
      status: 'completed',
      timestamp: f.timestamp,
      link: f.link,
      group: 'finished',
      sort_key: item.sort_key,
      unread: false,
    } as InboxItem);
  if (!isReview(item)) return <DoneItemView item={item} d={d} place={place} phone={phone} now={now} onOpenChat={openChat} onEditRoutine={onEditRoutine} onOpenFolded={openFolded} />;
  return (
    <ReviewItemView
      item={item}
      entry={entry}
      onDone={onDone}
      onHeldResolved={onHeldResolved}
      done={{
        title: doneTitle(item),
        meta: metaLine(item, d.routine, d.run, now),
        chips: <DoneChipsAndCheck item={item} d={d} onAddCheck={edit} />,
        body: <DoneSections item={item} d={d} place={place} onOpenChat={openChat} onEditRoutine={onEditRoutine} />,
        changed: changedState(item, d.message),
        hideCriteria: listsCriteria(knownChecked(item.checked)),
      }}
    />
  );
};

/** Part B: where the answer is, from the item's own result fields, when the pane loaded no routine run. */
export function servedTarget(item: InboxItem): MessageTarget | null {
  const id = item.result_message_id;
  if (typeof id !== 'string' || !id) return null;
  const l = item.result_link;
  return {
    message_id: id,
    channel_id: l?.channel_id ?? null,
    kwant_id: l?.direct_kwant_id ?? item.kwant_id,
    thread_id: l?.thread_id ?? item.result_thread_id ?? null,
  };
}

// ---------- Page ----------

export interface InboxNewProps {
  /** new-look-layers 5: InboxPage's PageHeader holds the title and Refresh, so this header keeps only its count line. */
  titled?: boolean;
  /** A non-review row: open its chat, as the old page did. */
  onOpen: (item: AwayItem) => void;
  /** Unseen counts for the badge fallback (older servers). */
  onCounts?: (waiting: number) => void;
  /** Needs-you rows the `top` slot draws (pushes, spending stop, goals, facts, budgets): counted in the section and the header line. */
  extraNeeds?: number;
  onApprovalResolved?: (id: string) => void;
  /** Phone: back to the chat list. */
  onBack?: () => void;
  /** 0.9.5: a connection row's button opens Settings › Connections; 34h: on that connection's row. */
  onOpenConnections?: (connectionId?: string) => void;
  /** 0.9.55 (#1262): a Tools step row's "Open Tools". */
  onOpenTools?: (serverId: string | null, serverName: string | null) => void;
  /** Open human steps by id, so a Tools step row knows it is one. */
  steps?: Record<string, HumanStep>;
  /** The back crumb: return to the page the item was opened from. */
  onCrumb?: (c: Exclude<Crumb, null>) => void;
  top?: React.ReactNode;
  now?: number;
  /** Tests and screenshots: skip the first load. */
  noLoad?: boolean;
  /** Tests: force the layout. */
  wide?: boolean;
  /** 0.9.5 F: Open in chat at the answer itself; without it, the item's chat opens. */
  onOpenMessage?: (t: MessageTarget) => void;
  /** Edit routine / Add one: open the routine in Routines. */
  onEditRoutine?: (routineId: string) => void;
  /** A channel's name for "Wrote the answer in …" (null: the bot's direct chat). */
  placeName?: (channelId: string | null) => string | null;
  /** Tests: where a done item's routine, run and answer come from. */
  doneApi?: DoneApi;
  /** Tests and screenshots: a done item's details by item id, instead of loading them. */
  doneDetails?: Record<string, DoneDetailData>;
  /** Tests and screenshots: front desk guests waiting (pa13), instead of reading them. */
  deskItems?: DeskItem[];
}

/** In the history entry, next to `?item=`: the page picked that item itself. A reload that can't find it says nothing. */
const BY_RULE = 'kwInboxByRule';
const addressByRule = (): boolean => (window.history.state as Record<string, unknown> | null)?.[BY_RULE] === true;

/** Writes `?item=` for the open item; the Shell sets the path first, so this waits a tick. */
function writeItemParam(id: string | null, byRule: boolean) {
  setTimeout(() => {
    const q = new URLSearchParams(window.location.search);
    const had = q.get('item');
    if ((had ?? null) === id && (!id || addressByRule() === byRule)) return;
    if (id) q.set('item', id);
    else q.delete('item');
    const s = q.toString();
    const { [BY_RULE]: _, ...kept } = (window.history.state ?? {}) as Record<string, unknown>;
    window.history.replaceState(id && byRule ? { ...kept, [BY_RULE]: true } : Object.keys(kept).length ? kept : null, '', `${window.location.pathname}${s ? `?${s}` : ''}`);
  }, 0);
}

/** Shown when the search takes longer than a moment, so it doesn't flash. */
const Looking: React.FC = () => {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    const t = setTimeout(() => setSlow(true), 200);
    return () => clearTimeout(t);
  }, []);
  if (!slow) return null;
  return (
    <p className="flex items-center gap-2 text-meta text-zinc-400">
      <Loader2 size={12} className="shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
      Looking for this task…
    </p>
  );
};

const ASKED_TITLE: Record<Lookup, string> = {
  looking: 'Looking for this task',
  missing: 'This task isn’t in the Inbox',
  row: 'This task has nothing to review',
  failed: 'Couldn’t look for this task',
};

/** The pane while an item that was asked for isn't open: it never shows another one instead. */
const AskedFor: React.FC<{ lookup: Lookup; listFailed: boolean; wide: boolean; onAgain: () => void }> = ({ lookup, listFailed, wide, onAgain }) => {
  // Beside the list, its own error and Retry say it already, and that Retry goes on with the search.
  const listSays = lookup === 'failed' && listFailed && wide;
  const say = (line: string) => (
    <div className="space-y-1">
      <h2 className="text-body leading-snug font-[650] text-zinc-50">{ASKED_TITLE[lookup]}</h2>
      <p className="text-meta text-zinc-400">{line}</p>
    </div>
  );
  return (
    <div data-asked-for={lookup}>
      <div role="status">
        {lookup === 'looking' && <Looking />}
        {lookup === 'missing' && say('It may be done already, or have nothing for you to decide right now.')}
        {lookup === 'row' && say('You’ll find it in the list.')}
        {listSays && say('Retry the list to look again.')}
      </div>
      <div role="alert">{lookup === 'failed' && !listSays && say(listFailed ? 'The Inbox didn’t load.' : 'The older results didn’t load.')}</div>
      {lookup === 'failed' && !listSays && (
        <button type="button" onClick={onAgain} className={`mt-3 !min-h-[44px] lg:!min-h-[32px] ${rowBtn(wide)}`} data-look-again>
          Try again
        </button>
      )}
    </div>
  );
};

export const InboxNew: React.FC<InboxNewProps> = ({
  titled,
  onOpen,
  onCounts,
  extraNeeds = 0,
  onApprovalResolved,
  onBack,
  onOpenConnections,
  onOpenTools,
  steps,
  onCrumb,
  top,
  now = Date.now(),
  noLoad = false,
  wide: forceWide,
  onOpenMessage,
  onEditRoutine,
  placeName,
  doneApi,
  doneDetails,
  deskItems,
}) => {
  const st = useInbox();
  const mqWide = useWide();
  const wide = forceWide ?? mqWide;
  const { data: inbox, loading, error, notice, busy, selectedId, crumb } = st;
  // pa13: a front desk guest waiting for the host is a Needs-you row of its own, with the Allow card inline.
  // /api/inbox lists them too (kind pocket_desk, #1150 round 4): they draw only as desk rows, never as plain rows.
  useDeskAnswers();
  const desk = openDeskItems(useDeskItems(inbox, noLoad, deskItems));
  const data = useMemo(() => withoutDeskItems(inbox), [inbox]);
  const listRef = useRef<HTMLDivElement>(null);
  const paneRef = useRef<HTMLDivElement>(null);
  const statusRef = useRef<HTMLDivElement>(null);
  const cardHadFocus = useRef(false);
  const onCountsRef = useRef(onCounts);
  onCountsRef.current = onCounts;

  useEffect(() => inboxOnScreen(), []);

  // First load, then mark the window seen (finished and failed clear; review items stay, ENG).
  useEffect(() => {
    const key = new URLSearchParams(window.location.search).get('item');
    const at = inboxStore.get();
    if (key && !at.pendingKey) {
      if (at.selectedId !== key) askFor(key, addressByRule());
      else if (!addressByRule()) openedFromAddress(key);
    }
    if (noLoad) return;
    let cancelled = false;
    arriveInbox().then(async (first) => {
      if (cancelled || !first) return;
      try {
        await awayApi.seen();
        onCountsRef.current?.(first.counts.waiting_on_you);
      } catch {
        // the badge just stays until the next visit
      }
    });
    return () => {
      cancelled = true;
    };
  }, [noLoad]);

  // A pending `?item=` or Review press: looked for in the list, then in the older results.
  useEffect(() => {
    if (st.pendingKey && inbox) resolvePending();
  }, [st.pendingKey, inbox, loading, error, st.older]);
  const asked = st.pendingKey && inbox && !st.byRule ? (st.lookup ?? 'looking') : null;
  // Found among the older results, or only as a row of the list: that row comes into sight.
  const searched = useRef(false);
  useEffect(() => {
    const key = st.pendingKey;
    if (key && asked !== 'row') {
      searched.current = true;
      return;
    }
    if (!searched.current) return;
    searched.current = false;
    const id = key ? findItem(inbox, key)?.id : st.older.items?.some((i) => i.id === selectedId) ? selectedId : null;
    if (id) [...(listRef.current?.querySelectorAll<HTMLElement>('[data-option]') ?? [])].find((e) => e.dataset.option === id)?.scrollIntoView?.({ block: 'nearest' });
    // A phone shows the list at that row, so the search ends there.
    if (key && !wide) {
      select(null);
      setCrumb(null);
    }
    // the inbox and older lists are read as they were when the search ended
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [st.pendingKey, asked, selectedId, wide]);

  const sections = data ? sectionItems(data) : null;
  const bItems = batchItems(data);
  const showBatch = !!data?.batch && (bItems.length >= 2 || !!st.batch?.running);
  // The batch card left with the focus in it: the pane beside it takes it (or the status line), not the top of the page.
  useLayoutEffect(() => {
    if (cardHadFocus.current && !showBatch) (paneRef.current ?? statusRef.current)?.focus({ preventScroll: true });
    cardHadFocus.current = false;
  });
  const folded = new Set([...Object.values(sections?.runFor ?? {}), ...Object.values(sections?.handoffFor ?? {})].map((r) => r.id));
  const selectable = data ? [...data.items.filter((i) => opensInPane(i) && !folded.has(i.id)).map((i) => i.id), ...(showBatch ? ['batch'] : [])] : [];
  const selItem =
    selectedId && selectedId !== 'batch'
      ? (data?.items.find((i) => i.id === selectedId) ?? bItems.find((i) => i.id === selectedId) ?? data?.batch_items?.find((i) => i.id === selectedId) ?? st.older.items?.find((i) => i.id === selectedId) ?? null)
      : null;
  const selValid = selectedId === 'batch' ? showBatch || !!st.batch : !!selItem && opensInPane(selItem);

  // Desktop: something is always open. The first item (in queue order) on load, the next one after. Never in place of
  // an item that was asked for; the effects above can have asked or found one since this render.
  useEffect(() => {
    if (!wide || !data || selValid) return;
    const at = inboxStore.get();
    if (at.pendingKey || at.selectedId !== selectedId) return;
    // Needs you first, then Done: the first item that opens here, in the order the queue draws them.
    const order = sections ? [...sections.needs, ...sections.done] : data.items;
    const first = order.find((i) => opensInPane(i) && !folded.has(i.id))?.id ?? (showBatch ? 'batch' : null);
    if (first !== selectedId) select(first, true);
    // sections and folded come from data
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wide, data, selValid, selectedId, showBatch, st.pendingKey]);

  // The address carries the open item, or the one asked for, so a reload or a shared link opens it again.
  useEffect(() => {
    writeItemParam(st.pendingKey ?? (selValid && selectedId !== 'batch' ? selectedId : null), st.byRule);
  }, [selValid, selectedId, st.pendingKey, st.byRule]);

  // desk-cap-row: "Answer in Bell's chat" opens the desk bot's chat the way a pocket row does (thread, else its 1:1).
  const openDeskChat = useCallback(
    (it: DeskItem, l: DeskChatLink) =>
      onOpen({
        kind: 'pocket',
        id: it.id,
        kwant_id: l.kwant_id,
        kwant_name: it.kwant_name,
        title: `${it.guest_name} needs you`,
        summary: it.text,
        status: 'waiting',
        timestamp: it.asked_at,
        link: { thread_id: l.thread_id, channel_id: null, direct_kwant_id: l.kwant_id },
        message_id: null,
      } as unknown as AwayItem),
    [onOpen],
  );

  const pick = useCallback(
    (i: InboxItem) => {
      if (opensInPane(i)) {
        select(i.id);
        setCrumb(null);
        return;
      }
      // pa4c: a finished quiz opens its chat scrolled to the results card.
      if (i.kind === 'pocket') {
        const src = i.source?.kind === 'pocket' ? i.source : null;
        const link = i.link ?? i.result_link ?? { thread_id: src?.thread_id ?? null, channel_id: src?.channel_id ?? null, direct_kwant_id: src?.channel_id || src?.thread_id ? null : i.kwant_id };
        onOpen({ ...(i as unknown as AwayItem), link, message_id: src?.message_id ?? i.result_message_id ?? null });
        return;
      }
      onOpen(i as AwayItem);
    },
    [onOpen],
  );

  const act = async (item: InboxItem, run: () => Promise<unknown>, denied = false, said?: (reply: unknown) => { text: string; tone: 'ok' | 'info' }) => {
    if (inboxStore.get().busy) return;
    inboxStore.patch({ busy: item.id, notice: null });
    const title = awayTitle(item as AwayItem);
    try {
      const reply = await run();
      const late = item.kind === 'approval' && !denied ? lateAnswerText(reply, item.kwant_name) : null;
      const done = denied ? 'Denied, nothing ran:' : late ?? `Sent to ${item.kwant_name}:`;
      inboxStore.patch({ busy: null, notice: said ? said(reply) : { text: `${done} “${title}”`, tone: 'ok' } });
    } catch (err) {
      const n = failureNotice(err, title);
      inboxStore.patch({ busy: null, notice: { text: n.text, tone: n.error ? 'error' : 'info' } });
    }
    const next = await loadInbox();
    if (next) onCountsRef.current?.(next.counts.waiting_on_you);
  };

  const onAnswer = (item: InboxItem, choice: number) => act(item, () => awayApi.answer(item.id, choice));
  const onRetry = (item: InboxItem, approvalId: string) => act(item, () => awayApi.retryApproval(approvalId));
  // failed-handoff-retry: reruns the hand-off's board task, which sends the result back to the chat that asked.
  // The row says "Sent again" until it leaves the list; an error stays on the row, as well as in the notice.
  const focusAfterRender = useFocusAfterRender();
  const [retried, setRetried] = useState<Record<string, { sent: true } | { error: string; final?: boolean }>>({});
  useEffect(() => {
    setRetried((was) => {
      const ids = Object.keys(was);
      if (!ids.length || !data) return was;
      const kept = ids.filter((id) => data.items.some((i) => i.id === id));
      return kept.length === ids.length ? was : Object.fromEntries(kept.map((id) => [id, was[id]]));
    });
  }, [data]);
  const onRetryTask = async (item: InboxItem, taskId: string) => {
    if (inboxStore.get().busy) return;
    const title = awayTitle(item as AwayItem);
    const pressed = document.activeElement as HTMLElement | null;
    const { notice: shown } = inboxStore.get();
    inboxStore.patch({ busy: item.id, notice: null });
    try {
      if ((await awayApi.retryTask(taskId)) === NOT_NOW) {
        // Nothing was sent: the row is as it was, and its button has focus again.
        inboxStore.patch({ busy: null, notice: shown });
        focusAfterRender(() => (document.activeElement === document.body ? pressed : null));
        return;
      }
      setRetried((was) => ({ ...was, [item.id]: { sent: true } }));
      inboxStore.patch({ busy: null, notice: { text: `Sent again: “${title}”. ${HAND_OFF_RETRY_HINT}`, tone: 'ok' } });
    } catch (err) {
      const line = handOffRetryError(err);
      setRetried((was) => ({ ...was, [item.id]: { error: line, final: handOffRetryFinal(err) } }));
      inboxStore.patch({ busy: null, notice: { text: `${line} (“${title}”)`, tone: 'error' } });
    }
    const next = await loadInbox();
    if (next) onCountsRef.current?.(next.counts.waiting_on_you);
  };
  // routine-run-again: "Started." as Routines says it; the row leaves Needs you once the run starts (the reload).
  const onRunAgain = (item: InboxItem) =>
    act(item, () => runAgain(item as AwayItem), false, (r) => {
      const t = `“${awayTitle(item as AwayItem)}”`;
      // Skipped is news, not success: the info tone (Mira's design check, fix 2).
      return r === 'skipped' ? { text: `${t} is already running, so nothing new started.`, tone: 'info' } : { text: `Started: ${t}`, tone: 'ok' };
    });
  // party-card-and-results: the wall row acts on its next photo through the wall's own host actions; the reload
  // then shows the next one, or drops the row when none waits.
  const onWall = (item: InboxItem, action: 'approve' | 'hide') => {
    const w = wallNext(item);
    if (!w) return;
    const who = w.by ? ` from ${w.by}` : '';
    return act(item, () => pocketApi.hostAction(w.code, action, { ids: [w.id] }), false, () => ({
      text: action === 'approve' ? `Approved the photo${who}. It's on the wall now.` : `Hid the photo${who}. Guests won't see it.`,
      tone: 'ok',
    }));
  };
  const onResolve = (item: InboxItem, decision: ApprovalDecision, withoutBackup?: boolean, reason?: string) =>
    act(
      item,
      () => resolveFromList(item.id, onApprovalResolved, () => awayApi.resolve(item.id, decision, withoutBackup, reason)),
      decision === 'deny',
    );

  // J/K and arrows move through the queue; on desktop the selection follows a review row.
  const onListKey = (e: React.KeyboardEvent) => {
    const t = e.target as HTMLElement;
    if (t.getAttribute('role') !== 'option') return;
    const k = e.key;
    const dir = k === 'j' || k === 'J' || k === 'ArrowDown' ? 1 : k === 'k' || k === 'K' || k === 'ArrowUp' ? -1 : 0;
    if (!dir) return;
    e.preventDefault();
    const opts = Array.from(listRef.current?.querySelectorAll<HTMLElement>('[role="option"]') ?? []);
    const at = opts.indexOf(t);
    const next = opts[Math.min(opts.length - 1, Math.max(0, at + dir))];
    if (!next) return;
    next.focus();
    const id = next.dataset.option!;
    if (wide && (id === 'batch' || next.dataset.review !== undefined || next.dataset.done !== undefined)) select(id);
  };

  const onDone = (r: ReviewDone) => {
    const s = inboxStore.get();
    if (r.kind === 'stale') {
      // Part B 1: the pane says it, once; no status line, and the row only says files changed.
      const it = findItem(s.data, r.task_id) ?? findItem(s.data, s.selectedId);
      if (it) comeBack(it, r.paths ?? [], !!r.rechecking);
      return;
    }
    if (r.kind === 'refresh') {
      // The server has the newer word; the pane shows it after the reload, with nothing said here.
      const it = findItem(s.data, r.task_id);
      if (it) settleLocal(it.id);
      void loadInbox();
      return;
    }
    setNotice({ text: r.text, tone: 'ok' });
    const id = s.selectedId;
    // The item the pane just settled: the selected one, else the one with this task (F1: an Older row
    // approved from its pane left the open Older list only on reload, which never re-reads that list).
    const gone = findItem(s.data, id)?.task_id === r.task_id ? id : (findItem(s.data, r.task_id)?.id ?? null);
    if (id && id === gone) select(nextAfter(s.data, id), true);
    // Nothing open: a reload missed it while the answer was on its way. The search for it ends here, but not the search
    // for another task (a review's id is its task id).
    else if (!id && s.pendingKey === r.task_id) select(null);
    if (gone) leaveInbox(gone);
    void loadInbox();
  };

  const firstRow = sections ? [...sections.needs, ...sections.done][0]?.id : undefined;
  const firstFocusable = selectable.includes(selectedId ?? '') ? selectedId : (firstRow ?? (showBatch ? 'batch' : null));
  // R3: review items over 14 days old (the Older row at the end of Done).
  const older = olderCount(data);
  const empty = !!data && data.items.length === 0 && !showBatch && desk.length === 0 && older === 0;
  // R1: the one Needs you number, the same as the sidebar pill and the phone tab (`needsYouTotal`).
  const waitingTotal = inbox ? needsYouTotal(inbox, extraNeeds) : undefined;
  const headerLine = data ? (unreadLine(data, now, desk.length + extraNeeds, waitingTotal) ?? windowLabel(data.since, now)) : 'Everything that waits on you, in one place';
  const header = titled ? (
    <p className="shrink-0 px-5 md:px-10 py-2 text-meta text-zinc-400 truncate select-none" data-inbox-line>
      {headerLine}
    </p>
  ) : (
    <div className={`h-16 shrink-0 border-b border-hairline ${onBack && !wide ? 'px-2' : 'px-4'} flex items-center justify-between gap-3 select-none`}>
      {onBack && !wide && (
        <button type="button" onClick={onBack} aria-label="Back to chats" className="kw-focus shrink-0 p-2 -ml-0.5 -mr-2 rounded-lg text-zinc-300 hover:text-zinc-100 hover:bg-zinc-800">
          <ChevronLeft size={18} />
        </button>
      )}
      {/* #1804: one name per place, the sidebar's "Needs you". The grid keeps the Hand beside the title while h2 and p stay siblings. */}
      <div className="min-w-0 flex-1 grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-2">
        <Hand size={18} className="shrink-0 text-warn" aria-hidden="true" />
        <h2 className="text-title font-semibold text-zinc-100 truncate">Needs you</h2>
        <p className="col-span-2 text-meta text-zinc-400 truncate mt-0.5">{headerLine}</p>
      </div>
      <button
        type="button"
        onClick={() => void refreshInbox()}
        disabled={loading}
        className={`shrink-0 ${buttonClass({ variant: 'quiet', size: 'sm', edge: true })}`}
      >
        <RefreshCw size={12} className={loading ? 'animate-spin motion-reduce:animate-none' : ''} aria-hidden="true" />
        Refresh
      </button>
    </div>
  );

  const status = (
    <div ref={statusRef} tabIndex={-1} role="status" aria-live="polite" className="outline-none" data-inbox-status>
      {notice && (
        <p
          className={`px-3 py-2 rounded-lg border text-meta ${
            notice.tone === 'error' ? 'border-bad/30 bg-bad/10 text-bad' : notice.tone === 'info' ? 'border-zinc-500/30 bg-zinc-500/10 text-zinc-200' : 'border-ok/30 bg-ok/10 text-ok'
          }`}
        >
          {notice.text}
        </p>
      )}
    </div>
  );

  const queue = (
    <div className="flex-1 overflow-y-auto p-3 sm:p-4" aria-busy={loading}>
      <div className="space-y-4">
        {/* new-look-needs-you (E1, P2): the strips (pushes, spending stop, goals, facts, budgets) are rows of the Needs you
            list below. Before the list loads, or when nothing else is there, they stand above the all-clear line. */}
        {(!data || empty) && (
          <div className="space-y-2 empty:hidden" data-needs-strips>
            {top}
            {empty && <EmptyQueue />}
          </div>
        )}
        {error && (
          <div role="alert" className="px-3 py-2 rounded-lg border border-bad/20 bg-bad/5 flex items-center gap-2 text-meta text-bad" data-inbox-error>
            <span>Couldn’t load the Inbox: {error}</span>
            <button type="button" onClick={() => void loadInbox()} className="kw-focus ml-auto px-2 py-0.5 min-h-[28px] rounded border border-bad/30 hover:bg-bad/10">
              Retry
            </button>
          </div>
        )}
        {status}
        {!data && loading && <Skeleton />}
        {data && !empty && sections && (
          <div
            ref={listRef}
            role="listbox"
            aria-label="Needs you"
            aria-activedescendant={undefined}
            onKeyDown={onListKey}
            className={`space-y-5 ${error ? 'opacity-50' : ''}`}
          >
            {(['needs', 'done'] as const).map((key) => {
              const rows = sections[key];
              // E1: reviews close the Needs you list, so the "Low risk, checks passed" batch follows them there.
              const withBatch = key === 'needs' && showBatch;
              const deskRows = key === 'needs' ? desk : [];
              const extra = key === 'needs' ? extraNeeds : 0;
              // Decision A: the batch card is one row of Needs you, so the section's n is the one number.
              const count = rows.length + deskRows.length + extra + (withBatch ? 1 : 0);
              const sec = SECTION[key];
              // inbox-needs-zero-stays-calm (Mira): amber says something waits, so "Needs you · 0" is zinc-500. A strip
              // above the list that needs you (data-needs-you, the same rule that hides the empty line) makes it amber again.
              const headTone =
                key === 'needs' && count === 0 ? 'text-zinc-500 [[data-section=needs]:has([data-needs-strips]_[data-needs-you])_&]:text-warn' : sec.head;
              const row = (i: InboxItem) => (
                <QueueRow
                  key={`${i.kind}:${i.id}`}
                  item={i}
                  selected={selectedId === i.id && opensInPane(i)}
                  focusable={firstFocusable === i.id}
                  wide={wide}
                  busy={busy}
                  onPick={pick}
                  onAnswer={onAnswer}
                  onResolve={onResolve}
                  onRetry={onRetry}
                  onRunAgain={onRunAgain}
                  onRetryTask={onRetryTask}
                  retried={retried[i.id] ?? null}
                  onWall={onWall}
                  doneSummary={foldedLine(sections, i)}
                  now={now}
                  place={i.link?.channel_id ? (placeName?.(i.link.channel_id) ?? null) : null}
                  onOpenConnections={onOpenConnections}
                  onOpenTools={onOpenTools}
                  steps={steps}
                />
              );
              return (
                <div key={key} role="group" aria-labelledby={`inbox-${key}`} data-section={key}>
                  <h3 id={`inbox-${key}`} className="mb-2 flex items-center gap-1.5 text-meta font-semibold">
                    <span className={`inline-flex items-center gap-1.5 ${headTone}`}>
                      {sec.icon}
                      {sec.label}
                    </span>{' '}
                    <span className="normal-case tracking-normal font-normal text-zinc-400">· {count}</span>
                  </h3>
                  {key === 'needs' && (
                    <div className="mb-2 space-y-2 empty:hidden" data-needs-strips>
                      {top}
                    </div>
                  )}
                  {count - extra > 0 ? (
                    <ul role="presentation" className="space-y-2">
                      {deskRows.map((it) => (
                        <DeskNeedsRow key={it.id} item={it} onOpenChat={openDeskChat} />
                      ))}
                      {rows.map(row)}
                      {withBatch && (
                        <BatchCard
                          items={bItems}
                          selected={wide && selectedId === 'batch'}
                          focusable={firstFocusable === 'batch'}
                          wide={wide}
                          onPick={() => select('batch')}
                          hadFocus={cardHadFocus}
                        />
                      )}
                    </ul>
                  ) : extra > 0 ? (
                    <p className="px-1 text-meta text-zinc-400" data-needs-above>Nothing else needs you right now.</p>
                  ) : (
                    // A strip row above says something needs you, so "Nothing needs you" would contradict it.
                    <p className={`px-1 text-meta text-zinc-400${key === 'needs' ? ' [[data-needs-strips]:has([data-needs-you])~&]:hidden' : ''}`}>{sec.empty}</p>
                  )}
                  {/* Decision A (Mira, 0.12.6): the Older row closes the Needs you list, after the reviews and the batch. */}
                  {key === 'needs' && (
                    <OlderResults count={older} older={st.older} onToggle={toggleOlder} onRetry={() => void loadOlder()} onMore={showMoreOlder} row={row} />
                  )}
                  {key === 'done' && count > 0 && (
                    <p className="mt-3 px-1 text-meta text-zinc-400" data-done-footer>
                      {DONE_FOOTER}
                    </p>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );

  const openFromBatch = (id: string) => {
    const it = data?.items.find((i) => i.id === id) ?? bItems.find((i) => i.id === id);
    if (it) select(id);
  };

  const crumbBar = crumb ? (
    <button
      type="button"
      onClick={() => {
        setCrumb(null);
        onCrumb?.(crumb);
      }}
      className="kw-focus mb-3 inline-flex items-center gap-1 min-h-[32px] px-1.5 -ml-1.5 rounded-md text-meta text-zinc-300 hover:text-zinc-100"
      data-crumb={crumb}
    >
      <ChevronLeft size={14} aria-hidden="true" /> Back to {CRUMB_LABEL[crumb]}
    </button>
  ) : null;

  const paneBody =
    selectedId === 'batch' && selValid ? (
      <BatchPane wide={wide} onOpenItem={openFromBatch} />
    ) : selItem && opensInPane(selItem) ? (
      <ItemPane
        key={selItem.id}
        item={selItem}
        runItem={sections?.runFor[selItem.id] ?? null}
        entry={crumb ?? 'inbox'}
        onDone={onDone}
        onHeldResolved={(approvalId, status) => markHeld(selItem.id, approvalId, status)}
        onOpenItemChat={(i) => onOpen(i as AwayItem)}
        onOpenMessage={onOpenMessage}
        onEditRoutine={onEditRoutine}
        placeName={placeName}
        api={doneApi}
        initial={doneDetails?.[selItem.id]}
        now={now}
      />
    ) : // #1804: an empty page says so once, in the list ("You’re all caught up"); the pane stays quiet
      asked && (
        <AskedFor
          lookup={asked}
          listFailed={!!error}
          wide={wide}
          onAgain={() => {
            paneRef.current?.focus();
            lookAgain();
          }}
        />
      );

  const paneLabel = selectedId === 'batch' ? 'Low risk, checks passed' : selItem ? selItem.title : asked ? ASKED_TITLE[asked] : 'Item';

  if (wide && empty && !asked) {
    // #1804: nothing to open, so no empty pane beside an empty list: the list takes the page and says it once
    return (
      <div className="flex-1 min-w-0 flex flex-col h-full bg-zinc-950 overflow-hidden" data-inbox-new="wide" data-inbox-empty>
        {header}
        {queue}
      </div>
    );
  }

  if (wide) {
    return (
      <div className="flex-1 min-w-0 flex h-full bg-zinc-950 overflow-hidden" data-inbox-new="wide">
        <div className="w-[392px] shrink-0 flex flex-col border-r border-zinc-800/80 min-h-0">
          {header}
          {queue}
        </div>
        <div ref={paneRef} tabIndex={-1} role="region" aria-label={paneLabel} className={`flex-1 min-w-0 overflow-y-auto px-6 pt-4 outline-none ${error && !asked ? 'opacity-60' : ''}`} data-item-pane>
          <div className="max-w-[640px] min-h-full flex flex-col pb-4">
            {crumbBar}
            <div className="flex-1">{paneBody}</div>
          </div>
        </div>
      </div>
    );
  }

  // Phone and narrow windows: the queue, or the open item as a full page.
  const open = (asked && asked !== 'row') || (selValid && selectedId && (selectedId === 'batch' || selItem));
  const position = (() => {
    if (!sections || !selItem || crumb) return null;
    for (const key of ['needs', 'done'] as const) {
      const rows = sections[key].filter((i) => opensInPane(i));
      const at = rows.findIndex((i) => i.id === selItem.id);
      if (at >= 0) return `${SECTION[key].short} · ${at + 1} of ${rows.length}`;
    }
    return null;
  })();
  if (open) {
    const back = () => {
      if (crumb) {
        setCrumb(null);
        select(null);
        onCrumb?.(crumb);
      } else select(null);
    };
    return (
      <div className="flex-1 min-w-0 flex flex-col h-full bg-zinc-950 overflow-hidden" data-inbox-new="item">
        <div className="h-14 shrink-0 border-b border-zinc-800/80 px-2 flex items-center gap-1">
          <button type="button" onClick={back} className="kw-focus inline-flex items-center gap-1 min-h-[44px] px-2 rounded-lg text-ui text-zinc-200 hover:bg-zinc-800" data-item-back>
            <ChevronLeft size={18} aria-hidden="true" /> {crumb ? CRUMB_LABEL[crumb] : 'Needs you'}
          </button>
          {position && (
            <span className="ml-auto pr-2 text-meta text-zinc-400 tabular-nums" data-item-position>
              {position}
            </span>
          )}
        </div>
        <div ref={paneRef} tabIndex={-1} role="region" aria-label={paneLabel} className="flex-1 overflow-y-auto px-4 pt-4 flex flex-col outline-none" data-item-pane>
          <div className="flex-1 flex flex-col pb-4">
            {status}
            <div className="flex-1 mt-2">{paneBody}</div>
          </div>
        </div>
      </div>
    );
  }
  return (
    <div className="flex-1 min-w-0 flex flex-col h-full bg-zinc-950 overflow-hidden" data-inbox-new="list">
      {header}
      {queue}
    </div>
  );
};
