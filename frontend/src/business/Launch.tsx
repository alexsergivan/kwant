// The first two steps on the business card (plan, website), and the sheet that shows a document or the site.
import React, { useEffect, useState } from 'react';
import { CircleCheck, Circle, Download, Loader2, X } from 'lucide-react';
import { MarkdownRenderer } from '../components/MarkdownRenderer';
import { SpaceDocsTab } from '../components/SpaceDocsTab';
import { errText, type DeskProps } from './apps';
import { docText, previewDoc, siteFiles, waitsForPerson, type SiteFile } from './firstSteps';
import { planAsk, sendTo } from './otto';

export type Sheet = { kind: 'docs' } | { kind: 'plan'; doc: string } | { kind: 'site'; botId: string };

const Step: React.FC<{ state: 'todo' | 'doing' | 'done'; title: string; sub: string; action?: { label: string; run: () => void } }> = ({ state, title, sub, action }) => {
  const Icon = state === 'done' ? CircleCheck : state === 'doing' ? Loader2 : Circle;
  return (
    <li className="flex items-start gap-2 text-meta">
      <Icon size={15} className={`mt-0.5 shrink-0 ${state === 'doing' ? 'animate-spin motion-reduce:animate-none' : ''}`} style={{ color: state === 'done' ? 'var(--bz-ok)' : 'var(--bz-muted)' }} aria-hidden="true" />
      <span className="min-w-0 flex-1">
        <span className="block font-medium">{title}</span>
        <span className="block biz-muted">{sub}</span>
      </span>
      {action && (
        <button type="button" className="biz-pill shrink-0" onClick={action.run} aria-label={`${action.label}: ${title}`}>
          {action.label}
        </button>
      )}
    </li>
  );
};

/** Business plan → website: where each one stands and the way into it. */
export const LaunchSteps: React.FC<DeskProps> = (d) => {
  const { t, biz } = d;
  const { stage, planDoc } = biz;
  const siteBot = biz.bots.site && d.kwants.some((k) => k.id === biz.bots.site) ? biz.bots.site : null;
  const [ready, setReady] = useState(false);
  const [waits, setWaits] = useState(false);
  const [asking, setAsking] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    setReady(false);
    setWaits(false);
    const bot = stage === 'site' ? siteBot : stage === 'plan' ? biz.ottoId : null;
    if (!bot) return;
    let alive = true;
    const look = async () => {
      if (document.visibilityState !== 'visible') return;
      const [files, card] = await Promise.all([stage === 'site' ? siteFiles(bot) : [], waitsForPerson(bot)]);
      if (!alive) return;
      setReady(files.length > 0);
      setWaits(card);
    };
    // A failed look says nothing new; the next one is 15 s away.
    const tick = () => void look().catch(() => {});
    tick();
    const iv = window.setInterval(tick, 15_000);
    return () => {
      alive = false;
      window.clearInterval(iv);
    };
  }, [siteBot, stage, biz.ottoId]);
  // A business made before the plan step existed starts it from here.
  const start = async () => {
    setAsking(true);
    setErr(null);
    try {
      await sendTo(biz.ottoId!, planAsk(biz));
      d.patchBiz(biz.id, (b) => ({ ...b, stage: 'plan' }));
      d.update((s) => ({ ...s, launches: { ...s.launches, [biz.ottoId!]: Date.now() } }));
    } catch (e) {
      setErr(t('error', { e: errText(e) }));
    } finally {
      setAsking(false);
    }
  };
  const inbox = { label: t('openInbox'), run: d.onOpenInbox };
  const problem = err ?? (d.launch.err ? t('error', { e: d.launch.err }) : null);
  return (
    <div className="flex flex-col gap-2 border-t biz-line pt-3">
      <ul className="flex flex-col gap-2.5">
        <Step
          state={planDoc ? 'done' : stage || asking ? 'doing' : 'todo'}
          title={t('stepPlan')}
          sub={t(planDoc ? 'stepPlanDone' : waits ? 'stepWaits' : stage ? 'stepPlanDoing' : 'stepPlanTodo')}
          action={planDoc ? { label: t('open'), run: () => d.openSheet({ kind: 'plan', doc: planDoc }) } : waits ? inbox : !stage && !asking && biz.ottoId ? { label: t('startStep'), run: start } : undefined}
        />
        <Step
          state={ready ? 'done' : stage === 'filed' || stage === 'site' ? 'doing' : 'todo'}
          title={t('stepSite')}
          sub={t(ready ? 'stepSiteDone' : waits && stage === 'site' ? 'stepWaits' : stage === 'filed' || stage === 'site' ? 'stepSiteDoing' : 'stepSiteTodo')}
          action={ready ? { label: t('open'), run: () => d.openSheet({ kind: 'site', botId: siteBot! }) } : waits && stage === 'site' ? inbox : stage === 'site' && siteBot ? { label: t('follow'), run: () => d.onOpenBot(siteBot) } : undefined}
        />
      </ul>
      {problem && (
        <div className="text-meta flex items-start gap-2" role="alert" style={{ color: 'var(--bz-warn)' }}>
          <span className="flex-1">{problem}</span>
          {d.launch.err && (
            <button type="button" className="biz-pill" onClick={d.launch.retry}>
              {t('tryAgain')}
            </button>
          )}
        </div>
      )}
    </div>
  );
};

const PlanText: React.FC<{ spaceId: string; doc: string; onErr: (e: string) => void }> = ({ spaceId, doc, onErr }) => {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    docText(spaceId, doc).then((x) => alive && setText(x), (e) => alive && onErr(errText(e)));
    return () => {
      alive = false;
    };
  }, [spaceId, doc]); // eslint-disable-line react-hooks/exhaustive-deps
  return text === null ? <Loader2 size={18} className="animate-spin m-auto" aria-hidden="true" /> : <MarkdownRenderer content={text} className="biz-md" />;
};

const SiteFrame: React.FC<DeskProps & { botId: string; onErr: (e: string) => void }> = ({ t, biz, botId, onErr }) => {
  const [files, setFiles] = useState<SiteFile[]>([]);
  const [at, setAt] = useState('index.html');
  const [html, setHtml] = useState<string | null>(null);
  useEffect(() => {
    siteFiles(botId).then(setFiles, (e) => onErr(errText(e)));
  }, [botId]); // eslint-disable-line react-hooks/exhaustive-deps
  const file = files.find((f) => f.name === at);
  useEffect(() => {
    if (!file) return;
    let alive = true;
    setHtml(null);
    fetch(file.url)
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(`HTTP ${r.status}`))))
      .then((x) => alive && setHtml(previewDoc(x)), (e) => alive && onErr(errText(e)));
    return () => {
      alive = false;
    };
  }, [file?.id]); // eslint-disable-line react-hooks/exhaustive-deps
  const pages = files.filter((f) => /\.html?$/i.test(f.name));
  return (
    <div className="flex-1 min-h-0 flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-1.5">
        {pages.map((f) => (
          <button key={f.id} type="button" aria-pressed={f.name === at} className={`biz-pill ${f.name === at ? 'biz-pill-strong' : ''}`} onClick={() => setAt(f.name)}>
            {f.name.replace(/\.html?$/i, '')}
          </button>
        ))}
      </div>
      {/* sandbox with nothing allowed: the page a bot wrote runs no script and has no access to kwant */}
      {html === null ? <Loader2 size={18} className="animate-spin m-auto" aria-hidden="true" /> : <iframe title={`${biz.name}: ${at}`} sandbox="" srcDoc={html} className="flex-1 min-h-0 w-full rounded-xl border biz-line bg-white" />}
      <details className="text-meta">
        <summary className="biz-muted cursor-pointer">{t('siteFiles', { n: files.length })}</summary>
        <ul className="flex flex-wrap gap-1.5 mt-2">
          {files.map((f) => (
            <li key={f.id}>
              <a className="biz-pill" href={`${f.url}?download=1`} download={f.name}>
                <Download size={12} aria-hidden="true" /> {f.name}
              </a>
            </li>
          ))}
        </ul>
      </details>
    </div>
  );
};

export const LaunchSheet: React.FC<DeskProps & { sheet: Sheet; onClose: () => void }> = (d) => {
  const { t, sheet, onClose } = d;
  const [err, setErr] = useState<string | null>(null);
  const title = t(sheet.kind === 'docs' ? 'appDocs' : sheet.kind === 'plan' ? 'stepPlan' : 'stepSite');
  return (
    <div className="fixed inset-0 z-40 grid place-items-center bg-scrim p-4" role="dialog" aria-modal="true" aria-labelledby="biz-sheet-title" onKeyDown={(e) => e.key === 'Escape' && onClose()}>
      <div className={`biz-panel border rounded-2xl w-full p-5 flex flex-col gap-3 ${sheet.kind === 'site' ? 'max-w-6xl h-[90vh]' : 'max-w-3xl max-h-[90vh]'}`} style={{ color: 'var(--bz-text)' }}>
        <div className="flex items-center gap-2">
          <h2 id="biz-sheet-title" className="font-semibold flex-1 truncate">{title}{sheet.kind === 'plan' && <span className="biz-muted font-normal"> · {sheet.doc}</span>}</h2>
          <button type="button" onClick={onClose} aria-label={t('back')} className="biz-ghost p-1.5 rounded-lg" autoFocus>
            <X size={16} />
          </button>
        </div>
        {err ? (
          <p className="text-ui" role="alert" style={{ color: 'var(--bz-warn)' }}>{t('error', { e: err })}</p>
        ) : sheet.kind === 'site' ? (
          <SiteFrame {...d} botId={sheet.botId} onErr={setErr} />
        ) : (
          <div className="min-h-0 overflow-y-auto text-ui">
            {sheet.kind === 'docs' ? <SpaceDocsTab spaceId={d.spaceId} spaceName="" isPhone={d.phone} /> : <PlanText spaceId={d.spaceId} doc={sheet.doc} onErr={setErr} />}
          </div>
        )}
      </div>
    </div>
  );
};
