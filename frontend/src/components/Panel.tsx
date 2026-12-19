import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { type LucideIcon, FolderOpen, Globe, ListChecks, Maximize2, Minimize2, Route, SquareTerminal, Wrench, X } from 'lucide-react';
import { PANEL_MIN, PANEL_STEP, PanelTab, clampPanelWidth, panelMax, savePanelWidth, savedPanelWidth } from '../panel';
import { playSfx } from '../audio/chiptune';

export const PANEL_TABS: Record<PanelTab, { label: string; Icon: LucideIcon }> = {
  work: { label: 'Work', Icon: Route },
  browser: { label: 'Browser', Icon: Globe },
  terminal: { label: 'Terminal', Icon: SquareTerminal },
  files: { label: 'Files', Icon: FolderOpen },
  sidetasks: { label: 'Side tasks', Icon: ListChecks },
  tools: { label: 'Tools', Icon: Wrench },
};

const iconBtn =
  'w-8 h-8 shrink-0 inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-ink/[0.06] transition-colors motion-reduce:transition-none cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400';

function useWindowWidth(): number {
  const [w, setW] = useState(() => (typeof window !== 'undefined' ? window.innerWidth : 1440));
  useEffect(() => {
    const on = () => setW(window.innerWidth);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  return w;
}

export interface PanelProps {
  /** Which space it is: the width is kept per space. */
  space?: string;
  tabs: readonly PanelTab[];
  tab: PanelTab;
  onTab: (tab: PanelTab) => void;
  /** Close it; the Panel hands focus back to the toggle itself. */
  onClose: () => void;
  /** The chat header's Panel toggle, where focus goes back on close. */
  toggleRef?: React.RefObject<HTMLButtonElement | null>;
  /** Goes up each time the person opens the Panel from the toggle: focus moves to the open tab. */
  focusRequest?: number;
  /** The person used the Panel (a tab, the handle, Enlarge): a panel a bot opened stays open. */
  onTouch?: () => void;
  /** Playing the close animation (a panel a bot opened closes itself in a moment). */
  closing?: boolean;
  /** new-look-composer C1: Hide chat (the Panel takes the whole width; the composer floats over it). Given by the
   *  chat, which keeps it per space; without it the Panel keeps its own state for this visit. */
  chatHidden?: boolean;
  onChatHidden?: (hidden: boolean) => void;
  /** While the chat is hidden: the floating composer's height, so the Panel's own end scrolls clear of it. */
  bottomRoom?: number;
  children: React.ReactNode;
}

/**
 * new-look B2b: the right Panel on desktop. One tab row (Browser, Terminal, Files, Side tasks), Hide chat (C1: the
 * Panel takes the whole width, the chat header steps aside, the composer floats over it; kept per space) and Close,
 * and a drag handle on its left edge. The width is kept per space, between 320 px and 60% of the window. Esc shows
 * the chat first, then closes. Closing shows the chat again too, so the next open starts beside it.
 */
export const Panel: React.FC<PanelProps> = ({ space, tabs, tab, onTab, onClose, toggleRef, focusRequest = 0, onTouch, closing = false, chatHidden, onChatHidden, bottomRoom = 0, children }) => {
  const winW = useWindowWidth();
  const [saved, setSaved] = useState(() => savedPanelWidth(space, typeof window !== 'undefined' ? window.innerWidth : undefined));
  useEffect(() => setSaved(savedPanelWidth(space, window.innerWidth)), [space]);
  // new-look-layers 1b: from 640 to 1023 the Panel is a floating sheet over main, 360 wide, with no resize handle.
  const sheet = winW < 1024;
  const width = clampPanelWidth(saved, winW);
  const max = panelMax(winW);
  const [drag, setDrag] = useState<{ x0: number; w0: number } | null>(null);
  // Rigel N1: a plain click on the handle (no move) keeps what was saved; the shown width may be clamped
  const dragMoved = useRef(false);
  const [ownHidden, setOwnHidden] = useState(false);
  const enlarged = chatHidden ?? ownHidden;
  const setEnlarged = (v: boolean) => {
    if (onChatHidden) onChatHidden(v);
    else setOwnHidden(v);
  };
  const hideBtn = useRef<HTMLButtonElement>(null);
  const rootRef = useRef<HTMLElement>(null);
  const tabRefs = useRef<Partial<Record<PanelTab, HTMLButtonElement | null>>>({});
  const ids = useId();
  const tabId = (t: PanelTab) => `${ids}-tab-${t}`;
  const bodyId = `${ids}-body`;

  const setWidth = useCallback(
    (w: number, keep: boolean) => {
      const next = clampPanelWidth(w, window.innerWidth);
      setSaved(next);
      if (keep) savePanelWidth(space, next);
    },
    [space],
  );

  useEffect(() => {
    if (focusRequest > 0) tabRefs.current[tab]?.focus();
    // Only a new request moves focus, never a tab change by itself
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusRequest]);

  const close = () => {
    playSfx('click');
    const wasHidden = enlarged;
    if (wasHidden) setEnlarged(false);
    onClose();
    // The header's toggle steps aside while the chat is hidden: then the chat (onChatHidden's owner) focuses it
    // after the render that brings it back.
    if (!(wasHidden && onChatHidden)) toggleRef?.current?.focus();
  };

  const pick = (t: PanelTab, focus = false) => {
    if (t !== tab) playSfx('click');
    onTouch?.();
    onTab(t);
    if (focus) tabRefs.current[t]?.focus();
  };

  const onTabKey = (e: React.KeyboardEvent) => {
    const i = tabs.indexOf(tab);
    const to =
      e.key === 'ArrowRight' ? tabs[(i + 1) % tabs.length] : e.key === 'ArrowLeft' ? tabs[(i - 1 + tabs.length) % tabs.length] : e.key === 'Home' ? tabs[0] : e.key === 'End' ? tabs[tabs.length - 1] : null;
    if (!to) return;
    e.preventDefault();
    pick(to, true);
  };

  const onHandleKey = (e: React.KeyboardEvent) => {
    // The handle is on the Panel's left edge: left makes it wider
    const by = e.key === 'ArrowLeft' ? PANEL_STEP : e.key === 'ArrowRight' ? -PANEL_STEP : null;
    if (by !== null) {
      e.preventDefault();
      onTouch?.();
      setWidth(width + by, true);
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      onTouch?.();
      setWidth(e.key === 'Home' ? PANEL_MIN : max, true);
    }
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    // Something of the pane's own (the enlarged page, Take over, an open menu or list) has Esc first. An open
    // disclosure (Archived) is not a menu: Esc still closes the Panel then.
    if (rootRef.current?.querySelector('[aria-modal="true"], [data-pane-enlarged], [role="menu"], [role="listbox"]')) return;
    const at = e.target as HTMLElement | null;
    if (at?.closest?.('[aria-haspopup][aria-expanded="true"]')) return;
    e.preventDefault();
    if (enlarged) {
      setEnlarged(false);
      hideBtn.current?.focus();
      return;
    }
    close();
  };

  return (
    <section
      ref={rootRef}
      data-panel=""
      data-panel-tab={tab}
      data-panel-enlarged={enlarged || undefined}
      data-pane-closing={closing || undefined}
      aria-label="Panel"
      onKeyDown={onKeyDown}
      data-panel-sheet={sheet && !enlarged ? '' : undefined}
      style={enlarged || sheet ? undefined : { width }}
      className={`${
        // new-look-layers 1a: Hide chat covers the main sheet but stops above its status bar (--kw-tail-h, ChatView).
        enlarged ? 'absolute inset-0 bottom-[var(--kw-tail-h,0px)] z-30 kw-pane' : sheet ? 'pnl-sheet absolute z-[45] overflow-hidden' : 'relative shrink-0 h-full kw-pane'
      } flex flex-col animate-in slide-in-from-right duration-200 transition-[transform,opacity] ease-out motion-reduce:transition-none motion-reduce:animate-none ${closing ? 'translate-x-4 opacity-0' : ''}`}
    >
      {!enlarged && !sheet && (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Panel width"
          aria-valuenow={width}
          aria-valuemin={PANEL_MIN}
          aria-valuemax={max}
          aria-valuetext={`${width} px`}
          tabIndex={0}
          data-panel-handle=""
          onKeyDown={onHandleKey}
          onPointerDown={(e) => {
            e.preventDefault();
            (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
            onTouch?.();
            dragMoved.current = false;
            setDrag({ x0: e.clientX, w0: width });
          }}
          onPointerMove={(e) => {
            if (!drag || e.clientX === drag.x0) return;
            dragMoved.current = true;
            setWidth(drag.w0 + (drag.x0 - e.clientX), false);
          }}
          onPointerUp={() => {
            if (!drag) return;
            setDrag(null);
            if (dragMoved.current) savePanelWidth(space, width);
          }}
          onPointerCancel={() => setDrag(null)}
          className="kw-gap-handle group absolute top-0 bottom-0 w-3 z-10 cursor-col-resize touch-none focus:outline-none"
        >
          {/* new-look-layers 1a: 12 px hit area centred in the gap, a 4 x 32 grip */}
          <span
            aria-hidden="true"
            data-drag={drag ? '' : undefined}
            className="kw-gap-grip absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 h-8 w-1 rounded-full"
          />
          {drag && (
            <span
              data-panel-readout=""
              className="absolute top-1/2 left-1/2 -translate-x-1/2 translate-y-3 whitespace-nowrap rounded-md bg-overlay px-2 py-1 text-meta font-medium text-zinc-100 shadow-panel border border-hairline tabular-nums"
            >
              {width} px · kept for this space
            </span>
          )}
        </div>
      )}

      <div className="h-12 shrink-0 flex items-center gap-1 px-2 border-b border-hairline rounded-t-[var(--kw-shell-radius)]">
        <div role="tablist" aria-label="Panel" className="kw-seg mr-auto inline-flex min-w-0 items-center overflow-x-auto [scrollbar-width:none]" onKeyDown={onTabKey}>
          {tabs.map((t) => {
            const { label, Icon } = PANEL_TABS[t];
            const on = t === tab;
            return (
              <button
                key={t}
                ref={(el) => {
                  tabRefs.current[t] = el;
                }}
                type="button"
                role="tab"
                id={tabId(t)}
                aria-selected={on}
                aria-controls={bodyId}
                aria-label={label}
                title={label}
                tabIndex={on ? 0 : -1}
                data-panel-tabbtn={t}
                onClick={() => pick(t)}
                className={`kw-raise h-[30px] shrink-0 inline-flex items-center gap-1.5 rounded-[9px] text-meta font-medium cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 ${
                  on ? 'kw-raise-on px-2.5' : 'w-8 justify-center text-zinc-400 hover:text-zinc-100'
                }`}
              >
                <Icon size={15} aria-hidden="true" />
                {on && <span className="whitespace-nowrap">{label}</span>}
              </button>
            );
          })}
        </div>
        {/* C1: Hide chat (icon) / Show chat (icon and word, as the mockup's chip). One button, so focus stays on it. */}
        <button
          ref={hideBtn}
          type="button"
          className={
            enlarged
              ? 'h-8 shrink-0 inline-flex items-center gap-1.5 px-2.5 rounded-lg border border-hairline-strong text-meta font-medium text-zinc-200 hover:text-zinc-100 hover:bg-ink/[0.06] transition-colors motion-reduce:transition-none cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400'
              : iconBtn
          }
          aria-label={enlarged ? 'Show chat' : 'Hide chat'}
          title={enlarged ? 'Show chat beside the Panel' : 'Hide chat: the Panel takes the whole width'}
          data-panel-enlarge=""
          data-panel-hide-chat={enlarged ? 'hidden' : 'shown'}
          onClick={() => {
            playSfx('click');
            onTouch?.();
            setEnlarged(!enlarged);
          }}
        >
          {enlarged ? <Minimize2 size={14} aria-hidden="true" /> : <Maximize2 size={15} aria-hidden="true" />}
          {enlarged && <span className="whitespace-nowrap">Show chat</span>}
        </button>
        <button type="button" className={iconBtn} aria-label="Close panel" title="Close" data-panel-close="" onClick={close}>
          <X size={15} aria-hidden="true" />
        </button>
      </div>

      <div
        id={bodyId}
        role="tabpanel"
        aria-labelledby={tabId(tab)}
        className="flex-1 min-h-0 flex flex-col overflow-hidden rounded-b-[var(--kw-shell-radius)]"
        style={enlarged && bottomRoom > 0 ? { paddingBottom: bottomRoom } : undefined}
        data-panel-body={tab}
      >
        {children}
      </div>
    </section>
  );
};
