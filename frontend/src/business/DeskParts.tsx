// The desk's parts: the business card, Otto's chat window, the right rail (status, suggested tasks,
// activity) and the dock of tools.
import React, { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronRight, CircleCheck, GripHorizontal, RotateCcw, ExternalLink, FileText, Globe, Inbox, Loader2, Pencil, Plug, RefreshCw, Send, UserPlus, X } from 'lucide-react';
import { MicButton, useDictation } from '../components/DictationMic';
import { MarkdownRenderer } from '../components/MarkdownRenderer';
import { useMedia } from '../useMedia';
import { TOUCH_QUERY } from '../layout';
import { pickLabel } from '../engines';
import { OTTO_TIER, SPECS, ensureOtto, lastMessages, pickModel, sendTo, type FnId, type Msg } from './otto';
import { LaunchSteps } from './Launch';
import { OttoMark } from './OttoMark';
import { APP_GROUPS, TIER_WORD, appOf, isFn, siteOf, suggestions, type AppId, type DeskProps } from './apps';

/** What the business is, in a card on the desk: name, brief, its site, and the plan and website steps. */
export const PlanCard: React.FC<DeskProps> = (d) => {
  const { t, biz } = d;
  const site = siteOf(biz.brief);
  return (
    <section className="biz-card biz-plan p-4 flex flex-col gap-2" aria-label={t('planTitle')}>
      <div className="flex items-center gap-2">
        <span className="biz-chip-icon" aria-hidden="true">
          <FileText size={16} />
        </span>
        <div className="min-w-0">
          <div className="font-semibold truncate">{biz.name}</div>
          <div className="text-meta biz-muted">{t('planTitle')}</div>
        </div>
      </div>
      <p className="text-ui leading-relaxed whitespace-pre-wrap break-words line-clamp-6">{biz.brief || t('planEmpty')}</p>
      {site && (
        <a href={site} target="_blank" rel="noreferrer" className="biz-link text-meta inline-flex items-center gap-1.5 mt-auto">
          <Globe size={13} aria-hidden="true" />
          <span className="truncate">{site.replace(/^https?:\/\//, '')}</span>
          <ExternalLink size={12} aria-hidden="true" />
        </a>
      )}
      <LaunchSteps key={biz.id} {...d} />
    </section>
  );
};

/** Otto's chat, as a window on the desk. */
export const OttoWindow: React.FC<DeskProps> = (d) => {
  const { t, biz } = d;
  const otto = biz.ottoId ? d.kwants.find((k) => k.id === biz.ottoId) : null;
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [value, setValue] = useState('');
  const [sending, setSending] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const touch = useMedia(TOUCH_QUERY);
  const dict = useDictation({ spaceId: d.spaceId, chatKey: otto?.id ?? 'none', phone: d.phone, touch, value, textareaRef, setValue, autoLang: true });
  useEffect(() => {
    if (!otto) return;
    let alive = true;
    const load = () => lastMessages(otto.id).then((m) => alive && setMsgs(m.slice(-6)));
    load();
    const iv = window.setInterval(() => document.visibilityState === 'visible' && load(), 6000);
    return () => {
      alive = false;
      window.clearInterval(iv);
    };
  }, [otto?.id]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const el = listRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [msgs]);
  const busy = !!otto && d.working.includes(otto.id);
  // Drag by the title bar, anywhere on the page; kept per space. The bar stays reachable on screen.
  const box = useRef<HTMLElement>(null);
  const saved = d.state.ottoPos ?? null;
  const [pos, setPos] = useState(saved);
  useEffect(() => setPos(saved), [saved?.x, saved?.y]); // eslint-disable-line react-hooks/exhaustive-deps
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{ px: number; py: number; x: number; y: number; left: number; top: number; w: number } | null>(null);
  const clamp = (x: number, y: number) => {
    const g = drag.current;
    if (!g) return { x, y };
    return {
      x: Math.min(Math.max(x, 64 - g.w - g.left), window.innerWidth - 64 - g.left),
      y: Math.min(Math.max(y, -g.top), window.innerHeight - 48 - g.top),
    };
  };
  const begin = (cx: number, cy: number) => {
    const r = box.current!.getBoundingClientRect();
    const cur = pos ?? { x: 0, y: 0 };
    drag.current = { px: cx, py: cy, x: cur.x, y: cur.y, left: r.left - cur.x, top: r.top - cur.y, w: r.width };
  };
  const place = (p: { x: number; y: number } | null) => {
    setPos(p);
    d.update((s) => ({ ...s, ottoPos: p }));
  };
  const onDown = (e: React.PointerEvent) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('a,button:not([data-grip]),input,textarea')) return;
    e.preventDefault();
    begin(e.clientX, e.clientY);
    setDragging(true);
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };
  const onMove = (e: React.PointerEvent) => {
    const g = drag.current;
    if (g) setPos(clamp(g.x + e.clientX - g.px, g.y + e.clientY - g.py));
  };
  const onUp = () => {
    if (!drag.current) return;
    drag.current = null;
    setDragging(false);
    if (pos) place(pos);
  };
  const nudge = (e: React.KeyboardEvent) => {
    const step = e.shiftKey ? 96 : 24;
    const dx = e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0;
    const dy = e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0;
    if (!dx && !dy) return;
    e.preventDefault();
    begin(0, 0);
    const cur = pos ?? { x: 0, y: 0 };
    place(clamp(cur.x + dx, cur.y + dy));
    drag.current = null;
  };
  const send = async () => {
    if (!otto || !value.trim() || sending || dict.busy) return;
    setSending(true);
    try {
      await sendTo(otto.id, value.trim());
      setValue('');
      d.update((s) => ({ ...s, launches: { ...s.launches, [otto.id]: Date.now() } }));
      setMsgs(await lastMessages(otto.id).then((m) => m.slice(-6)));
    } finally {
      setSending(false);
    }
  };
  return (
    <section
      ref={box}
      className="biz-card biz-otto flex flex-col min-h-0"
      aria-label={t('ottoSays')}
      data-moved={pos ? '' : undefined}
      data-dragging={dragging ? '' : undefined}
      style={pos ? { transform: `translate(${pos.x}px, ${pos.y}px)` } : undefined}
    >
      <header
        className="biz-otto-bar flex items-center gap-2 px-4 py-3 border-b biz-line"
        title={t('moveOtto')}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onDoubleClick={() => place(null)}
      >
        <OttoMark size={30} busy={busy} />
        <div className="min-w-0 flex-1">
          <div className="font-semibold truncate">{otto?.name ?? 'Otto'}</div>
          <div className="text-meta biz-muted truncate">{otto ? `${pickLabel(otto.preferred_model, d.engines)} · ${t(TIER_WORD[OTTO_TIER])}` : t('ottoWaking')}</div>
        </div>
        <button type="button" data-grip className="biz-ghost p-1.5 rounded-lg cursor-grab" aria-label={t('moveOtto')} title={t('moveOtto')} onKeyDown={nudge}>
          <GripHorizontal size={15} aria-hidden="true" />
        </button>
        {pos && (
          <button type="button" className="biz-ghost p-1.5 rounded-lg" aria-label={t('putBack')} title={t('putBack')} onClick={() => place(null)}>
            <RotateCcw size={14} aria-hidden="true" />
          </button>
        )}
        {otto && (
          <button type="button" className="biz-ghost p-1.5 rounded-lg" title={t('fullChat')} aria-label={t('fullChat')} onClick={() => d.onOpenBot(otto.id)}>
            <ExternalLink size={15} />
          </button>
        )}
      </header>
      <div ref={listRef} className="flex-1 min-h-0 overflow-y-auto px-4 py-3 flex flex-col gap-2.5 text-ui" aria-live="polite">
        {msgs.length === 0 && <p className="biz-muted text-center my-auto">{otto ? t('ottoEmpty') : t('ottoWaking')}</p>}
        {msgs.map((m) => (
          m.sender_role === 'user' ? (
            <div key={m.id} className="biz-bubble self-end max-w-[85%] whitespace-pre-wrap break-words leading-relaxed">
              {m.text.length > 700 ? `${m.text.slice(0, 700)}…` : m.text}
            </div>
          ) : (
            <MarkdownRenderer key={m.id} content={m.text.length > 1500 ? `${m.text.slice(0, 1500)}…` : m.text} className="biz-md" />
          )
        ))}
      </div>
      <form
        className="m-3 mt-0 biz-composer"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        {otto ? (
          <>
            <textarea
              ref={textareaRef}
              className="w-full bg-transparent px-3 pt-2.5 text-ui resize-none outline-none"
              rows={2}
              value={value}
              placeholder={t('ottoPh')}
              aria-label={t('ottoPh')}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  send();
                }
              }}
            />
            <div className="flex items-center justify-end gap-1 px-2 pb-2">
              <MicButton d={dict} phone={d.phone} />
              <button type="submit" data-magnetic disabled={!value.trim() || sending} className="biz-accent w-8 h-8 rounded-full grid place-items-center disabled:opacity-50" aria-label={t('send')}>
                {sending ? <Loader2 size={15} className="animate-spin" /> : <Send size={14} />}
              </button>
            </div>
          </>
        ) : (
          <button
            type="button"
            className="biz-accent w-full px-3 py-2 rounded-xl text-ui"
            onClick={async () => {
              const o = await ensureOtto(biz, d.kwants, d.engines, d.lang);
              d.onBotsAdded([o]);
              d.patchBiz(biz.id, (b) => ({ ...b, ottoId: o.id }));
            }}
          >
            {t('wakeOtto')}
          </button>
        )}
      </form>
    </section>
  );
};

const ago = (at: number, now: number) => {
  const m = Math.round((now - at) / 60_000);
  return m < 60 ? `${Math.max(m, 1)}′` : m < 1440 ? `${Math.round(m / 60)}h` : `${Math.round(m / 1440)}d`;
};

/** Right rail: is the team working, what to do next, and what happened. */
export const RightRail: React.FC<DeskProps> = (d) => {
  const { t, biz, state } = d;
  const [tab, setTab] = useState<'activity' | 'team'>('activity');
  // The tab pill glides: its front edge moves first, the back catches up (business.css).
  const tabsRef = useRef<HTMLDivElement>(null);
  const [bar, setBar] = useState<{ l: number; end: number; dir: number } | null>(null);
  useLayoutEffect(() => {
    const on = tabsRef.current?.querySelector<HTMLElement>('[aria-selected="true"]');
    if (!on) return;
    const l = on.offsetLeft;
    setBar((b) => ({ l, end: l + on.offsetWidth, dir: b && l < b.l ? -1 : 1 }));
  }, [tab]);
  const [skip, setSkip] = useState(0);
  const now = Date.now();
  const sug = suggestions(biz, skip);
  const team = (Object.keys(biz.bots) as FnId[]).map((fn) => ({ fn, k: d.kwants.find((k) => k.id === biz.bots[fn]) })).filter((x) => x.k);
  const events = [
    ...team.map(({ fn, k }) => ({ at: state.launches[k!.id] ?? biz.created, icon: UserPlus, title: t('actHired', { bot: k!.name }), sub: t(appOf(fn).label) })),
    ...(biz.ottoId ? [{ at: state.launches[biz.ottoId] ?? biz.created, icon: CircleCheck, title: t('actOtto'), sub: '' }] : []),
    { at: biz.created, icon: Pencil, title: t('actNamed'), sub: biz.name },
  ].sort((a, b) => b.at - a.at);
  return (
    <aside className="biz-rail flex flex-col gap-5 p-5" aria-label={t('status')}>
      <div className="biz-rail-head text-center">
        <div className="text-meta biz-muted">{d.working.length ? t('running', { n: d.working.length }) : t('noneAtWork')}</div>
        <div className="text-title font-semibold mt-0.5">{d.working.length ? t('atWork') : t('readyToWork')}</div>
      </div>
      {sug.length > 0 && (
        <div>
          <div className="flex items-center justify-between mb-1.5">
            <span className="text-meta font-semibold">{t('suggested')}</span>
            <button type="button" className="biz-ghost p-1 rounded-md" aria-label={t('moreSuggestions')} title={t('moreSuggestions')} onClick={() => setSkip((n) => n + 1)}>
              <RefreshCw size={13} />
            </button>
          </div>
          <ul className="flex flex-col gap-1">
            {sug.map((fn) => {
              const a = appOf(fn);
              return (
                <li key={fn}>
                  <button type="button" onClick={() => d.openTool(fn)} className="biz-row biz-sug w-full flex items-center gap-3 text-left px-2.5 py-2.5 rounded-xl">
                    <span className="biz-mini" style={{ background: a.color }} aria-hidden="true">
                      <a.icon size={15} />
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block text-ui leading-snug">{t(`sug_${fn}` as const)}</span>
                      <span className="block text-meta biz-muted truncate">{SPECS[fn].name} · {pickLabel(pickModel(SPECS[fn].tier, d.engines), d.engines)}</span>
                    </span>
                    <ChevronRight size={15} className="biz-muted shrink-0" aria-hidden="true" />
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      <div className="biz-rail-feed min-h-0 flex-1 flex flex-col">
        <div ref={tabsRef} className="relative flex gap-4 border-b biz-line mb-2" role="tablist">
          {(['activity', 'team'] as const).map((x) => (
            <button key={x} type="button" role="tab" aria-selected={tab === x} onClick={() => setTab(x)} className={`biz-tab pb-1.5 text-ui ${tab === x ? 'biz-tab-on' : 'biz-muted'}`}>
              {t(x === 'activity' ? 'activity' : 'team')}
            </button>
          ))}
          {bar && <span className="biz-tab-bar" data-dir={bar.dir} style={{ left: bar.l, right: `calc(100% - ${bar.end}px)` }} aria-hidden="true" />}
        </div>
        {tab === 'activity' ? (
          <ul className="biz-rail-list flex flex-col gap-2.5">
            {events.map((e, i) => (
              <li key={i} className="flex items-start gap-2.5 text-meta">
                <e.icon size={14} className="biz-muted mt-0.5 shrink-0" aria-hidden="true" />
                <span className="min-w-0 flex-1">
                  <span className="block">{e.title}</span>
                  {e.sub && <span className="block biz-muted truncate">{e.sub}</span>}
                </span>
                <span className="biz-muted shrink-0">{ago(e.at, now)}</span>
              </li>
            ))}
          </ul>
        ) : team.length === 0 ? (
          <p className="text-meta biz-muted">{t('noTeam')}</p>
        ) : (
          <ul className="biz-rail-list flex flex-col gap-1">
            {team.map(({ fn, k }) => (
              <li key={fn}>
                <button type="button" onClick={() => d.onOpenBot(k!.id)} className="biz-row w-full flex items-center gap-2 text-left text-meta px-2 py-1.5 rounded-lg">
                  <span className="w-2 h-2 rounded-full shrink-0" style={{ background: d.working.includes(k!.id) ? 'var(--bz-ok)' : 'var(--bz-line)' }} aria-hidden="true" />
                  <span className="font-medium truncate flex-1">{k!.name}</span>
                  <span className="biz-muted">{t(TIER_WORD[SPECS[fn].tier])}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      <div className="biz-rail-foot grid grid-cols-2 gap-2">
        <button type="button" className="biz-pill justify-center" onClick={d.onOpenInbox}>
          <Inbox size={14} aria-hidden="true" /> {t('appInbox')}
        </button>
        <button type="button" className="biz-pill justify-center" onClick={d.onOpenConnectors}>
          <Plug size={14} aria-hidden="true" /> {t('appConnectors')}
        </button>
      </div>
    </aside>
  );
};

/** The dock: every tool in groups, one row, the same height each. A dot under a tool whose bot is at
 *  work, a ring when it's set up; the label above on hover says which. */
export const Dock: React.FC<DeskProps & { query: string; onLaunch: (id: AppId) => void }> = (d) => {
  const { t, query, onLaunch, biz } = d;
  const q = query.trim().toLowerCase();
  const groups = APP_GROUPS.map((g) => g.filter((a) => !q || t(a.label).toLowerCase().includes(q))).filter((g) => g.length);
  const tip = (id: AppId) => {
    if (!isFn(id)) return t(appOf(id).label);
    const k = biz.bots[id] && d.kwants.find((x) => x.id === biz.bots[id]);
    if (!k) return t('dockHire', { bot: SPECS[id].name });
    return t(d.working.includes(k.id) ? 'dockAtWork' : 'dockReady', { bot: k.name });
  };
  return (
    <nav className="biz-dock" aria-label={t('apps')}>
      {groups.map((g, i) => (
        <Fragment key={i}>
          {i > 0 && <span className="biz-dock-sep" aria-hidden="true" />}
          {g.map((a) => {
            const botId = isFn(a.id) ? biz.bots[a.id] : undefined;
            const state = botId ? (d.working.includes(botId) ? 'work' : 'ready') : undefined;
            return (
              <button key={a.id} type="button" onClick={() => onLaunch(a.id)} className="biz-dock-app" aria-label={`${t(a.label)}: ${tip(a.id)}`} data-state={state}>
                <span className="biz-dock-tip" aria-hidden="true">{tip(a.id)}</span>
                <span className="biz-icon" style={{ background: a.color }}>
                  <a.icon size={26} strokeWidth={1.9} aria-hidden="true" />
                </span>
                <span className="biz-dock-label">{t(a.label)}</span>
                <span className="biz-dock-dot" aria-hidden="true" />
              </button>
            );
          })}
        </Fragment>
      ))}
      {groups.length === 0 && (
        <span className="text-ui biz-muted px-4 py-3 inline-flex items-center gap-2">
          <X size={14} aria-hidden="true" /> {t('noTool')}
        </span>
      )}
    </nav>
  );
};
