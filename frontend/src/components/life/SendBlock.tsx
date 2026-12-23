// kwant Life G1o (onboarding spec §5.7.5; design.md, mockups 13-send-*): the send block on a Prep card. It shows
// exactly what goes out and every address in full, sends on one tap, and holds it 10 seconds for Undo. Nothing here
// approves on its own: only the Send button does, once, with the hash of the text on screen. Subject, body, names and
// addresses come from outside, so they are plain text only: no links, no HTML, no Markdown.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { AlarmClock, CalendarPlus, Check, Eye, Mail, Pencil, RefreshCw, Send, TriangleAlert, Undo2, UserPlus, UserX } from 'lucide-react';
import { useAfterRender } from '../../focusAfterRender';
import { lifeApi } from '../../life/prepCard';
import type { PrepCard } from '../../life/prepTypes';
import { SAY, SendError, checkFirst, everyone, failedText, isNew, kept, sendApi, whenText, whoText, type SendView } from '../../life/sendCard';
import { BadMsg } from './onboarding/ui';
import { reduceMotion } from './PrepSheets';

/** How long a newly shown draft ignores Send: a tap that was already on its way was meant for what stood there before. */
const ARM_MS = 800;
const HOLD_S = 10;

export interface SendBlockProps {
  card: PrepCard;
  sendId: string;
  /** The Prep card's own header, with this block's pill in it. */
  head: (pill?: React.ReactNode) => React.ReactNode;
  /** The card's other lines, shown above the draft. */
  lines?: React.ReactNode;
  /** What else the tap says yes to. Hidden once that yes was given: Undo takes back the message only. */
  alsoYes?: React.ReactNode;
  /** The card has other steps too. */
  others?: boolean;
  notNow?: React.ReactNode;
  /** The way out once the yes was given and undone, when Not now is no longer an answer. */
  dontSend?: React.ReactNode;
  /** The Prep card's button row: the first one is the main one. */
  actions: (first: React.ReactNode, rest: React.ReactNode[], wide?: boolean) => React.ReactNode;
  /** Focus the card, only when focus would otherwise be lost. */
  keepFocus: (target?: () => HTMLElement | null | undefined) => void;
  /** The server's card, read again after a refusal or once the send went out. */
  onCard: (card: PrepCard) => void;
  /** Part 2: opens the edit form on this draft. There is no Edit button without it. */
  onEdit?: (send: SendView) => void;
  /** Opens the Google sign-in. There is no Reconnect button without it. */
  onReconnect?: () => void;
  /** Today's one live region. When set, the block says everything there and has none of its own. */
  onAnnounce?: (text: string) => void;
  /** A tap is being answered, a send is under way, or the card just said something the person should get to read. */
  onBusy?: (busy: boolean) => void;
  /** Whether the message itself waits for the person: not while it is going out. Null while that isn't known here. */
  onNeedsYou?: (needs: boolean | null) => void;
  /** It went out while the person was here; `text` says to whom. */
  onSent?: (text: string) => void;
  armMs?: number;
  pollMs?: number;
}

/** A tap refused for a reason that stays until something else changes. */
type Stop = { why: 'reconnect' | 'cap' | 'no_route' | 'expired' | 'gone'; id: string; day: string };
const today = () => new Date().toDateString();

// The label is in rem and may wrap: with large text the value moves under it instead of running into it.
const Row: React.FC<{ name: string; children: React.ReactNode }> = ({ name, children }) => (
  <div className="flex flex-wrap gap-x-3 border-b border-hairline py-2 text-ui">
    <dt className="w-16 shrink-0 text-muted">{name}</dt>
    <dd className="m-0 min-w-0 flex-[1_1_10rem] text-ink">{children}</dd>
  </div>
);

const Addresses: React.FC<{ view: SendView; list: string[] }> = ({ view, list }) => (
  <ul className="flex flex-col gap-1.5">
    {list.map((a, i) => (
      <li key={i} className="flex flex-wrap items-center gap-x-2 gap-y-1" data-send-address>
        <bdi className="min-w-0 [overflow-wrap:anywhere]">{a}</bdi>
        {isNew(view, a) && (
          <span className="kw-chip kw-chip-warn max-w-full">
            <UserPlus size={12} aria-hidden="true" />
            New to you
          </span>
        )}
      </li>
    ))}
  </ul>
);

const Plain: React.FC<{ children: string }> = ({ children }) => (
  <span dir="auto" className="[overflow-wrap:anywhere]">
    {children}
  </span>
);

/** What goes out, whole: nothing is cut, folded or turned into a link. */
const Content: React.FC<{ view: SendView }> = ({ view }) => {
  const e = view.event;
  return (
    <div data-send-content>
      <dl className="mt-3 border-t border-hairline">
        {e ? (
          <>
            <Row name="Event">{e.title.trim() ? <Plain>{e.title}</Plain> : <span className="text-muted">No name</span>}</Row>
            <Row name="When">{whenText(e)}</Row>
            {e.place?.trim() ? (
              <Row name="Where">
                <Plain>{e.place}</Plain>
              </Row>
            ) : null}
            {e.guests.length > 0 && (
              <Row name="Guests">
                <Addresses view={view} list={e.guests} />
              </Row>
            )}
          </>
        ) : (
          <>
            {view.to.length > 0 && (
              <Row name="To">
                <Addresses view={view} list={view.to} />
              </Row>
            )}
            {view.cc.length > 0 && (
              <Row name="Cc">
                <Addresses view={view} list={view.cc} />
              </Row>
            )}
            <Row name="Subject">{view.subject.trim() ? <Plain>{view.subject}</Plain> : <span className="text-muted">No subject</span>}</Row>
          </>
        )}
      </dl>
      {!e && (
        <div dir="auto" data-send-body className="mt-3 whitespace-pre-wrap rounded-[var(--kw-r-md)] bg-sunken px-3.5 py-3 text-ui text-ink [overflow-wrap:anywhere]">
          {view.body.trim() ? view.body : <span className="text-muted">No message</span>}
        </div>
      )}
      {view.dropped > 0 && (
        <p className="mt-3 flex items-start gap-2 text-meta text-ink2" data-send-dropped>
          <UserX size={14} aria-hidden="true" className="mt-0.5 shrink-0 text-warn" />
          {`I left out ${view.dropped === 1 ? '1 address' : `${view.dropped} addresses`}. ${e ? 'Invites only go' : 'Mail only goes'} to your people, the sender, or who you type.`}
        </p>
      )}
    </div>
  );
};

const Hint: React.FC<{ icon: React.ReactNode; warn?: boolean; data?: string; children: React.ReactNode }> = ({ icon, warn, data, children }) => (
  <p className={`mt-3 flex items-start gap-2 text-meta ${warn ? 'text-ink2' : 'text-muted'}`} data-send-hint={data}>
    <span className={`mt-0.5 shrink-0 ${warn ? 'text-warn' : ''}`}>{icon}</span>
    <span className="min-w-0">{children}</span>
  </p>
);

const Warn: React.FC<{ icon: React.ReactNode; head: string; why?: string; data: string; action?: string; onAction?: () => void; busy?: boolean }> = ({ icon, head, why, data, action, onAction, busy }) => (
  <div className="kw-msg kw-msg--warn mt-3" data-problem={data}>
    <span className="kw-msg-icon">{icon}</span>
    <div className="kw-msg-body">
      <p className="kw-msg-head">{head}</p>
      {why ? <p className="kw-msg-why">{why}</p> : null}
    </div>
    {action && onAction ? (
      <button type="button" className="kw-msg-act kw-focus" aria-disabled={busy || undefined} onClick={onAction} onKeyDown={noRepeat}>
        {action}
      </button>
    ) : null}
  </div>
);

/** A key held down is one press, not thirty. */
const noRepeat = (e: React.KeyboardEvent) => {
  if (e.repeat && (e.key === 'Enter' || e.key === ' ')) e.preventDefault();
};

export const SendBlock: React.FC<SendBlockProps> = ({ card, sendId, head, lines, alsoYes, others = false, notNow, dontSend, actions, keepFocus, onCard, onEdit, onReconnect, onAnnounce, onBusy, onNeedsYou, onSent, armMs = ARM_MS, pollMs = 1000 }) => {
  const [id, setId] = useState(sendId);
  const [view, setView] = useState<SendView | null>(null);
  const [load, setLoad] = useState<'loading' | 'ok' | 'failed'>('loading');
  const [note, setNote] = useState('');
  const [stop, setStop] = useState<Stop | null>(null);
  const [busy, setBusy] = useState<null | 'send' | 'undo' | 'again' | 'file'>(null);
  const [armed, setArmed] = useState('');
  const [lost, setLost] = useState(false);
  /** Looks again a few times after a Send tap that got no answer: the server may have taken it all the same. */
  const [recheck, setRecheck] = useState(0);
  const [live, setOwnLive] = useState('');
  const setLive = onAnnounce ?? setOwnLive;
  const [now, setNow] = useState(() => Date.now());
  const skew = useRef(0);
  const seq = useRef(0);
  const fails = useRef(0);
  /** The tap being answered, by number, or 0. */
  const inFlight = useRef(0);
  const taps = useRef(0);
  const acted = useRef(false);
  const gone = useRef(false);
  const shown = useRef<SendView | null>(null);
  const undoRef = useRef<HTMLButtonElement>(null);
  /** The card as it was at the Send tap: the server starts its other steps then, and Undo doesn't stop them. */
  const tapped = useRef<{ version: number; others: boolean } | null>(null);
  /** The card version whose yes was given. Its other steps and Not now aren't offered again, whatever a late read says. */
  const [yesAt, setYesAt] = useState<number | null>(null);
  /** The draft on this card now: an answer about any other one is out of date. */
  const idNow = useRef(sendId);
  const afterRender = useAfterRender();

  const show = useCallback((v: SendView | null) => {
    shown.current = v;
    setView(v);
  }, []);

  /** Reads the draft. A newer read, or an answer to a tap, makes an older one count for nothing. */
  const read = useCallback(
    async (which: string, quiet = false): Promise<SendView | null> => {
      const n = ++seq.current;
      try {
        const got = await sendApi.read(which);
        if (gone.current || n !== seq.current) return null;
        const was = shown.current;
        if (was?.state === 'draft' && got.view.state === 'draft' && was.id === got.view.id && was.hash !== got.view.hash) setNote(SAY.changedDraft);
        skew.current = got.skew;
        fails.current = 0;
        setLost(false);
        setNow(Date.now());
        show(got.view);
        setLoad('ok');
        return got.view;
      } catch {
        if (gone.current || n !== seq.current) return null;
        if (quiet) {
          fails.current += 1;
          if (fails.current >= 3) setLost(true);
        } else {
          show(null); // No draft on screen, so no Send either.
          setLoad('failed');
        }
        return null;
      }
    },
    [show],
  );

  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);

  /** Moves to another draft: the old one leaves the screen at once, so no tap can land on it. */
  const follow = useCallback(
    (next: string, say = '') => {
      idNow.current = next;
      setId(next);
      setNote(say);
      setRecheck(0);
      setLoad('loading');
      return read(next);
    },
    [read],
  );

  // The card names a newer draft (another device, or the server made one). An unchanged card keeps the draft we follow.
  const lastProp = useRef('');
  useEffect(() => {
    if (lastProp.current === sendId) return;
    const first = lastProp.current === '';
    lastProp.current = sendId;
    if (first) void read(sendId);
    else if (sendId !== idNow.current) void follow(sendId);
  }, [sendId, follow, read]);

  // The card was read again (Today heard that something moved): look at the draft again too.
  const lastCard = useRef(card);
  useEffect(() => {
    if (lastCard.current === card) return;
    lastCard.current = card;
    // The daily limit is over the next day; the others are for the server to say again.
    setStop((s) => (s && (s.why === 'gone' || s.why === 'reconnect' || (s.why === 'cap' && s.day !== today())) ? null : s));
    const v = shown.current;
    if (!inFlight.current && v?.state !== 'sent') void read(idNow.current, !!v && v.state !== 'draft');
  }, [card, read]);

  const reloadCard = useCallback(async () => {
    const next = await lifeApi.read(card.moment_id).catch(() => null);
    if (next && !gone.current) onCard(next);
    return next;
  }, [card.moment_id, onCard]);

  const state = view?.state ?? null;
  const settled = load === 'ok';
  const expired = state === 'expired' || (state === 'draft' && stop?.why === 'expired' && stop.id === id);
  const draft = settled && state === 'draft' && !expired;
  const stopped = stop && stop.id === id ? stop.why : null;
  const noRoute = draft && (view!.route === 'none' || stopped === 'no_route');
  const noOne = draft && !view!.event && everyone(view!).length === 0;
  const canSend = draft && !noRoute && !noOne && stopped !== 'cap' && stopped !== 'gone';

  // A draft that just came on screen can't be sent for a moment (derived from its own text, so there is no gap).
  const key = canSend ? `${view!.id}:${view!.hash}` : '';
  useEffect(() => {
    if (!key) return;
    const t = window.setTimeout(() => setArmed(key), armMs);
    return () => window.clearTimeout(t);
  }, [key, armMs]);
  const ready = canSend && armed === key;

  // The countdown, from the server's own time.
  const until = state === 'held' && view?.send_at ? Date.parse(view.send_at) - skew.current : NaN;
  useEffect(() => {
    if (state !== 'held') return;
    setNow(Date.now());
    const t = window.setInterval(() => setNow(Date.now()), 250);
    // On the dot at the end, so Undo never stays a moment too long.
    const end = Number.isFinite(until) ? window.setTimeout(() => setNow(Date.now()), Math.max(0, until - Date.now()) + 1) : 0;
    return () => {
      window.clearInterval(t);
      window.clearTimeout(end);
    };
  }, [state, until]);
  const secs = Number.isFinite(until) ? Math.min(HOLD_S, Math.max(0, Math.ceil((until - now) / 1000))) : 0;
  const canUndo = state === 'held' && secs > 0;

  // Said out loud at the milestones only, never every second.
  const phase = state === 'held' ? (secs > 5 ? 'held' : secs > 0 ? 'five' : 'going') : state === 'sending' ? 'going' : (state ?? '');
  const saidPhase = useRef('');
  useEffect(() => {
    if (!view || saidPhase.current === `${view.id}:${phase}`) return;
    const before = saidPhase.current;
    saidPhase.current = `${view.id}:${phase}`;
    if (phase === 'held') setLive(`${sendingText(view)}. ${secs} seconds to undo.`);
    else if (phase === 'five') setLive(before === `${view.id}:held` ? '5 seconds left to undo.' : `${sendingText(view)}. ${secs} seconds to undo.`);
    else if (phase === 'going') setLive('Going out now.');
    else if (phase === 'sent' && before) {
      setLive(sentText(view));
      onSent?.(sentText(view));
    }
    // An Undo that worked but whose answer was lost is only seen here.
    else if (phase === 'cancelled' && before) setLive(SAY.undoneOnly);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, phase]);

  // Undo went away under the person's finger: keep their place on the card.
  useEffect(() => {
    if (acted.current && !canUndo && (phase === 'going' || phase === 'sent') && document.activeElement === document.body) keepFocus();
  }, [canUndo, phase, keepFocus]);

  // After the hold, look until it ends. One look at a time, so a slow answer is never thrown away for the next one.
  const waiting = state === 'held' || state === 'sending';
  const pausing = busy === 'undo' || busy === 'again';
  useEffect(() => {
    if (pausing || !(waiting || busy === 'send' || recheck > 0)) return;
    let off = false;
    let t = 0;
    const from = Number.isFinite(until) ? until : Date.now();
    const tick = async () => {
      await read(id, waiting || busy === 'send');
      if (off) return;
      if (!waiting && recheck > 0) return setRecheck((n) => n - 1);
      t = window.setTimeout(tick, Date.now() - from > 30_000 ? pollMs * 3 : pollMs);
    };
    const first = waiting ? (Number.isFinite(until) ? Math.max(0, until - Date.now()) + pollMs / 4 : 0) : pollMs * 2;
    t = window.setTimeout(tick, first);
    return () => {
      off = true;
      window.clearTimeout(t);
    };
  }, [waiting, pausing, busy, recheck, until, id, pollMs, read]);

  const underWay = !!busy || waiting || (!!note && !!view && state !== 'sent');
  useEffect(() => {
    onBusy?.(underWay);
    return () => onBusy?.(false);
  }, [underWay, onBusy]);

  // A cancelled draft is replaced by another one: until that is on screen, the card's own state counts.
  const needsYou = !state || state === 'cancelled' ? null : !(waiting || state === 'sent');
  useEffect(() => {
    onNeedsYou?.(needsYou);
    return () => onNeedsYou?.(null);
  }, [needsYou, onNeedsYou]);

  // The tap was taken, even when its answer got lost: from here on the card's yes is given.
  useEffect(() => {
    if (tapped.current && state && state !== 'draft' && state !== 'expired' && state !== 'cancelled') setYesAt(tapped.current.version);
  }, [state]);

  // It went out: the card is read again, once, and moves to Done when the server says so.
  const before = useRef<string>('');
  const reloaded = useRef('');
  useEffect(() => {
    const was = before.current;
    before.current = state ?? '';
    if (!settled || !view || reloaded.current === view.id) return;
    // A cancelled draft was undone or replaced somewhere else: the card knows which one counts now.
    if ((state === 'sent' && was && was !== 'sent') || state === 'cancelled') {
      reloaded.current = view.id;
      void reloadCard();
    }
  }, [settled, state, view, reloadCard]);

  // ── The taps ──────────────────────────────────────────────────────────────────────────────────

  /** One tap, one request: nothing else starts until this one is answered. */
  const once = async (what: NonNullable<typeof busy>, fn: () => Promise<void>) => {
    // Undo may overtake a Send tap whose answer is still on its way, once the draft itself says it is held.
    if (inFlight.current && !(what === 'undo' && busy === 'send')) return;
    const tap = ++taps.current;
    inFlight.current = tap;
    acted.current = true;
    seq.current += 1;
    setBusy(what);
    setNote('');
    try {
      await fn();
    } finally {
      if (inFlight.current === tap) {
        inFlight.current = 0;
        if (!gone.current) setBusy(null);
      }
    }
  };
  const codeOf = (e: unknown) => (e instanceof SendError ? e : new SendError(0, 'network'));

  const send = (e: React.MouseEvent) => {
    // `view` is the draft this button was drawn with, so its hash is the hash of the text on screen.
    const v = view;
    if (!ready || !v || e.detail > 1) return;
    setStop(null);
    setRecheck(0);
    tapped.current = { version: card.version, others };
    void once('send', async () => {
      try {
        const at = await sendApi.approve(v.id, v.hash, card.version);
        if (gone.current) return;
        if (!at) await read(v.id);
        else if (shown.current?.id === v.id && shown.current.state === 'draft') {
          seq.current += 1;
          show({ ...v, state: 'held', send_at: at });
          setNow(Date.now());
        }
        afterRender(() => undoRef.current?.focus());
      } catch (err) {
        if (gone.current || idNow.current !== v.id) return;
        await refused(codeOf(err), v);
      }
    });
  };

  const refused = async (err: SendError, v: SendView) => {
    const halt = (why: Stop['why']) => setStop({ why, id: v.id, day: today() });
    if (err.status === 409 && err.code === 'no_route') return halt('no_route');
    if (err.status === 409 && err.code === 'reconnect') return halt('reconnect');
    if (err.status === 429) return halt('cap');
    if (err.status === 410) return halt('expired');
    if (err.code === 'person') return setNote(SAY.person);
    if (err.status === 409 || err.status === 400) {
      // The card or its draft moved on: show both as they are now. A new tap, on the new text, is needed.
      const fresh = await reloadCard();
      if (err.code === 'state' && !fresh) halt('gone');
      const next = shown.current?.id === v.id ? await read(v.id) : shown.current;
      if (!next || next.state === 'draft') setNote(SAY.changedCard);
      keepFocus();
      return;
    }
    // No answer, or the server stumbled: say only what the draft itself says now.
    const next = await read(v.id);
    if (next?.state === 'draft') {
      setNote(SAY.sendLost);
      setRecheck(6);
    }
  };

  const undo = (e: React.MouseEvent) => {
    const v = view;
    if (!v || !canUndo || e.detail > 1) return;
    void once('undo', async () => {
      try {
        const next = await sendApi.undo(v.id);
        if (gone.current) return;
        // The yes this Undo leaves standing: from this tap, or from one before a reload. A card that changed since then
        // waits for a new yes, so nothing of it goes ahead.
        const yes = tapped.current ?? (card.state === 'ready' ? null : { version: card.version, others });
        const stands = yes && !(card.state === 'ready' && card.version > yes.version) ? yes : null;
        const say = !next ? SAY.undoneOnly : stands?.others ? SAY.undoneOthers : SAY.undone;
        if (stands) setYesAt(stands.version);
        setLive(say);
        if (next) {
          await follow(next, say);
          void reloadCard();
        } else {
          // No new draft to show: this one is over, which reads the card again too.
          show({ ...v, state: 'cancelled', send_at: null });
          setNote(say);
        }
        keepFocus();
      } catch (err) {
        if (gone.current) return;
        const c = codeOf(err);
        const got = await read(v.id, true);
        const end = got?.state ?? shown.current?.state;
        if (got?.state === 'sent') setNote(SAY.wentOut);
        else if (c.status !== 409) setNote(end === 'held' ? SAY.undoLost : '');
        else if (end === 'held' || end === 'sending') {
          setNote(SAY.tooLate);
          setLive(SAY.tooLate);
        }
      }
    });
  };

  const again = () => {
    const v = view;
    if (!v) return;
    void once('again', async () => {
      try {
        const next = await sendApi.again(v.id);
        if (gone.current) return;
        if (!next) await read(v.id);
        else {
          const got = await follow(next);
          // The server can hand back the same draft while its time is up but it isn't cleared yet.
          if (next === v.id && got?.state === 'draft' && stop?.why === 'expired') setNote(SAY.stillOld);
          else if (got?.state === 'draft') setLive('Here it is again. Nothing goes out until you tap Send.');
        }
        keepFocus();
      } catch (err) {
        if (gone.current) return;
        const c = codeOf(err);
        if (c.code === 'already_sent') {
          setNote(SAY.wentOut);
          await read(v.id, true);
        } else if (c.status === 409 || c.status === 404) {
          setStop({ why: 'gone', id: v.id, day: today() });
          void reloadCard();
          keepFocus();
        } else setNote(SAY.againLost);
      }
    });
  };

  const openMail = () => {
    const v = view;
    if (!v) return;
    void once('file', async () => {
      const href = await sendApi.mailto(v.id).catch(() => null);
      if (gone.current) return;
      if (!href) return setNote(SAY.mailFailed);
      const a = document.createElement('a');
      a.href = href;
      a.click();
      setNote(SAY.mailOpen);
      setLive(SAY.mailOpen);
    });
  };
  const saveFile = () => {
    const v = view;
    if (!v) return;
    void once('file', async () => {
      const blob = await sendApi.ics(v.id).catch(() => null);
      if (gone.current) return;
      if (!blob) return setNote(SAY.fileFailed);
      const href = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = href;
      a.download = 'kwant-invite.ics';
      document.body.appendChild(a);
      a.click();
      a.remove();
      window.setTimeout(() => URL.revokeObjectURL(href), 1000);
      setNote(SAY.fileSaved);
      setLive(SAY.fileSaved);
    });
  };

  // ── What's on screen ──────────────────────────────────────────────────────────────────────────

  const wrap = (data: string, body: React.ReactNode, pill?: React.ReactNode, withLines = true) => (
    <div data-send-state={data} aria-busy={data === 'loading' || undefined}>
      {head(pill)}
      {withLines ? lines : null}
      {body}
      {onAnnounce ? null : (
        <p className="sr-only" role="status" data-send-live>
          {live}
        </p>
      )}
    </div>
  );
  // Undo worked: that is news, not a warning.
  const undone = note === SAY.undone || note === SAY.undoneOthers || note === SAY.undoneOnly;
  // The draft can move on after a line was written: "nothing went out" holds only while it is a draft, and "tap it again"
  // only while Undo is there to tap.
  const stale = ((note === SAY.sendLost || note === SAY.person) && state !== 'draft') || (note === SAY.undoLost && !canUndo);
  const noteLine = note && !stale ? (
    <Hint icon={undone ? <Undo2 size={14} aria-hidden="true" /> : <Eye size={14} aria-hidden="true" />} warn={!undone} data="note">
      {note}
    </Hint>
  ) : null;

  if (stopped === 'gone')
    return wrap(
      'gone',
      <Hint icon={<Check size={14} aria-hidden="true" />} data="gone">
        This one isn’t waiting to go out anymore.
      </Hint>,
    );
  if (load === 'failed')
    return wrap('error', <div className="mt-3"><BadMsg head="I couldn’t load this message" why="Check your connection, then try again." action="Try again" onAction={() => { acted.current = true; setLoad('loading'); void read(id).then(() => keepFocus()); }} data="load" /></div>);
  if (!view || !settled)
    return wrap(
      'loading',
      <p className="mt-3 flex items-center gap-2 text-meta text-muted">
        <span className="kw-ob-spin" aria-hidden="true" />
        Getting the draft
      </p>,
    );

  if (state === 'sent')
    return wrap(
      'sent',
      <div className="mt-3 flex items-start gap-3 rounded-[var(--kw-r-md)] bg-sunken px-3.5 py-3">
        <span aria-hidden="true" className="grid h-6 w-6 shrink-0 place-items-center rounded-full bg-ok-soft text-ok">
          <Check size={14} />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-ui font-semibold text-ink">{view.event ? (everyone(view).length ? 'Invite sent' : 'Added to your calendar') : 'Sent'}</p>
          {everyone(view).map((a, i) => (
            <p key={i} className="text-meta text-muted" data-send-address>
              <bdi className="[overflow-wrap:anywhere]">{a}</bdi>
            </p>
          ))}
          {/* An Undo that came too late is answered by what the draft itself says: it went out. */}
          {note === SAY.wentOut || note === SAY.tooLate ? <p className="mt-1 text-meta text-ink2" data-send-hint="note">{SAY.wentOut}</p> : null}
        </div>
      </div>,
      undefined,
      false,
    );

  if (state === 'held' || state === 'sending')
    return wrap(
      state,
      <>
        <Content view={view} />
        {noteLine}
        {lost ? <Warn icon={<TriangleAlert size={16} aria-hidden="true" />} head={SAY.lost} data="lost" action="Try again" onAction={() => void read(id, true)} /> : null}
        <div className="mt-4 flex flex-wrap items-center justify-end gap-3 rounded-[var(--kw-r-md)] bg-sunken px-3.5 py-2.5">
          <Ring secs={secs} left={canUndo ? until - now : 0} />
          {/* In rem, so with large text Undo moves under the words instead of squeezing them. */}
          <div className="min-w-0 flex-1 basis-[4.5rem]">
            <p className="text-ui font-semibold text-ink [overflow-wrap:anywhere]">{sendingText(view)}</p>
            <p className="text-meta tabular-nums text-muted" data-send-countdown>
              {canUndo ? `Goes out in ${secs} s` : 'Going out now'}
            </p>
          </div>
          {canUndo && (
            <button ref={undoRef} type="button" className="kw-button kw-button-quiet kw-button-edge shrink-0" aria-disabled={busy === 'undo' || undefined} onClick={undo} onKeyDown={noRepeat}>
              Undo
            </button>
          )}
        </div>
      </>,
    );

  if (state === 'cancelled')
    return wrap(
      'cancelled',
      <>
        {noteLine}
        {note === SAY.undoneOnly ? null : (
          <Warn icon={<RefreshCw size={16} aria-hidden="true" />} head="There’s a newer draft of this" why="This one didn’t go out." data="replaced" action="Show it" onAction={again} busy={busy === 'again'} />
        )}
      </>,
    );

  if (state === 'failed' || state === 'unknown' || expired) {
    const f = failedText(view);
    const reconnect = state === 'failed' && f.reconnect && onReconnect;
    return wrap(
      expired ? 'expired' : state!,
      <>
        <Content view={view} />
        {expired ? (
          <Warn icon={<AlarmClock size={16} aria-hidden="true" />} head="This draft waited too long" why="It didn’t go out. I can bring it back for you to check." data="expired" action="Bring it back" onAction={again} busy={busy === 'again'} />
        ) : (
          <div className="mt-3">
            {state === 'unknown' ? (
              <BadMsg head="I couldn’t tell if it went out" why={checkFirst(view)} action="Back to draft" onAction={again} data="unknown" />
            ) : reconnect ? (
              <BadMsg head={f.head} why={f.why} action="Reconnect" onAction={onReconnect} data="failed" />
            ) : (
              <BadMsg head={f.head} why={f.why} action="Back to draft" onAction={again} data="failed" />
            )}
          </div>
        )}
        {state === 'failed' && (f.file || reconnect) ? (
          <div className="mt-3 flex flex-wrap gap-2">
            {f.file && (
              <button type="button" className="kw-button kw-button-quiet kw-button-edge" onClick={saveFile}>
                <CalendarPlus size={16} aria-hidden="true" />
                Add to my calendar
              </button>
            )}
            {reconnect && (
              <button type="button" className="kw-button kw-button-quiet kw-button-edge" onClick={again}>
                Back to draft
              </button>
            )}
          </div>
        ) : null}
        {note === SAY.tooLate ? null : noteLine}
      </>,
    );
  }

  // A draft.
  const invite = !!view.event;
  const byHand = noRoute || noOne || stopped === 'cap';
  // A newer version of the card that waits for a yes is a new question.
  const yesGiven = yesAt !== null && card.version <= yesAt;
  const first = byHand ? (
    <button type="button" className="kw-button kw-button-primary w-full sm:w-auto" aria-disabled={busy === 'file' || undefined} onClick={invite ? saveFile : openMail}>
      {invite ? <CalendarPlus size={16} aria-hidden="true" /> : <Mail size={16} aria-hidden="true" />}
      {invite ? 'Add to my calendar' : 'Open in my mail app'}
    </button>
  ) : (
    <button type="button" className="kw-button kw-button-primary w-full sm:w-auto" data-send-now aria-disabled={!ready || busy === 'send' || undefined} onClick={send} onKeyDown={noRepeat}>
      <Send size={16} aria-hidden="true" />
      {busy === 'send' ? 'Sending' : 'Send'}
    </button>
  );
  const rest = [
    onEdit ? (
      <button key="e" type="button" className="kw-button kw-button-quiet kw-button-edge w-full sm:w-auto" onClick={() => onEdit(view)}>
        <Pencil size={16} aria-hidden="true" />
        Edit
      </button>
    ) : null,
    notNow && !yesGiven ? <React.Fragment key="n">{notNow}</React.Fragment> : null,
    dontSend && (yesGiven || card.state !== 'ready') ? <React.Fragment key="d">{dontSend}</React.Fragment> : null,
  ].filter(Boolean) as React.ReactNode[];

  return wrap(
    'draft',
    <>
      <Content view={view} />
      {stopped === 'cap' ? (
        <Warn
          icon={<Mail size={16} aria-hidden="true" />}
          head="That’s a lot for today"
          why={invite ? 'I’ve sent all I can today. Add this one yourself, or come back to it tomorrow.' : 'I’ve sent all I can today. Send this one yourself, or come back to it tomorrow.'}
          data="cap"
        />
      ) : noRoute ? (
        <Hint icon={invite ? <CalendarPlus size={14} aria-hidden="true" /> : <Mail size={14} aria-hidden="true" />} data="no-route">
          {invite ? 'Add it to your own calendar, then invite your guests from there.' : 'Your mail app sends this one. Free, no account.'}
        </Hint>
      ) : noOne ? (
        <Hint icon={<UserX size={14} aria-hidden="true" />} warn data="no-one">
          I don’t have an address for this one yet. Open it in your mail app and add it there.
        </Hint>
      ) : (
        <Hint icon={invite ? <CalendarPlus size={14} aria-hidden="true" /> : <Mail size={14} aria-hidden="true" />} data="from">
          {invite
            ? `${everyone(view).length ? 'Your guests get an invite from your Google Calendar.' : 'It goes into your Google Calendar.'} Nothing goes out until you tap Send.`
            : 'From your Gmail. Plain text, no attachments. Nothing goes out until you tap Send.'}
        </Hint>
      )}
      {stopped === 'reconnect' ? (
        <Warn icon={<RefreshCw size={16} aria-hidden="true" />} head={SAY.reconnect} why={kept(view)} data="reconnect" action="Reconnect" onAction={onReconnect} />
      ) : null}
      {view.check_sent_first ? (
        <Hint icon={<TriangleAlert size={14} aria-hidden="true" />} warn data="check-first">
          {checkFirst(view)}
        </Hint>
      ) : null}
      {canSend && !yesGiven ? alsoYes : null}
      {noteLine}
      {actions(first, rest, byHand)}
    </>,
    <span className="kw-chip kw-chip-accent">{byHand ? 'Ready' : 'Ready to send'}</span>,
  );
};

/** Every address stands right above, so several are a number here. */
const sendingText = (v: SendView) => {
  const all = everyone(v);
  const who = all.length > 1 ? `${all.length} people` : (all[0] ?? '');
  return v.event ? (all.length ? `Sending the invite to ${who}` : 'Adding it to your calendar') : `Sending to ${who}`;
};
const sentText = (v: SendView) => (v.event ? (v.event.guests.length ? `Invite sent to ${whoText(v)}.` : 'Added to your calendar.') : `Sent to ${whoText(v)}.`);

/** The hold as a ring. Under reduced motion it stands still; the seconds next to it are words either way. */
const Ring: React.FC<{ secs: number; left: number }> = ({ secs, left }) => {
  const still = reduceMotion();
  const pct = still || secs === 0 ? 100 : Math.round(Math.min(1, left / (HOLD_S * 1000)) * 100);
  return (
    <span
      aria-hidden="true"
      data-send-ring={still ? 'still' : 'moving'}
      className="grid h-6 w-6 shrink-0 place-items-center rounded-full after:block after:h-[18px] after:w-[18px] after:rounded-full after:bg-sunken after:content-['']"
      style={{ background: `conic-gradient(var(--kw-accent) 0 ${pct}%, var(--kw-hairline-strong) ${pct}% 100%)` }}
    />
  );
};
