// kwant Life F5: the "I parked here" bar for phone Today (spec.md §13.3, design.md "Moments cards", mockup 11-moments).
// The tap is the person's own yes: on a secure page it asks the phone for its location once and posts it at once;
// on plain http it never touches navigator.geolocation and shows a note field instead. A location over 500 m off is
// not sent: only the note is. Today mounts this bar only while no parked card is open (showParkBar), so phone Today
// shows I parked here or Your car, never both. Mounting it in Today waits for F1 (#2119).
import React, { useId, useRef, useState } from 'react';
import { CarFront, Check, Clock, MapPinOff, Pencil, SquareParking } from 'lucide-react';
import { lifeApi, LifeError } from '../../life/prepCard';
import type { ParkedBody, PrepCard } from '../../life/prepTypes';
import { PICKER, PICKER_EMPTY } from './PrepCard';

/** Over this many metres off, the phone's location is too rough to walk back to (spec §13.3). */
export const ROUGH_M = 500;
const NOTE_MAX = 200;

/** Phone Today: the bar shows unless a parked card is still open (accepted, ready or doing). */
export function showParkBar(cards: PrepCard[] | null | undefined): boolean {
  return !(cards ?? []).some((c) => c && c.kind === 'parked' && (c.state === 'accepted' || c.state === 'ready' || c.state === 'doing'));
}

type Phase =
  | { at: 'idle' }
  | { at: 'locating' }
  | { at: 'saved'; time: string; pin: Pick<ParkedBody, 'lat' | 'lon' | 'accuracy_m'> }
  | { at: 'rough' }
  | { at: 'nogeo'; why: 'insecure' | 'failed' };

const hhmm = (d: Date) => `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;

/** A ticket time from the time field, as the next such clock time from now (today, or tomorrow if already past). */
function ticketIso(value: string, now: Date): string | undefined {
  const m = /^(\d{2}):(\d{2})$/.exec(value);
  if (!m) return undefined;
  const d = new Date(now);
  d.setHours(Number(m[1]), Number(m[2]), 0, 0);
  if (d.getTime() <= now.getTime()) d.setDate(d.getDate() + 1);
  return d.toISOString();
}

const secureNow = () => typeof window !== 'undefined' && window.isSecureContext === true && !!navigator.geolocation;

export const ParkedBar: React.FC<{ onSaved?: (card: PrepCard | null) => void; onAnnounce?: (t: string) => void }> = ({ onSaved, onAnnounce }) => {
  const [phase, setPhase] = useState<Phase>(() => (secureNow() ? { at: 'idle' } : { at: 'nogeo', why: 'insecure' }));
  const [note, setNote] = useState('');
  const [ticket, setTicket] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [say, setSay] = useState('');
  const [closed, setClosed] = useState(false);
  const asked = useRef(false);
  const titleId = useId();
  const announce = (t: string) => (onAnnounce ? onAnnounce(t) : setSay(t));

  const post = (body: ParkedBody, then: (c: PrepCard | null) => void, failed?: () => void) => {
    setBusy(true);
    setError('');
    lifeApi
      .parked(body)
      .then((c) => {
        setBusy(false);
        then(c);
      })
      .catch((e) => {
        setBusy(false);
        failed?.();
        setError(e instanceof LifeError && e.message ? e.message : 'That didn’t save. Try again.');
      });
  };

  const tap = () => {
    if (asked.current || !secureNow()) return;
    asked.current = true;
    setPhase({ at: 'locating' });
    navigator.geolocation.getCurrentPosition(
      (pos) => {
        // A missing, negative or non-number accuracy is never sent as a pin (Rigel D5): it counts as too rough.
        const raw = pos.coords.accuracy;
        const acc = Math.round(raw);
        if (!(typeof raw === 'number' && Number.isFinite(raw) && raw >= 0 && acc <= ROUGH_M)) {
          setPhase({ at: 'rough' });
          announce('Location too rough. Add a note so you can find it.');
          return;
        }
        const pin = { lat: pos.coords.latitude, lon: pos.coords.longitude, accuracy_m: acc };
        post(
          pin,
          () => {
            const time = hhmm(new Date());
            setPhase({ at: 'saved', time, pin });
            announce(`Saved where you parked, ${time}`);
          },
          // Rigel D1: a failed save puts the bar back to a working I parked here, with the error line under it.
          () => {
            asked.current = false;
            setPhase({ at: 'idle' });
            announce('That didn’t save. Tap I parked here to try again.');
          },
        );
      },
      () => {
        setPhase({ at: 'nogeo', why: 'failed' });
        announce('I couldn’t get your location. Type a note instead.');
      },
      { enableHighAccuracy: true, timeout: 15000, maximumAge: 0 },
    );
  };

  const save = () => {
    const body: ParkedBody = phase.at === 'saved' ? { ...phase.pin } : {};
    // Cut by code point, never through an emoji (Rigel D3).
    const n = Array.from(note.trim()).slice(0, NOTE_MAX).join('');
    if (n) body.note = n;
    const t = ticket ? ticketIso(ticket, new Date()) : undefined;
    if (t) body.ticket_until = t;
    if (!body.note && body.lat === undefined) return;
    post(body, (c) => {
      setClosed(true);
      announce('Saved. Your car is on Today.');
      onSaved?.(c);
    });
  };

  const field = 'flex min-h-11 items-center gap-2 rounded-[var(--kw-r-md)] border border-control-edge bg-raised px-3 focus-within:ring-2 focus-within:ring-focus';
  const input = 'h-11 min-w-0 flex-1 bg-transparent text-ui text-ink placeholder:text-muted focus:outline-none';
  const live = (
    <p className="sr-only" role="status" aria-live="polite">
      {say}
    </p>
  );
  const errLine = error ? (
    <p className="mt-2 text-meta text-bad" role="alert">
      {error}
    </p>
  ) : null;

  if (closed) return <div data-life-parkbar="saved">{live}</div>;

  if (phase.at === 'idle' || phase.at === 'locating')
    return (
      <div data-life-parkbar="idle">
        <button type="button" className="kw-button kw-button-quiet kw-button-edge h-11 w-full" disabled={busy || phase.at === 'locating'} onClick={tap}>
          <SquareParking size={16} aria-hidden="true" />
          {phase.at === 'locating' ? 'Finding where you are' : 'I parked here'}
        </button>
        {errLine}
        {live}
      </div>
    );

  // After the tap (or with no location at all): the note and ticket fields.
  const noGeo = phase.at === 'nogeo';
  const head =
    phase.at === 'saved' ? (
      <div className="flex items-start gap-3">
        <span aria-hidden="true" className="grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] bg-ok-soft text-ok">
          <Check size={20} />
        </span>
        <div className="min-w-0">
          <h3 id={titleId} className="text-ui font-semibold text-ink">
            Saved where you parked, {phase.time}
          </h3>
          <p className="text-meta text-muted">Add a note or a ticket time if you like</p>
        </div>
      </div>
    ) : phase.at === 'rough' ? (
      <div className="flex items-start gap-3">
        <span aria-hidden="true" className="grid h-8 w-8 shrink-0 place-items-center rounded-full bg-sunken text-muted">
          <MapPinOff size={16} />
        </span>
        <div className="min-w-0">
          <h3 id={titleId} className="text-ui font-semibold text-ink">
            Location too rough
          </h3>
          <p className="text-meta text-muted">The phone’s location was over 500 m off. Add a note so you can find it</p>
        </div>
      </div>
    ) : (
      <div className="flex items-start gap-3">
        <span aria-hidden="true" className="grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] bg-ok-soft text-ok">
          <CarFront size={20} />
        </span>
        <div className="min-w-0">
          <h3 id={titleId} className="text-body font-semibold text-ink">
            Where did you park?
          </h3>
          <p className="text-meta text-muted">
            {phase.why === 'failed' ? 'I couldn’t get your location. Type a note instead' : 'No location on this connection. Type a note instead'}
          </p>
        </div>
      </div>
    );

  return (
    <section aria-labelledby={titleId} data-life-parkbar={phase.at} className="rounded-[var(--kw-r-lg)] bg-raised p-4 ring-1 ring-hairline-strong">
      {head}
      <div className="mt-3 flex flex-col gap-2">
        <label className={field}>
          <Pencil size={16} aria-hidden="true" className="shrink-0 text-muted" />
          <input
            type="text"
            value={note}
            maxLength={NOTE_MAX}
            onChange={(e) => setNote(e.target.value)}
            aria-label={noGeo ? 'Where did you park?' : 'Note, like level 3, row C (optional)'}
            placeholder={noGeo ? 'Level 3, row C' : 'Note, like level 3, row C (optional)'}
            className={input}
          />
        </label>
        <label className={`relative ${field}`}>
          <Clock size={16} aria-hidden="true" className="shrink-0 text-muted" />
          <span aria-hidden="true" className="shrink-0 text-ui text-muted">Ticket until (optional)</span>
          <input
            type="time"
            value={ticket}
            onChange={(e) => setTicket(e.target.value)}
            aria-label="Ticket until (optional)"
            className={`${input.replace(' text-ink ', ' ')} ${PICKER} ${ticket ? 'text-ink' : `text-muted ${PICKER_EMPTY}`}`}
          />
        </label>
      </div>
      <div className="mt-3 grid grid-cols-2 gap-2 sm:flex sm:flex-wrap">
        <button
          type="button"
          className={`kw-button kw-button-primary w-full sm:w-auto ${phase.at === 'saved' ? '' : 'col-span-2'}`}
          disabled={busy || (phase.at !== 'saved' && !note.trim())}
          onClick={save}
        >
          {noGeo ? 'Save note' : 'Save'}
        </button>
        {phase.at === 'saved' && (
          <button
            type="button"
            className="kw-button kw-button-quiet kw-button-edge w-full sm:w-auto"
            disabled={busy}
            onClick={() => {
              setClosed(true);
              onSaved?.(null);
            }}
          >
            Skip
          </button>
        )}
      </div>
      {errLine}
      {live}
    </section>
  );
};
