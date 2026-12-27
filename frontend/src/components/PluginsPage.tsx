// Plugins & MCPs (plugins-page): everything the bots in one space can use. What needs the person comes first, then
// what's connected, then Add an app, Telegram and the rest. Opened from the bottom of the space's sidebar, a phone's
// More, and every link that used to open Apps & accounts' Advanced. Design: autonomy/plugins-page/design/design.md.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, Check, ChevronLeft, Info, Plus, RefreshCw, Terminal } from 'lucide-react';
import { keepCentred } from '../scrollInScroller';
import { PERSON_SIGNED_IN_EVENT, requestPersonToken } from '../auth';
import { APP_TILES, AppTile, appInitials, listNames, removeServer, tileFor } from '../appsAccounts';
import { Connection, ConnectionsError, ConnectionsList, canMarkProduction, composioErrorText, connectionsApi, isRawCommand, mcpServerId, statusBadge, usedByText } from '../connections';
import { devApi, devStore } from '../devMode';
import { MacShare, LinkedMac, macsStore, readableName, setShareApproval, shareOf, shareText, takeWantedServer, useMacs } from '../deviceLink';
import { desktopAppOs, inDesktopApp } from '../externalLinks';
import { useAfterRender } from '../focusAfterRender';
import { useHosted } from '../hosted';
import { OPEN_ADD_TOOL_EVENT, OpenAddTool, SignInToServerResult } from '../mcp';
import { signInDeadEnd } from '../mcpSignInDeadEnd';
import { PLUGINS_NAME, PluginItem, aboutLine, checkedText, composioNeedsYou, composioOf, composioRow, headerLine, needText, pluginCounts, pluginItems, pluginsStore } from '../plugins';
import { ToolNoteCounts, notesChipText, notesQuery, toolNotesApi } from '../toolNotes';
import { usePhoneLayout } from '../usePhoneLayout';
import { ConnectApi, ConnectSheet, ConnectSheetProps, tidyList } from './AppsAccounts';
import { ComposioTile, ComposioTileApi } from './ComposioTile';
import { useDevModeOn } from './DevModeSwitch';
import { FindTool, FindToolApi } from './FindTool';
import { MacSection, NoMacCard } from './MacServers';
import { ModernAvatar } from './ModernAvatar';
import { PageHeader } from './PageHeader';
import { UnlockDialog, usePasswordStore } from './PasswordStorePanel';
import { ServerBotsSheet, serverIdFrom } from './ServerBotsSheet';
import { type Kwant, type Team, botGroups } from './Sidebar';
import { TelegramConnection } from './TelegramCard';
import { ToolNotesSection, ToolNotesSectionProps } from './ToolNotesSection';

const btn = 'plg-btn text-meta transition-colors motion-reduce:transition-none disabled:opacity-60 kw-focus';
const quietBtn = `${btn} border border-control-edge bg-transparent font-medium text-ink hover:bg-surface-overlay`;
const primaryBtn = `${btn} border border-transparent bg-sky-600 font-semibold text-white hover:bg-sky-700`;
const linkBtn = 'plg-link text-meta font-medium text-accent-ink underline-offset-2 hover:underline disabled:opacity-60 disabled:no-underline kw-focus';
const text = 'plg-text text-meta text-muted';
const heading = 'm-0 text-ui font-semibold text-ink';

const errText = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

/** A URL server kwant can sign in to from its row (not Composio, which keeps its own sign-ins). */
export const canSignInAgain = (c: Pick<Connection, 'id' | 'kind' | 'status' | 'logins_stored'>): boolean =>
  c.kind === 'mcp' && c.status === 'needs_sign_in' && c.logins_stored !== 'composio' && !!mcpServerId(c);

// ── Landing on a row (34h) ───────────────────────────────────────────────────────────────────

/** The last open (its seq) that lit a row: kept outside the component so a remount doesn't replay it. */
let openedSeq: number | null = null;

/** How long an opened row stays lit (34h; Mira's report section 2). */
export const ROW_FLASH_MS = 1200;

/**
 * Once the list is loaded, scrolls the focused connection's row into view, lights it for ROW_FLASH_MS and moves
 * keyboard focus to its "Sign in again" when it has one, else to the row. Returns the lit row's id. Under reduced
 * motion the scroll jumps and the light doesn't fade.
 */
export function useConnectionFocus(focus: { id: string; seq: number } | null, ready: boolean, onConsumed?: () => void): string | null {
  const [lit, setLit] = useState<string | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const stopCentring = useRef<() => void>(() => {});
  useEffect(() => () => { window.clearTimeout(timer.current); stopCentring.current(); }, []);
  useEffect(() => {
    if (!focus || !ready || openedSeq === focus.seq) return;
    const row = document.querySelector<HTMLElement>(`[data-connection="${CSS.escape(focus.id)}"]`);
    if (!row) return;
    // One open lights the row once: a later mount with the same remembered focus doesn't replay it (Rigel's D1).
    openedSeq = focus.seq;
    const still = typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    // Sections above the row can still be loading: keep it centred while it is lit.
    stopCentring.current();
    stopCentring.current = keepCentred(row, ROW_FLASH_MS, still ? 'auto' : 'smooth');
    (row.querySelector<HTMLElement>('[data-sign-in-again]') ?? row).focus({ preventScroll: true });
    setLit(focus.id);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setLit(null), ROW_FLASH_MS);
    onConsumed?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- onConsumed is a fresh closure each render
  }, [focus, ready]);
  return lit;
}

// ── Small pieces ─────────────────────────────────────────────────────────────────────────────

const Mark: React.FC<{ children: React.ReactNode; tone?: 'on' | 'off' | 'need'; middle?: boolean }> = ({ children, tone = 'on', middle }) => (
  <span
    aria-hidden="true"
    className={`plg-mark text-meta font-semibold ${middle ? '!self-center' : ''} ${
      tone === 'on' ? 'bg-accent-tint text-accent-ink' : tone === 'need' ? 'bg-warn-soft text-warn' : 'border border-hairline text-muted'
    }`}
  >
    {children}
  </span>
);

/** Up to three of the bots, still: they say who, not what they're doing. */
const Faces: React.FC<{ bots: Array<{ id: string; name: string; avatar_sprite?: string }>; size: number }> = ({ bots, size }) => (
  <span aria-hidden="true" className="inline-flex shrink-0 gap-[3px]" data-faces>
    {bots.slice(0, 3).map((b) => (
      // 22 px is under the avatar's own tile (24 and up), so the row gives it one.
      <span key={b.id} className={size < 24 ? 'plg-face' : 'contents'}>
        <ModernAvatar role={b.avatar_sprite} name={b.name} size={size < 24 ? 16 : size} kwantId={b.id} face="plain" lineKind="none" modelBadge={false} />
      </span>
    ))}
  </span>
);

const Status: React.FC<{ status: string }> = ({ status }) => {
  const { label } = statusBadge(status);
  const warn = status === 'needs_sign_in' || status === 'error';
  return (
    <span className={`inline-flex items-center gap-1.5 text-meta font-medium ${status === 'error' ? 'text-bad' : warn ? 'text-warn' : status === 'connected' ? 'text-ok' : 'text-muted'}`} data-status={status}>
      {warn ? <AlertTriangle size={13} aria-hidden="true" /> : <span aria-hidden="true" className={`plg-dot ${status === 'connected' ? 'bg-current' : ''}`} />}
      {label}
    </span>
  );
};

/** The light on a row a link opened (34h). */
const RowLight: React.FC<{ lit: boolean }> = ({ lit }) => (
  <span
    aria-hidden="true"
    data-row-light
    className={`pointer-events-none absolute inset-0 rounded-[inherit] bg-sky-500/10 ring-1 ring-inset ring-sky-500 transition-opacity duration-200 motion-reduce:transition-none ${lit ? 'opacity-100' : 'opacity-0'}`}
  />
);

const NotesChip: React.FC<{ name: string; notes: Connection['notes']; onNotes: () => void }> = ({ name, notes, onNotes }) =>
  notes?.open ? (
    <button
      type="button"
      className={`${linkBtn} in`}
      onClick={onNotes}
      aria-label={`${notesChipText(notes.open)} about ${name}${notes.broke ? `, ${notes.broke} didn’t work` : ''}: show them`}
      data-notes-chip={name}
    >
      {notesChipText(notes.open)}
    </button>
  ) : null;

const ProductionBadge: React.FC = () => (
  <span className="rounded-md bg-warn-soft px-[7px] py-px text-meta font-medium text-warn" data-production-badge>
    Production
  </span>
);

/** Dev mode's "this one is production". */
const ProductionToggle: React.FC<{ name: string; on: boolean; busy: boolean; onChange: (on: boolean) => void }> = ({ name, on, busy, onChange }) => (
  <label className="plg-check text-meta text-ink2" title="With Dev mode on, steps that use a production connection ask first, unless you pressed Always allow for that kind of step." data-production-toggle>
    <input type="checkbox" className="sr-only" checked={on} disabled={busy} onChange={(e) => onChange(e.target.checked)} aria-label={`${name} is production`} />
    <span className="plg-box text-white" aria-hidden="true">
      <Check size={12} strokeWidth={3} />
    </span>
    Production
  </label>
);

/** What the last press on a row came to; it takes the place of the row's "Checked …". */
export interface RowSaid {
  text: string;
  bad: boolean;
}

interface RowProps {
  item: PluginItem;
  hosted: boolean;
  bots: Kwant[];
  now: number;
  lit: boolean;
  said?: RowSaid;
  checking: boolean;
  signingIn: boolean;
  marking: boolean;
  /** What Composio says is wrong with its own setup. */
  problem?: { message: string; action: string } | null;
  onChooseBots: () => void;
  onManageTools?: () => void;
  onCheck?: () => void;
  onSignIn?: () => void;
  onReplaceKey?: () => void;
  onOpenLooseEnds?: () => void;
  onProduction?: (on: boolean) => void;
  onNotes: () => void;
  /** mac-link: takes away a server the person turned off on their Mac. */
  onRemove?: () => Promise<void>;
}

/** What a row about something on the person's Mac offers: a share turned off there can only be removed here. */
const MacActions: React.FC<{ name: string; share: MacShare; off: boolean; onChooseBots: () => void; onManageTools?: () => void; onRemove?: () => Promise<void>; children?: React.ReactNode }> = ({ name, share, off, onChooseBots, onManageTools, onRemove, children }) => {
  const [asking, setAsking] = useState(false);
  const [removing, setRemoving] = useState(false);
  const acts = useRef<HTMLDivElement>(null);
  const afterRender = useAfterRender();
  const ask = (on: boolean) => {
    setAsking(on);
    afterRender(() => acts.current?.querySelector<HTMLElement>(on ? '[data-keep]' : '[data-remove]')?.focus());
  };
  if (share.state === 'stopped') {
    return (
      <div ref={acts} className={`plg-acts ${asking ? 'flex-wrap justify-end' : ''}`}>
        {asking ? (
          <>
            <p className="plg-text col-span-full text-meta text-ink2" data-remove-question>
              Remove {name}? Bots using it lose these tools.
            </p>
            <button type="button" className={quietBtn} onClick={() => ask(false)} disabled={removing} data-keep>
              Keep it
            </button>
            <button
              type="button"
              className={`${btn} border border-transparent bg-bad-soft font-medium text-bad hover:bg-bad/25`}
              disabled={removing}
              onClick={() => {
                setRemoving(true);
                void onRemove?.().finally(() => {
                  setRemoving(false);
                  setAsking(false);
                });
              }}
              aria-label={`Remove ${name}`}
              data-remove-yes
            >
              {removing ? 'Removing…' : 'Remove'}
            </button>
          </>
        ) : (
          <button type="button" className={quietBtn} onClick={() => ask(true)} aria-label={`Remove ${name}`} data-remove>
            Remove
          </button>
        )}
      </div>
    );
  }
  return (
    <div className="plg-acts">
      {children}
      <button type="button" className={quietBtn} onClick={onChooseBots} aria-label={`Choose bots for ${name}`} data-choose-bots>
        Choose bots
      </button>
      {onManageTools && (off || share.state === 'ready' || share.state === 'offline') && (
        <button type="button" className={quietBtn} onClick={onManageTools} aria-label={`Manage tools for ${name}`} data-manage-tools>
          Manage tools
        </button>
      )}
    </div>
  );
};

/** One server on the person's Mac. Whether the Mac is on is said once, in its section's heading. */
const MacRow: React.FC<Pick<RowProps, 'item' | 'bots' | 'lit' | 'said' | 'marking' | 'onProduction' | 'onNotes' | 'onChooseBots' | 'onManageTools' | 'onRemove'> & { share: MacShare }> = (p) => {
  const { item, share } = p;
  const name = readableName(share.name);
  const stopped = share.state === 'stopped';
  // Turned off in Manage tools here, while the Mac still shares it.
  const off = item.state === 'off' && !stopped;
  const faces = item.used_by.map((u) => ({ ...u, avatar_sprite: p.bots.find((k) => k.id === u.id)?.avatar_sprite }));
  return (
    <li className="plg-row scroll-mt-4" data-connection={item.id} data-mac-row={share.state} data-flash={p.lit ? '' : undefined} tabIndex={-1} aria-label={name}>
      <RowLight lit={p.lit} />
      <Mark tone={off ? 'off' : 'on'}>{appInitials(name)}</Mark>
      <div className="plg-main">
        <div className="plg-line1">
          <h3 className="m-0 min-w-0 text-ui font-semibold text-ink [overflow-wrap:anywhere]">
            <bdi>{name}</bdi>
          </h3>
          <NotesChip name={name} notes={item.conn?.notes} onNotes={p.onNotes} />
          {item.production && !p.onProduction && <ProductionBadge />}
        </div>
        <p className={`plg-text text-meta ${share.state === 'failed' && !off ? 'text-warn' : 'text-muted'}`} data-about>
          {off ? 'No bot can use it until you turn it on in Manage tools.' : shareText(share)}
        </p>
        {!off && !stopped && (
          <div className="plg-who text-meta text-muted">
            <span className="inline-flex items-center gap-[7px] text-ink2" data-used-by>
              {faces.length > 0 && <Faces bots={faces} size={22} />}
              {usedByText(item.used_by, 'connected')}
            </span>
          </div>
        )}
        {p.said && (
          <p className={`plg-text text-meta ${p.said.bad ? 'text-warn' : 'text-muted'}`} data-row-said>
            {p.said.text}
          </p>
        )}
      </div>
      <MacActions name={name} share={share} off={off} onChooseBots={p.onChooseBots} onManageTools={p.onManageTools} onRemove={p.onRemove}>
        {p.onProduction && <ProductionToggle name={name} on={item.production} busy={p.marking} onChange={p.onProduction} />}
      </MacActions>
    </li>
  );
};

const PluginRow: React.FC<RowProps> = (p) => {
  const { item } = p;
  const c = item.conn;
  const need = item.state === 'need';
  const off = item.state === 'off';
  const [command, setCommand] = useState(false);
  const status = need ? (c?.status === 'needs_sign_in' ? 'needs_sign_in' : 'error') : item.kind === 'app' ? 'connected' : (c?.status ?? 'connected');
  const raw = item.kind === 'mcp' && !!c && isRawCommand(c);
  const faces = item.used_by.map((u) => ({ ...u, avatar_sprite: p.bots.find((k) => k.id === u.id)?.avatar_sprite }));
  const canCheck = !!p.onCheck && !off && item.kind !== 'source' && !!c;
  const signIn = need && !!p.onSignIn && !!c && canSignInAgain(c);
  const replaceKey = need && p.problem?.action === 'replace_key' && !!p.onReplaceKey;
  // One primary button, and only on what needs the person.
  const checkIsPrimary = need && canCheck && !signIn && !replaceKey;
  const checked = item.kind === 'app' ? null : checkedText(c?.last_check, p.now);
  const about = need ? p.problem?.message || needText(item) : aboutLine(item, p.hosted);

  return (
    <li className="plg-row scroll-mt-4" data-connection={item.id} data-plugin-kind={item.kind} data-plugin-state={item.state} data-flash={p.lit ? '' : undefined} tabIndex={-1} aria-label={item.name}>
      <RowLight lit={p.lit} />
      <Mark tone={item.state}>{appInitials(item.name)}</Mark>
      <div className="plg-main">
        <div className="plg-line1">
          <h3 className="m-0 min-w-0 break-words text-ui font-semibold text-ink">{item.name}</h3>
          <Status status={status} />
          <NotesChip name={item.name} notes={c?.notes} onNotes={p.onNotes} />
          {item.production && !p.onProduction && <ProductionBadge />}
        </div>
        <p className={text} data-about>
          {about}
          {raw && !need && (
            <>
              {' '}
              <button type="button" className={`${linkBtn} in`} aria-expanded={command} aria-label={`${command ? 'Hide' : 'Show'} command for ${item.name}`} onClick={() => setCommand((v) => !v)}>
                {command ? 'Hide command' : 'Show command'}
              </button>
            </>
          )}
        </p>
        {raw && command && (
          <code className="block break-all rounded-lg bg-sunken px-2.5 py-1.5 font-mono text-meta text-ink2" data-command>
            {c.detail}
          </code>
        )}
        {off ? (
          <p className="plg-text text-meta text-ink2">{item.kind === 'source' ? 'No bot can use it until you turn it on in Loose ends.' : 'No bot can use it until you turn it on in Manage tools.'}</p>
        ) : (
          <div className="plg-who text-meta text-muted">
            <span className="inline-flex items-center gap-[7px] text-ink2" data-used-by>
              {faces.length > 0 && <Faces bots={faces} size={22} />}
              {usedByText(item.used_by, status)}
            </span>
            {(checked || p.said || canCheck) && (
              <span className="plg-checked">
                {p.said ? (
                  <span className={p.said.bad ? 'text-warn' : undefined} data-row-said>
                    {p.said.text}
                  </span>
                ) : (
                  checked && <span data-checked>{checked}</span>
                )}
                {canCheck && !checkIsPrimary && (
                  <button type="button" className={linkBtn} onClick={p.onCheck} disabled={p.checking} aria-label={`${p.checking ? 'Checking' : 'Check now:'} ${item.name}`} data-check-now>
                    {p.checking ? 'Checking…' : 'Check now'}
                  </button>
                )}
              </span>
            )}
          </div>
        )}
        {off && p.said && (
          <p className={`plg-text text-meta ${p.said.bad ? 'text-warn' : 'text-muted'}`} data-row-said>
            {p.said.text}
          </p>
        )}
      </div>
      <div className="plg-acts">
        {p.onProduction && <ProductionToggle name={item.name} on={item.production} busy={p.marking} onChange={p.onProduction} />}
        {item.kind === 'source' ? (
          <button type="button" className={need ? primaryBtn : quietBtn} onClick={p.onOpenLooseEnds} aria-label={`Open Loose ends for ${item.name}`}>
            Open Loose ends
          </button>
        ) : (
          <button type="button" className={quietBtn} onClick={p.onChooseBots} aria-label={`Choose bots for ${item.kind === 'app' ? `${item.name}, through Composio` : item.name}`} data-choose-bots>
            Choose bots
          </button>
        )}
        {item.kind === 'mcp' && p.onManageTools && (
          <button type="button" className={quietBtn} onClick={p.onManageTools} aria-label={`Manage tools for ${item.name}`} data-manage-tools>
            Manage tools
          </button>
        )}
        {signIn && (
          <button type="button" className={`${primaryBtn} wide`} onClick={p.onSignIn} disabled={p.signingIn} aria-label={p.signingIn ? undefined : `Sign in again to ${item.name}`} data-sign-in-again={item.id}>
            {p.signingIn ? (inDesktopApp() ? 'Finish signing in in your browser…' : 'Waiting for sign-in…') : 'Sign in again'}
          </button>
        )}
        {replaceKey && (
          <button type="button" className={`${primaryBtn} ${item.kind === 'mcp' ? 'wide' : ''}`} onClick={p.onReplaceKey} aria-label="Replace the Composio key">
            Replace key
          </button>
        )}
        {checkIsPrimary && (
          <button type="button" className={`${primaryBtn} ${item.kind === 'mcp' ? 'wide' : ''}`} onClick={p.onCheck} disabled={p.checking} aria-label={`${p.checking ? 'Checking' : 'Check now:'} ${item.name}`} data-check-now>
            {p.checking ? 'Checking…' : 'Check now'}
          </button>
        )}
      </div>
    </li>
  );
};

/** One line of Other things; its content opens under it. */
const OtherRow: React.FC<{
  id: string;
  name: string;
  children: React.ReactNode;
  action?: { label: string; aria?: string; run: () => void; opens?: boolean };
  open?: boolean;
  panel?: React.ReactNode;
  connection?: string;
  lit?: boolean;
}> = ({ id, name, children, action, open, panel, connection, lit }) => (
  <li className="relative border-b border-hairline outline-none" data-other={id} data-connection={connection} data-flash={lit ? '' : undefined} tabIndex={connection ? -1 : undefined}>
    {lit && <span aria-hidden="true" data-row-light className="pointer-events-none absolute inset-0 rounded-lg bg-sky-500/10 ring-1 ring-inset ring-sky-500" />}
    <div className="plg-c">
      <div className="plg-other">
        <h3 className="m-0 text-meta font-semibold text-ink2">{name}</h3>
        <p className={text}>{children}</p>
        {action && (
          <button type="button" className={linkBtn} onClick={action.run} aria-expanded={action.opens ? !!open : undefined} aria-label={action.aria} data-other-action>
            {action.label}
          </button>
        )}
      </div>
    </div>
    {open && panel && <div className="pb-4 pt-1" data-other-panel={id}>{panel}</div>}
  </li>
);

// ── The page ─────────────────────────────────────────────────────────────────────────────────

export interface PluginsPageProps {
  spaceId: string;
  spaceName: string;
  spaceMode?: string;
  kwants: Kwant[];
  /** mac-link: Choose bots for something on the person's Mac offers each team as one press. */
  teams?: Team[];
  /** The bot list didn't load: the Connect sheet says so instead of "no bots yet" (#2238). */
  kwantsFailed?: boolean;
  /** A phone's way back to More. */
  onBack?: () => void;
  onManageTools?: () => void;
  onAddServer?: () => void;
  onOpenLooseEnds?: () => void;
  /** The shared sign-in (mcp.ts signInToServer); without it no row offers "Sign in again". */
  onSignIn?: (serverId: string) => Promise<SignInToServerResult>;
  onOpenNoteWhere?: ToolNotesSectionProps['onOpenWhere'];
  /** Changes when something elsewhere changed the list (Manage tools closed). */
  refresh?: unknown;
  /** Open on one connection's row (a chat's or Needs you's "Sign in again"); seq repeats it. */
  focusConnection?: { id: string; seq: number } | null;
  onFocusConnectionDone?: () => void;
  /** Open on one note ("See the note" in a chat). */
  focusNote?: string | null;
  onClearFocusNote?: () => void;
  /** Open the Connect sheet (a chat's "Connect Gmail"); seq repeats it. */
  connectApp?: { slug: string | null; name?: string; initial?: ConnectSheetProps['initial']; seq?: number } | null;
  onConnectAppDone?: () => void;
  /** Tests and screenshots. */
  data?: ConnectionsList | null;
  /** The person's Macs; null when they can't be read (somebody else's space). */
  macs?: LinkedMac[] | null;
  loadError?: string;
  needsConfirm?: boolean;
  devOn?: boolean;
  now?: number;
  phone?: boolean;
  connectApi?: ConnectApi;
  appStatus?: (slug: string) => Promise<{ connected: boolean }>;
  findApi?: FindToolApi;
  initialFindQuery?: string;
  composioApi?: ComposioTileApi;
  notes?: Partial<ToolNotesSectionProps>;
  initialNoteCounts?: ToolNoteCounts | null;
  initialOpen?: 'notes' | 'logins' | 'composio';
  initialSaid?: Record<string, RowSaid>;
  initialChecking?: string;
  onAddTool?: (detail: OpenAddTool) => void;
}

type Load = { state: 'loading' } | { state: 'error'; text: string } | { state: 'token' } | { state: 'ok' };
type Panel = 'notes' | 'logins' | 'composio' | null;

const sheetFor = (c: NonNullable<PluginsPageProps['connectApp']>): { app: AppTile | null; initial?: ConnectSheetProps['initial'] } => ({
  app: c.slug ? tileFor(APP_TILES.find((t) => t.slug === c.slug) ?? { slug: c.slug, name: c.name || c.slug }) : null,
  initial: c.initial,
});

/** One page per space: App gives it the space as its key, so one space's list never shows under another's name. */
export const PluginsPage: React.FC<PluginsPageProps> = (p) => {
  const { hosted } = useHosted();
  const phoneLayout = usePhoneLayout();
  const phone = p.phone ?? phoneLayout;
  const fixed = p.data !== undefined || !!p.loadError || !!p.needsConfirm;
  const now = p.now ?? Date.now();
  const { macs, everShared } = useMacs(p.macs !== undefined ? p.macs : fixed ? null : undefined);

  const [data, setData] = useState<ConnectionsList | null>(p.data ? tidyList(p.data) : null);
  const [load, setLoad] = useState<Load>(p.needsConfirm ? { state: 'token' } : p.loadError ? { state: 'error', text: p.loadError } : p.data ? { state: 'ok' } : { state: 'loading' });
  const [refreshing, setRefreshing] = useState(false);
  const [notice, setNotice] = useState<{ text: string; tone: 'ok' | 'info' | 'warn' } | null>(null);
  const [said, setSaid] = useState<Record<string, RowSaid>>(p.initialSaid ?? {});
  const [spoken, setSpoken] = useState('');
  const [checking, setChecking] = useState<string | null>(p.initialChecking ?? null);
  const [signingIn, setSigningIn] = useState<string | null>(null);
  const [marking, setMarking] = useState<string | null>(null);
  const [unlocking, setUnlocking] = useState(false);
  const vaultStore = usePasswordStore(unlocking, true);
  const [sheet, setSheet] = useState<{ app: AppTile | null; initial?: ConnectSheetProps['initial'] } | null>(null);
  const [serverSheet, setServerSheet] = useState<{ serverId: string; name: string } | null>(null);
  const [panel, setPanel] = useState<Panel>(p.initialOpen ?? (p.focusNote ? 'notes' : null));
  const [noteCounts, setNoteCounts] = useState<ToolNoteCounts | null>(p.initialNoteCounts ?? null);
  const [noteConnection, setNoteConnection] = useState<string | null>(null);
  const [noteScroll, setNoteScroll] = useState(0);
  const [addingNote, setAddingNote] = useState(false);
  const [keyRequest, setKeyRequest] = useState(false);
  const devModeOn = useDevModeOn();
  const devOn = p.devOn ?? devModeOn;
  const alive = useRef(true);
  const loadSeq = useRef(0);
  const titleRef = useRef<HTMLDivElement>(null);
  const noticeRef = useRef<HTMLDivElement>(null);
  const findRef = useRef<HTMLDivElement>(null);
  const composioRef = useRef<HTMLUListElement>(null);
  const afterRender = useAfterRender();

  // ── Loading ──
  const reload = useCallback(async (): Promise<ConnectionsList | null> => {
    if (fixed) return p.data ? tidyList(p.data) : null;
    const mine = ++loadSeq.current;
    setRefreshing(true);
    try {
      // Together, so a Mac's servers never show under Connected first and then jump to their own section.
      const [list] = await Promise.all([connectionsApi.list(), p.macs === undefined ? macsStore.refresh() : null]);
      const fresh = tidyList(list);
      if (!alive.current || mine !== loadSeq.current) return fresh;
      setData(fresh);
      setLoad({ state: 'ok' });
      pluginsStore.publish(p.spaceId, fresh);
      return fresh;
    } catch (e) {
      if (!alive.current || mine !== loadSeq.current) return null;
      setLoad(e instanceof ConnectionsError && e.status === 401 ? { state: 'token' } : { state: 'error', text: errText(e) });
      return null;
    } finally {
      if (alive.current && mine === loadSeq.current) setRefreshing(false);
    }
  }, [fixed, p.spaceId]); // eslint-disable-line react-hooks/exhaustive-deps

  const countNotes = useCallback(() => {
    if (fixed) return;
    toolNotesApi.list(notesQuery('all', null)).then(
      (r) => alive.current && setNoteCounts(r.counts),
      () => undefined,
    );
  }, [fixed]);

  useEffect(() => {
    alive.current = true;
    if (fixed) return;
    const release = pluginsStore.hold();
    const all = () => {
      void reload();
      countNotes();
    };
    all();
    window.addEventListener(PERSON_SIGNED_IN_EVENT, all);
    return () => {
      alive.current = false;
      release();
      window.removeEventListener(PERSON_SIGNED_IN_EVENT, all);
    };
  }, [reload, countNotes, fixed, p.refresh]);

  // Opening the page puts focus on its title, as Routines does; a link to one row or note goes there instead.
  useEffect(() => {
    if (p.focusConnection || p.focusNote || p.connectApp) return;
    const h = titleRef.current?.querySelector<HTMLElement>('h1');
    if (!h) return;
    h.tabIndex = -1;
    h.style.outline = 'none';
    h.focus({ preventScroll: true });
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // A Mac shared something new, or took something away: the list with the bots has to follow. Not for a Mac that only
  // went on or off, which the shared list already says.
  const sharedIds = (macs ?? []).flatMap((m) => m.shares.map((s) => s.server_id)).sort().join(' ');
  const listed = useRef<string | null>(null);
  useEffect(() => {
    if (!data) return;
    const was = listed.current;
    listed.current = sharedIds;
    if (was !== null && was !== sharedIds) void reload();
  }, [sharedIds, !!data]); // eslint-disable-line react-hooks/exhaustive-deps

  // `/?plugins=<server id>`: Choose bots for that server, once. One this space doesn't have leaves just the page.
  const wanted = useRef<string | null>(null);
  useEffect(() => {
    wanted.current = takeWantedServer() ?? wanted.current;
    if (!data) return;
    const id = wanted.current;
    wanted.current = null;
    const c = id ? data.connections.find((x) => x.kind === 'mcp' && x.id === `mcp:${id}`) : undefined;
    if (c) openServerBots(c.id, c.name);
  }, [!!data]); // eslint-disable-line react-hooks/exhaustive-deps

  const lit = useConnectionFocus(p.focusConnection ?? null, !!data, p.onFocusConnectionDone);

  useEffect(() => {
    if (p.focusNote) setPanel('notes');
  }, [p.focusNote]);

  const composio = data ? composioOf(data) : null;
  useEffect(() => {
    if (!p.connectApp || !composio) return;
    setSheet(sheetFor(p.connectApp));
    p.onConnectAppDone?.();
  }, [p.connectApp, !!composio]); // eslint-disable-line react-hooks/exhaustive-deps

  // ── What the page says ──
  const say = (n: { text: string; tone: 'ok' | 'info' | 'warn' } | null) => {
    setNotice(n);
    if (n) afterRender(() => noticeRef.current?.scrollIntoView({ block: 'nearest' }));
  };
  const sayRow = (id: string, s: RowSaid | null) => {
    setSaid((all) => {
      const next = { ...all };
      if (s) next[id] = s;
      else delete next[id];
      return next;
    });
    if (s) setSpoken(s.text);
  };

  // ── What a row does ──
  const check = async (id: string, c: Connection, name: string) => {
    const sid = mcpServerId(c);
    if (!sid || checking) return;
    setChecking(id);
    sayRow(id, null);
    let result: RowSaid;
    try {
      const r = await connectionsApi.testMcp(sid);
      result = r.ok === false ? { text: `${name}: ${r.error || 'the check failed.'}`, bad: true } : { text: `${name} answered.`, bad: false };
    } catch (e) {
      result = { text: `Couldn’t check ${name}: ${errText(e)}`, bad: true };
    }
    await reload();
    if (!alive.current) return;
    setChecking(null);
    sayRow(id, result);
  };

  const signIn = async (item: PluginItem) => {
    const sid = item.conn && mcpServerId(item.conn);
    if (!sid || !p.onSignIn || signingIn) return;
    setSigningIn(item.id);
    sayRow(item.id, null);
    // The sign-in window opens inside the click (signInToServer).
    const r = await p.onSignIn(sid);
    if (!alive.current) return;
    if (r !== undefined) {
      const dead = typeof r === 'string' ? null : signInDeadEnd(r.code, item.name, 'servers');
      sayRow(item.id, { text: typeof r === 'string' ? r : dead ? `${dead.error} ${dead.next}` : `Couldn’t sign in to ${item.name}.`, bad: true });
    }
    await reload();
    if (!alive.current) return;
    setSigningIn(null);
    if (r !== undefined) return;
    setSpoken(`${item.name} is connected.`);
    // The card is gone: go on from the same connection's row in Connected.
    afterRender(() => document.querySelector<HTMLElement>(`[data-connection="${CSS.escape(item.id)}"]`)?.focus());
  };

  const markProduction = async (item: PluginItem, production: boolean) => {
    const space = devStore.current();
    if (!space || marking) return;
    setMarking(item.id);
    sayRow(item.id, null);
    try {
      await devApi.production(item.id, space, production);
      if (!alive.current) return;
      setData((d) =>
        d && {
          ...d,
          connections: d.connections.map((x) => (x.id === item.id ? { ...x, production } : x)),
          production: item.kind === 'app' ? [...(d.production ?? []).filter((x) => x !== item.id), ...(production ? [item.id] : [])] : d.production,
        },
      );
    } catch (e) {
      if (alive.current) sayRow(item.id, { text: `Couldn’t change ${item.name}: ${errText(e)}`, bad: true });
    } finally {
      if (alive.current) setMarking(null);
    }
  };

  // ── Adding and choosing bots ──
  const openAddTool = (detail: OpenAddTool) => (p.onAddTool ?? ((d: OpenAddTool) => window.dispatchEvent(new CustomEvent(OPEN_ADD_TOOL_EVENT, { detail: d }))))(detail);

  /** The Connect sheet needs Composio's entry. When the list didn't load, ask once more first. */
  const openApp = async (app: AppTile | null) => {
    setNotice(null);
    if (!composio) {
      const fresh = await reload();
      if (!alive.current) return;
      if (!fresh) return say({ text: `Couldn’t open ${app?.name ?? 'Composio'}: kwant didn’t answer. Try again in a moment.`, tone: 'warn' });
      if (!composioOf(fresh)) return say({ text: 'This server can’t connect apps yet. Update kwant to connect them here.', tone: 'info' });
    }
    setSheet({ app });
  };
  const openServerBots = (connectionId: string, name: string) => {
    setNotice(null);
    setServerSheet({ serverId: serverIdFrom(connectionId), name });
  };

  /** After a connect: "Gmail is on for Ann." only once Composio confirms a Gmail sign-in (F1). */
  const doneNotice = async (app: AppTile | null, who: string[]) => {
    const fresh = await reload();
    if (!alive.current) return;
    if (!who.length) return say({ text: 'No bot has Composio now.', tone: 'info' });
    const names = listNames(who);
    if (!app) return say({ text: `Composio is on for ${names}.`, tone: 'info' });
    let signedIn = false;
    if ((fresh ? composioOf(fresh) : composio)?.can_connect) signedIn = await (p.appStatus ?? connectionsApi.composioAppStatus)(app.slug).then((r) => r.connected, () => false);
    if (!alive.current) return;
    if (signedIn) return say({ text: `${app.name} is on for ${names}.`, tone: 'ok' });
    say({ text: `Composio is on for ${names}. ${who.length === 1 ? names : 'They'} can use ${app.name} once you’ve signed in to ${app.name} on Composio.`, tone: 'info' });
  };

  const addComposioLink = async (url: string, apiKey: string, enabled: boolean): Promise<string | null> => {
    try {
      await connectionsApi.addComposio(apiKey ? { url, api_key: apiKey, enabled } : { url, enabled });
      say({ text: enabled ? 'Composio is added and on.' : 'Composio is added. Choose the bots that get it to turn it on.', tone: 'info' });
      void reload();
      return null;
    } catch (e) {
      return composioErrorText(e);
    }
  };

  // ── Notes ──
  const openNotes = (connection: string | null, adding = false) => {
    p.onClearFocusNote?.();
    setNoteConnection(connection);
    setAddingNote(adding);
    setPanel('notes');
    if (connection) setNoteScroll((n) => n + 1);
  };
  const toggle = (which: Exclude<Panel, null>) => {
    setAddingNote(false);
    setKeyRequest(false);
    setPanel((was) => (was === which ? null : which));
  };
  const openComposio = (replaceKey: boolean) => {
    setKeyRequest(replaceKey);
    setPanel('composio');
    afterRender(() => {
      composioRef.current?.scrollIntoView({ block: 'center' });
      composioRef.current?.querySelector<HTMLElement>('input, button')?.focus({ preventScroll: true });
    });
  };

  // ── Drawing ──
  const items = data ? pluginItems(data) : [];
  const counts = data ? pluginCounts(items) : null;
  // What runs on a Mac has a section of its own, however it is doing.
  const onMac = (i: PluginItem) => i.kind === 'mcp' && everShared.has(serverIdFrom(i.id));
  const needing = items.filter((i) => i.state === 'need' && !onMac(i));
  const connected = items.filter((i) => i.state !== 'need' && !onMac(i));
  // The list of Macs covers every space; only what this space has shows here.
  const macSections = (macs ?? [])
    .map((mac) => ({ mac, rows: mac.shares.flatMap((share) => items.filter((i) => i.kind === 'mcp' && serverIdFrom(i.id) === share.server_id).map((item) => ({ item, share }))) }))
    .filter((s) => s.rows.length > 0);
  const empty = !!data && load.state !== 'token' && items.length === 0;
  const behind = data ? composioRow(data) : null;
  const composioListed = items.some((i) => i.kind === 'composio');
  const have = new Set(items.filter((i) => i.kind !== 'source').map((i) => i.name.toLowerCase()));
  const signedIn = new Set(composio?.enabled ? (composio.apps_connected ?? []).map((a) => a.slug) : []);
  const tiles = APP_TILES.filter((t) => !have.has(t.name.toLowerCase()) && !signedIn.has(t.slug));
  const unknowable = !!composio?.added && !composio.can_connect;

  const row = (item: PluginItem) => (
    <PluginRow
      key={item.id}
      item={item}
      hosted={hosted}
      bots={p.kwants}
      now={now}
      lit={lit === item.id}
      said={said[item.id]}
      checking={checking === item.id}
      signingIn={signingIn === item.id}
      marking={marking === item.id}
      problem={item.kind === 'composio' && item.state === 'need' ? (composio?.problem ?? null) : null}
      onChooseBots={() => (item.kind === 'mcp' ? openServerBots(item.id, item.name) : void openApp(null))}
      onManageTools={p.onManageTools}
      onCheck={item.conn && mcpServerId(item.conn) ? () => void check(item.id, item.conn!, item.name) : undefined}
      onSignIn={p.onSignIn ? () => void signIn(item) : undefined}
      onReplaceKey={() => openComposio(true)}
      onOpenLooseEnds={p.onOpenLooseEnds}
      onProduction={devOn && canMarkProduction(item) ? (on) => void markProduction(item, on) : undefined}
      onNotes={() => openNotes(item.name)}
    />
  );

  const removeShare = async (item: PluginItem, name: string) => {
    sayRow(item.id, null);
    try {
      await removeServer(serverIdFrom(item.id));
    } catch (e) {
      if (alive.current) sayRow(item.id, { text: `Couldn’t remove ${name}: ${errText(e).replace(/\.$/, '')}. Try again.`, bad: true });
      return;
    }
    await reload();
    if (alive.current) say({ text: `${name} is removed.`, tone: 'info' });
  };

  const addSection = load.state !== 'token' && (
    <section aria-labelledby="plg-add" className="plg-sec" data-plugins-add>
      <h2 id="plg-add" className={heading}>
        Add an app
      </h2>
      <div ref={findRef} className="plg-find scroll-mt-4">
        <FindTool
          browseWhenEmpty={false}
          label="Search any app"
          placeholder={phone ? 'Search any app' : 'Search any app, like ElevenLabs, Stripe or Airtable'}
          data={data ?? tidyList(null)}
          api={p.findApi}
          phone={phone}
          initialQuery={p.initialFindQuery}
          onChanged={() => void reload()}
          onAddPreset={(preset) => openAddTool({ preset: preset.id })}
          onAddDirectory={(entry) => openAddTool({ directory: entry })}
          onAddByAddress={() => openAddTool({ address: true })}
          onChooseBots={(t) => (t.kind === 'composio' ? void openApp(tileFor({ slug: t.slug, name: t.name })) : openServerBots(t.connectionId, t.name))}
          onComposioElsewhere={(slug, name) => void openApp(tileFor({ slug, name }))}
        />
      </div>
      {tiles.length > 0 && (
        <div className="plg-c">
          <ul className="plg-tiles m-0 list-none p-0">
            {tiles.map((t) => {
              const words = unknowable ? 'Sign in or choose bots' : t.blurb;
              return (
                <li key={t.slug}>
                  <button
                    type="button"
                    className="plg-card plg-tile h-full transition-colors hover:bg-surface-overlay disabled:opacity-60 motion-reduce:transition-none kw-focus"
                    data-app-tile={t.slug}
                    disabled={load.state === 'loading' || (!!data && !composio)}
                    aria-label={`Connect ${t.name}. ${words}`}
                    onClick={() => void openApp(t)}
                  >
                    <Mark middle>{appInitials(t.name)}</Mark>
                    <span className="min-w-0">
                      <span className="block truncate text-ui font-medium text-ink">{t.name}</span>
                      <span className="block truncate text-meta leading-[18px] text-muted" title={words}>
                        {words}
                      </span>
                    </span>
                    <Plus size={16} className="text-ink2" aria-hidden="true" />
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {data && !composio && <p className={text}>This server can’t connect apps yet. Update kwant to connect them here.</p>}
      <div className="plg-c">
        <div className="plg-card plg-own" data-own-server>
          <Mark tone="off">
            <Terminal size={16} />
          </Mark>
          <div className="min-w-0">
            <h3 className="m-0 text-ui font-semibold text-ink">Your own MCP server</h3>
            <p className={text}>{hosted ? 'Paste its address.' : 'Paste its address, or the command that starts it on this computer.'}</p>
          </div>
          <button type="button" className={quietBtn} onClick={p.onAddServer} aria-haspopup="dialog">
            Add server
          </button>
        </div>
      </div>
      {data && macs && macSections.length === 0 && <NoMacCard getApp={!phone && macs.length === 0 && !(inDesktopApp() && desktopAppOs() === 'Mac')} btn={`${quietBtn} no-underline`} />}
    </section>
  );

  // Read while the sheet is open too, so a change on the Mac reaches it.
  const sheetShare = serverSheet ? (shareOf(macs, serverSheet.serverId)?.share ?? null) : null;
  const sheetName = !serverSheet ? '' : sheetShare ? readableName(sheetShare.name) : everShared.has(serverSheet.serverId) ? readableName(serverSheet.name) : serverSheet.name;
  const quickTeams = botGroups(p.teams ?? [], p.kwants).flatMap((g) => (g.team && g.bots.length ? [{ id: g.team.id, name: g.team.name, bots: g.bots.map((b) => b.id) }] : []));

  // The rows' open notes are part of the total, so "Notes from bots" never says fewer (or "None yet") beside a row with notes: before its count arrives, if it fails, or if it is older than the list.
  const rowNotesOpen = (data?.connections ?? []).reduce((n, c) => n + (c.notes?.open ?? 0), 0);
  const shownNotes = { all: Math.max(noteCounts?.all ?? 0, rowNotesOpen), fixed: noteCounts?.fixed ?? 0 };
  const notesTotal = shownNotes.all + shownNotes.fixed;
  const logins = (data?.connections ?? []).filter((c) => c.kind === 'browser_login');
  const vault = data?.vault;
  const vaultShut = !!vault && vault.status !== 'ok';
  const hasSource = items.some((i) => i.kind === 'source');
  const composioApps = composio?.apps_connected?.length ?? 0;
  const composioText = !composio?.added
    ? 'Not set up. Apps ask for it the first time.'
    : !composio.enabled
      ? 'Off. No bot can use its apps.'
      : data && composioNeedsYou(data)
        ? 'Needs you. The card at the top says why.'
        : `On, ${composio.mode === 'url' ? 'from a link you pasted' : 'with your own key'}.${composioApps ? ` ${composioApps} ${composioApps === 1 ? 'app uses' : 'apps use'} it.` : ''}`;

  return (
    <main className="flex h-full min-h-0 min-w-0 flex-1 flex-col bg-surface-main" aria-labelledby="plugins-page-title" data-plugins-page>
      <div ref={titleRef} className="shrink-0">
        <PageHeader
          titleId="plugins-page-title"
          title={PLUGINS_NAME}
          subtitle={headerLine(p.spaceName, load.state === 'ok' ? counts : null)}
          lead={p.onBack && <BackToMore onBack={p.onBack} />}
          actions={
            load.state === 'token' || empty ? undefined : (
              <div className="plg-head flex items-center gap-2">
                <button type="button" className={`${quietBtn} plg-refresh`} onClick={() => void reload()} disabled={refreshing && load.state !== 'ok'} aria-busy={refreshing} aria-label="Refresh">
                  <RefreshCw size={14} className={refreshing ? 'animate-spin motion-reduce:animate-none' : ''} aria-hidden="true" />
                  <span className="max-md:hidden">Refresh</span>
                </button>
                <button
                  type="button"
                  className={primaryBtn}
                  aria-label="Add an app"
                  onClick={() => {
                    findRef.current?.scrollIntoView({ block: 'start' });
                    findRef.current?.querySelector<HTMLElement>('[data-find-input]')?.focus({ preventScroll: true });
                  }}
                >
                  <Plus size={14} aria-hidden="true" /> Add
                </button>
              </div>
            )
          }
        />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5 pt-6 md:px-10">
        <div className="plg-body">
          <div role="status" aria-live="polite" className="sr-only" data-plugins-said>
            {spoken}
          </div>
          {notice && (
            <div
              ref={noticeRef}
              role="status"
              className={`flex scroll-mt-4 items-start gap-2 rounded-xl border px-3 py-2 text-meta ${
                notice.tone === 'ok' ? 'border-ok/30 bg-ok/10 text-ok' : notice.tone === 'warn' ? 'border-warn/30 bg-warn/10 text-warn' : 'border-hairline bg-raised text-ink2'
              }`}
              data-apps-notice={notice.tone}
            >
              {notice.tone === 'ok' ? <Check size={14} className="mt-px shrink-0" aria-hidden="true" /> : notice.tone === 'warn' ? <AlertTriangle size={14} className="mt-px shrink-0" aria-hidden="true" /> : <Info size={14} className="mt-px shrink-0" aria-hidden="true" />}
              {notice.text}
            </div>
          )}

          {load.state === 'token' && (
            <div className="plg-c">
              <div className="plg-card need plg-own" data-plugins-confirm>
                <Mark tone="need">
                  <AlertTriangle size={16} />
                </Mark>
                <p className="plg-text text-meta text-ink2">Only you can see connections. Confirm it’s you to open them.</p>
                <button type="button" className={primaryBtn} onClick={requestPersonToken}>
                  Confirm it’s you
                </button>
              </div>
            </div>
          )}

          {empty && (
            <div className="flex items-center gap-3.5" data-plugins-hello>
              {p.kwants.length > 0 && <Faces bots={p.kwants} size={32} />}
              <p className="m-0 text-ui text-ink2">Pick an app. You choose which bots get it.</p>
            </div>
          )}

          {needing.length > 0 && load.state !== 'token' && (
            <section aria-labelledby="plg-need" className="plg-sec" data-plugins-need>
              <h2 id="plg-need" className={heading}>
                Needs you
              </h2>
              <ul className="m-0 grid list-none gap-2.5 p-0">
                {needing.map((i) => (
                  // Each problem is a card of its own, so each is a list of one inside it.
                  <li key={i.id} className="plg-card need plg-c">
                    <ul className="m-0 list-none p-0">{row(i)}</ul>
                  </li>
                ))}
              </ul>
            </section>
          )}

          {load.state !== 'token' && !empty && (load.state === 'error' || load.state === 'loading' || connected.length > 0) && (
            <section aria-labelledby="plg-on" className="plg-sec" data-plugins-connected aria-busy={load.state === 'loading'}>
              <h2 id="plg-on" className={heading}>
                Connected
              </h2>
              {load.state === 'error' && (
                <div className="plg-c">
                  <div role="alert" className="plg-card plg-own" data-plugins-error>
                    <Mark tone="need">
                      <AlertTriangle size={16} />
                    </Mark>
                    <p className="plg-text text-meta text-ink2">Couldn’t load connections: {load.text}</p>
                    <button
                      type="button"
                      className={quietBtn}
                      onClick={() => {
                        if (!data) setLoad({ state: 'loading' });
                        void reload();
                      }}
                    >
                      <RefreshCw size={13} aria-hidden="true" /> Retry
                    </button>
                  </div>
                </div>
              )}
              {load.state === 'loading' && !data && (
                <div className="plg-card" data-plugins-loading>
                  <span className="sr-only">Loading connections…</span>
                  {['w-28', 'w-20', 'w-36'].map((w) => (
                    <div key={w} aria-hidden="true" className="plg-row min-h-[99px] border-hairline">
                      <span className="plg-mark bg-accent-tint" />
                      <span className="grid gap-2.5">
                        <span className={`plg-skel ${w}`} />
                        <span className="plg-skel w-3/5" />
                        <span className="plg-skel w-2/5" />
                      </span>
                    </div>
                  ))}
                </div>
              )}
              {connected.length > 0 && (
                <div className="plg-card plg-c">
                  <ul className="m-0 list-none p-0">{connected.map(row)}</ul>
                </div>
              )}
            </section>
          )}

          {load.state !== 'token' &&
            macSections.map(({ mac, rows }) => (
              <MacSection key={mac.id} mac={mac} now={now}>
                {rows.map(({ item, share }) => (
                  <MacRow
                    key={item.id}
                    item={item}
                    share={share}
                    bots={p.kwants}
                    lit={lit === item.id}
                    said={said[item.id]}
                    marking={marking === item.id}
                    onProduction={devOn && canMarkProduction(item) ? (on) => void markProduction(item, on) : undefined}
                    onChooseBots={() => openServerBots(item.id, item.name)}
                    onManageTools={p.onManageTools}
                    onNotes={() => openNotes(item.name)}
                    onRemove={() => removeShare(item, readableName(share.name))}
                  />
                ))}
              </MacSection>
            ))}

          {addSection}

          {load.state !== 'token' && (
            <section aria-labelledby="plg-phone" className="plg-sec" data-plugins-telegram>
              <h2 id="plg-phone" className={heading}>
                Chat from your phone
              </h2>
              <ul className="m-0 list-none p-0">
                <TelegramConnection />
              </ul>
            </section>
          )}

          {data && load.state !== 'token' && (
            <section aria-labelledby="plg-other" className="plg-sec" data-plugins-other>
              <h2 id="plg-other" className={heading}>
                Other things
              </h2>
              <ul className="m-0 list-none border-t border-hairline p-0">
                <OtherRow
                  id="notes"
                  name="Notes from bots"
                  open={panel === 'notes'}
                  action={
                    panel === 'notes'
                      ? { label: 'Close', aria: 'Close notes from bots', run: () => toggle('notes'), opens: true }
                      : notesTotal > 0
                        ? { label: 'Show', aria: 'Show notes from bots', run: () => openNotes(null), opens: true }
                        : { label: 'Add a note', run: () => openNotes(null, true), opens: true }
                  }
                  panel={
                    <ToolNotesSection
                      connections={data.connections.filter((c) => c.kind === 'mcp').map((c) => c.name)}
                      now={now}
                      phone={phone}
                      onChanged={() => {
                        countNotes();
                        void reload();
                      }}
                      onOpenWhere={p.onOpenNoteWhere}
                      focusNote={p.focusNote}
                      onClearFocus={p.onClearFocusNote}
                      scrollRequest={noteScroll}
                      initialAdding={addingNote}
                      {...p.notes}
                      connection={noteConnection}
                      onConnection={(name) => {
                        if (name) p.onClearFocusNote?.();
                        setNoteConnection(name);
                      }}
                    />
                  }
                >
                  {notesTotal > 0 ? `${shownNotes.all} open${shownNotes.fixed ? `, ${shownNotes.fixed} fixed` : ''}.` : 'None yet. Bots leave one when a tool gets in their way.'}
                </OtherRow>

                <OtherRow
                  id="logins"
                  name="Saved website logins"
                  open={panel === 'logins' && logins.length > 0}
                  action={
                    vault?.status === 'locked'
                      ? { label: 'Unlock Bitwarden', run: () => setUnlocking(true) }
                      : logins.length > 0
                        ? { label: panel === 'logins' ? 'Close' : 'Show', aria: `${panel === 'logins' ? 'Close' : 'Show'} saved website logins`, run: () => toggle('logins'), opens: true }
                        : undefined
                  }
                  panel={
                    <div className="plg-card plg-c">
                      <ul className="m-0 list-none p-0">
                        {logins.map((c) => (
                          <li key={c.id} className="plg-row" data-connection={c.id} tabIndex={-1}>
                            <Mark>{appInitials(c.name)}</Mark>
                            <div className="plg-main">
                              <div className="plg-line1">
                                <h4 className="m-0 text-ui font-semibold text-ink">{c.name}</h4>
                                {c.status !== 'connected' && c.status !== 'unknown' && <Status status={c.status} />}
                              </div>
                              {c.detail && <p className={text}>{c.detail}</p>}
                              <p className="plg-text text-meta text-ink2">{usedByText(c.used_by, c.status)}</p>
                            </div>
                          </li>
                        ))}
                      </ul>
                    </div>
                  }
                >
                  {vault?.status === 'locked'
                    ? 'Unlock Bitwarden to list saved logins.'
                    : vaultShut
                      ? 'Saved logins can’t be read right now, so they aren’t listed.'
                      : logins.length > 0
                        ? `${logins.length} saved.`
                        : 'None yet. A bot asks before it saves one.'}
                </OtherRow>

                {!hasSource && (
                  <OtherRow id="sources" name="Mail and GitHub for Loose ends" action={p.onOpenLooseEnds && { label: 'Set up', aria: 'Set up mail and GitHub for Loose ends', run: p.onOpenLooseEnds }}>
                    Not connected. Loose ends finds replies you owe.
                  </OtherRow>
                )}

                {composio && (
                  <OtherRow
                    id="composio"
                    name="Composio"
                    connection={!composioListed ? (composio.connection_id ?? undefined) : undefined}
                    lit={!composioListed && !!lit && lit === composio.connection_id}
                    open={panel === 'composio'}
                    action={{
                      label: panel === 'composio' ? 'Close' : composio.added ? 'Manage' : 'Set up',
                      aria: `${panel === 'composio' ? 'Close' : composio.added ? 'Manage' : 'Set up'} Composio`,
                      run: () => toggle('composio'),
                      opens: true,
                    }}
                    panel={
                      <>
                        <ul ref={composioRef} className="m-0 list-none p-0">
                          <ComposioTile
                            key={keyRequest ? 'key' : 'tile'}
                            entry={composio}
                            usedBy={behind?.used_by.map((b) => b.name) ?? []}
                            onAddLink={addComposioLink}
                            onChooseBots={() => void openApp(null)}
                            onChanged={() => void reload()}
                            phone={phone}
                            api={p.composioApi}
                            initialOpen={!composio.added ? 'add' : keyRequest ? 'replace' : undefined}
                          />
                        </ul>
                        {behind && composio.enabled && (
                          <p className={`${text} pt-2.5 flex flex-wrap items-center gap-x-1.5`} data-composio-check>
                            <span>{said.composio?.text ?? checkedText(behind.last_check, now) ?? 'Not checked yet.'}</span>
                            <button type="button" className={linkBtn} disabled={!!checking} onClick={() => void check('composio', behind, 'Composio')} aria-label={checking === 'composio' ? 'Checking Composio' : 'Check now: Composio'}>
                              {checking === 'composio' ? 'Checking…' : 'Check now'}
                            </button>
                          </p>
                        )}
                      </>
                    }
                  >
                    {composioText}
                  </OtherRow>
                )}

                <OtherRow id="vault" name="Where logins are kept">
                  {hosted ? 'Kept on kwant Cloud, unless a row says otherwise. Secrets never show here.' : 'In your own kwant on this computer, unless a row says otherwise. Secrets never show here.'}
                </OtherRow>
              </ul>
            </section>
          )}
        </div>
      </div>

      {serverSheet && (
        <ServerBotsSheet
          serverId={serverSheet.serverId}
          name={sheetName}
          kwants={p.kwants}
          mac={sheetShare && { approval: sheetShare.approval, save: (approval) => setShareApproval(serverSheet.serverId, approval), teams: quickTeams }}
          api={p.connectApi}
          phone={phone}
          onClose={() => setServerSheet(null)}
          onDone={(who) => {
            const name = sheetName;
            setServerSheet(null);
            void reload().then(() => {
              if (alive.current) say(who.length ? { text: `${name} is on for ${listNames(who)}.`, tone: 'ok' } : { text: `No bot has ${name} now.`, tone: 'info' });
            });
          }}
        />
      )}
      {sheet && composio && (
        <ConnectSheet
          app={sheet.app}
          composio={composio}
          kwants={p.kwants}
          kwantsFailed={p.kwantsFailed}
          spaceName={p.spaceName}
          spaceMode={p.spaceMode}
          api={p.connectApi}
          phone={phone}
          initial={sheet.initial}
          onClose={() => setSheet(null)}
          onDone={({ app, who }) => {
            setSheet(null);
            void doneNotice(app, who);
          }}
        />
      )}
      {unlocking && (
        <UnlockDialog
          status={vaultStore.status}
          onClose={() => setUnlocking(false)}
          onUnlocked={(s) => {
            vaultStore.set(s);
            void reload();
          }}
        />
      )}
    </main>
  );
};

const BackToMore: React.FC<{ onBack: () => void }> = ({ onBack }) => (
  <button type="button" onClick={onBack} aria-label="Back to More" className="grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus">
    <ChevronLeft size={22} aria-hidden="true" />
  </button>
);
