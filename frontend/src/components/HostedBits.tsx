// kwant Cloud H2 (kwant-cloud/h2-hosted-ui; Lumi's M0c, design.md screen 2 and 4, notes 11 and 12): what a Cloud
// person sees where your own kwant shows engines, keys and server settings. Only rendered when useHosted() says so.

import React from 'react';
import { Cloud, ExternalLink, Feather, Globe, HardDriveDownload, Receipt, ShieldCheck, Sparkles, Check } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { KWANT_AI_LABEL, MANAGED_BY_CLOUD } from '../hosted';

/** In place of a section whose every row is the service's to set. */
export const ManagedByCloud: React.FC<{ what?: string; className?: string }> = ({ what, className = '' }) => (
  <div data-managed-by-cloud className={`flex items-start gap-3 rounded-xl border border-zinc-800 bg-zinc-950/60 p-3 ${className}`}>
    <Cloud size={15} className="mt-0.5 shrink-0 text-accent-ink" aria-hidden="true" />
    <p className="min-w-0 text-meta">
      <span className="block font-medium text-ink">{MANAGED_BY_CLOUD}</span>
      {what && <span className="block text-muted">{what}</span>}
    </p>
  </div>
);

/** One read-only "how it works" line: icon, what it is, one plain sentence, and "Automatic" when it is. */
const HowRow: React.FC<{ icon: React.ReactNode; title: string; detail: string; automatic?: boolean }> = ({ icon, title, detail, automatic }) => (
  <li className="flex items-center gap-3 px-3 py-2.5" data-how-row>
    <span className="shrink-0 text-accent-ink" aria-hidden="true">
      {icon}
    </span>
    <span className="min-w-0 flex-1">
      <span className="block text-ui font-medium text-ink">{title}</span>
      <span className="block text-meta text-muted">{detail}</span>
    </span>
    {automatic && <span className="shrink-0 rounded-full bg-sunken px-2.5 py-0.5 text-meta font-medium text-muted">Automatic</span>}
  </li>
);

/**
 * Settings › kwant AI (M0c 04-kwant-ai-*): replaces the Usage page on Cloud. The allowance meter, the paused state and
 * the per-bot Usage line are AI5 (Iris): their slot is `data-ai-meter-slot`, empty here.
 */
export const KwantAiPanel: React.FC<{ accountUrl: string | null; onExport?: () => void }> = ({ accountUrl, onExport }) => (
  <section aria-labelledby="kwant-ai-h" data-kwant-ai-panel className="space-y-5">
    <div className="flex flex-wrap items-start gap-3">
      <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-accent-tint text-accent-ink" aria-hidden="true">
        <Sparkles size={20} />
      </span>
      <div className="min-w-0 flex-1">
        <h3 id="kwant-ai-h" className="text-title font-semibold text-ink">
          {KWANT_AI_LABEL}
        </h3>
        <p className="text-ui text-ink2">kwant picks the AI for each job. Nothing to set up.</p>
      </div>
      <span className="kw-chip kw-chip-ok shrink-0" data-included-pill>
        <Check size={12} aria-hidden="true" /> Included in your plan
      </span>
    </div>

    {/* AI5 (Iris): "AI this month" meter, lighter setting and paused state go here. */}
    <div data-ai-meter-slot hidden />

    <div className="space-y-2">
      <h4 className="text-ui font-semibold text-ink">How it works</h4>
      <ul className="divide-y divide-zinc-800 rounded-xl border border-zinc-800 bg-zinc-950/60" data-how-it-works>
        <HowRow icon={<Sparkles size={16} />} title="Picks the model for each job" detail="Quick for everyday things, stronger for hard ones" automatic />
        <HowRow icon={<Feather size={16} />} title="Lighter setting from 80%" detail="Shorter answers until the 1st, same price" automatic />
        <HowRow icon={<ShieldCheck size={16} />} title="Never a surprise bill" detail="At 100% AI pauses until the 1st. Your plan price is all you pay" />
        <HowRow icon={<Globe size={16} />} title="Who runs the AI" detail="Named on the Privacy page at kwant.si, with what they keep" />
      </ul>
    </div>

    <div className="space-y-2">
      <h4 className="text-ui font-semibold text-ink">Plan and moving</h4>
      <ul className="divide-y divide-zinc-800 rounded-xl border border-zinc-800 bg-zinc-950/60">
        {accountUrl && (
          <li>
            <a
              href={accountUrl}
              target="_blank"
              rel="noopener noreferrer"
              data-plan-link
              className="kw-focus flex min-h-[44px] items-center gap-3 rounded-xl px-3 py-2.5 hover:bg-raised"
            >
              <Receipt size={16} className="shrink-0 text-accent-ink" aria-hidden="true" />
              <span className="min-w-0 flex-1">
                <span className="block text-ui font-medium text-ink">Plan, payments and invoices</span>
                <span className="block text-meta text-muted">On kwant.si, in your account</span>
              </span>
              <ExternalLink size={15} className="shrink-0 text-muted" aria-hidden="true" />
              <span className="sr-only">(opens kwant.si)</span>
            </a>
          </li>
        )}
        <li className="flex flex-wrap items-center gap-3 px-3 py-2.5" data-self-hosted-note>
          <HardDriveDownload size={16} className="shrink-0 text-accent-ink" aria-hidden="true" />
          <span className="min-w-0 flex-1">
            <span className="block text-ui font-medium text-ink">Want to pick models or use your own AI plan?</span>
            <span className="block text-meta text-muted">That’s what self-hosted kwant is for. Export here, import there.</span>
          </span>
          {onExport && (
            <button type="button" onClick={onExport} className="kw-button kw-button-quiet kw-button-edge" data-export-link>
              Export
            </button>
          )}
        </li>
      </ul>
    </div>
  </section>
);

/** A bot's Engine on Cloud (note 11): read-only, "kwant AI, picked for each job", muted "Automatic". */
export const KwantAiEngineField: React.FC<{ id?: string }> = ({ id = 'agent-engine-cloud' }) => (
  <div data-kwant-ai-engine>
    <p id={`${id}-label`} className="mb-1 text-meta font-medium text-zinc-400">
      Engine
    </p>
    <div
      role="group"
      aria-labelledby={`${id}-label`}
      aria-describedby={`${id}-hint`}
      className="flex min-h-[40px] items-center gap-2 rounded-lg border border-zinc-800 bg-sunken px-3 py-2"
    >
      <Sparkles size={15} className="shrink-0 text-accent-ink" aria-hidden="true" />
      <span className="min-w-0 flex-1 text-meta text-ink">kwant AI, picked for each job</span>
      <span className="shrink-0 text-meta text-muted">Automatic</span>
    </div>
    <p id={`${id}-hint`} className="mt-1 text-meta text-muted">
      Included in your plan. To pick models yourself, use self-hosted kwant.
    </p>
  </div>
);

export const FIRST_ANSWER_STARTERS = ['Plan my week', 'Sum up a link for me', 'Make a Pocket app'] as const;

/**
 * First run on Cloud (M0c 02f): no AI step. Pip greets the person in the empty #general and offers three starters;
 * a starter goes into the composer, so the person still presses Send.
 */
export const HostedFirstAnswer: React.FC<{
  guide: { id: string; name: string; avatar_sprite?: string } | null;
  person?: string | null;
  onStarter: (text: string) => void;
}> = ({ guide, person, onStarter }) => {
  const name = guide?.name ?? 'Pip';
  return (
    <section aria-labelledby="kw-first-answer" data-hosted-first-answer className="mx-auto flex w-full max-w-2xl gap-3 px-1 pt-6 sm:pt-10">
      <span className="shrink-0">
        <ModernAvatar role={guide?.avatar_sprite} name={name} kwantId={guide?.id ?? undefined} size={40} modelBadge={false} />
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-meta font-medium text-muted">{name}</p>
        <h2 id="kw-first-answer" className="mt-0.5 text-body text-ink">
          {person ? `Hi ${person}, I’m ${name}.` : `Hi, I’m ${name}.`} Your kwant is ready, and the AI is already included.
        </h2>
        <p className="mt-2 text-body text-ink">Ask me anything, or try one of these:</p>
        <div className="mt-3 flex flex-wrap gap-2" role="group" aria-label="Starters">
          {FIRST_ANSWER_STARTERS.map((s) => (
            <button
              key={s}
              type="button"
              onClick={() => onStarter(s)}
              className="kw-focus min-h-[44px] rounded-full border border-control-edge bg-panel px-4 text-ui font-medium text-ink hover:bg-raised sm:min-h-[36px]"
              data-starter
            >
              {s}
            </button>
          ))}
        </div>
      </div>
    </section>
  );
};
