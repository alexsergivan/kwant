import React, { useEffect, useId, useRef, useState } from 'react';
import { Check, Hash, Search, X } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import type { Channel, Kwant, Team } from './Sidebar';
import { playSfx } from '../audio/chiptune';
import { useFocusAfterRender } from '../focusAfterRender';
import { useEscapeLayer } from '../escape';
import {
  channelBotIds,
  channelNameError,
  channelSlug,
  newChannelBody,
  pickedLine,
  pickerDefault,
  pickerOrder,
  routingHint,
  searchBots,
  slugWhy,
  teamChip,
  toggleTeam,
  MAX_CHANNEL_NAME,
} from '../channels';
import { NameCounter } from './NameCounter';

export interface NewChannelModalProps {
  isOpen: boolean;
  onClose: () => void;
  kwants: Kwant[];
  channels: Channel[];
  /** For the "Add a team" chips. */
  teams?: Team[];
  /** The space's lead (#general's lead): the one bot picked to start with (Mira D2). */
  spaceLeadId?: string | null;
  /** Creates the channel; resolves to an error message, or null once it exists. */
  onCreate: (body: ReturnType<typeof newChannelBody>) => Promise<string | null>;
  /** Edit mode (the channel home's "Add a bot"): the same picker for this channel's bots; name and purpose stay. */
  editing?: Channel | null;
  /** Saves the edited bots; resolves to an error message, or null once saved. */
  onSaveMembers?: (channel: Channel, members: string[]) => Promise<string | null>;
}

// D2: inputs on the sunken surface, 2px focus ring in the accent
const input =
  'w-full h-10 bg-sunken border border-hairline-strong rounded-xl px-3 text-ui text-zinc-100 placeholder-zinc-500 focus:outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus transition-colors';
const link = 'kw-hit kw-focus rounded text-meta font-semibold text-accent-ink hover:underline';

export const NewChannelModal: React.FC<NewChannelModalProps> = ({ isOpen, onClose, kwants, channels, teams = [], spaceLeadId, onCreate, editing, onSaveMembers }) => {
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [members, setMembers] = useState<string[]>([]);
  const [query, setQuery] = useState('');
  const [touched, setTouched] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Edit mode: the row order is taken once, when the picker opens, so rows never jump while toggling
  const [order, setOrder] = useState<string[] | null>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const nameId = useId();
  const hintId = useId();
  const listId = useId();
  const edit = !!editing;
  const focusAfterRender = useFocusAfterRender();

  useEffect(() => {
    if (!isOpen) return;
    setName('');
    setDescription('');
    // #1805 / D2: only the space's lead to start with (editing: the channel's own bots), never every bot
    setMembers(editing ? channelBotIds(editing) : pickerDefault(kwants, spaceLeadId));
    // Mira's check on #1868: in edit mode the channel's bots come first (lead, then sidebar order); New keeps today's order
    setOrder(editing ? pickerOrder(kwants, channelBotIds(editing), editing.lead_kwant_id) : null);
    setQuery('');
    setTouched(false);
    setError(null);
    setSubmitting(false);
    focusAfterRender(() => (editing ? searchRef : nameRef).current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, editing?.id]);

  // qa.md:40 (#1868): a real modal layer. Tab stays inside, Escape closes only the top layer, and focus goes back to
  // the "+" or "Add a bot" that opened it. The name (or search) field still gets first focus: focusAfterRender above
  // runs on the next render, after this layer has focused the dialog box.
  // New opens from the "channel" row of a "+" menu, and that row is gone by the time the dialog closes: remember the
  // "+" (still marked open while this first render runs) and give focus back to it.
  const plusRef = useRef<HTMLElement | null>(null);
  if (isOpen && !dialogRef.current && typeof document !== 'undefined') {
    plusRef.current = document.querySelector<HTMLElement>('[data-new-menu-opener][aria-expanded="true"]');
  }
  useEscapeLayer(dialogRef, isOpen, () => {
    if (!submitting) onClose();
  }, { modal: true, fallback: () => (plusRef.current?.isConnected && !plusRef.current.closest('[inert]') ? plusRef.current : null) });

  if (!isOpen) return null;

  const slug = channelSlug(name);
  const nameError = edit ? null : channelNameError(slug, channels);
  const showNameError = touched && !!nameError;
  const botIds = kwants.map((k) => k.id);
  const found = searchBots(kwants, teams, query);
  const rank = (id: string) => (order ? (order.indexOf(id) + 1 || order.length + 1) : 0);
  const shown = order ? [...found].sort((a, b) => rank(a.id) - rank(b.id)) : found;
  const teamsWithBots = teams.filter((t) => teamChip(t, members, botIds).count !== '0');
  // The channel's lead stays a member: the server keeps it, so the picker never pretends otherwise.
  const locked = editing?.lead_kwant_id ?? null;
  const none = members.length === 0;

  const toggle = (id: string) => {
    if (id === locked) return;
    setMembers((prev) => (prev.includes(id) ? prev.filter((m) => m !== id) : [...prev, id]));
  };

  const submit = async (e?: React.FormEvent) => {
    e?.preventDefault();
    setTouched(true);
    if (nameError || none || submitting) return;
    setSubmitting(true);
    setError(null);
    const failed = editing && onSaveMembers ? await onSaveMembers(editing, members) : await onCreate(newChannelBody(slug, description, members));
    setSubmitting(false);
    if (failed) setError(failed);
  };

  const close = () => {
    playSfx('click');
    onClose();
  };

  return (
    <div
      className="kw-dialog fixed inset-0 z-50 bg-scrim backdrop-blur-sm flex items-stretch sm:items-center justify-center sm:p-4"
      onMouseDown={(e) => e.target === e.currentTarget && !submitting && onClose()}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-channel-picker={edit ? 'edit' : 'new'}
        // D2: a 468px dialog on the overlay surface on desktop; a full-screen sheet on phones
        className="kw-dialog-panel flex w-full flex-col bg-surface-overlay text-zinc-100 shadow-panel sm:max-h-[calc(100dvh-2rem)] sm:w-[468px] sm:rounded-3xl sm:border sm:border-hairline-strong"
      >
        <div className="flex items-center justify-between gap-3 border-b border-hairline px-4 pb-3 pt-4 sm:mx-6 sm:px-0 sm:pt-6">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent-ink" aria-hidden="true">
              <Hash size={15} />
            </span>
            <h3 id={titleId} className="truncate text-title font-semibold text-zinc-100">
              {editing ? `Bots in #${editing.name}` : 'New channel'}
            </h3>
          </div>
          <button type="button" aria-label="Close" onClick={close} className="kw-focus grid h-9 w-9 shrink-0 place-items-center rounded-lg text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100">
            <X size={17} aria-hidden="true" />
          </button>
        </div>

        {kwants.length === 0 ? (
          <p className="px-4 py-5 text-ui text-ink2 sm:px-6">Add a bot to this space first. A channel needs at least one bot to answer.</p>
        ) : (
          <form onSubmit={submit} className="flex min-h-0 flex-1 flex-col" noValidate>
            {/* Phone: a flex column, so the list takes the height left and the note always sits whole above the footer */}
            <div className="flex min-h-0 flex-1 flex-col space-y-3 overflow-y-auto px-4 pt-4 sm:block sm:px-6">
              {!edit && (
                <>
                  <div>
                    <div className="mb-1.5 flex items-baseline justify-between gap-2">
                      <label htmlFor={nameId} className="block text-ui font-semibold text-zinc-100">
                        Name
                      </label>
                      <NameCounter id={`${nameId}-count`} name={name} />
                    </div>
                    <div className="relative">
                      <Hash size={14} className="absolute left-3 top-1/2 -translate-y-1/2 text-zinc-500" aria-hidden />
                      <input
                        id={nameId}
                        ref={nameRef}
                        type="text"
                        value={name}
                        onChange={(e) => setName(e.target.value)}
                        onBlur={() => name && setTouched(true)}
                        placeholder="e.g. launch-plan"
                        autoComplete="off"
                        maxLength={MAX_CHANNEL_NAME}
                        aria-invalid={showNameError}
                        aria-describedby={showNameError ? `${nameId}-err` : `${nameId}-count`}
                        className={`${input} pl-8 ${showNameError ? 'border-bad/60' : ''}`}
                      />
                    </div>
                    {showNameError ? (
                      <p id={`${nameId}-err`} className="mt-1 text-meta text-bad">
                        {nameError}
                      </p>
                    ) : (
                      slug &&
                      slug !== name.trim() && (
                        <p className="mt-1 text-meta text-zinc-400">
                          Saved as <span className="font-mono text-accent-ink">#{slug}</span>
                          {slugWhy(name) && <> ({slugWhy(name)})</>}
                        </p>
                      )
                    )}
                  </div>

                  <label className="block text-ui font-semibold text-zinc-100">
                    What it’s for <span className="font-medium text-accent-ink/80">(optional)</span>
                    <input
                      type="text"
                      value={description}
                      onChange={(e) => setDescription(e.target.value)}
                      placeholder="e.g. Planning the spring launch"
                      className={`${input} mt-1.5 font-normal`}
                    />
                  </label>
                </>
              )}

              <fieldset aria-describedby={hintId} className="flex min-h-0 min-w-0 flex-1 flex-col sm:block">
                <div className="mb-1.5 flex items-center justify-between gap-2">
                  <legend className="text-ui font-semibold text-zinc-100">Bots in this channel</legend>
                  <span className="text-meta tabular-nums text-zinc-400" data-picked-count aria-live="polite">
                    {pickedLine(members.length, kwants.length)}
                  </span>
                </div>

                <div className="relative">
                  <Search size={15} className="absolute left-3 top-1/2 -translate-y-1/2 text-zinc-400" aria-hidden />
                  <input
                    ref={searchRef}
                    type="search"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    placeholder="Search bots"
                    aria-label="Search bots"
                    aria-controls={listId}
                    autoComplete="off"
                    className={`${input} pl-9`}
                    data-bot-search
                  />
                </div>

                {/* D2: "Add a team" chips, then Select all and None as links; on phones they wrap as one group */}
                <div className="mt-2.5 flex flex-wrap items-center gap-x-2 gap-y-2">
                  {teamsWithBots.length > 0 && <span className="text-meta text-zinc-400">Add a team</span>}
                  {teamsWithBots.map((t) => {
                    const chip = teamChip(t, members, botIds);
                    return (
                      <button
                        key={t.id}
                        type="button"
                        aria-pressed={chip.pressed}
                        onClick={() =>
                          setMembers((prev) => {
                            const next = toggleTeam(prev, t, botIds);
                            return locked && !next.includes(locked) ? [locked, ...next] : next;
                          })
                        }
                        data-team-chip={t.name}
                        className={`kw-focus inline-flex h-7 items-center gap-1.5 rounded-full border px-2.5 text-meta font-semibold transition-colors ${chip.pressed ? 'border-accent bg-accent-tint text-accent-ink' : 'border-transparent bg-sunken text-ink2 hover:text-zinc-100'}`}
                      >
                        {chip.pressed && <Check size={12} aria-hidden="true" />}
                        <span>@{t.name}</span>
                        <span className="font-normal tabular-nums text-zinc-400">{chip.count}</span>
                      </button>
                    );
                  })}
                  <span className="ml-auto flex items-center gap-3">
                    <button type="button" className={link} onClick={() => setMembers(locked ? [locked, ...botIds.filter((id) => id !== locked)] : botIds)}>
                      Select all
                    </button>
                    <button type="button" className={link} onClick={() => setMembers(locked ? [locked] : [])}>
                      None
                    </button>
                  </span>
                </div>

                {/* D2: 44px rows; 242px on desktop, the height left (at least 176px) on phones; each row is a checkbox, Space toggles it */}
                <div id={listId} role="group" aria-label="Bots" className="mt-2.5 min-h-[176px] flex-1 overflow-y-auto rounded-xl border border-hairline bg-sunken sm:h-[242px] sm:min-h-0 sm:flex-none" data-bot-list>
                  {shown.length === 0 ? (
                    <p className="px-3 py-4 text-ui text-ink2" data-no-bot>
                      No bot called “{query.trim()}”.{' '}
                      <button type="button" className={link} onClick={() => { setQuery(''); searchRef.current?.focus(); }}>
                        Clear
                      </button>
                    </p>
                  ) : (
                    shown.map((k) => {
                      const on = members.includes(k.id);
                      const isLead = k.id === (editing?.lead_kwant_id ?? spaceLeadId);
                      const fixed = k.id === locked;
                      return (
                        <div
                          key={k.id}
                          role="checkbox"
                          aria-checked={on}
                          aria-disabled={fixed || undefined}
                          tabIndex={0}
                          title={fixed ? `${k.name} leads #${editing?.name} and stays in it` : undefined}
                          onClick={() => toggle(k.id)}
                          onKeyDown={(e) => {
                            if (e.key === ' ') {
                              e.preventDefault();
                              toggle(k.id);
                            }
                          }}
                          data-bot-row={k.id}
                          className={`flex h-11 cursor-pointer items-center gap-2.5 border-b border-hairline px-3 last:border-b-0 hover:bg-white/[0.03] focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-focus ${fixed ? 'cursor-default' : ''}`}
                        >
                          <span
                            aria-hidden="true"
                            className={`grid h-[18px] w-[18px] shrink-0 place-items-center rounded-[5px] border ${on ? 'border-accent bg-accent text-on-accent' : 'border-hairline-strong bg-transparent'} ${fixed ? 'opacity-60' : ''}`}
                          >
                            {on && <Check size={12} strokeWidth={3} />}
                          </span>
                          <ModernAvatar role={k.avatar_sprite} name={k.name} size={22} kwantId={k.id} />
                          <span className="flex min-w-0 flex-1 items-baseline gap-2">
                            <span className="shrink-0 text-ui font-semibold text-zinc-100">{k.name}</span>
                            <span className="truncate text-meta text-zinc-400">{k.title}</span>
                          </span>
                          {isLead && <span className="kw-chip shrink-0 px-2 py-0 font-normal text-zinc-400">lead</span>}
                        </div>
                      );
                    })
                  )}
                </div>
                <p id={hintId} className={`mt-2 text-meta ${none ? 'text-muted' : 'text-zinc-400'}`} data-routing-hint>
                  {routingHint(members.length)}
                </p>
              </fieldset>
            </div>

            <div className="mx-4 mt-3 border-t border-hairline pb-[max(1rem,env(safe-area-inset-bottom))] pt-3 sm:mx-6 sm:pb-6">
              {/* D2 / errors-said-once: a failed create is said once, here, above the buttons; the fields keep what was typed */}
              {error && (
                <div role="alert" className="mb-3 flex items-start gap-2 rounded-xl border border-bad/25 bg-bad-soft px-3 py-2.5 text-ui" data-create-failed>
                  <span className="min-w-0 flex-1">
                    <span className="block font-semibold text-zinc-100">{edit ? 'The bots weren’t saved' : 'The channel wasn’t created'}</span>
                    <span className="block text-meta text-ink2">{error}</span>
                  </span>
                  <button type="button" onClick={() => submit()} className="kw-focus shrink-0 rounded-lg px-2 py-1 text-meta font-semibold text-zinc-100 hover:bg-white/[0.06]">
                    Try again
                  </button>
                </div>
              )}
              <div className="flex items-center justify-end gap-2.5">
                <button type="button" onClick={close} className="kw-focus h-11 flex-1 rounded-xl px-4 text-ui font-semibold text-zinc-200 hover:bg-white/[0.06] sm:h-9 sm:flex-none">
                  Cancel
                </button>
                <button
                  type="submit"
                  aria-disabled={none || submitting || undefined}
                  className={`kw-focus flex h-11 flex-1 items-center justify-center gap-1.5 rounded-xl bg-accent px-4 text-ui font-semibold text-on-accent transition-colors hover:bg-accent-hover sm:h-9 sm:flex-none ${
                    none || submitting ? 'cursor-not-allowed opacity-50 hover:bg-accent' : ''
                  }`}
                >
                  {!edit && <Hash size={14} aria-hidden="true" />}
                  <span>{submitting ? (edit ? 'Saving…' : 'Creating…') : edit ? 'Save' : 'Create channel'}</span>
                </button>
              </div>
            </div>
          </form>
        )}
      </div>
    </div>
  );
};
