// The app shell: the spaces, the rail and space dialogs. Everything inside a space
// lives in <SpaceApp key={space.id}>, so switching remounts it: fresh state, a fresh event stream
// for the new space, and nothing from the old space can flash.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, Loader2 } from 'lucide-react';
import { SpaceApp, SpaceTarget } from './App';
import { SpaceView, sameView, viewAfterSpaceSwitch } from './nav';
import { ArchivedSpacesModal, NewSpaceModal, SpaceRail } from './components/Spaces';
import { RailGuideHelp } from './components/PipHome';
import { ToastHost } from './components/Toasts';
import { showToast } from './toastStore';
import { InstallHint } from './components/InstallHint';
import { AppErrorBoundary } from './components/AppErrorBoundary';
import { playSfx } from './audio/chiptune';
import {
  Space,
  eventsUrl,
  lastChat,
  lastSpace,
  parseSpacePath,
  pickSpace,
  rememberChat,
  rememberSpace,
  setCurrentSpace,
  spacePath,
  spacesApi,
} from './spaces';
import { NotifyEvent, TOAST_KINDS, browserNotifyEnabled, notificationPermission, shouldShowOsNotification } from './continuity';
import { cardFromQuery, goalFromQuery, goalOfNotification, isNotificationOpen, placeOfQuery, pluginsFromQuery, resyncPushOnLoad, showDeviceNotification, spaceTargetOfNotification, targetFromQuery } from './push';
import { openGoalOnBoard } from './goals';
import { wantServerBots } from './deviceLink';
import { keepStreamOpen } from './connection';
import { READ_LIMIT_MS, readWithin } from './readWithin';
import { requestSpendStopFocus } from './spendStop';

const INBOX_NEW: SpaceView = { kind: 'inbox', tab: 'new' };

const POLL_MS = 15000;

/** What the start screen says when the spaces didn't come and the server gave no reason. POLL_MS is its "15 seconds". */
const NO_ANSWER = 'kwant isn’t answering. It tries again by itself every 15 seconds.';

export const App: React.FC<{ readLimit?: number }> = ({ readLimit = READ_LIMIT_MS }) => {
  const [spaces, setSpaces] = useState<Space[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [currentId, setCurrentId] = useState<string | null>(null);
  // Where to land in the space being opened (a link, a notification, the last chat there).
  const [target, setTarget] = useState<SpaceTarget | null>(null);
  const [creating, setCreating] = useState<Space[] | null>(null);
  // Where the next space opens instead of a chat: its address (/inbox, /settings/accounts…), or
  // Accounts right after "Add accounts next".
  const [startView, setStartView] = useState<SpaceView | null>(null);
  // A view for the open space to show: the rail's gear, Back and Forward.
  const [viewRequest, setViewRequest] = useState<{ view: SpaceView | null; seq: number } | null>(null);
  const requestView = useCallback((view: SpaceView | null) => setViewRequest((r) => ({ view, seq: (r?.seq ?? 0) + 1 })), []);
  // The view the open space shows (null: a chat), as last reported.
  const viewRef = useRef<SpaceView | null>(null);
  // The open chat, the address to return to when the view closes.
  const chatRef = useRef<SpaceTarget | null>(null);
  const [showArchived, setShowArchived] = useState(false);
  const currentRef = useRef(currentId);
  currentRef.current = currentId;

  /** Opens a space: the request scope changes before the new space renders. */
  const open = useCallback((id: string, to?: SpaceTarget | null, replace = false, view: SpaceView | null = null) => {
    const t = to ?? lastChat(id) ?? null;
    setStartView(view);
    setViewRequest(null);
    viewRef.current = view;
    chatRef.current = t;
    setCurrentSpace(id);
    rememberSpace(id);
    setTarget(t);
    setCurrentId(id);
    const path = spacePath(id, t ?? undefined, view ?? undefined);
    if (window.location.pathname !== path) {
      if (replace) window.history.replaceState(null, '', path);
      else window.history.pushState(null, '', path);
    }
  }, []);

  // The first good answer opens the space in the address, then the last one used, then Default. That can be a later
  // answer than the first request's, and it happens once.
  const opened = useRef(false);
  const openFirst = useCallback((list: Space[]) => {
    if (opened.current) return;
    // A notification's `/?space=…&channel=…` link counts as the chat's own address.
    const q = targetFromQuery(window.location.search);
    // A notification about no bot (`?notify=<kind>`): the spending stop opens Needs you on it, any
    // other kind opens home, in the last space used. The query goes from the address either way, so
    // a reload doesn't open it again.
    if (q?.notify) {
      const s = pickSpace(list, q.spaceId, lastSpace());
      if (!s) return;
      opened.current = true;
      const stop = placeOfQuery(q.notify) === 'spend_stop';
      if (stop) requestSpendStopFocus();
      open(s.id, null, true, stop ? INBOX_NEW : null);
      if (window.location.search) window.history.replaceState(null, '', window.location.pathname);
      return;
    }
    // mac-link: the Mac app's Choose bots. The page takes the server; a reload stays on the page without the sheet.
    const serverId = q ? null : pluginsFromQuery(window.location.search);
    if (serverId) {
      const s = pickSpace(list, parseSpacePath(window.location.pathname).spaceId, lastSpace());
      if (!s) return;
      opened.current = true;
      wantServerBots(serverId);
      open(s.id, null, true, { kind: 'plugins' });
      if (window.location.search) window.history.replaceState(null, '', window.location.pathname);
      return;
    }
    // The chat's own address with `?live=1` opens its live panel too, as `/live` does (W-L11)
    const routed = parseSpacePath(window.location.pathname);
    const liveFlag = (routed.channelId || routed.botId) && new URLSearchParams(window.location.search).get('live') === '1';
    const route = q
      ? { spaceId: q.spaceId, channelId: q.channelId ?? undefined, botId: q.botId ?? undefined, live: q.live, threadId: q.threadId ?? undefined }
      : liveFlag ? { ...routed, live: true } : routed;
    const s = pickSpace(list, route.spaceId, lastSpace());
    if (!s) return;
    opened.current = true;
    const here = route.spaceId === s.id;
    // 0.8.1 F6: a notification's link names one of the bot's conversations and the card to show
    const cardId = (q ? q.cardId : cardFromQuery(window.location.search)) || undefined;
    const fromUrl =
      here && (route.channelId || route.botId || route.live)
        ? {
            channelId: route.channelId,
            botId: route.botId,
            ...(route.live ? { live: true } : {}),
            ...(route.botId && route.threadId ? { threadId: route.threadId } : {}),
            ...(cardId ? { cardId } : {}),
          }
        : null;
    // 34d: a goal notice's address (`?goal=<id>`) opens the space's Mission board with the goal's drawer. The bot's
    // chat stays the target, so with the board off it opens as before; a goal that is gone says so on the board.
    const goalId = here ? goalFromQuery(window.location.search) : null;
    // An old address (/away, /loose-ends, /connections…) opens its new place, rewritten in place.
    open(s.id, fromUrl, true, goalId ? { kind: 'board' } : here && 'view' in route ? route.view ?? null : null);
    if (goalId) openGoalOnBoard(goalId);
    // The card and the goal are shown once: a reload doesn't open them again
    if ((cardId || goalId) && window.location.search) window.history.replaceState(null, '', window.location.pathname);
  }, [open]);

  // Leaving the app stops every read of the spaces and its timer.
  const leaving = useRef(new AbortController());
  useEffect(() => {
    const left = new AbortController();
    leaving.current = left;
    return () => left.abort();
  }, []);

  // Each read of the spaces has a number. `shown` is the newest one on screen: an older answer that comes late doesn't
  // replace it. `waitingFor` is the one "Loading…" stands for: an older one that fails doesn't end it.
  const asked = useRef(0);
  const shown = useRef(0);
  const waitingFor = useRef(1);
  const reload = useCallback(async () => {
    const n = ++asked.current;
    let got: Space[] | string;
    try {
      got = await readWithin((...a) => fetch(...a), readLimit, leaving.current.signal, (send) => spacesApi.list(send));
    } catch {
      got = NO_ANSWER;
    }
    if (typeof got === 'string') {
      if (n >= waitingFor.current && n > shown.current) setLoadError(got);
      return null;
    }
    if (n > shown.current) {
      shown.current = n;
      setSpaces(got);
      setLoadError(null);
      openFirst(got);
    }
    return got;
  }, [readLimit, openFirst]);

  useEffect(() => {
    reload();
  }, [reload]);

  // "Try again" leaves with the message, so focus first goes to the screen, which stays.
  const startScreen = useRef<HTMLDivElement | null>(null);
  const tryAgain = () => {
    startScreen.current?.focus();
    waitingFor.current = asked.current + 1;
    setLoadError(null);
    reload();
  };

  // Back and forward between spaces.
  useEffect(() => {
    const onPop = () => {
      const route = parseSpacePath(window.location.pathname);
      if (!route.spaceId || !spaces?.some((s) => s.id === route.spaceId)) return;
      const view = route.view ?? null;
      if (route.spaceId !== currentRef.current) {
        setCurrentSpace(route.spaceId);
        setTarget({ channelId: route.channelId, botId: route.botId, live: route.live, ...(route.threadId ? { threadId: route.threadId } : {}) });
        setStartView(view);
        setViewRequest(null);
        viewRef.current = view;
        setCurrentId(route.spaceId);
        return;
      }
      // Same space: Back from the Inbox or Settings goes back to the chat, and Forward again.
      if (!sameView(view, viewRef.current)) {
        viewRef.current = view;
        requestView(view);
      }
    };
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  }, [spaces, requestView]);

  // Unread counts for the other spaces.
  useEffect(() => {
    const t = setInterval(() => !document.hidden && reload(), POLL_MS);
    const onFocus = () => reload();
    window.addEventListener('focus', onFocus);
    return () => {
      clearInterval(t);
      window.removeEventListener('focus', onFocus);
    };
  }, [reload]);

  const switchTo = useCallback(
    (id: string, to?: SpaceTarget | null) => {
      if (id === currentRef.current && !to) return;
      playSfx('click');
      // A plain switch (rail, Ctrl/⌘ 1–9) keeps Settings open; a link to a chat opens that chat.
      open(id, to, false, to ? null : viewAfterSpaceSwitch(viewRef.current));
      reload();
    },
    [open, reload],
  );

  // A tap on another space's notification: its chat, or for a goal notice (34d) that space's Mission board with the
  // goal's drawer (the bot's chat when the board is off there).
  const goToNotified = useCallback(
    (sid: string, n: Parameters<typeof spaceTargetOfNotification>[0] & { goal_id?: string | null }) => {
      const goal = goalOfNotification(n);
      if (!goal) return switchTo(sid, spaceTargetOfNotification(n));
      playSfx('click');
      open(sid, spaceTargetOfNotification(n), false, { kind: 'board' });
      openGoalOnBoard(goal);
      reload();
    },
    [switchTo, open, reload],
  );

  // Ctrl/⌘ 1–9 switches spaces.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      const n = Number(e.key);
      if (!Number.isInteger(n) || n < 1 || n > 9) return;
      const s = spaces?.[n - 1];
      if (!s) return;
      e.preventDefault();
      switchTo(s.id);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [spaces, switchTo]);

  // Notifications from the other spaces: the open space's own stream only carries its events.
  const activeCount = spaces?.length ?? 0;
  useEffect(() => {
    if (activeCount < 2) return;
    const onMessage = (e: MessageEvent) => {
      if (typeof e.data !== 'string' || !e.data.includes('otify')) return;
      try {
        const event = JSON.parse(e.data);
        if (event.type !== 'notify' && event.type !== 'Notify') return;
        const n = event.data as NotifyEvent;
        const sid = n.space_id ?? event.space_id;
        if (!sid || sid === currentRef.current) return;
        const name = n.space_name ?? 'another space';
        const go = () => goToNotified(sid, n);
        reload();
        if (!document.hidden && (TOAST_KINDS as string[]).includes(n.kind)) {
          showToast({ tone: 'news', position: 'top', title: n.title, detail: n.body, action: { label: `Open in ${name}`, onClick: go } });
          return;
        }
        if (!shouldShowOsNotification({ enabled: browserNotifyEnabled(), permission: notificationPermission(), hidden: document.hidden, kind: n.kind })) return;
        showDeviceNotification({ ...n, space_id: sid }, go).catch(() => undefined);
      } catch {
        // not an event we know
      }
    };
    // N8: reopened after a proxy's 502 like the open space's stream (App.tsx), so other spaces' alerts keep coming
    // without a reload. The sign-in check stays with App.tsx's stream, which already sends a signed-out browser away.
    const kept = keepStreamOpen({
      open: () => {
        const sse = new EventSource(eventsUrl(null));
        sse.onmessage = onMessage;
        return sse;
      },
      onOpen: () => undefined,
      onError: () => undefined,
    });
    return () => kept.dispose();
  }, [activeCount, goToNotified, reload]);

  // A tap on a notification from another space (sw.js posts it): switch there. The open space's
  // own are SpaceApp's, which can also open a question or browser step.
  useEffect(() => {
    const sw = 'serviceWorker' in navigator ? navigator.serviceWorker : null;
    if (!sw) return;
    const onMessage = (e: MessageEvent) => {
      const m = e.data;
      if (!isNotificationOpen(m) || !m.space_id || m.space_id === currentRef.current) return;
      if (!spaces?.some((s) => s.id === m.space_id)) return;
      goToNotified(m.space_id, m);
    };
    sw.addEventListener('message', onMessage);
    return () => sw.removeEventListener('message', onMessage);
  }, [spaces, goToNotified]);

  // Re-tell the server about this device's push subscription (it drops one the push service
  // rejected, or on sign-out), once per load.
  useEffect(() => {
    resyncPushOnLoad().catch(() => undefined);
  }, []);

  // The read New space is waiting for. One at a time: a second one would open the window again after it was closed.
  const opening = useRef<AbortController | null>(null);
  useEffect(() => () => opening.current?.abort(), []);
  const openCreate = useCallback(() => {
    playSfx('click');
    if (opening.current) return;
    const left = new AbortController();
    opening.current = left;
    const show = (archived: Space[]) => {
      opening.current = null;
      setCreating([...(spaces ?? []), ...archived]);
    };
    // Archived spaces keep their names and colours, so they count as taken. Without them the window still opens.
    readWithin((...a) => fetch(...a), readLimit, left.signal, (send) => spacesApi.archived(send)).then(show, () => show([]));
  }, [spaces, readLimit]);

  const current = spaces?.find((s) => s.id === currentId) ?? null;

  if (!spaces || !current) {
    return (
      <div ref={startScreen} tabIndex={-1} className="h-[var(--kwnt-app-height,100dvh)] w-screen flex items-center justify-center p-4 bg-zinc-950 text-zinc-400 text-meta outline-none">
        {loadError ? (
          <div role="alert" className="flex flex-col items-center gap-3 min-w-0 max-w-md">
            <p className="max-w-full break-words text-balance text-center text-bad">
              <AlertTriangle size={14} className="mr-1 inline align-[-0.15em]" aria-hidden="true" /> {loadError}
            </p>
            <button type="button" onClick={tryAgain} className="px-3 py-1.5 max-md:min-h-[44px] rounded-lg bg-zinc-800 text-zinc-200 hover:bg-zinc-700">
              Try again
            </button>
          </div>
        ) : spaces && spaces.length === 0 ? (
          <p>No spaces yet.</p>
        ) : (
          <p role="status" className="flex items-center gap-2">
            <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> Loading…
          </p>
        )}
      </div>
    );
  }

  return (
    <div className="kw-canvas h-[var(--kwnt-app-height,100dvh)] w-screen flex flex-col text-zinc-100 overflow-hidden font-sans pt-[env(safe-area-inset-top)] pl-[env(safe-area-inset-left)] pr-[env(safe-area-inset-right)]">
      <a
        href="#main-pane"
        data-skip-link
        className="sr-only focus:not-sr-only focus:fixed focus:top-[calc(env(safe-area-inset-top)_+_0.5rem)] focus:left-[calc(env(safe-area-inset-left)_+_0.5rem)] focus:z-50 focus:rounded-lg focus:bg-sky-500 focus:px-3 focus:py-2 focus:text-ui focus:font-semibold focus:text-zinc-950 focus:outline-none focus:ring-2 focus:ring-sky-200 focus:shadow-raised"
        onClick={(e) => {
          e.preventDefault();
          // A waiting card (an approval or question) wins over the plain conversation pane: it's
          // what the skip link is for most of the time (Ada: Shift+Tab from the composer already
          // reaches it, so this is just a fast way there from the top).
          const target =
            document.querySelector<HTMLElement>('[data-needs-you-strip]') ?? document.querySelector<HTMLElement>('[data-main-pane]');
          target?.focus({ preventScroll: true });
          target?.scrollIntoView?.({ block: 'start' });
        }}
      >
        Skip to conversation
      </a>
      {/* new-look-layers 1a: the rail and the space's panes float on the canvas, the shell gap between them */}
      <div className="kw-desk-row flex-1 min-h-0 flex">
        <SpaceRail spaces={spaces} currentId={current.id} onSwitch={switchTo} onCreate={openCreate} onOpenAppSettings={() => requestView({ kind: 'settings', scope: 'app' })} help={<RailGuideHelp />} />
        {/* #1301: a crash inside the space shows a line and Reload here; the rail still switches spaces. */}
        <AppErrorBoundary resetKey={current.id}>
        <SpaceApp
          key={current.id}
          space={current}
          spaces={spaces}
          initialTarget={target}
          initialView={startView}
          viewRequest={viewRequest}
          onViewChange={(v) => {
            const kindChanged = (v?.kind ?? null) !== (viewRef.current?.kind ?? null);
            viewRef.current = v;
            const path = spacePath(current.id, chatRef.current ?? lastChat(current.id) ?? undefined, v ?? undefined);
            if (window.location.pathname === path) return;
            // Opening or leaving the Inbox or Settings is a step Back undoes; moving between their tabs isn't.
            if (kindChanged) window.history.pushState(null, '', path);
            else window.history.replaceState(null, '', path);
          }}
          onSwitchSpace={switchTo}
          onCreateSpace={openCreate}
          onOpenArchived={() => setShowArchived(true)}
          onSpacesChanged={reload}
          onSpaceArchived={(s) => {
            reload().then((list) => {
              const next = list?.find((x) => x.is_default) ?? list?.[0];
              if (next) open(next.id);
            });
            showToast({ tone: 'ok', position: 'top', key: `archived:${s.id}`, title: `${s.name} is archived`, detail: 'Its routines are paused. Restore it from Archived spaces.' });
          }}
          onChatChange={(t) => {
            rememberChat(current.id, t);
            chatRef.current = t;
            // The Inbox or Settings keeps its own address over the chat underneath.
            if (viewRef.current) return;
            const path = spacePath(current.id, t);
            if (window.location.pathname !== path) window.history.replaceState(null, '', path);
          }}
        />
        </AppErrorBoundary>
      </div>

      {creating && (
        <NewSpaceModal
          spaces={creating}
          onClose={() => setCreating(null)}
          onCreated={(s, addAccounts) => {
            setCreating(null);
            setSpaces((prev) => (prev ? [...prev, s] : [s]));
            open(s.id, null, false, addAccounts ? { kind: 'settings', scope: 'space', tab: 'apps', section: 'accounts' } : null);
            reload();
          }}
        />
      )}
      {showArchived && (
        <ArchivedSpacesModal
          onClose={() => setShowArchived(false)}
          onRestored={(s) => {
            setShowArchived(false);
            setSpaces((prev) => (prev ? [...prev.filter((x) => x.id !== s.id), s] : [s]));
            open(s.id, null);
            reload();
          }}
        />
      )}
      {/* The one toast host (SH-01): App pushes here too. */}
      <ToastHost />
      <InstallHint />
    </div>
  );
};
