// a-rule-in-a-team-chat-holds-for-the-team: the quiet line in a team's chat when a bot saved the person's rule for the
// whole team, with Undo beside it, and the team's rules at the top of the Memory tab. No card, no badge, no question.
import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { ChevronDown, Loader2, Trash2, Undo2, Users } from 'lucide-react';
import { onContinuity } from '../continuity';
import { useAfterRender, useFocusAfterRender } from '../focusAfterRender';
import { RuleState, TeamRule, TeamRuleMeta, TeamRules, onDay, sentence, teamRulesApi } from '../teamRules';
import { useUndoableDelete } from '../undoDelete';
import { UndoNotice } from './UndoNotice';

const BUTTON =
  'inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-[24px] sm:-my-1 px-1 -ml-1 font-medium text-zinc-200 underline-offset-2 hover:underline aria-disabled:opacity-60 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500';

/** The line in the chat. One tap on Undo ends the rule, without an "are you sure". */
export const TeamRuleLine: React.FC<{ meta: TeamRuleMeta; messageId?: string; flash?: boolean; now?: number; onOpenRules?: (meta: TeamRuleMeta) => void }> = ({
  meta,
  messageId,
  flash = false,
  now = Date.now(),
  onOpenRules,
}) => {
  const [step, setStep] = useState<'idle' | 'busy' | 'failed'>('idle');
  const [ended, setEnded] = useState<{ state: RuleState; ended_at: string | null } | null>(null);
  // Undo was tapped on this very line
  const [here, setHere] = useState(false);
  const textRef = useRef<HTMLParagraphElement>(null);
  const state = meta.state === 'saved' ? (ended?.state ?? 'saved') : meta.state;
  const endedAt = meta.ended_at ?? ended?.ended_at ?? null;
  // The buttons go with the tap: their keyboard focus moves to the sentence that says so, which also reads it out
  useEffect(() => {
    if (here && state !== 'saved') textRef.current?.focus({ preventScroll: true });
  }, [here, state]);

  const undo = async () => {
    if (step === 'busy') return;
    setStep('busy');
    setHere(true);
    try {
      const now = await teamRulesApi.end(meta.rule_id, 'undo');
      setEnded({ state: now.state === 'removed' ? 'removed' : 'undone', ended_at: now.ended_at ?? null });
      setStep('idle');
    } catch {
      setStep('failed');
    }
  };

  const Icon = state === 'undone' ? Undo2 : Users;
  return (
    <div data-message-id={messageId} className={`pl-11 pr-4 py-1 rounded-lg ${flash ? 'bg-sky-500/10' : ''}`} data-team-rule-line={state}>
      <div className="flex items-start gap-2 text-meta leading-snug text-zinc-400">
        <Icon size={13} className="mt-[3px] shrink-0" aria-hidden="true" />
        <div className="min-w-0 flex flex-wrap items-center gap-x-2">
          <p ref={textRef} tabIndex={-1} className="min-w-0 break-words [overflow-wrap:anywhere] focus:outline-none">
            {state === 'undone' ? (
              `Undone. No longer a team rule: ${meta.rule}`
            ) : (
              <>
                Saved for the whole team: <span className={state === 'saved' ? 'text-zinc-200' : undefined}>{state === 'saved' ? meta.rule : sentence(meta.rule)}</span>
                {state === 'removed' && ` Removed${endedAt ? ` ${onDay(endedAt, now)}` : ''}.`}
              </>
            )}
          </p>
          {state === 'saved' && (
            // One wrapper: the two move to the next row together
            <div className="flex flex-wrap items-center gap-x-3">
              {/* Not `disabled` while it waits: the keyboard focus would be lost when it fails */}
              <button type="button" onClick={undo} aria-disabled={step === 'busy'} aria-label={`Undo team rule: ${meta.rule}`} className={`${BUTTON} max-sm:min-w-[44px]`} data-team-rule-undo="">
                {step === 'busy' && <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
                Undo
              </button>
              {onOpenRules && (
                <button type="button" onClick={() => onOpenRules(meta)} className={BUTTON} data-team-rule-see="">
                  See team rules
                </button>
              )}
            </div>
          )}
          {state === 'saved' && step === 'failed' && (
            <span role="alert" className="basis-full text-bad">
              Couldn’t undo that. Try again.
            </span>
          )}
        </div>
      </div>
    </div>
  );
};

/** A bot's team rules, read again when one is saved or ended anywhere. `failed`: they couldn't be read. */
export function useTeamRules(kwantId: string): { teams: TeamRules[]; failed: boolean; reload: () => Promise<void> } {
  const [teams, setTeams] = useState<TeamRules[]>([]);
  const [failed, setFailed] = useState(false);
  const asked = useRef(0);
  const reload = useCallback(async () => {
    const mine = ++asked.current;
    try {
      const got = await teamRulesApi.list(kwantId);
      if (mine !== asked.current) return;
      setTeams(got);
      setFailed(false);
    } catch {
      if (mine === asked.current) setFailed(true);
    }
  }, [kwantId]);
  useEffect(() => {
    setTeams([]);
    setFailed(false);
    void reload();
    const off = onContinuity('memory_changed', (d) => {
      if (d.kwant_id === kwantId) void reload();
    });
    return () => {
      asked.current++;
      off();
    };
  }, [kwantId, reload]);
  return { teams, failed, reload };
}

const RuleRow: React.FC<{ rule: TeamRule; now: number; focused: boolean; onRemoved: () => void }> = ({ rule, now, focused, onRemoved }) => {
  const removal = useUndoableDelete(onRemoved);
  const trash = useRef<HTMLButtonElement>(null);
  // Undo had the keyboard focus and went with its notice, whether it was pressed or the Remove failed
  const waited = useRef(false);
  useEffect(() => {
    if (waited.current && !removal.pending && document.activeElement === document.body) trash.current?.focus({ preventScroll: true });
    waited.current = removal.pending;
  }, [removal.pending]);
  // The glow lasts its 2.4 s, then the class goes, like a note reached from search
  const [flashing, setFlashing] = useState(focused);
  useEffect(() => {
    if (!focused) return;
    setFlashing(true);
    const t = setTimeout(() => setFlashing(false), 2400);
    return () => clearTimeout(t);
  }, [focused]);

  if (removal.pending) return <UndoNotice as="li" text="Rule removed." onUndo={removal.undo} />;
  if (removal.gone) return null;
  const said = onDay(rule.said_at, now);
  return (
    <li className={`p-2.5 rounded-lg border border-zinc-800 bg-zinc-950/60 scroll-mt-3 ${flashing ? 'kw-flash' : ''}`} data-team-rule={rule.id}>
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1 space-y-1">
          <p className="text-meta text-zinc-200 break-words [overflow-wrap:anywhere]">{rule.rule}</p>
          <p className="text-meta text-zinc-400">You said this{said && ` ${said}`}.</p>
        </div>
        <button
          ref={trash}
          type="button"
          onClick={() => removal.start((leaving) => teamRulesApi.end(rule.id, 'remove', leaving))}
          aria-label={`Remove team rule: ${rule.rule}`}
          title="Remove"
          className="shrink-0 inline-flex items-center justify-center min-h-[44px] min-w-[44px] -m-2 sm:m-0 sm:min-h-[28px] sm:min-w-[28px] rounded-md text-zinc-400 hover:text-bad hover:bg-zinc-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
        >
          <Trash2 size={13} aria-hidden="true" />
        </button>
      </div>
      {removal.error && (
        <p className="mt-1 text-meta text-bad" role="alert">
          Couldn’t remove it. Try again.
        </p>
      )}
    </li>
  );
};

/** Rows shown before "Show all". */
const SHOWN = 3;

/** One team's rules. The same list for every bot in the team. */
export const TeamRulesGroup: React.FC<{ team: TeamRules; focusRuleId?: string | null; now?: number; headingRef?: React.Ref<HTMLHeadingElement>; onChanged: () => void }> = ({ team, focusRuleId = null, now = Date.now(), headingRef, onChanged }) => {
  const heading = useId();
  const list = useId();
  const box = useRef<HTMLElement>(null);
  const [all, setAll] = useState(false);
  const afterRender = useAfterRender();
  const at = focusRuleId ? team.rules.findIndex((r) => r.id === focusRuleId) : -1;
  const open = all || at >= SHOWN;
  const more = team.rules.length > SHOWN;

  // Once per rule asked for: in the middle, so the dialog's header can't hide it
  const focusedOnce = useRef<string | null>(null);
  useEffect(() => {
    if (at < 0 || !focusRuleId || focusedOnce.current === focusRuleId) return;
    focusedOnce.current = focusRuleId;
    afterRender(() => box.current?.querySelector<HTMLElement>(`[data-team-rule="${CSS.escape(focusRuleId)}"]`)?.scrollIntoView({ block: 'center' }));
  }, [at, focusRuleId, afterRender]);

  return (
    <section ref={box} aria-labelledby={heading} className="space-y-1.5" data-team-rules={team.team_id}>
      <h3 ref={headingRef} id={heading} tabIndex={-1} className="flex items-start gap-1.5 text-meta font-medium text-zinc-300 focus:outline-none">
        <Users size={13} className="mt-[3px] shrink-0 text-zinc-400" aria-hidden="true" />
        <span className="min-w-0 break-words [overflow-wrap:anywhere]">Team rules for {team.team}</span>
      </h3>
      <p className="text-meta text-zinc-400 leading-relaxed [text-wrap:pretty]">
        Every bot in {team.team} follows these. You said them in the team’s chat. If two don’t fit together, the newest counts. kwant’s approval cards stay as
        they are.
      </p>
      <ul id={list} className="space-y-1.5" aria-labelledby={heading}>
        {(open ? team.rules : team.rules.slice(0, SHOWN)).map((r) => (
          <RuleRow key={r.id} rule={r} now={now} focused={r.id === focusRuleId} onRemoved={onChanged} />
        ))}
      </ul>
      {more && at < SHOWN && (
        <button type="button" onClick={() => setAll(!all)} aria-expanded={all} aria-controls={list} className={`${BUTTON} text-meta`} data-team-rules-all="">
          {all ? 'Show fewer' : `Show all ${team.rules.length}`}
          <ChevronDown size={12} className={all ? 'rotate-180' : undefined} aria-hidden="true" />
        </button>
      )}
    </section>
  );
};

/** The top of the Memory tab: the rules of every team the bot is in, then a heading for its own notes. Nothing without rules. */
export const TeamRulesOnMemoryTab: React.FC<{ kwantId: string; kwantName: string; focusRuleId?: string | null }> = ({ kwantId, kwantName, focusRuleId }) => {
  const { teams, failed, reload } = useTeamRules(kwantId);
  const first = useRef<HTMLHeadingElement>(null);
  const focus = useFocusAfterRender();
  const again = async () => {
    await reload();
    // The button goes once it worked, and the keyboard focus moves to what came in its place
    focus(() => (document.activeElement === document.body ? first.current : null));
  };
  if (failed && teams.length === 0)
    return (
      <p className="flex flex-wrap items-center gap-x-2 text-meta text-bad" role="alert">
        Couldn’t load the team rules.
        <button type="button" onClick={() => void again()} className={BUTTON}>
          Try again
        </button>
      </p>
    );
  if (teams.length === 0) return null;
  return (
    <>
      {teams.map((t, i) => (
        <TeamRulesGroup key={t.team_id} headingRef={i === 0 ? first : undefined} team={t} focusRuleId={focusRuleId} onChanged={() => void reload()} />
      ))}
      <h3 className="border-t border-zinc-800 pt-3 text-meta font-medium text-zinc-300 break-words" data-own-notes="">
        {kwantName}’s own notes
      </h3>
    </>
  );
};
