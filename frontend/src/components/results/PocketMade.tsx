// pa12 P3: the made-app part of a bot-made pocket's card (`kit === 'made'`): the state rows, Versions, one-tap Roll
// back, Save as my kit, the Imported chip with Check it -> Share, and Try as a player. Words and chips are Mira's
// pa12/style-guide.md section 6. Holo is earned once: the Checked sticker, only while a version the person's own bot
// made is Live. Imported, failed, stopped and rolled back stay plain chips or rows.
//
// The made app's frame lives only on the guest page (frontend/guest/). Nothing here frames it: Try as a player opens
// the guest port's join page in a new tab with noopener (tests/madeFrameGuard.test.mjs keeps it that way).

import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { AlertTriangle, BookmarkPlus, ChevronDown, ExternalLink, FileCheck2, History, Loader2, Share2, Undo2, Upload } from 'lucide-react';
import { Sticker } from '../Sticker';
import { GHOST, ICON, PRIMARY } from './pocketParts';
import { IMPORTED_BY, PocketApiError, ROLLED_BACK_REPORT, kitApi, pocketApi, validPocketCode } from '../../pocketApi';
import type { AppVersion, AppVersions } from '../../pocketApi';

// ---------------------------------------------------------------------------------------------------
// What the card says, from the versions list alone (pure, so the words are tested without a DOM).

export type MadeChip = 'checking' | 'live' | 'rolled_back' | 'imported';
export interface MadeRow {
  tone: 'info' | 'warn' | 'plain';
  text: string;
  spin?: boolean;
  /** The Live line: its "checked {time}" tail never wraps apart. */
  live?: boolean;
  /** "See what failed": opens Versions at that row. */
  see?: number;
  /** "Roll back" in the row itself (Stopped on phones). */
  rollBack?: boolean;
}
export interface MadeView {
  /** Chips for the card's header, in order; none while nothing is made yet. */
  chips: MadeChip[];
  rows: MadeRow[];
  live: AppVersion | null;
  imported: boolean;
  /** The one holo: a version the person's own bot made passed its check and is Live. */
  checked: boolean;
  /** An earlier version that passed exists, so Roll back has somewhere to go. */
  canRollBack: boolean;
  /** Imported only, two explicit taps: Check it a draft, then Share one that passed. */
  next: { action: 'check' | 'share'; version: number } | null;
}

/** {reason}: one plain sentence from the check, never a stack. */
export function reasonOf(report: string | null): string {
  const first = (report ?? '').split('\n')[0].trim();
  if (!first || /^\s*at\s|Error:|panicked|\.rs:\d/.test(first)) return "The check didn't say why.";
  const cut = first.length > 240 ? `${first.slice(0, 239).trimEnd()}…` : first;
  // It follows another sentence on the card, so it starts with a capital.
  const one = cut.charAt(0).toUpperCase() + cut.slice(1);
  return /[.!?…]$/.test(one) ? one : `${one}.`;
}

const TIME = new Intl.DateTimeFormat('en-US', { hour: 'numeric', minute: '2-digit' });
const DAY_TIME = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
export function checkedTime(iso: string | null | undefined, now = new Date()): string | null {
  if (!iso) return null;
  const t = new Date(iso);
  if (!Number.isFinite(t.getTime())) return null;
  return t.toDateString() === now.toDateString() ? TIME.format(t) : DAY_TIME.format(t);
}

export const CHECKING_LINE = (n: number) => `Checking version ${n}: 30 pretend players and 3 phones try every step.`;
/** The Imported line follows the version's state, so it never says "checked" before the check ran (Mira, design check must-fix 2). */
export const IMPORTED_LINE = {
  pending: "Someone else made this. kwant checks it like new code first. It isn't live until you share it.",
  passed: "Someone else made this. kwant checked it like new code, and it passed. It isn't live until you share it.",
  failed: "Someone else made this. kwant checked it like new code. It isn't live until you share it.",
} as const;
export const importedLine = (state: AppVersion['state']) =>
  state === 'passed' ? IMPORTED_LINE.passed : state === 'failed' ? IMPORTED_LINE.failed : IMPORTED_LINE.pending;
/** Until the box has a pretend-player mode (impl.md server gap 3), the host joins like any guest (must-fix 3). */
export const TRY_LINE = 'See it as guests do: opens the guest page in a new tab. You join like any guest.';
export const liveLine = (v: AppVersion, now?: Date) => {
  const at = checkedTime(v.checked_at, now);
  return `Live: version ${v.version} · checked${at ? ` ${at}` : ''}`;
};
export const savedToast = (title: string) => `Saved to My kits as "${title}".`;

export function versionLabel(v: AppVersion): string {
  switch (v.state) {
    case 'live':
      return `Version ${v.version} · live · checked`;
    case 'passed':
    case 'retired':
      return `Version ${v.version} · checked`;
    case 'failed':
      return v.report === ROLLED_BACK_REPORT ? `Version ${v.version} · rolled back` : `Version ${v.version} · didn't pass`;
    case 'checking':
      return `Version ${v.version} · checking`;
    case 'draft':
      return `Version ${v.version} · draft`;
  }
}

export function madeView(a: AppVersions, now?: Date): MadeView {
  const vs = a.versions;
  const live = vs.find((v) => v.state === 'live') ?? null;
  const newest = vs[0] ?? null;
  const imported = (live ?? newest)?.made_by === IMPORTED_BY;
  const canRollBack = !!live && vs.some((v) => v.version < live.version && (v.state === 'passed' || v.state === 'retired'));
  const rows: MadeRow[] = [];
  const chips: MadeChip[] = [];
  let next: MadeView['next'] = null;
  let checked = false;
  if (live) {
    const top = vs.find((v) => v.version > live.version) ?? null;
    if (top && top.state === 'failed' && top.report === ROLLED_BACK_REPORT) {
      chips.push('rolled_back');
      rows.push({ tone: 'plain', text: `Rolled back to version ${live.version}. Guests moved to it on their next screen. Version ${top.version} is kept in Versions.` });
    } else {
      chips.push('live');
      rows.push({ tone: 'plain', live: true, text: liveLine(live, now) });
      checked = !imported;
      if (top?.state === 'checking') rows.push({ tone: 'info', spin: true, text: `Version ${top.version} is being checked. Guests stay on version ${live.version} until it passes.` });
      else if (top?.state === 'failed')
        rows.push({ tone: 'warn', see: top.version, text: `Version ${top.version} didn't pass, so guests stay on version ${live.version}. ${reasonOf(top.report)}` });
    }
    if (imported) chips.push('imported');
    if (a.stopped) {
      const phones = `${a.stopped.phones} ${a.stopped.phones === 1 ? 'phone' : 'phones'}`;
      rows.push({ tone: 'warn', rollBack: canRollBack, text: `Stopped on ${phones}: it tried something it isn't allowed to (${a.stopped.what}). Roll back, or ask your bot to fix it.` });
      checked = false;
    }
  } else if (newest) {
    if (newest.state === 'checking') chips.push('checking');
    if (imported) {
      chips.push('imported');
      rows.push({ tone: 'plain', text: importedLine(newest.state) });
    }
    if (newest.state === 'checking') rows.push({ tone: 'info', spin: true, text: CHECKING_LINE(newest.version) });
    else if (newest.state === 'failed') rows.push({ tone: 'warn', see: newest.version, text: `Version ${newest.version} didn't pass. ${reasonOf(newest.report)}` });
    else if (newest.state === 'passed' && !imported) rows.push({ tone: 'plain', text: `Version ${newest.version} passed its check and isn't live yet.` });
    else if (newest.state === 'draft' && !imported) rows.push({ tone: 'plain', text: `Version ${newest.version} is a draft. It isn't checked yet.` });
    if (imported && newest.state === 'draft') next = { action: 'check', version: newest.version };
    if (imported && newest.state === 'passed') next = { action: 'share', version: newest.version };
  }
  return { chips, rows, live, imported, checked, canRollBack, next };
}

// ---------------------------------------------------------------------------------------------------
// Reading the versions: once, then every 3 s while one is checking and every 15 s otherwise.

export const MADE_POLL_MS = 15_000;
export const MADE_CHECK_POLL_MS = 3_000;

export interface MadeApp {
  versions: AppVersions | null;
  /** The box's sentence when the list couldn't be read (the card keeps the last one it had). */
  error: string | null;
  set: (v: AppVersions) => void;
  refresh: () => Promise<void>;
}

export function useMadeApp(code: string, on: boolean): MadeApp {
  const [state, setState] = useState<{ code: string; versions: AppVersions | null; error: string | null }>({ code, versions: null, error: null });
  const mine = state.code === code ? state : { code, versions: null, error: null };
  const seq = useRef(0);
  const refresh = useCallback(async () => {
    const n = ++seq.current;
    try {
      const v = await pocketApi.appVersions(code);
      if (n === seq.current) setState({ code, versions: v, error: null });
    } catch (e) {
      if (n === seq.current) setState((s) => ({ code, versions: s.code === code ? s.versions : null, error: e instanceof PocketApiError ? e.message : 'Couldn’t read the versions.' }));
    }
  }, [code]);
  const set = useCallback((v: AppVersions) => {
    seq.current++;
    setState({ code, versions: v, error: null });
  }, [code]);
  const checking = !!mine.versions?.versions.some((v) => v.state === 'checking');
  useEffect(() => {
    if (!on || !validPocketCode(code)) return;
    void refresh();
  }, [on, code, refresh]);
  useEffect(() => {
    if (!on || !validPocketCode(code)) return;
    const t = setInterval(() => void refresh(), checking ? MADE_CHECK_POLL_MS : MADE_POLL_MS);
    return () => clearInterval(t);
  }, [on, code, checking, refresh]);
  return { versions: mine.versions, error: mine.error, set, refresh };
}

// ---------------------------------------------------------------------------------------------------
// Chips (Pocket.tsx StateChip styles)

const spin = <Loader2 size={12} className="motion-safe:animate-spin" aria-hidden="true" />;
export const MadeChips: React.FC<{ view: MadeView }> = ({ view }) => (
  <span className="flex flex-wrap justify-start gap-1.5 sm:justify-end" data-made-chips>
    {view.chips.map((c) =>
      c === 'checking' ? (
        <span key={c} className="kw-chip kw-chip-info" data-chip="checking">
          {spin}Checking
        </span>
      ) : c === 'live' ? (
        // The same Live chip as every pocket card: white on sky-600 is 5.1:1.
        <span key={c} className="kw-chip border-sky-400 bg-sky-600 font-semibold text-white" data-chip="live">
          <span className="kw-status-dot kw-pulse bg-white" aria-hidden="true" />
          Live
        </span>
      ) : c === 'rolled_back' ? (
        <span key={c} className="kw-chip" data-chip="rolled-back">
          <Undo2 size={12} aria-hidden="true" />
          Rolled back
        </span>
      ) : (
        <span key={c} className="kw-chip" data-chip="imported">
          <Upload size={12} aria-hidden="true" />
          Imported
        </span>
      ),
    )}
  </span>
);

// ---------------------------------------------------------------------------------------------------
// The section

const ROW_CLS = 'flex items-start gap-2 text-[15px] leading-[22px] sm:text-[13px] sm:leading-5';
type Msg = { kind: 'ok' | 'error'; text: string } | null;

/** A row's words; the Live line keeps "checked {time}" together so "PM" never wraps alone at 390 (Mira should-fix 1). */
const RowText: React.FC<{ row: MadeRow }> = ({ row }) => {
  const i = row.live ? row.text.indexOf(' · checked') : -1;
  if (i < 0) return <>{row.text}</>;
  return (
    <>
      {row.text.slice(0, i + 3)}
      <span className="whitespace-nowrap">{row.text.slice(i + 3)}</span>
    </>
  );
};

const RowLine: React.FC<{ row: MadeRow; onSee: (n: number) => void; onRollBack: (() => void) | null; busy: boolean }> = ({ row, onSee, onRollBack, busy }) => (
  <li
    className={`${ROW_CLS} ${row.tone === 'warn' ? 'rounded-xl border border-amber-300/35 bg-amber-300/[0.07] px-3 py-2.5 text-zinc-100' : row.tone === 'info' ? 'rounded-xl border border-sky-800/70 bg-sky-500/[0.06] px-3 py-2.5 text-zinc-100' : 'text-zinc-200'}`}
    data-made-row={row.tone}
  >
    {row.tone === 'warn' ? (
      <AlertTriangle size={15} className={`${ICON} text-warn`} aria-hidden="true" />
    ) : row.spin ? (
      <Loader2 size={15} className={`${ICON} text-sky-300 motion-safe:animate-spin`} aria-hidden="true" />
    ) : (
      <FileCheck2 size={15} className={`${ICON} text-sky-300`} aria-hidden="true" />
    )}
    <span className="min-w-0 flex-1">
      <RowText row={row} />
      {(row.see !== undefined || (row.rollBack && onRollBack)) && (
        <span className="mt-2 flex flex-wrap gap-2">
          {row.rollBack && onRollBack && (
            <button type="button" className={PRIMARY} onClick={onRollBack} disabled={busy} data-action="roll-back">
              <Undo2 size={15} aria-hidden="true" />
              Roll back
            </button>
          )}
          {row.see !== undefined && (
            <button type="button" className={GHOST} onClick={() => onSee(row.see!)} data-action="see-failed">
              See what failed
            </button>
          )}
        </span>
      )}
    </span>
  </li>
);

/** Try as a player opens the join page this way and no other: a new tab, no opener, no referrer, never a frame. */
export const openAsPlayer = (url: string) => window.open(url, '_blank', 'noopener,noreferrer');

export const MadeSection: React.FC<{
  code: string;
  app: MadeApp;
  /** The guest port's join page (`…/p/<code>`), when the box has said it. */
  joinUrl: string | null;
  /** The pocket ended: nothing is live, so no Live row, Checked sticker, Check it/Share, Roll back or Try as a player (Rigel M1). */
  ended?: boolean;
  now?: Date;
}> = ({ code, app, joinUrl, ended = false, now }) => {
  const [open, setOpen] = useState(false);
  const [focus, setFocus] = useState<number | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [msg, setMsg] = useState<Msg>(null);
  const listId = useId();
  const listRef = useRef<HTMLUListElement | null>(null);
  const a = app.versions;
  useEffect(() => {
    if (focus === null || !open) return;
    listRef.current?.querySelector<HTMLElement>(`[data-version="${focus}"]`)?.focus();
  }, [focus, open]);
  if (!a) {
    return app.error ? (
      <p className="text-[13px] text-zinc-400" data-made-error>
        {app.error}
      </p>
    ) : (
      <p className="flex items-center gap-2 text-[13px] text-zinc-400" data-made-loading>
        <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" />
        Reading the app's versions…
      </p>
    );
  }
  const full = madeView(a, now);
  const view: MadeView = ended ? { ...full, rows: [], checked: false, canRollBack: false, next: null } : full;
  const run = async (name: string, f: () => Promise<AppVersions | string>) => {
    setBusy(name);
    setMsg(null);
    try {
      const r = await f();
      if (typeof r === 'string') setMsg({ kind: 'ok', text: r });
      else app.set(r);
    } catch (e) {
      setMsg({ kind: 'error', text: e instanceof PocketApiError ? e.message : 'Something went wrong. Try again.' });
      void app.refresh();
    } finally {
      setBusy(null);
    }
  };
  const rollBack = view.canRollBack && view.live ? () => void run('roll-back', () => pocketApi.appRollback(code, view.live!.version)) : null;
  const see = (n: number) => {
    setOpen(true);
    setFocus(n);
  };
  const next = view.next;
  const sticker = view.checked ? (
    <Sticker tone="holo" size="sm" ariaLabel="Checked: this version passed kwant's check with pretend players and phones">
      Checked
    </Sticker>
  ) : null;
  return (
    <div className="flex flex-col gap-3" data-made>
      {view.rows.length > 0 && (
        <ul className="flex flex-col gap-2">
          {view.rows.map((r, i) => (
            <React.Fragment key={i}>
              {i === 0 && sticker ? (
                <li className={`${ROW_CLS} text-zinc-200`} data-made-row="live">
                  <FileCheck2 size={15} className={`${ICON} text-sky-300`} aria-hidden="true" />
                  <span className="min-w-0 flex-1">
                    <RowText row={r} />
                  </span>
                  <span className="shrink-0">{sticker}</span>
                </li>
              ) : (
                <RowLine row={r} onSee={see} onRollBack={rollBack} busy={busy !== null} />
              )}
            </React.Fragment>
          ))}
        </ul>
      )}
      {next && (
        <div className="flex flex-wrap gap-2">
          {next.action === 'check' ? (
            <button type="button" className={PRIMARY} disabled={busy !== null} onClick={() => void run('check', () => pocketApi.appCheck(code, next.version))} data-action="check">
              {busy === 'check' ? <Loader2 size={15} className="motion-safe:animate-spin" aria-hidden="true" /> : <FileCheck2 size={15} aria-hidden="true" />}
              Check it
            </button>
          ) : (
            <button type="button" className={PRIMARY} disabled={busy !== null} onClick={() => void run('share', () => pocketApi.appLive(code, next.version))} data-action="share">
              {busy === 'share' ? <Loader2 size={15} className="motion-safe:animate-spin" aria-hidden="true" /> : <Share2 size={15} aria-hidden="true" />}
              Share
            </button>
          )}
        </div>
      )}
      {view.live && joinUrl && !ended && (
        <div className="flex flex-col gap-1">
          <button type="button" className={`${GHOST} self-start`} onClick={() => openAsPlayer(joinUrl)} data-action="try-as-player">
            <ExternalLink size={16} aria-hidden="true" />
            Try as a player
          </button>
          <p className="text-[13px] leading-5 text-zinc-400 sm:text-meta">{TRY_LINE}</p>
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        {a.versions.length > 0 && (
          <button type="button" className={GHOST} aria-expanded={open} aria-controls={listId} onClick={() => setOpen((o) => !o)} data-action="versions">
            <History size={15} aria-hidden="true" />
            Versions
            <ChevronDown size={14} className={`transition-transform motion-reduce:transition-none ${open ? 'rotate-180' : ''}`} aria-hidden="true" />
          </button>
        )}
        {view.live && (
          <button
            type="button"
            className={GHOST}
            disabled={busy !== null}
            onClick={() =>
              void run('save', async () => {
                const k = await kitApi.save(code);
                return savedToast(k.title);
              })
            }
            data-action="save-kit"
          >
            {busy === 'save' ? <Loader2 size={15} className="motion-safe:animate-spin" aria-hidden="true" /> : <BookmarkPlus size={15} aria-hidden="true" />}
            Save as my kit
          </button>
        )}
      </div>
      {open && (
        <ul id={listId} ref={listRef} className="flex flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface-rail/60" aria-label="Versions" data-versions>
          {a.versions.map((v) => (
            <li key={v.version} tabIndex={-1} data-version={v.version} className="flex flex-col gap-1 px-3 py-2.5 outline-none focus-visible:ring-2 focus-visible:ring-sky-300 sm:flex-row sm:items-center sm:gap-3">
              <div className="min-w-0 flex-1">
                <p className={`text-[15px] sm:text-[13px] ${v.state === 'live' ? 'font-semibold text-zinc-50' : 'text-zinc-200'}`}>{versionLabel(v)}</p>
                {v.state === 'failed' && v.report !== ROLLED_BACK_REPORT && <p className="text-[13px] leading-5 text-zinc-400 sm:text-meta">{reasonOf(v.report)}</p>}
              </div>
              {v.state === 'live' && rollBack && (
                <button type="button" className={`${GHOST} self-start sm:self-auto`} disabled={busy !== null} onClick={rollBack} data-action="roll-back">
                  {busy === 'roll-back' ? <Loader2 size={15} className="motion-safe:animate-spin" aria-hidden="true" /> : <Undo2 size={15} aria-hidden="true" />}
                  Roll back
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {msg && (
        <p role={msg.kind === 'ok' ? 'status' : 'alert'} className={`flex items-start gap-2 text-[15px] sm:text-[13px] ${msg.kind === 'ok' ? 'text-ok' : 'text-bad'}`} data-made-msg={msg.kind}>
          {msg.kind === 'error' && <AlertTriangle size={15} className={ICON} aria-hidden="true" />}
          {msg.text}
        </p>
      )}
    </div>
  );
};
