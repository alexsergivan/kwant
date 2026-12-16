import React, { useEffect, useMemo, useRef, useState } from 'react';
import { ArrowRight, Clock, FolderOpen, Hash, Loader2, MessageSquare, NotebookPen, Pin, Search, Users, X } from 'lucide-react';
import {
  ExtraFile,
  ExtraNote,
  ExtraResults,
  SearchHit,
  channelLabel,
  continuityApi,
  formatWhen,
  groupHits,
  plainSnippet,
  snippetParts,
} from '../continuity';
import { formatSize, parseDocUrl } from '../spaceDocs';
import { formatBytes } from '../attachments';
import { sheetShown } from '../pwa';
import { SPACE_PIXEL_ICONS } from '../spaceIcons';
import { DocMark } from './DocMark';
import { DocViewerOpen, DocViewerSheet } from './DocViewerSheet';
import { useFocusAfterRender } from '../focusAfterRender';
import { ModernAvatar } from './ModernAvatar';
import { SpaceGlyph } from './Spaces';
import type { Channel, Kwant, Team } from './Sidebar';
import type { SpaceView } from '../nav';
import { jumpPages, rankMatches, recentChats, type JumpPage } from '../searchJump';

/** Renders a server snippet as text without its markdown; only the `<mark>` hits become elements. */
export const Snippet: React.FC<{ text: string }> = ({ text }) => (
  <>
    {snippetParts(plainSnippet(text)).map((p, i) =>
      p.hit ? (
        <mark key={i} className="bg-warn/25 text-warn rounded px-0.5">
          {p.text}
        </mark>
      ) : (
        <React.Fragment key={i}>{p.text}</React.Fragment>
      ),
    )}
  </>
);

/** Each call lists the space's docs folder: one call per pause in typing, never per keystroke. */
const DEBOUNCE_MS = 250;
const EXTRA_ROWS = 5;
const NO_EXTRA: ExtraResults = { notes: [], files: [] };

type Row =
  | { kind: 'bot'; key: string; bot: Kwant }
  | { kind: 'team'; key: string; team: Team }
  | { kind: 'channel'; key: string; channel: Channel }
  | { kind: 'page'; key: string; page: JumpPage }
  | { kind: 'note'; key: string; note: ExtraNote }
  | { kind: 'file'; key: string; file: ExtraFile }
  | { kind: 'hit'; key: string; hit: SearchHit };

/** Where a found file lives: Space docs, a channel, a bot's chat or one of its conversations. */
function filePlace(f: ExtraFile, kwantName: (id: string) => string | undefined, channels: Channel[]): string {
  if (f.kind === 'doc') return 'Space docs';
  if (f.channel_id) {
    const c = channels.find((x) => x.id === f.channel_id);
    return c ? channelLabel(c.name) : 'A channel';
  }
  const name = f.kwant_id ? kwantName(f.kwant_id) : undefined;
  if (f.thread_id) return name ? `${name}’s conversation` : 'A conversation';
  return name ? `Chat with ${name}` : 'A chat';
}

/** One bot, team, channel or page row. */
const JumpRow: React.FC<{ row: Row }> = ({ row }) => {
  if (row.kind === 'bot')
    return (
      <div className="flex items-center gap-2 text-meta">
        <ModernAvatar role={row.bot.avatar_sprite ?? row.bot.name} name={row.bot.name} size={20} kwantId={row.bot.id} modelBadge={false} />
        <span className="font-medium text-zinc-200 truncate">{row.bot.name}</span>
        {row.bot.title && <span className="text-zinc-500 truncate">{row.bot.title}</span>}
      </div>
    );
  if (row.kind === 'team')
    return (
      <div className="flex items-center gap-2 text-meta">
        <Users size={14} className="text-zinc-500 shrink-0" aria-hidden="true" />
        <span className="font-medium text-zinc-200 truncate">{row.team.name}</span>
        <span className="text-zinc-500 shrink-0">Team</span>
      </div>
    );
  if (row.kind === 'channel')
    return (
      <div className="flex items-center gap-2 text-meta">
        <Hash size={14} className="text-zinc-500 shrink-0" aria-hidden="true" />
        <span className="font-medium text-zinc-200 truncate">{channelLabel(row.channel.name)}</span>
      </div>
    );
  if (row.kind === 'page')
    return (
      <div className="flex items-center gap-2 text-meta">
        <ArrowRight size={14} className="text-zinc-500 shrink-0" aria-hidden="true" />
        <span className="font-medium text-zinc-200 truncate">{row.page.label}</span>
      </div>
    );
  return null;
};

const fileKey = (f: ExtraFile) => `file-${f.id ?? f.url}`;
/** Chat rows keep their old `search-hit-<message id>`; notes and files get their own prefix. */
const hitDomId = (key: string) =>
  key.startsWith('msg-') ? `search-hit-${key.slice(4)}` : `search-${key.replace(/[^\w-]/g, '_')}`;

/** Ctrl K: bots, teams, channels and pages first (#1812), then chats, Memory notes and files; picking a row opens it. */
export const SearchModal: React.FC<{
  isOpen: boolean;
  onClose: () => void;
  kwants: Kwant[];
  /** Names the channel a found file was sent in; absent = "A channel". */
  channels?: Channel[];
  onJump: (hit: SearchHit) => void;
  /** Opens that bot's Memory tab at the note. Absent: notes aren't listed. */
  onOpenNote?: (kwantId: string, noteId: string) => void;
  teams?: Team[];
  /** Whether Mission board is on here, so it is offered as a page. */
  missionBoard?: boolean;
  /** Openers for the jump rows; a kind without one isn't listed. */
  onOpenBot?: (bot: Kwant) => void;
  onOpenTeam?: (team: Team) => void;
  onOpenChannel?: (channel: Channel) => void;
  onGoTo?: (view: SpaceView) => void;
}> = ({ isOpen, onClose, kwants, channels = [], onJump, onOpenNote, teams = [], missionBoard, onOpenBot, onOpenTeam, onOpenChannel, onGoTo }) => {
  const [q, setQ] = useState('');
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  // 33p: the term these hits came from; groups order by it, not the live input, so they don't jump while typing.
  const [hitsTerm, setHitsTerm] = useState('');
  const [extra, setExtra] = useState<ExtraResults | null>(null);
  const [loading, setLoading] = useState(false);
  const [extraLoading, setExtraLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The highlighted row, by key: Notes and Files land above the chat lines a moment later, and an index would
  // then point at another row (Enter would open the wrong thing). null = the first row.
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const [doc, setDoc] = useState<DocViewerOpen | null>(null);
  // A file row that wouldn't open: its key and the calm line shown under it.
  const [refused, setRefused] = useState<{ key: string; text: string; gone?: boolean } | null>(null);
  const [opening, setOpening] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const seqRef = useRef(0);
  const focusAfterRender = useFocusAfterRender();

  useEffect(() => {
    if (isOpen) {
      setActiveKey(null);
      requestAnimationFrame(() => inputRef.current?.select());
    }
  }, [isOpen]);

  // The phone's install banner steps aside while search (or the doc viewer opened from it) is open.
  useEffect(() => (isOpen ? sheetShown() : undefined), [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const term = q.trim();
    const seq = ++seqRef.current;
    setRefused(null);
    if (!/[\p{L}\p{N}]/u.test(term)) {
      setHits(null);
      setExtra(null);
      setError(null);
      setLoading(false);
      setExtraLoading(false);
      return;
    }
    setLoading(true);
    setExtraLoading(true);
    const t = setTimeout(() => {
      continuityApi.search(term).then(
        (r) => {
          if (seq !== seqRef.current) return;
          setHits(r);
          setHitsTerm(term);
          setError(null);
          setActiveKey(null);
          setLoading(false);
        },
        (e) => {
          if (seq !== seqRef.current) return;
          setError(e instanceof Error ? e.message : 'Search failed.');
          setLoading(false);
        },
      );
      // A 400, an older server or any failure just means no Notes/Files groups; chat results still show.
      continuityApi.searchExtra(term, { limit: EXTRA_ROWS }).then(
        (r) => {
          if (seq !== seqRef.current) return;
          setExtra({ notes: Array.isArray(r?.notes) ? r.notes : [], files: Array.isArray(r?.files) ? r.files : [] });
          setExtraLoading(false);
        },
        () => {
          if (seq !== seqRef.current) return;
          setExtra(NO_EXTRA);
          setExtraLoading(false);
        },
      );
    }, DEBOUNCE_MS);
    return () => clearTimeout(t);
  }, [q, isOpen]);

  const kwantName = useMemo(() => (id: string) => kwants.find((k) => k.id === id)?.name, [kwants]);
  const groups = useMemo(() => groupHits(hits ?? [], kwantName, hitsTerm), [hits, hitsTerm, kwantName]);
  const notes = useMemo(() => (onOpenNote ? (extra?.notes ?? []).slice(0, EXTRA_ROWS) : []), [extra, onOpenNote]);
  const files = useMemo(() => (extra?.files ?? []).slice(0, EXTRA_ROWS), [extra]);
  // #1812: matched here as you type, no server call. With an empty box: the chats opened last.
  const term = q.trim();
  const jump = useMemo<Row[]>(() => {
    const live = channels.filter((c) => !c.archived_at);
    if (!term) {
      return recentChats().flatMap((r): Row[] => {
        if (r.kind === 'bot' && onOpenBot) {
          const bot = kwants.find((k) => k.id === r.id);
          return bot ? [{ kind: 'bot', key: `bot-${bot.id}`, bot }] : [];
        }
        if (r.kind === 'team' && onOpenTeam) {
          const team = teams.find((t) => t.id === r.id);
          return team ? [{ kind: 'team', key: `team-${team.id}`, team }] : [];
        }
        if (r.kind === 'channel' && onOpenChannel) {
          const channel = live.find((c) => c.id === r.id);
          return channel ? [{ kind: 'channel', key: `channel-${channel.id}`, channel }] : [];
        }
        return [];
      });
    }
    return [
      ...(onOpenBot ? rankMatches(term, kwants, (k) => [k.name, k.title]).map((bot): Row => ({ kind: 'bot', key: `bot-${bot.id}`, bot })) : []),
      ...(onOpenTeam ? rankMatches(term, teams, (t) => [t.name, t.description], 3).map((team): Row => ({ kind: 'team', key: `team-${team.id}`, team })) : []),
      ...(onOpenChannel ? rankMatches(term, live, (c) => [c.name, c.description]).map((channel): Row => ({ kind: 'channel', key: `channel-${channel.id}`, channel })) : []),
      ...(onGoTo ? rankMatches(term, jumpPages({ missionBoard }), (p) => [p.label]).map((page): Row => ({ kind: 'page', key: `page-${page.id}`, page })) : []),
    ];
  }, [term, kwants, teams, channels, missionBoard, onOpenBot, onOpenTeam, onOpenChannel, onGoTo]);
  const flat = useMemo<Row[]>(
    () => [
      ...jump,
      ...notes.map((note): Row => ({ kind: 'note', key: `note-${note.kwant_id}-${note.id}`, note })),
      ...files.map((file): Row => ({ kind: 'file', key: fileKey(file), file })),
      ...groups.flatMap((g) => g.hits.map((hit): Row => ({ kind: 'hit', key: `msg-${hit.message_id}`, hit }))),
    ],
    [jump, notes, files, groups],
  );
  const active = Math.max(0, activeKey ? flat.findIndex((r) => r.key === activeKey) : 0);

  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  if (!isOpen) return null;

  const openFile = async (f: ExtraFile, key: string) => {
    setRefused(null);
    if (f.kind === 'doc') {
      const ref = parseDocUrl(f.url);
      if (!ref) {
        setRefused({ key, text: `“${f.name}” can’t be opened here.` });
        return;
      }
      setDoc({ space: ref.space, file: ref.file, page: ref.page ?? 1, size: f.size, modified: f.created_at ?? undefined });
      return;
    }
    // A listed attachment can still refuse to open from here (attachments::visible): ask first, so a refusal is
    // a line under the row and never a blank tab or an empty chat.
    setOpening(key);
    let status = 0;
    try {
      status = (await fetch(f.url, { method: 'HEAD' })).status;
    } catch {
      status = -1;
    }
    setOpening(null);
    // 405: a server without HEAD on this route; the open itself will tell.
    if (!(status >= 200 && status < 300) && status !== 405) {
      setRefused({
        key,
        gone: status === 404 || status === 410,
        text:
          status === 404 || status === 410
            ? `“${f.name}” is no longer there.`
            : status === -1
              ? `Couldn’t reach kwant to open “${f.name}”. Try again.`
              : `“${f.name}” can’t be opened from here.`,
      });
      return;
    }
    if (f.message_id && (f.channel_id || f.kwant_id)) {
      onJump({
        message_id: f.message_id,
        channel_id: f.channel_id ?? null,
        channel_name: null,
        kwant_id: f.kwant_id ?? null,
        thread_id: f.thread_id ?? null,
        author: '',
        snippet: '',
        created_at: f.created_at,
      });
      onClose();
      return;
    }
    window.open(f.url, '_blank', 'noopener');
  };

  const pick = (r: Row) => {
    if (r.kind === 'bot' || r.kind === 'team' || r.kind === 'channel' || r.kind === 'page') {
      if (r.kind === 'bot') onOpenBot?.(r.bot);
      else if (r.kind === 'team') onOpenTeam?.(r.team);
      else if (r.kind === 'channel') onOpenChannel?.(r.channel);
      else onGoTo?.(r.page.view);
      onClose();
    } else if (r.kind === 'hit') {
      onJump(r.hit);
      onClose();
    } else if (r.kind === 'note') {
      onOpenNote?.(r.note.kwant_id, r.note.id);
      onClose();
    } else {
      void openFile(r.file, r.key);
    }
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    } else if (e.key === 'ArrowDown' && flat.length) {
      e.preventDefault();
      setActiveKey(flat[(active + 1) % flat.length].key);
    } else if (e.key === 'ArrowUp' && flat.length) {
      e.preventDefault();
      setActiveKey(flat[(active - 1 + flat.length) % flat.length].key);
    } else if (e.key === 'Enter' && flat[active]) {
      e.preventDefault();
      pick(flat[active]);
    }
  };

  const settled = !loading && !extraLoading;
  const nothing = hits !== null && hits.length === 0 && notes.length === 0 && files.length === 0 && jump.length === 0 && settled && !error;
  const emptyGlyph = Object.values(SPACE_PIXEL_ICONS).find((i) => i.name === 'box');

  let index = -1;
  const rowProps = (key: string) => {
    index += 1;
    const i = index;
    const isActive = i === active;
    return {
      i,
      props: {
        id: hitDomId(key),
        'data-index': i,
        role: 'option' as const,
        'aria-selected': isActive,
        onMouseMove: () => setActiveKey(key),
        className: `px-2.5 py-2 min-h-[44px] sm:min-h-0 rounded-lg cursor-pointer ${isActive ? 'bg-sky-500/10 ring-1 ring-sky-500/30' : 'hover:bg-zinc-800/60'}`,
      },
    };
  };
  const recentMode = !term;
  const jumpGroups = [
    { id: 'recent', label: 'Recent', icon: <Clock size={11} aria-hidden="true" />, rows: recentMode ? jump : [] },
    { id: 'bots', label: 'Bots & teams', icon: <Users size={11} aria-hidden="true" />, rows: recentMode ? [] : jump.filter((r) => r.kind === 'bot' || r.kind === 'team') },
    { id: 'channels', label: 'Channels', icon: <Hash size={11} aria-hidden="true" />, rows: recentMode ? [] : jump.filter((r) => r.kind === 'channel') },
    { id: 'pages', label: 'Go to', icon: <ArrowRight size={11} aria-hidden="true" />, rows: recentMode ? [] : jump.filter((r) => r.kind === 'page') },
  ].filter((g) => g.rows.length > 0);
  const groupTitle = (icon: React.ReactNode, label: string) => (
    <p className="flex items-center gap-1.5 px-2 py-1 text-meta font-semibold text-zinc-500">
      {icon}
      {label}
    </p>
  );

  return (
    <>
      <div className="kw-dialog fixed inset-0 z-50 bg-scrim backdrop-blur-sm flex items-start justify-center p-2 sm:p-4 sm:pt-[12vh]" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Search bots, chats, pages, notes and files"
          onKeyDown={onKeyDown}
          className="kw-dialog-panel bg-zinc-900 border border-zinc-800 rounded-2xl max-w-xl w-full max-h-[86vh] flex flex-col text-zinc-100 shadow-2xl overflow-hidden"
        >
          <div className="flex items-center gap-2 px-3 sm:px-4 border-b border-zinc-800">
            {loading || extraLoading ? (
              <Loader2 size={16} className="text-zinc-500 animate-spin motion-reduce:animate-none shrink-0" aria-hidden="true" />
            ) : (
              <Search size={16} className="text-zinc-500 shrink-0" aria-hidden="true" />
            )}
            <input
              ref={inputRef}
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Search bots, chats, pages, notes and files…"
              role="combobox"
              aria-expanded={flat.length > 0}
              aria-controls="search-results"
              aria-activedescendant={flat[active] ? hitDomId(flat[active].key) : undefined}
              aria-label="Search bots, chats, pages, notes and files"
              className="flex-1 min-w-0 bg-transparent py-3.5 text-body sm:text-ui text-zinc-100 placeholder-zinc-500 focus:outline-none"
            />
            <button
              type="button"
              onClick={onClose}
              aria-label="Close search"
              className="p-1 rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 transition-colors max-sm:min-w-[44px] max-sm:min-h-[44px] flex items-center justify-center"
            >
              <X size={16} />
            </button>
          </div>

          <div ref={listRef} id="search-results" role="listbox" aria-label="Results" className="flex-1 overflow-y-auto p-2">
            {error && (
              <p className="m-2 text-meta text-bad" role="alert">
                {error}
              </p>
            )}
            {!hits && !error && !loading && !jump.length && (
              <p className="m-3 text-meta text-zinc-500">Type a word to find a bot, a channel, a page, or anything in your chats, notes and files.<span className="max-sm:hidden"> ↑↓ to move, Enter to open.</span></p>
            )}
            {jumpGroups.map(({ id, label, icon, rows }) => (
              <div key={id} role="group" aria-label={label} className="mb-2" data-search-group={id}>
                {groupTitle(icon, label)}
                {rows.map((r) => {
                  const { props } = rowProps(r.key);
                  return (
                    <div key={r.key} {...props} onClick={() => pick(r)}>
                      <JumpRow row={r} />
                    </div>
                  );
                })}
              </div>
            ))}
            {nothing && (
              <div className="m-3 flex flex-col items-center gap-2 py-4 text-center" role="status">
                {emptyGlyph && <SpaceGlyph rows={emptyGlyph.rows} px={36} colour="var(--kw-info)" />}
                <p className="text-meta text-zinc-400 break-words">Nothing matches “{q.trim()}”.</p>
                <p className="text-meta text-zinc-500">Try fewer words, or the start of a name.</p>
              </div>
            )}

            {notes.length > 0 && (
              <div role="group" aria-label="Notes" className="mb-2" data-search-group="notes">
                {groupTitle(<NotebookPen size={11} aria-hidden="true" />, 'Notes')}
                {notes.map((n) => {
                  const key = `note-${n.kwant_id}-${n.id}`;
                  const k = kwants.find((x) => x.id === n.kwant_id);
                  const { props } = rowProps(key);
                  return (
                    <div key={key} {...props} onClick={() => pick({ kind: 'note', key, note: n })}>
                      <div className="flex items-center gap-2 text-meta text-zinc-400">
                        <ModernAvatar role={k?.avatar_sprite ?? n.kwant_name} name={n.kwant_name} size={20} kwantId={n.kwant_id} modelBadge={false} />
                        <span className="font-medium text-zinc-200 truncate">{n.kwant_name}’s memory</span>
                        {n.pinned && (
                          <span className="inline-flex items-center gap-0.5 text-warn shrink-0">
                            <Pin size={10} aria-hidden="true" /> Pinned
                          </span>
                        )}
                        <span className="ml-auto shrink-0 text-zinc-500">{formatWhen(n.updated_at)}</span>
                      </div>
                      <p className="mt-0.5 text-meta text-zinc-300 break-words line-clamp-3">
                        <Snippet text={n.snippet || n.text} />
                      </p>
                    </div>
                  );
                })}
              </div>
            )}

            {files.length > 0 && (
              <div role="group" aria-label="Files" className="mb-2" data-search-group="files">
                {groupTitle(<FolderOpen size={11} aria-hidden="true" />, 'Files')}
                {files.map((f) => {
                  const key = fileKey(f);
                  const { props } = rowProps(key);
                  const place = filePlace(f, kwantName, channels);
                  const err = refused?.key === key ? refused : null;
                  return (
                    <div key={key} {...props} aria-busy={opening === key || undefined} onClick={() => pick({ kind: 'file', key, file: f })}>
                      <div className="flex items-center gap-2.5">
                        <DocMark name={f.name} size={28} />
                        <div className="min-w-0 flex-1">
                          <p className="text-meta font-medium text-zinc-200 truncate">{f.name}</p>
                          <p className="text-meta text-zinc-500 truncate">
                            {place} · {f.kind === 'doc' ? formatSize(f.size) : formatBytes(f.size)}
                            {f.created_at ? ` · ${formatWhen(f.created_at)}` : ''}
                          </p>
                        </div>
                        {opening === key && <Loader2 size={14} className="text-zinc-500 animate-spin motion-reduce:animate-none shrink-0" aria-label="Opening" />}
                      </div>
                      {err && (
                        <p className={`mt-1.5 ml-[38px] text-meta ${err.gone ? 'text-zinc-400' : 'text-bad'}`} role="alert" data-search-refused>
                          {err.text}
                        </p>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

            {hits && extraLoading && !nothing && (
              <p className="mx-3 my-1 text-meta text-zinc-500" role="status">
                Looking in notes and files…
              </p>
            )}
            {groups.map((g) => (
              <div key={g.key} role="group" aria-label={g.label} className="mb-2">
                {groupTitle(g.channel_id ? <Hash size={11} aria-hidden="true" /> : <MessageSquare size={11} aria-hidden="true" />, g.label)}
                {g.hits.map((h) => {
                  const key = `msg-${h.message_id}`;
                  const { props } = rowProps(key);
                  return (
                    <div key={key} {...props} onClick={() => pick({ kind: 'hit', key, hit: h })}>
                      <div className="flex items-center gap-2 text-meta text-zinc-400">
                        <span className="font-medium text-zinc-200 truncate">{h.author === 'PlayerHero' ? 'You' : h.author}</span>
                        <span className="ml-auto shrink-0 text-zinc-500">{formatWhen(h.created_at)}</span>
                      </div>
                      <p className="mt-0.5 text-meta text-zinc-300 break-words line-clamp-3">
                        <Snippet text={h.snippet} />
                      </p>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        </div>
      </div>
      {/* Outside the dialog in the React tree, so the viewer's Esc closes only the viewer, not search. */}
      {doc && (
        <DocViewerSheet
          open={doc}
          onClose={() => {
            setDoc(null);
            focusAfterRender(() => inputRef.current);
          }}
        />
      )}
    </>
  );
};
