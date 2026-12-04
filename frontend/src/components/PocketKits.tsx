// pa12 P3: My kits on the Pocket apps page, shown only while "Make your own" (`pocket_make`) is on. A kit is a saved
// copy of a made app (Save as my kit on its card) or a kit file someone else made (Import a kit file). Make a pocket
// copies a kit into a new pocket of the person's own as a draft; nothing goes live until its check passed and the
// person taps Share on that pocket's card (MadeCard below, since a pocket made here has no bot chat to hold one).
// Lin's routes: /api/pocket-kits (autonomy/pocket-apps/pa12/L8/impl.md "Routes").

import React, { useEffect, useRef, useState } from 'react';
import { AlertTriangle, Download, FilePlus2, Loader2, Package, Trash2, Upload } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { UndoNotice } from './UndoNotice';
import { useUndoableDelete } from '../undoDelete';
import { KIT_TOO_BIG, MAX_KIT_FILE_BYTES, PocketApiError, kitApi, pocketApi, type PocketCard, type SavedKit, type SavedKits } from '../pocketApi';
import { MadeChips, MadeSection, madeView, useMadeApp } from './results/PocketMade';
import { ShareButtons } from './PocketShareSheet';

const btnBase =
  'inline-flex items-center justify-center gap-1.5 rounded-xl font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300';
const btnQuiet = `${btnBase} border border-sky-700/70 bg-surface-raised text-zinc-100 hover:bg-surface-overlay`;
const btnSmall = `${btnQuiet} min-h-11 px-3 text-[14px] sm:min-h-9 sm:text-[13px]`;

/** "{n} of 50 kits" once the box is nearly full (the last 10). */
export const nearCap = (n: number, max: number) => (n >= max - 10 ? `${n} of ${max} kits` : null);
const DAY = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
const dayOf = (iso: string) => DAY.format(new Date(iso));

/** The join page of a pocket, as the box says it now (Wi-Fi first, then from anywhere). */
async function joinOf(code: string): Promise<string | null> {
  try {
    const r = await pocketApi.read(code);
    return r.join?.wifi_url ?? r.join?.anywhere_url ?? null;
  } catch {
    return null;
  }
}

/** A made pocket the person owns (made from a kit): its title, chips and the same controls as a bot's card. */
export const MadeCard: React.FC<{ pocket: PocketCard }> = ({ pocket }) => {
  const app = useMadeApp(pocket.code, true);
  const [join, setJoin] = useState<string | null>(null);
  const live = app.versions?.live ?? null;
  useEffect(() => {
    if (live === null) return;
    let on = true;
    void joinOf(pocket.code).then((u) => on && setJoin(u));
    return () => {
      on = false;
    };
  }, [pocket.code, live]);
  return (
    <section className="flex flex-col gap-3 rounded-2xl border border-sky-800 bg-surface-raised p-4 shadow-card" aria-label={`${pocket.title}, pocket app`} data-made-card={pocket.code}>
      <header className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="text-2xs font-semibold text-sky-300">Pocket app · Made</div>
          <h3 className="text-[17px] font-bold leading-6 text-zinc-50 sm:text-[15px]">{pocket.title}</h3>
        </div>
        {app.versions && <MadeChips view={madeView(app.versions)} />}
      </header>
      <MadeSection code={pocket.code} app={app} joinUrl={join} />
      {/* kg1b: Share and Try as a guest once a version is live; only these buttons are added (Iris owns the card's look). */}
      {live !== null && (
        <div className="flex flex-wrap gap-2" data-share-entry>
          <ShareButtons pocket={{ code: pocket.code, title: pocket.title, kit: pocket.kit, opens_at: pocket.opens_at }} className={btnSmall} />
        </div>
      )}
    </section>
  );
};

const KitRow: React.FC<{ kit: SavedKit; onMake: (k: SavedKit) => void; making: boolean; busy: boolean; onGone: () => void }> = ({ kit, onMake, making, busy, onGone }) => {
  const removal = useUndoableDelete(onGone);
  if (removal.gone) return null;
  if (removal.pending) return <UndoNotice as="li" text={`Deleted "${kit.title}". Pockets made from it keep their copy.`} onUndo={removal.undo} />;
  return (
    <li className="flex flex-col gap-2 rounded-2xl border border-hairline-strong bg-surface-raised px-3.5 py-3 sm:flex-row sm:items-center sm:gap-3" data-kit-id={kit.id}>
      <div className="flex min-w-0 flex-1 items-center gap-3">
        <span className="grid h-9 w-9 shrink-0 place-items-center rounded-xl bg-sky-500/20 text-sky-200" aria-hidden="true">
          <Package size={18} />
        </span>
        <div className="min-w-0">
          <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
            <span className="truncate text-[15px] font-bold text-zinc-50 sm:text-[14px]">{kit.title}</span>
            {kit.source === 'imported' && (
              <span className="kw-chip" data-chip="imported">
                <Upload size={12} aria-hidden="true" />
                Imported
              </span>
            )}
          </p>
          <p className="text-[13px] text-zinc-400 sm:text-[12px]">
            Version {kit.version} · {dayOf(kit.created_at)}
          </p>
        </div>
      </div>
      <div className="flex flex-wrap gap-2">
        <button type="button" className={btnSmall} disabled={busy} onClick={() => onMake(kit)} data-action="make-pocket">
          {making ? <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" /> : <FilePlus2 size={14} aria-hidden="true" />}
          Make a pocket
        </button>
        <a className={btnSmall} href={kitApi.fileUrl(kit.id)} download data-action="download" aria-label={`Download ${kit.title}`}>
          <Download size={14} aria-hidden="true" />
          Download
        </a>
        <button
          type="button"
          className={`${btnSmall} text-bad`}
          aria-label={`Delete ${kit.title}`}
          onClick={() => removal.start(() => kitApi.remove(kit.id))}
          data-action="delete-kit"
        >
          <Trash2 size={14} aria-hidden="true" />
          Delete
        </button>
      </div>
      {removal.error && (
        <p role="alert" className="text-[13px] text-bad sm:basis-full">
          Couldn’t delete it: {removal.error}
        </p>
      )}
    </li>
  );
};

export const MyKits: React.FC<{ onMade?: (p: PocketCard) => void }> = ({ onMade }) => {
  const [list, setList] = useState<SavedKits | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [making, setMaking] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [msg, setMsg] = useState<{ kind: 'ok' | 'error'; text: string } | null>(null);
  const [made, setMade] = useState<PocketCard[]>([]);
  const file = useRef<HTMLInputElement | null>(null);
  const load = async () => {
    try {
      setList(await kitApi.list());
      setFailed(null);
    } catch (e) {
      setFailed(e instanceof PocketApiError ? e.message : 'Couldn’t read your kits.');
    }
  };
  useEffect(() => {
    void load();
  }, []);
  const make = async (k: SavedKit) => {
    setMaking(k.id);
    setMsg(null);
    try {
      const r = await kitApi.makePocket(k.id);
      setMade((m) => [r.pocket, ...m.filter((p) => p.code !== r.pocket.code)]);
      onMade?.(r.pocket);
    } catch (e) {
      setMsg({ kind: 'error', text: e instanceof PocketApiError ? e.message : 'Something went wrong. Try again.' });
    } finally {
      setMaking(null);
    }
  };
  const pick = async (f: File | undefined) => {
    if (file.current) file.current.value = '';
    if (!f) return;
    setMsg(null);
    // The size check happens here, before any upload; every other refusal is the server's one sentence, as is.
    if (f.size > MAX_KIT_FILE_BYTES) {
      setMsg({ kind: 'error', text: KIT_TOO_BIG });
      return;
    }
    setImporting(true);
    try {
      const k = await kitApi.import(await f.text());
      setMsg({ kind: 'ok', text: `Imported "${k.title}". Make a pocket from it to check it.` });
      await load();
    } catch (e) {
      setMsg({ kind: 'error', text: e instanceof PocketApiError ? e.message : 'Something went wrong. Try again.' });
    } finally {
      setImporting(false);
    }
  };
  const cap = list ? nearCap(list.kits.length, list.max) : null;
  return (
    <section aria-labelledby="pocket-kits" className="space-y-2.5" data-my-kits>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="pocket-kits" className="text-[12px] font-semibold uppercase tracking-wider text-zinc-400">
          My kits
          {cap && <span className="ml-2 font-normal normal-case tracking-normal text-zinc-400" data-kit-cap>{cap}</span>}
        </h2>
        <label className={`${btnSmall} cursor-pointer has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-sky-300 ${importing ? 'pointer-events-none opacity-50' : ''}`} data-action="import">
          {importing ? <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" /> : <Upload size={14} aria-hidden="true" />}
          Import a kit file
          <input ref={file} type="file" accept=".json,application/json" className="sr-only" disabled={importing} onChange={(e) => void pick(e.currentTarget.files?.[0])} data-kit-file />
        </label>
      </div>
      {msg && (
        <p role={msg.kind === 'ok' ? 'status' : 'alert'} className={`flex items-start gap-2 text-[14px] sm:text-[13px] ${msg.kind === 'ok' ? 'text-ok' : 'text-bad'}`} data-kits-msg={msg.kind}>
          {msg.kind === 'error' && <AlertTriangle size={15} className="mt-0.5 shrink-0" aria-hidden="true" />}
          {msg.text}
        </p>
      )}
      {made.length > 0 && (
        <div className="space-y-3" data-made-from-kit>
          {made.map((p) => (
            <MadeCard key={p.code} pocket={p} />
          ))}
        </div>
      )}
      {list === null ? (
        failed ? (
          <p className="text-[14px] text-zinc-400" data-kits-error>
            {failed}
          </p>
        ) : (
          <div className="h-[64px] rounded-2xl border border-hairline bg-surface-raised" aria-hidden="true" />
        )
      ) : list.kits.length === 0 ? (
        <div className="flex items-center gap-3 rounded-2xl border border-dashed border-hairline-strong px-4 py-4" data-kits-empty>
          <ModernAvatar role="tally" name="tally" size={28} modelBadge={false} face="plain" />
          <p className="text-[15px] text-zinc-200 sm:text-[14px]">No kits yet. Save a made app from its card, or import a kit file someone sent you.</p>
        </div>
      ) : (
        <ul className="grid gap-2.5" data-kits>
          {list.kits.map((k) => (
            <KitRow key={k.id} kit={k} onMake={(x) => void make(x)} making={making === k.id} busy={making !== null} onGone={() => void load()} />
          ))}
        </ul>
      )}
    </section>
  );
};
