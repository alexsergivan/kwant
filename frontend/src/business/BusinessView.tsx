// Business: start a business with Otto, then run it from one desk. Tools in the middle (macOS-style
// icons), Otto and the team on the right (3/16), four widgets below (2/9), a tool bar on top and a dock
// at the bottom. Every bot is an ordinary kwant bot, so approvals, routines and the Inbox apply as usual.
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Bot, CalendarClock, ExternalLink, Globe, GripVertical, Inbox, Lightbulb, Loader2, Megaphone, Monitor, Moon, Palette, Plug, Plus, Search, Send, Share2, Sun, Telescope, TrendingUp, UserSearch, X } from 'lucide-react';
import type { Kwant } from '../components/Sidebar';
import { MicButton, useDictation } from '../components/DictationMic';
import { useEngines } from '../useEngines';
import { useMedia } from '../useMedia';
import { TOUCH_QUERY } from '../layout';
import { pickLabel, type Tier } from '../engines';
import { usageSummary, type Profile } from '../profiles';
import { LANGS, defaultLang, translator, type Key, type Lang, type T } from './i18n';
import { WEB_STYLES, pickStyle, styleById } from './styles';
import {
  ALL_WIDGETS, OTTO_TIER, SPECS, botPersona, ensureBot, ensureOtto, kickoff, lastMessages, loadState, pickModel, saveState, sendTo, updatePersona, workingIds,
  type BizState, type Business, type FnId, type Msg, type StartKind, type WidgetId,
} from './otto';
import { OttoMark } from './OttoMark';

interface Props {
  spaceId: string;
  kwants: Kwant[];
  phone: boolean;
  onBotsAdded: (bots: Kwant[]) => void;
  onOpenBot: (id: string) => void;
  onOpenInbox: () => void;
  onOpenConnectors: () => void;
  onOpenRoutines: () => void;
  onBack?: () => void;
}

type AppId = FnId | 'connectors' | 'inbox' | 'routines';
const APPS: Array<{ id: AppId; label: Key; icon: React.ElementType; color: string }> = [
  { id: 'site', label: 'appSite', icon: Globe, color: 'linear-gradient(135deg,#6c58e0,#9d8fff)' },
  { id: 'brand', label: 'appBrand', icon: Palette, color: 'linear-gradient(135deg,#ec4899,#f9a8d4)' },
  { id: 'ads', label: 'appAds', icon: Megaphone, color: 'linear-gradient(135deg,#d9822b,#f5c06a)' },
  { id: 'outreach', label: 'appOutreach', icon: Send, color: 'linear-gradient(135deg,#3a8fd6,#7cc4ff)' },
  { id: 'leads', label: 'appLeads', icon: UserSearch, color: 'linear-gradient(135deg,#2f9e74,#86dcb5)' },
  { id: 'pipeline', label: 'appPipeline', icon: TrendingUp, color: 'linear-gradient(135deg,#14b8a6,#5eead4)' },
  { id: 'social', label: 'appSocial', icon: Share2, color: 'linear-gradient(135deg,#d946ef,#f0abfc)' },
  { id: 'research', label: 'appResearch', icon: Telescope, color: 'linear-gradient(135deg,#6366f1,#a5b4fc)' },
  { id: 'idea', label: 'appIdea', icon: Lightbulb, color: 'linear-gradient(135deg,#eab308,#fde047)' },
  { id: 'connectors', label: 'appConnectors', icon: Plug, color: 'linear-gradient(135deg,#64748b,#cbd5e1)' },
  { id: 'inbox', label: 'appInbox', icon: Inbox, color: 'linear-gradient(135deg,#d9485f,#f4a3b1)' },
  { id: 'routines', label: 'appRoutines', icon: CalendarClock, color: 'linear-gradient(135deg,#5845bd,#b8adff)' },
];
const isFn = (id: AppId): id is FnId => id in SPECS;

const TIER_WORD: Record<Tier, Key> = { fast: 'tierFast', balanced: 'tierBalanced', deep: 'tierDeep' };
const WIDGET_WORD: Record<WidgetId, Key> = { bots: 'wBots', leads: 'wLeads', news: 'wNews', usage: 'wUsage', approvals: 'wApprovals', site: 'wSite', campaigns: 'wCampaigns' };
const START: Array<{ id: StartKind; title: Key; sub: Key; ph: Key }> = [
  { id: 'idea', title: 'startIdea', sub: 'startIdeaSub', ph: 'ideaPh' },
  { id: 'site', title: 'startSite', sub: 'startSiteSub', ph: 'sitePh' },
  { id: 'find', title: 'startFind', sub: 'startFindSub', ph: 'findPh' },
  { id: 'fuzzy', title: 'startFuzzy', sub: 'startFuzzySub', ph: 'fuzzyPh' },
];

const uid = () => Math.random().toString(36).slice(2, 10);
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

function useSystemLight() {
  const q = '(prefers-color-scheme: light)';
  const [light, setLight] = useState(() => typeof window !== 'undefined' && !!window.matchMedia?.(q).matches);
  useEffect(() => {
    const m = window.matchMedia?.(q);
    if (!m) return;
    const on = () => setLight(m.matches);
    m.addEventListener('change', on);
    return () => m.removeEventListener('change', on);
  }, []);
  return light;
}

export const BusinessView: React.FC<Props> = (p) => {
  const [state, setState] = useState<BizState>(() => loadState(p.spaceId));
  useEffect(() => setState(loadState(p.spaceId)), [p.spaceId]);
  const update = (f: (s: BizState) => BizState) =>
    setState((s) => {
      const n = f(s);
      saveState(p.spaceId, n);
      return n;
    });
  const lang: Lang = state.lang ?? defaultLang(typeof navigator === 'undefined' ? null : navigator.language);
  const t = useMemo(() => translator(lang), [lang]);
  const systemLight = useSystemLight();
  const light = state.theme === 'light' || (state.theme === 'system' && systemLight);
  const { engines } = useEngines(true);
  const [creating, setCreating] = useState(state.businesses.length === 0);
  const biz = state.businesses.find((b) => b.id === state.activeId) ?? state.businesses[0] ?? null;
  const patchBiz = (id: string, f: (b: Business) => Business) => update((s) => ({ ...s, businesses: s.businesses.map((b) => (b.id === id ? f(b) : b)) }));
  const working = workingIds(state);

  return (
    <main className="biz flex-1 min-w-0 min-h-0 flex flex-col" data-theme={light ? 'light' : 'dark'} lang={lang}>
      {creating || !biz ? (
        <Onboarding
          t={t}
          canCancel={!!biz}
          onCancel={() => setCreating(false)}
          onCreate={async (start, name, brief) => {
            const b: Business = { id: uid(), name, start, brief, styleId: null, ottoId: null, bots: {}, created: Date.now() };
            const otto = await ensureOtto(b, p.kwants, engines, lang);
            p.onBotsAdded([otto]);
            await sendTo(otto.id, kickoff(b));
            update((s) => ({ ...s, businesses: [...s.businesses, { ...b, ottoId: otto.id }], activeId: b.id, launches: { ...s.launches, [otto.id]: Date.now() } }));
            setCreating(false);
          }}
        />
      ) : (
        <Desk
          {...p}
          t={t}
          lang={lang}
          state={state}
          biz={biz}
          engines={engines}
          working={working}
          update={update}
          patchBiz={patchBiz}
          onNew={() => setCreating(true)}
        />
      )}
    </main>
  );
};

// ---- Start: the four ways in ----

const Onboarding: React.FC<{ t: T; canCancel: boolean; onCancel: () => void; onCreate: (s: StartKind, name: string, brief: string) => Promise<void> }> = ({ t, canCancel, onCancel, onCreate }) => {
  const [start, setStart] = useState<StartKind | null>(null);
  const [name, setName] = useState('');
  const [brief, setBrief] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const pick = START.find((s) => s.id === start);
  return (
    <div className="flex-1 overflow-y-auto px-4 py-10">
      <div className="mx-auto max-w-3xl">
        <div className="flex items-center gap-3">
          <OttoMark size={56} busy={busy} />
          <div>
            <h1 className="text-2xl font-semibold">{t('welcome')}</h1>
            <p className="biz-muted text-sm mt-1">{t('welcomeSub')}</p>
          </div>
          {canCancel && (
            <button type="button" onClick={onCancel} className="ml-auto biz-muted p-2 rounded-lg" aria-label={t('back')}>
              <X size={18} />
            </button>
          )}
        </div>
        {!pick ? (
          <div className="grid sm:grid-cols-2 gap-3 mt-8">
            {START.map((s) => (
              <button key={s.id} type="button" onClick={() => setStart(s.id)} className="biz-app text-left rounded-2xl p-5">
                <div className="font-semibold">{t(s.title)}</div>
                <div className="biz-muted text-sm mt-1">{t(s.sub)}</div>
              </button>
            ))}
          </div>
        ) : (
          <form
            className="biz-panel border rounded-2xl p-5 mt-8 flex flex-col gap-3"
            onSubmit={async (e) => {
              e.preventDefault();
              if (!name.trim() || busy) return;
              setBusy(true);
              setErr(null);
              try {
                await onCreate(pick.id, name.trim(), brief.trim());
              } catch (x) {
                setErr(t('error', { e: errText(x) }));
                setBusy(false);
              }
            }}
          >
            <div className="font-semibold">{t(pick.title)}</div>
            <label className="text-sm biz-muted" htmlFor="biz-name">{t('nameLabel')}</label>
            <input id="biz-name" className="biz-input px-3 py-2" value={name} onChange={(e) => setName(e.target.value)} placeholder={t('namePh')} autoFocus />
            <textarea className="biz-input px-3 py-2 min-h-[110px]" value={brief} onChange={(e) => setBrief(e.target.value)} placeholder={t(pick.ph)} aria-label={t(pick.ph)} />
            {err && <p className="text-sm" style={{ color: 'var(--bz-warn)' }}>{err}</p>}
            <div className="flex gap-2 justify-end">
              <button type="button" className="px-3 py-2 rounded-lg biz-muted" onClick={() => setStart(null)}>{t('back')}</button>
              <button type="submit" disabled={!name.trim() || busy} className="biz-accent px-4 py-2 rounded-lg font-medium disabled:opacity-50 inline-flex items-center gap-2">
                {busy && <Loader2 size={14} className="animate-spin" />} {busy ? t('creating') : t('create')}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
};

// ---- The desk ----

interface DeskProps extends Props {
  t: T;
  lang: Lang;
  state: BizState;
  biz: Business;
  engines: ReturnType<typeof useEngines>['engines'];
  working: string[];
  update: (f: (s: BizState) => BizState) => void;
  patchBiz: (id: string, f: (b: Business) => Business) => void;
  onNew: () => void;
  openTool?: (fn: FnId) => void;
}

const Desk: React.FC<DeskProps> = (d) => {
  const { t, state, biz, update } = d;
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState<FnId | null>(null);
  const shown = APPS.filter((a) => !query.trim() || t(a.label).toLowerCase().includes(query.trim().toLowerCase()));
  const launch = (id: AppId) => {
    if (isFn(id)) setOpen(id);
    else if (id === 'inbox') d.onOpenInbox();
    else if (id === 'connectors') d.onOpenConnectors();
    else d.onOpenRoutines();
  };
  const themeNext = { system: 'light', light: 'dark', dark: 'system' } as const;
  const ThemeIcon = state.theme === 'light' ? Sun : state.theme === 'dark' ? Moon : Monitor;
  return (
    <div className="biz-desk">
      {/* Top tool bar */}
      <header className="col-span-full flex items-center gap-2 px-3 py-2 border-b biz-line biz-panel flex-wrap">
        <OttoMark size={28} busy={d.working.length > 0} />
        <select
          className="biz-input px-2 py-1 text-sm font-medium max-w-[12rem]"
          value={biz.id}
          onChange={(e) => update((s) => ({ ...s, activeId: e.target.value }))}
          aria-label={t('business')}
        >
          {state.businesses.map((b) => (
            <option key={b.id} value={b.id}>{b.name}</option>
          ))}
        </select>
        <button type="button" onClick={d.onNew} className="inline-flex items-center gap-1 text-sm px-2 py-1 rounded-lg biz-muted" title={t('newBusiness')}>
          <Plus size={15} /> <span className="hidden sm:inline">{t('newBusiness')}</span>
        </button>
        <div className="flex-1 min-w-[8rem] max-w-md mx-auto relative">
          <Search size={14} className="absolute left-2.5 top-1/2 -translate-y-1/2 biz-muted" aria-hidden="true" />
          <input
            className="biz-input w-full pl-8 pr-2 py-1.5 text-sm"
            placeholder={t('search')}
            aria-label={t('search')}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && shown[0]) launch(shown[0].id);
              if (e.key === 'Escape') setQuery('');
            }}
          />
        </div>
        {d.working.length > 0 && <span className="text-xs px-2 py-1 rounded-full biz-raised">{t('running', { n: d.working.length })}</span>}
        <select className="biz-input px-2 py-1 text-sm" value={d.lang} onChange={(e) => update((s) => ({ ...s, lang: e.target.value as Lang }))} aria-label={t('language')}>
          {LANGS.map((l) => (
            <option key={l.id} value={l.id}>{l.label}</option>
          ))}
        </select>
        <button
          type="button"
          className="p-2 rounded-lg biz-muted"
          onClick={() => update((s) => ({ ...s, theme: themeNext[s.theme] }))}
          title={`${t('theme')}: ${t(state.theme === 'light' ? 'themeLight' : state.theme === 'dark' ? 'themeDark' : 'themeSystem')}`}
          aria-label={t('theme')}
        >
          <ThemeIcon size={16} />
        </button>
      </header>

      {/* Tools, big icons */}
      <section className="biz-main min-h-0 overflow-y-auto p-6" aria-label={t('apps')}>
        <div className="grid gap-5 justify-center" style={{ gridTemplateColumns: 'repeat(auto-fill, minmax(104px, 1fr))' }}>
          {shown.map((a) => (
            <button key={a.id} type="button" onClick={() => launch(a.id)} className="biz-app rounded-2xl p-3 flex flex-col items-center gap-2">
              <span className="biz-icon" style={{ background: a.color }}>
                <a.icon size={28} aria-hidden="true" />
              </span>
              <span className="text-xs text-center font-medium leading-tight">{t(a.label)}</span>
            </button>
          ))}
        </div>
      </section>

      {/* Otto and the team */}
      <OttoPanel {...d} />

      {/* Four widgets */}
      <Widgets {...d} openTool={setOpen} />

      {/* Dock with every tool */}
      <nav className="col-span-full flex justify-center gap-1.5 px-3 py-2 border-t biz-line biz-panel overflow-x-auto" aria-label={t('apps')}>
        {APPS.map((a) => (
          <button key={a.id} type="button" onClick={() => launch(a.id)} title={t(a.label)} aria-label={t(a.label)} className="shrink-0 w-9 h-9 rounded-xl grid place-items-center text-white" style={{ background: a.color }}>
            <a.icon size={18} aria-hidden="true" />
          </button>
        ))}
      </nav>

      {open && <TaskSheet {...d} fn={open} onClose={() => setOpen(null)} />}
    </div>
  );
};

// ---- Handing a task to a bot ----

const TaskSheet: React.FC<DeskProps & { fn: FnId; onClose: () => void }> = (d) => {
  const { t, biz, fn } = d;
  const spec = SPECS[fn];
  const [text, setText] = useState('');
  const auto = useMemo(() => pickStyle(`${biz.name} ${biz.brief} ${text}`), [biz.name, biz.brief, text]);
  const [styleId, setStyleId] = useState<string | null>(biz.styleId);
  const style = styleById(styleId) ?? auto;
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [done, setDone] = useState<Kwant | null>(null);
  const [asked, setAsked] = useState(false);
  const [never, setNever] = useState(false);
  const others = d.working.filter((id) => id !== biz.bots[fn]);
  const needsWarning = others.length > 0 && !d.state.costOk && !asked;
  const model = pickModel(spec.tier, d.engines);

  const go = async () => {
    if (needsWarning) {
      setAsked(true);
      return;
    }
    setBusy(true);
    setErr(null);
    try {
      const added: Kwant[] = [];
      let kwants = d.kwants;
      const otto = await ensureOtto(biz, kwants, d.engines, d.lang);
      if (!kwants.some((k) => k.id === otto.id)) (added.push(otto), (kwants = [...kwants, otto]));
      const b2: Business = { ...biz, ottoId: otto.id, styleId: fn === 'site' ? style.id : biz.styleId };
      const bot = await ensureBot(fn, b2, kwants, d.engines, d.lang);
      if (!kwants.some((k) => k.id === bot.id)) added.push(bot);
      else if (fn === 'site' && biz.styleId !== style.id) await updatePersona(bot, botPersona(spec, b2, d.lang));
      const styleLine = fn === 'site' ? `\nStyle: ${style.name} (use the style skill in your instructions).` : '';
      await sendTo(bot.id, `Task from Otto for "${biz.name}":\n${text.trim() || t(APPS.find((a) => a.id === fn)!.label)}${styleLine}`);
      if (added.length) d.onBotsAdded(added);
      d.patchBiz(biz.id, (b) => ({ ...b2, bots: { ...b.bots, [fn]: bot.id } }));
      d.update((s) => ({ ...s, costOk: s.costOk || never, launches: { ...s.launches, [bot.id]: Date.now() } }));
      setDone(bot);
    } catch (x) {
      setErr(t('error', { e: errText(x) }));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-40 grid place-items-center bg-black/40 p-4" role="dialog" aria-modal="true" aria-labelledby="biz-task-title" onKeyDown={(e) => e.key === 'Escape' && d.onClose()}>
      <div className="biz-panel border rounded-2xl w-full max-w-lg p-5 flex flex-col gap-3" style={{ color: 'var(--bz-text)' }}>
        <div className="flex items-center gap-2">
          <Bot size={18} aria-hidden="true" />
          <h2 id="biz-task-title" className="font-semibold flex-1">{t(APPS.find((a) => a.id === fn)!.label)} · {spec.name}</h2>
          <button type="button" onClick={d.onClose} aria-label={t('back')} className="biz-muted p-1 rounded"><X size={16} /></button>
        </div>
        {done ? (
          <>
            <p className="text-sm">{t('handed', { bot: done.name })}</p>
            <div className="flex justify-end gap-2">
              <button type="button" className="biz-accent px-4 py-2 rounded-lg inline-flex items-center gap-2" onClick={() => (d.onOpenBot(done.id), d.onClose())}>
                <ExternalLink size={14} /> {t('openChat')}
              </button>
            </div>
          </>
        ) : (
          <>
            <label htmlFor="biz-brief" className="text-sm biz-muted">{t('briefLabel')}</label>
            <textarea id="biz-brief" className="biz-input px-3 py-2 min-h-[100px]" value={text} onChange={(e) => setText(e.target.value)} autoFocus />
            {fn === 'site' && (
              <label className="text-sm flex flex-col gap-1">
                <span className="biz-muted">{t('styleLabel')}</span>
                <select className="biz-input px-2 py-1.5" value={styleId ?? ''} onChange={(e) => setStyleId(e.target.value || null)}>
                  <option value="">{t('styleAuto')}: {auto.name}</option>
                  {WEB_STYLES.map((s) => (
                    <option key={s.id} value={s.id}>{s.name}</option>
                  ))}
                </select>
              </label>
            )}
            <p className="text-xs biz-muted">
              {t('modelLabel')}: {pickLabel(model, d.engines)} · {t(TIER_WORD[spec.tier])}
            </p>
            {asked && !d.state.costOk && (
              <div className="rounded-xl p-3 text-sm border" style={{ borderColor: 'var(--bz-warn)' }} role="alert">
                <div className="font-semibold" style={{ color: 'var(--bz-warn)' }}>{t('costTitle')}</div>
                <p className="mt-1">{t('costBody', { n: others.length })}</p>
                <label className="mt-2 flex items-center gap-2 text-xs biz-muted">
                  <input type="checkbox" checked={never} onChange={(e) => setNever(e.target.checked)} /> {t('costNever')}
                </label>
              </div>
            )}
            {err && <p className="text-sm" style={{ color: 'var(--bz-warn)' }}>{err}</p>}
            <div className="flex justify-end gap-2">
              <button type="button" className="px-3 py-2 rounded-lg biz-muted" onClick={d.onClose}>{asked ? t('costCancel') : t('back')}</button>
              <button type="button" onClick={go} disabled={busy} className="biz-accent px-4 py-2 rounded-lg font-medium inline-flex items-center gap-2 disabled:opacity-50">
                {busy && <Loader2 size={14} className="animate-spin" />} {busy ? t('handing') : asked ? t('costGo') : t('hand')}
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
};

// ---- Right: Otto, his chat and the team ----

const OttoPanel: React.FC<DeskProps> = (d) => {
  const { t, biz } = d;
  const otto = biz.ottoId ? d.kwants.find((k) => k.id === biz.ottoId) : null;
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [value, setValue] = useState('');
  const [sending, setSending] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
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
  const team = (Object.keys(biz.bots) as FnId[]).map((fn) => ({ fn, k: d.kwants.find((k) => k.id === biz.bots[fn]) })).filter((x) => x.k);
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
    <aside className="biz-side min-h-0 border-l biz-line biz-panel flex flex-col" aria-label={t('ottoSays')}>
      <div className="flex items-center gap-2 p-3 border-b biz-line">
        <OttoMark size={36} busy={!!otto && d.working.includes(otto.id)} />
        <div className="min-w-0 flex-1">
          <div className="font-semibold truncate">{otto?.name ?? 'Otto'}</div>
          <div className="text-xs biz-muted truncate">{otto ? `${pickLabel(otto.preferred_model, d.engines)} · ${t(TIER_WORD[OTTO_TIER])}` : t('ottoWaking')}</div>
        </div>
        {otto && (
          <button type="button" className="biz-muted p-1.5 rounded" title={t('fullChat')} aria-label={t('fullChat')} onClick={() => d.onOpenBot(otto.id)}>
            <ExternalLink size={15} />
          </button>
        )}
      </div>
      <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-2 text-sm" aria-live="polite">
        {msgs.map((m) => (
          <div key={m.id} className={`rounded-xl px-3 py-2 whitespace-pre-wrap break-words ${m.sender_role === 'user' ? 'biz-raised self-end max-w-[90%]' : 'border biz-line'}`}>
            {m.text.length > 600 ? `${m.text.slice(0, 600)}…` : m.text}
          </div>
        ))}
      </div>
      <div className="p-3 border-t biz-line">
        <div className="text-2xs font-semibold uppercase tracking-wider biz-muted mb-1">{t('team')}</div>
        {team.length === 0 ? (
          <p className="text-xs biz-muted">{t('noTeam')}</p>
        ) : (
          <ul className="flex flex-col gap-1 max-h-32 overflow-y-auto">
            {team.map(({ fn, k }) => (
              <li key={fn}>
                <button type="button" onClick={() => d.onOpenBot(k!.id)} className="w-full flex items-center gap-2 text-left text-xs px-2 py-1 rounded-lg">
                  <span className="w-2 h-2 rounded-full" style={{ background: d.working.includes(k!.id) ? 'var(--bz-ok)' : 'var(--bz-line)' }} aria-hidden="true" />
                  <span className="font-medium truncate flex-1">{k!.name}</span>
                  <span className="biz-muted">{t(TIER_WORD[SPECS[fn].tier])}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      <form
        className="p-3 border-t biz-line flex items-end gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        {otto ? (
          <>
            <textarea
              ref={textareaRef}
              className="biz-input flex-1 px-2 py-1.5 text-sm resize-none"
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
            <MicButton d={dict} phone={d.phone} />
            <button type="submit" disabled={!value.trim() || sending} className="biz-accent w-9 h-9 rounded-lg grid place-items-center disabled:opacity-50" aria-label={t('send')}>
              {sending ? <Loader2 size={15} className="animate-spin" /> : <Send size={15} />}
            </button>
          </>
        ) : (
          <button
            type="button"
            className="biz-accent w-full px-3 py-2 rounded-lg text-sm"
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
    </aside>
  );
};

// ---- Bottom: four widgets the person arranges ----

const Widgets: React.FC<DeskProps> = (d) => {
  const { t, state, update } = d;
  const drag = useRef<number | null>(null);
  const set = (i: number, w: WidgetId) => update((s) => ({ ...s, widgets: s.widgets.map((x, j) => (j === i ? w : x)) }));
  const move = (from: number, to: number) =>
    update((s) => {
      const w = [...s.widgets];
      [w[from], w[to]] = [w[to], w[from]];
      return { ...s, widgets: w };
    });
  return (
    <section className="biz-widgets min-h-0 grid grid-cols-2 md:grid-cols-4 gap-2 p-2 border-t biz-line" aria-label={t('widgets')}>
      {state.widgets.slice(0, 4).map((w, i) => (
        <div
          key={`${i}-${w}`}
          className="biz-panel border rounded-xl min-h-0 flex flex-col overflow-hidden"
          draggable
          onDragStart={() => (drag.current = i)}
          onDragOver={(e) => e.preventDefault()}
          onDrop={() => drag.current !== null && drag.current !== i && move(drag.current, i)}
        >
          <div className="flex items-center gap-1 px-2 py-1 border-b biz-line">
            <GripVertical size={13} className="biz-muted cursor-grab" aria-hidden="true" />
            <select className="bg-transparent text-xs font-semibold flex-1 min-w-0" value={w} onChange={(e) => set(i, e.target.value as WidgetId)} aria-label={t('swap')}>
              {ALL_WIDGETS.map((x) => (
                <option key={x} value={x}>{t(WIDGET_WORD[x])}</option>
              ))}
            </select>
          </div>
          <div className="flex-1 min-h-0 overflow-y-auto p-2 text-xs">
            <Widget id={w} {...d} />
          </div>
        </div>
      ))}
    </section>
  );
};

const Sample: React.FC<{ t: T }> = ({ t }) => <span className="inline-block text-[10px] px-1.5 rounded-full biz-raised biz-muted mb-1">{t('sample')}</span>;

const Bars: React.FC<{ values: number[] }> = ({ values }) => {
  const max = Math.max(...values, 1);
  return (
    <div className="flex items-end gap-1 h-12" aria-hidden="true">
      {values.map((v, i) => (
        <span key={i} className="flex-1 rounded-sm" style={{ height: `${(v / max) * 100}%`, background: 'var(--bz-accent)', opacity: 0.35 + (0.65 * (i + 1)) / values.length }} />
      ))}
    </div>
  );
};

const Widget: React.FC<DeskProps & { id: WidgetId }> = (d) => {
  const { t, id, biz } = d;
  const [profiles, setProfiles] = useState<Profile[] | null>(null);
  useEffect(() => {
    if (id !== 'usage') return;
    fetch('/api/profiles')
      .then((r) => (r.ok ? r.json() : []))
      .then((x) => setProfiles(Array.isArray(x) ? x : []))
      .catch(() => setProfiles([]));
  }, [id]);
  if (id === 'bots') {
    const ids = [biz.ottoId, ...Object.values(biz.bots)].filter(Boolean) as string[];
    const bots = ids.map((x) => d.kwants.find((k) => k.id === x)).filter(Boolean) as Kwant[];
    if (!bots.length) return <p className="biz-muted">{t('noTeam')}</p>;
    return (
      <ul className="flex flex-col gap-1">
        {bots.map((k) => (
          <li key={k.id}>
            <button type="button" className="w-full flex items-center gap-2 text-left" onClick={() => d.onOpenBot(k.id)}>
              <span className="w-2 h-2 rounded-full" style={{ background: d.working.includes(k.id) ? 'var(--bz-ok)' : 'var(--bz-line)' }} aria-hidden="true" />
              <span className="truncate flex-1">{k.name}</span>
              <span className="biz-muted shrink-0">{d.working.includes(k.id) ? '●' : t('idleBots')}</span>
            </button>
          </li>
        ))}
      </ul>
    );
  }
  if (id === 'usage') {
    const rows = (profiles ?? []).map((p) => ({ p, s: usageSummary(p, Date.now(), p.name) })).filter((x) => x.s);
    if (!rows.length) return <p className="biz-muted">{t('noUsage')}</p>;
    return (
      <ul className="flex flex-col gap-1">
        {rows.map(({ p, s }) => (
          <li key={p.id} style={{ color: s!.low ? 'var(--bz-warn)' : undefined }}>{s!.text}</li>
        ))}
      </ul>
    );
  }
  if (id === 'approvals')
    return (
      <div className="flex flex-col gap-2">
        <p className="biz-muted">{t('approvalsNote')}</p>
        <button type="button" className="biz-accent self-start px-2 py-1 rounded-md" onClick={d.onOpenInbox}>{t('openInbox')}</button>
      </div>
    );
  if (id === 'leads')
    return (
      <>
        <Sample t={t} />
        <Bars values={[2, 3, 1, 4, 6, 5, 8]} />
      </>
    );
  if (id === 'site')
    return (
      <>
        <Sample t={t} />
        <Bars values={[40, 52, 47, 61, 58, 73, 90]} />
      </>
    );
  if (id === 'campaigns')
    return (
      <>
        <Sample t={t} />
        <ul className="flex flex-col gap-1">
          <li className="flex justify-between"><span>Meta · Lead</span><span className="biz-muted">€ 12 / lead</span></li>
          <li className="flex justify-between"><span>Google · Search</span><span className="biz-muted">€ 0,84 / click</span></li>
        </ul>
      </>
    );
  return (
    <div className="flex flex-col gap-2">
      <p className="biz-muted">{t('newsEmpty')}</p>
      <button type="button" className="biz-accent self-start px-2 py-1 rounded-md" onClick={() => d.openTool?.('research')}>{t('appResearch')}</button>
    </div>
  );
};
