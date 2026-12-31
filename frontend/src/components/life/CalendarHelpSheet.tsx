// kwant Life F3: "Where do I find my calendar link?" (Lumi, kwant-cloud/design 06-calendar-help-*; Lin review R4).
// A bottom sheet on phones and a right side panel on desktop. Google / iCloud / Outlook tabs, 4 plain steps each,
// one note on keeping the link private. Escape, the X and Got it close it; focus returns to the opener.

import React, { useEffect, useId, useRef, useState } from 'react';
import { KeyRound, X } from 'lucide-react';
import { useSheetSlide } from '../../useSheetSlide';
import { SheetHandle } from '../SheetHandle';

export type CalendarApp = 'google' | 'icloud' | 'outlook';

type Step = { text: React.ReactNode; note?: string };
const B = ({ children }: { children: React.ReactNode }) => <strong className="font-semibold text-ink">{children}</strong>;

export const CALENDAR_HELP: Record<CalendarApp, { tab: string; where: string; steps: Step[]; after?: string }> = {
  google: {
    tab: 'Google',
    where: 'On a computer, in a browser. The phone app doesn’t show the link.',
    steps: [
      { text: <>Open <B>calendar.google.com</B>.</> },
      { text: <>On the left, point at your calendar, click the three dots, then <B>Settings and sharing</B>.</> },
      { text: <>Scroll down to <B>Integrate calendar</B>.</> },
      { text: <>Copy <B>Secret address in iCal format</B>.</>, note: 'Not “Public address”: that one only works if the calendar is public.' },
    ],
  },
  icloud: {
    tab: 'iCloud',
    where: 'On an iPhone or iPad, in the Calendar app.',
    steps: [
      { text: <>Tap <B>Calendars</B> at the bottom.</> },
      { text: <>Tap the <B>i</B> next to the calendar you want.</> },
      { text: <>Turn on <B>Public Calendar</B>.</>, note: 'It sounds bigger than it is: only people who have the link can see it.' },
      { text: <>Tap <B>Share Link</B>, then <B>Copy</B>.</> },
    ],
    after: 'On a Mac or on icloud.com, the same switch is in the calendar’s sharing options.',
  },
  outlook: {
    tab: 'Outlook',
    where: 'Outlook.com or Microsoft 365, in a browser.',
    steps: [
      { text: <>Open Outlook and click the gear for <B>Settings</B>.</> },
      { text: <>Choose <B>Calendar</B>, then <B>Shared calendars</B>.</> },
      { text: <>Under <B>Publish a calendar</B>, pick your calendar and <B>Can view all details</B>, then <B>Publish</B>.</>, note: 'No Publish button on a work account? Your company has turned it off. Tell kwant instead.' },
      { text: <>Copy the <B>ICS</B> link.</> },
    ],
  },
};

const APPS: CalendarApp[] = ['google', 'icloud', 'outlook'];

export function CalendarHelpSheet({ phone, onClose, start = 'google' }: { phone: boolean; onClose: () => void; start?: CalendarApp }) {
  const [app, setApp] = useState<CalendarApp>(start);
  const id = useId();
  const panel = useRef<HTMLDivElement>(null);
  const tabs = useRef<Array<HTMLButtonElement | null>>([]);

  // The newest one, so that a new drawing doesn't run the effect below again: it moves the focus, and gives it back when the sheet closes.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    panel.current?.querySelector<HTMLElement>('[data-sheet-title]')?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        close.current();
        return;
      }
      // Focus stays inside the sheet: Tab from the last control goes to the first, Shift+Tab the other way.
      if (e.key !== 'Tab' || !panel.current) return;
      const f = [...panel.current.querySelectorAll<HTMLElement>('button:not([disabled]), a[href], input, [tabindex]:not([tabindex="-1"])')].filter((el) => el.tabIndex >= 0);
      if (!f.length) return;
      const first = f[0];
      const last = f[f.length - 1];
      // From the title (tabindex -1) or from anywhere not in the list, wrap too (Rigel D3).
      const at = f.indexOf(document.activeElement as HTMLElement);
      if (e.shiftKey && at <= 0) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (at === f.length - 1 || at < 0)) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('keydown', onKey, true);
      opener?.focus?.();
    };
  }, []);

  const slide = useSheetSlide(panel, phone, onClose);

  // Roving tabs: arrows move between Google, iCloud and Outlook.
  const onTabKey = (e: React.KeyboardEvent, i: number) => {
    const next = e.key === 'ArrowRight' ? (i + 1) % 3 : e.key === 'ArrowLeft' ? (i + 2) % 3 : e.key === 'Home' ? 0 : e.key === 'End' ? 2 : -1;
    if (next < 0) return;
    e.preventDefault();
    setApp(APPS[next]);
    tabs.current[next]?.focus();
  };

  const help = CALENDAR_HELP[app];
  return (
    <div className="fixed inset-0 z-50 flex" data-calendar-help>
      <button type="button" aria-label="Close" tabIndex={-1} onClick={onClose} className="absolute inset-0 bg-scrim" />
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        className={`relative flex flex-col overflow-y-auto bg-surface-overlay text-ink shadow-float ring-1 ring-hairline-strong ${
          phone
            ? 'mt-auto max-h-[88%] w-full rounded-t-[var(--kw-r-xl)] px-4 pb-4 pt-2 motion-safe:animate-[kw-sheet-up_140ms_ease-out]'
            : 'my-2 ml-auto mr-2 h-[calc(100%-16px)] w-[440px] max-w-[calc(100%-16px)] rounded-[var(--kw-r-lg)] px-6 py-6 motion-safe:animate-[kw-sheet-in_140ms_ease-out]'
        }`}
      >
        {phone && <SheetHandle slide={slide} className="-mx-4 -mt-2 pb-3 pt-2" />}
        <div {...slide} className="flex items-start gap-3">
          <h2 id={`${id}-title`} data-sheet-title tabIndex={-1} className="flex-1 text-title font-semibold [text-wrap:balance] focus:outline-none">
            Where do I find my calendar link?
          </h2>
          <button type="button" onClick={onClose} aria-label="Close" className="kw-button kw-button-quiet kw-button-icon -mr-2 -mt-1 h-11 w-11">
            <X size={18} aria-hidden />
          </button>
        </div>
        <p className="mt-1 text-ui text-muted">Your calendar app has a private link that lets kwant read it. Copy it there, then paste it into kwant.</p>

        <div role="tablist" aria-label="Calendar app" className="mt-4 grid grid-cols-3 gap-1 rounded-[var(--kw-r-md)] bg-surface-main p-1 ring-1 ring-hairline-strong">
          {APPS.map((a, i) => (
            <button
              key={a}
              ref={(el) => {
                tabs.current[i] = el;
              }}
              type="button"
              role="tab"
              id={`${id}-tab-${a}`}
              aria-selected={app === a}
              aria-controls={`${id}-panel`}
              tabIndex={app === a ? 0 : -1}
              onClick={() => setApp(a)}
              onKeyDown={(e) => onTabKey(e, i)}
              className={`min-h-[44px] rounded-[var(--kw-r-sm)] text-ui font-semibold transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${
                app === a ? 'bg-accent text-on-accent' : 'text-ink2 hover:text-ink'
              }`}
            >
              {CALENDAR_HELP[a].tab}
            </button>
          ))}
        </div>

        <div role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-tab-${app}`} className="mt-4">
          <p className="text-meta text-muted">{help.where}</p>
          <ol className="mt-2">
            {help.steps.map((s, i) => (
              <li key={i} className="flex gap-3 border-b border-hairline py-3 last:border-b-0">
                <span aria-hidden className="grid h-7 w-7 shrink-0 place-items-center rounded-full bg-surface-raised ring-1 ring-hairline text-meta font-semibold text-ink2 tabular-nums">
                  {i + 1}
                </span>
                <div className="min-w-0 text-ui text-ink2">
                  {s.text}
                  {s.note && <p className="mt-1 text-meta text-muted">{s.note}</p>}
                </div>
              </li>
            ))}
          </ol>
          {help.after && <p className="mt-1 text-meta text-muted">{help.after}</p>}
        </div>

        <p className="mt-4 flex gap-3 rounded-[var(--kw-r-lg)] bg-accent-tint p-4 text-ui text-ink2">
          <KeyRound size={16} aria-hidden className="mt-0.5 shrink-0 text-muted" />
          <span>Anyone with this link can read that calendar, so paste it only into kwant. kwant keeps it locked away and only reads it. If it ever leaks, reset it in your calendar and add the new one.</span>
        </p>
        <button type="button" onClick={onClose} className="kw-button kw-button-primary mt-4 min-h-[44px] w-full">
          Got it
        </button>
      </div>
    </div>
  );
}
