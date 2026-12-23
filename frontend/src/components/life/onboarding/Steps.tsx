// kwant Life "Get to know you" (G1j), steps 1–3 and 5 of the six: Hello, You, Your people, Nudges (design.md "Steps and
// copy"; spec §2, §3, §9). Each step hands the shell a saver that runs on the primary button; it answers false to stay
// (a question still open, like "Use Ljubljana everywhere?"). Nothing is saved before Next, and Skip saves nothing.
import React, { useEffect, useId, useRef, useState } from 'react';
import {
  AlarmClock,
  Bell,
  Briefcase,
  Cake,
  CircleCheck,
  Contact,
  Globe,
  Lock,
  MapPin,
  Minus,
  Moon,
  Plane,
  Plus,
  Receipt,
  Send,
  ShieldCheck,
  Smartphone,
  Stethoscope,
  Sun,
  X,
} from 'lucide-react';
import { LifeApiError, lifeSettingsSource } from '../../../life/settings';
import {
  FOCUS,
  HOME_MAX,
  MAX_PEOPLE,
  MONTH_NAMES,
  NAME_MAX,
  PINGS_OFF,
  PRIVACY_LINE,
  RELATIONS,
  WORK_DEFAULT,
  birthdayOf,
  birthdayText,
  cleanText,
  contactsSaid,
  deviceTz,
  hoursText,
  initialOf,
  keepNudgeChoice,
  nextBirthday,
  nothingPicked,
  nudgeChoice,
  nudgePatch,
  onboardingSource,
  parseWorkHours,
  phoneRefused,
  readNudgeChoice,
  sameWorkHours,
  tzCity,
  workDaysText,
  workHoursBody,
  type AboutPatch,
  type Focus,
  type Imported,
  type NudgeSaved,
  type NudgeTouched,
  type NudgeWhere,
  type PingPermission,
  type Person,
  type WorkHours,
} from '../../../life/onboarding';
import { BROWSER_NOTIFY_KEY, notificationPermission } from '../../../continuity';
import { subscribePush, swRegistration } from '../../../push';
import { useAfterRender } from '../../../focusAfterRender';
import { BadMsg, Chip, Talk, Told, inputCls, useMoment } from './ui';

export interface StepProps {
  spaceId: string;
  phone: boolean;
  headingRef: React.Ref<HTMLHeadingElement>;
  /** The primary button runs this first; false stays on the step. */
  setSaver: (fn: (() => Promise<boolean>) | null) => void;
  /** Move on after a question the saver opened is answered. */
  advance: () => void;
}

const sectionCls = 'grid gap-2';
const labelCls = 'text-ui font-semibold text-ink';
const hintCls = 'text-meta text-muted';

// ── 1 Hello ─────────────────────────────────────────────────────────────────────────────────────

const GETS: Array<{ icon: React.ReactNode; tone: string; bold: string; rest: string }> = [
  { icon: <Plane size={18} />, tone: 'bg-info/15 text-info', bold: 'Trips', rest: ' planned from your booking emails' },
  { icon: <Cake size={18} />, tone: 'bg-bad/15 text-bad', bold: 'Birthdays', rest: ' you won’t miss, with gift ideas' },
  { icon: <MapPin size={18} />, tone: 'bg-ok/15 text-ok', bold: 'When to leave', rest: ', before every appointment' },
];

export function HelloStep({ phone, headingRef }: Pick<StepProps, 'phone' | 'headingRef'>) {
  return (
    <>
      <Talk
        ref={headingRef}
        moment="wave"
        center={phone}
        phone={phone}
        title="Hi, I’m kwant"
        sub="I’ll learn a little about you, then start getting things ready before you need them."
      />
      <ul className="grid w-full gap-2" aria-label="What you get">
        {GETS.map((g) => (
          <li key={g.bold} className="flex items-center gap-3 rounded-[var(--kw-r-md)] bg-raised px-3 py-2.5 text-ui text-ink2 ring-1 ring-inset ring-hairline">
            <span aria-hidden="true" className={`grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] ${g.tone}`}>
              {g.icon}
            </span>
            <span>
              <b className="font-semibold text-ink">{g.bold}</b>
              {g.rest}
            </span>
          </li>
        ))}
      </ul>
    </>
  );
}

// ── 2 You ───────────────────────────────────────────────────────────────────────────────────────

const FOCUS_ICON: Record<string, React.ReactNode> = {
  trips: <Plane size={16} />,
  birthdays: <Cake size={16} />,
  appointments: <Stethoscope size={16} />,
  bills: <Receipt size={16} />,
};

type Work = WorkHours;

export function YouStep({ spaceId, phone, headingRef, setSaver, advance, defaultName }: StepProps & { defaultName?: string }) {
  const [moment, play] = useMoment('rest');
  const [name, setName] = useState(defaultName ?? '');
  const [home, setHome] = useState('');
  const [focus, setFocus] = useState<Focus | null>(null);
  const [work, setWork] = useState<Work>(WORK_DEFAULT);
  const [workTold, setWorkTold] = useState(false);
  const [editWork, setEditWork] = useState(false);
  const [draftWork, setDraftWork] = useState<Work>(WORK_DEFAULT);
  const [ask, setAsk] = useState<string | null>(null);
  const [askBusy, setAskBusy] = useState(false);
  const saved = useRef<{ name: string; home: string; focus: Focus | null; work: Work | null }>({ name: '', home: '', focus: null, work: null });
  /** About answered: until then the name filled in from the profile isn't saved over one it may have. */
  const read = useRef(false);
  // What the person changed before About answered: a late answer fills only the fields they haven't touched.
  const touched = useRef<{ name?: boolean; home?: boolean; focus?: boolean; work?: boolean }>({});
  const ids = { name: useId(), home: useId(), from: useId(), to: useId() };

  useEffect(() => {
    let live = true;
    onboardingSource.about(spaceId).then(
      (facts) => {
        if (!live) return;
        const get = (k: string) => facts.find((f) => f.key === k)?.value;
        const n = typeof get('name') === 'string' ? (get('name') as string) : '';
        const h = typeof get('home') === 'string' ? (get('home') as string) : '';
        const f = FOCUS.some((x) => x.key === get('focus')) || get('focus') === 'everything' ? (get('focus') as Focus) : null;
        const w = parseWorkHours(get('work_hours'));
        saved.current = { name: n, home: h, focus: f, work: w };
        read.current = true;
        if (n && !touched.current.name) setName(n);
        if (!touched.current.home) setHome(h);
        if (!touched.current.focus) setFocus(f);
        if (w && !touched.current.work) {
          setWork(w);
          setWorkTold(true);
        }
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [spaceId]);

  const patchNow = (): AboutPatch => {
    const p: AboutPatch = {};
    const n = cleanText(name, NAME_MAX);
    const h = cleanText(home, HOME_MAX);
    if (n !== saved.current.name && (read.current || touched.current.name)) p.name = n || null;
    if (h !== saved.current.home) p.home = h || null;
    if (focus !== saved.current.focus) p.focus = focus;
    const w = saved.current.work;
    if (workTold && !sameWorkHours(w, work)) p.work_hours = workHoursBody(work);
    return p;
  };

  const save = async (extra?: Partial<AboutPatch>): Promise<boolean> => {
    const p = { ...patchNow(), ...extra };
    if (!Object.keys(p).length) return true;
    const r = await onboardingSource.putAbout(spaceId, p);
    if (r.location_differs && extra?.apply_everywhere === undefined) {
      // Everything but the city is kept; the city waits for the answer.
      saved.current = { ...saved.current, name: p.name !== undefined ? p.name ?? '' : saved.current.name, focus: focus, work: workTold ? work : saved.current.work };
      setAsk(r.location_differs);
      return false;
    }
    saved.current = { name: cleanText(name, NAME_MAX), home: cleanText(home, HOME_MAX), focus, work: workTold ? work : saved.current.work };
    return true;
  };

  const saveRef = useRef(save);
  saveRef.current = save;
  useEffect(() => {
    setSaver(() => saveRef.current());
    return () => setSaver(null);
  }, [setSaver]);

  const answer = async (everywhere: boolean) => {
    setAskBusy(true);
    try {
      await onboardingSource.putAbout(spaceId, { home: cleanText(home, HOME_MAX), apply_everywhere: everywhere });
      saved.current = { ...saved.current, home: cleanText(home, HOME_MAX) };
      setAsk(null);
      advance();
    } catch {
      setAskBusy(false);
    }
  };

  const listen = () => play('listen');
  const left = (v: string) => (v.trim() ? play('happy', 600) : play('rest'));
  const city = tzCity(deviceTz());
  const newHome = cleanText(home, HOME_MAX);

  return (
    <>
      <Talk ref={headingRef} moment={moment} phone={phone} title="Nice to meet you" sub="Just the basics. Skip anything you like." />
      <div className={sectionCls}>
        <label htmlFor={ids.name} className={labelCls}>
          What should I call you?
        </label>
        <input
          id={ids.name}
          className={inputCls}
          value={name}
          maxLength={NAME_MAX}
          autoComplete="given-name"
          onChange={(e) => {
            touched.current.name = true;
            setName(e.target.value);
          }}
          onFocus={listen}
          onBlur={(e) => left(e.target.value)}
        />
      </div>
      <div className={sectionCls}>
        <label htmlFor={ids.home} className={labelCls}>
          Where’s home?
        </label>
        <input
          id={ids.home}
          className={inputCls}
          value={home}
          maxLength={HOME_MAX}
          autoComplete="address-level2"
          placeholder="Your city"
          aria-describedby={`${ids.home}-hint`}
          onChange={(e) => {
            touched.current.home = true;
            setHome(e.target.value);
            setAsk(null);
          }}
          onFocus={listen}
          onBlur={(e) => left(e.target.value)}
        />
        <p id={`${ids.home}-hint`} className={hintCls}>
          The city is enough. I use it for leave-by times, and never share it.
        </p>
        {ask ? (
          <div role="group" aria-label={`Use ${newHome} everywhere?`} data-ob-ask="location" className="grid gap-2 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline-strong">
            <p className="text-ui font-semibold text-ink" role="status">
              Use {newHome} everywhere?
            </p>
            <p className="text-ui text-ink2">Your bots and the weather use {ask} now. I can switch them to {newHome} too.</p>
            <div className="flex flex-wrap gap-2">
              <button type="button" className="kw-button kw-button-primary" disabled={askBusy} onClick={() => answer(true)}>
                Use {newHome} everywhere
              </button>
              <button type="button" className="kw-button kw-button-quiet kw-button-edge" disabled={askBusy} onClick={() => answer(false)}>
                Only for Life
              </button>
            </div>
          </div>
        ) : null}
      </div>
      <div className={sectionCls}>
        <span id="ob-focus-label" className={labelCls}>
          What should I get ready first?
        </span>
        <div
          role="radiogroup"
          aria-labelledby="ob-focus-label"
          className="flex flex-wrap gap-2"
          onKeyDown={(e) => {
            const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
            if (!step) return;
            e.preventDefault();
            const at = FOCUS.findIndex((x) => x.key === focus);
            const next = FOCUS[(at + step + FOCUS.length) % FOCUS.length];
            touched.current.focus = true;
            setFocus(next.key as Focus);
            (e.currentTarget.querySelector(`[data-focus-key="${next.key}"]`) as HTMLElement | null)?.focus();
          }}
        >
          {FOCUS.map((f, i) => (
            <Chip
              key={f.key}
              phone={phone}
              radio
              data={f.key}
              tabStop={focus ? focus === f.key : i === 0}
              on={focus === f.key}
              icon={FOCUS_ICON[f.key]}
              onClick={() => {
                touched.current.focus = true;
                setFocus(focus === f.key ? null : (f.key as Focus));
                play('happy', 600);
              }}
            >
              {f.label}
            </Chip>
          ))}
        </div>
        <p className={hintCls}>Pick one. I’ll look for it first.</p>
      </div>
      {editWork ? (
        <form
          data-ob-work="edit"
          className="grid gap-3 rounded-[var(--kw-r-md)] bg-sunken p-3 ring-1 ring-inset ring-hairline-strong"
          onSubmit={(e) => {
            e.preventDefault();
            if (draftWork.from >= draftWork.to) return;
            touched.current.work = true;
            setWork(draftWork);
            setWorkTold(true);
            setEditWork(false);
            play('happy', 600);
          }}
        >
          <p className="text-ui font-semibold text-ink">Work hours, {workDaysText(draftWork.days)}</p>
          <div className="flex flex-wrap items-end gap-3">
            <label htmlFor={ids.from} className="grid gap-1 text-meta text-muted">
              From
              <input id={ids.from} type="time" className={`${inputCls} w-32`} value={draftWork.from} onChange={(e) => setDraftWork({ ...draftWork, from: e.target.value })} />
            </label>
            <label htmlFor={ids.to} className="grid gap-1 text-meta text-muted">
              To
              <input id={ids.to} type="time" className={`${inputCls} w-32`} value={draftWork.to} onChange={(e) => setDraftWork({ ...draftWork, to: e.target.value })} />
            </label>
          </div>
          {draftWork.from >= draftWork.to ? <p className="text-meta text-bad" role="status">Work ends after it starts. Change one of the times.</p> : null}
          <div className="flex flex-wrap gap-2">
            <button type="submit" className="kw-button kw-button-quiet kw-button-edge" disabled={draftWork.from >= draftWork.to}>
              Keep these hours
            </button>
            <button type="button" className="kw-button kw-button-quiet" onClick={() => setEditWork(false)}>
              Cancel
            </button>
          </div>
        </form>
      ) : (
        <div data-ob-work={workTold ? 'told' : 'prefilled'} className="flex flex-wrap items-center gap-x-3.5 gap-y-1.5 rounded-[var(--kw-r-md)] bg-sunken px-3 py-2.5 text-meta text-ink2">
          <span className="inline-flex items-center gap-1.5">
            <Globe size={14} aria-hidden="true" className="text-muted" />
            <span>
              Time zone <b className="font-semibold text-ink">{city}</b>, from this device
            </span>
          </span>
          <span className="inline-flex items-center gap-1.5">
            <Briefcase size={14} aria-hidden="true" className="text-muted" />
            Work <b className="font-semibold tabular-nums text-ink">{hoursText(work.from, work.to)}</b>
          </span>
          <button
            type="button"
            className="kw-focus -my-2 ml-auto min-h-[44px] rounded-[var(--kw-r-sm)] px-1 font-semibold text-accent-ink"
            aria-label={`Change work hours, now ${hoursText(work.from, work.to)}`}
            onClick={() => {
              setDraftWork(work);
              setEditWork(true);
            }}
          >
            Change
          </button>
        </div>
      )}
      <Told icon={<CircleCheck size={14} className="text-ok" aria-hidden="true" />}>Each answer is saved as “you told me”. Change it any time in About you.</Told>
    </>
  );
}

// ── 3 Your people ───────────────────────────────────────────────────────────────────────────────

const FACES = ['bg-bad/20 text-bad', 'bg-ok/20 text-ok', 'bg-working/20 text-working', 'bg-warn/20 text-warn'];
const MAX_VCF = 2 * 1024 * 1024;
const TOO_BIG = 'That file is over 2 MB. Export only the contacts with birthdays, or split the file.';
const NOT_VCARD = 'That isn’t a contacts file I can read. Export it as vCard (.vcf).';

export function PeopleStep({ spaceId, phone, headingRef }: StepProps) {
  const [moment, play] = useMoment('rest');
  const [people, setPeople] = useState<Person[]>([]);
  const [popped, setPopped] = useState<Set<string>>(new Set());
  const [adding, setAdding] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [file, setFile] = useState<{ s: 'idle' } | { s: 'busy' } | ({ s: 'ok' } & Imported) | { s: 'bad'; why: string }>({ s: 'idle' });
  const fileRef = useRef<HTMLInputElement>(null);
  const addBtn = useRef<HTMLButtonElement>(null);
  const afterRender = useAfterRender();

  const load = (pop?: boolean) =>
    onboardingSource.people(spaceId).then(
      (ps) => {
        setPeople((old) => {
          if (pop) setPopped(new Set(ps.filter((p) => !old.some((o) => o.id === p.id)).map((p) => p.id)));
          return ps;
        });
      },
      () => undefined,
    );
  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [spaceId]);

  const remove = async (p: Person) => {
    setErr(null);
    try {
      await onboardingSource.removePerson(spaceId, p.id);
      setPeople((xs) => xs.filter((x) => x.id !== p.id));
      setOpen(null);
      addBtn.current?.focus();
    } catch {
      setErr(`I couldn’t remove ${p.name}. Try again in a moment.`);
    }
  };

  const pickFile = async (f: File | undefined) => {
    if (!f) return;
    if (f.size > MAX_VCF) {
      setFile({ s: 'bad', why: TOO_BIG });
      return;
    }
    setFile({ s: 'busy' });
    try {
      const r = await onboardingSource.importContacts(spaceId, await f.text());
      setFile({ s: 'ok', ...r });
      await load(true);
      play('happy', 3000);
    } catch (e) {
      setFile({ s: 'bad', why: e instanceof LifeApiError && (e.status === 415 || e.status === 422) ? NOT_VCARD : e instanceof LifeApiError && e.status === 413 ? TOO_BIG : 'That didn’t work. Try again in a moment.' });
    } finally {
      if (fileRef.current) fileRef.current.value = '';
    }
  };

  const next = nextBirthday(people);
  const added = file.s === 'ok' ? file.imported : 0;
  const openP = people.find((p) => p.id === open);
  return (
    <>
      <Talk ref={headingRef} moment={moment} phone={phone} title="Who matters most?" sub="I’ll remember birthdays and help with gifts. They never hear from me." />
      <ul className="flex flex-wrap gap-x-2.5 gap-y-3.5" aria-label="Your people">
        {people.map((p, i) => {
          const b = birthdayText(p.birthday);
          const sub = b ?? p.relation ?? '';
          return (
            <li key={p.id} className={`kw-ob-bub ${popped.has(p.id) ? 'pop' : ''} w-[4.5rem]`}>
              <button
                type="button"
                aria-label={`${p.name}${sub ? `, ${sub}` : ''}`}
                aria-expanded={open === p.id}
                onClick={() => setOpen(open === p.id ? null : p.id)}
                className="kw-focus flex w-full flex-col items-center gap-1 rounded-[var(--kw-r-md)] text-center"
              >
                <span aria-hidden="true" className={`kw-ob-face relative grid h-12 w-12 place-items-center rounded-full text-title font-bold ${FACES[i % FACES.length]}`}>
                  {initialOf(p.name)}
                  {b ? (
                    <span className="absolute -bottom-0.5 -right-1 grid h-[22px] w-[22px] place-items-center rounded-full bg-panel text-bad ring-1 ring-inset ring-hairline-strong">
                      <Cake size={12} />
                    </span>
                  ) : null}
                </span>
                <b className="max-w-full truncate text-ui font-semibold text-ink">{p.name}</b>
                <small className="text-meta text-muted">{sub || '\u00a0'}</small>
              </button>
            </li>
          );
        })}
        {people.length < MAX_PEOPLE ? (
          <li className="w-[4.5rem]">
            <button
              ref={addBtn}
              type="button"
              aria-expanded={adding}
              onClick={() => {
                setAdding(true);
                setOpen(null);
              }}
              className="kw-focus flex w-full flex-col items-center gap-1 rounded-[var(--kw-r-md)] text-center"
            >
              <span aria-hidden="true" className="grid h-12 w-12 place-items-center rounded-full text-muted ring-[1.5px] ring-inset ring-control-edge">
                <Plus size={20} />
              </span>
              <b className="text-ui font-semibold text-ink">Add</b>
              <small className="text-meta text-muted">{people.length ? '\u00a0' : 'a person'}</small>
            </button>
          </li>
        ) : null}
      </ul>
      {openP ? (
        <div data-ob-person={openP.id} className="flex flex-wrap items-center gap-2 rounded-[var(--kw-r-md)] bg-sunken px-3 py-2 text-ui text-ink2">
          <span className="min-w-0 flex-1">
            <b className="font-semibold text-ink">{openP.name}</b>
            {[openP.relation, birthdayText(openP.birthday)].filter(Boolean).map((x) => ` · ${x}`)}
          </span>
          <button type="button" className="kw-button kw-button-quiet kw-button-edge kw-button-sm" onClick={() => remove(openP)}>
            Remove {openP.name}
          </button>
          <button type="button" className="kw-button kw-button-quiet kw-button-icon kw-button-sm" aria-label="Close" onClick={() => setOpen(null)}>
            <X size={16} aria-hidden="true" />
          </button>
        </div>
      ) : null}
      {err ? <BadMsg head={err} /> : null}
      {adding ? (
        <AddPerson
          spaceId={spaceId}
          phone={phone}
          onListen={() => play('listen')}
          onCancel={() => {
            setAdding(false);
            play('rest');
            addBtn.current?.focus();
          }}
          onAdded={(p) => {
            setPeople((xs) => [...xs, p]);
            setPopped(new Set([p.id]));
            setAdding(false);
            play('happy', 600);
            afterRender(() => addBtn.current?.focus());
          }}
        />
      ) : null}
      <div data-ob-tile="contacts_file" className={`grid gap-2.5 rounded-[var(--kw-r-lg)] bg-raised p-3 ring-1 ring-inset ${added ? 'ring-ok/45' : 'ring-hairline-strong'}`}>
        <div className="flex flex-wrap items-start gap-3">
          <div className="flex min-w-0 flex-[1_1_10rem] items-start gap-3">
            <span aria-hidden="true" className="grid h-10 w-10 shrink-0 place-items-center rounded-[12px] bg-sunken text-ink ring-1 ring-inset ring-hairline-strong">
              <Contact size={18} />
            </span>
            <div className="min-w-0 flex-1">
              <p className="flex flex-wrap items-center gap-x-2 text-body font-semibold text-ink">
                <span className="min-w-0">Birthdays from a contacts file </span>
                {added ? (
                  <span className="inline-flex min-h-[22px] items-center gap-1 rounded-full bg-ok-soft px-2 align-[2px] text-meta font-semibold text-ok">
                    <CircleCheck size={12} aria-hidden="true" />
                    Added
                  </span>
                ) : null}
              </p>
              <p className="mt-0.5 text-ui text-ink2">A .vcf export from Google or your iPhone. I keep names and birthdays only.</p>
              <p className="mt-1.5 flex flex-wrap gap-x-3 gap-y-1 text-meta text-muted">
                <span>Read once</span>
                <span className="inline-flex items-center gap-1">
                  <Lock size={12} aria-hidden="true" />
                  Stays in your kwant
                </span>
              </p>
            </div>
          </div>
          {file.s !== 'ok' ? (
            <button type="button" className="kw-button kw-button-quiet kw-button-edge shrink-0" disabled={file.s === 'busy'} onClick={() => fileRef.current?.click()}>
              {file.s === 'busy' ? 'Reading…' : 'Add file'}
            </button>
          ) : null}
          <input ref={fileRef} type="file" accept=".vcf,text/vcard,text/x-vcard" className="sr-only" tabIndex={-1} aria-hidden="true" onChange={(e) => pickFile(e.target.files?.[0])} />
        </div>
        {file.s === 'ok' ? (
          <p role="status" className={`flex items-start gap-2.5 rounded-[var(--kw-r-md)] px-3 py-2.5 text-ui text-ink ${added ? 'bg-ok-soft' : 'bg-sunken'}`}>
            <Cake size={16} aria-hidden="true" className={`mt-0.5 shrink-0 ${added ? 'text-ok' : 'text-muted'}`} />
            <span className="min-w-0">{contactsSaid(file, next)}</span>
          </p>
        ) : null}
        {file.s === 'bad' ? <BadMsg head="I couldn’t read that file" why={file.why} /> : null}
        {file.s !== 'ok' ? (
          <details className="pl-[52px] text-meta text-muted">
            <summary className="kw-focus inline-flex min-h-[44px] cursor-pointer items-center rounded-[var(--kw-r-sm)] font-semibold text-accent-ink">How do I export my contacts?</summary>
            <span> About 5 steps on a computer.</span>
            <ol className="mt-1 list-decimal space-y-1 pl-4 text-ink2">
              <li>Google: open contacts.google.com, tick the contacts, then Export, vCard.</li>
              <li>iPhone: open icloud.com/contacts, select all, then the gear, Export vCard.</li>
              <li>Come back here and tap Add file.</li>
            </ol>
          </details>
        ) : null}
      </div>
    </>
  );
}

function AddPerson({ spaceId, phone, onCancel, onAdded, onListen }: { spaceId: string; phone: boolean; onCancel: () => void; onAdded: (p: Person) => void; onListen: () => void }) {
  const [name, setName] = useState('');
  const [month, setMonth] = useState('');
  const [day, setDay] = useState('');
  const [relation, setRelation] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [why, setWhy] = useState<string | null>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const ids = { name: useId(), month: useId(), day: useId() };
  useEffect(() => nameRef.current?.focus(), []);
  const n = cleanText(name, NAME_MAX);
  const bday = birthdayOf(month, day);
  const halfDate = (month !== '') !== (day !== '') || (!!month && !!day && !bday);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!n || halfDate || busy) return;
    setBusy(true);
    setWhy(null);
    try {
      onAdded(await onboardingSource.addPerson(spaceId, { name: n, relation, birthday: bday }));
    } catch (err) {
      setWhy(err instanceof LifeApiError && err.status === 409 ? 'That’s 200 people, the most I keep. Remove someone first.' : 'I couldn’t add them. Try again in a moment.');
      setBusy(false);
    }
  };
  return (
    <form
      aria-label="Add a person"
      onSubmit={submit}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          onCancel();
        }
      }}
      className="grid gap-3 rounded-[var(--kw-r-lg)] bg-raised p-3.5 ring-1 ring-inset ring-hairline-strong"
    >
      <div className={phone ? 'grid gap-3' : 'grid grid-cols-2 gap-2.5'}>
        <div className={sectionCls}>
          <label htmlFor={ids.name} className={labelCls}>
            Name
          </label>
          <input ref={nameRef} id={ids.name} className={inputCls} value={name} maxLength={NAME_MAX} autoComplete="off" onFocus={onListen} onChange={(e) => setName(e.target.value)} />
        </div>
        <fieldset className={sectionCls}>
          <legend className={`${labelCls} mb-2`}>
            Birthday <span className="font-normal text-muted">(optional)</span>
          </legend>
          <div className="flex gap-2">
            <label htmlFor={ids.day} className="sr-only">
              Day
            </label>
            <select id={ids.day} className={`${inputCls} w-24`} value={day} onChange={(e) => setDay(e.target.value)}>
              <option value="">Day</option>
              {Array.from({ length: 31 }, (_, i) => (
                <option key={i + 1} value={String(i + 1)}>
                  {i + 1}
                </option>
              ))}
            </select>
            <label htmlFor={ids.month} className="sr-only">
              Month
            </label>
            <select id={ids.month} className={inputCls} value={month} onChange={(e) => setMonth(e.target.value)}>
              <option value="">Month</option>
              {MONTH_NAMES.map((m, i) => (
                <option key={m} value={String(i + 1)}>
                  {m}
                </option>
              ))}
            </select>
          </div>
        </fieldset>
      </div>
      {halfDate ? (
        <p className="text-meta text-bad" role="status">
          {month && day ? 'That day isn’t in that month.' : 'Pick both the day and the month, or neither.'}
        </p>
      ) : null}
      <div className={sectionCls}>
        <span id={`${ids.name}-rel`} className={labelCls}>
          Who are they to you?
        </span>
        <div role="group" aria-labelledby={`${ids.name}-rel`} className="flex flex-wrap gap-2">
          {RELATIONS.map((r) => (
            <Chip key={r} phone={phone} on={relation === r} onClick={() => setRelation(relation === r ? null : r)}>
              {r}
            </Chip>
          ))}
        </div>
      </div>
      {why ? <BadMsg head={why} /> : null}
      <div className="flex flex-wrap gap-2">
        <button type="submit" className="kw-button kw-button-quiet kw-button-edge" disabled={!n || halfDate || busy}>
          {n ? `Add ${n}` : 'Add'}
        </button>
        <button type="button" className="kw-button kw-button-quiet" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}

// ── 5 Nudges ────────────────────────────────────────────────────────────────────────────────────

export function NudgesStep({ spaceId, phone, headingRef, setSaver }: StepProps) {
  const [max, setMax] = useState(3);
  const [from, setFrom] = useState('22:00');
  const [to, setTo] = useState('07:00');
  const [editQuiet, setEditQuiet] = useState(false);
  /** What the server has; null until it answered. */
  const saved = useRef<NudgeSaved | null>(null);
  /** What the person changed here: a late answer fills only the rest, and Next saves nothing else. */
  const touched = useRef<NudgeTouched>({});
  const permission = notificationPermission();
  /** The saved nudges a day, for the line; null until the server answered. */
  const [savedMax, setSavedMax] = useState<number | null>(null);
  /** null: nothing is picked. My phone counts only once the browser said yes, so a refusal leaves the earlier pick. */
  const [where, setWhere] = useState<NudgeWhere | null>(permission === 'granted' ? 'phone' : null);
  const [refused, setRefused] = useState<PingPermission | null>(null);
  const [pushNote, setPushNote] = useState<string | null>(null);
  /** The latest tap: the browser's answer to an older one no longer counts. */
  const tap = useRef(0);
  const ids = { from: useId(), to: useId() };

  useEffect(() => {
    let live = true;
    lifeSettingsSource.get(spaceId).then(
      (s) => {
        if (!live) return;
        saved.current = s;
        setSavedMax(s.quiet_max);
        const c = nudgeChoice(s.quiet_max, readNudgeChoice(spaceId), notificationPermission() === 'granted');
        if (!touched.current.where) setWhere(c.where);
        if (!touched.current.max) setMax(c.max);
        if (!touched.current.from) setFrom(s.quiet_from);
        if (!touched.current.to) setTo(s.quiet_to);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [spaceId]);

  const save = async () => {
    const t = touched.current;
    if (!Object.keys(t).length) return true;
    const choice = { where, max };
    if (!saved.current && t.where && !t.max && where !== 'today') {
      // The settings couldn't be read. Turning pings on needs the saved number, so ask again; failing stays on the step.
      saved.current = await lifeSettingsSource.get(spaceId);
      choice.max = nudgeChoice(saved.current.quiet_max, readNudgeChoice(spaceId), false).max;
      setMax(choice.max);
      setSavedMax(saved.current.quiet_max);
    }
    // Only in Today is saved as no nudges a day: the server then sends none, and Today still has everything.
    const patch = nudgePatch(saved.current, t, { ...choice, from, to });
    if (Object.keys(patch).length) saved.current = await lifeSettingsSource.put(spaceId, patch);
    if (where && (t.where || t.max)) keepNudgeChoice(spaceId, { where, max: choice.max });
    return true;
  };
  const saveRef = useRef(save);
  saveRef.current = save;
  useEffect(() => {
    setSaver(() => saveRef.current());
    return () => setSaver(null);
  }, [setSaver]);

  const pick = async (w: NudgeWhere) => {
    const mine = ++tap.current;
    setRefused(null);
    setPushNote(null);
    if (w === 'phone') {
      let p = notificationPermission();
      if (p === 'default') p = await Notification.requestPermission().catch(() => 'default' as const);
      if (mine !== tap.current) return;
      if (p !== 'granted') {
        setRefused(p);
        if (where === 'phone') {
          // It was allowed when they picked it and isn't any more, so there is no earlier pick to keep.
          delete touched.current.where;
          setWhere(null);
        }
        return;
      }
    }
    touched.current.where = true;
    setWhere(w);
    if (w !== 'phone') return;
    localStorage.setItem(BROWSER_NOTIFY_KEY, 'on');
    try {
      const reg = await swRegistration();
      if (reg) await subscribePush(reg);
    } catch {
      if (mine === tap.current) setPushNote('Nudges show while this app is open. For when it’s closed, turn on notifications in Settings.');
    }
  };

  const step = (by: number) => {
    touched.current.max = true;
    setMax((n) => Math.min(10, Math.max(0, n + by)));
  };
  const hours = (which: 'from' | 'to', v: string) => {
    if (!v) return;
    touched.current[which] = true;
    (which === 'from' ? setFrom : setTo)(v);
  };
  const note = refused ? phoneRefused(refused, where) : pushNote;
  // Rows wrap rather than squeeze: with large text the control drops under its words (Mira 12).
  const row = 'flex flex-wrap items-center gap-x-3 gap-y-2 border-t border-hairline px-3.5 py-3';
  const words = 'min-w-0 flex-[1_1_8rem]';
  const icon = 'shrink-0 text-muted';
  return (
    <>
      <Talk ref={headingRef} moment="happy" phone={phone} title="How should I nudge you?" sub="I stay quiet unless it matters." />
      <div className="rounded-[var(--kw-r-lg)] bg-raised ring-1 ring-inset ring-hairline-strong">
        <div className="grid gap-2.5 px-3.5 py-3">
          <p id="ob-where" className="text-ui font-semibold text-ink">
            Where should nudges go?
          </p>
          <div role="group" aria-labelledby="ob-where" className="flex flex-wrap gap-1 rounded-[var(--kw-r-sm)] bg-sunken p-[3px] ring-1 ring-inset ring-hairline-strong">
            {(
              [
                ['phone', 'My phone', <Smartphone key="i" size={14} aria-hidden="true" />],
                ['telegram', 'Telegram', <Send key="i" size={14} aria-hidden="true" />],
                ['today', 'Only in Today', <Sun key="i" size={14} aria-hidden="true" />],
              ] as Array<[NudgeWhere, string, React.ReactNode]>
            ).map(([k, label, ic]) => (
              <button
                key={k}
                type="button"
                aria-pressed={where === k}
                onClick={() => pick(k)}
                className={`kw-ob-seg kw-focus inline-flex min-h-[44px] min-w-0 flex-[1_1_4.75rem] items-center justify-center gap-1.5 rounded-[8px] px-2 text-center text-ui min-[480px]:whitespace-nowrap ${phone ? '' : 'min-[480px]:min-h-[38px]'} ${
                  where === k ? 'bg-accent font-semibold text-on-accent' : 'text-ink2'
                }`}
              >
                <span className="hidden min-[480px]:contents">{ic}</span>
                {label}
              </button>
            ))}
          </div>
          {/* Always on the page, so a screen reader hears the text change; out of the layout while it's empty. */}
          <p role="status" className={note ? 'text-meta text-ink2' : 'sr-only'}>
            {note}
          </p>
          {where === null ? <Told>{nothingPicked(permission, savedMax, !!refused)}</Told> : null}
          {where === 'telegram' ? <Told>Connect Telegram in Settings › Connections, and your nudges go there too.</Told> : null}
          {where === 'today' ? <Told>{PINGS_OFF}</Told> : null}
        </div>
        {where === 'today' || where === null ? null : (
          <>
            <div className={row}>
              <Bell size={18} aria-hidden="true" className={icon} />
              <div className={words}>
                <p className="text-ui font-semibold text-ink">Nudges a day</p>
                <p className="text-meta text-muted">Everything else waits in Today</p>
              </div>
              <div className="flex items-center gap-1" role="group" aria-label="Nudges a day">
                <button type="button" aria-label="Fewer nudges" disabled={max <= 0} onClick={() => step(-1)} className="kw-focus grid h-11 w-11 place-items-center rounded-[var(--kw-r-sm)] bg-sunken text-ink2 ring-1 ring-inset ring-hairline-strong disabled:opacity-40">
                  <Minus size={14} aria-hidden="true" />
                </button>
                <b className="w-8 text-center text-body font-semibold tabular-nums text-ink" aria-live="polite">
                  {max}
                </b>
                <button type="button" aria-label="More nudges" disabled={max >= 10} onClick={() => step(1)} className="kw-focus grid h-11 w-11 place-items-center rounded-[var(--kw-r-sm)] bg-sunken text-ink2 ring-1 ring-inset ring-hairline-strong disabled:opacity-40">
                  <Plus size={14} aria-hidden="true" />
                </button>
              </div>
            </div>
            <div className={row}>
              <AlarmClock size={18} aria-hidden="true" className={icon} />
              <div className={words}>
                <p className="text-ui font-semibold text-ink">“Leave now” always comes through</p>
                <p className="text-meta text-muted">Only for things that can’t wait</p>
              </div>
              <Locked />
            </div>
            <div className={row}>
              <Moon size={18} aria-hidden="true" className={icon} />
              <div className={words}>
                <p className="text-ui font-semibold text-ink">Quiet hours</p>
                {!editQuiet ? <p className="text-meta tabular-nums text-muted">{`${from} to ${to}`}</p> : null}
              </div>
              {editQuiet ? (
                <div className="flex w-full flex-wrap items-end gap-3 pl-[30px]">
                  <label htmlFor={ids.from} className="grid gap-1 text-meta text-muted">
                    From
                    <input id={ids.from} type="time" className={`${inputCls} w-32`} value={from} onChange={(e) => hours('from', e.target.value)} />
                  </label>
                  <label htmlFor={ids.to} className="grid gap-1 text-meta text-muted">
                    To
                    <input id={ids.to} type="time" className={`${inputCls} w-32`} value={to} onChange={(e) => hours('to', e.target.value)} />
                  </label>
                  <button type="button" className="kw-button kw-button-quiet kw-button-edge" onClick={() => setEditQuiet(false)}>
                    Done
                  </button>
                </div>
              ) : (
                <button type="button" className="kw-button kw-button-quiet" aria-label={`Change quiet hours, now ${from} to ${to}`} onClick={() => setEditQuiet(true)}>
                  Change
                </button>
              )}
            </div>
          </>
        )}
      </div>
    </>
  );
}

/** A setting that can't be turned off in v1: a plain chip, never a switch that does nothing. */
function Locked() {
  return (
    <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-sunken px-2.5 py-1 text-meta font-semibold text-ink2 ring-1 ring-inset ring-hairline-strong">
      <Lock size={12} aria-hidden="true" />
      Always
    </span>
  );
}

/** The privacy line (phone: under Hello's button; desktop: the step list's foot). */
export function Stays({ className = '' }: { className?: string }) {
  return (
    <Told className={className} icon={<ShieldCheck size={14} className="text-ok" aria-hidden="true" />}>
      {PRIVACY_LINE}
    </Told>
  );
}
