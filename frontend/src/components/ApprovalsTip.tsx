// Lighter approvals, part 4: the one-time offer in a space that still asks before every step (see
// approvalsTip.ts). It sits under the chat's approval cards, in the Dev mode suggestion's style: an offer, not
// news, so an <aside> labelled by its title, never announced on load. The switch saves at once (no confirm:
// it is the default for new spaces, and Don't ask is never offered here); Not now closes it for good.

import React, { useId } from 'react';
import { AlertTriangle, Loader2, ShieldCheck } from 'lucide-react';
import { useMedia } from '../useMedia';
import { PHONE_QUERY } from '../layout';
import { Btn } from './GetStarted';

/** Mira writes the final words (copy check pending). */
export const TIP_TITLE = 'Fewer cards here?';
export const tipBody = (spaceName: string, allows: number) =>
  `You allowed ${allows} steps in ${spaceName} today. With Ask only when risky, reading, looking things up and everyday work run on their own. Sending, publishing, pushing code, payments and signing in still ask you.`;
export const TIP_DONE = 'Switched to Ask only when risky. You can change it in Settings › This space.';

export const ApprovalsTip: React.FC<{
  spaceName: string;
  allows: number;
  busy?: boolean;
  error?: string | null;
  onAccept: () => void;
  onDismiss: () => void;
}> = ({ spaceName, allows, busy = false, error = null, onAccept, onDismiss }) => {
  const phone = useMedia(PHONE_QUERY);
  const id = useId();
  return (
    <aside aria-labelledby={`${id}-t`} data-approvals-tip="" className="kw-fade-in my-3 max-w-2xl rounded-xl border border-sky-500/25 bg-sky-500/[.06] p-3 sm:p-4">
      <div className="flex items-start gap-3">
        <span className="w-7 h-7 shrink-0 rounded-md bg-sky-500/15 text-sky-300 grid place-items-center">
          <ShieldCheck size={15} aria-hidden="true" />
        </span>
        <div className="min-w-0 flex-1 space-y-1">
          <p id={`${id}-t`} className="text-ui font-semibold text-zinc-100">
            {TIP_TITLE}
          </p>
          <p className="text-meta text-zinc-400 leading-snug">{tipBody(spaceName, allows)}</p>
          {error && (
            <p role="alert" className="flex items-start gap-1.5 pt-0.5 text-meta text-bad">
              <AlertTriangle size={12} className="mt-0.5 shrink-0" aria-hidden="true" /> {error}
            </p>
          )}
        </div>
      </div>
      {/* On a phone the switch sits on top, full width, as the card's Allow does; the labels never break. */}
      <div className={`mt-3 flex gap-2 ${phone ? 'flex-col-reverse' : 'flex-wrap items-center justify-end'}`}>
        <Btn phone={phone} kind="secondary" className={`whitespace-nowrap ${phone ? 'w-full' : '!h-8'}`} onClick={onDismiss} disabled={busy} data-approvals-tip-dismiss="">
          Not now
        </Btn>
        <Btn phone={phone} kind="primary" className={`whitespace-nowrap ${phone ? 'w-full' : '!h-8'}`} onClick={onAccept} disabled={busy} data-approvals-tip-accept="">
          {busy && <Loader2 size={13} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
          Ask only when risky
        </Btn>
      </div>
    </aside>
  );
};
