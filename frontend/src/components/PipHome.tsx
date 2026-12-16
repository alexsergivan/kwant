// Pip's home (kg5, design autonomy/kwant-guide A.1–A.3, A.10): the nook at the bottom of the sidebar, the perch on the
// phone tab bar, the once-per-version peek, Pip's menu, the "?" (the phone header's; on desktop the rail's, only while
// the nook is not on screen: Pip hidden from the sidebar, or the sidebar folded; Pip is in one place at a time) and the
// guide panel (Pip's own DM, docked by the nook or on the right; a bottom sheet on the phone). No guide in this space (id null, or removed) means none of it
// renders.
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { CircleHelp, MoreHorizontal, X, ArrowUp, Loader2 } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { useKwantMood } from './AvatarMood';
import { MarkdownRenderer } from './MarkdownRenderer';
import type { ChatMessage } from './ChatView';
import { useEscapeLayer } from '../escape';
import { useShellBand } from '../shellBand';
import { Message } from './Message';
import { notSentTo, type PlainError } from '../plainWords';
import {
  type GuideInfo,
  type GuideScreen,
  guideScreenBody,
  type PipState,
  type PlanProgress,
  isPipHidden,
  peekDone,
  peekNow,
  peeksOff,
  pipLabel,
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

// ---------- what's open (one panel, one menu, one confirm for the whole app) ----------

export type PanelFrom = 'nook' | 'help';
interface GuideUi {
  panel: PanelFrom | null;
  menu: 'nook' | 'panel' | null;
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
// the nook or the "?" still on screen. Only when focus fell to <body> (the closed layer took it with it).
let panelOpener: HTMLElement | null = null;
let confirmOpener: HTMLElement | null = null;
const active = () => (typeof document === 'undefined' ? null : (document.activeElement as HTMLElement | null));
export function returnFocus(...first: Array<HTMLElement | null>): void {
  if (typeof window === 'undefined') return;
  // A timer, not useFocusAfterRender: this is a plain function called from the stores, and every target is already
  // on screen (the opener, the menu button, the nook or "?"); it only waits for the closing layer to unmount.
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

const LABEL_TONE: Record<PipState, string> = {
  idle: 'text-zinc-400',
  listening: 'text-sky-200',
  thinking: 'text-sky-200',
  working: 'text-sky-200',
  done: 'text-ok',
  needs_you: 'text-warn',
};

const NOOK_TONE: Record<PipState, string> = {
  idle: 'bg-surface-raised border-hairline-strong',
  listening: 'bg-sky-950 border-sky-700',
  thinking: 'bg-sky-950 border-sky-700',
  working: 'bg-sky-950 border-sky-700',
  done: 'bg-surface-raised border-[color-mix(in_srgb,var(--kw-ok)_35%,transparent)]',
  needs_you: 'bg-surface-raised border-[color-mix(in_srgb,var(--kw-warn)_40%,transparent)]',
};

const PERCH_RING: Record<PipState, string> = {
  idle: '',
  listening: 'ring-2 ring-sky-400 bg-sky-950',
  thinking: '',
  working: '',
  done: 'ring-1 ring-[color-mix(in_srgb,var(--kw-ok)_45%,transparent)]',
  needs_you: 'ring-1 ring-[color-mix(in_srgb,var(--kw-warn)_50%,transparent)]',
};

function PipFace({ guide, state, size }: { guide: GuideInfo; state: PipState; size: number }) {
  return (
    <ModernAvatar
      role="guide"
      name={guide.name ?? 'Pip'}
      kwantId={guide.id ?? undefined}
      size={size}
      mood={pipMood(state)}
      moodText=""
      modelBadge={false}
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
  const { hidden, noPeek } = usePipPrefs();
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
      className={`absolute z-30 rounded-[14px] border border-sky-800 bg-surface-overlay p-3 shadow-raised ${
        phone ? 'bottom-[60px] right-0 w-[260px]' : 'bottom-[calc(100%+8px)] left-3 right-3'
      }`}
    >
      <div className="flex items-start gap-2">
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
          <button type="button" className={`${btn} text-zinc-200 hover:bg-ink/5`} onClick={() => { done(); openGuidePanel('nook'); }}>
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
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>(MENU_ITEMS)?.focus();
    const away = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node) && !(e.target as Element).closest?.('[data-pip-menu-button]')) onClose();
    };
    window.addEventListener('pointerdown', away);
    return () => window.removeEventListener('pointerdown', away);
  }, [onClose]);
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
      {hidden ? (
        <button type="button" role="menuitem" className={item} onClick={() => { setPipHidden(false); onClose(); }}>
          <span className="text-ui text-zinc-100">{phone ? 'Show Pip here' : 'Show Pip in the sidebar'}</span>
          <span className={sub}>{phone ? 'Back on the tab bar' : 'Back at the bottom of the sidebar'}</span>
        </button>
      ) : (
        <button type="button" role="menuitem" className={item} onClick={() => { setPipHidden(true); closeGuidePanel(); onClose(); }}>
          <span className="text-ui text-zinc-100">{phone ? 'Hide Pip from here' : 'Hide Pip from the sidebar'}</span>
          <span className={sub}>{phone ? 'Still behind every “?”' : 'Then it’s the “?” in the rail'}</span>
        </button>
      )}
      <div className="my-1 h-px bg-hairline" aria-hidden="true" />
      <button
        type="button"
        role="menuitem"
        className={item}
        onClick={() => {
          // The panel closes under the dialog: focus comes back to the nook's "…", or what opened the panel.
          confirmOpener = ui.menu === 'nook' ? (ref.current?.parentElement?.querySelector<HTMLElement>('[data-pip-menu-button]') ?? null) : panelOpener;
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

// ---------- the nook (desktop) ----------

export interface PipHomeProps extends Omit<PeekProps, 'phone'> {
  onOpenChat: () => void;
  progress?: PlanProgress | null;
  applying?: boolean;
  planDone?: boolean;
}

export function PipNook(props: PipHomeProps) {
  const { guide, onOpenChat, progress, applying, planDone } = props;
  const { hidden } = usePipPrefs();
  const { panel, menu } = useGuideUi();
  const state = usePipState(guide, { applying, planDone });
  const nookRef = useRef<HTMLButtonElement>(null);
  if (!guide.id || hidden) return null;
  const name = guide.name ?? 'Pip';
  const on = panel === 'nook';
  return (
    <div className="relative shrink-0 px-3 pb-3 pt-2" data-pip-nook={state}>
      <NookShown />
      <PipPeek {...props} phone={false} />
      {menu === 'nook' && <PipMenu phone={false} onOpenChat={onOpenChat} onClose={() => setUi({ menu: null })} className="absolute bottom-[calc(100%+0px)] left-3" />}
      <div
        className={`flex min-h-[56px] items-center gap-2.5 rounded-[14px] border pl-2.5 pr-1.5 transition-colors duration-[160ms] ease-[var(--kw-ease)] motion-reduce:transition-none ${
          on ? 'bg-sky-950 border-sky-700' : NOOK_TONE[state]
        }`}
      >
        <button
          ref={nookRef}
          type="button"
          aria-label={pipName(name, state, progress)}
          aria-expanded={on}
          data-pip-open
          onClick={() => (on ? closeGuidePanel() : openGuidePanel('nook'))}
          className="flex min-w-0 flex-1 items-center gap-2.5 self-stretch rounded-[12px] text-left focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-300"
        >
          <PipFace guide={guide} state={state} size={36} />
          <span className="min-w-0">
            <span className="block text-ui font-semibold leading-5 text-zinc-100">{name}</span>
            <span className={`block truncate text-meta leading-4 ${LABEL_TONE[state]}`}>{pipLabel(state, progress)}</span>
          </span>
        </button>
        <button
          type="button"
          aria-label="Pip menu"
          aria-haspopup="menu"
          aria-expanded={menu === 'nook'}
          data-pip-menu-button
          onClick={() => setUi({ menu: menu === 'nook' ? null : 'nook' })}
          className="grid h-8 w-8 shrink-0 place-items-center rounded-lg text-zinc-400 hover:bg-ink/5 hover:text-zinc-100"
        >
          <MoreHorizontal size={18} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}

// ---------- the perch (phone) ----------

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

/** Bottom padding for a list that the nook or perch sits under (A.2 Lists). */
export const usePipPad = (guide: GuideInfo) => {
  const { hidden } = usePipPrefs();
  return !!guide.id && !hidden;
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

// new-look-layers 2: the rail's Help (direction.md rule 6). The rail lives outside the space, so the space's guide
// reaches it through this one-value store, set by GuideLayer. It opens the right-docked panel for the view on screen
// (GuideLayer's screen, e.g. settings/routines). Pip lives in one place at a time (Oleks, Dec 16): while the nook
// is on screen, it is the way in and the rail has no Help. When it is not (Pip hidden from the sidebar, or the sidebar
// folded: the narrow band, Hide sidebar, a mid-width Panel), this is the way in (Rigel F1 on #2282).
let railGuide: string | null = null;
const railGuideListeners = new Set<() => void>();
const setRailGuide = (id: string | null) => {
  if (railGuide === id) return;
  railGuide = id;
  railGuideListeners.forEach((l) => l());
};
const subscribeRailGuide = (l: () => void) => {
  railGuideListeners.add(l);
  return () => void railGuideListeners.delete(l);
};

let nooks = 0;
const nookListeners = new Set<() => void>();
const subscribeNooks = (l: () => void) => {
  nookListeners.add(l);
  return () => void nookListeners.delete(l);
};
/** Rendered inside the nook only: counts nooks on screen, so the rail's Help knows whether the nook is the way in. */
function NookShown() {
  useLayoutEffect(() => {
    nooks += 1;
    nookListeners.forEach((l) => l());
    return () => {
      nooks -= 1;
      nookListeners.forEach((l) => l());
    };
  }, []);
  return null;
}

export function RailGuideHelp() {
  const id = useSyncExternalStore(subscribeRailGuide, () => railGuide, () => null);
  const { panel } = useGuideUi();
  const nookShown = useSyncExternalStore(subscribeNooks, () => nooks > 0, () => false);
  const phone = useShellBand() === 'phone';
  // No rail on the phone: render nothing there, so the header "?" stays the only [data-guide-help] (Rigel F1).
  // On desktop only while the nook is not on screen; the nook is the way in otherwise.
  if (!id || phone || nookShown) return null;
  const lit = panel === 'help';
  return (
    <button
      type="button"
      aria-label="Help for this view"
      title="Help for this view"
      aria-expanded={lit}
      data-guide-help
      data-rail-help
      onClick={() => (lit ? closeGuidePanel() : openGuidePanel('help'))}
      className={`kw-rail-tile kw-rail-btn${lit ? ' kw-rail-on' : ''}`}
    >
      <CircleHelp size={20} aria-hidden="true" />
    </button>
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

function GuideConversation({ guide, screen, phone, version }: { guide: GuideInfo; screen: GuideScreen; phone: boolean; version: string | null }) {
  const id = guide.id as string;
  const mood = useKwantMood(id);
  const [msgs, setMsgs] = useState<ChatMessage[] | null>(null);
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  // PX-11: a failed send keeps the text and says so once, with one "Send again".
  const [error, setError] = useState<PlainError | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const refresh = useCallback(() => loadPipMessages(id).then(setMsgs), [id]);
  // Pip's turns change its mood; each change can mean a new answer.
  useEffect(() => void refresh(), [refresh, mood]);
  useLayoutEffect(() => {
    const el = listRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [msgs]);
  const send = async (prompt: string) => {
    const q = prompt.trim();
    if (!q || sending) return;
    setSending(true);
    setError(null);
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
      setText('');
      await refresh();
    } catch (err) {
      setError(notSentTo(err, 'Pip'));
    } finally {
      setSending(false);
    }
  };
  const recent = (msgs ?? []).filter((m) => m.sender_role !== 'system' && m.text?.trim()).slice(-12);
  const thinking = mood === 'thinking' || mood === 'working';
  const chips = questionsFor(screen);
  const fieldRef = useRef<HTMLInputElement>(null);
  return (
    <>
      <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto px-4 py-3" aria-live="polite" data-guide-messages>
        {msgs === null ? (
          <div className="grid h-16 place-items-center text-zinc-400">
            <Loader2 size={18} className="motion-safe:animate-spin" aria-label="Loading" />
          </div>
        ) : (
          <div className="space-y-3">
            {recent.map((m) =>
              m.sender_role === 'user' ? (
                <div key={m.id} className="ml-auto w-fit max-w-[85%] rounded-[14px] rounded-br-[4px] bg-sky-800/60 px-3 py-2 text-ui leading-5 text-zinc-100">
                  {m.text}
                </div>
              ) : (
                <div key={m.id} className="flex items-start gap-2">
                  <ModernAvatar role="guide" name={guide.name ?? 'Pip'} kwantId={id} size={28} modelBadge={false} face="plain" />
                  <div className="min-w-0 flex-1 rounded-[14px] rounded-tl-[4px] border border-hairline bg-surface-raised px-3 py-2 text-ui leading-5 text-zinc-100">
                    <MarkdownRenderer content={m.text} />
                  </div>
                </div>
              ),
            )}
            {thinking && <p className="text-meta text-sky-200">Reading the manual…</p>}
          </div>
        )}
        <div className={`flex flex-col gap-2 ${recent.length ? 'mt-4' : ''}`} data-guide-chips>
          {chips.map((q) => (
            <button
              key={q}
              type="button"
              disabled={sending}
              onClick={() => {
                // The chip may go disabled while it sends: keep focus in the panel, on the field.
                fieldRef.current?.focus({ preventScroll: true });
                void send(q);
              }}
              className={`w-fit max-w-full rounded-full border border-sky-800 bg-sky-500/10 px-3.5 text-left text-ui text-sky-200 hover:bg-sky-500/20 disabled:opacity-50 ${phone ? 'min-h-[44px]' : 'min-h-[34px]'}`}
            >
              {q}
            </button>
          ))}
        </div>
      </div>
      <form
        className="shrink-0 border-t border-hairline px-3 pb-3 pt-2"
        onSubmit={(e) => {
          e.preventDefault();
          void send(text);
        }}
      >
        {error && (
          <Message
            tone={error.tone}
            problem="pip-send"
            head={error.head}
            why={error.why}
            details={error.raw}
            className="mb-2"
            action={error.retry ? { label: 'Send again', busy: sending, busyLabel: 'Sending…', onClick: () => void send(text) } : undefined}
          />
        )}
        <div className="flex items-center gap-2 rounded-[12px] border border-hairline-strong bg-surface-main pl-3 pr-1.5 focus-within:border-sky-700">
          <input
            ref={fieldRef}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Ask anything about kwant…"
            aria-label="Ask Pip"
            className={`min-w-0 flex-1 bg-transparent text-ui text-zinc-100 placeholder:text-zinc-500 focus:outline-none ${phone ? 'h-11' : 'h-10'}`}
          />
          <button type="submit" aria-label="Send" disabled={!text.trim() || sending} className="grid h-8 w-8 place-items-center rounded-lg bg-sky-700 text-zinc-50 disabled:opacity-40">
            <ArrowUp size={16} aria-hidden="true" />
          </button>
        </div>
        <p className="mt-1.5 text-meta text-zinc-500">Answers come from the kwant{version ? ` ${version}` : ''} manual on this computer.</p>
      </form>
    </>
  );
}

function GuidePanel({ guide, phone, screen, version, onOpenChat, from }: GuideLayerProps & { from: PanelFrom }) {
  const ref = useRef<HTMLDivElement>(null);
  const { menu } = useGuideUi();
  const [shown, setShown] = useState(reducedMotion());
  useEffect(() => {
    const r = requestAnimationFrame(() => setShown(true));
    return () => cancelAnimationFrame(r);
  }, []);
  useEscapeLayer(ref, true, closeGuidePanel, { modal: phone });
  useEffect(() => {
    ref.current?.querySelector<HTMLInputElement>('input')?.focus({ preventScroll: true });
  }, []);
  const name = guide.name ?? 'Pip';
  const place =
    phone
      ? 'fixed inset-x-0 bottom-0 max-h-[88vh] rounded-t-[20px] border-t border-sky-800'
      : from === 'help'
        ? 'fixed right-0 top-0 h-full w-[380px] border-l border-sky-800'
        : 'fixed bottom-3 left-[330px] w-[440px] max-h-[calc(100vh-72px)] rounded-2xl border border-sky-800';
  const header = (
    <div className="flex shrink-0 items-center gap-2.5 border-b border-hairline px-4 py-3">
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
      data-guide-panel={phone ? 'sheet' : from === 'help' ? 'right' : 'docked'}
      className={`${place} z-50 flex flex-col overflow-hidden bg-surface-side shadow-raised transition-[opacity,transform] duration-[160ms] ease-[var(--kw-ease)] motion-reduce:transition-none ${
        shown ? 'translate-y-0 opacity-100' : 'translate-y-2 opacity-0'
      }`}
    >
      {phone && <div className="mx-auto mt-2 h-1 w-10 shrink-0 rounded-full bg-zinc-600" aria-hidden="true" />}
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
          <button type="button" disabled={busy} onClick={() => void go()} className={`${DIALOG_BTN} bg-bad-soft font-medium text-bad hover:bg-bad/25 disabled:opacity-60`} data-pip-remove>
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
    setRailGuide(props.guide.id ?? null);
  }, [props.guide.id]);
  useEffect(() => () => setRailGuide(null), []);
  if (!props.guide.id) return null;
  return (
    <>
      {panel && <GuidePanel {...props} from={panel} />}
      {confirm && <RemovePipDialog name={props.guide.name ?? 'Pip'} onRemove={props.onRemove} />}
    </>
  );
}
