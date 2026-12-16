import React from 'react';
import { ArrowRight, AtSign, ListChecks, MessageSquareText, Plus, Sparkles } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { StatusLine } from './StatusLine';
import { useKwantMoods } from './AvatarMood';
import { moodStatus } from '../statusLine';
import type { HomeChannel } from '../botHome';
import { channelHomeHint, channelStarters } from '../channels';
import { mentionHandle } from '../mentionHandle';

const ICONS = [Sparkles, ListChecks];

/**
 * A channel's empty chat (#1805, Mira D2): the same layout as a team home, centred in the reply column. Its own bots
 * as a 72px stack (56 on phones), the name, what it's for (only if set), a card per bot, "Add a bot", two starters
 * built from the members, and one hint line. It goes with the first message. No new data: App already has all of it.
 */
export const ChannelHome: React.FC<{
  channel: HomeChannel;
  /** Fills the composer; never sends. */
  onPick: (prompt: string) => void;
  /** false while no account can run a turn: the starters stay still. */
  canRun?: boolean | null;
  /** false in a space that moved off this computer: there is no message box to fill, so the starters are hidden. */
  starters?: boolean;
}> = ({ channel, onPick, canRun, starters: showStarters = true }) => {
  const { name, purpose, members, leadId, onOpenBot, onAddBot } = channel;
  const moods = useKwantMoods(members.map((k) => k.id));
  const stack = members.slice(0, 4);
  const lead = members.find((k) => k.id === leadId);
  const starters = channelStarters(members.length > 1 && lead ? mentionHandle(lead.name) : null, members.length);
  const what = (purpose ?? '').trim();
  const face = (size: number, cls: string) => (
    <span className={cls} aria-hidden="true" data-channel-faces={size}>
      {stack.map((k, i) => (
        // D2: -6px overlap with a 3px ring in the main surface, so each face reads on its own
        <span key={k.id} className={`relative rounded-xl ring-[3px] ring-[var(--kw-surface-main)] ${i > 0 ? '-ml-1.5' : ''}`} style={{ zIndex: stack.length - i }}>
          <ModernAvatar role={k.avatar_sprite} name={k.name} size={size} kwantId={k.id} life="full" />
        </span>
      ))}
    </span>
  );

  return (
    <section className="kw-home mx-auto flex w-full max-w-[580px] flex-col items-center pb-6 pt-4 text-center sm:pt-10" aria-label={`#${name}, channel home`} data-bot-home="channel">
      {/* D2 draws 72 / 56 px; the avatar tiles are 24, 32, 48 or 96 (tokens), so the real 48 tile on every width */}
      {face(48, 'flex')}

      <h1 className="mt-4 text-display font-semibold text-zinc-50" data-channel-home-title>
        #{name}
      </h1>
      {what && (
        <p className="mt-1 max-w-md text-body text-ink2" data-channel-home-purpose>
          {what}
        </p>
      )}

      <div className="mt-6 grid w-full grid-cols-1 gap-2 text-left sm:grid-cols-2" role="list" aria-label={`Bots in #${name}`}>
        {members.map((k) => {
          const line = moodStatus(moods[k.id], k.title);
          const leads = k.id === leadId;
          return (
            <div key={k.id} role="listitem" className="min-w-0">
              <button
                type="button"
                onClick={() => onOpenBot?.(k.id)}
                title={`Open your chat with ${k.name}`}
                className="kw-card-interactive flex h-[60px] w-full min-w-0 items-center gap-2.5 px-3"
                data-channel-card={k.id}
                data-lead={leads ? '' : undefined}
              >
                <ModernAvatar role={k.avatar_sprite} name={k.name} size={32} kwantId={k.id} lineKind={line.kind} />
                <span className="min-w-0 flex-1">
                  <span className="flex min-w-0 items-baseline gap-1.5 text-ui font-semibold text-zinc-100">
                    <span className="truncate">{k.name}</span>
                    {leads && <span className="shrink-0 text-meta font-normal text-zinc-400">lead</span>}
                  </span>
                  <StatusLine {...line} />
                </span>
              </button>
            </div>
          );
        })}
        {onAddBot && (
          <div role="listitem" className="min-w-0">
            <button
              type="button"
              onClick={onAddBot}
              className="kw-focus flex h-[60px] w-full items-center justify-center gap-1.5 rounded-2xl border border-dashed border-control-edge text-ui font-semibold text-accent-ink transition-colors hover:bg-accent-tint"
              data-channel-add-bot
            >
              <Plus size={15} aria-hidden="true" /> Add a bot
            </button>
          </div>
        )}
      </div>

      {showStarters && (
        <div className="mt-6 w-full text-left">
          <p className="mb-2 flex items-center gap-1.5 text-meta font-semibold text-zinc-400">
            <MessageSquareText size={13} aria-hidden="true" /> For example
          </p>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2" role="group" aria-label="Suggested prompts">
            {starters.map((prompt, i) => {
              const Icon = ICONS[i % ICONS.length];
              return (
                <button
                  key={prompt}
                  type="button"
                  onClick={() => onPick(prompt)}
                  disabled={canRun === false}
                  title={canRun === false ? 'Add an account first' : 'Fills the message box so you can edit it before sending'}
                  className="kw-card-interactive group flex min-h-16 items-center gap-3 px-3.5 py-3"
                  data-channel-starter
                >
                  <span className="flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-lg bg-accent-tint text-accent-ink" aria-hidden="true">
                    <Icon size={15} />
                  </span>
                  <span className="min-w-0 flex-1 text-ui font-semibold leading-snug text-zinc-100">{prompt}</span>
                  <ArrowRight size={16} className="shrink-0 text-zinc-500 transition-transform duration-150 group-hover:translate-x-0.5 group-hover:text-accent-ink motion-reduce:transition-none" aria-hidden="true" />
                </button>
              );
            })}
          </div>
        </div>
      )}

      <p className="mt-6 max-w-md text-balance text-meta text-zinc-400" data-answer-line="">
        <AtSign size={13} aria-hidden="true" className="mr-1.5 inline-block align-[-2px]" />
        {channelHomeHint(members.length, members[0]?.name)}
      </p>
    </section>
  );
};
