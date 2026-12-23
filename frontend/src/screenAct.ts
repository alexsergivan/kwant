// screen-control-s4b: an approval card for a step on this Mac's screen (`details.screen`). What the server sent, read
// strictly, and the card's words for it; the card, the Inbox and the Needs-you strip all say the same sentence.
// Copy: Mira's autonomy/screen-control/design.md part 4. A card without `details.screen` never gets here.

interface CardLike {
  tool_name: string;
  details: Record<string, unknown>;
}

export interface ScreenStep {
  kind: 'act' | 'look';
  /** The screen tool, such as "get_window_state"; '' when unknown. */
  tool: string;
  /** The app's name; null when the server names none (a look at the whole screen). */
  app: string | null;
  action: string;
  target: string | null;
  window: string | null;
  /** What it types, presses or picks. Only while the card waits, and never for a secret. */
  text: string | null;
  /** The same text's length, on a finished card. */
  textLen: number | null;
  /** Its length when the field hides what is typed. */
  secretLen: number | null;
  /** Files or addresses it opens. */
  urls: string[];
  /** Why this always asks, as the server's word (`password_field`), and in the server's own sentence. */
  alwaysAsk: string | null;
  alwaysAskReason: string | null;
  canAlways: boolean;
  /** kwant took something in this step for a production change: a command that wipes data, or another kind. */
  production: 'data' | 'other' | null;
}

const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
/** One line of text: a label or title from another app can hold line breaks. */
const line = (v: unknown): string | null => (typeof v === 'string' ? v.replace(/\s+/g, ' ').trim() || null : null);
const count = (v: unknown): number | null => (typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : null);
const short = (v: string, max = 60) => {
  const all = [...v];
  return all.length > max ? `${all.slice(0, max - 1).join('').trimEnd()}…` : v;
};

export function screenStep(card: CardLike): ScreenStep | null {
  const s = obj(card.details?.screen);
  if (!s || (s.kind !== 'act' && s.kind !== 'look')) return null;
  const secretLen = count(s.secret_len);
  const floor = obj(card.details.prod_floor);
  return {
    kind: s.kind,
    tool: line(card.details.tool) ?? card.tool_name.split('__').pop() ?? '',
    app: line(s.app),
    action: line(s.action) ?? '',
    target: line(s.target_label),
    window: line(s.window_title),
    // A secret's length wins over any text beside it, so what is hidden never reaches the page
    text: secretLen === null && typeof s.text === 'string' ? s.text : null,
    textLen: count(s.text_len),
    secretLen,
    urls: Array.isArray(s.urls) ? s.urls.flatMap((u) => line(u) ?? []) : [],
    alwaysAsk: line(s.always_ask),
    alwaysAskReason: line(s.always_ask_reason),
    canAlways: s.can_always_allow === true,
    production: floor && (floor.kind === 'destructive' ? 'data' : 'other'),
  };
}

// ------------------------------------------------------------------------------------------------- keys

const MODS: Array<[string, string[]]> = [
  ['⌃', ['ctrl', 'control']],
  ['⌥', ['alt', 'opt', 'option']],
  ['⇧', ['shift']],
  ['⌘', ['cmd', 'command', 'super', 'meta', 'win']],
];
const KEYS: Record<string, string> = {
  return: 'Return', enter: 'Return', esc: 'Esc', escape: 'Esc', tab: 'Tab', space: 'Space', delete: 'Delete', backspace: 'Delete',
  up: '↑', down: '↓', left: '←', right: '→', arrowup: '↑', arrowdown: '↓', arrowleft: '←', arrowright: '→',
  home: 'Home', end: 'End', pageup: 'Page Up', pagedown: 'Page Down',
};

/** "cmd+shift+s" as the Mac's menus write it: "⇧⌘S". */
export function keyText(raw: string): string {
  // "cmd++" is Command and the plus key
  const plus = raw.endsWith('+');
  const parts = (plus ? raw.slice(0, -1) : raw).split('+').map((p) => p.trim()).filter(Boolean);
  if (plus) parts.push('+');
  const mods = new Set<string>();
  const keys: string[] = [];
  for (const p of parts) {
    const mod = MODS.find(([, names]) => names.includes(p.toLowerCase()))?.[0];
    if (mod) mods.add(mod);
    else keys.push(KEYS[p.toLowerCase()] ?? (/^(.|f\d+)$/iu.test(p) ? p.toUpperCase() : p));
  }
  return MODS.map(([m]) => (mods.has(m) ? m : '')).join('') + keys.join(' ');
}

// ------------------------------------------------------------------------------------------------- the sentence

/** A piece of the sentence; names are bold on the card. */
export interface Words {
  t: string;
  strong?: boolean;
}
const name = (v: string): Words => ({ t: short(v), strong: true });
const chars = (n: number) => `${n} ${n === 1 ? 'character' : 'characters'}`;
const clears = (s: ScreenStep) => s.text === '' || (s.text === null && s.textLen === 0);

/** What the bot wants to do, after "<Bot> wants to". */
export function screenWords(s: ScreenStep): Words[] {
  if (s.kind === 'look') return s.app ? [{ t: 'look at ' }, name(s.app), { t: ' on your screen' }] : [{ t: 'look at your screen' }];
  const app = s.app ? name(s.app) : { t: 'an app' };
  const inApp = (...before: Words[]) => [...before, { t: ' in ' }, app];
  switch (s.action) {
    case 'click':
      return s.target ? inApp({ t: 'click ' }, name(s.target)) : inApp({ t: 'click' });
    case 'type':
      if (clears(s)) return inApp({ t: 'clear a field' });
      return inApp({ t: s.text === null && s.secretLen === null && s.textLen !== null ? `type ${chars(s.textLen)}` : 'type' });
    case 'keys':
      return s.text ? inApp({ t: 'press ' }, name(keyText(s.text))) : inApp({ t: 'press keys' });
    case 'menu':
      return s.text ? inApp({ t: 'choose ' }, name(s.text)) : inApp({ t: 'choose a menu item' });
    case 'open':
      return s.urls.length > 0 ? [{ t: `open ${s.urls.length === 1 ? 'a link or file' : 'links or files'} in ` }, app] : [{ t: 'open ' }, app];
    case 'drag':
      return inApp({ t: 'drag' });
    case 'scroll':
      return inApp({ t: 'scroll' });
    case 'window':
      return inApp({ t: 'move or resize a window' });
    default:
      // A newer server's action: true for anything it can be
      return [{ t: 'use ' }, app];
  }
}
export const wordsText = (w: Words[]) => w.map((x) => x.t).join('');

/** The card once it is answered: what was typed or pressed is gone, only how long it was stays. */
export function answeredCard<C extends CardLike>(card: C): C {
  const s = obj(card.details?.screen);
  if (!s || typeof s.text !== 'string') return card;
  const { text, ...rest } = s;
  return { ...card, details: { ...card.details, screen: { ...rest, text_len: [...(text as string)].length } } };
}

// ------------------------------------------------------------------------------------------------- the facts

const lines = (t: string) => t.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n').length;
const inField = (s: ScreenStep) => (s.target ? ` in “${s.target}”` : '');

function actionFact(s: ScreenStep): string | null {
  switch (s.action) {
    case 'click':
      return s.target ? `Click “${s.target}”` : 'Click a spot that has no name';
    case 'type':
      if (s.secretLen !== null) return `Type hidden text${inField(s)}`;
      if (clears(s)) return `Clear what’s there${inField(s)}`;
      if (s.text !== null) return `Type ${lines(s.text)} ${lines(s.text) === 1 ? 'line' : 'lines'} of text${inField(s)}`;
      return `Type${s.textLen === null ? ' text' : ` ${chars(s.textLen)}`}${inField(s)}`;
    case 'keys':
      return s.text ? `Press ${keyText(s.text)}` : 'Press keys';
    case 'menu':
      return s.text ? `Choose ${s.text}` : 'Choose a menu item';
    case 'open':
      return s.urls.length > 0 ? 'Open what’s listed below' : 'Open the app';
    case 'drag':
      return 'Drag from one place to another';
    case 'scroll':
      return 'Scroll';
    case 'window':
      return 'Move or resize a window';
    default:
      return null;
  }
}

/** What a look brings back. Only some looks take a picture, so each says its own. */
const LOOKS: Record<string, string> = {
  get_desktop_state: 'A screenshot of your whole screen',
  get_window_state: 'What’s in one window, with a screenshot',
  zoom: 'A closer screenshot of part of a window',
  list_apps: 'The names of the apps on this Mac',
  list_windows: 'The names of your open windows',
};

export function screenFacts(s: ScreenStep, bot: string | null): Array<[string, string]> {
  const out: Array<[string, string]> = [];
  if (s.kind === 'look') {
    if (s.app) out.push(['App', s.app]);
    out.push(['Look', LOOKS[s.tool] ?? 'What’s on your screen']);
    out.push(['Goes to', `${bot ? `${bot}’s` : 'The bot’s'} model, to decide the next step`]);
    return out;
  }
  if (s.app) out.push(['App', s.app]);
  const action = actionFact(s);
  if (action) out.push(['Action', action]);
  if (s.window) out.push(['Window', s.window]);
  return out;
}

/** The mono box: the text it types, or what it opens. Keys and menus are short and read in the facts. */
export function screenBox(s: ScreenStep): { label: string; text: string } | null {
  if (s.kind !== 'act') return null;
  if (s.action === 'type' && s.text) return { label: 'Text it types', text: s.text };
  if (s.urls.length > 0) return { label: 'What it opens', text: s.urls.join('\n') };
  return null;
}
/** "Hidden: 12 characters", all a card ever says about a secret. */
export const secretLine = (s: ScreenStep): string | null => (s.secretLen === null ? null : `Hidden: ${chars(s.secretLen)}`);

// ------------------------------------------------------------------------------------------------- always, or never

const ALWAYS_ASK: Record<string, string> = {
  password_field: 'Password fields always ask. Always allow isn’t offered for them.',
  system_settings: 'System Settings always asks, because it can change how this Mac is kept safe.',
  keychain: 'Keychain Access always asks, because it holds your saved passwords.',
  terminal: 'Terminal always asks, because a typed command can change anything on this Mac.',
  password_manager: 'Password managers always ask, because they hold your passwords.',
  unknown_app: 'kwant couldn’t tell which app this goes to, so it asks every time.',
  unknown_field: 'kwant couldn’t tell if this is a password field, so it asks every time.',
};
export const ALWAYS_ASKS_ANYWAY = 'This always asks. Always allow isn’t offered for it.';
export const LINKS_ASK = 'Opening links or files always asks. Always allow isn’t offered for it.';
export const APPROVALS_OFF_LINE = 'Clicks and typing on your screen ask you even with approvals off.';

/** Never the server's `why` ("click runs DROP TABLE"): a click runs nothing, the text was only in a name. */
const PRODUCTION_ASKS = {
  data: 'A name in this step looks like a database command that can wipe data, so kwant asks every time.',
  other: 'This step looks like it could change production, so kwant asks every time.',
};

/** Why there is no Always allow; null when there is one, or when another line on the card already says it. */
export function screenAskLine(s: ScreenStep): string | null {
  // About this very step, so it wins over what is true of the whole app
  if (s.production) return PRODUCTION_ASKS[s.production];
  if (s.kind !== 'act' || s.canAlways) return null;
  if (s.alwaysAsk && Object.prototype.hasOwnProperty.call(ALWAYS_ASK, s.alwaysAsk)) return ALWAYS_ASK[s.alwaysAsk];
  // A reason newer than this app: the server's own sentence
  if (s.alwaysAsk || s.alwaysAskReason) return s.alwaysAskReason ?? ALWAYS_ASKS_ANYWAY;
  return s.urls.length > 0 ? LINKS_ASK : null;
}

export interface ScreenAlways {
  line: string;
  /** The button, and its full name for a screen reader (which starts with the button's own words). */
  button: string;
  full: string;
}
/** The words of Always allow; null when this step doesn't offer it. A look's is for this chat and outlives Stop. */
export function screenAlways(s: ScreenStep, bot: string | null): ScreenAlways | null {
  const who = bot ?? 'this bot';
  const Who = bot ?? 'This bot';
  if (s.production) return null;
  if (s.kind === 'look') {
    return {
      line: `Always allow: in this chat, ${who} won’t ask again before this kind of look. Take it back in ${bot ? `${bot}’s` : 'the bot’s'} settings.`,
      button: 'Always allow in this chat',
      full: 'Always allow in this chat, this kind of look',
    };
  }
  if (!s.canAlways || !s.app) return null;
  return {
    line: `Always allow: ${who} won’t ask again before clicking or typing in ${s.app}, until you press Stop or quit kwant.`,
    button: `Always allow in ${s.app}`,
    full: `Always allow in ${s.app} (${Who}, this session)`,
  };
}

/** What a late Allow does, on the row of a step the bot carried on without: it starts again and finds the window first. */
export function screenLateLine(s: ScreenStep, bot: string | null): string {
  const who = bot ?? 'this bot';
  if (s.kind === 'look' || s.action === 'open') return `If you allow it, ${who} does this step and carries on.`;
  // What was typed isn't kept, so this one asks again
  if (s.action === 'type' || s.action === 'keys') return `If you allow it, ${who} finds the window again, then asks you once more.`;
  return `If you allow it, ${who} finds the window again and does this step if it’s still the same.`;
}
