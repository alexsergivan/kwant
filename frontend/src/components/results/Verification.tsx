import React from 'react';
import { AlertTriangle, CircleDashed, Clock, XCircle, CheckCircle2 } from 'lucide-react';
import { CheckStatus, VerificationBlock, VerificationCheck, inRange, isObj, isText, optText, parseCommon, uniqueIds } from '../../smartResults';
import type { RendererProps } from './registry';
import { stampClock } from '../../clock';
import { checkKindLabel } from '../../missions';

const STATUSES: CheckStatus[] = ['passed', 'failed', 'error', 'pending'];

/** 1-20 checks against one task, each with a fixed-enum status (plan §A.3). */
export function validVerification(raw: unknown): VerificationBlock | null {
  const b = parseCommon(raw, 'verification');
  if (!b || b.source.kind !== 'slot') return null;
  const target = b.target;
  if (!isObj(target) || target.kind !== 'task' || !isText(target.id, 120) || !isText(target.title)) return null;
  if (!inRange(b.checks, 1, 20) || !uniqueIds(b.checks)) return null;
  if (!isText(b.summary)) return null;
  const checks: VerificationCheck[] = [];
  for (const c of b.checks as Record<string, unknown>[]) {
    if (!isText(c.label) || !isText(c.kind, 40) || !STATUSES.includes(c.status as CheckStatus)) return null;
    const excerpt = optText(c.excerpt, 300);
    if (excerpt === undefined) return null;
    const checkedAt = c.checked_at === null || c.checked_at === undefined ? null : isText(c.checked_at, 60) ? c.checked_at : undefined;
    if (checkedAt === undefined) return null;
    checks.push({ id: c.id as string, label: c.label, kind: c.kind, status: c.status as CheckStatus, excerpt, checked_at: checkedAt });
  }
  return {
    id: b.id,
    type: 'verification',
    title: b.title,
    source: b.source,
    provenance: b.provenance,
    target: { kind: 'task', id: target.id, title: target.title },
    checks,
    summary: b.summary,
  };
}

const STATUS_TEXT: Record<CheckStatus, string> = { passed: 'Passed', failed: 'Failed', error: 'Error', pending: 'Pending' };
const STATUS_ICON: Record<CheckStatus, React.ElementType> = { passed: CheckCircle2, failed: XCircle, error: AlertTriangle, pending: CircleDashed };
const STATUS_COLOR: Record<CheckStatus, string> = {
  passed: 'text-ok',
  failed: 'text-bad',
  error: 'text-warn',
  pending: 'text-zinc-400',
};

// Plain status chips from the kit, never holo: the one earned mark is the "Verified · N/N" stamp in the action row.
const STATUS_PILL: Record<CheckStatus, string> = {
  passed: 'kw-chip kw-chip-ok',
  failed: 'kw-chip kw-chip-bad',
  error: 'kw-chip kw-chip-warn',
  pending: 'kw-chip',
};

/** A check's time on the one clock (22c): "Nov 3, 8:15 PM" / "3 Nov, 20:15"; an unreadable time shows as it came. */
export function formatWhen(s: string | null, now: number = Date.now(), locale?: string): string | null {
  if (!s) return null;
  return stampClock(s, now, locale) ?? s;
}

/**
 * A check in words. The server's label is "{kind} {what it looks at}", or the kind alone: the raw kind comes off the
 * front, and a label with nothing after it becomes the kind's words, said once (`kind` is null). Any other label stays.
 */
export function checkWords({ label, kind }: Pick<VerificationCheck, 'label' | 'kind'>): { label: string; kind: string | null } {
  if (!kind) return { label, kind: null };
  const words = checkKindLabel(kind);
  const rest = label === kind ? '' : label.startsWith(`${kind} `) ? label.slice(kind.length + 1).trim() : label;
  return rest ? { label: rest, kind: words } : { label: words, kind: null };
}

/** A task's outcome checks: the summary line, then each check with status, an expandable excerpt, and time. */
export const Verification: React.FC<RendererProps<VerificationBlock>> = ({ block }) => (
  <div data-smart-result="verification" data-block-id={block.id} className="kw-card my-3.5">
    <div className="border-b border-hairline px-3.5 py-3">
      <p className="text-ui font-semibold text-zinc-100">{block.summary}</p>
      <p className="mt-0.5 truncate text-meta text-zinc-400" title={block.target.title}>
        {block.target.title}
      </p>
    </div>
    <ul role="list" className="divide-y divide-hairline">
      {block.checks.map((check) => {
        const Icon = STATUS_ICON[check.status];
        const when = formatWhen(check.checked_at);
        const words = checkWords(check);
        return (
          <li key={check.id} className="px-3.5 py-2.5">
            <div className="flex items-start gap-2">
              <Icon size={14} className={`mt-0.5 shrink-0 ${STATUS_COLOR[check.status]}`} aria-hidden="true" />
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                  <span className="text-meta font-medium text-zinc-100 [overflow-wrap:anywhere]">{words.label}</span>
                  <span className={STATUS_PILL[check.status]}>{STATUS_TEXT[check.status]}</span>
                  {words.kind && <span className="text-meta text-zinc-400">{words.kind}</span>}
                </div>
                {when && (
                  <div className="mt-0.5 flex items-center gap-1 text-meta text-zinc-400">
                    <Clock size={10} aria-hidden="true" />
                    {when}
                  </div>
                )}
                {check.excerpt && (
                  <details className="mt-1">
                    <summary className="cursor-pointer rounded text-meta text-accent-ink hover:text-ink kw-focus">
                      Details
                    </summary>
                    <pre className="mt-1 whitespace-pre-wrap rounded-lg bg-sunken p-2 font-mono text-meta leading-relaxed text-zinc-300">
                      {check.excerpt}
                    </pre>
                  </details>
                )}
              </div>
            </div>
          </li>
        );
      })}
    </ul>
  </div>
);
