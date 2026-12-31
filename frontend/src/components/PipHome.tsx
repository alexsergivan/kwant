// Pip's home (kg5, design autonomy/kwant-guide A.1–A.3, A.10): on a computer Pip is its own face in the rail's help
// tile, with its mood (Oleks, Dec 16: one place, no sidebar card; "more cute, not just "?""); on the phone the perch on the tab bar plus the header "?". Also the once-per-version
// peek (by the rail "?" on a computer, by the perch on the phone), Pip's menu and the guide panel (Pip's own DM, docked
// on the right; a bottom sheet on the phone). No guide in this space (id null, or removed) means none of it renders.
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { CircleHelp, MoreHorizontal, X, ArrowUp, Loader2 } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { useKwantMood } from './AvatarMood';
import { MarkdownRenderer } from './MarkdownRenderer';
import type { ChatMessage } from './ChatView';
import { useEscapeLayer } from '../escape';
import { useShellBand } from '../shellBand';
import { useHosted } from '../hosted';
import { ScrollRow } from './ScrollRow';
import { Message } from './Message';
import { notSentTo, stillNotSent } from '../plainWords';
import {
  type GuideInfo,
  type GuideScreen,
  guideScreenBody,
  type PipState,
  type PlanProgress,
  chipsLeft,
  isPipHidden,
  peekDone,
  peekNow,
  peeksOff,
  pipMood,
  pipName,
  pipState,
  prefsRev,
  questionsFor,
  setPeeksOff,
  setPipHidden,
  subscribePrefs,
  focusGuideFallback,
} from '../guide';
import { useSheetSlide } from '../useSheetSlide';
import { SheetHandle } from './SheetHandle';

// ---------- what's open (one panel, one menu, one confirm for the whole app) ----------

export type PanelFrom = 'nook' | 'help';
interface GuideUi {
  panel: PanelFrom | null;
  menu: 'panel' | null;
  confirm: boolean;
}
let ui: GuideUi = { panel: null, menu: null, confirm: false };
const uiListeners = new Set<() => void>();
const setUi = (next: Partial<GuideUi>) => {
  ui = { ...ui, ...next };
  uiListeners.forEach((l) => l());
};
const subscribeUi = (l: () => void) => {
  uiListeners.add(l);
  return () => void uiListeners.delete(l);
};
export const useGuideUi = () => useSyncExternalStore(subscribeUi, () => ui, () => ui);

// Where focus goes back to when the panel, menu or Remove dialog closes: what opened it, or else the menu button,
// the perch or the "?" still on screen (the rail's on a computer). Only when focus fell to <body> (the closed layer took it with it).
let panelOpener: HTMLElement | null = null;
let confirmOpener: HTMLElement | null = null;
const active = () => (typeof document === 'undefined' ? null : (document.activeElement as HTMLElement | null));
export function returnFocus(...first: Array<HTMLElement | null>): void {
  if (typeof window === 'undefined') return;
  // A timer, not useFocusAfterRender: this is a plain function called from the stores, and every target is already
  // on screen (the opener, the menu button, the perch or "?"); it only waits for the closing layer to unmount.
  window.setTimeout(() => {
    const now = active();
    if (now && now !== document.body && now.isConnected) return;
    focusGuideFallback(...first);
  }, 0);
}
export const openGuidePanel = (from: PanelFrom) => {
  panelOpener = active();
  setUi({ panel: from, menu: null });
};
export const closeGuidePanel = () => {
  const was = ui.panel !== null;
  setUi({ panel: null, menu: null });
  if (was) returnFocus(panelOpener);
};
export const guidePanelOpen = () => ui.panel !== null || ui.confirm;

export const usePipPrefs = () => {
  useSyncExternalStore(subscribePrefs, prefsRev, prefsRev);
  return { hidden: isPipHidden(), noPeek: peeksOff() };
};

const reducedMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

/** Pip's state from its real mood plus what the app knows (panel open; a plan applying or done comes with kg6). */
export function usePipState(guide: GuideInfo, extra: { applying?: boolean; planDone?: boolean } = {}): PipState {
  const mood = useKwantMood(guide.id ?? undefined);
  const { panel } = useGuideUi();
  return pipState({ mood, open: panel !== null, ...extra });
}

const PERCH_RING: Record<PipState, string> = {
  idle: '',
  listening: 'ring-2 ring-sky-400 bg-sky-950',
  thinking: '',
  working: '',
  done: 'ring-1 ring-[color-mix(in_srgb,var(--kw-ok)_45%,transparent)]',
  needs_you: 'ring-1 ring-[color-mix(in_srgb,var(--kw-warn)_50%,transparent)]',
};

/** The small dot on Pip's rail face while Pip has something to show; the same words are in its name and tooltip. */
const RAIL_MARK: Record<PipState, string> = {
  idle: '',
  listening: '',
  thinking: 'bg-sky-400',
  working: 'bg-sky-400',
  done: 'bg-ok',
  needs_you: 'bg-warn',
};

/** bare: no avatar ring (the rail tile's 10 px dot is its only state mark, and Pip finishing an answer earns no holo). */
function PipFace({ guide, state, size, bare }: { guide: GuideInfo; state: PipState; size: number; bare?: boolean }) {
  return (
    <ModernAvatar
      role="guide"
      name={guide.name ?? 'Pip'}
      kwantId={guide.id ?? undefined}
      size={size}
      mood={pipMood(state)}
      moodText=""
      modelBadge={false}
      {...(bare ? { lineKind: 'none' as const } : {})}
    />
  );
}

// ---------- the peek ----------

/** A What's new highlight as the end of a sentence: a full stop unless it already ends in one. */
export const asSentence = (line: string) => (/[.!?…]["”’)]?$/.test(line.trim()) ? line.trim() : `${line.trim()}.`);

export interface PeekProps {
  guide: GuideInfo;
  phone: boolean;
  /** The newest What's new version, and its first highlight line for the bubble. */
  latest: string | null;
  latestLine?: string | null;
  /** A chat runs in the open chat, or a sheet or dialog is open. */
  busy: boolean;
  /** The empty screen the person opened (`space-empty`, `routines`, `pocket-apps`), if any. */
  emptyScreen?: string | null;
  onWhatsNew: () => void;
}

function PipPeek({ guide, phone, latest, latestLine, busy, emptyScreen, onWhatsNew }: PeekProps) {
  const prefs = usePipPrefs();
  const { noPeek } = prefs;
  // Hide Pip is the phone's only: on a computer the rail "?" always shows, so an old stored choice never stops its peek.
  const hidden = phone && prefs.hidden;
  const { panel, menu } = useGuideUi();
  const [peek, setPeek] = useState<{ kind: 'update' | 'empty'; where: string } | null>(null);
  // Decided once per version or empty screen; a busy moment only delays it, never repeats it.
  useEffect(() => {
    if (peek || panel || menu) return;
    setPeek(peekNow({ latest, home: !!guide.id && !hidden, busy, emptyScreen: emptyScreen ?? null }));
  }, [latest, guide.id, hidden, busy, emptyScreen, panel, menu, peek]);
  useEffect(() => {
    if (noPeek || hidden || !guide.id) setPeek(null);
  }, [noPeek, hidden, guide.id]);
  if (!peek || !latest || busy || panel || menu) return null;
  const done = () => {
    peekDone(latest, peek.where);
    setPeek(null);
  };
  const line =
    peek.kind === 'update'
      ? `kwant ${latest} is here.${latestLine ? ` ${asSentence(latestLine)}` : ''}`
      : 'Nothing here yet. Want me to show you how to start?';
  const btn = `inline-flex items-center rounded-lg px-3 text-ui font-medium ${phone ? 'min-h-[44px]' : 'h-8'}`;
  return (
    <div
      role="status"
      data-pip-peek={peek.kind}
      className={`absolute z-50 rounded-[14px] border border-sky-800 bg-surface-overlay p-3 shadow-raised ${
        phone ? 'bottom-[60px] right-0 w-[260px]' : 'bottom-0 left-[calc(100%+14px)] w-[288px]'
      }`}
    >
      {/* On a computer it points left at the rail "?" it came from: a small square turned 45°, on the tile's middle. */}
      {!phone && (
        <span
          aria-hidden="true"
          className="absolute -left-[6px] bottom-[14px] h-[11px] w-[11px] rotate-45 border-b border-l border-sky-800 bg-surface-overlay"
        />
      )}
      <div className="flex items-start gap-2">
        {!phone && <PipFace guide={guide} state="idle" size={28} />}
        <p className="flex-1 text-ui leading-5 text-zinc-100">{line}</p>
        <button type="button" aria-label="Dismiss" onClick={done} className="-m-1 grid h-8 w-8 shrink-0 place-items-center rounded-lg text-zinc-400 hover:bg-ink/5 hover:text-zinc-100">
          <X size={16} aria-hidden="true" />
        </button>
      </div>
      <div className="mt-2 flex gap-2">
        {peek.kind === 'update' && (
          <button type="button" className={`${btn} border border-sky-800 bg-sky-500/10 text-sky-200 hover:bg-sky-500/20`} onClick={() => { done(); onWhatsNew(); }}>
            What's new
          </button>
        )}
        {(!phone || peek.kind === 'empty') && (
          <button type="button" className={`${btn} text-zinc-200 hover:bg-ink/5`} onClick={() => { done(); openGuidePanel(phone ? 'nook' : 'help'); }}>
            Ask Pip
          </button>
        )}
      </div>
    </div>
  );
}

// ---------- Pip's menu ----------

const MENU_ITEMS = '[role^="menuitem"]';

function PipMenu({ phone, onOpenChat, onClose, className = '' }: { phone: boolean; onOpenChat: () => void; onClose: () => void; className?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const { noPeek, hidden } = usePipPrefs();
  useEscapeLayer(ref, true, onClose);
  // Back to the "…" that opened it when the menu closes with focus inside it.
  useEffect(() => {
    const opener = active();
    return () => returnFocus(opener);
  }, []);
  // The newest one, so that a new drawing doesn't run the effect below again: it moves the focus.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>(MENU_ITEMS)?.focus();
    const away = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node) && !(e.target as Element).closest?.('[data-pip-menu-button]')) close.current();
    };
    window.addEventListener('pointerdown', away);
    return () => window.removeEventListener('pointerdown', away);
  }, []);
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const items = [...(ref.current?.querySelectorAll<HTMLElement>(MENU_ITEMS) ?? [])];
    const i = items.indexOf(document.activeElement as HTMLElement);
    items[(i + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus();
  };
  const item = `flex w-full flex-col items-start justify-center rounded-lg px-3 text-left hover:bg-ink/5 focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-300 ${phone ? 'min-h-[44px] py-1.5' : 'min-h-[36px] py-1'}`;
  const sub = 'text-meta leading-4 text-zinc-400';
  return (
    <div ref={ref} role="menu" aria-label="Pip" onKeyDown={onKey} data-pip-menu className={`z-40 w-[292px] max-w-[calc(100vw-24px)] rounded-[14px] border border-hairline-strong bg-surface-overlay p-1.5 shadow-raised ${className}`}>
      <button type="button" role="menuitem" className={item} onClick={() => { onClose(); onOpenChat(); }}>
        <span className="text-ui text-zinc-100">Open the full chat with Pip</span>
      </button>
      <button type="button" role="menuitemcheckbox" aria-checked={noPeek} className={item} onClick={() => { setPeeksOff(!noPeek); onClose(); }}>
        <span className="text-ui text-zinc-100">{noPeek ? 'Peek after updates again' : 'Stop peeking after updates'}</span>
        <span className={sub}>{phone ? 'What’s new still shows in Space' : 'What’s new still shows in Settings'}</span>
      </button>
      {/* Phone only: on a computer Pip is the rail "?", which always shows, so there is nothing to hide. */}
      {phone &&
        (hidden ? (
          <button type="button" role="menuitem" className={item} onClick={() => { setPipHidden(false); onClose(); }}>
            <span className="text-ui text-zinc-100">Show Pip here</span>
            <span className={sub}>Back on the tab bar</span>
          </button>
        ) : (
          <button type="button" role="menuitem" className={item} onClick={() => { setPipHidden(true); closeGuidePanel(); onClose(); }}>
            <span className="text-ui text-zinc-100">Hide Pip from here</span>
            <span className={sub}>Still behind every “?”</span>
          </button>
        ))}
      <div className="my-1 h-px bg-hairline" aria-hidden="true" />
      <button
        type="button"
        role="menuitem"
        className={item}
        onClick={() => {
          // The panel closes under the dialog: focus comes back to what opened the panel (the rail "?" on a computer).
          confirmOpener = panelOpener;
          onClose();
          setUi({ confirm: true, panel: null });
        }}
      >
        <span className="text-ui text-bad">Remove Pip…</span>
        <span className={sub}>Asks first. Pip won't come back.</span>
      </button>
    </div>
  );
}

// ---------- what Pip's home needs from the app ----------

export interface PipHomeProps extends Omit<PeekProps, 'phone'> {
  onOpenChat: () => void;
  progress?: PlanProgress | null;
  applying?: boolean;
  planDone?: boolean;
}

// ---------- the perch (phone) ----------

/** The line under Pip's welcome on a phone (#1802): says where Pip really is. The perch sits at the bottom right,
 * just above the tab bar, on the lists; inside a chat the perch steps aside and the header's "?" opens Pip. */
export const PIP_PHONE_LINE = 'Outside a chat I sit at the bottom right, above the tabs. In a chat, tap the ? at the top right.';

export function PipPerch(props: PipHomeProps) {
  const { guide, progress, applying, planDone } = props;
  const { hidden } = usePipPrefs();
  const state = usePipState(guide, { applying, planDone });
  if (!guide.id || hidden) return null;
  const name = guide.name ?? 'Pip';
  return (
    <div className="pointer-events-none fixed right-[14px] z-30 bottom-[calc(58px+env(safe-area-inset-bottom))]" data-pip-perch={state}>
      <div className="pointer-events-auto relative">
        <PipPeek {...props} phone />
        <button
          type="button"
          aria-label={pipName(name, state, progress)}
          data-pip-open
          onClick={() => openGuidePanel('nook')}
          className={`grid h-11 w-11 place-items-center rounded-[14px] transition-colors duration-[160ms] motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-300 ${PERCH_RING[state]}`}
        >
          <PipFace guide={guide} state={state} size={36} />
        </button>
      </div>
    </div>
  );
}

/** Bottom padding for a list that the perch sits under (A.2 Lists): the phone only; a computer has no card under the list. */
export const usePipPad = (guide: GuideInfo) => {
  const { hidden } = usePipPrefs();
  const phone = useShellBand() === 'phone';
  return phone && !!guide.id && !hidden;
};

// ---------- the "?" button ----------

export function GuideHelpButton({ guide, phone }: { guide: GuideInfo; phone: boolean }) {
  const { panel } = useGuideUi();
  if (!guide.id) return null;
  const lit = phone ? panel !== null : panel === 'help';
  return (
    <button
      type="button"
      aria-label="Ask Pip about this screen"
      aria-expanded={lit}
      data-guide-help
      onClick={() => (lit ? closeGuidePanel() : openGuidePanel('help'))}
      className={`grid shrink-0 place-items-center border border-sky-800 bg-sky-500/10 text-sky-200 hover:bg-sky-500/20 ${
        phone ? 'h-11 w-11 rounded-[10px]' : 'h-8 w-8 rounded-lg'
      } ${lit ? 'outline outline-2 outline-offset-1 outline-sky-300' : ''}`}
    >
      <CircleHelp size={phone ? 22 : 18} aria-hidden="true" />
    </button>
  );
}

// new-look-layers 2: the rail's Help is Pip on a computer (Oleks, Dec 16, #2282): the one way in, in every sidebar
// state (docked, folded, hidden, the narrow band), whatever Hide Pip once stored. The rail lives outside the space,
// so the space's guide reaches it through this one-value store, set by GuideLayer, and what the peek and the state
// mark need through PipRailHome, rendered by the app on a computer. It opens the right-docked panel for the view on
// screen (GuideLayer's screen, e.g. settings/routines).
let railGuide: GuideInfo | null = null;
const railGuideListeners = new Set<() => void>();
const setRailGuide = (g: GuideInfo | null) => {
  const next = g?.id ? g : null;
  if (railGuide?.id === next?.id && railGuide?.name === next?.name) return;
  railGuide = next;
  railGuideListeners.forEach((l) => l());
};
const subscribeRailGuide = (l: () => void) => {
  railGuideListeners.add(l);
  return () => void railGuideListeners.delete(l);
};

let railHome: PipHomeProps | null = null;
const railHomeListeners = new Set<() => void>();
const HOME_KEYS = ['latest', 'latestLine', 'busy', 'emptyScreen', 'applying', 'planDone'] as const;
const setRailHome = (p: PipHomeProps | null) => {
  const prev = railHome;
  railHome = p;
  // The callbacks are new each render and read at click time; only a change people can see re-renders the rail.
  const same =
    !!prev && !!p && prev.guide.id === p.guide.id && HOME_KEYS.every((k) => prev[k] === p[k]) &&
    prev.progress?.done === p.progress?.done && prev.progress?.total === p.progress?.total;
  if (!same && (prev || p)) railHomeListeners.forEach((l) => l());
};
const subscribeRailHome = (l: () => void) => {
  railHomeListeners.add(l);
  return () => void railHomeListeners.delete(l);
};

/** Rendered by the app on a computer: hands the rail "?" what its peek and state mark need. Draws nothing itself. */
export function PipRailHome(props: PipHomeProps) {
  useEffect(() => setRailHome(props));
  useEffect(() => () => setRailHome(null), []);
  return null;
}

export function RailGuideHelp() {
  const guide = useSyncExternalStore(subscribeRailGuide, () => railGuide, () => null);
  const phone = useShellBand() === 'phone';
  // No rail on the phone: render nothing there, so the header "?" stays the only [data-guide-help] (Rigel F1).
  if (!guide?.id || phone) return null;
  return <RailPip guide={guide} />;
}

function RailPip({ guide }: { guide: GuideInfo }) {
  const home = useSyncExternalStore(subscribeRailHome, () => railHome, () => null);
  const { panel } = useGuideUi();
  const state = usePipState(guide, { applying: home?.applying, planDone: home?.planDone });
  const lit = panel !== null;
  const name = guide.name ?? 'Pip';
  // The name says it is Pip and, while Pip is busy or done, what: the same words as pipName, never the mark's colour alone.
  const words = `.${pipName(name, state, home?.progress).replace(/^.*?your kwant guide\.| Open$/g, '')}`;
  const label = `Ask ${name} about kwant${words}`;
  return (
    <div className="relative" data-rail-pip={state}>
      {home && <PipPeek {...home} guide={guide} phone={false} />}
      <button
        type="button"
        aria-label={label}
        title={label}
        aria-expanded={lit}
        data-guide-help
        data-rail-help
        onClick={() => (lit ? closeGuidePanel() : openGuidePanel('help'))}
        className={`kw-rail-tile kw-rail-btn${lit ? ' kw-rail-on' : ''}`}
      >
        {/* Pip's own face with its mood (Oleks: "more cute, not just "?""); the phone header keeps the "?" glyph. */}
        <span aria-hidden="true" className="pointer-events-none grid place-items-center" data-rail-pip-face>
          <PipFace guide={guide} state={state} size={24} bare />
        </span>
        {RAIL_MARK[state] && (
          <span
            data-rail-pip-mark={state}
            aria-hidden="true"
            className={`absolute -right-[2px] -top-[2px] h-2.5 w-2.5 rounded-full shadow-[0_0_0_2px_var(--kw-rail-capsule)] ${RAIL_MARK[state]}`}
          />
        )}
      </button>
    </div>
  );
}

// ---------- the panel (Pip's DM) ----------

async function loadPipMessages(id: string): Promise<ChatMessage[]> {
  try {
    const res = await fetch(`/api/channels/${encodeURIComponent(id)}/messages`);
    if (!res.ok) return [];
    const out = await res.json();
    return Array.isArray(out) ? out : Array.isArray(out?.messages) ? out.messages : [];
  } catch {
    return [];
  }
}

export interface GuideLayerProps {
  guide: GuideInfo;
  phone: boolean;
  screen: GuideScreen;
  version: string | null;
  onOpenChat: () => void;
  /** Deletes Pip (bot_delete); an error line back, or null when done. */
  onRemove: () => Promise<string | null>;
}

const MY_BUBBLE = 'ml-auto w-fit max-w-[85%] rounded-[14px] rounded-br-[4px] bg-sky-800/60 px-3 py-2 text-ui leading-5 text-zinc-100';

/** A question on its way: its bubble shows at once, until the loaded messages have it. */
interface PendingQuestion {
  text: string;
  /** The messages already there when it was sent, so the same words asked before don't count as this one. */
  seen: Set<string>;
  /** Its id once the server took it (servers without one: matched by its words). */
  id?: string;
}
const hasArrived = (p: PendingQuestion, msgs: ChatMessage[]) =>
  msgs.some((m) => (p.id ? m.id === p.id : m.sender_role === 'user' && !p.seen.has(m.id) && m.text?.trim() === p.text));

/** The last send that failed, and the questions that couldn't go back in the box because other text was there. */
interface FailedSend {
  err: unknown;
  /** Oldest first. The error names the first one and "Send again" sends it: that is the only place they're kept. */
  held: string[];
  /** Sending again can't work and the box was taken, so a suggested question is only left in the strip. */
  inStrip?: boolean;
  /** Something else was sent since: one line, so on a short page the new bubble and its answer still have room. */
  small?: boolean;
}

const answering = (mood: string) => mood === 'thinking' || mood === 'working';
/** The gap between "sent" and Pip's turn starting; if no turn ever shows up, the chips come back after this. */
const TURN_START_MS = 8000;

function GuideConversation({ guide, screen, phone, version }: { guide: GuideInfo; screen: GuideScreen; phone: boolean; version: string | null }) {
  const id = guide.id as string;
  const mood = useKwantMood(id);
  const [msgs, setMsgs] = useState<ChatMessage[] | null>(null);
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  // PX-11: a failed send keeps the text and says so once, with one "Send again".
  const [failed, setFailed] = useState<FailedSend | null>(null);
  const problem = failed && notSentTo(failed.err, 'Pip', failed.held[0]);
  const oneLine = failed?.small ? stillNotSent(failed.held[0]) : null;
  const [pending, setPending] = useState<PendingQuestion | null>(null);
  // Sent, and Pip's turn hasn't started yet.
  const [waiting, setWaiting] = useState(false);
  // Pip's turn ran and its answer isn't loaded yet: "Reading the manual…" stays until it is on screen.
  const [owed, setOwed] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);
  const fieldRef = useRef<HTMLInputElement>(null);
  const moodRef = useRef(mood);
  moodRef.current = mood;
  const loads = useRef({ started: 0, shown: 0 });
  const refresh = useCallback(async () => {
    const n = ++loads.current.started;
    const at = moodRef.current;
    const list = await loadPipMessages(id);
    // A slower, older load never replaces a newer one.
    if (n < loads.current.shown) return;
    loads.current.shown = n;
    setMsgs(list);
    if (!answering(at)) setOwed(false);
  }, [id]);
  // Pip's turns change its mood; each change can mean a new answer.
  useEffect(() => void refresh(), [refresh, mood]);
  const send = async (prompt: string) => {
    const q = prompt.trim();
    if (!q || sending) return;
    setSending(true);
    // Sending something else leaves the questions that are still held, and their error, where they are.
    const others = failed?.held.filter((h) => h !== q) ?? [];
    setFailed(failed && others.length ? { ...failed, held: others, small: true } : null);
    setPending({ text: q, seen: new Set((msgs ?? []).map((m) => m.id)) });
    // A chip leaves a draft in the box alone.
    setText((now) => (now.trim() === q ? '' : now));
    try {
      const res = await fetch('/api/chat/send', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        // The screen the panel is about, so Pip can answer "Who answers here?" for it (pip-smarter P3).
        // The server reads it only for a turn to the space's Pip and never saves it into the message.
        body: JSON.stringify({
          kwant_id: id,
          channel_id: null,
          team_id: null,
          prompt: q,
          sender_id: 'PlayerHero',
          attachment_ids: [],
          guide_screen: guideScreenBody(screen),
        }),
      });
      if (!res.ok) throw new Error(String(res.status));
      const sent = (await res.json().catch(() => null)) as { user_message_id?: unknown } | null;
      const sentId = typeof sent?.user_message_id === 'string' ? sent.user_message_id : undefined;
      setPending((p) => p && { ...p, id: sentId });
      setWaiting(true);
      await refresh();
    } catch (err) {
      setPending(null);
      const draft = !!fieldRef.current?.value.trim();
      if (!draft) setText(q);
      const held = !draft ? others : failed?.held.includes(q) ? failed.held : [...others, q];
      if (!held.length || notSentTo(err, 'Pip', held[0]).retry) setFailed({ err, held });
      // No "Send again" for this one: an earlier error that has it stays, and keeps this question too.
      else setFailed(failed && others.length ? { err: failed.err, held } : { err, held: [], inStrip: true });
    } finally {
      setSending(false);
    }
  };
  const sendAgain = () => {
    // The button goes away with its error: keep focus in the panel. Not in the field on the phone, where that would
    // open the keyboard over the answer.
    const field = fieldRef.current;
    (phone ? field?.closest<HTMLElement>('[data-guide-panel]') : field)?.focus({ preventScroll: true });
    void send(failed?.held[0] ?? text);
  };
  const recent = (msgs ?? []).filter((m) => m.sender_role !== 'system' && m.text?.trim()).slice(-12);
  const coming = pending && !hasArrived(pending, msgs ?? []) ? pending : null;
  const turnOn = answering(mood);
  if (turnOn && !owed) setOwed(true);
  useEffect(() => {
    if (!waiting) return;
    if (turnOn || mood === 'needs_you') return setWaiting(false);
    const t = setTimeout(() => setWaiting(false), TURN_START_MS);
    return () => clearTimeout(t);
  }, [waiting, turnOn, mood]);
  const last = coming ? null : recent[recent.length - 1];
  const answered = last?.sender_role === 'kwant';
  const reading = sending || turnOn || (owed && mood !== 'needs_you') || (waiting && !answered);
  const { hosted } = useHosted();
  // Next to the box, never in the conversation. Not while Pip answers, nor while it waits for the person: a tapped
  // question would be taken as their answer. Not beside a failed send either: on a short page (a phone with its
  // keyboard open) the two together push the box out of view.
  const asked = [...recent.filter((m) => m.sender_role === 'user').map((m) => m.text), coming?.text ?? '', text];
  const chips = msgs === null || reading || mood === 'needs_you' || (failed && !failed.inStrip) ? [] : chipsLeft(questionsFor(screen, hosted), asked);
  const hasChips = chips.length > 0;
  const newest = coming ? coming.text : last ? `${last.id}:${last.text.length}` : '';
  // The newest message stays in view, also when the strip below takes or gives back its room. An answer taller than
  // the panel starts at its first line, not its last.
  useLayoutEffect(() => {
    const el = listRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
    const answer = answered && !reading ? el.querySelector('[data-guide-message]:last-child') : null;
    const above = answer ? el.getBoundingClientRect().top + 12 - answer.getBoundingClientRect().top : 0;
    if (above > 0) el.scrollTop -= above;
  }, [newest, answered, reading, hasChips, failed]);
  return (
    <>
      <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto" aria-live="polite" data-guide-messages>
        {msgs === null && (
          <div className="grid h-[88px] place-items-center text-zinc-400">
            <Loader2 size={18} className="motion-safe:animate-spin" aria-label="Loading" />
          </div>
        )}
        {/* The space around the messages is in here, so on a short page the list can give all its room to the box. */}
        <div className="space-y-3 px-4 py-3">
          {recent.map((m) =>
            m.sender_role === 'user' ? (
              <div key={m.id} className={MY_BUBBLE} data-guide-message="user">
                {m.text}
              </div>
            ) : (
              <div key={m.id} className="flex items-start gap-2" data-guide-message="pip">
                <ModernAvatar role="guide" name={guide.name ?? 'Pip'} kwantId={id} size={28} modelBadge={false} face="plain" />
                <div className="min-w-0 flex-1 rounded-[14px] rounded-tl-[4px] border border-hairline bg-surface-raised px-3 py-2 text-ui leading-5 text-zinc-100">
                  <MarkdownRenderer content={m.text} />
                </div>
              </div>
            ),
          )}
          {coming && (
            <div className={MY_BUBBLE} data-guide-message="user" data-guide-pending>
              {coming.text}
            </div>
          )}
          {reading && <p className="text-meta text-sky-200" data-guide-reading>Reading the manual…</p>}
        </div>
      </div>
      <form
        className="shrink-0 border-t border-hairline px-3 pb-3 pt-2"
        onSubmit={(e) => {
          e.preventDefault();
          void send(text);
        }}
      >
        {hasChips && (
          <ScrollRow
            role="group"
            aria-label="Suggested questions"
            data-guide-chips
            className={phone ? 'kw-scroll-row -mx-3 mb-2 flex gap-2 overflow-x-auto px-3 py-0.5' : 'mb-2 flex flex-wrap gap-1.5'}
          >
            {chips.map((q) => (
              <button
                key={q}
                type="button"
                onClick={() => {
                  // The strip goes away while Pip answers: keep focus in the panel, on the field.
                  fieldRef.current?.focus({ preventScroll: true });
                  void send(q);
                }}
                className={`rounded-full border border-sky-800 bg-sky-500/10 text-left text-sky-200 hover:bg-sky-500/20 focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-sky-300 ${
                  phone ? 'min-h-[44px] shrink-0 whitespace-nowrap px-3.5 text-ui' : 'min-h-[30px] max-w-full px-2.5 text-meta'
                }`}
              >
                {q}
              </button>
            ))}
          </ScrollRow>
        )}
        {problem && (
          <Message
            tone={problem.tone}
            problem="pip-send"
            head={oneLine ?? problem.head}
            why={oneLine ? undefined : problem.why}
            details={oneLine ? undefined : problem.raw}
            action={problem.retry ? { label: 'Send again', busy: sending, busyLabel: 'Send again', onClick: sendAgain } : undefined}
            // The button sits beside the words, on the phone too, and a long question stops at three lines.
            className={oneLine ? 'mb-2 !flex-nowrap [overflow-wrap:anywhere] [&>.kw-msg-act]:!w-auto [&_.kw-msg-head]:line-clamp-3' : 'mb-2'}
          />
        )}
        <div className="flex items-center gap-2 rounded-[12px] border border-hairline-strong bg-surface-main pl-3 pr-1.5 focus-within:border-sky-700">
          <input
            ref={fieldRef}
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              // The question that failed was in the box and is now deleted: nothing left to send again.
              if (!e.target.value.trim() && !failed?.held.length) setFailed(null);
            }}
            placeholder="Ask anything about kwant…"
            aria-label="Ask Pip"
            className={`min-w-0 flex-1 bg-transparent text-ui text-zinc-100 placeholder:text-zinc-500 focus:outline-none ${phone ? 'h-11' : 'h-10'}`}
          />
          <button type="submit" aria-label="Send" disabled={!text.trim() || sending} className="grid h-8 w-8 place-items-center rounded-lg bg-sky-700 text-white disabled:opacity-40">
            <ArrowUp size={16} aria-hidden="true" />
          </button>
        </div>
        <p className="mt-1.5 text-meta text-zinc-500">Answers come from the kwant{version ? ` ${version}` : ''} manual{hosted ? '' : ' on this computer'}.</p>
      </form>
    </>
  );
}

function GuidePanel({ guide, phone, screen, version, onOpenChat }: GuideLayerProps & { from: PanelFrom }) {
  const ref = useRef<HTMLDivElement>(null);
  const { menu } = useGuideUi();
  const [shown, setShown] = useState(reducedMotion());
  useEffect(() => {
    const r = requestAnimationFrame(() => setShown(true));
    return () => cancelAnimationFrame(r);
  }, []);
  useEscapeLayer(ref, true, closeGuidePanel, { modal: phone });
  const slide = useSheetSlide(ref, phone, closeGuidePanel);
  useEffect(() => {
    ref.current?.querySelector<HTMLInputElement>('input')?.focus({ preventScroll: true });
  }, []);
  const name = guide.name ?? 'Pip';
  const place =
    phone
      ? 'fixed inset-x-0 bottom-0 max-h-[88vh] rounded-t-[20px] border-t border-sky-800'
      : 'fixed right-0 top-0 h-full w-[380px] border-l border-sky-800';
  const header = (
    <div {...slide} className="flex shrink-0 items-center gap-2.5 border-b border-hairline px-4 py-3">
      <ModernAvatar role="guide" name={name} kwantId={guide.id ?? undefined} size={36} modelBadge={false} />
      <div className="min-w-0 flex-1">
        <h2 className="text-body font-bold leading-5 text-zinc-100">{name}</h2>
        <p className="truncate text-meta leading-4 text-zinc-400">About: {screen.path.join(' › ') || 'kwant'}</p>
      </div>
      <div className="relative">
        <button
          type="button"
          aria-label="Pip menu"
          aria-haspopup="menu"
          aria-expanded={menu === 'panel'}
          data-pip-menu-button
          onClick={() => setUi({ menu: menu === 'panel' ? null : 'panel' })}
          className={`grid place-items-center rounded-lg text-zinc-400 hover:bg-ink/5 hover:text-zinc-100 ${phone ? 'h-11 w-11' : 'h-8 w-8'}`}
        >
          <MoreHorizontal size={18} aria-hidden="true" />
        </button>
        {menu === 'panel' && <PipMenu phone={phone} onOpenChat={() => { closeGuidePanel(); onOpenChat(); }} onClose={() => setUi({ menu: null })} className="absolute right-0 top-[calc(100%+8px)]" />}
      </div>
      <button type="button" aria-label="Close" onClick={closeGuidePanel} className={`grid place-items-center rounded-lg text-zinc-400 hover:bg-ink/5 hover:text-zinc-100 ${phone ? 'h-11 w-11' : 'h-8 w-8'}`}>
        <X size={18} aria-hidden="true" />
      </button>
    </div>
  );
  const panel = (
    <div
      ref={ref}
      role="dialog"
      aria-modal={phone || undefined}
      aria-label={`${name}, your kwant guide`}
      data-guide-panel={phone ? 'sheet' : 'right'}
      className={`${place} z-50 flex flex-col overflow-hidden bg-surface-side shadow-raised transition-[opacity,transform] duration-[160ms] ease-[var(--kw-ease)] motion-reduce:transition-none ${
        shown ? 'translate-y-0 opacity-100' : 'translate-y-2 opacity-0'
      }`}
    >
      {phone && <SheetHandle slide={slide} />}
      {header}
      <p className="shrink-0 px-4 pt-2 text-meta text-zinc-400">Pip sees which screen you're on, nothing else.</p>
      <GuideConversation guide={guide} screen={screen} phone={phone} version={version} />
    </div>
  );
  if (!phone) return panel;
  return (
    <>
      <div className="fixed inset-0 z-50 bg-scrim" aria-hidden="true" onClick={closeGuidePanel} />
      {panel}
    </>
  );
}

const DIALOG_BTN = 'min-h-[40px] rounded-lg px-4 text-ui focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300';

function RemovePipDialog({ name, onRemove }: { name: string; onRemove: () => Promise<string | null> }) {
  const ref = useRef<HTMLDivElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const close = () => {
    setUi({ confirm: false });
    returnFocus(confirmOpener);
  };
  useEscapeLayer(ref, true, close, { modal: true });
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[data-cancel]')?.focus();
  }, []);
  const go = async () => {
    setBusy(true);
    setError(null);
    const err = await onRemove();
    setBusy(false);
    if (err) setError(err);
    else setUi({ confirm: false, panel: null, menu: null });
  };
  return (
    <div className="fixed inset-0 z-[60] grid place-items-center bg-scrim p-4">
      <div ref={ref} role="alertdialog" aria-modal="true" aria-labelledby="pip-remove-title" aria-describedby="pip-remove-text" tabIndex={-1} className="w-full max-w-[400px] rounded-2xl border border-hairline-strong bg-surface-overlay p-5 shadow-raised">
        <h2 id="pip-remove-title" className="text-body font-semibold text-zinc-100">Remove {name}?</h2>
        <p id="pip-remove-text" className="mt-1.5 text-ui leading-5 text-zinc-300">It won't come back, and your chats with {name} are deleted too.</p>
        {error && <p role="alert" className="mt-2 text-ui text-bad">{error}</p>}
        <div className="mt-4 flex justify-end gap-2">
          <button type="button" data-cancel onClick={close} className={`${DIALOG_BTN} border border-hairline-strong text-zinc-100 hover:bg-ink/5`}>Keep {name}</button>
          <button type="button" disabled={busy} onClick={() => void go()} className={`${DIALOG_BTN} bg-bad-soft font-medium text-bad kw-hover-bad disabled:opacity-60`} data-pip-remove>
            {busy ? 'Removing…' : `Remove ${name}`}
          </button>
        </div>
      </div>
    </div>
  );
}

/** The panel or sheet and the remove dialog; rendered once by the app. */
export function GuideLayer(props: GuideLayerProps) {
  const { panel, confirm } = useGuideUi();
  // No guide (or it was removed): close whatever was open.
  useEffect(() => {
    if (!props.guide.id && (ui.panel || ui.menu || ui.confirm)) setUi({ panel: null, menu: null, confirm: false });
    setRailGuide(props.guide);
  }, [props.guide]);
  useEffect(() => () => setRailGuide(null), []);
  if (!props.guide.id) return null;
  return (
    <>
      {panel && <GuidePanel {...props} from={panel} />}
      {confirm && <RemovePipDialog name={props.guide.name ?? 'Pip'} onRemove={props.onRemove} />}
    </>
  );
}
