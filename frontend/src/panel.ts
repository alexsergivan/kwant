// new-look B2b: the right Panel (desktop). Its tabs, the width it keeps per space, and the files list.
// The phone keeps the bot computer sheet as today until B3.
import { AttachmentRef, parseAttachments } from './attachments';

export type PanelTab = 'browser' | 'terminal' | 'files' | 'sidetasks';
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
  return Math.max(PANEL_MIN, Math.floor(windowWidth * PANEL_MAX_SHARE));
}

export function clampPanelWidth(width: number, windowWidth: number): number {
  if (!Number.isFinite(width)) return PANEL_DEFAULT;
  return Math.min(panelMax(windowWidth), Math.max(PANEL_MIN, Math.round(width)));
}

const widthKey = (space: string | undefined) => `kwant.panelWidth.${space || 'default'}`;

/** The width this space's Panel was left at (not clamped: the window may have changed since). */
export function savedPanelWidth(space: string | undefined): number {
  try {
    const v = Number(window.localStorage.getItem(widthKey(space)));
    return v > 0 ? v : PANEL_DEFAULT;
  } catch {
    return PANEL_DEFAULT;
  }
}

export function savePanelWidth(space: string | undefined, width: number): void {
  try {
    window.localStorage.setItem(widthKey(space), String(Math.round(width)));
  } catch {
    // Private mode or a full store: the width just isn't kept.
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
      out.push({ file, from: m.sender_role === 'user' ? 'you' : nameOf(m), at: m.created_at ?? null, messageId: m.id });
    }
  }
  return out;
}
