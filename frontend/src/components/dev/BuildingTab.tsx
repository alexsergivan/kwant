// df6b frameworks-building-tab (Iris): the Dev desk's Building tab (design.md §3, Mira). One card per change
// a coding team works on: its branch, its Framework, the step strip (labelled dots on desktop, a segmented
// bar with the full list one tap away on phone) and a footer by state. Data: ../../dev/building.

import React, { useEffect, useId, useState, useSyncExternalStore } from 'react';
import { AlertCircle, ArrowUp, Check, ChevronDown, ChevronRight, ChevronUp, GitBranch, GitPullRequest, Hand, RefreshCw } from 'lucide-react';
import type { Framework } from '../../frameworks';
import type { DevBotRef, DevTeamRef } from '../../devMode';
import {
  BuildingData,
  buildingStore,
  Change,
  ChangeStep,
  changeState,
  changeTime,
  currentIndex,
  doneLine,
  earnsTested,
  endedStep,
  frameworkChip,
  furthestReached,
  shownChange,
  stepAria,
  stepDoer,
  stepSub,
  stepWearers,
  teamHandle,
} from '../../dev/building';
import { ModernAvatar } from '../ModernAvatar';
import { buttonClass } from '../Button';

/** App re-sends the `dev_card` SSE as this window event (DevDesk's DEV_CARD_EVENT; repeated here to keep the import one-way). */
const DEV_CARD_EVENT = 'kwant:dev-card';

const NONE: BuildingData = { changes: null, loading: false, error: null, missing: false };

/** The space's coding teams' changes: read on open, on Refresh and when a dev card event arrives. */
export function useBuilding(space: string, teams: DevTeamRef[], on: boolean): BuildingData {
  const data = useSyncExternalStore(buildingStore.subscribe, () => buildingStore.get(space), () => NONE);
  const coding = teams.filter((t) => t.coding);
  const key = coding.map((t) => t.id).join(',');
  useEffect(() => {
    if (!on || !key) return undefined;
    const list = coding.map((t) => ({ id: t.id, name: t.name, hats: t.hats }));
    void buildingStore.load(space, list);
    const onCard = (e: Event) => {
      const d = (e as CustomEvent<{ space_id?: string }>).detail;
      if (d?.space_id === space) void buildingStore.load(space, list);
    };
    window.addEventListener(DEV_CARD_EVENT, onCard);
    return () => window.removeEventListener(DEV_CARD_EVENT, onCard);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [space, on, key]);
  return data;
}

/** The Building tab shows while Dev mode is on, a coding team exists and the server has the route. */
export const buildingOn = (on: boolean, teams: DevTeamRef[] | undefined, data: BuildingData): boolean =>
  on && !!teams?.some((t) => t.coding) && !data.missing;

const focusRing = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400';

export interface BuildingPanelProps {
  data: BuildingData;
  teams: DevTeamRef[];
  frameworks: Framework[] | null;
  phone: boolean;
  /** What the error line names ("acme/web"), when Dev mode watches one repo. */
  repoName?: string | null;
  now?: number;
  onRetry: () => void;
  /** "Open the approval ›": the team chat scrolled to the lead's Needs-you card (gate_id), or the team chat. */
  onOpenApproval?: (change: Change) => void;
}

interface Names {
  bot: (id: string | null | undefined) => DevBotRef | null;
  team: (id: string) => DevTeamRef | null;
}

export const BuildingPanel: React.FC<BuildingPanelProps> = ({ data, teams, frameworks, phone, repoName, now, onRetry, onOpenApproval }) => {
  const bots = new Map<string, DevBotRef>();
  for (const t of teams) for (const b of [...(t.lead ? [t.lead] : []), ...(t.members ?? [])]) bots.set(b.id, b);
  const names: Names = { bot: (id) => (id ? bots.get(id) ?? null : null), team: (id) => teams.find((t) => t.id === id) ?? null };
  const changes = data.changes ?? [];
  if (data.loading && !data.changes) return <BuildingSkeleton />;
  return (
    <div className="space-y-3" data-building-panel>
      {data.error && <BuildingError repoName={repoName} onRetry={onRetry} busy={data.loading} />}
      {changes.length
        ? changes.map((c) => <ChangeCard key={c.change_id} change={c} names={names} frameworks={frameworks} phone={phone} now={now} onOpenApproval={onOpenApproval} />)
        : !data.error && <BuildingEmpty team={teams[0]?.name ?? null} />}
    </div>
  );
};

// ---------------------------------------------------------------------------
// The card

export const ChangeCard: React.FC<{
  change: Change;
  names: Names;
  frameworks: Framework[] | null;
  phone: boolean;
  now?: number;
  onOpenApproval?: (change: Change) => void;
}> = ({ change: c, names, frameworks, phone, now, onOpenApproval }) => {
  const state = changeState(c);
  const team = names.team(c.team_id);
  const lead = names.bot(c.lead_bot_id) ?? team?.lead ?? null;
  const framework = frameworks?.find((f) => f.id === c.framework_id);
  const hats = team?.hats;
  const who = (s: ChangeStep) => {
    const wearers = stepWearers(c, s.id, framework, hats).map((id) => names.bot(id)?.name ?? '').filter(Boolean);
    const doerId = stepDoer(c, s.id, framework, hats);
    return { wearers, doer: names.bot(doerId)?.name ?? null, doerBot: names.bot(doerId) };
  };
  const titleId = useId();
  const time = changeTime(c.created_at, now);
  const chip = frameworkChip(c, frameworks);
  return (
    <article
      aria-labelledby={titleId}
      className={`kw-card ${phone ? 'px-4 py-3.5' : 'px-5 py-4'} ${state === 'waiting' ? '!border-warn' : ''}`}
      data-building-card={c.change_id}
      data-state={state}
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5">
        {c.branch && (
          <span className="inline-flex max-w-full items-center gap-1 rounded-md bg-sunken px-1.5 py-0.5 font-mono text-meta text-zinc-200" data-building-branch>
            <GitBranch size={11} aria-hidden="true" className="shrink-0 text-zinc-400" />
            <span className="truncate">{c.branch}</span>
          </span>
        )}
        {chip && (
          <span className="kw-chip text-zinc-300" data-building-framework>
            {chip}
          </span>
        )}
        {earnsTested(c) && (
          // new-look-devdesk: a plain ok chip here. The one holo on the Dev desk is "Tested" on a merged What landed card
          // (direction.md:404); a change still in the Building tab hasn't landed yet.
          <span className="kw-chip kw-chip-ok" title="The review step’s tests passed" data-building-tested>
            <Check size={12} aria-hidden="true" />
            Tested
          </span>
        )}
        {time && (
          <time dateTime={c.created_at} className="ml-auto shrink-0 text-meta tabular-nums text-zinc-400">
            {time}
          </time>
        )}
      </div>
      <h3 id={titleId} className="mt-2 text-body leading-6 font-semibold text-zinc-50 break-words">
        {c.title}
      </h3>
      {c.fallback_reason && (
        <p className="mt-0.5 text-meta text-zinc-400" data-building-fallback>
          {c.fallback_reason}
        </p>
      )}
      <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 text-meta text-zinc-400" data-building-meta>
        <span>Asked by you</span>
        {team && (
          <>
            <span aria-hidden="true">·</span>
            <span className="font-semibold text-zinc-200">{team.name}</span>
          </>
        )}
        {lead && (
          <>
            <span aria-hidden="true">·</span>
            <span className="inline-flex items-center gap-1">
              <ModernAvatar role={lead.avatar} name={lead.name} kwantId={lead.id} size={14} modelBadge={false} />
              {lead.name} leads
            </span>
          </>
        )}
      </div>
      {phone ? <PhoneStrip change={shownChange(c)} state={state} who={who} /> : <DesktopStrip change={shownChange(c)} who={who} />}
      <Footer change={c} state={state} who={who} phone={phone} team={team} onOpenApproval={onOpenApproval} />
    </article>
  );
};

type Who = (s: ChangeStep) => { wearers: string[]; doer: string | null; doerBot: DevBotRef | null };

// ---------------------------------------------------------------------------
// Nodes

const Node: React.FC<{ step: ChangeStep; who: Who; size: 24 | 22 }> = ({ step, who, size }) => {
  const px = size === 24 ? 'w-6 h-6' : 'w-[22px] h-[22px]';
  switch (step.status) {
    case 'done':
      return (
        <span className={`${px} shrink-0 rounded-full bg-sky-600 text-white grid place-items-center`} data-node="done">
          <Check size={13} strokeWidth={3} aria-hidden="true" />
        </span>
      );
    case 'now': {
      const bot = who(step).doerBot;
      // The halo is a still tint: no pulse at any time (design.md "States, motion, a11y").
      return (
        <span className="shrink-0 rounded-full bg-sky-400/15 p-[3px] -m-[3px]" data-node="now">
          <span className={`${px} rounded-full bg-surface-overlay ring-2 ring-sky-400 grid place-items-center overflow-hidden`}>
            {bot ? <ModernAvatar role={bot.avatar} name={bot.name} kwantId={bot.id} size={16} modelBadge={false} /> : <span className="w-2 h-2 rounded-full bg-sky-300" />}
          </span>
        </span>
      );
    }
    case 'waiting':
      return (
        <span className={`${px} shrink-0 rounded-full border-2 border-warn bg-warn/10 text-warn grid place-items-center`} data-node="waiting">
          <Hand size={12} aria-hidden="true" />
        </span>
      );
    case 'skipped':
      return <span className={`${px} shrink-0 rounded-full border-2 border-dashed border-zinc-600`} data-node="skipped" />;
    case 'unconfirmed':
      return (
        <span className={`${px} shrink-0 rounded-full border-2 border-zinc-500 grid place-items-center`} data-node="unconfirmed">
          <span className="w-2 h-0.5 rounded-full bg-zinc-400" />
        </span>
      );
    default:
      return <span className={`${px} shrink-0 rounded-full border-2 border-zinc-600`} data-node="upcoming" />;
  }
};

const LABEL_TONE: Record<ChangeStep['status'], string> = {
  done: 'text-zinc-100 font-semibold',
  now: 'text-zinc-50 font-semibold',
  waiting: 'text-warn font-semibold',
  skipped: 'text-zinc-500 font-normal',
  upcoming: 'text-zinc-400 font-semibold',
  unconfirmed: 'text-zinc-300 font-semibold',
};
const SUB_TONE: Record<ChangeStep['status'], string> = {
  done: 'text-zinc-400',
  now: 'text-sky-300',
  waiting: 'text-warn',
  skipped: 'text-zinc-500',
  upcoming: 'text-zinc-400',
  unconfirmed: 'text-zinc-400',
};

/** A done step's label links to its file (new tab), title = its path. */
const StepLabel: React.FC<{ step: ChangeStep; className: string }> = ({ step, className }) =>
  step.status === 'done' && step.file_url ? (
    <a
      href={step.file_url}
      target="_blank"
      rel="noopener noreferrer"
      title={step.file_path ?? undefined}
      className={`${className} underline decoration-sky-300/55 underline-offset-2 hover:decoration-sky-300 rounded-sm ${focusRing}`}
      data-step-file
    >
      {step.label}
      <span className="sr-only"> (opens {step.file_path ?? 'the file'} in a new tab)</span>
    </a>
  ) : (
    <span className={className}>{step.label}</span>
  );

// ---------------------------------------------------------------------------
// Desktop strip: one column per step, connectors accent up to the furthest reached step.

const DesktopStrip: React.FC<{ change: Change; who: Who }> = ({ change: c, who }) => {
  const reached = furthestReached(c);
  const two = c.steps.length === 2;
  return (
    <ol
      aria-label="Steps"
      className="mt-4 grid pb-1"
      style={{ gridTemplateColumns: two ? 'repeat(2, 160px)' : `repeat(${c.steps.length}, minmax(0, 1fr))` }}
      data-building-strip="desktop"
    >
      {c.steps.map((s, i) => {
        const next = c.steps[i + 1];
        const accent = !!next && i + 1 <= reached && next.status !== 'skipped' && s.status !== 'skipped';
        const dashed = !!next && (next.status === 'skipped' || s.status === 'skipped');
        return (
          <li key={s.id} aria-label={stepAria(s)} className="relative flex min-w-0 flex-col items-center px-1 text-center" data-step={s.id} data-status={s.status}>
            {next && (
              <span
                aria-hidden="true"
                className={`absolute top-[11px] left-[calc(50%+16px)] right-[calc(-50%+16px)] ${dashed ? 'border-t-2 border-dashed border-zinc-600' : accent ? 'h-0.5 bg-sky-400' : 'h-px mt-px bg-zinc-700'}`}
                data-connector={accent ? 'reached' : dashed ? 'skipped' : 'ahead'}
              />
            )}
            <Node step={s} who={who} size={24} />
            <StepLabel step={s} className={`mt-2 max-w-full break-words text-meta leading-4 ${LABEL_TONE[s.status]}`} />
            <span className={`max-w-full break-words text-meta leading-4 ${SUB_TONE[s.status]}`} data-step-sub>
              {stepSub(s, who(s))}
            </span>
          </li>
        );
      })}
    </ol>
  );
};

// ---------------------------------------------------------------------------
// Phone strip: a segmented bar, one line, and "All steps ▾" with the full list in 44 px rows.

const SEGMENT: Record<ChangeStep['status'], string> = {
  done: 'bg-sky-600',
  now: 'bg-sky-300',
  waiting: 'bg-warn',
  skipped: 'border border-dashed border-zinc-600',
  upcoming: 'bg-zinc-700',
  unconfirmed: 'bg-zinc-500',
};

/** `state` is the real change's (the strip gets the shown copy, where an ended change has no waiting step). */
const PhoneStrip: React.FC<{ change: Change; state: ReturnType<typeof changeState>; who: Who }> = ({ change: c, state, who }) => {
  const [open, setOpen] = useState(false);
  const listId = useId();
  const i = currentIndex(c);
  const step = c.steps[Math.max(0, i)];
  const sub = step ? stepSub(step, who(step)) : '';
  return (
    <div className="mt-3" data-building-strip="phone">
      <div className="flex gap-[3px]" aria-hidden="true" data-building-bar>
        {c.steps.map((s) => (
          <span key={s.id} className={`h-1.5 min-w-0 flex-1 rounded-full ${SEGMENT[s.status]}`} data-segment={s.status} />
        ))}
      </div>
      <div className="mt-1 flex items-center gap-2">
        <p className="min-w-0 flex-1 text-meta text-zinc-400" data-building-line>
          {state === 'done' ? (
            <>
              <strong className="font-semibold text-zinc-100">Done</strong> · {doneLine(c)}
            </>
          ) : state === 'ended' ? (
            <>
              <strong className="font-semibold text-zinc-100">Ended</strong> · {step?.label} · {sub}
            </>
          ) : (
            <>
              Step {Math.max(i, 0) + 1} of {c.steps.length} · <strong className="font-semibold text-zinc-100">{step?.label}</strong> ·{' '}
              <span className={step?.status === 'waiting' ? 'text-warn' : step?.status === 'now' ? 'text-zinc-300' : ''}>{sub}</span>
            </>
          )}
        </p>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={listId}
          onClick={() => setOpen((o) => !o)}
          className={`-mr-2 shrink-0 ${buttonClass({ variant: 'quiet', size: 'sm' })}`}
          data-building-all-steps
        >
          {open ? 'Hide steps' : 'All steps'}
          {open ? <ChevronUp size={14} aria-hidden="true" /> : <ChevronDown size={14} aria-hidden="true" />}
        </button>
      </div>
      <ol id={listId} aria-label="Steps" hidden={!open} className="border-t border-hairline" data-building-list>
        {c.steps.map((s) => {
          const w = who(s);
          const author = s.status === 'now' && w.doer ? w.doer : w.wearers.join(' and ');
          const row = (
            <>
              <Node step={s} who={who} size={22} />
              <span className="min-w-0 flex-1">
                <span className={`block text-ui leading-5 ${LABEL_TONE[s.status]}`}>
                  {s.label}
                  {s.status === 'waiting' && <span> · Waiting for you</span>}
                  {s.status === 'skipped' && <span> · Skipped</span>}
                  {s.status === 'unconfirmed' && <span> · Not confirmed</span>}
                </span>
                {(author || s.file_path) && (
                  <span className="block truncate text-meta leading-4 text-zinc-400">
                    {author}
                    {author && s.file_path ? ' · ' : ''}
                    {s.file_path && <code className="font-mono">{s.file_path}</code>}
                  </span>
                )}
              </span>
              {s.file_url && <ChevronRight size={16} aria-hidden="true" className="shrink-0 text-zinc-400" />}
            </>
          );
          return (
            <li key={s.id} aria-label={stepAria(s)} className="border-b border-hairline last:border-b-0" data-step={s.id} data-status={s.status}>
              {s.file_url ? (
                <a href={s.file_url} target="_blank" rel="noopener noreferrer" title={s.file_path ?? undefined} className={`flex min-h-[44px] items-center gap-3 py-2 rounded-md ${focusRing}`} data-step-file>
                  {row}
                  <span className="sr-only"> (opens the file in a new tab)</span>
                </a>
              ) : (
                <div className="flex min-h-[44px] items-center gap-3 py-2">{row}</div>
              )}
            </li>
          );
        })}
      </ol>
    </div>
  );
};

// ---------------------------------------------------------------------------
// Footer by state

const GITHUB_REPO = /^https:\/\/github\.com\/([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+?)(?:\.git)?(?:\/|$)/;

/** "https://github.com/acme/web/pull/214", from a step's GitHub file link or the team's GitHub repo; null otherwise
 * (the API has no pr_url yet: impl.md "For Juno"). */
export function pullUrl(c: Change, n: number, repoUrl?: string | null): string | null {
  for (const u of [...c.steps.map((s) => s.file_url), repoUrl]) {
    const m = u?.match(GITHUB_REPO);
    if (m) return `https://github.com/${m[1]}/${m[2]}/pull/${n}`;
  }
  return null;
}

const Footer: React.FC<{
  change: Change;
  state: ReturnType<typeof changeState>;
  who: Who;
  phone: boolean;
  team: DevTeamRef | null;
  onOpenApproval?: (change: Change) => void;
}> = ({ change: c, state, who, phone, team, onOpenApproval }) => {
  const shell = `mt-3 border-t border-hairline pt-3 flex ${phone ? 'flex-col items-stretch gap-2.5' : 'items-center gap-3'}`;
  const quiet = `${buttonClass({ variant: 'quiet', edge: true })} justify-center ${phone ? 'w-full' : 'shrink-0'}`;
  if (state === 'waiting') {
    // new-look-devdesk (direction.md:272): the card waiting on you is outlined in warn; its footer is a warn-soft
    // band with the card's one primary button.
    const step = c.steps.find((s) => s.status === 'waiting')!;
    return (
      <div className={`mt-4 rounded-xl bg-warn-soft px-3 py-2.5 flex ${phone ? 'flex-col items-stretch gap-2.5' : 'items-center gap-3'}`} data-building-footer="waiting">
        <p className="min-w-0 flex-1 flex items-center gap-2 text-ui text-zinc-100">
          <Hand size={16} aria-hidden="true" className="shrink-0 text-warn" />
          <span>
            <span className="font-semibold text-warn">Waiting for you</span> · {c.gate_line ?? (c.gate_id ? `Approve the ${step.label}` : `Check the ${step.label}`)}
          </span>
        </p>
        {onOpenApproval && (
          <button type="button" onClick={() => onOpenApproval(c)} className={`${buttonClass({ variant: 'primary' })} justify-center ${phone ? 'w-full' : 'shrink-0'}`} data-building-open-approval>
            {!c.gate_id ? 'Open the team chat' : c.gate_line ? 'Open the card' : 'Open the approval'}
            <ChevronRight size={15} aria-hidden="true" />
          </button>
        )}
      </div>
    );
  }
  if (state === 'ended') {
    // Closed with a step left unconfirmed (tests failed or no proof): nothing to answer, so no amber and no
    // primary button, only the way to the team chat to read why.
    const step = endedStep(c);
    return (
      <div className={shell} data-building-footer="ended">
        <p className="min-w-0 flex-1 text-ui text-zinc-300">{step ? `Ended · the ${step.label} wasn’t confirmed` : 'Ended'}</p>
        {onOpenApproval && (
          <button type="button" onClick={() => onOpenApproval({ ...c, gate_id: null })} className={quiet} data-building-open-chat>
            Open the team chat
            <ChevronRight size={15} aria-hidden="true" />
          </button>
        )}
      </div>
    );
  }
  if (state === 'building') {
    const now = c.steps.find((s) => s.status === 'now') ?? c.steps.find((s) => s.status === 'upcoming');
    const bot = now ? who(now).doer : null;
    return (
      <div className={shell} data-building-footer="building">
        <p className="min-w-0 flex-1 text-ui text-zinc-300">{bot ? `${bot} is building. You get a pull request to merge.` : 'The team is building. You get a pull request to merge.'}</p>
      </div>
    );
  }
  const last = c.steps[c.steps.length - 1];
  const tester = earnsTested(c) && last ? who(last).doer : null;
  const url = c.pr_number ? pullUrl(c, c.pr_number, team?.repo_url) : null;
  const parts = ['All steps done', tester ? `${tester} ran the tests` : null, c.pr_number ? 'ready for you to merge' : null].filter(Boolean);
  return (
    <div className={shell} data-building-footer="done">
      <p className="min-w-0 flex-1 text-ui text-zinc-300">{parts.join(' · ')}</p>
      {c.pr_number &&
        (url ? (
          <a href={url} target="_blank" rel="noopener noreferrer" className={quiet} data-building-open-pr>
            <GitPullRequest size={15} aria-hidden="true" />
            Open pull request #{c.pr_number}
          </a>
        ) : (
          <span className="shrink-0 text-meta text-zinc-300" data-building-pr>
            Pull request #{c.pr_number}
          </span>
        ))}
    </div>
  );
};

// ---------------------------------------------------------------------------
// Empty, loading, error

export const BuildingEmpty: React.FC<{ team: string | null }> = ({ team }) => (
  <div className="rounded-2xl border border-dashed border-hairline-strong px-5 py-6 flex flex-col sm:flex-row items-start gap-4 sm:gap-6" data-building-empty>
    <span className="shrink-0 sm:pt-1" aria-hidden="true">
      <ModernAvatar role="architect" name="" size={56} modelBadge={false} />
    </span>
    <div className="min-w-0 flex-1">
      <p className="text-ui font-semibold text-zinc-100">Nothing building yet.</p>
      <p className="mt-1 text-meta text-zinc-400">
        Ask {team ?? 'a coding team'} for a change and its steps show here: who is on which step, and where it waits for you.
      </p>
      {team && (
        <p className="mt-3 inline-flex max-w-full items-center gap-1.5 rounded-full bg-sunken px-3 py-1.5 text-meta text-zinc-300" data-building-hint>
          <ArrowUp size={13} aria-hidden="true" className="shrink-0" />
          <span className="break-words">Try: “{teamHandle(team)} add CSV export to the reports page”</span>
        </p>
      )}
    </div>
  </div>
);

/** Card skeletons: still grey bars, no shimmer (design.md §3 Loading). */
export const BuildingSkeleton: React.FC = () => (
  <div className="space-y-3" data-building-loading role="status" aria-label="Reading the steps">
    {[0, 1].map((i) => (
      <div key={i} className="kw-card px-5 py-4" aria-hidden="true">
        <span className="kw-dv-skel-bar block h-5 w-28 rounded-full" />
        <span className="kw-dv-skel-bar block mt-3 h-3.5" style={{ width: `${60 - i * 12}%` }} />
        <div className="mt-4 flex gap-[3px]">
          {[0, 1, 2, 3, 4, 5, 6].map((k) => (
            <span key={k} className="kw-dv-skel-bar h-1.5 flex-1 rounded-full" />
          ))}
        </div>
      </div>
    ))}
  </div>
);

export const BuildingError: React.FC<{ repoName?: string | null; onRetry: () => void; busy?: boolean }> = ({ repoName, onRetry, busy }) => (
  <div role="alert" className="kw-card px-5 py-4" data-building-error>
    <span className="kw-chip kw-chip-bad inline-flex items-center gap-1.5">
      <AlertCircle size={13} aria-hidden="true" />
      Can’t read the steps
    </span>
    <p className="mt-2 text-meta text-zinc-300">The Dev desk couldn’t reach {repoName || 'your coding teams'}. Steps show again when it can.</p>
    <div className="mt-3 border-t border-hairline pt-3">
      <button type="button" onClick={onRetry} disabled={busy} className={`${buttonClass({ variant: 'quiet', edge: true })} disabled:opacity-50 disabled:cursor-not-allowed`} data-building-retry>
        <RefreshCw size={14} aria-hidden="true" className={busy ? 'animate-spin motion-reduce:animate-none' : ''} />
        Try again
      </button>
    </div>
  </div>
);
