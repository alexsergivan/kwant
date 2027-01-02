// new-look B2b: the right Panel (desktop). Its tabs, the width it keeps per space, and the files list.
// The phone keeps the bot computer sheet as today until B3.
import { AttachmentRef, isSharedFileMessage, parseAttachments } from './attachments';
import { RecordedToolCall, oneLineJson, parseToolCalls } from './mcp';

// work-transparency slice 1: Work (the bot's plan, steps and handoffs) is the first tab.
export type PanelTab = 'work' | 'browser' | 'terminal' | 'files' | 'sidetasks' | 'tools';
/** The tab plus Browser's Logins sub-view (the old `vault` tab). */
export interface PanelView {
  tab: PanelTab;
  logins: boolean;
}

export const PANEL_MIN = 320;
/** The Panel never takes more than this share of the window. */
export const PANEL_MAX_SHARE = 0.6;
/** The width a space starts with: today's `w-96`. */
export const PANEL_DEFAULT = 384;
/** Arrow keys on the handle move it by this much. */
export const PANEL_STEP = 16;

export function panelMax(windowWidth: number): number {
  const share = Math.floor(windowWidth * PANEL_MAX_SHARE);
  // new-look-layers 1b: at 1024 to 1279 the sidebar folds and the Panel sits beside main, which keeps at least 560:
  // window - rail 56 - 4 gaps (6) - 560 (direction.md, the 1024 row).
  if (windowWidth >= 1024 && windowWidth < 1280) return Math.max(PANEL_MIN, Math.min(share, windowWidth - 56 - 4 * 6 - 560));
  return Math.max(PANEL_MIN, share);
}

export function clampPanelWidth(width: number, windowWidth: number): number {
  if (!Number.isFinite(width)) return PANEL_DEFAULT;
  return Math.min(panelMax(windowWidth), Math.max(PANEL_MIN, Math.round(width)));
}

const widthKey = (space: string | undefined) => `kwant.panelWidth.${space || 'default'}`;

/** The width this space's Panel was left at (not clamped: the window may have changed since). */
export function savedPanelWidth(space: string | undefined, windowWidth?: number): number {
  // new-look-layers 1b: with nothing kept, 1024 to 1279 starts at 320, so main gets 624 at 1024
  const fallback = windowWidth !== undefined && windowWidth < 1280 ? PANEL_MIN : PANEL_DEFAULT;
  try {
    const v = Number(window.localStorage.getItem(widthKey(space)));
    return v > 0 ? v : fallback;
  } catch {
    return fallback;
  }
}

export function savePanelWidth(space: string | undefined, width: number): void {
  try {
    window.localStorage.setItem(widthKey(space), String(Math.round(width)));
  } catch {
    // Private mode or a full store: the width just isn't kept.
  }
}

const hideKey = (space: string | undefined) => `kwant.chatHidden.${space || 'default'}`;

/** new-look-composer C1: whether this space's chat was left hidden behind a full-width Panel (Hide chat). */
export function savedChatHidden(space: string | undefined): boolean {
  try {
    return window.localStorage.getItem(hideKey(space)) === '1';
  } catch {
    return false;
  }
}

export function saveChatHidden(space: string | undefined, hidden: boolean): void {
  try {
    if (hidden) window.localStorage.setItem(hideKey(space), '1');
    else window.localStorage.removeItem(hideKey(space));
  } catch {
    // Private mode or a full store: it just isn't kept.
  }
}

// Per bot, team or channel (like the pane's own chosenPaneTab): the chat remounts, the choice stays.
const chosenViews = new Map<string, PanelView>();

/**
 * The view the Panel last showed for this chat. Before B2b the pane kept 'browser' | 'terminal' | 'vault';
 * a saved `vault` (Logins) opens as Browser › Logins.
 */
export function chosenPanelView(owner: string | undefined, oldPaneTab?: string): PanelView {
  const kept = owner ? chosenViews.get(owner) : undefined;
  if (kept) return kept;
  if (oldPaneTab === 'vault') return { tab: 'browser', logins: true };
  if (oldPaneTab === 'terminal') return { tab: 'terminal', logins: false };
  return { tab: 'browser', logins: false };
}

export function rememberPanelView(owner: string | undefined, view: PanelView): void {
  if (owner) chosenViews.set(owner, view);
}

/** A tab that isn't offered here (Side tasks outside a bot's chat) falls back to Browser. */
export function shownTab(tab: PanelTab, offered: readonly PanelTab[]): PanelTab {
  return offered.includes(tab) ? tab : 'browser';
}

export interface ChatFile {
  file: AttachmentRef;
  /** "you" for the person's own uploads, else who shared it. */
  from: string;
  at: string | null;
  messageId: string;
  /** The sender of a bot's own share (its id or name, as stored). Left out for the person's files. */
  sharedById?: string;
}

interface FileMessage {
  id: string;
  sender_role?: string;
  sender_id?: string | null;
  meta?: unknown;
  created_at?: string | null;
}

/**
 * Every file in this chat's messages, newest first, each file once (a file shared again shows at its newest).
 * Point picks are crops of the bot's page, not files the person keeps, so they're left out.
 */
export function chatFiles(messages: readonly FileMessage[], nameOf: (m: FileMessage) => string): ChatFile[] {
  const seen = new Set<string>();
  const out: ChatFile[] = [];
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (!m.meta) continue;
    for (const file of parseAttachments(m.meta)) {
      if (file.point || seen.has(file.id)) continue;
      seen.add(file.id);
      const shared = m.sender_role === 'kwant' && !!m.sender_id && isSharedFileMessage(m.meta);
      out.push({ file, from: m.sender_role === 'user' ? 'you' : nameOf(m), at: m.created_at ?? null, messageId: m.id, ...(shared ? { sharedById: m.sender_id! } : {}) });
    }
  }
  return out;
}

export interface ToolLogEntry {
  /** Unique in the log: the message id plus the call's place in it. */
  key: string;
  call: RecordedToolCall;
  messageId: string;
  at: string | null;
}

interface ToolMessage {
  id: string;
  tool_calls?: string | null;
  created_at?: string | null;
}

/** Panel › Tools log: the last call first. Built from the loaded messages' `tool_calls`, the data under each reply. */
export function toolLog(messages: readonly ToolMessage[]): ToolLogEntry[] {
  const out: ToolLogEntry[] = [];
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (!m.tool_calls) continue;
    const calls = parseToolCalls(m.tool_calls);
    for (let j = calls.length - 1; j >= 0; j--) out.push({ key: `${m.id}:${j}`, call: calls[j], messageId: m.id, at: m.created_at ?? null });
  }
  return out;
}

/** How many log rows show before "Full log". */
export const TOOL_LOG_SHOWN = 20;

/** The log row's argument line: the first string value, else compact JSON, one line, cut at `max`. */
export function toolArgLine(args: unknown, max = 60): string {
  let value = args;
  if (typeof value === 'string') {
    try {
      value = JSON.parse(value);
    } catch {
      // a plain string argument
    }
  }
  let line = '';
  if (typeof value === 'string') line = value;
  else if (value && typeof value === 'object') {
    const first = Object.values(value as Record<string, unknown>).find((v) => typeof v === 'string' && v.trim());
    line = typeof first === 'string' ? first : Object.keys(value).length ? oneLineJson(value) ?? (typeof args === 'string' ? args : '') : '';
  } else if (value !== undefined && value !== null) line = String(value);
  line = line.replace(/\s+/g, ' ').trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}
