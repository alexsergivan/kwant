// kg6b guide-answer-pieces (Iris): what Pip's answer shows besides its words, read from the kwant_help
// step of that turn (src/server/kwant_help.rs). Found: the screen path as chips, the manual page it came
// from, and the Show me target. Not found: the server's own "I couldn't find …" line and the closest page.
// Every string is shown as plain text; nothing here is computed, only picked out of the tool's result.
import { parseToolCalls, type RecordedToolCall } from './mcp';

export const KWANT_HELP = 'kwant_help';

export interface ShowMeTarget {
  screen_id: string;
  /** '' for a manual entry that names a screen but no control: that one is "Take me there" (A.5 screen only). */
  control_id: string;
}

export interface GuideSource {
  title: string;
  /** Only an https link; anything else drops the link and keeps the title. */
  url: string | null;
  version: string | null;
}

export type GuideAnswer =
  | { kind: 'found'; path: string[]; source: GuideSource | null; showMe: ShowMeTarget | null }
  | { kind: 'notsure'; say: string; closest: { title: string; path: string[]; url: string | null } | null };

/** True for kwant_help however the engine named it (`kwant_help`, `mcp__kwnt_tools__kwant_help`). */
export function isKwantHelpTool(name: string | undefined | null): boolean {
  if (!name) return false;
  return name === KWANT_HELP || name.endsWith(`__${KWANT_HELP}`);
}

const text = (v: unknown, max = 200): string | null => {
  if (typeof v !== 'string') return null;
  const t = v.replace(/\s+/g, ' ').trim();
  return t && t.length <= max ? t : null;
};

const httpsUrl = (v: unknown): string | null => {
  if (typeof v !== 'string') return null;
  try {
    const u = new URL(v);
    return u.protocol === 'https:' ? u.href : null;
  } catch {
    return null;
  }
};

/** The path as real UI labels, or [] when any part isn't one (never a half path). At most 6 steps. */
const pathOf = (v: unknown): string[] => {
  if (!Array.isArray(v) || !v.length || v.length > 6) return [];
  const parts = v.map((p) => text(p, 60));
  return parts.every((p): p is string => !!p) ? parts : [];
};

const showMeOf = (v: unknown): ShowMeTarget | null => {
  if (!v || typeof v !== 'object') return null;
  const s = v as Record<string, unknown>;
  const screen = text(s.screen_id, 120);
  if (!screen) return null;
  // The server sends control_id null for a screen-only entry; anything else must be a real id.
  if (s.control_id == null || (typeof s.control_id === 'string' && !s.control_id.trim())) return { screen_id: screen, control_id: '' };
  const control = text(s.control_id, 120);
  return control ? { screen_id: screen, control_id: control } : null;
};

/** The JSON object a recorded result holds: the tool's text as is, or MCP's `{content:[{type:'text',text}]}`. */
function resultObject(raw: unknown): Record<string, unknown> | null {
  let v: unknown = raw;
  for (let i = 0; i < 3; i++) {
    if (typeof v === 'string') {
      try {
        v = JSON.parse(v);
      } catch {
        return null;
      }
      continue;
    }
    if (v && typeof v === 'object' && Array.isArray((v as { content?: unknown }).content)) {
      const first = ((v as { content: unknown[] }).content).find((c) => c && typeof c === 'object' && typeof (c as { text?: unknown }).text === 'string');
      v = first ? (first as { text: string }).text : null;
      continue;
    }
    break;
  }
  return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
}

/** One kwant_help result, or null when it isn't one we can read (the reply then shows only its words). */
export function parseGuideAnswer(raw: unknown): GuideAnswer | null {
  const r = resultObject(raw);
  if (!r) return null;
  if (r.found === true) {
    const s = r.source && typeof r.source === 'object' ? (r.source as Record<string, unknown>) : null;
    const title = s ? text(s.title, 120) : null;
    return {
      kind: 'found',
      path: pathOf(r.path),
      source: title ? { title, url: httpsUrl(s!.url), version: text(s!.version, 24) } : null,
      showMe: showMeOf(r.show_me),
    };
  }
  if (r.found === false) {
    const say = text(r.say, 400);
    if (!say) return null;
    const c = r.closest && typeof r.closest === 'object' ? (r.closest as Record<string, unknown>) : null;
    const title = c ? text(c.title, 120) : null;
    return { kind: 'notsure', say, closest: title ? { title, path: pathOf(c!.path), url: httpsUrl(c!.url) } : null };
  }
  return null;
}

/** The turn's kwant_help answer: the last call of it that worked and reads. Null when the turn never asked. */
export function guideAnswerOf(toolCalls: unknown): GuideAnswer | null {
  const calls: RecordedToolCall[] = parseToolCalls(toolCalls);
  for (let i = calls.length - 1; i >= 0; i--) {
    const c = calls[i];
    if (!isKwantHelpTool(c.tool) && !isKwantHelpTool(c.name)) continue;
    if (c.status && c.status !== 'ok') continue;
    const a = parseGuideAnswer(c.result);
    if (a) return a;
  }
  return null;
}

/** "Settings › All spaces › Bots": the path as one string, for a screen reader's label. */
export const pathWords = (path: readonly string[]): string => path.join(' › ');

/**
 * Show me's one-sentence tip when the spotlight finds the control (Mira, design.md A.5 round 2): the last label is
 * the control, the rest is where it lives. Only the path's own labels, never new words about the control.
 */
export function showMeTip(path: readonly string[]): string {
  if (path.length >= 2) return `Here's ${path[path.length - 1]}, in ${pathWords(path.slice(0, -1))}.`;
  if (path.length === 1) return `Here's ${path[0]}.`;
  return 'Here it is.';
}

/** Words only, lower case, one kind of quote: to tell whether a reply already says a line. */
const plainWords = (s: string): string =>
  s
    .toLowerCase()
    .replace(/[\u2018\u2019]/g, "'")
    .replace(/[\u201c\u201d"*_`]/g, '')
    .replace(/\s+/g, ' ')
    .trim();

/** True when the reply's text already holds the server's line (markdown, quotes and spacing aside). */
export const saysLine = (replyText: string, line: string): boolean => !!line && plainWords(replyText).includes(plainWords(line));
