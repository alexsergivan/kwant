// The widgets under the desk: the person picks which, in which order (drag), and swaps any of them.
import React, { useEffect, useRef, useState } from 'react';
import { GripVertical } from 'lucide-react';
import type { Kwant } from '../components/Sidebar';
import { usageSummary, type Profile } from '../profiles';
import type { Key, T } from './i18n';
import { ALL_WIDGETS, type WidgetId } from './otto';
import type { DeskProps } from './apps';

const WIDGET_WORD: Record<WidgetId, Key> = { bots: 'wBots', leads: 'wLeads', news: 'wNews', usage: 'wUsage', approvals: 'wApprovals', site: 'wSite', campaigns: 'wCampaigns' };

export const Widgets: React.FC<DeskProps> = (d) => {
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
    <section className="biz-widgets" aria-label={t('widgets')}>
      {state.widgets.slice(0, 4).map((w, i) => (
        <div
          key={`${i}-${w}`}
          className="biz-card biz-widget flex flex-col overflow-hidden"
          draggable
          onDragStart={() => (drag.current = i)}
          onDragOver={(e) => e.preventDefault()}
          onDrop={() => drag.current !== null && drag.current !== i && move(drag.current, i)}
        >
          <div className="flex items-center gap-1 px-4 pt-3 pb-1">
            <GripVertical size={14} className="biz-muted cursor-grab shrink-0" aria-hidden="true" />
            <select className="bg-transparent text-ui font-semibold flex-1 min-w-0" value={w} onChange={(e) => set(i, e.target.value as WidgetId)} aria-label={t('swap')}>
              {ALL_WIDGETS.map((x) => (
                <option key={x} value={x}>{t(WIDGET_WORD[x])}</option>
              ))}
            </select>
          </div>
          <div className="flex-1 min-h-0 overflow-y-auto px-4 pb-4 pt-1 text-ui">
            <Widget id={w} {...d} />
          </div>
        </div>
      ))}
    </section>
  );
};

const Sample: React.FC<{ t: T }> = ({ t }) => <span className="inline-block text-meta px-1.5 rounded-full biz-raised biz-muted mb-1">{t('sample')}</span>;

const Bars: React.FC<{ values: number[] }> = ({ values }) => {
  const max = Math.max(...values, 1);
  return (
    <div className="flex items-end gap-1.5 h-24 mt-2" aria-hidden="true">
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
