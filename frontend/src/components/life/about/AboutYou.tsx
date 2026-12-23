// kwant Life G1k: Settings › Life › About you (design.md "What I know about you (10)"; spec §9). Four groups:
// - You: what the person told kwant (GET /api/life/about), each row with Change (inline Save/Cancel) and Forget;
// - Your people: GET /api/life/people, change name, birthday and email (PATCH), forget (DELETE). The contacts file's
//   people sit behind one "Show" row so a long list never buries the people typed here. "Add a person" and
//   "Add an app" open that Get to know you step again over the page (StepAgain);
// - From your apps: the connected apps, each with "Disconnect and forget"; when Composio can't be reached the answer's
//   `composio_left` becomes the line "Remove kwant Life's Gmail at composio.dev too" (spec §8.3);
// - Start over: "Forget everything about me" with a confirm. Apps stay connected.
// Forget is instant with a 6 s Undo; the DELETE goes when the toast does. Nothing here is computed: rows are the server's.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { ChevronDown, Contact, Link2, Mail, Plus, Users } from 'lucide-react';
import { birthdayText, initialOf, lettermark, onboardingSource, type AboutFact, type Person, type Tile } from '../../../life/onboarding';
import {
  ABOUT_HEAD,
  ABOUT_SUB,
  ADD_APP,
  ADD_PERSON,
  FORGET_ALL_BUTTON,
  FORGET_ALL_CONFIRM,
  FORGET_ALL_DONE,
  FORGET_ALL_HEAD,
  FORGET_ALL_SUB,
  GROUP_APPS,
  GROUP_PEOPLE,
  GROUP_START_OVER,
  GROUP_YOU,
  NOTHING_YET,
  NO_APPS,
  NO_PEOPLE,
  appRow,
  COMPOSIO_LEFT_WHY,
  composioLeftLine,
  fromAnApp,
  isFromContacts,
  personLine,
  sortAbout,
} from '../../../life/aboutYou';
import { useEscapeLayer } from '../../../escape';
import { useFocusAfterRender } from '../../../focusAfterRender';
import { AboutList, PersonEditor, RowShell, SourceChip, UndoToast, useForgetUndo } from './AboutRows';
import { BadMsg, Tick } from '../onboarding/ui';
import { StepAgain, type StepAgainProps } from '../onboarding/StepAgain';

/** The round initial avatars of step 3 (token tints only). */
const FACES = ['bg-bad/20 text-bad', 'bg-ok/20 text-ok', 'bg-working/20 text-working', 'bg-warn/20 text-warn'];

type Load<T> = { kind: 'loading' } | { kind: 'error' } | { kind: 'ok'; v: T };

function Group({ title, children, id }: { title: string; children: React.ReactNode; id: string }) {
  return (
    <section aria-labelledby={`about-${id}`} className="grid gap-2" data-about-group={id}>
      <h3 id={`about-${id}`} className="text-meta font-semibold text-muted">
        {title}
      </h3>
      {children}
    </section>
  );
}

function Quiet({ children, data }: { children: React.ReactNode; data?: string }) {
  return (
    <p className="rounded-[var(--kw-r-lg)] bg-raised px-4 py-3 text-ui text-ink2 ring-1 ring-hairline-strong" data-about-empty={data}>
      {children}
    </p>
  );
}

function Loading({ what }: { what: string }) {
  return (
    <p role="status" className="flex items-center gap-2 px-1 py-2 text-ui text-ink2" data-about-loading={what}>
      <span className="kw-ob-spin" aria-hidden="true" />
      Loading
    </p>
  );
}

/** The kit's warn line for each toolkit Composio still holds (spec §8.3: no silent leftovers). */
export function ComposioLeft({ left }: { left: string[] }) {
  if (!left.length) return null;
  return (
    <div className="kw-msg kw-msg--warn" role="status" data-composio-left={left.join(' ')}>
      <div className="kw-msg-body">
        {left.map((tk) => {
          const [before, after] = composioLeftLine(tk).split('composio.dev');
          return (
            <p key={tk} className="kw-msg-head">
              {before}
              <a href="https://composio.dev" target="_blank" rel="noopener noreferrer" className="kw-focus underline">
                composio.dev
              </a>
              {after}
            </p>
          );
        })}
        <p className="kw-msg-why">{COMPOSIO_LEFT_WHY}</p>
      </div>
    </div>
  );
}

function PersonRow({
  spaceId,
  person,
  i,
  editing,
  setEditing,
  onSaved,
  onForget,
}: {
  spaceId: string;
  person: Person;
  i: number;
  editing: boolean;
  setEditing: (on: boolean) => void;
  onSaved: (p: Person) => void;
  onForget: () => void;
}) {
  const line = personLine(person, birthdayText(person.birthday));
  const inFile = isFromContacts(person);
  return (
    <RowShell
      data={`person:${person.id}`}
      lead={
        <span aria-hidden="true" className={`grid h-10 w-10 shrink-0 place-items-center rounded-full text-ui font-bold ${FACES[i % FACES.length]}`}>
          {initialOf(person.name)}
        </span>
      }
      text={
        <>
          {line}
          {person.email ? <span className="block text-meta text-ink2 [overflow-wrap:anywhere]">{person.email}</span> : null}
          {/* Under the contacts row the parent names the source once (design-check fix 4); a screen reader still hears it. */}
          {inFile ? <span className="sr-only">, from your contacts file</span> : null}
        </>
      }
      chip={inFile ? undefined : 'You told me'}
      changeLabel={`Change ${person.name}`}
      forgetLabel={`Forget ${person.name}`}
      onChange={() => setEditing(true)}
      onForget={onForget}
      editor={
        editing ? (
          <PersonEditor
            spaceId={spaceId}
            person={person}
            onCancel={() => setEditing(false)}
            onSaved={(p) => {
              onSaved(p);
              setEditing(false);
            }}
          />
        ) : undefined
      }
    />
  );
}

const appIcon = (t: Tile): React.ReactNode => {
  const mark = lettermark(t);
  if (mark) return <span className="text-ui font-bold text-ink">{mark}</span>;
  if (t.group === 'email') return <Mail size={18} aria-hidden="true" />;
  if (t.group === 'people') return <Contact size={18} aria-hidden="true" />;
  return <Link2 size={18} aria-hidden="true" />;
};

function AppRow({ spaceId, tile, onGone }: { spaceId: string; tile: Tile; onGone: (left: string[]) => void }) {
  const row = appRow(tile);
  const [open, setOpen] = useState(false);
  const [forget, setForget] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const wasOpen = useRef(false);
  useEffect(() => {
    if (open) keep.current?.focus();
    else if (wasOpen.current) opener.current?.focus();
    wasOpen.current = open;
  }, [open]);
  if (!row) return null;
  return (
    <li className="border-t border-hairline px-3.5 py-2.5 first:border-t-0 sm:px-4" data-about-app={tile.id}>
      <div className="flex items-center gap-3">
        <span className="grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-sm)] bg-sunken text-ink2" aria-hidden="true">
          {appIcon(tile)}
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-body text-ink [overflow-wrap:anywhere]">{row.name}</p>
          {row.reads ? <p className="text-meta text-ink2 [overflow-wrap:anywhere]">{row.reads}</p> : null}
        </div>
      </div>
      {open ? (
        <div role="group" aria-label={`Disconnect ${row.name}?`} className="mt-2 grid gap-2 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline-strong" data-disconnect={tile.id}>
          <p className="text-ui font-semibold text-ink">Disconnect {row.name}?</p>
          <Tick checked={forget} onChange={setForget} sub="Trips, events and people I found in it. Things you told me stay.">
            Also forget what I learned from it
          </Tick>
          {err ? (
            <p role="alert" className="text-meta text-bad">
              {err}
            </p>
          ) : null}
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              className="kw-button kw-button-danger min-h-[44px]"
              disabled={busy}
              aria-busy={busy || undefined}
              data-disconnect-go
              onClick={async () => {
                setBusy(true);
                setErr(null);
                try {
                  const r = await onboardingSource.removeSource(spaceId, row.id, forget);
                  onGone(r.composio_left);
                } catch {
                  setErr('That didn’t disconnect. Try again in a moment.');
                  setBusy(false);
                }
              }}
            >
              Disconnect
            </button>
            <button ref={keep} type="button" className="kw-button kw-button-quiet kw-button-edge min-h-[44px]" onClick={() => setOpen(false)}>
              Keep it
            </button>
          </div>
        </div>
      ) : (
        <button
          ref={opener}
          type="button"
          className="kw-focus mt-1 min-h-[44px] rounded-[var(--kw-r-sm)] text-meta text-muted text-left underline underline-offset-2 hover:text-ink2"
          aria-label={`Disconnect ${row.name} and forget what I learned`}
          onClick={() => setOpen(true)}
        >
          Disconnect and forget what I learned
        </button>
      )}
    </li>
  );
}

/** The step over the whole page. Escape and Done close it, Tab stays inside, and Settings behind it stays as it was. */
function AgainDialog(props: StepAgainProps) {
  const root = useRef<HTMLDivElement>(null);
  useEscapeLayer(root, true, props.onClose, { modal: true });
  return createPortal(
    <div ref={root} role="dialog" aria-modal="true" aria-label={props.step === 'people' ? ADD_PERSON : ADD_APP} className="fixed inset-0 z-[70] bg-canvas outline-none" data-about-again={props.step}>
      <StepAgain {...props} />
    </div>,
    document.body,
  );
}

const AddButton = React.forwardRef<HTMLButtonElement, { label: string; onClick: () => void; data: string }>(function AddButton({ label, onClick, data }, ref) {
  return (
    <button ref={ref} type="button" aria-haspopup="dialog" className="kw-button kw-button-edge min-h-[44px] justify-self-start" onClick={onClick} data-about-add={data}>
      <Plus size={16} aria-hidden="true" />
      {label}
    </button>
  );
});

export interface AboutYouProps {
  spaceId: string;
  phone?: boolean;
  /** Opened by "See all in About you": focus starts on the heading (once). A tab click keeps focus on the tab. */
  arrived?: boolean;
  onArrived?: () => void;
  /** An app was added or disconnected here: Overview reads its own list again. */
  onAppsChanged?: () => void;
}

export function AboutYou({ spaceId, phone = false, arrived, onArrived, onAppsChanged }: AboutYouProps) {
  const [facts, setFactsLoad] = useState<Load<AboutFact[]>>({ kind: 'loading' });
  const [people, setPeopleLoad] = useState<Load<Person[]>>({ kind: 'loading' });
  const [apps, setAppsLoad] = useState<Load<Tile[]>>({ kind: 'loading' });
  const [editing, setEditing] = useState<string | null>(null);
  const [showContacts, setShowContacts] = useState(false);
  const [left, setLeft] = useState<string[]>([]);
  const [confirmAll, setConfirmAll] = useState(false);
  const [allBusy, setAllBusy] = useState(false);
  const [allNote, setAllNote] = useState<{ ok: boolean; text: string } | null>(null);
  const undo = useForgetUndo();
  const allBtn = useRef<HTMLButtonElement>(null);
  const allNoteRef = useRef<HTMLParagraphElement>(null);
  // Focus waits for the render that shows its target (focusAfterRender.ts), never a timer.
  const focusAfter = useFocusAfterRender();
  const allKeep = useRef<HTMLButtonElement>(null);

  const heading = useRef<HTMLHeadingElement>(null);
  const addPerson = useRef<HTMLButtonElement>(null);
  const addApp = useRef<HTMLButtonElement>(null);
  const [again, setAgain] = useState<StepAgainProps['step'] | null>(null);
  const came = useRef({ arrived, onArrived });
  useEffect(() => {
    if (!came.current.arrived) return;
    came.current.arrived = false;
    heading.current?.focus();
    came.current.onArrived?.();
  }, []);

  // `read*` keeps what is on screen until the answer is here (after an add); `load*` says Loading first.
  const readFacts = useCallback(() => {
    onboardingSource.about(spaceId).then(
      (v) => setFactsLoad({ kind: 'ok', v: sortAbout(v) }),
      () => setFactsLoad({ kind: 'error' }),
    );
  }, [spaceId]);
  const readPeople = useCallback(() => {
    onboardingSource.people(spaceId).then(
      (v) => setPeopleLoad({ kind: 'ok', v }),
      () => setPeopleLoad({ kind: 'error' }),
    );
  }, [spaceId]);
  const readApps = useCallback(() => {
    onboardingSource.get(spaceId).then(
      (o) => setAppsLoad({ kind: 'ok', v: o.tiles.filter((t) => appRow(t) !== null) }),
      () => setAppsLoad({ kind: 'error' }),
    );
  }, [spaceId]);
  const loadFacts = useCallback(() => {
    setFactsLoad({ kind: 'loading' });
    readFacts();
  }, [readFacts]);
  const loadPeople = useCallback(() => {
    setPeopleLoad({ kind: 'loading' });
    readPeople();
  }, [readPeople]);
  const loadApps = useCallback(() => {
    setAppsLoad({ kind: 'loading' });
    readApps();
  }, [readApps]);
  useEffect(() => {
    loadFacts();
    loadPeople();
    loadApps();
  }, [loadFacts, loadPeople, loadApps]);

  /** What was just forgotten is sent first, so the step never lists it and the lists read after it are right. */
  const openAgain = async (step: StepAgainProps['step']) => {
    await undo.flush();
    setAgain(step);
  };
  const closeAgain = () => {
    const step = again;
    setAgain(null);
    readFacts();
    readPeople();
    readApps();
    if (step === 'apps') onAppsChanged?.();
    focusAfter(() => (step === 'people' ? addPerson.current : addApp.current));
  };
  useEffect(() => {
    if (confirmAll) allKeep.current?.focus();
  }, [confirmAll]);

  const setFacts = (f: AboutFact[] | ((old: AboutFact[]) => AboutFact[])) =>
    setFactsLoad((old) => ({ kind: 'ok', v: typeof f === 'function' ? f(old.kind === 'ok' ? old.v : []) : sortAbout(f) }));
  const setPeople = (fn: (old: Person[]) => Person[]) => setPeopleLoad((old) => (old.kind === 'ok' ? { kind: 'ok', v: fn(old.v) } : old));

  const forgetPerson = (p: Person) => {
    const list = people.kind === 'ok' ? people.v : [];
    const at = list.findIndex((x) => x.id === p.id);
    setPeople((old) => old.filter((x) => x.id !== p.id));
    undo.forget({
      key: `person:${p.id}`,
      label: p.name,
      commit: (opts) => onboardingSource.removePerson(spaceId, p.id, opts),
      restore: () => setPeople((old) => (old.some((x) => x.id === p.id) ? old : [...old.slice(0, at), p, ...old.slice(at)])),
    });
  };

  const forgetAll = async () => {
    void undo.flush();
    setAllBusy(true);
    setAllNote(null);
    let failed = false;
    const keys = facts.kind === 'ok' ? facts.v.map((f) => f.key) : [];
    const ids = people.kind === 'ok' ? people.v.map((p) => p.id) : [];
    for (const k of keys) {
      try {
        await onboardingSource.forgetAbout(spaceId, k);
      } catch {
        failed = true;
      }
    }
    for (const id of ids) {
      try {
        await onboardingSource.removePerson(spaceId, id);
      } catch {
        failed = true;
      }
    }
    setAllBusy(false);
    setConfirmAll(false);
    loadFacts();
    loadPeople();
    setAllNote(failed ? { ok: false, text: 'Some of it is still here. Try Forget all again in a moment.' } : { ok: true, text: FORGET_ALL_DONE });
    focusAfter(() => allBtn.current ?? allNoteRef.current);
  };

  const told = facts.kind === 'ok' ? facts.v.filter((f) => !fromAnApp(f)) : [];
  const learned = facts.kind === 'ok' ? facts.v.filter(fromAnApp) : [];
  // Once nothing is left to forget, Forget all goes and the Done line stays (design-check fix 9).
  const clear = facts.kind === 'ok' && facts.v.length === 0 && people.kind === 'ok' && people.v.length === 0;
  const typed = people.kind === 'ok' ? people.v.filter((p) => !isFromContacts(p)) : [];
  const fromFile = people.kind === 'ok' ? people.v.filter(isFromContacts) : [];
  const fileBirthdays = fromFile.filter((p) => birthdayText(p.birthday)).length;

  const personRows = (list: Person[], offset: number) =>
    list.map((p, i) => (
      <PersonRow
        key={p.id}
        spaceId={spaceId}
        person={p}
        i={offset + i}
        editing={editing === `person:${p.id}`}
        setEditing={(on) => {
          setEditing(on ? `person:${p.id}` : null);
          if (!on) focusAfter(() => document.querySelector<HTMLElement>(`[data-about-row="person:${CSS.escape(p.id)}"] [data-row-change]`));
        }}
        onSaved={(next) => setPeople((old) => old.map((x) => (x.id === next.id ? next : x)))}
        onForget={() => forgetPerson(p)}
      />
    ));

  return (
    <div className="grid gap-6 pb-24 lg:grid-cols-2 lg:items-start lg:gap-x-8" data-about-you>
      <header className="lg:col-span-2">
        <div className="min-w-0">
          <h2 ref={heading} tabIndex={-1} className="text-title font-semibold text-ink outline-none" data-about-heading>
            {ABOUT_HEAD}
          </h2>
          <p className="text-ui text-ink2">{ABOUT_SUB}</p>
        </div>
      </header>

      <div className="grid min-w-0 gap-6">
      <Group title={GROUP_YOU} id="you">
        {facts.kind === 'loading' ? (
          <Loading what="you" />
        ) : facts.kind === 'error' ? (
          <BadMsg head="I couldn’t load what you told me" why="Nothing is lost. Try again in a moment." action="Try again" onAction={loadFacts} data="about" />
        ) : told.length === 0 ? (
          <Quiet data="you">{NOTHING_YET}</Quiet>
        ) : (
          <AboutList spaceId={spaceId} facts={told} setFacts={setFacts} forget={undo.forget} data="settings" />
        )}
      </Group>

      <Group title={GROUP_PEOPLE} id="people">
        {people.kind === 'loading' ? (
          <Loading what="people" />
        ) : people.kind === 'error' ? (
          <BadMsg head="I couldn’t load your people" why="Nothing is lost. Try again in a moment." action="Try again" onAction={loadPeople} data="people" />
        ) : people.v.length === 0 ? (
          <Quiet data="people">{NO_PEOPLE}</Quiet>
        ) : (
          <ul className="overflow-hidden rounded-[var(--kw-r-lg)] bg-raised ring-1 ring-hairline-strong" data-about-people>
            {personRows(typed, 0)}
            {fromFile.length ? (
              <li className="border-t border-hairline first:border-t-0" data-about-contacts>
                <button
                  type="button"
                  aria-expanded={showContacts}
                  aria-controls="about-contacts-list"
                  onClick={() => setShowContacts((v) => !v)}
                  className="kw-focus flex min-h-[56px] w-full items-center gap-3 px-3.5 py-2.5 text-left sm:px-4"
                >
                  <span aria-hidden="true" className="grid h-10 w-10 shrink-0 place-items-center rounded-full bg-sunken text-ink2">
                    <Users size={18} />
                  </span>
                  {/* At 200% text "Show" takes its own line instead of running into the chip (Mira 12). */}
                  <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
                    <span className="grid min-w-[min(100%,10rem)] flex-1 justify-items-start gap-1 text-body text-ink">
                      <span>{fileBirthdays ? `${fileBirthdays} ${fileBirthdays === 1 ? 'birthday' : 'birthdays'}` : `${fromFile.length} ${fromFile.length === 1 ? 'person' : 'people'}`}</span>
                      {/* In a button, so the chip skips its "Why do I know this?" prefix: the name reads "23 birthdays, From your contacts file, Show". */}
                      <SourceChip text="From your contacts file" why={false} />
                    </span>
                    <span className="inline-flex items-center gap-1 text-ui font-semibold text-accent-ink" data-contacts-show>
                      {showContacts ? 'Hide' : 'Show'}
                      <ChevronDown size={16} aria-hidden="true" className={showContacts ? 'rotate-180' : ''} />
                    </span>
                  </span>
                </button>
                {showContacts ? (
                  <ul id="about-contacts-list" className="border-t border-hairline">
                    {personRows(fromFile, typed.length)}
                  </ul>
                ) : null}
              </li>
            ) : null}
          </ul>
        )}
        <AddButton ref={addPerson} label={ADD_PERSON} data="people" onClick={() => void openAgain('people')} />
      </Group>

      </div>

      <div className="grid min-w-0 gap-6">
      <Group title={GROUP_APPS} id="apps">
        <ComposioLeft left={left} />
        {/* What an app told me sits here, above the app it came from (Mira's mockup 10; design-check fix 3). */}
        {learned.length ? <AboutList spaceId={spaceId} facts={learned} setFacts={setFacts} forget={undo.forget} data="settings-apps" /> : null}
        {apps.kind === 'loading' ? (
          <Loading what="apps" />
        ) : apps.kind === 'error' ? (
          <BadMsg head="I couldn’t load your apps" why="They are still connected. Try again in a moment." action="Try again" onAction={loadApps} data="apps" />
        ) : apps.v.length === 0 ? (
          <Quiet data="apps">{NO_APPS}</Quiet>
        ) : (
          <ul className="overflow-hidden rounded-[var(--kw-r-lg)] bg-raised ring-1 ring-hairline-strong" data-about-apps>
            {apps.v.map((t) => (
              <AppRow
                key={t.id}
                spaceId={spaceId}
                tile={t}
                onGone={(l) => {
                  setLeft(l);
                  setAppsLoad((old) => (old.kind === 'ok' ? { kind: 'ok', v: old.v.filter((x) => x.id !== t.id) } : old));
                  loadPeople();
                  loadFacts();
                  onAppsChanged?.();
                }}
              />
            ))}
          </ul>
        )}
        <AddButton ref={addApp} label={ADD_APP} data="apps" onClick={() => void openAgain('apps')} />
      </Group>

      <Group title={GROUP_START_OVER} id="start-over">
        <div className="grid gap-3 rounded-[var(--kw-r-lg)] bg-raised px-4 py-3 ring-1 ring-hairline-strong">
          <div className="flex flex-wrap items-center gap-3">
            <div className="min-w-[min(100%,10rem)] flex-1">
              <p className="text-body font-semibold text-ink">{FORGET_ALL_HEAD}</p>
              <p className="text-ui text-ink2">{FORGET_ALL_SUB}</p>
            </div>
            {!confirmAll && !clear ? (
              <button ref={allBtn} type="button" className="kw-button kw-button-edge min-h-[44px]" onClick={() => setConfirmAll(true)} data-forget-all>
                {FORGET_ALL_BUTTON}
              </button>
            ) : null}
          </div>
          {confirmAll ? (
            <div role="group" aria-label={FORGET_ALL_HEAD} className="grid gap-2 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline-strong" data-forget-all-confirm>
              <p className="text-ui text-ink">{FORGET_ALL_CONFIRM}</p>
              <div className="flex flex-wrap gap-2">
                <button type="button" className="kw-button kw-button-danger min-h-[44px]" disabled={allBusy} aria-busy={allBusy || undefined} onClick={() => void forgetAll()} data-forget-all-go>
                  {FORGET_ALL_BUTTON}
                </button>
                <button
                  ref={allKeep}
                  type="button"
                  className="kw-button kw-button-quiet kw-button-edge min-h-[44px]"
                  disabled={allBusy}
                  onClick={() => {
                    setConfirmAll(false);
                    focusAfter(() => allBtn.current);
                  }}
                >
                  Keep it
                </button>
              </div>
            </div>
          ) : null}
          {allNote ? (
            <p ref={allNoteRef} tabIndex={-1} role={allNote.ok ? 'status' : 'alert'} className={`text-ui focus:outline-none ${allNote.ok ? 'text-ink2' : 'text-bad'}`} data-forget-all-note>
              {allNote.text}
            </p>
          ) : null}
        </div>
      </Group>
      </div>

      <UndoToast {...undo.toast} />
      {again ? <AgainDialog spaceId={spaceId} phone={phone} step={again} onClose={closeAgain} /> : null}
    </div>
  );
}
