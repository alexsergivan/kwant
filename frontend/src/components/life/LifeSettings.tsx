// kwant Life F3: Settings › This space › Life (spec §9, §11 F3; design 09-settings-life-*, kwant-cloud 06-calendar-*).
// Head: the creature, "Life", the switch and the one honest line. On: Where kwant looks (calendar link, contacts,
// forward address on self-hosted only, the Tell box), What kwant prepares (seven kinds; My birthday holds its date),
// Quiet (nudges a day, Leave now, quiet hours), What kwant may do alone (maps lookups, two locked Never rows) and
// Your data (Export everything, Forget my Life data). Off: one sentence, data kept, and Your data.

import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  AlarmClock,
  Bell,
  BookUser,
  Cake,
  CalendarDays,
  Check,
  Download,
  Gift,
  Loader2,
  Lock,
  Mail,
  Map as MapIcon,
  MapPin,
  MessageSquare,
  Minus,
  Moon,
  Package,
  Plane,
  Plus,
  Receipt,
  Send,
  ShieldCheck,
  SquareParking,
  Trash2,
  Wallet,
} from 'lucide-react';
import { ModernAvatar } from '../ModernAvatar';
import { PixelMoon, PixelStar } from './TodayPage';
import { CalendarHelpSheet } from './CalendarHelpSheet';
import { LG_QUERY } from '../../layout';
import { useMedia } from '../../useMedia';
import { lifeStore } from '../../life/lifeStore';
import { takeAboutYouAsk } from '../../life/aboutYou';
import { AboutYou, ComposioLeft } from './about/AboutYou';
import {
  CALENDAR_WHY,
  LIFE_KINDS,
  LIFE_KIND_LABELS,
  LifeApiError,
  LifeKind,
  LifeSettings as Settings,
  LifeSettingsPatch,
  LifeSource,
  MONTH_NAMES,
  ONLY_YOU,
  VAULT_LOCKED,
  birthdayText,
  birthdayValue,
  checkCalendarLink,
  checkVcard,
  clampQuiet,
  daysIn,
  foundLine,
  lifeSettingsSource,
  parseBirthday,
} from '../../life/settings';

export const LIFE_HEAD = 'Runs in your kwant, on your AI plan. Nothing is sent or bought without your yes.';
export const LIFE_OFF_LINE = 'Life is off. Nothing here is looked at, and Today is hidden. What Life already knows is kept.';
/** Right after Forget there is nothing kept, so the off line drops its last sentence (Mira, 503943ab6). */
export const LIFE_OFF_LINE_FORGOT = 'Life is off. Nothing here is looked at, and Today is hidden.';

const KIND_ICON: Record<LifeKind, React.ReactNode> = {
  trip: <Plane size={16} />,
  birthday_mine: <Cake size={16} />,
  birthday_theirs: <Gift size={16} />,
  appointment: <MapPin size={16} />,
  renewal: <Receipt size={16} />,
  return_by: <Package size={16} />,
  parked: <SquareParking size={16} />,
};
const KIND_HINT: Partial<Record<LifeKind, string>> = {
  parked: 'Uses your phone’s location only when you tap “I parked here”',
};

const group = 'overflow-hidden rounded-[var(--kw-r-lg)] bg-surface-raised ring-1 ring-hairline-strong';
const rowCls = 'flex items-center gap-3 border-b border-hairline px-4 py-3 last:border-b-0';
const fieldCls =
  'w-full min-w-0 rounded-[var(--kw-r-md)] bg-surface-main px-3 py-2 text-ui text-ink ring-1 placeholder:text-muted focus:outline-none focus-visible:ring-2 focus-visible:ring-focus';

// ---------------------------------------------------------------------------

function Toggle({ on, label, hint, onFlip, phone, disabled }: { on: boolean; label: string; hint?: string; onFlip: () => void; phone: boolean; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      title={hint}
      disabled={disabled}
      onClick={onFlip}
      data-life-toggle={label}
      className={`relative shrink-0 rounded-full transition-colors before:absolute before:-inset-2 before:content-[''] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus disabled:cursor-not-allowed disabled:opacity-60 ${
        phone ? 'h-7 w-12' : 'h-6 w-10'
      } ${on ? 'bg-accent' : 'bg-control-edge'}`}
    >
      <span
        aria-hidden
        className={`absolute left-0.5 top-0.5 rounded-full bg-white transition-transform motion-reduce:transition-none ${phone ? 'h-6 w-6' : 'h-5 w-5'} ${
          on ? (phone ? 'translate-x-5' : 'translate-x-4') : ''
        }`}
      />
    </button>
  );
}

function Row({ icon, title, sub, children, id }: { icon: React.ReactNode; title: React.ReactNode; sub?: React.ReactNode; children?: React.ReactNode; id?: string }) {
  return (
    <div className={rowCls} data-life-row={id}>
      <span aria-hidden className="shrink-0 text-muted">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <div className="text-ui font-medium text-ink [overflow-wrap:anywhere]">{title}</div>
        {sub && <div className="text-meta text-muted [overflow-wrap:anywhere]">{sub}</div>}
      </div>
      {children}
    </div>
  );
}

const Chip = ({ children, lock }: { children: React.ReactNode; lock?: boolean }) => (
  <span className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full bg-surface-main px-2.5 py-1 text-meta font-medium text-muted ring-1 ring-hairline">
    {lock && <Lock size={12} aria-hidden />}
    {children}
  </span>
);

function Group({ title, children, name, className = '' }: { title: string; children: React.ReactNode; name: string; className?: string }) {
  const id = useId();
  return (
    <section aria-labelledby={id} data-life-group={name} className={`min-w-0 ${className}`}>
      <h3 id={id} className="mb-2 text-ui font-semibold text-ink">
        {title}
      </h3>
      <div className={group}>{children}</div>
    </section>
  );
}

function Buddy({ on, size }: { on: boolean; size: number }) {
  return (
    <span className="relative inline-grid shrink-0 place-items-center rounded-[var(--kw-r-md)] bg-surface-raised ring-1 ring-hairline" style={{ width: size, height: size }}>
      <ModernAvatar role="brand" name="kwant" size={Math.round(size * 0.78)} mood={on ? 'finished' : 'idle'} face="mood" lineKind="none" />
      <span className="absolute -right-1 -top-1">{on ? <PixelStar /> : <PixelMoon />}</span>
    </span>
  );
}

// ---------------------------------------------------------------------------

export interface LifeSettingsProps {
  spaceId: string;
  phone: boolean;
  /** Opens Settings › Import & export (Life data is part of the whole-kwant export). */
  onOpenExport?: () => void;
}

type GroupName = 'looks' | 'prepares' | 'quiet' | 'alone' | 'data';
/** Phone and tablet: the mockup's order. Two columns: left then right. In the DOM too, so Tab follows what you see. */
const ONE_COLUMN: GroupName[] = ['looks', 'prepares', 'quiet', 'alone', 'data'];
const TWO_COLUMNS: GroupName[] = ['looks', 'quiet', 'prepares', 'alone', 'data'];
const LEFT = 'lg:float-left lg:clear-left lg:w-[calc(50%-12px)]';
const RIGHT = 'lg:ml-[calc(50%+12px)]';

export function LifeSettings({ spaceId, phone, onOpenExport }: LifeSettingsProps) {
  const twoColumns = useMedia(LG_QUERY) && !phone;
  const [s, setS] = useState<Settings | null>(null);
  const [sources, setSources] = useState<LifeSource[]>([]);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [readOnly, setReadOnly] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  // G1k: Overview (everything below) and About you. "See all in About you" in step 6 opens on About you once.
  const [arrived, setArrived] = useState(takeAboutYouAsk);
  const [tab, setTab] = useState<LifeTab>(arrived ? 'about' : 'overview');

  const load = useCallback(async () => {
    setLoadErr(null);
    try {
      const next = await lifeSettingsSource.get(spaceId);
      setS(next);
      lifeStore.setOn(spaceId, next.on);
      setSources(await lifeSettingsSource.sources(spaceId).catch(() => []));
    } catch (e) {
      if (e instanceof LifeApiError && e.status === 403) setReadOnly(true);
      setLoadErr(e instanceof Error ? e.message : 'Life settings couldn’t load.');
    }
  }, [spaceId]);
  useEffect(() => void load(), [load]);

  // The switch flipped elsewhere (another device, the `life` event): follow it.
  useEffect(
    () =>
      lifeStore.subscribe(() => {
        const on = lifeStore.isOn(spaceId);
        setS((cur) => (cur && cur.on !== on ? { ...cur, on } : cur));
      }),
    [spaceId],
  );

  const fail = (e: unknown) => {
    if (e instanceof LifeApiError && e.status === 403) {
      setReadOnly(true);
      setErr(ONLY_YOU);
    } else setErr(e instanceof Error ? e.message : 'That didn’t work. Try again in a moment.');
  };

  /** Saves one change. The screen shows the server's answer, never a guess. */
  const save = async (key: string, patch: LifeSettingsPatch) => {
    setBusy(key);
    setErr(null);
    try {
      const next = await lifeSettingsSource.put(spaceId, patch);
      setS(next);
      lifeStore.setOn(spaceId, next.on);
    } catch (e) {
      fail(e);
    } finally {
      setBusy(null);
    }
  };

  /** S2 deletes the life_spaces row: Life is off with default settings. Show that, then read the server's answer. */
  const [forgot, setForgot] = useState(false);
  const [left, setLeft] = useState<string[]>([]);
  const [forgetTick, setForgetTick] = useState(0);
  // After a forget the layout changes under the person: put focus on the "Done" line so it isn't lost to <body>.
  useEffect(() => {
    if (forgetTick) document.querySelector<HTMLElement>('[data-life-settings] [data-forget-done]')?.focus();
  }, [forgetTick]);
  const onForgotten = (composioLeft: string[] = []) => {
    setForgot(true);
    setLeft(composioLeft);
    setForgetTick((n) => n + 1);
    setSources([]);
    setS((cur) => (cur ? { ...cur, on: false } : cur));
    void load();
  };

  if (!s) {
    return (
      <div className="py-10 text-center" data-life-settings data-state={loadErr ? 'error' : 'loading'}>
        {loadErr ? (
          <>
            <p className="text-ui text-ink">Life settings couldn’t load.</p>
            <p className="mt-1 text-meta text-muted">{loadErr}</p>
            {!readOnly && (
              <button type="button" onClick={() => void load()} className="kw-button kw-button-quiet kw-button-edge mt-3 min-h-[44px]">
                Try again
              </button>
            )}
          </>
        ) : (
          <p className="inline-flex items-center gap-2 text-meta text-muted" role="status">
            <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden /> Loading Life settings…
          </p>
        )}
      </div>
    );
  }

  const off = !s.on;
  // Each group once. Where it sits is the order below plus LEFT/RIGHT; what it holds is here.
  const groups: Record<GroupName, React.ReactNode> = {
    looks: (
      <Group title="Where kwant looks" name="looks" className={LEFT}>
        <CalendarRow spaceId={spaceId} sources={sources} setSources={setSources} phone={phone} readOnly={readOnly} onError={fail} />
        <ContactsRow spaceId={spaceId} sources={sources} setSources={setSources} readOnly={readOnly} onError={fail} />
        {!s.hosted && s.forward_address && <ForwardRow address={s.forward_address} />}
        <TellRow spaceId={spaceId} readOnly={readOnly} />
      </Group>
    ),
    prepares: (
      <Group title="What kwant prepares" name="prepares" className={`${RIGHT} lg:!mt-0`}>
        {LIFE_KINDS.map((k) =>
          k === 'birthday_mine' ? (
            <BirthdayRow
              key={k}
              on={s.kinds[k]}
              value={s.my_birthday}
              phone={phone}
              disabled={readOnly || busy === k || busy === 'my_birthday'}
              onFlip={() => void save(k, { kinds: { [k]: !s.kinds[k] } })}
              onSave={(v) => void save('my_birthday', { my_birthday: v })}
            />
          ) : (
            <Row key={k} id={k} icon={KIND_ICON[k]} title={LIFE_KIND_LABELS[k]} sub={KIND_HINT[k]}>
              <Toggle on={s.kinds[k]} label={LIFE_KIND_LABELS[k]} phone={phone} disabled={readOnly || busy === k} onFlip={() => void save(k, { kinds: { [k]: !s.kinds[k] } })} />
            </Row>
          ),
        )}
      </Group>
    ),
    quiet: (
      <Group title="Quiet" name="quiet" className={LEFT}>
        <Row icon={<Bell size={16} />} title="Nudges a day" sub="Everything else waits in Today">
          <Stepper value={s.quiet_max} disabled={readOnly || busy === 'quiet_max'} onChange={(n) => void save('quiet_max', { quiet_max: n })} />
        </Row>
        <Row icon={<AlarmClock size={16} />} title="“Leave now” always comes through" sub="Only for things that can’t wait">
          <Chip>Always</Chip>
        </Row>
        <QuietHours from={s.quiet_from} to={s.quiet_to} disabled={readOnly || busy === 'quiet'} onSave={(from, to) => void save('quiet', { quiet_from: from, quiet_to: to })} />
      </Group>
    ),
    alone: (
      <Group title="What kwant may do alone" name="alone" className={RIGHT}>
        <Row icon={<MapIcon size={16} />} title="Look up maps and weather" sub={s.geo_on ? 'Shares your start and destination with public map and weather services, never event titles or notes' : 'Off: cards show Maps links only'} id="geo">
          <Toggle on={s.geo_on} label="Look up maps and weather" phone={phone} disabled={readOnly || busy === 'geo_on'} onFlip={() => void save('geo_on', { geo_on: !s.geo_on })} />
        </Row>
        <Row icon={<Wallet size={16} />} title="Spend money" sub="kwant shows prices. You buy." id="spend">
          <Chip lock>Never</Chip>
        </Row>
        <Row icon={<Send size={16} />} title="Send email or messages for you" sub="Drafts only. You tap Send." id="send">
          <Chip lock>Never</Chip>
        </Row>
      </Group>
    ),
    data: <YourData spaceId={spaceId} phone={phone} readOnly={readOnly} onOpenExport={onOpenExport} onForgotten={onForgotten} done={forgot} left={left} onError={fail} className={RIGHT} />,
  };

  return (
    <div data-life-settings data-state={off ? 'off' : 'on'} className="space-y-6">
      <header className="space-y-3">
        <div className="flex items-start gap-4">
          <Buddy on={!off} size={phone ? 48 : 56} />
          <div className="min-w-0 flex-1">
            <h2 id="life-settings-title" className="text-title font-semibold">
              Life
            </h2>
            <p className="text-body text-ink2 [text-wrap:balance]">kwant looks ahead and prepares things. You say yes.</p>
          </div>
          <Toggle on={s.on} label="Life" phone={phone} disabled={readOnly || busy === 'on'} onFlip={() => void save('on', { on: !s.on })} />
        </div>
        <p className="flex items-start gap-2 text-meta text-muted">
          <ShieldCheck size={14} aria-hidden className="mt-0.5 shrink-0 text-ok" />
          <span>{LIFE_HEAD}</span>
        </p>
        {err && (
          <p role="alert" className="rounded-[var(--kw-r-md)] bg-bad-soft px-3 py-2 text-meta text-ink">
            {err}
          </p>
        )}
      </header>

      <LifeTabs tab={tab} onTab={setTab} />

      {tab === 'about' ? (
        <div role="tabpanel" id="life-tab-about" aria-labelledby="life-tab-about-btn" tabIndex={-1}>
          <AboutYou
            spaceId={spaceId}
            phone={phone}
            arrived={arrived}
            onArrived={() => setArrived(false)}
            onAppsChanged={() => void lifeSettingsSource.sources(spaceId).then(setSources, () => undefined)}
          />
        </div>
      ) : off ? (
        <>
          <p className="text-ui text-ink2" data-life-off>
            {forgot ? LIFE_OFF_LINE_FORGOT : LIFE_OFF_LINE}
          </p>
          <YourData spaceId={spaceId} phone={phone} readOnly={readOnly} onOpenExport={onOpenExport} onForgotten={onForgotten} done={forgot} left={left} onError={fail} />
        </>
      ) : (
        // One list, one parent: the keys let React move a group when the window crosses `lg`, never build it again,
        // so turning a tablet keeps what was typed. From `lg` the left groups float and the right ones flow beside them.
        <div className="flow-root space-y-6" data-life-groups>
          {(twoColumns ? TWO_COLUMNS : ONE_COLUMN).map((name) => (
            <React.Fragment key={name}>{groups[name]}</React.Fragment>
          ))}
        </div>
      )}
    </div>
  );
}

type LifeTab = 'overview' | 'about';
const LIFE_TABS: Array<{ key: LifeTab; label: string }> = [
  { key: 'overview', label: 'Overview' },
  { key: 'about', label: 'About you' },
];

/** Overview | About you (G1k). A real tablist: one tab stop, arrows and Home/End move, the panel follows. */
function LifeTabs({ tab, onTab }: { tab: LifeTab; onTab: (t: LifeTab) => void }) {
  const refs = useRef<Array<HTMLButtonElement | null>>([]);
  const go = (i: number) => {
    const n = (i + LIFE_TABS.length) % LIFE_TABS.length;
    onTab(LIFE_TABS[n].key);
    refs.current[n]?.focus();
  };
  return (
    <div role="tablist" aria-label="Life" className="inline-flex max-w-full flex-wrap gap-1 rounded-[var(--kw-r-md)] bg-sunken p-1 ring-1 ring-inset ring-hairline" data-life-tabs>
      {LIFE_TABS.map((t, i) => {
        const on = tab === t.key;
        return (
          <button
            key={t.key}
            ref={(el) => {
              refs.current[i] = el;
            }}
            type="button"
            role="tab"
            id={`life-tab-${t.key}-btn`}
            aria-selected={on}
            aria-controls={t.key === 'about' ? 'life-tab-about' : undefined}
            tabIndex={on ? 0 : -1}
            onClick={() => onTab(t.key)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowRight') (e.preventDefault(), go(i + 1));
              else if (e.key === 'ArrowLeft') (e.preventDefault(), go(i - 1));
              else if (e.key === 'Home') (e.preventDefault(), go(0));
              else if (e.key === 'End') (e.preventDefault(), go(LIFE_TABS.length - 1));
            }}
            className={`kw-focus min-h-[44px] rounded-[var(--kw-r-sm)] px-3.5 text-ui md:min-h-[36px] ${on ? 'bg-raised font-semibold text-ink ring-1 ring-hairline-strong' : 'text-ink2 hover:text-ink'}`}
            data-life-tab={t.key}
          >
            {t.label}
          </button>
        );
      })}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Where kwant looks

type SourceRowProps = { spaceId: string; sources: LifeSource[]; setSources: React.Dispatch<React.SetStateAction<LifeSource[]>>; readOnly: boolean; onError: (e: unknown) => void };

function CalendarRow({ spaceId, sources, setSources, phone, readOnly, onError }: SourceRowProps & { phone: boolean }) {
  const cal = sources.find((x) => x.kind === 'ics');
  const [link, setLink] = useState('');
  const [why, setWhy] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [help, setHelp] = useState(false);
  const id = useId();

  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    const c = checkCalendarLink(link);
    if (!c.ok) {
      setWhy(CALENDAR_WHY[c.why]);
      return;
    }
    setBusy(true);
    setWhy(null);
    try {
      const src = await lifeSettingsSource.addSource(spaceId, { kind: 'ics', url: c.url });
      setSources((xs) => [...xs.filter((x) => x.id !== src.id), src]);
      setLink('');
    } catch (err) {
      // The server's refusal (public_only, not a calendar) is shown under the field, in its words.
      if (err instanceof LifeApiError && err.status !== 403) setWhy(err.message);
      else onError(err);
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    if (!cal) return;
    setBusy(true);
    try {
      await lifeSettingsSource.removeSource(spaceId, cal.id);
      setSources((xs) => xs.filter((x) => x.id !== cal.id));
    } catch (err) {
      onError(err);
    } finally {
      setBusy(false);
    }
  };

  if (cal) {
    const found = foundLine(cal.found);
    return (
      <Row icon={<CalendarDays size={16} />} title="Calendar" sub={<>{cal.label}{found ? <span className="block">{found}</span> : null}{cal.last_error ? <span className="block text-warn">{cal.last_error}</span> : null}</>} id="calendar">
        <div className="flex shrink-0 flex-col items-end gap-1">
          {!cal.last_error && (
            <span className="inline-flex items-center gap-1 text-meta font-medium text-ok">
              <Check size={14} aria-hidden /> Connected
            </span>
          )}
          <button type="button" onClick={() => void remove()} disabled={readOnly || busy} className="kw-button kw-button-quiet kw-button-sm min-h-[44px] md:min-h-0">
            Remove
          </button>
        </div>
      </Row>
    );
  }
  return (
    <div className={rowCls} data-life-row="calendar">
      <span aria-hidden className="shrink-0 self-start pt-0.5 text-muted">
        <CalendarDays size={16} />
      </span>
      <form onSubmit={add} className="min-w-0 flex-1" noValidate>
        <label htmlFor={`${id}-link`} className="block text-ui font-medium text-ink">
          Add your calendar link
        </label>
        <p className="text-meta text-muted">Appointments, birthdays and trips, from the calendar you already use.</p>
        <div className={`mt-2 flex gap-2 ${phone ? 'flex-col' : 'lg:flex-col'}`}>
          <input
            id={`${id}-link`}
            value={link}
            onChange={(e) => {
              setLink(e.target.value);
              setWhy(null);
            }}
            inputMode="url"
            autoComplete="off"
            spellCheck={false}
            placeholder="https://… or webcal://…"
            aria-invalid={!!why}
            aria-describedby={`${id}-hint`}
            disabled={readOnly}
            className={`${fieldCls} ${phone ? 'min-h-[44px]' : ''} ${why ? 'ring-bad' : 'ring-hairline-strong'}`}
          />
          <button type="submit" disabled={readOnly || busy} className={`kw-button kw-button-primary shrink-0 ${phone ? 'min-h-[44px] w-full' : 'lg:w-full'}`}>
            {busy ? <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden /> : null} Add calendar
          </button>
        </div>
        <p id={`${id}-hint`} className={`mt-1 text-meta ${why ? 'text-bad' : 'text-muted'}`} role={why ? 'alert' : undefined}>
          {why ?? 'kwant only reads it, every 30 minutes, and keeps it locked away. Remove it any time.'}
        </p>
        <button type="button" onClick={() => setHelp(true)} className="mt-1 min-h-[44px] text-meta font-medium text-ink underline decoration-hairline-strong underline-offset-2 hover:decoration-current md:min-h-0" data-calendar-help-open>
          Where do I find my calendar link?
        </button>
      </form>
      {help && <CalendarHelpSheet phone={phone} onClose={() => setHelp(false)} />}
    </div>
  );
}

function ContactsRow({ spaceId, sources, setSources, readOnly, onError }: SourceRowProps) {
  const card = sources.find((x) => x.kind === 'vcard');
  const file = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [why, setWhy] = useState<string | null>(null);

  const pick = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const f = e.target.files?.[0];
    e.target.value = '';
    if (!f) return;
    setWhy(null);
    const text = f.size <= 5 * 1024 * 1024 ? await f.text() : '';
    const bad = checkVcard(f.name, f.size, text);
    if (bad) {
      setWhy(bad);
      return;
    }
    setBusy(true);
    try {
      const src = await lifeSettingsSource.addSource(spaceId, { kind: 'vcard', text, name: f.name });
      setSources((xs) => [...xs.filter((x) => x.kind !== 'vcard'), src]);
    } catch (err) {
      if (err instanceof LifeApiError && err.status !== 403) setWhy(err.message);
      else onError(err);
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    if (!card) return;
    setBusy(true);
    try {
      await lifeSettingsSource.removeSource(spaceId, card.id);
      setSources((xs) => xs.filter((x) => x.id !== card.id));
    } catch (err) {
      onError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Row
      icon={<BookUser size={16} />}
      title="Contacts"
      sub={why ? <span className="text-warn" role="alert">{why}</span> : card ? `${card.label} · birthdays only` : 'Birthdays only, from a contacts file (.vcf)'}
      id="contacts"
    >
      <input ref={file} type="file" accept=".vcf,text/vcard,text/x-vcard" className="sr-only" tabIndex={-1} aria-hidden onChange={(e) => void pick(e)} data-vcard-input />
      {card ? (
        <button type="button" onClick={() => void remove()} disabled={readOnly || busy} className="kw-button kw-button-quiet kw-button-sm min-h-[44px] md:min-h-0">
          Remove
        </button>
      ) : (
        <button type="button" onClick={() => file.current?.click()} disabled={readOnly || busy} className="kw-button kw-button-quiet kw-button-edge shrink-0 min-h-[44px] md:min-h-0">
          {busy ? <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden /> : null} Add file
        </button>
      )}
    </Row>
  );
}

function ForwardRow({ address }: { address: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(address);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      /* the address stays selectable */
    }
  };
  return (
    <Row icon={<Mail size={16} />} title="Forward bookings here" sub={<span className="select-all font-mono">{address}</span>} id="forward">
      <button type="button" onClick={() => void copy()} className="kw-button kw-button-quiet kw-button-sm min-h-[44px] md:min-h-0" aria-live="polite">
        {copied ? 'Copied' : 'Copy'}
      </button>
    </Row>
  );
}

function TellRow({ spaceId, readOnly }: { spaceId: string; readOnly: boolean }) {
  const [text, setText] = useState('');
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const send = async (e: React.FormEvent) => {
    e.preventDefault();
    const t = text.trim();
    if (!t) return;
    setBusy(true);
    setNote(null);
    try {
      await lifeSettingsSource.tell(spaceId, t.slice(0, 2000));
      setText('');
      setNote({ ok: true, text: 'Got it. I’ll prepare it and show you in Today.' });
    } catch (err) {
      setNote({ ok: false, text: err instanceof Error ? err.message : 'That didn’t reach kwant. Your words stay in the box.' });
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={rowCls} data-life-row="tell">
      <span aria-hidden className="shrink-0 self-start pt-0.5 text-muted">
        <MessageSquare size={16} />
      </span>
      <form onSubmit={send} className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <label htmlFor={`${id}-tell`} className="flex-1 text-ui font-medium text-ink">
            What you tell kwant
          </label>
          <Chip>Always on</Chip>
        </div>
        <div className="mt-2 flex gap-2">
          <input id={`${id}-tell`} value={text} maxLength={2000} onChange={(e) => setText(e.target.value)} placeholder="Mum visits Jan 10 to 14" disabled={readOnly} className={`${fieldCls} ring-hairline-strong min-h-[44px] md:min-h-0`} />
          <button type="submit" disabled={readOnly || busy || !text.trim()} className="kw-button kw-button-quiet kw-button-edge shrink-0 min-h-[44px] md:min-h-0">
            Tell
          </button>
        </div>
        {note && (
          <p className={`mt-1 text-meta ${note.ok ? 'text-ok' : 'text-warn'}`} role="status">
            {note.text}
          </p>
        )}
      </form>
    </div>
  );
}

// ---------------------------------------------------------------------------
// What kwant prepares: My birthday holds its date

function BirthdayRow({ on, value, phone, disabled, onFlip, onSave }: { on: boolean; value: string | null; phone: boolean; disabled: boolean; onFlip: () => void; onSave: (v: string | null) => void }) {
  const b = parseBirthday(value);
  const [editing, setEditing] = useState(false);
  const [month, setMonth] = useState(b?.month ?? 1);
  const [day, setDay] = useState(b?.day ?? 1);
  const id = useId();
  useEffect(() => {
    if (!editing && b) {
      setMonth(b.month);
      setDay(b.day);
    }
  }, [editing, b?.month, b?.day]); // eslint-disable-line react-hooks/exhaustive-deps
  const shown = birthdayText(value);
  const sub = shown ? `${shown} · from you` : 'Tell kwant the date and it offers a wishlist a month before';
  return (
    <div className="border-b border-hairline px-4 py-3 last:border-b-0" data-life-row="birthday_mine">
      <div className="flex items-center gap-3">
        <span aria-hidden className="shrink-0 text-muted">
          {KIND_ICON.birthday_mine}
        </span>
        <div className="min-w-0 flex-1">
          <div className="text-ui font-medium text-ink">My birthday</div>
          <div className="text-meta text-muted">
            {sub}
            {!editing && (
              <>
                {' · '}
                {/* A link in a sentence: data-compact keeps the phone 44 px rule (modern.css) off its line; the ::after
                    is the 44 px target, 16 px up and 12 down, so it ends with the row. */}
                <button type="button" onClick={() => setEditing(true)} disabled={disabled} className="relative font-medium text-ink underline decoration-hairline-strong underline-offset-2 after:absolute after:inset-x-0 after:-bottom-3 after:-top-4 after:content-[''] hover:decoration-current" data-compact data-birthday-edit>
                  {shown ? 'Change' : 'Add date'}
                </button>
              </>
            )}
          </div>
        </div>
        <Toggle on={on} label="My birthday" phone={phone} disabled={disabled} onFlip={onFlip} />
      </div>
      {editing && (
        <form
          className="ml-7 mt-2 flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            onSave(birthdayValue(month, Math.min(day, daysIn(month))));
            setEditing(false);
          }}
        >
          <label className="text-meta text-muted">
            <span className="block">Month</span>
            <select id={`${id}-m`} value={month} onChange={(e) => setMonth(Number(e.target.value))} className={`${fieldCls} ring-hairline-strong min-h-[44px] w-auto md:min-h-0`}>
              {MONTH_NAMES.map((m, i) => (
                <option key={m} value={i + 1}>
                  {m}
                </option>
              ))}
            </select>
          </label>
          <label className="text-meta text-muted">
            <span className="block">Day</span>
            <select value={Math.min(day, daysIn(month))} onChange={(e) => setDay(Number(e.target.value))} className={`${fieldCls} ring-hairline-strong min-h-[44px] w-auto md:min-h-0`}>
              {Array.from({ length: daysIn(month) }, (_, i) => (
                <option key={i + 1} value={i + 1}>
                  {i + 1}
                </option>
              ))}
            </select>
          </label>
          <button type="submit" className="kw-button kw-button-primary min-h-[44px] md:min-h-0">
            Save
          </button>
          <button type="button" onClick={() => setEditing(false)} className="kw-button kw-button-quiet min-h-[44px] md:min-h-0">
            Cancel
          </button>
          {shown && (
            <button
              type="button"
              onClick={() => {
                onSave(null);
                setEditing(false);
              }}
              className="kw-button kw-button-quiet min-h-[44px] md:min-h-0"
            >
              Remove date
            </button>
          )}
        </form>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Quiet

function Stepper({ value, disabled, onChange }: { value: number; disabled: boolean; onChange: (n: number) => void }) {
  const v = clampQuiet(value);
  return (
    <div className="flex shrink-0 items-center rounded-[var(--kw-r-md)] bg-surface-main ring-1 ring-hairline-strong" role="group" aria-label="Nudges a day">
      <button type="button" aria-label="Fewer nudges" disabled={disabled || v <= 0} onClick={() => onChange(v - 1)} className="grid h-11 w-11 place-items-center text-ink2 hover:text-ink disabled:opacity-40">
        <Minus size={16} aria-hidden />
      </button>
      <output aria-live="polite" className="w-6 text-center text-ui font-semibold tabular-nums text-ink" data-quiet-max>
        {v}
      </output>
      <button type="button" aria-label="More nudges" disabled={disabled || v >= 10} onClick={() => onChange(v + 1)} className="grid h-11 w-11 place-items-center text-ink2 hover:text-ink disabled:opacity-40">
        <Plus size={16} aria-hidden />
      </button>
    </div>
  );
}

function QuietHours({ from, to, disabled, onSave }: { from: string; to: string; disabled: boolean; onSave: (from: string, to: string) => void }) {
  const [open, setOpen] = useState(false);
  const [f, setF] = useState(from);
  const [t, setT] = useState(to);
  const id = useId();
  useEffect(() => {
    setF(from);
    setT(to);
  }, [from, to]);
  return (
    <div className="border-b border-hairline last:border-b-0" data-life-row="quiet-hours">
      <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} aria-controls={`${id}-p`} className="flex w-full min-h-[44px] items-center gap-3 px-4 py-3 text-left hover:bg-surface-main/40 focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-focus">
        <Moon size={16} aria-hidden className="shrink-0 text-muted" />
        <span className="min-w-0 flex-1">
          <span className="block text-ui font-medium text-ink">Quiet hours</span>
          <span className="block text-meta text-muted tabular-nums">
            {from} to {to}
          </span>
        </span>
        <span aria-hidden className={`text-muted transition-transform motion-reduce:transition-none ${open ? 'rotate-90' : ''}`}>
          ›
        </span>
      </button>
      {open && (
        <form
          id={`${id}-p`}
          className="flex flex-wrap items-end gap-2 px-4 pb-3 pl-11"
          onSubmit={(e) => {
            e.preventDefault();
            onSave(f, t);
            setOpen(false);
          }}
        >
          <label className="text-meta text-muted">
            <span className="block">From</span>
            <input type="time" value={f} onChange={(e) => setF(e.target.value)} required className={`${fieldCls} ring-hairline-strong min-h-[44px] w-auto md:min-h-0`} />
          </label>
          <label className="text-meta text-muted">
            <span className="block">To</span>
            <input type="time" value={t} onChange={(e) => setT(e.target.value)} required className={`${fieldCls} ring-hairline-strong min-h-[44px] w-auto md:min-h-0`} />
          </label>
          <button type="submit" disabled={disabled || !f || !t || (f === from && t === to)} className="kw-button kw-button-primary min-h-[44px] md:min-h-0">
            Save
          </button>
        </form>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Your data

/** `done` lives in LifeSettings: after a forget Life is off, so this group re-mounts in the off layout. */
function YourData({
  spaceId,
  phone,
  readOnly,
  onOpenExport,
  onForgotten,
  done,
  left = [],
  onError,
  className,
}: {
  spaceId: string;
  phone: boolean;
  readOnly: boolean;
  onOpenExport?: () => void;
  onForgotten: (composioLeft: string[]) => void;
  done: boolean;
  /** G1k (spec §8.3): the Composio accounts a forget couldn't remove, said once each. */
  left?: string[];
  onError: (e: unknown) => void;
  className?: string;
}) {
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [locked, setLocked] = useState<string | null>(null);
  const forget = async () => {
    setBusy(true);
    setLocked(null);
    try {
      const r = await lifeSettingsSource.forget(spaceId);
      setConfirm(false);
      onForgotten(r.composio_left ?? []);
      lifeStore.event({ space_id: spaceId, moment_id: null, state: null, on: r.on });
    } catch (e) {
      // 423 vault_locked: nothing was deleted. Keep the question open and say why, in the server's words.
      if (e instanceof LifeApiError && e.locked) setLocked(e.message || VAULT_LOCKED);
      else onError(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Group title="Your data" name="data" className={className}>
      <Row icon={<Download size={16} />} title="Export everything" sub="Your Life data is in the full kwant export" id="export">
        {onOpenExport && (
          <button type="button" onClick={onOpenExport} className="kw-button kw-button-quiet kw-button-edge shrink-0 min-h-[44px] md:min-h-0">
            Export
          </button>
        )}
      </Row>
      <div className="border-b border-hairline px-4 py-3 last:border-b-0" data-life-row="forget">
        <div className="flex items-center gap-3">
          <Trash2 size={16} aria-hidden className="shrink-0 text-muted" />
          <div className="min-w-0 flex-1">
            <div className="text-ui font-medium text-ink">Forget my Life data</div>
            <div className="text-meta text-muted focus:outline-none" role={done ? 'status' : undefined} tabIndex={done ? -1 : undefined} data-forget-done={done ? '' : undefined}>
              {done ? 'Done. Everything Life knew here is gone.' : 'Moments, cards, receipts and the calendar and contacts you added'}
            </div>
            {done && left.length ? (
              <div className="mt-2">
                <ComposioLeft left={left} />
              </div>
            ) : null}
          </div>
          {!confirm && (
            <button type="button" onClick={() => setConfirm(true)} disabled={readOnly} className="kw-button kw-button-quiet kw-button-edge shrink-0 min-h-[44px] md:min-h-0">
              Forget
            </button>
          )}
        </div>
        {confirm && (
          <div role="group" aria-label="Forget my Life data?" className="ml-7 mt-3 rounded-[var(--kw-r-md)] bg-bad-soft p-3" data-forget-confirm>
            <p className="text-ui text-ink">Forget everything Life knows in this space?</p>
            {locked && (
              <p role="alert" className="mt-2 flex items-start gap-2 text-meta text-ink" data-forget-locked>
                <Lock size={14} aria-hidden className="mt-0.5 shrink-0 text-warn" />
                <span>{locked}</span>
              </p>
            )}
            <p className="mt-1 text-meta text-ink2">Every moment, card and receipt goes, and so do the calendar link and contacts file you added. Your chats, documents and calendar itself are not touched. This can’t be undone.</p>
            <div className={`mt-3 flex gap-2 ${phone ? 'flex-col' : ''}`}>
              <button type="button" onClick={() => void forget()} disabled={busy} className="kw-button kw-button-danger min-h-[44px] md:min-h-0">
                {busy ? <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden /> : null} Forget it all
              </button>
              <button type="button" onClick={() => (setConfirm(false), setLocked(null))} className="kw-button kw-button-quiet min-h-[44px] md:min-h-0" autoFocus>
                Keep it
              </button>
            </div>
          </div>
        )}
      </div>
    </Group>
  );
}

// ---------------------------------------------------------------------------
// Settings › This space › General: the Life switch next to Dev mode (spec §9). The rest lives in the Life tab.

export function LifeSwitchCard({ spaceId, onOpen, phone = false }: { spaceId: string; onOpen: () => void; phone?: boolean }) {
  const [on, setOn] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    lifeSettingsSource.get(spaceId).then(
      (s) => live && (setOn(s.on), lifeStore.setOn(spaceId, s.on)),
      (e: unknown) => live && setErr(e instanceof Error ? e.message : 'Life couldn’t load.'),
    );
    const off = lifeStore.subscribe(() => setOn((cur) => (cur === null ? cur : lifeStore.isOn(spaceId))));
    return () => {
      live = false;
      off();
    };
  }, [spaceId]);
  if (on === null && !err) return null;
  const flip = async () => {
    if (on === null) return;
    setBusy(true);
    setErr(null);
    try {
      const s = await lifeSettingsSource.put(spaceId, { on: !on });
      setOn(s.on);
      lifeStore.setOn(spaceId, s.on);
    } catch (e) {
      setErr(e instanceof LifeApiError && e.status === 403 ? ONLY_YOU : e instanceof Error ? e.message : 'That didn’t work. Try again in a moment.');
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="rounded-[var(--kw-r-lg)] bg-surface-raised p-4 ring-1 ring-hairline-strong" data-life-switch-card>
      <div className="flex items-center gap-3">
        <Buddy on={!!on} size={40} />
        <div className="min-w-0 flex-1">
          <p className="text-ui font-semibold text-ink">Life</p>
          <p className="text-meta text-muted">{on ? 'kwant looks ahead and prepares things here. You say yes.' : 'Trips, birthdays and appointments, prepared for you to say yes.'}</p>
        </div>
        {on !== null && <Toggle on={on} label="Life" phone={phone} disabled={busy} onFlip={() => void flip()} />}
      </div>
      {err && (
        <p role="alert" className="mt-2 text-meta text-warn">
          {err}
        </p>
      )}
      <button type="button" onClick={onOpen} className="mt-2 min-h-[44px] text-meta font-medium text-ink underline decoration-hairline-strong underline-offset-2 hover:decoration-current md:min-h-0" data-life-open>
        Life settings
      </button>
    </div>
  );
}
