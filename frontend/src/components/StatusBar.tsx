// new-look-statusbar (C2): the 28 px line at the bottom of the desktop window, and its drawer. Desktop only (the phone
// has none: screens-2 row 4, its numbers live in Panel › Bot › Usage). Formatting and the live numbers are in
// ../statusBar.ts; this file only draws them.
import React, { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import type { LucideIcon } from 'lucide-react';
import { ArrowDownUp, ArrowUpCircle, ChevronDown, ChevronUp, CircleDollarSign, CircleDot, Cpu, Gauge, Hand, Loader2, Timer, Wrench, AlertTriangle, CheckCircle2, Check, CircleAlert, Clock } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import type { StatusKind, StatusLineValue } from '../statusLine';
import { AppUpdateBannerView, ViewProps as UpdateViewProps, useUpdateView } from './AppUpdateBanner';
import { compactTokens, formatCost, modelUsageApi } from '../modelUsage';
import { budgetStore } from '../botBudget';
import { lastRunOf, liveRunOf, subscribeKwant } from '../kwantActivity';
import { RunsOn, EngineInfo } from '../engines';
import { catalogRowsOf, engineRows, modelChipLabel, runModelName, subscribeCatalogRows } from '../modelPick';
import { aiNameHere, useHosted } from '../hosted';
import type { Profile } from '../profiles';
import { ActivityStep } from '../activity';
import {
  AttemptTag,
  Cell,
  CellKey,
  LiveUsage,
  NO_TAG,
  NO_USAGE_ENGINES,
  NUMBER_CELLS,
  attemptKey,
  barCells,
  barLabelTail,
  chatRunOf,
  contextOf,
  costNote,
  costText,
  limitParts,
  limitRows,
  limitSummary,
  limitText,
  limitWarn,
  LIMIT_WORDS,
  monthLabel,
  percentText,
  readOpen,
  restingModel,
  saveOpen,
  speedText,
  subscribeUsage,
  tagAttempt,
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
  /** What the bot is set to; the bar at rest names this, never the last reply's AI (statusbar-picked-model). */
  preferred_model?: string | null;
  profile_id?: string | null;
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
  /** statusbar-reads-row: the chat header's status (App's headAttention), said by the resting action cell. */
  status?: StatusLineValue;
  /** The running turn's steps, for Tools by name. */
  steps: readonly ActivityStep[] | null;
  engines: EngineInfo[] | null;
  /** The space's accounts and id: the bot's model is named in the Model chip's words. */
  profiles?: Profile[] | null;
  spaceId?: string | null;
}

const ICON: Partial<Record<CellKey, LucideIcon>> = {
  model: Cpu,
  tools: Wrench,
  speed: Gauge,
  tokens: ArrowDownUp,
  cost: CircleDollarSign,
  elapsed: Timer,
};

// Cells that give way first when the bar is narrow. The bar is as wide as the chat sheet, not the window, so these
// hide by container queries on .kw-sb (statusBar.css); the drawer always has every number.
// statusbar-reads-row: the action cell's icon and tone per status kind, the StatusLine's own (Hand + warn for Waiting for
// you, a muted dot for Standing by, ok for Done, bad for Stuck).
const ACTION_ICON: Record<StatusKind, LucideIcon> = {
  working: Loader2,
  waiting: Hand,
  standing: CircleDot,
  done: Check,
  stuck: CircleAlert,
  resting: Clock,
};
const ACTION_TONE: Record<StatusKind, string> = {
  working: 'text-working',
  waiting: 'text-warn',
  standing: 'text-muted',
  done: 'text-ok',
  stuck: 'text-bad',
  resting: 'text-warn',
};

const NARROW: Partial<Record<CellKey, string>> = {
  tools: 'kw-sb-w-tools',
  speed: 'kw-sb-w-tools',
  tokens: 'kw-sb-w-tokens',
  context: 'kw-sb-w-context',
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
function useBotRun(id: string | undefined): { live: RunsOn | null; last: RunsOn | null } {
  const sub = useCallback((l: () => void) => (id ? subscribeKwant(id, l) : () => undefined), [id]);
  const live = useSyncExternalStore(
    sub,
    () => liveRunOf(id) ?? null,
    () => liveRunOf(id) ?? null,
  );
  const last = useSyncExternalStore(
    sub,
    () => lastRunOf(id) ?? null,
    () => lastRunOf(id) ?? null,
  );
  return { live, last };
}

export const StatusBar: React.FC<Props> = ({ bot, contextId, turn, action, status, steps, engines, profiles, spaceId }) => {
  const [open, setOpen] = useState(readOpen);
  const drawerId = useId();
  const limitId = useId();
  // run-cost-live-bar: the limit's hover / focus card. Drawn in a layer of its own (the composer above the bar would
  // paint over it), anchored to the cost cell.
  const [peek, setPeek] = useState(false);
  const [cardAt, setCardAt] = useState<{ right: number; bottom: number } | null>(null);
  const toggleRef = useRef<HTMLButtonElement>(null);
  useSyncExternalStore(subscribeUsage, usageVersion, usageVersion);
  const { hosted } = useHosted();
  const update = useUpdateView();
  const { live, last } = useBotRun(bot?.id);
  const rowsNow = () => catalogRowsOf(spaceId);
  const catalog = useSyncExternalStore(subscribeCatalogRows, rowsNow, rowsNow);
  const fallbackRows = useMemo(() => engineRows(engines, profiles), [engines, profiles]);
  const running = !!turn;
  const now = useNow(running);

  const ranOn = live ?? last ?? bot?.last_ran_on ?? null;
  const stored = usageForContext(contextId);
  // The numbers belong to this chat's running turn, or (resting) its last reply; a turn that sent none shows none.
  // ...to the newest turn seen running here, and to the attempt they came from: after a failover, or a later turn
  // that sent none, the old numbers go (Rigel F1, F2, F4).
  const tagRef = useRef<AttemptTag>(NO_TAG);
  const picked = tagAttempt(tagRef.current, stored, attemptKey(ranOn), turn?.turn_id ?? null, contextId ?? '');
  tagRef.current = picked.tag;
  const usage = picked.usage;
  const since = turn?.since ? Date.parse(turn.since) : NaN;
  const elapsedMs = running ? (Number.isFinite(since) ? Math.max(0, now - since) : (usage?.elapsed_ms ?? null)) : null;
  // Running: what the turn really runs on, or the bot's choice until the server says (never the run before it).
  // Resting: the bot's choice; a last reply that ran on something else keeps its numbers for the drawer.
  // One name per model (settings-model-name-match): the chip's words for the choice, the run and the drawer.
  // On kwant Cloud nobody picks a model: the bar says "kwant AI" at rest and running, never our name for the model.
  const oneName = aiNameHere(hosted);
  const nameOf = (r: RunsOn) => oneName ?? runModelName(r, catalog, fallbackRows);
  const liveLabel = live ? nameOf(live) : null;
  const chip = oneName ?? modelChipLabel(bot, catalog, fallbackRows);
  const rest = bot && !running ? restingModel({ bot, chip, last: last ?? bot.last_ran_on ?? null, here: chatRunOf(contextId), usage, name: nameOf, oneName }) : null;
  const model = rest ? rest.model : (liveLabel ?? oneName ?? usage?.model_name ?? chip);

  const setAndSave = (next: boolean) => {
    setOpen(next);
    saveOpen(next);
  };

  // Where the card goes: above the cost cell, right edges lined up. Measured after every render while it shows (the
  // cell's width moves with the numbers); a state update only when the place really changed.
  useLayoutEffect(() => {
    if (!peek) return;
    const el = toggleRef.current?.querySelector('[data-limit]');
    const r = el?.getBoundingClientRect();
    const next = r ? { right: Math.round(Math.max(8, window.innerWidth - r.right)), bottom: Math.round(window.innerHeight - r.top + 8) } : null;
    setCardAt((prev) => (prev?.right === next?.right && prev?.bottom === next?.bottom ? prev : next));
  });

  if (!bot && !update) return null;
  const cells = bot ? barCells({ bot: bot.name, model, action, running, usage: rest?.other ? null : usage, elapsedMs, status }) : [];
  const waiting = running && /^waiting for/.test(action ?? '');
  // run-cost-live-bar: the limit's full detail, read with the bar on focus only (a description is never re-announced
  // as the numbers move, so the cell doesn't speak every update).
  const barLimit = cells.find((c) => c.key === 'cost')?.limit ?? null;
  const show = peek && !!barLimit && !open;

  return (
    <div
      className="kw-sb shrink-0 border-t border-hairline text-meta"
      data-sb-limit={barLimit ? '' : undefined}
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
        <div id={drawerId} role="region" aria-label="Status details" className="kw-sb-drawer border-b border-hairline">
          {update && (
            <div className={bot ? 'px-4 pt-4' : 'p-4'}>
              <UpdateRow {...update} />
            </div>
          )}
          {bot && (
            <Drawer
              bot={bot}
              usage={usage}
              running={running}
              elapsedMs={elapsedMs}
              steps={steps}
              engine={(running ? live : ranOn)?.engine ?? null}
              // On Cloud there is only kwant AI to run on, so a reply never "moved" anywhere.
              fallback={live?.picked_by === 'fallback' && running && !oneName ? liveLabel : null}
              other={rest?.other ? { ranOn: rest.ranOn } : null}
            />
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
            aria-describedby={barLimit ? limitId : undefined}
            onClick={() => setAndSave(!open)}
            onMouseEnter={() => setPeek(true)}
            onMouseLeave={() => setPeek(false)}
            onFocus={(e) => setPeek(e.currentTarget.matches(':focus-visible'))}
            onBlur={() => setPeek(false)}
            className="kw-sb-line group flex h-7 min-w-0 flex-1 items-center gap-4 rounded-md px-1 text-left text-muted hover:text-ink focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-accent"
          >
            {/* No aria-label: the name is the cells' own visible text, with hidden commas between them and what Enter
                does after (WCAG 2.5.3, Rigel F3). A cell hidden at a narrow width drops out of the name with its comma. */}
            {cells.map((c, n) => (
              <BarCell key={c.key} cell={c} first={n === 0} bot={bot} running={running} waiting={waiting} usage={usage} />
            ))}
            <span className="sr-only">{barLabelTail(cells, open, !running)}</span>
          </button>
        ) : (
          <span className="flex-1" />
        )}
        {bot && barLimit ? (
          <span id={limitId} className="sr-only">
            {limitSummary(barLimit)}
          </span>
        ) : null}
        {show && cardAt && typeof document !== 'undefined' ? createPortal(<LimitCard limit={barLimit} at={cardAt} />, document.body) : null}
        {update && (
          <UpdateChip view={update.view}
            onOpen={() => setAndSave(bot ? true : !open)}
            expanded={bot ? undefined : open}
            controls={!bot && open ? drawerId : undefined}
            btnRef={bot ? undefined : toggleRef}
          />
        )}
        <button
          type="button"
          tabIndex={-1}
          aria-hidden="true"
          onClick={() => setAndSave(!open)}
          className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-md ${open ? 'bg-accent-tint text-accent-ink' : 'text-muted hover:bg-ink/5 hover:text-ink'}`}
        >
          {open ? <ChevronDown size={14} /> : <ChevronUp size={14} />}
        </button>
      </div>
    </div>
  );
};

export const BarCell: React.FC<{
  cell: Cell;
  first?: boolean;
  bot: StatusBarBot;
  running: boolean;
  waiting: boolean;
  usage: LiveUsage | null;
}> = ({ cell, first, bot, running, waiting, usage }) => {
  const comma = first ? null : <span className="sr-only">, </span>;
  const narrow = NARROW[cell.key] ?? 'inline-flex';
  const base = `${narrow} items-center gap-1.5 whitespace-nowrap${NUMBER_CELLS.has(cell.key) ? ' tabular-nums' : ''}`;
  if (cell.key === 'bot')
    return (
      <span className={`${base} shrink-0 font-medium text-ink`}>
        <span aria-hidden="true" className="inline-flex">
          <ModernAvatar role={bot.avatar_sprite} name={bot.name} kwantId={bot.id} size={16} modelBadge={false} />
        </span>
        {cell.text}
      </span>
    );
  if (cell.key === 'action') {
    // statusbar-reads-row: the icon and tone follow the cell's kind, as the header's StatusLine draws it.
    const kind = cell.kind ?? (!running ? 'standing' : waiting ? 'waiting' : 'working');
    const Icon = ACTION_ICON[kind];
    const tone = ACTION_TONE[kind];
    return (
      <span className={`inline-flex min-w-[4.5rem] shrink items-center gap-1.5 ${tone}`} data-kind={kind}>
        {comma}
        <Icon size={12} aria-hidden className={`shrink-0 ${kind === 'working' ? 'kw-sb-spin' : ''}`} />
        <span className="truncate">{cell.text}</span>
      </span>
    );
  }
  if (cell.key === 'context')
    return (
      <span className={`${base} shrink-0`}>
        {comma}
        <Parts cell={cell} />
        <span aria-hidden="true" className="kw-sb-meter h-1 w-8 overflow-hidden rounded-full bg-ink/10">
          <span
            className="block h-full rounded-full bg-accent"
            style={{
              width: `${Math.min(100, Math.max(0, usage?.context_pct ?? 0))}%`,
            }}
          />
        </span>
      </span>
    );
  if (cell.key === 'cost' && cell.limit) return <CostCell cell={cell as Cell & { limit: NonNullable<Cell['limit']> }} base={base} comma={comma} />;
  const Icon = ICON[cell.key];
  return (
    <span className={`${base} ${cell.key === 'model' ? 'min-w-[4.5rem] shrink' : 'shrink-0'}`}>
      {comma}
      {Icon && <Icon size={12} aria-hidden className="shrink-0" />}
      {cell.key === 'model' ? <span className="truncate text-ink">{cell.text}</span> : <Parts cell={cell} />}
    </span>
  );
};

/** Values ink and medium weight, the words around them muted (the line's text colour). */
/** run-cost-live-bar: the cost cell with the nearest limit; its words turn the warning colour from 80%. */
const CostCell: React.FC<{ cell: Cell & { limit: NonNullable<Cell['limit']> }; base: string; comma: React.ReactNode }> = ({ cell, base, comma }) => {
  const l = cell.limit;
  const p = limitParts(l);
  return (
    <span className={`${base} relative shrink-0`} data-limit={cell.warn ? 'warn' : 'on'}>
      {comma}
      <CircleDollarSign size={12} aria-hidden className="shrink-0" />
      <span className="whitespace-pre">
        {cell.cost && (
          <>
            <span className="font-medium text-ink">{cell.cost}</span>
            {' · '}
          </>
        )}
        <span className={cell.warn ? 'text-warn' : undefined}>
          <span className={cell.warn ? 'font-medium' : 'font-medium text-ink'}>{p.value}</span>
          {p.words}
        </span>
      </span>
    </span>
  );
};

/** The hover / focus card above the cost cell: the limit's full detail. Hidden from screen readers, which get the same
    words as the bar's description. */
export const LimitCard: React.FC<{ limit: NonNullable<LiveUsage['limit']>; at?: { right: number; bottom: number } }> = ({ limit, at }) => (
  <div
    aria-hidden="true"
    data-limit-card
    style={at ? { right: at.right, bottom: at.bottom } : undefined}
    className="pointer-events-none fixed z-50 flex w-60 flex-col gap-1 rounded-lg border border-hairline bg-surface-overlay p-3 text-left text-meta shadow-lg"
  >
    <span className="flex items-baseline justify-between gap-2">
      <span className="font-semibold text-ink">{LIMIT_WORDS[limit.kind].title}</span>
      <span className={`font-medium tabular-nums ${limitWarn(limit) ? 'text-warn' : 'text-ink'}`}>{limit.pct > 100 ? 'over' : `${limit.pct}%`}</span>
    </span>
    {limitRows(limit).map((r) => (
      <span key={r.label} className="flex items-baseline justify-between gap-3">
        <span className="text-muted">{r.label}</span>
        <span className="tabular-nums text-ink">{r.value}</span>
      </span>
    ))}
  </div>
);

const Parts: React.FC<{ cell: Cell }> = ({ cell }) => (
  <span className="whitespace-pre">
    {cell.parts.map((p, n) =>
      p.value ? (
        <span key={n} className="font-medium text-ink">
          {p.text}
        </span>
      ) : (
        <React.Fragment key={n}>{p.text}</React.Fragment>
      ),
    )}
  </span>
);

export const UpdateChip: React.FC<{
  view: UpdateViewProps['view'];
  onOpen: () => void;
  /** On a page view the chip is the bar's only toggle, so it carries the drawer's state (Rigel qa-1a F3). */
  expanded?: boolean;
  controls?: string;
  btnRef?: React.Ref<HTMLButtonElement>;
}> = ({ view, onOpen, expanded, controls, btnRef }) => {
  const Icon = view.kind === 'error' ? AlertTriangle : view.kind === 'updated' ? CheckCircle2 : view.kind === 'available' ? ArrowUpCircle : Loader2;
  const tone = view.kind === 'error' ? 'bg-warn-soft text-warn' : view.kind === 'updated' ? 'bg-ok-soft text-ok' : 'bg-accent-tint text-accent-ink';
  const t = updateChipText(view);
  return (
    <button
      type="button"
      ref={btnRef}
      data-update-chip={view.kind}
      aria-expanded={expanded}
      aria-controls={controls}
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

const Section: React.FC<{
  title: string;
  aside?: React.ReactNode;
  children: React.ReactNode;
}> = ({ title, aside, children }) => (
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
    <div className="text-body font-semibold text-ink tabular-nums">{value}</div>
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
  /** Resting, when the last reply ran on something else than the bot is set to: everything it left stays under "Last reply". */
  other?: { ranOn: string | null } | null;
}

export const Drawer: React.FC<DrawerProps> = ({ bot, usage, running, elapsedMs, steps, engine, fallback, other = null }) => {
  const budgets = useSyncExternalStore(budgetStore.subscribe, budgetStore.get, budgetStore.get);
  const budget = budgets.byBot[bot.id] ?? null;
  const [today, setToday] = useState<number | null>(null);
  // Today's cost for every bot: read when the drawer opens and again when this bot's turn ends.
  useEffect(() => {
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
  // What the Tools and Context sections may say: nothing of a reply that ran on another AI.
  const now = other ? null : usage;
  const nowCtx = other ? null : ctx;
  const callCount = now?.tool_calls ?? tools.reduce((n, t) => n + t.calls, 0);
  const month = budget && (budget.used_usd > 0 || budget.budget_usd > 0) ? formatCost(budget.used_usd) : null;
  const todayText = formatCost(today);
  // Codex and Grok CLI never send numbers, so the drawer says that instead of promising them (Mira S2).
  const silent = !usage && engine ? (NO_USAGE_ENGINES[engine] ?? null) : null;
  const nowSilent = other ? null : silent;
  const ranOnLine = other?.ranOn ? <p className="mt-1 text-meta text-muted">Ran on {other.ranOn}.</p> : null;

  return (
    // new-look-layers 1a: four cells in a row, or 2 x 2 when the main sheet is under 760 px (a container query on .kw-sb)
    <div className="kw-sb-grid">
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
                other && usage.tool_calls > 0 ? `${usage.tool_calls} tool ${usage.tool_calls === 1 ? 'call' : 'calls'}` : null,
                other && usage.context_pct != null ? `context ${percentText(usage.context_pct)}${ctx ? ` (${ctx})` : ''}` : null,
                running && elapsedMs != null ? `running ${formatElapsed(elapsedMs)}` : null,
              ]
                .filter(Boolean)
                .join(' · ')}
            </p>
            {ranOnLine}
            {fallback && <p className="mt-1 text-meta text-muted">Moved to {fallback} for this reply. Tokens and cost count from the move.</p>}
          </>
        ) : (
          <>
            <Quiet>
              {silent
                ? `${silent} shares its numbers only when the reply is done. You’ll find them under the reply.${running && elapsedMs != null ? ` Running ${formatElapsed(elapsedMs)}.` : ''}`
                : running
                  ? `Numbers show as soon as the engine sends them.${elapsedMs != null ? ` Running ${formatElapsed(elapsedMs)}.` : ''}`
                  : 'No numbers yet for this chat.'}
            </Quiet>
            {ranOnLine}
            {fallback && <p className="mt-1 text-meta text-muted">Moved to {fallback} for this reply.</p>}
          </>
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
          <Quiet>{nowSilent ? `${nowSilent} doesn’t list its tools here.` : running ? 'No tools used yet.' : 'Tools show here while a reply runs.'}</Quiet>
        )}
      </Section>

      <Section title="Context" aside={nowCtx ?? undefined}>
        {now?.context_pct != null ? (
          <>
            <div className="text-body font-semibold text-ink tabular-nums">{percentText(now.context_pct)}</div>
            <div
              role="meter"
              aria-label="Context used"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(now.context_pct)}
              aria-valuetext={`${percentText(now.context_pct)}${nowCtx ? `, ${nowCtx} tokens` : ''}`}
              className="mt-2 h-1.5 overflow-hidden rounded-full bg-ink/10"
            >
              <div
                className="kw-sb-fill h-full w-full rounded-full bg-accent"
                style={
                  {
                    '--p': Math.min(100, Math.max(0, now.context_pct)) / 100,
                  } as React.CSSProperties
                }
              />
            </div>
          </>
        ) : (
          <Quiet>{now ? 'This model’s context size isn’t known.' : nowSilent ? `${nowSilent} doesn’t report its context.` : 'Shows once the engine reports its numbers.'}</Quiet>
        )}
      </Section>

      <Section title="Cost" aside={cost ? (running ? 'this reply' : 'last reply') : undefined}>
        {cost && <div className="text-body font-semibold text-ink tabular-nums">{cost}</div>}
        {note && <Quiet>{note}</Quiet>}
        {running && !other && usage?.limit ? <LimitBlock limit={usage.limit} /> : null}
        <dl className={`space-y-1 ${cost || note ? 'mt-2' : ''}`}>
          {todayText && <Row label="Today, all bots" value={todayText} />}
          {month && <Row label={`${bot.name}, ${monthLabel(budget).charAt(0).toLowerCase()}${monthLabel(budget).slice(1)}`} value={month} />}
        </dl>
        {!cost && !todayText && !month && <Quiet>No costs reported yet.</Quiet>}
      </Section>
    </div>
  );
};

/** run-cost-live-bar: the nearest limit in the expanded bar, at every percent (below 50% this is the only place). */
const LimitBlock: React.FC<{ limit: NonNullable<LiveUsage['limit']> }> = ({ limit }) => {
  const warn = limitWarn(limit);
  const p = limitParts(limit);
  return (
    <div className="mt-2" data-limit-block={warn ? 'warn' : 'on'}>
      <div className={`text-meta ${warn ? 'text-warn' : 'text-muted'}`}>
        <span className={`font-medium tabular-nums ${warn ? '' : 'text-ink'}`}>{p.value}</span>
        {p.words}
      </div>
      <div
        role="meter"
        aria-label={LIMIT_WORDS[limit.kind].title}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.min(100, limit.pct)}
        aria-valuetext={limitText(limit)}
        className="mt-1 h-1.5 overflow-hidden rounded-full bg-ink/10"
      >
        <div className={`kw-sb-fill h-full w-full rounded-full ${warn ? 'bg-warn' : 'bg-accent'}`} style={{ '--p': Math.min(100, Math.max(0, limit.pct)) / 100 } as React.CSSProperties} />
      </div>
      <dl className="mt-2 space-y-1">
        {limitRows(limit).map((r) => (
          <Row key={r.label} label={r.label} value={r.value} />
        ))}
      </dl>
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
