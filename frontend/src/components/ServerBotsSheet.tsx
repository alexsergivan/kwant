// "Choose bots" for one added tool server (GitHub, a directory tool, one added by address): the same
// side sheet (bottom sheet on a phone) and bot chips as Composio's ConnectSheet, without its sign-in
// steps. It starts from the bots that have the server now; Save gives it to exactly the ticked ones
// (botsWithServer / giveServerTo, the calls the bot editor and Tools' switch make).

import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Loader2, Plug, RefreshCw, X } from 'lucide-react';
import { botsWithServer, giveServerTo, listNames } from '../appsAccounts';
import type { ShareApproval } from '../deviceLink';
import { useEscapeLayer } from '../escape';
import { usePhoneLayout } from '../usePhoneLayout';
import { ModernAvatar } from './ModernAvatar';

/** A bot as the chips need it. */
export interface ChipBot {
  id: string;
  name: string;
  avatar_sprite?: string;
}

const btn =
  'inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[32px] px-3 py-1 rounded-lg text-meta font-medium transition-colors disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500';
const quietBtn = `${btn} border border-zinc-700 bg-zinc-800/80 text-zinc-100 hover:bg-zinc-700 hover:border-zinc-600`;
const primaryBtn = `${btn} bg-sky-600 text-white hover:bg-sky-700`;

const errText = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

/** One chip per bot, ticked when it gets the tool. Shared with ConnectSheet. */
export const BotChips: React.FC<{ kwants: ChipBot[]; picked: string[]; onToggle: (id: string) => void; legend: string }> = ({ kwants, picked, onToggle, legend }) => (
  <fieldset>
    <legend className="sr-only">{legend}</legend>
    <div className="flex flex-wrap gap-2">
      {kwants.map((k) => {
        const on = picked.includes(k.id);
        return (
          <label
            key={k.id}
            data-sheet-bot={k.id}
            className={`inline-flex items-center gap-2 min-h-[44px] sm:min-h-[32px] px-3 rounded-full text-meta cursor-pointer focus-within:outline focus-within:outline-2 focus-within:outline-sky-500 ${
              on ? 'border border-sky-500/60 bg-sky-500/15 text-zinc-100' : 'border border-zinc-700 bg-zinc-800/60 text-zinc-300 hover:border-zinc-600'
            }`}
          >
            <input type="checkbox" className="accent-sky-500" checked={on} onChange={() => onToggle(k.id)} />
            <span aria-hidden="true" className="inline-flex">
              <ModernAvatar role={k.avatar_sprite} name={k.name} size={20} kwantId={k.id} />
            </span>
            {k.name}
          </label>
        );
      })}
    </div>
  </fieldset>
);

export interface ServerBotsApi {
  botsWith: (serverId: string, kwantIds: string[]) => Promise<string[]>;
  give: (serverId: string, kwantIds: string[], chosen: string[]) => Promise<void>;
}

const defaultApi: ServerBotsApi = {
  botsWith: (s, k) => botsWithServer(s, k),
  give: (s, k, c) => giveServerTo(s, k, c),
};

/** The server id inside a connection id: `mcp:<id>` or the id itself. */
export const serverIdFrom = (connectionOrServerId: string): string => connectionOrServerId.replace(/^mcp:/, '');

export interface ServerBotsSheetProps {
  /** The tool server's id (a connection id's `mcp:` is taken off). */
  serverId: string;
  name: string;
  kwants: ChipBot[];
  onClose: () => void;
  /** Saved: the names of the bots that have it now. */
  onDone: (who: string[]) => void;
  api?: ServerBotsApi;
  phone?: boolean;
  /** mac-link: the server runs on the person's Mac. Adds the quick picks and how bots may use it. */
  mac?: ServerOnMac | null;
}

export interface ServerOnMac {
  /** As the server has it now; it follows a change made elsewhere until the person picks one here. */
  approval: ShareApproval;
  save: (approval: ShareApproval) => Promise<void>;
  /** The space's teams that have a bot, each with its bots' ids. */
  teams: Array<{ id: string; name: string; bots: string[] }>;
}

/** Teams offered before "More teams". */
const TEAMS_FIRST = 3;
const teamLabel = (name: string) => (/\bteam$/i.test(name.trim()) ? name.trim() : `${name.trim()} team`);

const APPROVALS: Array<{ id: ShareApproval; label: string; about: string }> = [
  { id: 'ask', label: 'Ask me first', about: 'Always allow on a card still counts, one tool at a time.' },
  { id: 'bot', label: 'Follow each bot’s own approval setting', about: 'A bot with approvals off uses your Mac without asking.' },
];

/** One press ticks exactly these bots. It is a shortcut, not a setting: nothing remembers which one was pressed. */
const QuickPicks: React.FC<{ all: string[]; teams: ServerOnMac['teams']; onPick: (ids: string[]) => void }> = ({ all, teams, onPick }) => {
  const [more, setMore] = useState(false);
  const row = useRef<HTMLDivElement>(null);
  const shown = more || teams.length <= TEAMS_FIRST + 1 ? teams : teams.slice(0, TEAMS_FIRST);
  // "More teams" goes away when pressed: go on from the first team it brought.
  useEffect(() => {
    if (more) row.current?.querySelectorAll<HTMLElement>('[data-quick-team]')[TEAMS_FIRST]?.focus();
  }, [more]);
  return (
    <div ref={row} role="group" aria-label="Quick picks" className="flex flex-wrap gap-2" data-quick-picks>
      <button type="button" className={quietBtn} onClick={() => onPick(all)} data-quick-every>
        Every bot
      </button>
      {shown.map((t) => (
        <button key={t.id} type="button" className={`${quietBtn} max-w-full`} onClick={() => onPick(t.bots)} data-quick-team={t.id}>
          <span className="min-w-0 truncate" title={teamLabel(t.name)}>
            {teamLabel(t.name)}
          </span>
        </button>
      ))}
      {shown.length < teams.length && (
        <button type="button" className={quietBtn} onClick={() => setMore(true)} data-quick-more>
          More teams
        </button>
      )}
    </div>
  );
};

export const ServerBotsSheet: React.FC<ServerBotsSheetProps> = ({ serverId: rawId, name, kwants, onClose, onDone, api = defaultApi, phone, mac }) => {
  const id = useId();
  const serverId = serverIdFrom(rawId);
  const rootRef = useRef<HTMLDivElement>(null);
  const phoneLayout = usePhoneLayout();
  const isPhone = phone ?? phoneLayout;
  // In <body> once mounted, above Settings and Tools; the focus trap and Esc start there.
  const [inBody, setInBody] = useState(false);
  useEffect(() => setInBody(true), []);
  useEscapeLayer(rootRef, inBody, onClose, { modal: true });

  const ids = kwants.map((k) => k.id);
  const [picked, setPicked] = useState<string[]>([]);
  const [load, setLoad] = useState<'loading' | 'ok' | 'error'>(kwants.length ? 'loading' : 'ok');
  const [loadError, setLoadError] = useState('');
  const [pickedApproval, setPickedApproval] = useState<ShareApproval | null>(null);
  const approval = pickedApproval ?? mac?.approval ?? 'ask';
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const fetchPicked = useCallback(() => {
    if (!ids.length) return () => undefined;
    let live = true;
    setLoad('loading');
    api.botsWith(serverId, ids).then(
      (have) => live && (setPicked(have), setLoad('ok')),
      (e) => live && (setLoadError(errText(e).replace(/\.$/, '')), setLoad('error')),
    );
    return () => {
      live = false;
    };
  }, [serverId, ids.join(',')]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => fetchPicked(), [fetchPicked]);

  const chosen = kwants.filter((k) => picked.includes(k.id));
  const whoLine =
    chosen.length === 0
      ? 'No bot has it. Tick the ones that should.'
      : chosen.length === kwants.length && kwants.length > 1
        ? `All ${kwants.length} bots get it, turned on.`
        : chosen.length > 3
          ? `${chosen.length} of ${kwants.length} bots get it, turned on.`
          : `${listNames(chosen.map((k) => k.name))} ${chosen.length === 1 ? 'gets' : 'get'} it, turned on.`;
  const toggle = (kid: string) => (setPicked((p) => (p.includes(kid) ? p.filter((x) => x !== kid) : [...p, kid])), setError(null));

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (load !== 'ok' || saving) return;
    setError(null);
    setSaving(true);
    // How bots ask goes first: when that fails no bot gets it, so none can use the Mac more freely than was picked.
    if (mac) {
      try {
        await mac.save(approval);
      } catch (err) {
        setError(`Saving how bots ask didn’t work: ${errText(err).replace(/\.$/, '')}. Nothing else was changed. Try again.`);
        setSaving(false);
        return;
      }
    }
    try {
      await api.give(serverId, ids, picked);
    } catch (err) {
      setError(`Giving ${name} to your bots didn’t work: ${errText(err).replace(/\.$/, '')}. ${mac ? 'How bots ask is saved. ' : ''}Try again.`);
      setSaving(false);
      return;
    }
    setSaving(false);
    onDone(chosen.map((k) => k.name));
  };

  const panel = isPhone ? 'absolute inset-x-0 bottom-0 max-h-[92vh] rounded-t-2xl border-t' : 'absolute right-0 top-0 h-full w-full max-w-[460px] border-l';
  const title = `Choose bots for ${name}`;

  const sheet = (
    <div className="fixed inset-0 z-[60]" data-server-bots-sheet={serverId}>
      <div className="absolute inset-0 bg-scrim" aria-hidden="true" onClick={onClose} data-sheet-scrim />
      <div ref={rootRef} role="dialog" aria-modal="true" aria-labelledby={`${id}-t`} tabIndex={-1} className={`${panel} flex flex-col focus:outline-none bg-zinc-900 border-zinc-800 shadow-2xl`}>
        {isPhone && <span aria-hidden="true" className="mx-auto mt-2 h-1 w-10 rounded-full bg-zinc-700" />}
        <div className="flex items-start gap-3 px-4 sm:px-5 pt-4 pb-3 border-b border-zinc-800">
          <span aria-hidden="true" className="shrink-0 inline-flex items-center justify-center w-9 h-9 rounded-lg bg-zinc-800 border border-sky-400/20 text-sky-300">
            <Plug size={16} />
          </span>
          <div className="min-w-0 flex-1">
            <h2 id={`${id}-t`} className="text-ui font-semibold text-zinc-100">
              {title}
            </h2>
            <p className="text-meta text-zinc-400">{mac ? 'Only the bots you tick can use it.' : 'Only the bots you tick can use it. They ask you before using a tool.'}</p>
          </div>
          <button type="button" onClick={onClose} aria-label="Close" className="inline-flex items-center justify-center w-11 h-11 sm:w-8 sm:h-8 -mr-2 sm:-mr-1 rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500">
            <X size={17} />
          </button>
        </div>

        <form onSubmit={submit} noValidate className="flex-1 min-h-0 flex flex-col" aria-label={title}>
          <div className="flex-1 min-h-0 overflow-y-auto px-4 sm:px-5 py-4 space-y-3">
            <p className="text-meta font-medium text-zinc-100">Which bots get it?</p>
            {kwants.length === 0 ? (
              <p className="text-meta text-zinc-400" data-sheet-no-bots>
                There are no bots yet. Make one first, then come back.
              </p>
            ) : load === 'loading' ? (
              <p className="flex items-center gap-2 text-meta text-zinc-400" data-sheet-loading>
                <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> Checking which bots have it…
              </p>
            ) : load === 'error' ? (
              <div role="alert" className="flex flex-wrap items-center gap-2 px-3 py-2 rounded-lg border border-bad/30 bg-bad/10 text-meta text-bad" data-sheet-load-error>
                <span className="flex-1 min-w-0 break-words">Couldn’t check which bots have {name}: {loadError}.</span>
                <button type="button" className={quietBtn} onClick={() => fetchPicked()}>
                  <RefreshCw size={12} aria-hidden="true" /> Try again
                </button>
              </div>
            ) : (
              <>
                {mac && <QuickPicks all={ids} teams={mac.teams} onPick={(next) => (setPicked(next), setError(null))} />}
                <BotChips kwants={kwants} picked={picked} onToggle={toggle} legend={`Bots that can use ${name}`} />
                <p className={`text-meta ${chosen.length ? 'text-zinc-400' : 'text-warn'}`} aria-live="polite" data-sheet-who-line>
                  {whoLine}
                </p>
                {mac && (
                  <div role="radiogroup" aria-labelledby={`${id}-when`} className="space-y-2 pt-4" data-sheet-approval>
                    <p id={`${id}-when`} className="text-meta font-medium text-zinc-100">
                      When a bot wants to use it
                    </p>
                    {APPROVALS.map((a) => (
                      <label key={a.id} className="flex items-start gap-2.5 text-meta text-zinc-100 min-h-[44px] sm:min-h-[32px] cursor-pointer">
                        <input
                          type="radio"
                          name={`${id}-approval`}
                          value={a.id}
                          className="accent-sky-500 mt-[3px]"
                          checked={approval === a.id}
                          onChange={() => (setPickedApproval(a.id), setError(null))}
                          aria-describedby={`${id}-${a.id}`}
                          aria-label={a.label}
                        />
                        <span className="min-w-0">
                          {a.label}
                          <span id={`${id}-${a.id}`} className="block text-zinc-400">
                            {a.about}
                          </span>
                        </span>
                      </label>
                    ))}
                  </div>
                )}
              </>
            )}
            {error && (
              <p role="alert" className="px-3 py-2 rounded-lg border border-bad/30 bg-bad/10 text-meta text-bad" data-sheet-error>
                {error}
              </p>
            )}
          </div>
          <div className="flex flex-wrap gap-2 px-4 sm:px-5 py-3 border-t border-zinc-800 bg-zinc-900" style={isPhone ? { paddingBottom: 'max(0.75rem, env(safe-area-inset-bottom))' } : undefined}>
            <button type="submit" className={`${primaryBtn} ${isPhone ? 'flex-1' : ''}`} disabled={saving || load !== 'ok' || kwants.length === 0} data-sheet-submit>
              {saving && <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
              {saving ? 'Saving…' : 'Save'}
            </button>
            <button type="button" className={quietBtn} onClick={onClose}>
              Cancel
            </button>
          </div>
        </form>
      </div>
    </div>
  );
  return inBody ? createPortal(sheet, document.body) : sheet;
};
