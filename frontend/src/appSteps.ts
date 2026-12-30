// What a card says for an app tool that asks every time (the server's `details.asks_every_time`, app_actions.rs):
// a saved recipe, a request through Composio, a Zapier action. The words are Mira's (Dec 30).
//
// kwant's own facts come first, without quotes: the kind of step, from the tool's name, and the service, the name the
// person gave the server. What the bot wrote in the call comes after them, always in “…”, cleaned and cut, so it can't
// pass for kwant's words or for another service. A field that is missing or unusable is said to be missing.
import { RUNS_ACTIONS, andList } from './alwaysAllowed';
import { appSpelling, toolAction } from './toolLabel';

/** A piece of the sentence. The service is bold on a card; the bot's words never are. */
export interface StepPart {
  text: string;
  service?: true;
}

export interface AppStep {
  parts: StepPart[];
  /** The call's `name`, when the sentence shows all of it as written: its row under the sentence would only repeat it. */
  name?: string;
}

/** Action names are cut later: at 40 one in five of Composio's loses words, some of them the only "delete" or "send". */
const ACTION_MAX = 80;
const NAME_MAX = 40;

/** Straight, curly, angled, low, prime and full-width double quotes, and the letters and marks drawn like one. */
const DOUBLE_QUOTES = /["“”„‟«»″‴‶‷⁗〝〞〟＂❝❞❠ʺ˝ˮ״⹂〃🙶🙷🙸]/gu;

/** Two or more single quotes, or marks drawn like one, in a row. */
const SINGLE_PAIR = /(['’‘‛‚′`´\u02B9\u02BB\u02BC\u02BD\u02C8\u05F3\uFF07])['’‘‛‚′`´\u02B9\u02BB\u02BC\u02BD\u02C8\u05F3\uFF07]+/g;

/**
 * The bot's text as one plain line: line breaks and runs of spaces become one space; control, invisible and
 * direction-changing characters go, and so does every double quote (two single ones look like one). Letters of every
 * language stay. Null when nothing readable is left.
 */
export function plainWords(v: unknown): string | null {
  if (typeof v !== 'string') return null;
  const t = v
    .normalize('NFC')
    .replace(/\uFEFF/g, '')
    .replace(/[\s\u0085]+/g, ' ')
    .replace(/[\p{C}\p{Default_Ignorable_Code_Point}\u2800]/gu, '')
    .replace(DOUBLE_QUOTES, '')
    .replace(SINGLE_PAIR, '$1')
    // A pile of accents on one letter would cover the words around it. Vowel signs with a place of their own (Mc) don't
    .replace(/([\p{Mn}\p{Me}]{3})[\p{Mn}\p{Me}]+/gu, '$1')
    .replace(/ +/g, ' ')
    .trim();
  return /[\p{L}\p{N}\p{S}]/u.test(t) ? t : null;
}

const cut = (t: string, max: number): string => {
  const chars = Array.from(t);
  return chars.length <= max ? t : `${chars.slice(0, max - 1).join('').trimEnd()}…`;
};
const quoted = (t: string, max: number) => `“${cut(t, max)}”`;

/** `GMAIL_SEND_EMAIL` → `gmail send email`; a name written another way keeps its capitals. */
const spelled = (t: string) => {
  const words = t.replace(/_+/g, ' ').trim() || t;
  return words === words.toUpperCase() ? words.toLowerCase() : words;
};
const action = (v: unknown) => {
  const t = plainWords(v);
  return t && quoted(spelled(t), ACTION_MAX);
};
const app = (v: unknown) => {
  const t = plainWords(v);
  return t && quoted(appSpelling(t) ?? spelled(t), NAME_MAX);
};

type Fields = Record<string, unknown>;
const isFields = (v: unknown): v is Fields => !!v && typeof v === 'object' && !Array.isArray(v);
const unpacked = (v: unknown): unknown => {
  if (typeof v !== 'string' || !/^\s*[[{]/.test(v)) return v;
  try {
    return JSON.parse(v);
  } catch {
    return v;
  }
};

/** The fields the server reads as naming an action (app_actions.rs `field_names_only`), and those only outside an action's own `arguments`. */
const NAMES_ACTION = new Set(['toolslug', 'toolslugs', 'slug', 'slugs', 'action', 'actions', 'actionname', 'actionslug', 'tool', 'toolname']);
const NAMES_ACTION_OUTSIDE = new Set(['name', 'names', 'tools', 'toolnames']);

/** As deep as the server itself reads a call (serde_json's limit). */
const MAX_DEPTH = 128;

/** Every action a multi-action call names, each once, in its order. Inside an action's own `arguments` only a name written like one counts. */
function namedActions(args: unknown): string[] {
  const found = new Set<string>();
  const add = (v: string, own: boolean) => {
    if (own && !/^[A-Z0-9]+(_[A-Z0-9]+)+$/.test(v)) return;
    const t = plainWords(v);
    if (t) found.add(spelled(t));
  };
  const walk = (raw: unknown, names: boolean, own: boolean, depth = 0) => {
    // Text inside the call can nest without end, and running out of stack here would take the page down with the card
    if (depth > MAX_DEPTH) return;
    const v = unpacked(raw);
    if (typeof v === 'string') {
      if (names) add(v, own);
    } else if (Array.isArray(v)) v.forEach((x) => walk(x, names, own, depth + 1));
    else if (isFields(v)) {
      for (const [k, x] of Object.entries(v)) {
        const key = k.replace(/[^a-z0-9]/gi, '').toLowerCase();
        walk(x, NAMES_ACTION.has(key) || (!own && NAMES_ACTION_OUTSIDE.has(key)), own || key === 'arguments', depth + 1);
      }
    }
  };
  walk(args, false, false);
  return [...found];
}

const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE'];

/** A Zapier action: its app and its name, or which of them the call leaves out. */
function zapier(a: Fields): string {
  const [what, where] = [action(a.action), app(a.app)];
  if (what && where) return `: ${what} in ${where}`;
  if (what) return `: ${what}, without naming the app`;
  if (where) return ` in ${where}, without naming the action`;
  return ', without naming the app or action';
}

/** What a tool does, by the words in its name (app_actions.rs `HIDES_STEPS`): the words before and after "through <service>". */
const KINDS: Array<[words: string, say: (a: Fields) => [before: string, after: string]]> = [
  ['execute_recipe', () => ['run a saved recipe', '']],
  ['create_update_recipe', (a) => {
    const name = plainWords(a.name);
    return ['make or change a saved recipe', name ? `: ${quoted(name, NAME_MAX)}` : ''];
  }],
  ['manage_recipe_schedule', () => ['change a saved recipe’s schedule', '']],
  ['proxy_execute', (a) => {
    const method = plainWords(a.method)?.toUpperCase() ?? '';
    const to = app(a.toolkit_slug);
    return [`send a ${METHODS.includes(method) ? `${method} ` : ''}request`, to ? ` to ${to}` : ', without naming the app'];
  }],
  ['execute_zapier_write_action', (a) => ['make a change', zapier(a)]],
  ['execute_zapier_read_action', (a) => ['run a read action', zapier(a)]],
  ['execute_action', (a) => {
    const what = action(a.action_name);
    return ['run an app action', what ? `: ${what}` : ', without naming it'];
  }],
];

/** `RUBE_EXECUTE_RECIPE` → `_rube_execute_recipe_`, split as the server splits a tool's name (session.rs `name_words`). */
const words = (tool: string) => `_${tool.replace(/([\p{Ll}\d])(\p{Lu})/gu, '$1_$2').replace(/[^\p{L}\p{N}]+/gu, '_').replace(/^_+|_+$/g, '').toLowerCase()}_`;

/** The sentence after "<Bot> wants to" for an app tool that asks every time because of `why`, in parts. */
export function appStep(server: string, tool: string, rawArgs: unknown, why: string): AppStep {
  const service: StepPart = { text: server.charAt(0).toUpperCase() + server.slice(1), service: true };
  const through = (before: string, after = ''): StepPart[] => [{ text: `${before} through ` }, service, ...(after ? [{ text: after }] : [])];
  const plain: AppStep = { parts: [{ text: toolAction(tool, server || null) }] };
  if (!server) return plain;
  const multi = RUNS_ACTIONS.test(tool);
  if (why === 'any_code' && !multi) return { parts: through('run code') };
  const w = words(tool);
  // Any other server's tool, such as a browser's own `execute_action`, keeps its name and server
  if (!/^_(composio|rube)_/.test(w) && !w.includes('_zapier_')) return plain;
  const args = unpacked(rawArgs);
  const kind = KINDS.find(([k]) => w.includes(`_${k}_`));
  if (kind) {
    const fields = isFields(args) ? args : {};
    const parts = through(...kind[1](fields));
    const name = kind[0] === 'create_update_recipe' ? plainWords(fields.name) : null;
    return name && name === fields.name && cut(name, NAME_MAX) === name ? { parts, name } : { parts };
  }
  if (!multi) return plain;
  const named = namedActions(args);
  return { parts: through('run app actions', named.length ? `, including ${andList(named.map((n) => quoted(n, ACTION_MAX)))}` : ', without naming them clearly') };
}
