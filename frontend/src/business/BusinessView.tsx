// Business: start a business with Otto, then run it from one desk. A top bar, a desk with the business
// card, Otto's chat and a dock of tools, a right rail (status, suggested tasks, activity) and widgets
// below. It reflows for any width, not just full screen. Every bot is an ordinary kwant bot, so
// approvals, routines and the Inbox apply as usual.
import React, { useEffect, useMemo, useState } from 'react';
import { ExternalLink, Globe, Loader2, Monitor, Moon, Plus, Search, Sun, X } from 'lucide-react';
import { useEngines } from '../useEngines';
import { LANGS, defaultLang, translator, type Lang, type T } from './i18n';
import { ensureOtto, kickoff, loadState, readyEngines, saveState, sendTo, workingIds, type BizState, type Business, type FnId, type StartKind } from './otto';
import { OttoMark } from './OttoMark';
import { errText, isFn, siteOf, type AppId, type DeskProps, type Props } from './apps';
import { LaunchSheet, type Sheet } from './Launch';
import { useLaunch } from './firstSteps';
import { Dock, OttoWindow, PlanCard, RightRail } from './DeskParts';
import { TaskSheet } from './TaskSheet';
import { Widgets } from './Widgets';
import { Menu } from './Menu';
import { lean } from './lean';
import './business.css';

const START: Array<{ id: StartKind; title: 'startIdea' | 'startSite' | 'startFind' | 'startFuzzy'; sub: 'startIdeaSub' | 'startSiteSub' | 'startFindSub' | 'startFuzzySub'; ph: 'ideaPh' | 'sitePh' | 'findPh' | 'fuzzyPh' }> = [
  { id: 'idea', title: 'startIdea', sub: 'startIdeaSub', ph: 'ideaPh' },
  { id: 'site', title: 'startSite', sub: 'startSiteSub', ph: 'sitePh' },
  { id: 'find', title: 'startFind', sub: 'startFindSub', ph: 'findPh' },
  { id: 'fuzzy', title: 'startFuzzy', sub: 'startFuzzySub', ph: 'fuzzyPh' },
];

const uid = () => Math.random().toString(36).slice(2, 10);

/** The app's own language when the person picked one, else the browser's. */
function appLang(): Lang {
  try {
    const saved = localStorage.getItem('kwnt.language');
    if (saved) return defaultLang(saved);
  } catch {
    // private mode: the browser's language
  }
  return defaultLang(typeof navigator === 'undefined' ? null : navigator.language);
}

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
  useEffect(() => {
    const read = () => setState(loadState(p.spaceId));
    read();
    // Another tab moved the business on: a save from here must not put it back a step.
    window.addEventListener('storage', read);
    return () => window.removeEventListener('storage', read);
  }, [p.spaceId]);
  const update = (f: (s: BizState) => BizState) =>
    setState((s) => {
      const n = f(s);
      saveState(p.spaceId, n);
      return n;
    });
  const lang: Lang = state.lang ?? appLang();
  const t = useMemo(() => translator(lang), [lang]);
  const systemLight = useSystemLight();
  const light = state.theme === 'light' || (state.theme === 'system' && systemLight);
  const { engines } = useEngines(true);
  const [creating, setCreating] = useState(state.businesses.length === 0);
  const biz = state.businesses.find((b) => b.id === state.activeId) ?? state.businesses[0] ?? null;
  const patchBiz = (id: string, f: (b: Business) => Business) => update((s) => ({ ...s, businesses: s.businesses.map((b) => (b.id === id ? f(b) : b)) }));
  const working = workingIds(state);

  // translate="no": this page has its own words in three languages
  return (
    <main className="biz flex-1 min-w-0 min-h-0 flex flex-col" data-theme={light ? 'light' : 'dark'} lang={lang} translate="no" onPointerMove={lean}>
      {creating || !biz ? (
        <Onboarding
          t={t}
          canCancel={!!biz}
          onCancel={() => setCreating(false)}
          onCreate={async (start, name, brief) => {
            const b: Business = { id: uid(), name, start, brief, styleId: null, ottoId: null, bots: {}, created: Date.now() };
            const otto = await ensureOtto(b, p.kwants, await readyEngines(engines), lang);
            p.onBotsAdded([otto]);
            await sendTo(otto.id, kickoff(b));
            update((s) => ({ ...s, businesses: [...s.businesses, { ...b, ottoId: otto.id, stage: 'plan' }], activeId: b.id, launches: { ...s.launches, [otto.id]: Date.now() } }));
            setCreating(false);
          }}
        />
      ) : (
        <Desk {...p} t={t} lang={lang} state={state} biz={biz} engines={engines} working={working} update={update} patchBiz={patchBiz} onNew={() => setCreating(true)} />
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
    <div className="flex-1 overflow-y-auto px-4 py-10 biz-dots">
      <div className="mx-auto max-w-3xl">
        <div className="flex items-center gap-3">
          <OttoMark size={56} busy={busy} />
          <div>
            <h1 className="text-display font-semibold">{t('welcome')}</h1>
            <p className="biz-muted text-ui mt-1">{t('welcomeSub')}</p>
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
              <button key={s.id} type="button" onClick={() => setStart(s.id)} className="biz-card biz-start text-left p-5">
                <div className="font-semibold">{t(s.title)}</div>
                <div className="biz-muted text-ui mt-1">{t(s.sub)}</div>
              </button>
            ))}
          </div>
        ) : (
          <form
            className="biz-card p-5 mt-8 flex flex-col gap-3"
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
            <label className="text-ui biz-muted" htmlFor="biz-name">{t('nameLabel')}</label>
            <input id="biz-name" className="biz-input px-3 py-2" value={name} onChange={(e) => setName(e.target.value)} placeholder={t('namePh')} autoFocus />
            <textarea className="biz-input px-3 py-2 min-h-[110px]" value={brief} onChange={(e) => setBrief(e.target.value)} placeholder={t(pick.ph)} aria-label={t(pick.ph)} />
            {err && <p className="text-ui" style={{ color: 'var(--bz-warn)' }}>{err}</p>}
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

const Desk: React.FC<Omit<DeskProps, 'openTool' | 'openSheet' | 'launch'>> = (props) => {
  const { t, state, biz, update } = props;
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState<FnId | null>(null);
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const steps = useLaunch(props);
  const d: DeskProps = { ...props, openTool: setOpen, openSheet: setSheet, launch: steps };
  const launch = (id: AppId) => {
    if (isFn(id)) setOpen(id);
    else if (id === 'docs') setSheet({ kind: 'docs' });
    else if (id === 'inbox') d.onOpenInbox();
    else if (id === 'connectors') d.onOpenConnectors();
    else d.onOpenRoutines();
  };
  const themeNext = { system: 'light', light: 'dark', dark: 'system' } as const;
  const ThemeIcon = state.theme === 'light' ? Sun : state.theme === 'dark' ? Moon : Monitor;
  const site = siteOf(biz.brief);
  const today = new Date().toLocaleDateString(props.lang, { weekday: 'short', day: 'numeric', month: 'short' });
  return (
    <div className="biz-scroll">
      <header className="biz-top">
        <OttoMark size={28} busy={d.working.length > 0} />
        <Menu strong label={t('business')} value={biz.id} onChange={(v) => update((s) => ({ ...s, activeId: v }))} items={state.businesses.map((b) => ({ value: b.id, label: b.name, hint: siteOf(b.brief)?.replace(/^https?:\/\//, '') }))} />
        {site && (
          <a href={site} target="_blank" rel="noreferrer" className="biz-pill hidden sm:inline-flex" title={t('openSite')}>
            <span className="biz-dot" aria-hidden="true" />
            <Globe size={13} aria-hidden="true" />
            <span className="truncate max-w-[12rem]">{site.replace(/^https?:\/\//, '')}</span>
            <ExternalLink size={12} aria-hidden="true" />
          </a>
        )}
        <div className="biz-search" data-filled={query ? '' : undefined}>
          <Search size={14} className="absolute left-3 top-1/2 -translate-y-1/2 biz-muted" aria-hidden="true" />
          <input
            className="biz-input w-full pl-8 pr-2 py-1.5 text-ui rounded-full"
            placeholder={t('search')}
            aria-label={t('search')}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') setQuery('');
            }}
          />
        </div>
        <div className="flex items-center gap-1 ml-auto">
          {d.working.length > 0 && <span className="biz-pill">{t('running', { n: d.working.length })}</span>}
          <Menu align="right" label={t('language')} value={d.lang} onChange={(v) => update((s) => ({ ...s, lang: v }))} items={LANGS.map((l) => ({ value: l.id, label: l.id.toUpperCase(), hint: l.label }))} />
          <button
            type="button"
            className="biz-ghost p-2 rounded-full"
            onClick={() => update((s) => ({ ...s, theme: themeNext[s.theme] }))}
            title={`${t('theme')}: ${t(state.theme === 'light' ? 'themeLight' : state.theme === 'dark' ? 'themeDark' : 'themeSystem')}`}
            aria-label={t('theme')}
          >
            <ThemeIcon size={16} />
          </button>
          <button type="button" data-magnetic onClick={d.onNew} className="biz-pill biz-pill-strong" title={t('newBusiness')}>
            <Plus size={14} aria-hidden="true" /> <span className="hidden md:inline">{t('newBusiness')}</span>
          </button>
        </div>
      </header>

      <div className="biz-stage">
        <section className="biz-canvas" aria-label={t('desk')}>
          <div className="biz-canvas-meta text-meta biz-muted">{today}</div>
          <div className="biz-canvas-grid">
            <PlanCard {...d} />
            <OttoWindow {...d} />
          </div>
          <Dock {...d} query={query} onLaunch={launch} />
        </section>
        <RightRail {...d} />
      </div>

      <Widgets {...d} />

      {open && <TaskSheet {...d} fn={open} onClose={() => setOpen(null)} />}
      {sheet && <LaunchSheet {...d} sheet={sheet} onClose={() => setSheet(null)} />}
    </div>
  );
};
