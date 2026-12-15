// kd3a ship-step-card: one Kwant Deploy as one card, in every state (design.md "Copy" and "Specs for engineers").
// Pure: it draws deployCardView(deployment) and calls back; nothing here fetches. kd3b wires it to kd2's routes.
// The floor states (approval, drift at the switch, Roll back now?, rollback failed) keep ProdFloorCard's look:
// the dv-floor classes (hazard tape, amber edge), the LED, "Production floor" and the Blast radius block.
import React from 'react';
import { Check, CircleAlert, Clock, ExternalLink, FileText, History, Info, KeyRound, Lock, RotateCcw, ShieldCheck, Undo2, X } from 'lucide-react';
import { deployCardView, plainText, type ActionKey, type CardAction, type Deployment, type DeployCardView, type MessageView, type Seg, type StepView, type ViewOpts } from '../../dev/deploy';
import { Sticker } from '../Sticker';
import { BlastRadius, FLOOR_AMBER, FLOOR_PLAIN } from './floorParts';

export interface DeployCardProps {
  deployment: Deployment;
  onAllow?: (id: string) => void;
  onDeny?: (id: string) => void;
  onOverwrite?: (id: string) => void;
  onCancel?: (id: string) => void;
  onRollback?: (id: string) => void;
  onKeep?: (id: string) => void;
  /** rollback_failed: "Update the credential" / "Review the host key" (kd3b opens the target's settings). */
  onFix?: (id: string, key: 'fix_credential' | 'review_host_key') => void;
  onOpenHistory?: (id: string) => void;
  /** Superseded: "Go to the new plan", with the new deployment's id. */
  onOpenPlan?: (deploymentId: string) => void;
  /** The screenshot's address, from its id. Without it the proof block is text only. */
  screenshotSrc?: (screenshotId: string) => string | null;
  /** Allow is off while the plan is being rebuilt (design.md "Disabled"). */
  disabled?: boolean;
  /** Fixed locale and zone, for shots and tests. */
  clock?: ViewOpts['clock'];
}

const SHA = 'dv-sha font-mono text-meta text-zinc-200';
const ICONS: Record<NonNullable<CardAction['icon']>, React.ReactNode> = {
  check: <Check size={14} aria-hidden="true" />,
  x: <X size={14} aria-hidden="true" />,
  undo: <Undo2 size={14} aria-hidden="true" />,
  key: <KeyRound size={14} aria-hidden="true" />,
  shield: <ShieldCheck size={14} aria-hidden="true" />,
  retry: <RotateCcw size={14} aria-hidden="true" />,
};
const LINK = 'inline-flex min-h-[44px] items-center gap-1 rounded text-meta text-sky-300 hover:text-sky-200 hover:underline focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 sm:min-h-0';
const SUMMARY = 'cursor-pointer select-none rounded max-sm:min-h-[44px] max-sm:py-3 text-meta text-sky-300 hover:text-sky-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400';

/** Rich text: plain words, sha chips, bold, the production chip, muted words. */
export const Rich: React.FC<{ segs: Seg[] }> = ({ segs }) => (
  <>
    {segs.map((s, i) => {
      if (typeof s === 'string') return <React.Fragment key={i}>{s}</React.Fragment>;
      if ('sha' in s) return <code key={i} className={SHA}>{s.sha}</code>;
      if ('strong' in s) return <strong key={i} className="font-semibold text-zinc-50">{s.strong}</strong>;
      if ('chip' in s) return <span key={i} className="kw-chip kw-chip-warn align-middle">production</span>;
      return <span key={i} className="text-zinc-400">{s.muted}</span>;
    })}
  </>
);

const Disclosure: React.FC<{ label: string; items?: string[]; text?: string | null; mono?: boolean }> = ({ label, items, text, mono }) => (
  <details className="mt-1">
    <summary className={SUMMARY}>{label}</summary>
    {items && (
      <ul className="mt-1 max-h-48 overflow-y-auto font-mono text-meta leading-5 text-zinc-300">
        {items.map((f) => (
          <li key={f} className="[overflow-wrap:anywhere]">{f}</li>
        ))}
      </ul>
    )}
    {text && <pre className={`dv-cmd mt-1 max-h-48 overflow-auto whitespace-pre-wrap px-2.5 py-2 text-meta text-zinc-300 ${mono === false ? '' : 'font-mono'}`}>{text}</pre>}
  </details>
);

const Thumb: React.FC<{ src: string | null; caption: string; width: 132 | 200; alt: string }> = ({ src, caption, width, alt }) =>
  src ? (
    <figure className="m-0 shrink-0 overflow-hidden rounded-md border border-ink/[0.14] bg-zinc-950/40" style={{ width }} data-deploy-thumb>
      <img src={src} alt={alt} className="block aspect-[16/10] w-full object-cover object-top" loading="lazy" />
      <figcaption className="px-2 py-1 text-meta leading-4 text-zinc-400">{caption}</figcaption>
    </figure>
  ) : null;

const StepIcon: React.FC<{ status: StepView['status'] }> = ({ status }) =>
  status === 'done' ? <Check size={14} className="text-ok" aria-hidden="true" /> : <span className="dv-led" data-s={status === 'run' ? 'run' : 'off'} aria-hidden="true" />;

const Steps: React.FC<{ view: DeployCardView }> = ({ view }) => {
  const steps = view.steps ?? [];
  const nr = view.noReturn;
  return (
    <ol className="mb-3 overflow-hidden rounded-xl border border-ink/[0.14]" aria-label="Steps">
      {steps.map((s, i) => (
        <React.Fragment key={s.key}>
          {nr && nr.before === i && (
            <li data-no-return={nr.passed ? 'passed' : 'ahead'} className="flex items-start gap-2 border-t border-ink/[0.10] bg-zinc-950/50 px-3 py-1.5 text-meta">
              <Lock size={14} aria-hidden="true" className={`mt-[2px] shrink-0 ${nr.passed ? 'text-zinc-400' : 'text-warn'}`} />
              <p className="min-w-0 text-zinc-400 [overflow-wrap:anywhere]">
                <span className={`font-semibold ${nr.passed ? 'text-zinc-200' : 'text-warn'}`}>Point of no return.</span> {nr.text}
              </p>
            </li>
          )}
          <li data-step={s.key} data-status={s.status} aria-current={s.status === 'run' ? 'step' : undefined} className={`grid grid-cols-[20px_1fr_auto] items-start gap-x-2 px-3 py-2 ${i > 0 && !(nr && nr.before === i) ? 'border-t border-ink/[0.10]' : ''}`}>
            <span className="flex h-5 items-center justify-center">
              <StepIcon status={s.status} />
            </span>
            <div className="min-w-0">
              <p className={`text-ui [overflow-wrap:anywhere] ${s.status === 'todo' ? 'text-zinc-400' : 'text-zinc-100'}`}>
                {s.label}
                <span className="sr-only">{s.status === 'done' ? ', done' : s.status === 'run' ? ', now' : ', next'}</span>
              </p>
              {s.sub && <p className="text-meta text-zinc-400 [overflow-wrap:anywhere]">{s.sub}</p>}
              {s.progress && (
                <div
                  role="progressbar"
                  aria-label={s.progress.label}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={Math.round(s.progress.value * 100)}
                  className="dv-deploy-bar mt-1.5"
                >
                  <span style={{ transform: `scaleX(${Math.max(0, Math.min(1, s.progress.value))})` }} />
                </div>
              )}
            </div>
            {s.aside && <span className="pt-[2px] text-meta tabular-nums text-zinc-400">{s.aside}</span>}
          </li>
        </React.Fragment>
      ))}
    </ol>
  );
};

const MSG: Record<MessageView['tone'], string> = {
  bad: 'border-bad/40 bg-bad/10',
  warn: 'border-warn/35 bg-warn/10',
  info: 'border-ink/[0.14] bg-zinc-950/30',
};
const MSG_ICON: Record<MessageView['tone'], React.ReactNode> = {
  bad: <CircleAlert size={16} aria-hidden="true" className="mt-[2px] shrink-0 text-bad" />,
  warn: <Clock size={16} aria-hidden="true" className="mt-[2px] shrink-0 text-warn" />,
  info: <Info size={16} aria-hidden="true" className="mt-[2px] shrink-0 text-zinc-400" />,
};

export const DeployCard: React.FC<DeployCardProps> = (props) => {
  const { deployment: d, disabled = false, screenshotSrc, clock } = props;
  const view = deployCardView(d, { clock });
  const headingId = `deploy-${d.id}-h`;

  const run = (key: ActionKey) => {
    switch (key) {
      case 'allow':
        if (!disabled) props.onAllow?.(d.id);
        return;
      case 'deny':
        return props.onDeny?.(d.id);
      case 'overwrite':
        if (!disabled) props.onOverwrite?.(d.id);
        return;
      case 'cancel':
        return props.onCancel?.(d.id);
      case 'rollback':
      case 'retry_rollback':
        return props.onRollback?.(d.id);
      case 'keep':
        return props.onKeep?.(d.id);
      case 'fix_credential':
      case 'review_host_key':
        return props.onFix?.(d.id, key);
      case 'open_new_plan':
        if (d.superseded_by) props.onOpenPlan?.(d.superseded_by);
        return;
    }
  };

  const button = (a: CardAction) => {
    const off = disabled && (a.key === 'allow' || a.key === 'overwrite');
    return (
      <button
        key={a.key}
        type="button"
        data-deploy-action={a.key}
        data-tone={a.tone}
        // aria-disabled, never disabled: a focused button that turns disabled drops focus to <body> (as ProdFloorCard).
        aria-disabled={off || undefined}
        onClick={() => !off && run(a.key)}
        className={`${(a.tone === 'amber' ? FLOOR_AMBER : FLOOR_PLAIN).replace('sm:min-h-0', 'sm:min-h-[36px]')}`}
      >
        {a.icon && ICONS[a.icon]}
        {a.label}
      </button>
    );
  };

  const shotSrc = (id: string) => (screenshotSrc ? screenshotSrc(id) : null);
  const floor = view.frame === 'floor';
  const msg = view.message;

  return (
    <div
      data-deploy-card={d.id}
      data-deploy-state={d.state}
      data-deploy-frame={view.frame}
      role="group"
      aria-labelledby={headingId}
      tabIndex={-1}
      className={`dv-deploy kw-focus relative my-3 max-w-2xl rounded-xl text-zinc-100 shadow-lg ${
        floor ? 'dv-floor backdrop-blur-sm' : 'border border-ink/[0.14] bg-zinc-900/70'
      } ${view.dim ? 'opacity-70' : ''}`}
    >
      {view.sticker === 'verified_live' && (
        <span className="absolute right-3 top-2.5 z-[1]" data-deploy-sticker>
          <Sticker tone="holo" size="sm" icon={<ShieldCheck size={10} aria-hidden="true" />} ariaLabel="Verified live: the check passed">
            Verified live
          </Sticker>
        </span>
      )}
      <div className="p-3 sm:px-4 sm:pb-4 sm:pt-3.5">
        <div className={`flex min-w-0 items-center gap-2 ${view.sticker ? 'pr-28' : ''}`}>
          <span className="dv-led" data-s={view.led} data-deploy-led aria-hidden="true" />
          <h3 id={headingId} className="min-w-0 flex-1 text-meta text-zinc-400 [overflow-wrap:anywhere]">
            <span className={`font-mono text-meta font-bold ${floor ? 'text-warn' : 'text-zinc-100'}`}>{view.label}</span>
            <span className="sr-only">:</span>{' '}
            <span aria-hidden="true" className="text-zinc-500">·</span>{' '}
            <span data-deploy-who>{view.who}</span>
            {view.headline && <span className="sr-only">. {view.headline}</span>}
          </h3>
          {view.at && !view.sticker && <span className="shrink-0 text-meta tabular-nums text-zinc-400">{view.at}</span>}
        </div>

        {view.headline && (
          <p aria-hidden="true" className="mt-2 text-body font-semibold leading-snug text-zinc-50 [overflow-wrap:anywhere]" data-deploy-headline>
            {view.headline}
          </p>
        )}
        {view.sub && (
          <p className="mb-2.5 mt-0.5 text-ui leading-relaxed text-zinc-300 [overflow-wrap:anywhere]">
            <Rich segs={view.sub} />
          </p>
        )}
        {view.subMore && (
          <div className="-mt-1.5 mb-3">
            <Disclosure label={view.subMore.label} items={view.subMore.items} />
          </div>
        )}
        {!view.sub && view.headline && <div className="mb-2.5" />}

        {view.skeleton && (
          <div data-deploy-skeleton aria-busy="true" className="mb-1 space-y-2" aria-label="Making the plan">
            {[92, 76, 84].map((w) => (
              <div key={w} className="h-3 animate-pulse rounded bg-zinc-800/80 motion-reduce:animate-none" style={{ width: `${w}%` }} />
            ))}
          </div>
        )}

        {msg && (
          <div
            data-deploy-message={msg.tone}
            role={msg.role}
            className={`mb-3 flex flex-col gap-3 rounded-xl border px-3 py-2.5 sm:flex-row sm:items-center ${MSG[msg.tone]}`}
          >
            <div className="flex min-w-0 flex-1 items-start gap-2">
              {MSG_ICON[msg.tone]}
              <div className="min-w-0">
                <p className="text-ui font-semibold text-zinc-50 [overflow-wrap:anywhere]">{msg.title}</p>
                <p className="text-meta leading-snug text-zinc-300 [overflow-wrap:anywhere]">
                  <Rich segs={msg.body} />
                </p>
                {msg.link && (
                  <button type="button" onClick={() => run(msg.link!.key)} className={`${LINK} mt-0.5`}>
                    {msg.link.label}
                  </button>
                )}
                {msg.details && <Disclosure label="Show details" text={msg.details} />}
              </div>
            </div>
            {msg.action && <div className="shrink-0 max-sm:flex max-sm:flex-col">{button(msg.action)}</div>}
          </div>
        )}

        {view.changes && (
          <section aria-label="What changes" data-deploy-changes className="mb-3 overflow-hidden rounded-xl border border-ink/[0.14]">
            <h4 className="flex items-center gap-1.5 border-b border-ink/[0.14] bg-zinc-950/30 px-3 py-1.5 text-meta font-semibold text-zinc-400">
              <FileText size={12} aria-hidden="true" />
              What changes
            </h4>
            <div className="px-3 py-2">
              <p className="flex flex-wrap gap-x-4 gap-y-0.5 text-ui tabular-nums">
                <span className="text-ok">{view.changes.added} added</span>
                <span className="text-warn">{view.changes.changed} changed</span>
                <span className="text-bad">{view.changes.removed} removed</span>
                {view.changes.size && <span className="text-zinc-400">{view.changes.size} in all</span>}
              </p>
              {view.changes.commits.length > 0 && (
                <ul className="mt-1.5 space-y-1">
                  {view.changes.commits.map((cm) => (
                    <li key={cm.sha} className="flex min-w-0 items-baseline gap-2 text-ui text-zinc-200">
                      <code className={SHA}>{cm.sha}</code>
                      <span className="min-w-0 [overflow-wrap:anywhere]">{cm.title}</span>
                    </li>
                  ))}
                </ul>
              )}
              {view.changes.files.length > 0 && <Disclosure label={`Show all ${view.changes.files.length} files`} items={view.changes.files} />}
            </div>
          </section>
        )}

        {view.blast && (
          <BlastRadius
            labelCol="sm:grid-cols-[132px_1fr]"
            rows={view.blast.map((r) => ({
              key: r.key,
              label: r.label,
              warn: r.warn,
              value: (
                <div className={r.thumb ? 'flex flex-col gap-2 sm:flex-row sm:items-start' : undefined}>
                  {r.thumb && <Thumb src={shotSrc(r.thumb.screenshot_id)} caption={r.thumb.caption} width={132} alt={`Staging screenshot of ${d.target.name}`} />}
                  <div className="min-w-0">
                    <Rich segs={r.value} />
                    {r.more && <Disclosure label={r.more.label} items={r.more.items} />}
                  </div>
                </div>
              ),
            }))}
          />
        )}

        {view.backup && (
          <div data-deploy-backup className="mb-3 flex items-start gap-2 rounded-lg border border-ok/35 bg-ok/10 px-3 py-2 text-meta text-zinc-100">
            <span className="dv-led mt-[5px]" data-s="ok" aria-hidden="true" />
            <p className="min-w-0 [overflow-wrap:anywhere] [&_strong]:text-ok">
              <Rich segs={view.backup} />
            </p>
          </div>
        )}

        {view.steps && <Steps view={view} />}

        {view.proof && (
          <div data-deploy-proof className="mb-3 flex flex-col gap-3 rounded-xl border border-ink/[0.14] bg-zinc-950/40 p-3 sm:flex-row sm:items-start">
            {view.proof.screenshot && (
              <Thumb src={shotSrc(view.proof.screenshot.screenshot_id)} caption={view.proof.screenshot.caption} width={200} alt={`Screenshot of ${d.target.name} after the check`} />
            )}
            <div className="min-w-0">
              <p className="text-ui font-semibold text-zinc-50">{view.proof.title}</p>
              <p className="mt-0.5 text-ui text-zinc-200 [overflow-wrap:anywhere]">
                <Rich segs={view.proof.observed} />
              </p>
              <p className="mt-1 text-meta text-zinc-400 [overflow-wrap:anywhere]">
                <Rich segs={view.proof.after} />
              </p>
            </div>
          </div>
        )}

        {(view.chip || view.meta) && (
          <p data-deploy-meta className="mb-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-meta text-zinc-400">
            {view.chip && <span className="kw-chip">{view.chip}</span>}
            {view.meta?.map((m) => <span key={m}>{m}</span>)}
          </p>
        )}

        {view.links.length > 0 && (
          <div className="flex flex-wrap gap-x-4">
            {view.links.includes('history') && (
              <button type="button" onClick={() => props.onOpenHistory?.(d.id)} className={LINK}>
                <History size={14} aria-hidden="true" />
                History
              </button>
            )}
            {view.links.includes('open') && d.target.url && (
              <a href={d.target.url} target="_blank" rel="noopener noreferrer" className={LINK}>
                <ExternalLink size={14} aria-hidden="true" />
                Open {d.target.name}
              </a>
            )}
          </div>
        )}

        {view.after && <p className="text-meta text-zinc-400">{view.after}</p>}

        {(view.note || view.primary || view.secondary) && (
          <div data-deploy-actions className="flex flex-wrap items-center gap-2 max-sm:flex-col max-sm:items-stretch">
            {view.note && <p className="text-meta text-zinc-400 sm:mr-auto">{typeof view.note === 'string' ? view.note : <Rich segs={view.note} />}</p>}
            {view.primary && button(view.primary)}
            {view.secondary && button(view.secondary)}
          </div>
        )}
      </div>
    </div>
  );
};

/** For tests and the shots: the words a person reads on the card, in order, without markup. */
export function deployCardText(d: Deployment, opts: ViewOpts = {}): string {
  const v = deployCardView(d, opts);
  return [v.label, v.who, v.headline, v.sub && plainText(v.sub), v.message?.title, v.message && plainText(v.message.body), v.note && (typeof v.note === 'string' ? v.note : plainText(v.note))].filter(Boolean).join(' · ');
}

