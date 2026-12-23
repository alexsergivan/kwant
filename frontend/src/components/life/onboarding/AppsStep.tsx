// kwant Life "Get to know you" (G1j), step 4 "Your apps" (design.md "Apps" and "Tile states"; spec §5). One tile per
// server TILE, its meta copy from the server. Quick connect signs in on Composio in another tab; the no-account routes
// (a calendar link, Todoist's feed, any mailbox by IMAP) stay in the person's kwant. Life reads to learn; nothing goes
// out until the person taps Send.
import React, { useEffect, useId, useRef, useState } from 'react';
import { CalendarDays, CircleCheck, ExternalLink, Eye, KeyRound, Lock, Mail, RefreshCw, Send, Sparkles, StickyNote } from 'lucide-react';
import { KeyField, type KeyPhase } from '../../FindTool';
import { Sheet } from '../PrepSheets';
import { CalendarHelpSheet } from '../CalendarHelpSheet';
import { CALENDAR_WHY, LifeApiError, checkCalendarLink } from '../../../life/settings';
import { copyText } from '../../../copyText';
import { canWebShare } from '../../../pocketShare';
import {
  APP_GROUPS,
  GMAIL_NOTE,
  KEY_FIRST,
  MAX_PAGES,
  MORE_TILES,
  TRY_AGAIN,
  cantConnectWhy,
  failedView,
  guessImapHost,
  keyNeeded,
  keyProblem,
  keyRefused,
  linkStepsText,
  lettermark,
  mailboxSource,
  metaParts,
  onboardingSource,
  signInBy,
  toolkitOf,
  type NotionPage,
  type Onboarding,
  type Tile,
  type TileView,
} from '../../../life/onboarding';
import { useAfterRender } from '../../../focusAfterRender';
import { useBotsGrants, type BotsGrants } from './botsGrant';
import { BadMsg, Talk, Tick, Told, inputCls, useMoment } from './ui';
import type { StepProps } from './Steps';

const KEY_URL = 'https://dashboard.composio.dev';

/** The mockup's small mark beside each tile fact: eye for reads, paper plane for sends, key for who keeps the sign-in, lock for "stays". */
function metaIcon(part: string) {
  if (/^sends/i.test(part)) return Send;
  if (/sign-in/i.test(part)) return KeyRound;
  if (/^stays/i.test(part)) return Lock;
  return Eye;
}
const POLL_MS = 2000;
const POLL_FOR_MS = 10 * 60 * 1000;

type Picker = { tile: Tile; source?: string; after: (pages: string[], bots: boolean) => Promise<void> };

export function AppsStep({ spaceId, phone, headingRef, ob, setOb, only = false }: StepProps & { ob: Onboarding; setOb: (o: Onboarding) => void; /** Opened from Today for the apps alone: no later step shows what was found. */ only?: boolean }) {
  const [moment, play] = useMoment(phone ? 'think' : 'happy');
  const [view, setViewMap] = useState<Record<string, TileView>>({});
  const [why, setWhy] = useState<Record<string, string>>({});
  const [flip, setFlip] = useState<string | null>(null);
  const [keyFor, setKeyFor] = useState<Tile | null>(null);
  const [picker, setPicker] = useState<Picker | null>(null);
  const [tokenOpen, setTokenOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const afterRender = useAfterRender();
  const polls = useRef<Record<string, number>>({});
  const tabs = useRef<Record<string, Window | null>>({});

  useEffect(
    () => () => {
      Object.values(polls.current).forEach((t) => window.clearTimeout(t));
    },
    [],
  );

  const setView = (id: string, v: TileView | null) =>
    setViewMap((m) => {
      const n = { ...m };
      if (v) n[id] = v;
      else delete n[id];
      return n;
    });
  const say = (id: string, text: string | null) =>
    setWhy((m) => {
      const n = { ...m };
      if (text) n[id] = text;
      else delete n[id];
      return n;
    });
  const refresh = async () => {
    try {
      setOb(await onboardingSource.get(spaceId));
    } catch {
      /* the tile keeps what it shows; the next action reloads */
    }
  };
  const grants = useBotsGrants(
    spaceId,
    ob.tiles.filter((t) => t.kept === 'composio' && t.state === 'connected' && t.source_id).map((t) => t.source_id!),
    refresh,
  );
  const landed = async (t: Tile) => {
    setView(t.id, null);
    say(t.id, null);
    await refresh();
    setFlip(t.id);
    play('happy', 3000);
    window.setTimeout(() => setFlip((f) => (f === t.id ? null : f)), 900);
  };
  const stopPoll = (id: string) => {
    if (polls.current[id]) window.clearTimeout(polls.current[id]);
    delete polls.current[id];
  };

  /** A failed sign-in: only a closed or slow sign-in is Google's (or Notion's) doing, the rest is said as our own. */
  const failed = (t: Tile, e: unknown) => {
    const stopped = e instanceof LifeApiError && e.reason === 'not_connected';
    setView(t.id, stopped ? 'sign_in_stopped' : 'error');
    say(t.id, stopped ? 'Nothing was saved. This happens when the sign-in tab is closed early.' : cantConnectWhy(e));
  };

  /** After the sign-in: Notion asks which pages first, the others become a source at once. */
  const signedIn = async (t: Tile) => {
    if (t.id === 'notion') {
      setPicker({
        tile: t,
        after: async (pages, bots) => {
          const s = await onboardingSource.addSource(spaceId, { kind: t.kind, pages });
          await landed(t);
          // After the tile is connected, so the tile is there to say how the bots' part went.
          if (bots) void grants.set(s.id, true);
        },
      });
      return;
    }
    try {
      await onboardingSource.addSource(spaceId, { kind: t.kind });
      await landed(t);
    } catch (e) {
      if (keyRefused(e, ob)) return setView(t.id, 'key_refused');
      failed(t, e);
    }
  };

  const poll = (t: Tile, started: number) => {
    polls.current[t.id] = window.setTimeout(async () => {
      try {
        const s = await onboardingSource.status(spaceId, toolkitOf(t));
        if (s.connected) {
          stopPoll(t.id);
          await signedIn(t);
          return;
        }
      } catch (e) {
        if (keyRefused(e, ob)) {
          stopPoll(t.id);
          setView(t.id, 'key_refused');
          play(phone ? 'think' : 'happy');
          return;
        }
        /* keep waiting; a blip isn't a failed sign-in */
      }
      if (Date.now() - started > POLL_FOR_MS) {
        stopPoll(t.id);
        setView(t.id, 'sign_in_stopped');
        say(t.id, 'Nothing was saved. The sign-in took too long, so I stopped waiting.');
        play(phone ? 'think' : 'happy');
        return;
      }
      if (polls.current[t.id]) poll(t, started);
    }, POLL_MS);
  };

  /** Opens the tab in the click itself (a popup blocker lets that through), then points it at Composio. */
  const connect = async (t: Tile, tab?: Window | null) => {
    const reason = ob.can_quick_connect.reason;
    if (!tab && (reason === 'needs_key' || reason === 'needs_project_key')) {
      setKeyFor(t);
      return;
    }
    const w = tab ?? window.open('', '_blank');
    tabs.current[t.id] = w;
    setView(t.id, 'connecting');
    say(t.id, null);
    play('think');
    try {
      const { url } = await onboardingSource.link(spaceId, toolkitOf(t));
      if (w && !w.closed) {
        w.opener = null;
        w.location.href = url;
      } else {
        tabs.current[t.id] = window.open(url, '_blank', 'noopener');
      }
      stopPoll(t.id);
      polls.current[t.id] = 0;
      poll(t, Date.now());
    } catch (e) {
      w?.close();
      play(phone ? 'think' : 'happy');
      if (keyRefused(e, ob)) {
        // Signing in again can't help: only a new key does, so the key sheet opens at once.
        setView(t.id, 'key_refused');
        setKeyFor((k) => k ?? t);
        return;
      }
      const needs = keyNeeded(e);
      if (needs) {
        // The key was removed on another device while this page was open: ask for one, as if it was never there.
        setView(t.id, null);
        setOb({ ...ob, can_quick_connect: { mode: 'none', reason: needs } });
        setKeyFor((k) => k ?? t);
        void refresh();
        return;
      }
      failed(t, e);
    }
  };
  /** The button that opened the key sheet can be gone by the time it closes, so focus goes to the tile's button now. */
  const focusTile = (t: Tile) =>
    afterRender(() => {
      const tile = document.querySelector(`[data-ob-tile="${t.id}"]`);
      (tile?.querySelector<HTMLElement>('.kw-msg-act') ?? tile?.querySelector<HTMLElement>('button'))?.focus();
    });
  const cancel = (t: Tile) => {
    stopPoll(t.id);
    setView(t.id, null);
    play(phone ? 'think' : 'happy');
  };
  const reopen = async (t: Tile) => {
    try {
      const { url } = await onboardingSource.link(spaceId, toolkitOf(t));
      tabs.current[t.id] = window.open(url, '_blank', 'noopener');
    } catch {
      /* the status line stays; Cancel still works */
    }
  };

  const tiles = ob.tiles.filter((t) => t.group !== 'people');
  const quickNotion = tiles.some((t) => t.id === 'notion');
  const shown = tiles.filter((t) => !(t.id === 'notion_token' && quickNotion));
  const groupOf = (t: Tile) => (t.group === 'tasks' ? 'notes' : t.group);
  const main = shown.filter((t) => !MORE_TILES.has(t.id));
  const more = shown.filter((t) => MORE_TILES.has(t.id));
  const tokenTile = tiles.find((t) => t.id === 'notion_token');

  const tileProps = (t: Tile) => ({
    tile: t,
    view: view[t.id] ?? t.state,
    why: why[t.id] ?? null,
    flip: flip === t.id,
    phone,
    spaceId,
    only,
    onConnect: () => connect(t),
    onCancel: () => cancel(t),
    onReopen: () => reopen(t),
    onOpen: (v: TileView | null) => setView(t.id, v),
    onKey: () => setKeyFor(t),
    onLanded: () => landed(t),
    grants,
    onGone: async () => {
      setView(t.id, null);
      await refresh();
    },
    onSay: (text: string | null) => say(t.id, text),
    onToken: t.id === 'notion' && tokenTile ? () => setTokenOpen(true) : undefined,
    onPages:
      (t.id === 'notion' || t.id === 'notion_token') && t.source_id
        ? () =>
            setPicker({
              tile: t,
              source: t.id === 'notion_token' ? t.source_id : undefined,
              after: async (pages) => {
                await onboardingSource.patchSource(spaceId, t.source_id!, { pages });
                await landed(t);
              },
            })
        : undefined,
    onTokenTile: t.id === 'notion_token' ? () => setTokenOpen(true) : undefined,
  });

  return (
    <>
      <Talk ref={headingRef} moment={moment} phone={phone} title="Where does your life live?" sub="Connect what you use. I read to learn. Nothing goes out until you tap Send." />
      {ob.can_quick_connect.reason === 'cloud_off' ? (
        <Told icon={<Lock size={14} aria-hidden="true" />}>On kwant Cloud, Google connects by its private link for now.</Told>
      ) : null}
      {/* Said once for every app that needs it, not on each tile (Mira, "One voice"). */}
      {shown.some((t) => ['needs_key', 'needs_project_key'].includes(view[t.id] ?? t.state)) ? (
        <Told icon={<KeyRound size={14} aria-hidden="true" />}>{KEY_FIRST}</Told>
      ) : null}
      {/* One grid like Mira's 04-apps mockup (calendar, calendar link, Gmail, Notion), no group headings. */}
      <ul aria-label="Apps" className={phone ? 'grid grid-cols-[minmax(0,1fr)] gap-2.5' : 'grid grid-cols-2 items-stretch gap-2.5'}>
        {APP_GROUPS.flatMap((g) => main.filter((t) => groupOf(t) === g.key)).map((t) => (
          <li key={t.id} className="grid min-w-0 grid-cols-[minmax(0,1fr)]">
            <AppTile {...tileProps(t)} />
          </li>
        ))}
      </ul>
      {more.length ? (
        <details open={moreOpen} onToggle={(e) => setMoreOpen((e.target as HTMLDetailsElement).open)} className="group rounded-[var(--kw-r-lg)] ring-1 ring-inset ring-hairline-strong">
          <summary className="kw-focus flex min-h-[48px] cursor-pointer list-none items-center gap-2 rounded-[var(--kw-r-lg)] px-3.5 text-ui font-semibold text-ink [&::-webkit-details-marker]:hidden">
            More apps
            <span className="font-normal text-muted">Any mailbox, Todoist</span>
            <span aria-hidden="true" className="ml-auto text-muted transition-transform group-open:rotate-90 motion-reduce:transition-none">
              ›
            </span>
          </summary>
          <div className={`px-3 pb-3 ${phone ? 'grid grid-cols-[minmax(0,1fr)] gap-2.5' : 'grid grid-cols-2 items-start gap-2.5'}`}>
            {more.map((t) => (
              <AppTile key={t.id} {...tileProps(t)} />
            ))}
          </div>
        </details>
      ) : null}

      {keyFor ? (
        <KeySheet
          spaceId={spaceId}
          phone={phone}
          tile={keyFor}
          projectKey={ob.can_quick_connect.reason === 'needs_project_key'}
          refused={view[keyFor.id] === 'key_refused'}
          onClose={() => {
            setKeyFor(null);
            focusTile(keyFor);
          }}
          onSaved={async (tab) => {
            const t = keyFor;
            setKeyFor(null);
            // One key for every app: the others that were refused can connect now too.
            setViewMap((m) => Object.fromEntries(Object.entries(m).filter(([id, v]) => id === t.id || v !== 'key_refused')));
            await refresh();
            void connect(t, tab);
            focusTile(t);
          }}
          onLink={() => {
            setKeyFor(null);
            setView('calendar_link', 'link_open');
          }}
          onMailbox={() => {
            setKeyFor(null);
            setMoreOpen(true);
            setView('mailbox', 'imap_open');
          }}
        />
      ) : null}
      {picker ? <NotionPicker spaceId={spaceId} phone={phone} source={picker.source} onClose={() => setPicker(null)} onDone={async (pages, bots) => {
        await picker.after(pages, bots);
        setPicker(null);
      }} withBots={!picker.source && picker.tile.kept === 'composio' && !picker.tile.source_id} /> : null}
      {tokenOpen && tokenTile ? (
        <NotionTokenSheet
          spaceId={spaceId}
          phone={phone}
          onClose={() => setTokenOpen(false)}
          onAdded={(id) => {
            setTokenOpen(false);
            setPicker({
              tile: tokenTile,
              source: id,
              after: async (pages) => {
                await onboardingSource.patchSource(spaceId, id, { pages });
                await landed(tokenTile);
              },
            });
          }}
        />
      ) : null}
    </>
  );
}

// ── One tile ────────────────────────────────────────────────────────────────────────────────────

interface TileProps {
  tile: Tile;
  view: TileView;
  why: string | null;
  flip: boolean;
  phone: boolean;
  spaceId: string;
  only: boolean;
  onConnect: () => void;
  onCancel: () => void;
  onReopen: () => void;
  onOpen: (v: TileView | null) => void;
  onKey: () => void;
  onLanded: () => Promise<void>;
  grants: BotsGrants;
  onGone: () => Promise<void>;
  onSay: (text: string | null) => void;
  onToken?: () => void;
  onPages?: () => void;
  onTokenTile?: () => void;
}

const GROUP_ICON: Record<string, React.ReactNode> = {
  calendar: <CalendarDays size={18} />,
  email: <Mail size={18} />,
  notes: <StickyNote size={18} />,
  tasks: <CircleCheck size={18} />,
};

function Mark({ tile }: { tile: Tile }) {
  const m = lettermark(tile);
  return (
    <span aria-hidden="true" className="grid h-[40px] w-[40px] shrink-0 place-items-center rounded-[12px] bg-sunken text-ui font-bold text-ink ring-1 ring-inset ring-hairline-strong">
      {m ?? GROUP_ICON[tile.group] ?? <Sparkles size={18} />}
    </span>
  );
}

function AppTile(p: TileProps) {
  const { tile: t, view, phone } = p;
  const connected = view === 'connected' || view === 'reconnect_to_send';
  const title = t.id === 'calendar_link' ? 'Any calendar, by its link' : t.name;
  const btn = `kw-button ${phone ? '' : 'kw-button-sm'}`;
  const ring = connected && view === 'connected' ? 'ring-ok/45' : failedView(view) ? 'ring-bad/45' : 'ring-hairline-strong';
  const primaryLabel = t.route === 'link' ? 'Add link' : t.route === 'imap' ? 'Add mailbox' : t.route === 'token' ? 'Add token' : 'Connect';
  const open = () => {
    if (t.route === 'quick') p.onConnect();
    else if (t.route === 'link') p.onOpen('link_open');
    else if (t.route === 'imap') p.onOpen('imap_open');
    else if (t.route === 'token') p.onTokenTile?.();
  };
  const action = (() => {
    if (view === 'connecting') return (
      <button type="button" className={`${btn} kw-button-quiet`} onClick={p.onCancel}>
        Cancel
      </button>
    );
    if (connected || view === 'link_open' || view === 'imap_open' || view === 'disconnect' || failedView(view)) return null;
    return (
      <button type="button" className={`${btn} kw-button-quiet kw-button-edge`} onClick={view === 'needs_key' || view === 'needs_project_key' ? p.onKey : open} aria-label={`${primaryLabel}: ${title}`}>
        {primaryLabel}
      </button>
    );
  })();

  return (
    <article
      data-ob-tile={t.id}
      data-ob-view={view}
      aria-labelledby={`ob-t-${t.id}`}
      className={`kw-ob-app ${p.flip ? 'flip' : ''} grid grid-cols-[minmax(0,1fr)] gap-2.5 rounded-[var(--kw-r-lg)] bg-raised p-3 ring-1 ring-inset ${ring}`}
    >
      {/* The button drops under the words when large text leaves no room beside them (Mira 12). */}
      <div className="flex flex-wrap items-start gap-3">
        <div className="flex min-w-0 flex-[1_1_10rem] items-start gap-3">
          <Mark tile={t} />
          <div className="min-w-0 flex-1">
            <h3 id={`ob-t-${t.id}`} className="flex flex-wrap items-center gap-x-2 text-body font-semibold text-ink">
              <span className="min-w-0">{title} </span>
              {connected ? (
                <span className="kw-ob-stat inline-flex min-h-[22px] items-center gap-1 rounded-full bg-ok-soft px-2 align-[2px] text-meta font-semibold text-ok">
                  <CircleCheck size={12} aria-hidden="true" />
                  Connected
                </span>
              ) : null}
            </h3>
            {t.reads ? <p className="mt-0.5 text-ui text-ink2">{t.reads}</p> : null}
            <ul className="mt-1 grid gap-0.5 text-meta text-muted">
              {metaParts(t.meta).map((m) => {
                const Icon = metaIcon(m);
                return (
                  <li key={m} className="flex items-start gap-1.5">
                    <Icon size={13} aria-hidden="true" className="mt-[3px] shrink-0" />
                    <span>{m}</span>
                  </li>
                );
              })}
            </ul>
          </div>
        </div>
        {action}
      </div>

      {view === 'skipped' ? <p className="text-meta text-muted">Skipped. I won’t ask again; connect it any time.</p> : null}
      {view === 'not_connected' && t.id === 'gmail' ? <p className="text-meta text-muted">{GMAIL_NOTE}</p> : null}
      {t.id === 'notion' && p.onToken && !connected && view !== 'connecting' ? (
        <p className="text-meta text-muted">
          <button type="button" className="kw-focus min-h-[44px] rounded-[var(--kw-r-sm)] text-left font-semibold text-accent-ink underline underline-offset-2" onClick={p.onToken}>
            Or paste a Notion token.
          </button>{' '}
          A token sees every page you can see, so I still ask which pages to read.
        </p>
      ) : null}

      {view === 'connecting' ? (
        <p role="status" className="flex items-center gap-2 rounded-[var(--kw-r-md)] bg-sunken px-3 py-2.5 text-ui text-ink2">
          <span className="kw-ob-spin" aria-hidden="true" />
          <span>
            Finish signing in on the other tab.{' '}
            <button type="button" className="kw-focus rounded-[var(--kw-r-sm)] font-semibold text-accent-ink underline underline-offset-2" onClick={p.onReopen}>
              Open it again
            </button>
          </span>
        </p>
      ) : null}

      {view === 'sign_in_stopped' ? <BadMsg head={`${signInBy(t)} stopped the sign-in`} why={p.why ?? ''} action="Connect again" onAction={p.onConnect} data="sign_in" /> : null}
      {view === 'error' ? <BadMsg head={`I can’t connect ${t.name} right now`} why={p.why || TRY_AGAIN} action="Connect again" onAction={p.onConnect} data="cant_connect" /> : null}
      {view === 'key_refused' ? (
        <BadMsg head="Composio didn’t accept your key" why={`Paste a new one to connect ${t.name}.`} action="Paste a new key" onAction={p.onKey} data="key_refused" />
      ) : null}
      {view === 'reconnect_to_send' ? (
        <div className="kw-msg kw-msg--warn" data-problem="reconnect_to_send">
          <RefreshCw className="kw-msg-icon" aria-hidden="true" />
          <div className="kw-msg-body">
            <p className="kw-msg-head">Reconnect so I can add events</p>
            <p className="kw-msg-why">I can read {t.name}, but its sign-in doesn’t let me add the events you approve. Sign in again and allow it.</p>
            {/* Under the text: beside it, half a tile leaves the words three to a line. */}
            <button type="button" className="kw-msg-act kw-focus mt-2.5" onClick={p.onConnect}>
              Reconnect
            </button>
          </div>
        </div>
      ) : null}

      {view === 'connected' ? <Connected {...p} /> : null}
      {view === 'link_open' ? <LinkForm {...p} /> : null}
      {view === 'imap_open' ? <ImapForm {...p} /> : null}
      {view === 'disconnect' ? <Disconnect {...p} /> : null}
      {p.why && !failedView(view) && view !== 'connected' ? (
        <p role="status" className="text-meta text-ink2">
          {p.why}
        </p>
      ) : null}
    </article>
  );
}

function Connected(p: TileProps) {
  const t = p.tile;
  const s = t.seen ?? {};
  const bits = [
    s.events ? `${s.events} ${s.events === 1 ? 'event' : 'events'}` : null,
    s.trips ? `${s.trips} ${s.trips === 1 ? 'trip' : 'trips'}` : null,
    s.birthdays ? `${s.birthdays} ${s.birthdays === 1 ? 'birthday' : 'birthdays'}` : null,
  ].filter(Boolean);
  return (
    <>
      <p className="kw-ob-saw flex items-start gap-2.5 rounded-[var(--kw-r-md)] bg-ok-soft px-3 py-2.5 text-ui text-ink">
        <Sparkles size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-ok" />
        {bits.length ? `I see ${bits.join(', ')}.` : 'Reading now.'}
        {p.only || !bits.length ? '' : ' More when we’re done here.'}
      </p>
      {p.onPages ? (
        <button type="button" className="kw-focus min-h-[44px] justify-self-start rounded-[var(--kw-r-sm)] text-meta font-semibold text-accent-ink underline underline-offset-2" onClick={p.onPages}>
          Change which pages I read
        </button>
      ) : null}
      {t.kept === 'composio' && t.source_id ? <BotsTick grants={p.grants} sourceId={t.source_id} /> : null}
      {p.why ? (
        <p role="status" className="text-meta text-ink2">
          {p.why}
        </p>
      ) : null}
      <button type="button" className="kw-focus min-h-[44px] justify-self-start rounded-[var(--kw-r-sm)] text-meta text-muted underline underline-offset-2 hover:text-ink2" onClick={() => p.onOpen('disconnect')}>
        Disconnect and forget what I learned
      </button>
    </>
  );
}

/** Shows only what the server confirmed; every line about it is said right under the box it explains. */
function BotsTick({ grants, sourceId }: { grants: BotsGrants; sourceId: string }) {
  const box = useRef<HTMLInputElement>(null);
  const afterRender = useAfterRender();
  const link = 'kw-focus inline-flex min-h-[44px] items-center gap-1 rounded-[var(--kw-r-sm)] font-semibold text-accent-ink underline underline-offset-2';
  const r = grants.row(sourceId);
  if (grants.load === 'bad' && r.busy)
    return (
      <p role="status" className="text-meta text-ink2">
        I couldn’t check if your bots use it.{' '}
        <button type="button" className={link} onClick={() => {
          grants.reload();
          afterRender(() => box.current?.focus());
        }}>
          Try again
        </button>
      </p>
    );
  if (!r.offered) return null;
  return (
    <div data-ob-bots={r.waiting ? 'waiting' : r.on ? 'on' : 'off'}>
      <Tick inputRef={box} checked={r.on} busy={r.busy || !!r.waiting} sub="They ask before sending anything. Off unless you tick it." onChange={(on) => void grants.set(sourceId, on)}>
        My bots may use it too
      </Tick>
      <div role="status" className="pl-8 text-meta text-ink2 empty:hidden">
        {r.note}
      </div>
      {r.waiting ? (
        <p className="flex flex-wrap gap-x-4 pl-8 text-meta">
          {r.waiting.url ? (
            <a href={r.waiting.url} target="_blank" rel="noopener noreferrer" className={link}>
              Open it again <ExternalLink size={12} aria-hidden="true" />
              <span className="sr-only"> (opens a new tab)</span>
            </a>
          ) : null}
          <button
            type="button"
            className={link}
            onClick={() => {
              void grants.set(sourceId, false);
              afterRender(() => box.current?.focus());
            }}
          >
            Cancel
          </button>
        </p>
      ) : null}
    </div>
  );
}

function Disconnect(p: TileProps) {
  const t = p.tile;
  const [forget, setForget] = useState(true);
  const [busy, setBusy] = useState(false);
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => keep.current?.focus(), []);
  return (
    <div role="group" aria-label={`Disconnect ${t.name}?`} className="grid gap-2 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline-strong">
      <p className="text-ui font-semibold text-ink">Disconnect {t.name}?</p>
      <Tick checked={forget} onChange={setForget} sub="Trips, events and people I found in it. Things you told me stay.">
        Also forget what I learned from it
      </Tick>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          className="kw-button kw-button-danger"
          disabled={busy || !t.source_id}
          onClick={async () => {
            if (!t.source_id) return;
            setBusy(true);
            try {
              await onboardingSource.removeSource(p.spaceId, t.source_id, forget);
              await p.onGone();
            } catch {
              p.onSay('That didn’t disconnect. Try again in a moment.');
              setBusy(false);
            }
          }}
        >
          Disconnect
        </button>
        <button ref={keep} type="button" className="kw-button kw-button-quiet kw-button-edge" onClick={() => p.onOpen(null)}>
          Keep it
        </button>
      </div>
    </div>
  );
}

function LinkForm(p: TileProps) {
  const t = p.tile;
  const todoist = t.id === 'todoist';
  const [url, setUrl] = useState('');
  const [bad, setBad] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [help, setHelp] = useState(false);
  const id = useId();
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const c = checkCalendarLink(url);
    if (!c.ok) {
      setBad(CALENDAR_WHY[c.why]);
      return;
    }
    setBusy(true);
    setBad(null);
    try {
      await onboardingSource.addSource(p.spaceId, todoist ? { kind: 'ics', label: 'Todoist', url: c.url } : { kind: 'ics', url: c.url });
      await p.onLanded();
    } catch (err) {
      setBad(err instanceof Error ? err.message : 'That didn’t work. Try again in a moment.');
      setBusy(false);
    }
  };
  return (
    <form
      onSubmit={submit}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          p.onOpen(null);
        }
      }}
      className="grid gap-2"
    >
      <label htmlFor={id} className="text-ui font-semibold text-ink">
        {todoist ? 'Your Todoist calendar feed' : 'Your calendar’s private link'}
      </label>
      <input
        ref={ref}
        id={id}
        className={inputCls}
        inputMode="url"
        autoComplete="off"
        spellCheck={false}
        placeholder="https://… or webcal://…"
        value={url}
        aria-invalid={bad ? true : undefined}
        aria-describedby={bad ? `${id}-bad` : undefined}
        onChange={(e) => {
          setUrl(e.target.value);
          setBad(null);
        }}
      />
      {bad ? (
        <p id={`${id}-bad`} role="alert" className="text-meta text-bad">
          {bad}
        </p>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <button type="submit" className="kw-button kw-button-primary" disabled={busy}>
          {busy ? 'Adding…' : todoist ? 'Add Todoist' : 'Add calendar'}
        </button>
        <button type="button" className="kw-button kw-button-quiet" onClick={() => p.onOpen(null)}>
          Cancel
        </button>
      </div>
      {todoist ? (
        <p className="text-meta text-muted">In Todoist on a computer: Settings, then Integrations, then Calendar feed. Copy the link it shows.</p>
      ) : (
        <button type="button" className="kw-focus min-h-[44px] justify-self-start rounded-[var(--kw-r-sm)] text-meta font-semibold text-accent-ink underline underline-offset-2" onClick={() => setHelp(true)}>
          Where do I find my calendar link?
        </button>
      )}
      <SendSteps app={todoist ? 'todoist' : 'google'} />
      {help ? <CalendarHelpSheet phone={p.phone} onClose={() => setHelp(false)} /> : null}
    </form>
  );
}

/**
 * "Google shows this link only on a computer. Send me these steps": the device share sheet with the steps and kwant's
 * address, so a phone user can send them to themselves. Without a share sheet it copies them instead.
 */
function SendSteps({ app }: { app: 'google' | 'todoist' }) {
  const [said, setSaid] = useState<string | null>(null);
  const share = canWebShare();
  const go = async () => {
    const text = linkStepsText(app);
    const url = typeof location !== 'undefined' ? `${location.origin}/` : undefined;
    try {
      if (share) {
        await navigator.share({ title: 'Calendar link steps', text, url });
        setSaid(null);
        return;
      }
      // Nothing is awaited before this: at a plain http address a copy only works while the click runs.
      const copied = await copyText(url ? `${text}\n${url}` : text);
      setSaid(copied ? 'Copied. Paste them into a note or a message to yourself.' : 'I couldn’t copy them. Open this page on a computer instead.');
    } catch (e) {
      // Closing the share sheet is not an error.
      if (e instanceof DOMException && e.name === 'AbortError') return;
      setSaid('That didn’t open. Try again in a moment.');
    }
  };
  return (
    <div className="grid gap-1" data-ob-send-steps={share ? 'share' : 'copy'}>
      <p className="text-meta text-muted">
        {app === 'todoist' ? 'Todoist' : 'Google'} shows this link only on a computer.{' '}
        <button type="button" className="kw-focus inline-flex min-h-[44px] items-center rounded-[var(--kw-r-sm)] font-semibold text-accent-ink underline underline-offset-2" onClick={go}>
          {share ? 'Send me these steps' : 'Copy these steps'}
        </button>
      </p>
      <p role="status" className="text-meta text-ink2 empty:hidden">
        {said}
      </p>
    </div>
  );
}

function ImapForm(p: TileProps) {
  const [email, setEmail] = useState('');
  const [host, setHost] = useState('');
  const [hostTouched, setHostTouched] = useState(false);
  const [password, setPassword] = useState('');
  const [bad, setBad] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ids = { email: useId(), host: useId(), pw: useId() };
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const body = mailboxSource(email, host || guessImapHost(email), password);
    if ('error' in body) {
      setBad(body.error as string);
      return;
    }
    setBusy(true);
    setBad(null);
    try {
      await onboardingSource.addSource(p.spaceId, body);
      setPassword('');
      await p.onLanded();
    } catch (err) {
      setBad(err instanceof LifeApiError && (err.status === 422 || err.status === 401) ? 'I couldn’t sign in to that mailbox. Check the password; Gmail and iCloud need an app password.' : err instanceof Error ? err.message : 'That didn’t work.');
      setBusy(false);
    }
  };
  return (
    <form
      onSubmit={submit}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          p.onOpen(null);
        }
      }}
      className="grid gap-2.5"
    >
      <label htmlFor={ids.email} className="grid gap-1 text-ui font-semibold text-ink">
        Email address
        <input
          ref={ref}
          id={ids.email}
          className={inputCls}
          type="email"
          autoComplete="email"
          value={email}
          onChange={(e) => {
            setEmail(e.target.value);
            if (!hostTouched) setHost(guessImapHost(e.target.value));
          }}
        />
      </label>
      <label htmlFor={ids.host} className="grid gap-1 text-ui font-semibold text-ink">
        Mail server
        <input
          id={ids.host}
          className={inputCls}
          autoComplete="off"
          spellCheck={false}
          placeholder="imap.example.com"
          value={host}
          onChange={(e) => {
            setHost(e.target.value);
            setHostTouched(true);
          }}
        />
      </label>
      <label htmlFor={ids.pw} className="grid gap-1 text-ui font-semibold text-ink">
        Password
        <input id={ids.pw} className={inputCls} type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} aria-describedby={`${ids.pw}-hint`} />
        <span id={`${ids.pw}-hint`} className="text-meta font-normal text-muted">
          For Gmail or iCloud, make an app password. It’s kept in your kwant’s vault.
        </span>
      </label>
      {bad ? (
        <p role="alert" className="text-meta text-bad">
          {bad}
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <button type="submit" className="kw-button kw-button-primary" disabled={busy}>
          {busy ? 'Checking…' : 'Add mailbox'}
        </button>
        <button type="button" className="kw-button kw-button-quiet" onClick={() => p.onOpen(null)}>
          Cancel
        </button>
      </div>
    </form>
  );
}

// ── Sheets ──────────────────────────────────────────────────────────────────────────────────────

function KeySheet({
  spaceId,
  phone,
  tile,
  projectKey,
  refused,
  onClose,
  onSaved,
  onLink,
  onMailbox,
}: {
  spaceId: string;
  phone: boolean;
  tile: Tile;
  projectKey: boolean;
  /** Composio turned down the key saved before: this one replaces it. */
  refused: boolean;
  onClose: () => void;
  onSaved: (tab: Window | null) => void;
  onLink: () => void;
  onMailbox: () => void;
}) {
  const [phase, setPhase] = useState<KeyPhase>({ s: 'idle' });
  const ref = useRef<HTMLInputElement>(null);
  const id = useId();
  useEffect(() => ref.current?.focus(), []);
  const submit = async (key: string) => {
    // The sign-in tab opens inside the click; it is pointed at Composio once the key is saved.
    const tab = window.open('', '_blank');
    setPhase({ s: 'checking' });
    try {
      await onboardingSource.saveKey(spaceId, key);
      onSaved(tab);
    } catch (e) {
      tab?.close();
      setPhase(keyProblem(e));
    }
  };
  return (
    <Sheet phone={phone} title={refused ? 'Composio didn’t accept your key' : 'Quick connect needs a free key'} onClose={onClose} data="life-key">
      <div className="grid grid-cols-[minmax(0,1fr)] gap-4">
        {/* In the part that scrolls, so large text leaves room for the key field (Mira 12). */}
        <p className="text-meta text-muted">
          {refused
            ? `Paste a new one here. It takes the old one’s place, and I’ll carry on with ${tile.name}.`
            : 'Composio keeps the Google and Notion sign-ins, so kwant never holds your password. Free, about a minute.'}
        </p>
        {projectKey ? (
          <Told icon={<KeyRound size={14} aria-hidden="true" />}>
            Life uses its own Composio project, so your bots can’t reach these apps. Make a new project at composio.dev for Life (it’s free), then paste its key here.
          </Told>
        ) : null}
        <ol className="grid gap-3">
          {[
            refused ? ['Open Composio and sign in', null, KEY_URL] : ['Open Composio and sign up', 'Free plan, no card.', KEY_URL],
            ['Copy your API key', refused ? 'Settings, then API keys. If it’s gone, make a new one.' : 'Settings, then API keys.', null],
            ['Paste it here', null, null],
          ].map(([head, sub, url], i) => (
            <li key={head} className="flex items-start gap-3">
              <span aria-hidden="true" className="grid h-7 w-7 shrink-0 place-items-center rounded-full bg-accent-tint text-meta font-bold text-accent-ink">
                {i + 1}
              </span>
              <span className="min-w-0 text-ui text-ink2">
                <b className="block font-semibold text-ink">{head}</b>
                {sub ? `${sub} ` : null}
                {url ? (
                  <a href={url} target="_blank" rel="noopener noreferrer" className="kw-focus inline-flex items-center gap-1 rounded-[var(--kw-r-sm)] font-semibold text-accent-ink underline underline-offset-2">
                    composio.dev <ExternalLink size={12} aria-hidden="true" />
                    <span className="sr-only"> (opens a new tab)</span>
                  </a>
                ) : null}
              </span>
            </li>
          ))}
        </ol>
        <KeyField
          id={`${id}-key`}
          app={{ slug: toolkitOf(tile), name: tile.name }}
          replace={false}
          keyUrl={KEY_URL}
          phone={phone}
          phase={phase}
          inputRef={ref}
          onSubmit={submit}
          onCancel={onClose}
          label="Your Composio API key"
          action={`Save key and connect ${tile.name}`}
          noKeyLink
          helper="Kept in your kwant’s vault. Your app sign-ins stay on Composio."
        />
        <div className="grid gap-2 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline">
          <p className="text-ui font-semibold text-ink">{refused ? 'Rather not use Composio?' : 'Rather not make an account?'}</p>
          <p className="text-meta text-ink2">Add your calendar by its private link, and your email by IMAP. Both stay in your kwant.</p>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="kw-button kw-button-quiet kw-button-edge kw-button-sm" onClick={onLink}>
              Use a calendar link
            </button>
            <button type="button" className="kw-button kw-button-quiet kw-button-edge kw-button-sm" onClick={onMailbox}>
              Add a mailbox
            </button>
          </div>
        </div>
      </div>
    </Sheet>
  );
}

function NotionPicker({
  spaceId,
  phone,
  source,
  withBots,
  onClose,
  onDone,
}: {
  spaceId: string;
  phone: boolean;
  source?: string;
  withBots: boolean;
  onClose: () => void;
  onDone: (pages: string[], bots: boolean) => Promise<void>;
}) {
  const [query, setQuery] = useState('');
  const [pages, setPages] = useState<NotionPage[] | null>(null);
  const [picked, setPicked] = useState<Map<string, string>>(new Map());
  const [bots, setBots] = useState(false);
  const [busy, setBusy] = useState(false);
  const [bad, setBad] = useState<string | null>(null);
  const id = useId();
  useEffect(() => {
    let live = true;
    const t = window.setTimeout(
      () =>
        onboardingSource.notionPages(spaceId, query.trim(), source).then(
          (ps) => live && setPages(ps),
          () => live && setBad('I couldn’t load your pages. Try again in a moment.'),
        ),
      query ? 300 : 0,
    );
    return () => {
      live = false;
      window.clearTimeout(t);
    };
  }, [spaceId, query, source]);
  const n = picked.size;
  const full = n >= MAX_PAGES;
  return (
    <Sheet
      phone={phone}
      title="Pick the pages kwant may read"
      sub="Only these, and only to read. A page inside a picked page comes with it."
      onClose={onClose}
      data="life-notion-pages"
      footer={
        <div className="grid gap-2">
          {bad ? (
            <p role="alert" className="text-meta text-bad">
              {bad}
            </p>
          ) : null}
          <button
            type="button"
            className="kw-button kw-button-primary w-full"
            disabled={!n || busy}
            onClick={async () => {
              setBusy(true);
              setBad(null);
              try {
                await onDone([...picked.keys()], bots);
              } catch (e) {
                setBad(e instanceof Error ? e.message : 'That didn’t save.');
                setBusy(false);
              }
            }}
          >
            {n ? `Read ${n} ${n === 1 ? 'page' : 'pages'}` : 'Pick a page'}
          </button>
        </div>
      }
    >
      <div className="grid gap-3">
        <label htmlFor={id} className="sr-only">
          Find a page
        </label>
        <input id={id} className={inputCls} type="search" placeholder="Find a page" value={query} onChange={(e) => setQuery(e.target.value)} />
        {full ? (
          <p role="status" className="text-meta text-ink2">
            That’s {MAX_PAGES}, the most I read for now. Untick one to pick another.
          </p>
        ) : null}
        <div role="group" aria-label="Pages" aria-busy={pages === null} className="grid">
          {pages === null ? <p className="py-2 text-ui text-muted">Looking for your pages…</p> : null}
          {pages && !pages.length ? (
            <p className="py-2 text-ui text-muted">{query ? `No page called “${query.trim()}”.` : 'No pages to pick yet. In Notion, share a page with the connection, then come back.'}</p>
          ) : null}
          {pages?.map((pg) => (
            <Tick
              key={pg.id}
              checked={picked.has(pg.id)}
              disabled={full && !picked.has(pg.id)}
              onChange={(on) =>
                setPicked((m) => {
                  const x = new Map(m);
                  if (on) x.set(pg.id, pg.title);
                  else x.delete(pg.id);
                  return x;
                })
              }
            >
              {pg.title || 'Untitled'}
            </Tick>
          ))}
        </div>
        {withBots ? (
          <Tick checked={bots} onChange={setBots} sub="Off by default. Without it, only Life reads the pages you picked.">
            My bots may use it too (they ask before sending)
          </Tick>
        ) : null}
      </div>
    </Sheet>
  );
}

function NotionTokenSheet({ spaceId, phone, onClose, onAdded }: { spaceId: string; phone: boolean; onClose: () => void; onAdded: (id: string) => void }) {
  const [token, setToken] = useState('');
  const [bad, setBad] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!token.trim() || busy) return;
    setBusy(true);
    setBad(null);
    try {
      const s = await onboardingSource.addSource(spaceId, { kind: 'notion_token', token: token.trim(), pages: [] });
      setToken('');
      onAdded(s.id);
    } catch (err) {
      setBad(err instanceof LifeApiError && (err.status === 401 || err.status === 422) ? 'Notion didn’t accept that token. Copy it again from your integration’s page.' : err instanceof Error ? err.message : 'That didn’t work.');
      setBusy(false);
    }
  };
  return (
    <Sheet phone={phone} title="Paste a Notion token" sub="A token sees every page you can see, so I still ask which pages to read." onClose={onClose} data="life-notion-token">
      <form onSubmit={submit} className="grid gap-3">
        <ol className="grid list-decimal gap-1 pl-5 text-ui text-ink2">
          <li>
            Open{' '}
            <a href="https://www.notion.so/profile/integrations" target="_blank" rel="noopener noreferrer" className="kw-focus inline-flex items-center gap-1 rounded-[var(--kw-r-sm)] font-semibold text-accent-ink underline underline-offset-2">
              Notion integrations <ExternalLink size={12} aria-hidden="true" />
              <span className="sr-only"> (opens a new tab)</span>
            </a>{' '}
            and make a new internal one.
          </li>
          <li>Copy its secret.</li>
          <li>Share the pages I may read with it.</li>
        </ol>
        <label htmlFor={id} className="grid gap-1 text-ui font-semibold text-ink">
          Notion token
          <input ref={ref} id={id} className={inputCls} type="password" autoComplete="off" spellCheck={false} placeholder="ntn_…" value={token} onChange={(e) => setToken(e.target.value)} />
          <span className="text-meta font-normal text-muted">Kept in your kwant’s vault.</span>
        </label>
        {bad ? (
          <p role="alert" className="text-meta text-bad">
            {bad}
          </p>
        ) : null}
        <button type="submit" className="kw-button kw-button-primary" disabled={!token.trim() || busy}>
          {busy ? 'Checking…' : 'Next: pick pages'}
        </button>
      </form>
    </Sheet>
  );
}
