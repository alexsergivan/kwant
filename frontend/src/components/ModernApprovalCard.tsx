import React, { useId, useLayoutEffect, useRef, useState } from 'react';
import { ShieldAlert, Check, CheckCheck, X, MessageSquare, FileText, Clock, CreditCard, GraduationCap, ChevronDown, Lock } from 'lucide-react';
import { playSfx } from '../audio/chiptune';
import { formatArgs, parseMcpToolName } from '../mcp';
import { tierReason } from '../flightSchool';
import { toolAction, homeAction, homePhrase, type HomeAction } from '../toolLabel';
import { localClock, untilClock } from '../clock';
import { isPhoneLayout } from '../layout';
import { parseProdFloor, type BackupResult, type FloorBackup, type FloorResolveOpts } from '../dev/types';
import { ProdFloorCard } from './dev/ProdFloorCard';
import { DENY_REASON_MAX } from '../away';
import { leaveToIme } from '../ime';
import { plainPath } from '../paths';
import { appStep, type AppStep } from '../appSteps';
import { GRANT_KINDS, andList, grantParts, grantText, type GrantKind, type GrantPart } from '../alwaysAllowed';
import { GrantWords } from './GrantWords';

export interface PendingApproval {
  id: string;
  tool_name: string;
  details: Record<string, unknown>;
  /**
   * The bot's turn stopped waiting for this card (status `waiting`), but it's still open: Allow
   * starts the bot again to make that call, Deny closes it.
   */
  waiting?: boolean;
  /** When the bot asked (ISO time), for the card's header; left out when unknown. */
  asked_at?: string;
  /**
   * Lighter approvals part 3 (newer servers): until when a `waiting` card can still be answered. With it, the bot
   * carried on past the card, which shows as the compact "Waiting for your OK" row; without it, today's "Still open" card.
   */
  expires_at?: string;
}

/** Lighter approvals part 2: what an "Always allow" on this card saves for the bot in every chat and routine (`details.always_allow`, #1712). */
export interface CardGrant {
  kind: GrantKind;
  value: string;
  /** The server's words ("api.example.com in every chat"); the card says it in its own words from kind and value. */
  label: string;
}

/** The grant in words for the visible line, a long host or command cut in the middle: "going online to eu-west-3.stora…rts.example.com". */
export const shortGrantParts = (g: CardGrant, max = 32): GrantPart[] => grantParts(g.kind, g.value, g.label, max) ?? [];
export const shortGrantLabel = (g: CardGrant, max = 32): string => grantText(shortGrantParts(g, max));

/** team-always-allow: who an Always allow covers, in words: "every bot in song-studio" when the card is in a team's chat, else the bot. */
export const grantWho = (bot: string | null, team?: string | null, start = false): string =>
  team ? `${start ? 'Every' : 'every'} bot in ${team}` : bot ?? (start ? 'This bot' : 'this bot');

/** The visible line under a card with a grant (Mira, Dec 5), as plain text. */
export const alwaysAllowLine = (bot: string | null, g: CardGrant, team?: string | null) =>
  `Always allow: ${grantWho(bot, team, !team)} won’t ask again before ${shortGrantLabel(g)}.`;
/** The full sentence, on the button and the line's title. */
export const alwaysAllowTitle = (bot: string | null, g: CardGrant, team?: string | null) =>
  `${grantWho(bot, team, true)} won’t ask again before ${grantText(grantParts(g.kind, g.value, g.label))}, in any chat or routine.`;

/** Reads one grant object: #1712's `{kind, target, label}` (contract.md), or the earlier `{kind, value, label}`. Null when it can't be named. */
export function readGrant(g: unknown): CardGrant | null {
  if (!g || typeof g !== 'object' || Array.isArray(g)) return null;
  const { kind, target, value, label } = g as Record<string, unknown>;
  const raw = typeof target === 'string' && target.trim() ? target : value;
  if (!GRANT_KINDS.includes(kind as GrantKind) || typeof raw !== 'string' || !raw.trim()) return null;
  const v = raw.trim();
  return { kind: kind as GrantKind, value: v, label: typeof label === 'string' && label.trim() ? label.trim() : `${v} in every chat` };
}

/** team-always-allow: the team whose chat the card is in when its Always allow covers every bot in that team (`details.grant_team.name`). */
export function grantTeamOf(approval: PendingApproval): string | null {
  const t = approval.details?.grant_team as unknown;
  if (!t || typeof t !== 'object' || Array.isArray(t)) return null;
  const name = (t as Record<string, unknown>).name;
  return typeof name === 'string' && name.trim() ? name.trim() : null;
}

/** The card's grant: `details.grant` (contract.md, #1712) first, then `details.always_allow`; null when it has none (an older server, a floor, or a risk with no single key). */
export function grantOf(approval: PendingApproval): CardGrant | null {
  return readGrant(approval.details?.grant) ?? readGrant(approval.details?.always_allow);
}

interface ModernApprovalCardProps {
  approval: PendingApproval;
  /** `opts` only from the production-floor card: Allow without a backup (22f). */
  onResolve: (id: string, decision: 'allow_once' | 'always_allow' | 'deny', opts?: FloorResolveOpts) => void;
  /** While an answer is being sent. */
  disabled?: boolean;
  /** Forces the phone or desktop look (tests); by default it follows the window when the card appears. */
  phone?: boolean;
  /** Production floor (Dev mode): takes a backup; defaults to the space's backup route. */
  onBackup?: (spaceId: string) => Promise<BackupResult>;
  /** Floor card only (22f): saves the backup command / re-reads the backup state; tests and the rig fake them. */
  onSetCommand?: (spaceId: string, command: string) => Promise<void>;
  onLoadBackup?: (spaceId: string) => Promise<FloorBackup | null>;
  /** 29q: the Say why field stacks (field, then a full-width button) at every width, for a narrow column like the Inbox list. */
  stackWhy?: boolean;
}

/** Server/tool/arguments of an MCP approval, or null for other tools. */
const mcpView = (approval: PendingApproval) => {
  const d = approval.details ?? {};
  const fromName = parseMcpToolName(approval.tool_name);
  if (d.source !== 'mcp' && !fromName) return null;
  return {
    server: typeof d.server === 'string' ? d.server : fromName?.server ?? '',
    tool: typeof d.tool === 'string' ? d.tool : fromName?.tool ?? approval.tool_name,
    kwant: typeof d.kwant_name === 'string' ? d.kwant_name : null,
    args: formatArgs(d.arguments),
    raw: d.arguments,
  };
};

/** Arguments worth a line of their own on the card, in this order (0.6.13 spec C1). */
const KEY_FACTS = ['title', 'name', 'path', 'files', 'url', 'repo', 'command'];

/**
 * Up to two short "key: value" lines from a tool's arguments, so the card says what the call is
 * about without opening the details. Text, numbers, and an array of strings (joined); everything
 * else stays in the details.
 */
export function keyFacts(args: unknown, max = 2): Array<[string, string]> {
  if (!args || typeof args !== 'object' || Array.isArray(args)) return [];
  const a = args as Record<string, unknown>;
  const out: Array<[string, string]> = [];
  for (const k of KEY_FACTS) {
    const v = a[k];
    const text = typeof v === 'string' ? v.trim()
      : typeof v === 'number' ? String(v)
      : Array.isArray(v) ? v.filter((x) => typeof x === 'string').join(', ')
      : '';
    if (text) out.push([k, text]);
    if (out.length >= max) break;
  }
  return out;
}

/** Command and folder of a kwant shell command on this computer, or null for other tools. */
export const localShellView = (approval: PendingApproval) => {
  const d = approval.details ?? {};
  if (d.source !== 'local_shell') return null;
  const args = (d.arguments ?? {}) as Record<string, unknown>;
  return {
    command: typeof args.command === 'string' ? args.command : '',
    cwd: typeof args.cwd === 'string' && args.cwd ? args.cwd : null,
  };
};

const BUILTIN_SHELL = ['Bash', 'PowerShell'];
const BUILTIN_FILE = ['Write', 'Edit', 'MultiEdit', 'NotebookEdit'];
const s = (v: unknown) => (typeof v === 'string' && v ? v : null);

/** claude's tool that starts several helpers at once (app_actions.rs `HELPERS`). It asks every time: no Always on its card. */
const HELPERS = 'Workflow';
/** kwant's own words under what the bot asks (Mira, Dec 29): "can", as kwant doesn't know how many helpers start. */
export const HELPERS_NOTE = 'Each helper uses your Claude plan or credit, so this can use more of it than a normal reply.';
/**
 * The bot's script and what goes with it in the call. Null without a script, so the card shows the call as it came. A
 * file path or a saved name beside the script stays in view: one of them may be what runs.
 */
function helpersScript(args: Record<string, unknown>): { script: string; rest: string } | null {
  const { script, ...rest } = args;
  return typeof script === 'string' && script.trim() ? { script, rest: Object.keys(rest).length ? formatArgs(rest) : '' } : null;
}

/**
 * An approval known only by its tool and a one-line summary (a reload against a server that
 * doesn't send the details yet), or null.
 */
export const summaryView = (approval: PendingApproval) => {
  const d = approval.details ?? {};
  if (d.source !== 'summary') return null;
  const tool = s(d.tool) ?? approval.tool_name;
  return { tool, kwant: s(d.kwant_name), summary: s(d.summary), builtin: BUILTIN_SHELL.includes(tool) || BUILTIN_FILE.includes(tool) };
};

/**
 * A Claude CLI built-in tool (Bash, Write, Edit, ...) the bot asks to use: the command or file in
 * plain words, or null for other tools. Reads `details.arguments` (or `details.input`, the CLI's
 * own name for it) and works without `source` when the tool name is a known built-in.
 */
export const builtinView = (approval: PendingApproval) => {
  const d = approval.details ?? {};
  const tool = s(d.tool) ?? approval.tool_name;
  const known = BUILTIN_SHELL.includes(tool) || BUILTIN_FILE.includes(tool);
  if (d.source === 'summary' || (d.source !== 'claude_builtin' && !known)) return null;
  const raw = d.arguments ?? d.input;
  const args = (raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {}) as Record<string, unknown>;
  const base = { tool, kwant: s(d.kwant_name), cwd: s(d.cwd), outsideFolder: d.outside_folder === true };
  if (BUILTIN_SHELL.includes(tool)) {
    return { ...base, kind: 'shell' as const, command: s(args.command) ?? '', description: s(args.description), path: null, change: null };
  }
  if (BUILTIN_FILE.includes(tool)) {
    const path = s(args.file_path) ?? s(args.notebook_path) ?? s(args.path);
    const edits = Array.isArray(args.edits) ? args.edits.length : 0;
    const change =
      tool === 'Write'
        ? `Write ${typeof args.content === 'string' ? `${args.content.split('\n').length} lines` : 'the file'}`
        : tool === 'MultiEdit'
          ? `${edits} ${edits === 1 ? 'edit' : 'edits'}`
          : tool === 'NotebookEdit'
            ? 'Change a notebook cell'
            : 'Replace text';
    return { ...base, kind: 'file' as const, command: null, description: null, path, change };
  }
  if (tool === HELPERS) {
    // What they are for: the server reads it from the script and masks it (helpers_name.rs)
    return { ...base, kind: 'helpers' as const, command: null, description: null, path: null, change: null, purpose: s(d.helpers_for), script: helpersScript(args), args: formatArgs(args) };
  }
  return { ...base, kind: 'other' as const, command: null, description: null, path: null, change: null, args: formatArgs(args) };
};

/** An "Always allow" for one chat: its button, and the line above the buttons that says where, for what and until when. */
export interface ChatAlways {
  button: string;
  line: string;
}

/**
 * That "Always allow" on a card of one of Claude's own tools without a grant, or null for any other card. It covers far
 * more than the step on the card, so both say it: every command, every file, else every use of the tool. "Any file" only
 * when the server keeps one answer for all file tools and says so (`details.always_covers`): an older one keeps just the
 * tool on the card.
 */
export function chatAlways(approval: PendingApproval): ChatAlways | null {
  const summary = summaryView(approval);
  const view = localShellView(approval) || mcpView(approval) ? null : builtinView(approval);
  const tool = view?.tool ?? (summary?.builtin ? summary.tool : null);
  if (!tool) return null;
  const who = view?.kwant ?? summary?.kwant ?? 'this bot';
  const line = (before: string) => `Always allow: in this chat, ${who} won’t ask again before ${before}, until you take it back.`;
  if (BUILTIN_SHELL.includes(tool)) {
    return { button: 'Always allow any command', line: `${line('running any command')} Payments still ask.` };
  }
  if (BUILTIN_FILE.includes(tool) && approval.details?.always_covers === 'any_file') {
    return { button: 'Always allow any file', line: line('writing or editing any file') };
  }
  return { button: 'Always allow in this chat', line: line('using this tool') };
}

/**
 * Why the server's payment floor (src/mcp/payment_floor.rs) asked, or null for a card that isn't
 * a payment. A payment always asks, and allowing it covers that one call.
 */
export const paymentReason = (approval: PendingApproval) => {
  const why = approval.details?.payment_reason;
  if (typeof why !== 'string') return null;
  return why.trim().replace(/[.\s]+$/, '') || 'it looks like paying';
};

/**
 * 26h: whose credits a paid generation spends ("Black Forest Labs", "Picsart"), from the server's
 * `details.credits`, or null for any other card. The card never guesses a price.
 */
export const paymentCredits = (approval: PendingApproval) => {
  const who = approval.details?.credits;
  return typeof who === 'string' && who.trim() ? who.trim() : null;
};

/**
 * Who started a turn, as the card names it after "Started by": the server's raw label
 * (`details.started_by`) mapped to a name people know (Mira's table, #569). Internal names
 * nobody sees on screen become plain nouns; a label not listed shows its part before the first ":".
 */
const STARTED_BY_NAMES: Record<string, string> = {
  'Loose ends: prepare drafts and next steps': 'Loose ends',
  Watch: 'Watch',
  Verify: 'a task check',
  Audit: 'an audit',
  'Goal draft': 'a goal draft',
  'Skill Foundry': 'a skill draft',
  'Skill Foundry replay': 'a skill draft’s test run',
  'Idea jar': 'Idea jar',
  'Show it once': 'Show it once',
  'Dev mode card': 'Dev mode',
};

export const startedByName = (label: string) => {
  const raw = label.trim();
  return STARTED_BY_NAMES[raw] ?? (raw.split(':')[0].trim() || raw);
};

/**
 * Why a card asks although nobody typed a request: kwant started the turn on its own (the
 * server's `details.started_by`). A strict turn (`details.strict_ask`, a Skill Foundry draft)
 * asks even on Don’t ask, so it says so instead. Null on an ordinary turn's card.
 */
export const startedByNote = (approval: PendingApproval) => {
  const label = approval.details?.started_by;
  if (typeof label !== 'string' || !label.trim()) return null;
  const who = startedByName(label);
  return approval.details?.strict_ask === true
    ? `Started by ${who}, not by you. Skill drafts always ask, even on Don’t ask.`
    : `Started by ${who}, not by you, so each change asks first. Bots on Don’t ask (Settings › This space) run these without a card.`;
};

/** The line under a still-open card's heading. */
export const waitingNote = (bot: string | null) =>
  `${bot ?? 'The bot'} stopped waiting for an answer and nothing ran. Allow starts it again to make this call; Deny closes the card.`;

/**
 * approval-card-click-line: the button and page of a click with kwant's own browser (`kwnt_tools`
 * `browser_act`, action `click` / `click_text`), from the server's `details.click_label` and
 * `details.page` (#1522, both already masked and clipped to 60). Null without a label (an older
 * server, another action), so the card keeps "use the browser". The page is null when the payment
 * reason already names it (a checkout page), compared like the push: no case, no clipped "…".
 */
export function browserClick(approval: PendingApproval): { label: string; page: string | null } | null {
  const mcp = mcpView(approval);
  if (!mcp || mcp.server !== 'kwnt_tools' || mcp.tool.replace(/^mcp__kwnt_tools__/, '') !== 'browser_act') return null;
  const args = mcp.raw && typeof mcp.raw === 'object' && !Array.isArray(mcp.raw) ? (mcp.raw as Record<string, unknown>) : {};
  if (args.action !== 'click' && args.action !== 'click_text') return null;
  const d = approval.details ?? {};
  const label = typeof d.click_label === 'string' ? d.click_label.trim() : '';
  if (!label) return null;
  const page = typeof d.page === 'string' ? d.page.trim() : '';
  const why = typeof d.payment_reason === 'string' ? d.payment_reason.toLowerCase() : '';
  const said = !!page && !!why && why.includes(page.replace(/…+$/, '').toLowerCase());
  return { label, page: page && !said ? page : null };
}

/**
 * What the bot asks to do, in words, after "<Bot> wants to": "open a pull request on GitHub".
 * The card's sentence and the Inbox title both use it, so they always say the same thing.
 */
export function approvalAction(approval: PendingApproval): string {
  if (localShellView(approval)) return 'run a command on your computer';
  const click = browserClick(approval);
  if (click) return `click “${click.label}”${click.page ? ` on ${click.page}` : ''}`;
  const mcp = mcpView(approval);
  const builtin = mcp ? null : builtinView(approval);
  if (builtin?.kind === 'shell') return 'run a command';
  if (builtin?.kind === 'file') return `${builtin.tool === 'Write' ? 'write a file' : 'change a file'}${builtin.outsideFolder ? ' outside its own folder' : ''}`;
  if (builtin) return toolAction(builtin.tool);
  const summary = summaryView(approval);
  if (summary) return toolAction(summary.tool);
  const actions = appActions(approval);
  // Every one is named: a hidden one could be a send or a delete (Mira)
  if (actions.length) return `use ${actions.length > 3 ? `${actions.length} app actions: ` : ''}${andList(actions)}`;
  const step = hiddenStep(approval);
  if (step) return step.parts.map((p) => p.text).join('');
  const home = homeView(approval);
  if (home) return homePhrase(home, 'base');
  return mcp ? toolAction(mcp.tool, mcp.server || null) : toolAction(approval.tool_name);
}

/** The sentence, in parts, of a call that asks every time because the server can't name what it runs (appSteps.ts), or null for any other. */
function hiddenStep(approval: PendingApproval): AppStep | null {
  const why = asksEveryTime(approval);
  const mcp = why ? mcpView(approval) : null;
  return why && mcp && !appActions(approval).length ? appStep(mcp.server, mcp.tool, mcp.raw, why) : null;
}

/** Why a change to a bot's tool settings asks, in the server's words (src/mcp/tool_settings.rs), or null for any other card. */
export const settingsReason = (approval: PendingApproval) => {
  const why = approval.details?.settings_reason;
  return typeof why === 'string' && why.trim() ? why.trim() : null;
};

/** Why a PowerShell command asks each time, in the server's words (src/mcp/builtin_tools.rs), or null for any other card. */
export const powershellReason = (approval: PendingApproval) => {
  const why = approval.details?.powershell_reason;
  return typeof why === 'string' && why.trim() ? why.trim() : null;
};

/** A Home Assistant call in house words (26e), or null for any other tool. */
export function homeView(approval: PendingApproval): HomeAction | null {
  const mcp = mcpView(approval);
  if (!mcp) return null;
  const args = mcp.raw && typeof mcp.raw === 'object' && !Array.isArray(mcp.raw) ? (mcp.raw as Record<string, unknown>) : null;
  return homeAction(mcp.tool, args, approval.details?.home_always_ask === true);
}

/** The facts under a Home Assistant card: Area (when it isn't the target), light settings, and where. */
function homeFacts(raw: unknown): Array<[string, string]> {
  const a = raw && typeof raw === 'object' && !Array.isArray(raw) ? (raw as Record<string, unknown>) : {};
  const out: Array<[string, string]> = [];
  const area = typeof a.area === 'string' && a.area.trim() ? a.area.trim() : null;
  // The area is a fact unless it became the target itself (no name in the call).
  const named = typeof a.name === 'string' && a.name.trim() !== '';
  if (area && named) out.push(['Area', area]);
  if (typeof a.brightness === 'number' || (typeof a.brightness === 'string' && a.brightness)) out.push(['Brightness', `${a.brightness} %`]);
  if (typeof a.color === 'string' && a.color) out.push(['Colour', a.color]);
  out.push(['In', 'Home Assistant']);
  return out;
}

/**
 * Why a card for an app tool that runs other actions offers no "Always allow" (the server's `details.asks_every_time`,
 * app_actions.rs). `several_helpers` isn't here: that card says what each start uses instead (HELPERS_NOTE).
 */
const ASKS_EVERY_TIME: Record<string, string> = {
  any_code: 'This tool can run any code, so it asks every time. Always allow isn’t offered for it.',
  several_actions: 'Always allow isn’t offered here: it covers one action at a time, and this does several.',
  unclear: 'It isn’t clear exactly what this will do, so it asks every time. Check the details before you allow it.',
};
function asksEveryTime(approval: PendingApproval): string | null {
  const why = approval.details?.asks_every_time;
  return typeof why === 'string' && why ? why : null;
}
/** That sentence, or null when the card may offer Always allow. A reason this app doesn't know still hides the button. */
export function asksEveryTimeNote(approval: PendingApproval): string | null {
  const why = asksEveryTime(approval);
  return why ? ASKS_EVERY_TIME[why] ?? ASKS_EVERY_TIME.unclear : null;
}

/** The app actions a call runs, as the server names them (`details.app_actions`: "Gmail: fetch emails"); empty for any other call. */
export function appActions(approval: PendingApproval): string[] {
  const a = approval.details?.app_actions as unknown;
  return Array.isArray(a) ? a.filter((x): x is string => typeof x === 'string' && !!x.trim()).map((x) => x.trim()) : [];
}

/** The 26f note: these never get "Always allow". */
export const LOCK_NOTE = 'Locks, doors, garage doors, gates and alarms always ask. Always allow isn’t offered for them.';

/** The pre/JSON style inside a card: wraps between words, and only splits a word too long for the line. */
/** "Show details": closed on a phone, so Allow is on screen with the card's top; open on desktop. `tight`: in a low phone window its
 *  44 px reach into the free room above and below, and only its words take a row. The row itself takes no presses there: it lies over the
 *  box's lower edge from side to side, and a finger there must still scroll the command. `shortRow`: AlwaysShort comes next, 4 px below, not the buttons. */
const ApprovalDetails: React.FC<{ phone?: boolean; tight?: boolean; shortRow?: boolean; children: React.ReactNode }> = ({ phone, tight = false, shortRow = false, children }) => {
  const [open, setOpen] = useState(() => !(phone ?? isPhoneLayout()));
  const id = useId();
  return (
    <div className={`mt-1.5${tight ? ` low-phone:pointer-events-none low-phone:-mt-1.5${open ? '' : ` low-phone:-mb-1.5${shortRow ? ' low-roomy:-mb-1' : ''}`}` : ''}`}>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen((o) => !o)}
        data-approval-details-toggle=""
        className={`-ml-2 inline-flex items-center gap-1 min-h-[44px] sm:min-h-[32px] px-2 rounded-lg text-ui text-muted hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent-ink${tight ? ' low-phone:pointer-events-auto low-phone:focus-visible:[outline-offset:-6px]' : ''}`}
      >
        {open ? 'Hide details' : 'Show details'}
        <ChevronDown size={14} aria-hidden="true" className={`transition-transform motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} />
      </button>
      {open && (
        <div id={id} className={`mt-1 space-y-1.5${tight ? ' low-phone:pointer-events-auto' : ''}`} data-approval-details="">
          {children}
        </div>
      )}
    </div>
  );
};

/** A text with one row or more between the command and the buttons: the card knows how high it is (--rows), so that the box of a long
 *  command gives way to just its rows (kw-above-details, modern.css). A card has one of them at most. */
const useRows = () => {
  const ref = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    const text = ref.current, card = text?.closest<HTMLElement>('[data-approval-card]');
    if (!text || !card) return;
    const fit = () => card.style.setProperty('--rows', `${text.offsetHeight}px`);
    fit();
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
    ro?.observe(text);
    return () => ro?.disconnect();
  }, []);
  return ref;
};
const RedReason: React.FC<{ children: React.ReactNode }> = ({ children }) => <p ref={useRows()} className="text-bad break-words">{children}</p>;

/** The card's secondary button (Deny, Always allow, Deny and tell). */
const SECONDARY =
  'inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[36px] px-3 rounded-lg border border-zinc-700 bg-overlay text-ui font-medium text-sky-100 hover:bg-zinc-800 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink disabled:opacity-50 disabled:cursor-not-allowed';

/** 29r: Deny and Always in their row: equal halves on a phone (basis 0, never narrower than the label); from sm their own width, filling the line only if the row wraps (the narrow Inbox list). */
const ROW_FIT = 'flex-1 basis-0 sm:flex-auto';

/**
 * 29p "Say why": a quiet button in the action row that opens a field under it (a box that grows to 4 lines on a phone), with "Deny and tell
 * <bot>". Its own component so the card itself keeps no state. Fragment children of the action row: the form
 * takes a whole line of its own (basis-full) on a wide screen and comes last on a phone.
 */
const SayWhy: React.FC<{ botName: string | null; disabled: boolean; stack?: boolean; beside?: boolean; onDeny: (reason: string) => void }> = ({ botName, disabled, stack = false, beside = false, onDeny }) => {
  // null while closed, else the reason typed so far.
  const [why, setWhy] = useState<string | null>(null);
  const id = useId();
  const ref = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const tellWho = botName ?? 'the bot';
  // phone-day-minors: the box grows with what she types (CSS max-height caps it: 4 lines on a phone or in a stacked
  // card, 2 in the desktop row), then scrolls, so the whole reason stays in view with the keyboard up.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = 'auto';
    if (el.scrollHeight > 0) el.style.height = `${el.scrollHeight + el.offsetHeight - el.clientHeight}px`;
  }, [why]);
  return (
    <>
      <button
        ref={ref}
        type="button"
        disabled={disabled}
        aria-expanded={why !== null}
        aria-controls={id}
        onClick={() => setWhy((w) => (w === null ? '' : null))}
        data-approval-say-why=""
        className={`self-start sm:self-auto sm:mr-auto -ml-2 sm:ml-0 ${beside ? 'low-phone:ml-0' : 'low-phone:-mt-2'} inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-[32px] px-2 rounded-lg text-ui ${why === null ? 'text-muted' : 'text-zinc-100'} hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent-ink disabled:opacity-50 disabled:cursor-not-allowed`}
      >
        <MessageSquare size={14} aria-hidden="true" />
        <span>Say why</span>
      </button>
      {why !== null && (
        <form
          id={id}
          data-approval-why=""
          className={`${beside ? 'low-phone:basis-full ' : ''}sm:basis-full flex flex-col gap-2 ${stack ? '' : 'sm:flex-row sm:items-center'}`}
          onSubmit={(e) => {
            e.preventDefault();
            onDeny(why);
          }}
        >
          <textarea
            ref={box}
            rows={1}
            autoFocus
            value={why}
            maxLength={DENY_REASON_MAX}
            disabled={disabled}
            onChange={(e) => setWhy(e.target.value.slice(0, DENY_REASON_MAX))}
            onKeyDown={(e) => {
              if (leaveToIme(e)) return;
              if (e.key === 'Enter' && !e.shiftKey) {
                // Enter sends, as the one-line field did; Shift+Enter adds a line.
                e.preventDefault();
                if (!disabled) e.currentTarget.form?.requestSubmit();
                return;
              }
              if (e.key !== 'Escape') return;
              e.preventDefault();
              e.stopPropagation();
              setWhy(null);
              ref.current?.focus();
            }}
            aria-label={`Tell ${tellWho} why you’re denying this`}
            placeholder="What should it do instead?"
            enterKeyHint="send"
            autoComplete="off"
            data-approval-why-text=""
            className={`block resize-none overflow-y-auto min-w-0 w-full ${stack ? 'sm:max-h-[96px]' : 'sm:flex-1 sm:max-h-[56px]'} min-h-[44px] max-h-[116px] sm:min-h-[36px] px-3 py-[9px] sm:py-[7px] leading-6 sm:leading-5 rounded-lg border border-zinc-700 bg-zinc-950/70 text-body sm:text-ui text-ink placeholder:text-muted focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink disabled:opacity-50`}
          />
          <button type="submit" disabled={disabled} data-approval-deny-why="" className={`${SECONDARY} w-full ${stack ? '' : 'sm:w-auto sm:max-w-[50%]'} min-w-0`}>
            <X size={14} aria-hidden="true" className="shrink-0" />
            <span className="min-w-0 break-words [overflow-wrap:anywhere] text-left">Deny and tell {tellWho}</span>
          </button>
        </form>
      )}
    </>
  );
};

/** 33a: a folder in plain words (~/… under a home); hover gives the exact folder. */
const Folder: React.FC<{ path: string; className?: string }> = ({ path, className = '' }) => (
  <span className={`font-mono text-zinc-200 ${className}`.trim()} title={path}>{plainPath(path)}</span>
);

/**
 * a-short-line-in-low-wide-windows: one row instead of the two or three that say what "Always allow" covers, only in a low
 * window with room beside (a phone on its side, a laptop at 200%). For the eye alone: a screen reader has the long line. A
 * long command or name is cut, never how long it lasts. "In this chat" is never cut: in the Inbox on a laptop the card is only
 * 281 px wide, and there it takes a second row. The card pays for its 20 px with less room around the buttons
 * (LOW_WIDE_CARD, LOW_WIDE_ACTIONS), so the command stands exactly as high as without it.
 * a-command-is-readable-at-460-too: on a phone with its keyboard open too, from 460 px of height, where there is a row to spare.
 * What a permission is for must be readable there (Mira): "until you take it back." takes a second row when it doesn't fit beside
 * it, and the command's box gives that row (kw-names-grant, modern.css). Only a name longer than a whole row is cut.
 */
const AlwaysShort: React.FC<{ grant: CardGrant | null }> = ({ grant }) => (
  <p
    ref={useRows()}
    aria-hidden="true"
    className={`hidden mt-1 text-meta leading-4 text-zinc-400 ${grant ? 'low-wide:flex low-roomy:flex whitespace-pre low-roomy:whitespace-nowrap low-roomy:flex-wrap low-roomy:gap-x-1' : 'low-wide:block low-roomy:block text-balance'}`}
    data-approval-always-short=""
  >
    {grant ? (
      <>
        <span className="min-w-0 truncate">Always allow: <GrantWords parts={shortGrantParts(grant)} end="," /></span>
        <span className="shrink-0"> until you take it back.</span>
      </>
    ) : 'Always allow: in this chat, until you take it back.'}
  </p>
);

const LOW_WIDE_CARD = ' low-wide:mb-1 low-wide:!pb-2';
const LOW_WIDE_ACTIONS = ' low-wide:mt-2';

/**
 * a-command-is-readable-above-the-keyboard: a small phone with its keyboard open leaves about 180 px between the chat's header
 * and its box, and the card's lower end is what shows there. So what stands around and under the command gets tighter, and
 * nothing goes away: under the card (ChatView takes 12 px off the gap above its box as well), around the buttons, and "Say why" moves up into the empty part of its own 44 px.
 * Under 344 px of width the card's sides give 8 px too, so that Deny and "Always allow any command" share their row.
 */
const LOW_PHONE_CARD = ' low-phone:mb-0 low-phone:pb-1 low-narrow:px-2';
const LOW_PHONE_ACTIONS = ' low-phone:mt-1.5';
/**
 * a-payment-card-is-readable-too: a payment has no "Always allow", so on a phone with its keyboard open "Say why" stands beside
 * Deny instead of under it, and "Show details" moves up into the empty part of its own 44 px. With the note's grey line left to a
 * screen reader ("Allow once" says it too), what is paid and the whole red reason are in view above the buttons.
 */
const LOW_PHONE_PAY_ACTIONS = ' low-phone:flex-row low-phone:flex-wrap';
/** A long command scrolls in its box. kw-more-below (modern.css) makes the box as high as the chat has room for, and marks its lower end for as long as there is more. */
const LOW_PHONE_COMMAND = ' kw-more-below low-phone:py-1';

const PRE = 'font-mono text-meta leading-[18px] whitespace-pre-wrap break-words [overflow-wrap:anywhere] max-h-[240px] overflow-y-auto rounded-md border border-zinc-800 bg-zinc-950/70 p-2';

export const ModernApprovalCard: React.FC<ModernApprovalCardProps> = ({
  approval,
  onResolve,
  disabled = false,
  phone,
  onBackup,
  onSetCommand,
  onLoadBackup,
  stackWhy = false,
}) => {
  // Dev mode's production floor has its own card: blast radius, backup row, and (0.12.14) Always allow for that bot,
  // space and kind when the server offers it.
  const floor = parseProdFloor(approval.details);
  if (floor) {
    const shellCmd = localShellView(approval) ?? builtinView(approval);
    const kwant = approval.details?.kwant_name;
    return (
      <ProdFloorCard
        id={approval.id}
        floor={floor}
        bot={typeof kwant === 'string' && kwant ? kwant : null}
        command={shellCmd?.command ?? ''}
        cwd={shellCmd?.cwd ?? null}
        disabled={disabled}
        always={grantOf(approval)?.kind === 'prod_floor'}
        team={grantTeamOf(approval)}
        onBackup={onBackup}
        onSetCommand={onSetCommand}
        onLoadBackup={onLoadBackup}
        onResolve={(id, decision, opts) => {
          if (disabled) return;
          playSfx('click');
          onResolve(id, decision, opts);
        }}
      />
    );
  }
  const handleDecision = (decision: 'allow_once' | 'always_allow' | 'deny') => {
    if (disabled) return;
    playSfx('click');
    onResolve(approval.id, decision);
  };
  // 29p: Deny with the person's words, so the bot hears why at once. An empty field is a plain Deny.
  const denyWithReason = (text: string) => {
    if (disabled) return;
    playSfx('click');
    const reason = text.trim();
    onResolve(approval.id, 'deny', reason ? { reason } : undefined);
  };
  const mcp = mcpView(approval);
  const shell = localShellView(approval);
  const builtin = shell || mcp ? null : builtinView(approval);
  const summary = summaryView(approval);
  const name = builtin?.kwant ?? summary?.kwant;
  const waiting = approval.waiting === true;
  const botName = name ?? mcp?.kwant ?? s(approval.details?.kwant_name);
  const payment = paymentReason(approval);
  const credits = payment ? paymentCredits(approval) : null;
  // A change to a bot's tool settings: allowing covers this one call. Its note says "even with approvals off" too, so
  // it stands alone where the Flight School one would show as well (Mira, Dec 29).
  const settings = settingsReason(approval);
  // So does a PowerShell command. One that also changes tool settings shows that reason, the one about this call.
  const powershell = powershellReason(approval);
  const everyCall = settings ?? powershell;
  const tier = payment || everyCall ? null : tierReason(approval.details);
  const startedBy = payment || tier ? null : startedByNote(approval);
  const time = localClock(approval.asked_at);
  // A session allow doesn't count in a turn kwant started on its own (the server asks again),
  // so those cards don't offer one.
  const alwaysAsk = approval.details?.always_ask === true;
  // 26f: a lock, door, garage door, gate or alarm call always asks; its own field, not `always_ask`.
  const homeAlwaysAsk = approval.details?.home_always_ask === true;
  // Lighter approvals part 2: a card that names its risk saves "Always allow" for this bot in every chat, a command
  // on your computer too (the server keeps it now); without a grant, today's rules.
  const grant = grantOf(approval);
  const grantTeam = grant ? grantTeamOf(approval) : null;
  const everyTimeNote = asksEveryTimeNote(approval);
  const helpers = builtin?.kind === 'helpers' || summary?.tool === HELPERS;
  const mayAlways = !waiting && !payment && !alwaysAsk && !homeAlwaysAsk && !everyCall && !helpers;
  const offerAlways = (!shell || !!grant) && mayAlways && !everyTimeNote;
  const inChat = offerAlways && !grant ? chatAlways(approval) : null;
  // The Inbox column (stackWhy) is too narrow for a grant's short row ("git p…"): there its own line stays, as in any window.
  const shortLine = offerAlways && !!(grant ? !stackWhy : inChat);
  // 29p: a `waiting` card's turn has stopped, so nobody would hear the reason; plain Deny only there.
  const offerWhy = !waiting;

  const bot = botName ? <strong className="font-semibold text-zinc-50">{botName}</strong> : 'A bot';
  // "<Bot> wants to open a pull request on <Server>", the server in bold.
  const action = approvalAction(approval);
  const home = mcp && !summary ? homeView(approval) : null;
  // A browser click bolds the page it appended, never an " on " inside the button's label ("Turn on alerts").
  const click = home ? null : browserClick(approval);
  // Home Assistant: bold the device, never the "on" of "turn on" (design §3.3).
  // A call that hides its steps comes in parts: the bot's own words in it are never searched, so never bold.
  const step = mcp && !summary && !click ? hiddenStep(approval) : null;
  const on = mcp && !summary && !home && !click && !step && !appActions(approval).length ? / on (.+)$/.exec(action) : null;
  // 26f marks lock/door/alarm calls with `home_always_ask` (`always_ask` stays the started-by turn's
  // field). Only a Home Assistant card gets the lock note, as a second guard.
  const lockNote = !!home && homeAlwaysAsk;
  const what: React.ReactNode = step ? (
    step.parts.map((p, i) => (p.service ? <strong key={i} className="font-semibold text-zinc-50">{p.text}</strong> : <React.Fragment key={i}>{p.text}</React.Fragment>))
  ) : home?.target ? (
    <>
      {home.base} <strong className="font-semibold text-zinc-50">{home.target}</strong>
      {home.rest ? ` ${home.rest}` : ''}
    </>
  ) : click?.page ? (
    <>
      {action.slice(0, action.length - click.page.length - 4)} on <strong className="font-semibold text-zinc-50">{click.page}</strong>
    </>
  ) : click ? action : on ? <>{action.slice(0, on.index)} on <strong className="font-semibold text-zinc-50">{on[1]}</strong></> : action;

  const isCommand = !!shell || builtin?.kind === 'shell';
  // What the details disclosure holds: the raw call, for the person who wants to check it.
  const details: React.ReactNode = shell ? (
    shell.cwd ? (
      <p className="text-meta leading-[18px] text-muted break-words [overflow-wrap:anywhere]">
        In folder: <Folder path={shell.cwd} />
      </p>
    ) : null
  ) : summary ? (
    summary.summary ? <p className="text-meta leading-[18px] text-zinc-300 break-words">{summary.summary}</p> : null
  ) : builtin?.kind === 'shell' ? (
    builtin.cwd ? (
      <p className="text-meta leading-[18px] text-muted break-words [overflow-wrap:anywhere]">
        In folder: <Folder path={builtin.cwd} />
      </p>
    ) : null
  ) : builtin?.kind === 'file' ? (
    <p className="text-meta leading-[18px] text-zinc-300 break-words">
      {builtin.change}
      {builtin.cwd && (
        <>
          {' · '}
          <span className="text-muted">Its folder:</span> <Folder path={builtin.cwd} className="[overflow-wrap:anywhere]" />
        </>
      )}
    </p>
  ) : builtin?.kind === 'helpers' && builtin.script ? (
    <>
      <pre className={`${PRE} text-zinc-300`}>{builtin.script.script}</pre>
      {builtin.script.rest && <pre className={`${PRE} text-zinc-300`}>{builtin.script.rest}</pre>}
    </>
  ) : builtin ? (
    'args' in builtin && builtin.args ? <pre className={`${PRE} text-zinc-300`}>{builtin.args}</pre> : <p className="text-meta text-zinc-500">No arguments.</p>
  ) : mcp ? (
    <>
      <p className="font-mono text-meta leading-[18px] text-zinc-500 break-words [overflow-wrap:anywhere]">
        {mcp.server} · {mcp.tool}
      </p>
      {mcp.args ? <pre className={`${PRE} text-zinc-300`}>{mcp.args}</pre> : <p className="text-meta text-zinc-500">No arguments.</p>}
    </>
  ) : (
    <>
      <p className="font-mono text-meta leading-[18px] text-zinc-500 break-words [overflow-wrap:anywhere]">{approval.tool_name}</p>
      <pre className={`${PRE} text-zinc-300`}>{formatArgs(approval.details) || '{}'}</pre>
    </>
  );

  // Where a request through Composio goes: on both cards without opening anything, never clamped (appSteps.ts cuts it).
  const address = step?.address ? (
    <dl className="mt-2" data-approval-address="">
      <div className="flex gap-2 text-ui leading-5 min-w-0">
        <dt className="shrink-0 text-muted">address</dt>
        <dd className="min-w-0 text-ink break-words [overflow-wrap:anywhere]">
          {/* Breaks after a slash where it can, so an id stays whole */}
          {step.address.split(/(\/+)/).map((x, i) => <React.Fragment key={i}>{x}{i > 1 && i % 2 === 1 && <wbr />}</React.Fragment>)}
        </dd>
      </div>
    </dl>
  ) : null;

  // Lighter approvals part 3: the bot carried on without this step and the card stays answerable until expires_at.
  if (waiting && approval.expires_at) {
    const until = untilClock(approval.expires_at);
    const command = shell ? shell.command : builtin?.kind === 'shell' ? builtin.command : '';
    return (
      <div
        data-approval-card={approval.id}
        data-approval-waiting-row=""
        role="group"
        aria-labelledby={`apc-${approval.id}-h apc-${approval.id}-s`}
        tabIndex={-1}
        className="kw-focus my-3 max-w-2xl rounded-xl border border-sky-500/30 bg-sky-950/20 p-3 text-zinc-100"
      >
        <div className="flex items-start gap-2.5">
          <span className="mt-0.5 shrink-0 inline-flex h-7 w-7 items-center justify-center rounded-full bg-sky-500/15 text-sky-300" aria-hidden="true">
            <Clock size={15} />
          </span>
          <div className="min-w-0 flex-1">
            <div className="flex items-baseline gap-2">
              <h3 id={`apc-${approval.id}-h`} className="min-w-0 flex-1 text-ui font-semibold text-zinc-50">
                Waiting for your OK
              </h3>
              {time && (
                <time dateTime={approval.asked_at} className="shrink-0 text-meta text-muted tabular-nums">
                  {time}
                </time>
              )}
            </div>
            <p id={`apc-${approval.id}-s`} className="mt-0.5 text-ui leading-5 text-zinc-200 break-words" data-approval-summary="">
              {bot} wants to {what}
            </p>
            {address}
            {/* Allow starts them at once, and this card may be the only one somebody sees: the cost and what they are for (Mira) */}
            {helpers && <p className="mt-1 text-meta leading-[18px] text-zinc-400 break-words" data-approval-helpers="">{HELPERS_NOTE}</p>}
            {builtin?.kind === 'helpers' && builtin.purpose && (
              <dl className="mt-1" data-approval-facts="">
                <div className="flex gap-2 text-meta leading-[18px] min-w-0">
                  <dt className="shrink-0 text-muted">For</dt>
                  <dd className="min-w-0 text-ink break-words [overflow-wrap:anywhere] line-clamp-2" title={builtin.purpose}>
                    {builtin.purpose}
                  </dd>
                </div>
              </dl>
            )}
            {command && (
              <p className="mt-1.5 rounded-md bg-ink/[.04] px-2 py-1 font-mono text-meta leading-[18px] text-zinc-300 truncate" title={command} data-approval-waiting-command="">
                {command}
              </p>
            )}
            <p className="mt-1 text-meta leading-[18px] text-zinc-400">
              {botName ?? 'The bot'} carried on without this step.{until ? ` You can answer until ${until}.` : ''} Allow runs it now.
            </p>
            {/* A step the server can't vouch for: the call itself, closed at every width (Mira) */}
            {everyTimeNote && details && <ApprovalDetails phone>{details}</ApprovalDetails>}
          </div>
        </div>
        <div className="mt-2.5 flex gap-2 sm:justify-end">
          <button type="button" disabled={disabled} onClick={() => handleDecision('deny')} aria-label="Skip this step" className={`${SECONDARY} flex-1 sm:flex-none`}>
            <X size={14} aria-hidden="true" />
            <span className="whitespace-nowrap">Skip</span>
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={() => handleDecision('allow_once')}
            data-approval-allow=""
            className="flex-1 sm:flex-none inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[36px] px-4 rounded-lg bg-ok-soft hover:bg-ok/25 text-ui font-semibold text-ok transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink disabled:opacity-50 disabled:cursor-not-allowed"
          >
            <Check size={15} aria-hidden="true" />
            <span className="whitespace-nowrap">Allow</span>
          </button>
        </div>
      </div>
    );
  }

  const facts: Array<[string, string]> = home
    ? homeFacts(mcp?.raw)
    : mcp
    ? keyFacts(mcp.raw).filter(([k]) => !(k === 'name' && step?.name))
    : builtin?.kind === 'file' && builtin.path
      ? [['path', builtin.path]]
      : builtin?.kind === 'helpers'
      ? builtin.purpose ? [['For', builtin.purpose]] : []
      : builtin && 'args' in builtin
        ? keyFacts((approval.details?.arguments ?? approval.details?.input) as unknown)
        : [];


  return (
    // 30a: the landing place for "Go to the approval" from the keyboard: focusable only from script (no tab stop),
    // named by its own heading and ask, so a screen reader reads the ask and the next Tab reaches Deny / Allow.
    <div
      data-approval-card={approval.id}
      role="group"
      aria-labelledby={`apc-${approval.id}-h apc-${approval.id}-s`}
      tabIndex={-1}
      className={`kw-focus my-3 border rounded-xl p-3 sm:p-4 text-zinc-100 max-w-2xl shadow-lg backdrop-blur-sm ${
        waiting ? 'border-sky-500/30 bg-sky-950/20' : 'border-warn/30 bg-warn-soft/20'
      }${LOW_PHONE_CARD}${shortLine ? LOW_WIDE_CARD : ''}`}
    >
      <div className="flex items-center gap-2.5" data-approval-header="">
        <span
          className={`shrink-0 inline-flex h-7 w-7 items-center justify-center rounded-full ${waiting ? 'bg-sky-500/15 text-sky-300' : 'bg-warn/15 text-warn'}`}
          aria-hidden="true"
        >
          {waiting ? <Clock size={16} /> : <ShieldAlert size={16} />}
        </span>
        <h3 id={`apc-${approval.id}-h`} className="min-w-0 flex-1 text-body leading-5 font-semibold text-zinc-50">{waiting ? 'Still open: you can still allow' : 'Approval needed'}</h3>
        {time && (
          <time dateTime={approval.asked_at} className="shrink-0 text-meta leading-4 text-muted tabular-nums">
            {time}
          </time>
        )}
      </div>
      {waiting && <p className="mt-1.5 text-meta leading-[18px] text-zinc-400">{waitingNote(botName)}</p>}

      <p id={`apc-${approval.id}-s`} className="mt-2.5 text-body leading-6 text-zinc-200 break-words" data-approval-summary="">
        {bot} wants to {what}
      </p>
      {helpers && <p className="mt-1 text-ui leading-5 text-zinc-400 break-words" data-approval-helpers="">{HELPERS_NOTE}</p>}
      {startedBy && (
        <p role="note" data-started-by className="mt-1 text-meta leading-[18px] text-zinc-400 break-words">
          {startedBy}
        </p>
      )}

      {isCommand && (
        <>
          {builtin?.kind === 'shell' && builtin.description && <p className="mt-1 text-ui leading-5 text-zinc-400 break-words">{builtin.description}</p>}
          <pre className={`${PRE}${LOW_PHONE_COMMAND}${shortLine && grant ? ' kw-names-grant' : ''}${payment ? ' kw-names-payment' : ''}${details ? ' kw-above-details' : ''} mt-2 text-zinc-100`} aria-label="Command">
            {(shell ? shell.command : builtin?.command) || '(empty command)'}
          </pre>
        </>
      )}

      {address}
      {facts.length > 0 && (
        <dl className="mt-2 space-y-1" data-approval-facts="">
          {facts.map(([k, v]) => (
            <div key={k} className="flex gap-2 text-ui leading-5 min-w-0">
              <dt className="shrink-0 text-muted">
                {builtin?.kind === 'file' && <FileText size={12} className="inline mr-1 -mt-0.5" aria-hidden="true" />}
                {k}
              </dt>
              <dd className="min-w-0 text-ink break-words [overflow-wrap:anywhere] line-clamp-2" title={v}>
                {v}
              </dd>
            </div>
          ))}
        </dl>
      )}

      {lockNote && (
        <p role="note" data-lock-note className="flex items-start gap-1.5 mt-2 text-meta leading-[18px] text-warn break-words">
          <Lock size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
          {LOCK_NOTE}
        </p>
      )}

      {everyCall && (
        <p role="note" data-settings-note={settings ? true : undefined} data-powershell-note={settings ? undefined : true} className={`flex items-start gap-1.5 mt-2 text-meta leading-[18px] break-words ${settings ? 'text-warn' : 'text-muted'}`}>
          <Lock size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
          <span className="min-w-0">{everyCall}</span>
        </p>
      )}

      {payment && (
        <div role="note" className={`flex items-start gap-2 mt-2.5 rounded-lg border border-bad/30 bg-bad-soft/30 px-3 py-2 text-ui leading-5 ${details ? 'low-phone:mt-[3px]' : 'low-phone:mt-1.5'} low-phone:px-2 low-phone:py-1`} data-approval-payment="">
          <CreditCard size={14} className="mt-0.5 shrink-0 text-bad low-phone:hidden" aria-hidden="true" />
          <div className="min-w-0 space-y-0.5">
            {credits ? (
              <>
                <p className="text-bad break-words" data-credits>
                  <span className="font-semibold">This uses your {credits} credits.</span>
                </p>
                <p className="text-meta leading-[18px] text-zinc-400 low-phone:sr-only">Anything that spends credits asks you first, even with approvals off. Allowing covers just this one.</p>
              </>
            ) : (
              <>
                <RedReason>
                  <span className="font-semibold">This looks like a payment:</span> {payment}.
                </RedReason>
                <p className="text-meta leading-[18px] text-zinc-400 low-phone:sr-only">Payments always ask you, even with approvals off. Allowing covers this one payment.</p>
              </>
            )}
          </div>
        </div>
      )}

      {tier && (
        <div role="note" data-tier-reason className="flex items-start gap-2 mt-2.5 rounded-lg border border-sky-500/30 bg-sky-950/30 px-3 py-2 text-ui leading-5">
          <GraduationCap size={14} className="mt-0.5 shrink-0 text-sky-300" aria-hidden="true" />
          <div className="min-w-0 space-y-0.5">
            <p className="text-sky-100 break-words">
              <span className="font-semibold">Flight School:</span> {tier}.
            </p>
            <p className="text-meta leading-[18px] text-zinc-400">This bot’s tier asks you here, even with approvals off.</p>
          </div>
        </div>
      )}

      {/* A script is long and says little to most people: closed on a wide screen too (Mira) */}
      {details && <ApprovalDetails phone={helpers || phone} tight={!!payment || isCommand} shortRow={shortLine}>{details}</ApprovalDetails>}

      {/* Lighter approvals part 2: what Always allow covers, said out loud (a phone has no hover for the title). */}
      {offerAlways && grant && (
        <p
          className={`mt-2 text-meta leading-[18px] text-zinc-400 break-words ${stackWhy ? 'line-clamp-6' : 'line-clamp-3 sm:line-clamp-2'}${shortLine ? ' low:sr-only' : ''}`}
          title={alwaysAllowTitle(botName, grant, grantTeam)}
          data-approval-always-line=""
        >
          Always allow: {grantWho(botName, grantTeam, !grantTeam)} won’t ask again before <GrantWords parts={shortGrantParts(grant)} end="." />
        </p>
      )}

      {/* The widest one there is. Never clamped: how long it lasts and what still asks come last. In a low window
          (`low`, tailwind.config.js) either line would push the command out of view: only a screen reader and the button's title
          have it there, and AlwaysShort stands in for it where there is a row to spare. */}
      {inChat && (
        <p className="mt-2 text-meta leading-[18px] text-zinc-400 break-words [overflow-wrap:anywhere] low:sr-only" data-approval-always-line="">
          {inChat.line}
        </p>
      )}

      {shortLine && <AlwaysShort grant={grant} />}

      {mayAlways && everyTimeNote && (
        <p className="mt-2 text-meta leading-[18px] text-zinc-400 break-words" data-approval-asks-every-time="">
          {everyTimeNote}
        </p>
      )}

      {/* Allow on a row of its own, first; Deny and Always allow share the row under it. On a wider
          screen they sit in one row, right-aligned, with Allow last. Local shell approvals are never
          remembered, a late answer only lets that one call run, and a payment or a turn kwant
          started on its own always asks again, so none of them gets an "always". */}
      <div data-approval-actions className={`mt-3 flex flex-col gap-2 sm:flex-row-reverse sm:flex-wrap sm:items-center sm:justify-start${LOW_PHONE_ACTIONS}${shortLine ? LOW_WIDE_ACTIONS : ''}${payment ? LOW_PHONE_PAY_ACTIONS : ''}`}>
        <button
          type="button"
          disabled={disabled}
          onClick={() => handleDecision('allow_once')}
          data-approval-allow=""
          className="w-full sm:w-auto inline-flex items-center justify-center gap-1.5 min-h-[48px] max-sm:!min-h-[48px] sm:min-h-[36px] px-4 rounded-lg bg-ok-soft hover:bg-ok/25 text-body sm:text-ui font-semibold text-ok shadow-sm transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink disabled:opacity-50 disabled:cursor-not-allowed"
        >
          <Check size={16} aria-hidden="true" />
          <span>{waiting ? 'Allow and continue' : 'Allow once'}</span>
        </button>
        {/* 29r: labels never break. On a phone the two share the row in equal halves while both labels fit and
            the second drops to its own full-width line when they don't (320 px, Away and the Inbox, "Always allow
            any command"); no measuring, the wrap does it. From sm up both keep their own width, as before, and a wrapped one fills its line.
            In a low window (a phone's keyboard is open) the lower of the two lines is the one in view: there that is Deny. */}
        <div data-approval-deny-row="" className={`flex flex-wrap gap-2 low:flex-wrap-reverse${payment ? ' low-phone:flex-1' : ''}`}>
          <button type="button" disabled={disabled} onClick={() => handleDecision('deny')} className={`${SECONDARY} ${ROW_FIT} low-phone:!px-2 low-narrow:!px-1.5`}>
            <X size={14} aria-hidden="true" className="low-phone:hidden" />
            <span className="whitespace-nowrap">Deny</span>
          </button>
          {offerAlways && (
            <button
              type="button"
              disabled={disabled}
              onClick={() => handleDecision('always_allow')}
              title={
                grant
                  ? alwaysAllowTitle(botName, grant, grantTeam)
                  : inChat ? inChat.line : mcp ? `Allow ${appActions(approval)[0] ?? 'this tool'} for this bot in this conversation, also after kwant restarts` : undefined
              }
              data-approval-always-bot={grant ? '' : undefined}
              // WCAG 2.5.3 (Rigel, Dec 16): the accessible name starts with the visible label, so a voice user saying
              // "Always allow for the team" hits it; the team's name follows.
              aria-label={grant ? (grantTeam ? `Always allow for the team (every bot in ${grantTeam})` : `Always allow for ${grantWho(botName, grantTeam)}`) : undefined}
              // B1: a long bot name ("Find SEO Growth Opportunities") must not push the button past the card. A flex item's
              // automatic minimum is its label's width capped by its max width, so with max-w-full it still drops to its own
              // line beside Deny when it doesn't fit, then stops at the row and the label ends in an ellipsis (whole name in
              // aria-label and the title). In a low window on a phone it stops short of Deny (59 px and the gap), so the two
              // share the row whatever the name, and Allow once above them stays in view. In a low window from 640 px wide
              // it stops at the room its one row has beside the other three.
              className={`${SECONDARY} ${ROW_FIT} low-phone:!px-2 low-narrow:!px-1.5${grant ? ' max-w-full low-phone:max-w-[calc(100%-4.5rem)] low-wide:max-w-[clamp(14rem,calc(100vw-26.5rem),19rem)]' : ''}`}
            >
              <CheckCheck size={14} aria-hidden="true" className="shrink-0 low-phone:hidden" />
              {grant ? (
                // Mira, Dec 16: a team name never fits beside "every bot in" at 320 px, and the line above already names
                // the team, so the visible label says "the team"; aria-label (visible label first) and title keep the team's name.
                <span className="truncate min-w-0">{grantTeam ? 'Always allow for the team' : `Always allow for ${grantWho(botName, grantTeam)}`}</span>
              ) : (
                <span className="whitespace-nowrap">{inChat?.button ?? 'Always allow'}</span>
              )}
            </button>
          )}
        </div>
        {/* 29p: quiet, next to Deny (left of it on a wide screen, under the buttons on a phone). Deny itself stays one tap. */}
        {offerWhy && <SayWhy botName={botName} disabled={disabled} stack={stackWhy} beside={!!payment} onDeny={denyWithReason} />}
      </div>
    </div>
  );
};
