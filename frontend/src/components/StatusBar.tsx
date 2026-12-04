// new-look-statusbar (C2): the 28 px line at the bottom of the desktop window, and its drawer. Desktop only (the phone
// has none: screens-2 row 4, its numbers live in Panel › Bot › Usage). Formatting and the live numbers are in
// ../statusBar.ts; this file only draws them.
import React, { useCallback, useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import type { LucideIcon } from 'lucide-react';
import { ArrowDownUp, ArrowUpCircle, ChevronDown, ChevronUp, CircleDollarSign, CircleDot, Cpu, Gauge, Hand, Loader2, Timer, Wrench, AlertTriangle, CheckCircle2 } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { AppUpdateBannerView, ViewProps as UpdateViewProps, useUpdateView } from './AppUpdateBanner';
import { compactTokens, formatCost, modelUsageApi } from '../modelUsage';
import { budgetStore } from '../botBudget';
import { lastRunOf, liveRunOf, subscribeKwant } from '../kwantActivity';
import { RunsOn, runsOnLabel, EngineInfo } from '../engines';
import { ActivityStep } from '../activity';
import {
  Cell,
  CellKey,
  LiveUsage,
  barCells,
  barLabel,
  contextOf,
  costNote,
  costText,
  monthLabel,
  percentText,
  readOpen,
  saveOpen,
  speedText,
  subscribeUsage,
  todayCost,
  toolsByName,
  updateChipText,
  usageForContext,
  usageVersion,
} from '../statusBar';

export interface StatusBarBot {
  id: string;
  name: string;
  avatar_sprite?: string;
  last_ran_on?: RunsOn | null;
}

interface Props {
  /** The open chat's bot; null in a channel or with nothing open (then only the update chip shows). */
  bot: StatusBarBot | null;
  /** The open chat (context id). */
  contextId: string | null;
  /** The running turn in this chat, when there is one. */
  turn: { turn_id: string; since?: string } | null;
  /** What the bot is doing, as workingLabel words ("reading fort-collins.csv"); null while resting. */
  action: string | null;
  /** The running turn's steps, for Tools by name. */
  steps: readonly ActivityStep[] | null;
  engines: EngineInfo[] | null;
}

const ICON: Partial<Record<CellKey, LucideIcon>> = {
  model: Cpu,
  tools: Wrench,
  speed: Gauge,
  tokens: ArrowDownUp,
  cost: CircleDollarSign,
  elapsed: Timer,
};

// Cells that give way first when the window is narrow; the drawer always has every number.
const NARROW: Partial<Record<CellKey, string>> = {
  tools: 'hidden lg:inline-flex',
  speed: 'hidden lg:inline-flex',
  tokens: 'hidden xl:inline-flex',
  context: 'hidden md:inline-flex',
};

const useNow = (on: boolean): number => {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    setNow(Date.now());
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [on]);
  return now;
};

/** Re-renders when this bot's run changes (turn_runs_on, a turn ending). */
function useBotRun(id: string | undefined): RunsOn | null {
  const sub = useCallback((l: () => void) => (id ? subscribeKwant(id, l) : () => undefined), [id]);
  const live = useSyncExternalStore(sub, () => liveRunOf(id) ?? null, () => liveRunOf(id) ?? null);
  const last = useSyncExternalStore(sub, () => lastRunOf(id) ?? null, () => lastRunOf(id) ?? null);
  return live ?? last;
}

export const StatusBar: React.FC<Props> = ({ bot, contextId, turn, action, steps, engines }) => {
  const [open, setOpen] = useState(readOpen);
  const drawerId = useId();
  const toggleRef = useRef<HTMLButtonElement>(null);
  useSyncExternalStore(subscribeUsage, usageVersion, usageVersion);
  const update = useUpdateView();
  const run = useBotRun(bot?.id);
  const running = !!turn;
  const now = useNow(running);

  const stored = usageForContext(contextId);
  // The numbers belong to this chat's running turn, or (resting) its last reply; a turn that sent none shows none.
  const usage = stored && (!turn || stored.turn_id === turn.turn_id) ? stored : null;
  const since = turn?.since ? Date.parse(turn.since) : NaN;
  const elapsedMs = running ? (Number.isFinite(since) ? Math.max(0, now - since) : usage?.elapsed_ms ?? null) : null;
  const ranOn = run ?? bot?.last_ran_on ?? null;
  const model = usage?.model_name ?? (ranOn ? runsOnLabel(ranOn, engines) : null);

  const setAndSave = (next: boolean) => {
    setOpen(next);
    saveOpen(next);
  };

  if (!bot && !update) return null;
  const cells = bot ? barCells({ bot: bot.name, model, action, running, usage, elapsedMs }) : [];
  const waiting = running && /^waiting for/.test(action ?? '');

  return (
    <div
      className="kw-sb shrink-0 border-t border-hairline bg-surface-side text-meta"
      data-statusbar={open ? 'open' : 'closed'}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && open) {
          e.stopPropagation();
          setAndSave(false);
          toggleRef.current?.focus();
        }
      }}
    >
      {open && (
        <div id={drawerId} role="region" aria-label="Status details" className="kw-sb-drawer border-b border-hairline px-4 py-4">
          {update && <UpdateRow {...update} />}
          {bot && (
            <Drawer bot={bot} usage={usage} running={running} elapsedMs={elapsedMs} steps={steps} engine={ranOn?.engine ?? null} fallback={ranOn?.picked_by === 'fallback' && running ? model : null} />
          )}
        </div>
      )}
      <div className="flex h-7 items-center gap-2 pl-3 pr-1">
        {bot ? (
          <button
            ref={toggleRef}
            type="button"
            aria-expanded={open}
            aria-controls={open ? drawerId : undefined}
            aria-label={barLabel(cells, open)}
            onClick={() => setAndSave(!open)}
            className="kw-sb-line flex h-7 min-w-0 flex-1 items-center gap-4 rounded-md px-1 text-left text-muted hover:text-ink focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-accent"
          >
            {cells.map((c) => (
              <BarCell key={c.key} cell={c} bot={bot} running={running} waiting={waiting} usage={usage} />
            ))}
          </button>
        ) : (
          <span className="flex-1" />
        )}
        {update && <UpdateChip view={update.view} onOpen={() => setAndSave(true)} />}
        <button
          type="button"
          tabIndex={-1}
          aria-hidden="true"
          onClick={() => setAndSave(!open)}
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-muted hover:bg-ink/5 hover:text-ink"
        >
          {open ? <ChevronDown size={14} /> : <ChevronUp size={14} />}
        </button>
      </div>
    </div>
  );
};

export const BarCell: React.FC<{ cell: Cell; bot: StatusBarBot; running: boolean; waiting: boolean; usage: LiveUsage | null }> = ({ cell, bot, running, waiting, usage }) => {
  const narrow = NARROW[cell.key] ?? 'inline-flex';
  const base = `${narrow} items-center gap-1.5 whitespace-nowrap tabular-nums`;
  if (cell.key === 'bot')
    return (
      <span className={`${base} shrink-0 font-medium text-ink`} aria-hidden="true">
        <ModernAvatar role={bot.avatar_sprite} name={bot.name} kwantId={bot.id} size={16} modelBadge={false} />
        {cell.text}
      </span>
    );
  if (cell.key === 'action') {
    const Icon = !running ? CircleDot : waiting ? Hand : Loader2;
    const tone = !running ? 'text-muted' : waiting ? 'text-warn' : 'text-working';
    return (
      <span className={`inline-flex min-w-0 shrink items-center gap-1.5 ${tone}`} aria-hidden="true">
        <Icon size={12} aria-hidden className={`shrink-0 ${running && !waiting ? 'kw-sb-spin' : ''}`} />
        <span className="truncate">{cell.text}</span>
      </span>
    );
  }
  if (cell.key === 'context')
    return (
      <span className={`${base} shrink-0`} aria-hidden="true">
        {cell.text}
        <span className="kw-sb-meter h-1 w-8 overflow-hidden rounded-full bg-ink/10">
          <span className="block h-full rounded-full bg-accent" style={{ width: `${Math.min(100, Math.max(0, usage?.context_pct ?? 0))}%` }} />
        </span>
      </span>
    );
  const Icon = ICON[cell.key];
  return (
    <span className={`${base} shrink-0`} aria-hidden="true">
      {Icon && <Icon size={12} aria-hidden className="shrink-0" />}
      <span className={cell.key === 'model' ? 'text-ink' : ''}>{cell.text}</span>
    </span>
  );
};

export const UpdateChip: React.FC<{ view: UpdateViewProps['view']; onOpen: () => void }> = ({ view, onOpen }) => {
  const Icon = view.kind === 'error' ? AlertTriangle : view.kind === 'updated' ? CheckCircle2 : view.kind === 'available' ? ArrowUpCircle : Loader2;
  const tone = view.kind === 'error' ? 'bg-warn-soft text-warn' : view.kind === 'updated' ? 'bg-ok-soft text-ok' : 'bg-accent-tint text-accent-ink';
  const t = updateChipText(view);
  return (
    <button
      type="button"
      data-update-chip={view.kind}
      onClick={onOpen}
      aria-label={`${t}. Open the update`}
      className={`inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full px-2.5 font-medium ${tone} hover:brightness-110 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent`}
    >
      <Icon size={12} aria-hidden className={view.kind === 'downloading' || view.kind === 'restarting' ? 'kw-sb-spin' : ''} />
      {t}
    </button>
  );
};

const UpdateRow: React.FC<UpdateViewProps> = (p) => (
  <div className="mb-4 overflow-hidden rounded-lg border border-hairline">
    <AppUpdateBannerView key={`${p.view.kind}-${p.view.version}`} {...p} />
  </div>
);

// ---------------------------------------------------------------- the drawer

const Section: React.FC<{ title: string; aside?: React.ReactNode; children: React.ReactNode }> = ({ title, aside, children }) => (
  <section className="min-w-0">
    <h2 className="mb-2 flex items-baseline justify-between gap-2 text-ui font-semibold text-ink">
      {title}
      {aside != null && <span className="text-meta font-normal text-muted">{aside}</span>}
    </h2>
    {children}
  </section>
);

const Figure: React.FC<{ value: string; unit: string }> = ({ value, unit }) => (
  <div className="min-w-0">
    <div className="text-title font-semibold text-ink tabular-nums">{value}</div>
    <div className="text-meta text-muted">{unit}</div>
  </div>
);

const Row: React.FC<{ label: string; value: string }> = ({ label, value }) => (
  <div className="flex items-baseline justify-between gap-3 text-meta">
    <dt className="text-muted">{label}</dt>
    <dd className="tabular-nums text-ink">{value}</dd>
  </div>
);

const Quiet: React.FC<{ children: React.ReactNode }> = ({ children }) => <p className="text-meta text-muted">{children}</p>;

export interface DrawerProps {
  bot: StatusBarBot;
  usage: LiveUsage | null;
  running: boolean;
  elapsedMs: number | null;
  steps: readonly ActivityStep[] | null;
  engine: string | null;
  /** The model a failed-over turn moved to. */
  fallback: string | null;
}

export const Drawer: React.FC<DrawerProps> = ({ bot, usage, running, elapsedMs, steps, engine, fallback }) => {
  const budgets = useSyncExternalStore(budgetStore.subscribe, budgetStore.get, budgetStore.get);
  const budget = budgets.byBot[bot.id] ?? null;
  const [today, setToday] = useState<number | null>(null);
  // Today's cost for every bot: read when the drawer opens and again when this bot's turn ends.
  useEffect(() => {
    if (running) return;
    let alive = true;
    modelUsageApi.daily(1).then(
      (r) => alive && setToday(todayCost(r.rows)),
      () => alive && setToday(null),
    );
    return () => {
      alive = false;
    };
  }, [running]);

  const tools = toolsByName(steps);
  const cost = costText(usage);
  const note = costNote(usage, engine);
  const ctx = contextOf(usage);
  const callCount = usage?.tool_calls ?? tools.reduce((n, t) => n + t.calls, 0);
  const month = budget && (budget.used_usd > 0 || budget.budget_usd > 0) ? formatCost(budget.used_usd) : null;
  const todayText = formatCost(today);

  return (
    <div className="grid gap-6 md:grid-cols-2 xl:grid-cols-4">
      <Section title={running ? 'This reply' : 'Last reply'}>
        {usage ? (
          <>
            <div className="flex flex-wrap gap-4">
              {running && usage.output_tps ? <Figure value={speedText(usage.output_tps).replace(' tok/s', '')} unit="tok/s" /> : null}
              <Figure value={compactTokens(usage.input_tokens)} unit="tokens in" />
              <Figure value={compactTokens(usage.output_tokens)} unit="tokens out" />
            </div>
            <p className="mt-2 text-meta text-muted tabular-nums">
              {[
                usage.cache_read_tokens > 0 ? `${compactTokens(usage.cache_read_tokens)} from the cache` : null,
                usage.model_calls > 0 ? `${usage.model_calls} model ${usage.model_calls === 1 ? 'call' : 'calls'}` : null,
                running && elapsedMs != null ? `running ${formatElapsed(elapsedMs)}` : null,
              ]
                .filter(Boolean)
                .join(' · ')}
            </p>
            {fallback && <p className="mt-1 text-meta text-muted">Moved to {fallback} for this reply; the counts start again there.</p>}
          </>
        ) : (
          <Quiet>
            {running
              ? `This engine reports its numbers when the reply is done.${elapsedMs != null ? ` Running ${formatElapsed(elapsedMs)}.` : ''}`
              : 'No numbers yet for this chat.'}
          </Quiet>
        )}
      </Section>

      <Section title="Tools" aside={callCount > 0 ? `${callCount} ${callCount === 1 ? 'call' : 'calls'}` : undefined}>
        {tools.length ? (
          <dl className="space-y-1">
            {tools.slice(0, 6).map((t) => (
              <div key={t.name} className="flex items-baseline justify-between gap-3 text-meta">
                <dt className="truncate font-mono text-ink">{t.name}</dt>
                <dd className="tabular-nums text-muted">{t.calls}</dd>
              </div>
            ))}
            {tools.length > 6 && <Quiet>and {tools.length - 6} more in the reply's steps</Quiet>}
          </dl>
        ) : (
          <Quiet>{running ? 'No tools used yet.' : 'Tools show here while a reply runs.'}</Quiet>
        )}
      </Section>

      <Section title="Context" aside={ctx ?? undefined}>
        {usage?.context_pct != null ? (
          <>
            <div className="text-title font-semibold text-ink tabular-nums">{percentText(usage.context_pct)}</div>
            <div
              role="meter"
              aria-label="Context used"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(usage.context_pct)}
              aria-valuetext={`${percentText(usage.context_pct)}${ctx ? `, ${ctx} tokens` : ''}`}
              className="mt-2 h-1.5 overflow-hidden rounded-full bg-ink/10"
            >
              <div className="kw-sb-fill h-full rounded-full bg-accent" style={{ width: `${Math.min(100, usage.context_pct)}%` }} />
            </div>
          </>
        ) : (
          <Quiet>{usage ? 'This model’s context size isn’t known.' : 'Shows once the engine reports its numbers.'}</Quiet>
        )}
      </Section>

      <Section title="Cost" aside={cost ? (running ? 'this reply' : 'last reply') : undefined}>
        {cost && <div className="text-title font-semibold text-ink tabular-nums">{cost}</div>}
        {note && <Quiet>{note}</Quiet>}
        <dl className={`space-y-1 ${cost || note ? 'mt-2' : ''}`}>
          {todayText && <Row label="Today, all bots" value={todayText} />}
          {month && <Row label={`${bot.name}, ${monthLabel(budget).charAt(0).toLowerCase()}${monthLabel(budget).slice(1)}`} value={month} />}
        </dl>
        {!cost && !todayText && !month && <Quiet>No costs reported yet.</Quiet>}
      </Section>
    </div>
  );
};

/** "0:42" in the drawer's sentences. */
const formatElapsed = (ms: number) => {
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
};
