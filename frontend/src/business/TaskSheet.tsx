// Handing a task to one of Otto's bots: what to do, the website style, the model it runs on, and the
// cost warning before a second bot starts while others work.
import React, { useMemo, useState } from 'react';
import { Bot, ExternalLink, Loader2, X } from 'lucide-react';
import type { Kwant } from '../components/Sidebar';
import { pickLabel } from '../engines';
import { WEB_STYLES, pickStyle, styleById } from './styles';
import { SPECS, botPersona, ensureBot, ensureOtto, modelInText, modelOptions, pickModel, sendTo, updateBot, type Business, type FnId } from './otto';
import { Menu } from './Menu';
import { TIER_WORD, appOf, errText, type DeskProps } from './apps';

export const TaskSheet: React.FC<DeskProps & { fn: FnId; onClose: () => void }> = (d) => {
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
  // The model: what the person picked here, else one named in the task ("…con Opus"), else the tier's pick.
  const [picked, setPicked] = useState<string>('');
  const named = useMemo(() => modelInText(text, d.engines), [text, d.engines]);
  const tierModel = pickModel(spec.tier, d.engines);
  const model = picked || named || tierModel;
  const options = useMemo(() => modelOptions(d.engines), [d.engines]);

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
      let bot = await ensureBot(fn, b2, kwants, d.engines, d.lang, model);
      if (!kwants.some((k) => k.id === bot.id)) added.push(bot);
      else {
        const persona = fn === 'site' && biz.styleId !== style.id ? botPersona(spec, b2, d.lang) : undefined;
        if (persona || bot.preferred_model !== model) {
          bot = await updateBot(bot, { ...(persona ? { persona_prompt: persona } : {}), preferred_model: model });
          d.onBotsChanged?.([bot]);
        }
      }
      const styleLine = fn === 'site' ? `\nStyle: ${style.name} (use the style skill in your instructions).` : '';
      await sendTo(bot.id, `Task from Otto for "${biz.name}":\n${text.trim() || t(appOf(fn).label)}${styleLine}`);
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
    <div className="fixed inset-0 z-40 grid place-items-center bg-scrim p-4" role="dialog" aria-modal="true" aria-labelledby="biz-task-title" onKeyDown={(e) => e.key === 'Escape' && d.onClose()}>
      <div className="biz-panel border rounded-2xl w-full max-w-lg p-5 flex flex-col gap-3" style={{ color: 'var(--bz-text)' }}>
        <div className="flex items-center gap-2">
          <Bot size={18} aria-hidden="true" />
          <h2 id="biz-task-title" className="font-semibold flex-1">{t(appOf(fn).label)} · {spec.name}</h2>
          <button type="button" onClick={d.onClose} aria-label={t('back')} className="biz-muted p-1 rounded"><X size={16} /></button>
        </div>
        {done ? (
          <>
            <p className="text-ui">{t('handed', { bot: done.name })}</p>
            <div className="flex justify-end gap-2">
              <button type="button" className="biz-accent px-4 py-2 rounded-lg inline-flex items-center gap-2" onClick={() => (d.onOpenBot(done.id), d.onClose())}>
                <ExternalLink size={14} /> {t('openChat')}
              </button>
            </div>
          </>
        ) : (
          <>
            <label htmlFor="biz-brief" className="text-ui biz-muted">{t('briefLabel')}</label>
            <textarea id="biz-brief" className="biz-input px-3 py-2 min-h-[100px]" value={text} onChange={(e) => setText(e.target.value)} autoFocus />
            {fn === 'site' && (
              <div className="text-ui flex flex-col gap-1">
                <span className="biz-muted">{t('styleLabel')}</span>
                <Menu
                  label={t('styleLabel')}
                  className="biz-menu-wide"
                  value={styleId ?? ''}
                  onChange={(v) => setStyleId(v || null)}
                  items={[{ value: '', label: `${t('styleAuto')}: ${auto.name}` }, ...WEB_STYLES.map((s) => ({ value: s.id, label: s.name }))]}
                />
              </div>
            )}
            <div className="text-ui flex flex-col gap-1">
              <span className="biz-muted">{t('modelLabel')}</span>
              <Menu
                label={t('modelLabel')}
                className="biz-menu-wide"
                value={picked}
                onChange={setPicked}
                items={[
                  { value: '', label: named ? t('modelNamed', { m: pickLabel(named, d.engines) }) : t('modelAuto', { m: pickLabel(tierModel, d.engines) }), hint: t(TIER_WORD[spec.tier]) },
                  ...options.map((o) => ({ value: o.value, label: o.label, group: o.family })),
                ]}
              />
              <span className="text-meta biz-muted">{t('modelTip')}</span>
            </div>
            {asked && !d.state.costOk && (
              <div className="rounded-xl p-3 text-ui border" style={{ borderColor: 'var(--bz-warn)' }} role="alert">
                <div className="font-semibold" style={{ color: 'var(--bz-warn)' }}>{t('costTitle')}</div>
                <p className="mt-1">{t('costBody', { n: others.length })}</p>
                <label className="mt-2 flex items-center gap-2 text-meta biz-muted">
                  <input type="checkbox" checked={never} onChange={(e) => setNever(e.target.checked)} /> {t('costNever')}
                </label>
              </div>
            )}
            {err && <p className="text-ui" style={{ color: 'var(--bz-warn)' }}>{err}</p>}
            <div className="flex justify-end gap-2">
              <button type="button" className="px-3 py-2 rounded-lg biz-muted" onClick={d.onClose}>{asked ? t('costCancel') : t('back')}</button>
              <button type="button" data-magnetic data-progress={busy ? '' : undefined} onClick={go} disabled={busy} className="biz-accent px-4 py-2 rounded-lg font-medium inline-flex items-center gap-2 disabled:opacity-50">
                {busy && <Loader2 size={14} className="animate-spin" />} {busy ? t('handing') : asked ? t('costGo') : t('hand')}
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
};
