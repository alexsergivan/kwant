// kwant Life F1 demo data: Mira's Today mockups (autonomy/kwant-life/design 01-today, 02-empty, 03-caught-up) as the
// Today API would send them (spec §5.1), for tests and screenshots. Not imported by the app.
// People, places, prices and times are the mockups' made-up ones (design.md: Lisbon, Anna, Marco, Garage Mitte,
// StreamCo at €9.99). The dentist and Physio follow Vega's spec §10.1/§13.2 fixture (leave by 14:55, no parking).

import type { LifeToday, LiveItem, PrepCard } from './types';

/** Monday Dec 14 2026, 14:30 in Berlin (13:30 UTC): 25 min before the dentist's leave-by. */
export const LIFE_NOW = '2026-12-14T13:30:00Z';
export const LIFE_TZ = 'Europe/Berlin';

const maps = (q: string) => ({
  google: `https://www.google.com/maps/dir/?api=1&destination=${encodeURIComponent(q)}`,
  apple: `https://maps.apple.com/?daddr=${encodeURIComponent(q)}`,
});
const AFTER_NONE = { calendar: 0, reminders: 0, pockets: 0, sends: 0, spends: 0 };
const fact = (key: string, value: string, n: number) => ({ key, value, signal_id: `sig-${n}`, uncertain: false });

export const LIFE_DENTIST_LIVE: LiveItem = {
  moment_id: 'm-dentist',
  title: 'Dentist at 15:30',
  leave_by: '14:55',
  drive_min: 18,
  parking: { name: 'Garage Mitte', walk_min: 3, source: 'OpenStreetMap', tags: ['open 24 h'] },
  weather: 'rain at 15:00',
  go: maps('Dr. Weber, Torstraße 140, Berlin'),
  starts_at: '2026-12-14T14:30:00Z',
  changed: null,
};

const trip: PrepCard = {
  moment_id: 'm-lisbon',
  version: 2,
  kind: 'trip',
  state: 'ready',
  title: 'Lisbon, May 3 to 7 is ready',
  why: { source: 'From your TAP email, Dec 12', quote: 'Booking ref XK7P2L · TP 1235 Lisbon', rule: 'Trips are prepared 45 days ahead · turn off in Settings › Life' },
  lines: [
    { step: 'flights', state: 'ready', facts: [fact('flight.out.number', 'TP 1235', 1)], draft: false, mode: 'auto', parts: ['TP 1235 Sat May 3, 07:10 to 09:00, seat 14C. Back Thu May 7, 18:40'] },
    { step: 'hotel', state: 'ready', facts: [fact('hotel.name', 'Casa do Rio', 2)], draft: false, mode: 'auto', parts: ['Casa do Rio, Alfama. 4 nights, check-in from 15:00, booked'] },
    { step: 'leave', state: 'ready', facts: [fact('leave.at', '05:05', 3)], draft: false, mode: 'auto', parts: ['Leave home 05:05. I’ll nudge you at 04:45'] },
    { step: 'packing', state: 'ready', facts: [fact('weather.summary', '21°C and rain on Tuesday', 4)], draft: false, mode: 'auto', parts: ['Packing list for 21°C and rain on Tuesday, 14 things'] },
    { step: 'passport', state: 'ready', facts: [fact('passport.valid_until', '2029', 5)], draft: false, mode: 'auto', parts: ['Passport valid until 2029, fine, no visa needed'] },
    { step: 'ooo', state: 'ready', facts: [], draft: true, mode: 'ask', parts: ['Out-of-office reply, draft, not sent'] },
    { step: 'split', state: 'ready', facts: [fact('people', 'Anna and Marco', 6)], draft: false, mode: 'ask', parts: ['Split link for Anna and Marco to add trip costs'] },
  ],
  uncertain: [],
  changed: null,
  after_yes: { calendar: 6, reminders: 3, pockets: 1, sends: 0, spends: 0 },
  act_by: '2026-12-15T09:00:00Z',
};

const myBirthday: PrepCard = {
  moment_id: 'm-bday-mine',
  version: 1,
  kind: 'birthday_mine',
  state: 'ready',
  title: 'Your birthday is in 19 days. Want a wishlist?',
  why: { source: 'From things you saved and said', quote: '“I really want a hand coffee grinder”', rule: 'Your birthday is prepared 3 weeks ahead · turn off in Settings › Life' },
  lines: [
    { step: 'wishes', state: 'ready', facts: [fact('wish.1', 'Hand coffee grinder', 7), fact('wish.2', 'Climbing shoes, 42', 8)], draft: false, mode: 'auto', parts: ['Hand coffee grinder, Climbing shoes 42, Kindle Paperwhite, Lego Bonsai, Concert tickets'] },
  ],
  uncertain: [],
  changed: null,
  after_yes: { calendar: 0, reminders: 1, pockets: 1, sends: 0, spends: 0 },
  act_by: '2026-12-16T09:00:00Z',
};

const annaBirthday: PrepCard = {
  moment_id: 'm-bday-anna',
  version: 1,
  kind: 'birthday_theirs',
  state: 'ready',
  title: 'Anna’s birthday is Dec 23. 3 gift ideas under €60',
  why: { source: 'From your contacts and what you told me', quote: 'BDAY:--12-23', rule: 'Friends’ birthdays are prepared 10 days ahead · turn off in Settings › Life' },
  lines: [
    { step: 'gift', state: 'ready', facts: [fact('gift.1', 'Watercolour set, €38', 9)], draft: false, mode: 'auto', parts: ['Watercolour set, €38. She said “I want to paint again”'] },
    { step: 'order_by', state: 'ready', facts: [fact('order.by', 'Dec 19', 10)], draft: false, mode: 'auto', parts: ['Order by Dec 19 to have it on time'] },
    { step: 'card', state: 'ready', facts: [], draft: true, mode: 'ask', parts: ['Card message, draft'] },
  ],
  uncertain: [],
  changed: null,
  after_yes: { ...AFTER_NONE, reminders: 1 },
  act_by: '2026-12-17T09:00:00Z',
};

/** Mockup 01: three cards ready, the dentist live, six rows coming up, five done quietly. */
export const LIFE_TODAY: LifeToday = {
  on: true,
  now: LIFE_NOW,
  tz: LIFE_TZ,
  hello: { ready: 3, handled_today: 5, name: 'Oleks', brag: 'I planned Lisbon while you slept, down to the packing list.', next: null },
  prepares: true,
  live: [LIFE_DENTIST_LIVE],
  // act_by order on purpose out of order here; Today sorts it (spec §5.1 "ready by act_by ascending").
  ready: [annaBirthday, trip, myBirthday],
  coming: [
    { moment_id: 'm-xmas', date: '2026-12-16', kind: 'birthday_theirs', title: 'Christmas gifts plan', state: 'preparing', people: ['K'], note: '4 of 7 people have ideas' },
    { moment_id: 'm-checkup', date: '2026-12-19', kind: 'appointment', title: 'Check-up and blood test', state: 'later', people: ['O'], note: 'What to bring', ready_on: '2026-12-18' },
    { moment_id: 'm-streamco', date: '2026-12-20', kind: 'renewal', title: 'StreamCo free trial ends', state: 'later', people: ['O'], note: 'Then €9.99 a month', ready_on: '2026-12-19' },
    { moment_id: 'm-bday-anna', date: '2026-12-23', kind: 'birthday_theirs', title: 'Anna’s birthday', state: 'ready', people: ['A'], note: '3 gift ideas, order by Dec 19' },
    { moment_id: 'm-bday-mine', date: '2027-01-02', kind: 'birthday_mine', title: 'Your birthday', state: 'ready', people: ['O'], note: 'Wishlist offer is waiting' },
    { moment_id: 'm-lisbon', date: '2027-05-03', kind: 'trip', title: 'Lisbon with Anna and Marco', state: 'ready', people: ['A', 'M'], note: 'Check-in opens May 2, 07:10' },
  ],
  done_quietly: [
    { receipt_id: 'r-1', summary: 'Filed 2 invoices from your email', detail: 'Documents, 2026, Taxes', undo: 'undoable' },
    { receipt_id: 'r-2', summary: 'Moved your dentist nudge to 14:40', detail: 'Rain from 14:30, so 5 min more on the road', undo: 'undoable' },
    { receipt_id: 'r-3', summary: 'Added Anna’s birthday to Coming up', detail: 'From your contacts', undo: 'undoable' },
    { receipt_id: 'r-4', summary: 'Added Leo’s school play, Dec 18 at 17:00', detail: 'From the parents’ chat', undo: 'undoable' },
    { receipt_id: 'r-5', summary: 'Your streaming price goes up Jan 1, €2 more', detail: 'Nothing to do unless you want to cancel', undo: 'not_undoable' },
  ],
  budget: { used: 1, max: 3 },
};

/** Mockup 02: a new person. Nothing told, no sources. */
export const LIFE_TODAY_EMPTY: LifeToday = {
  on: true,
  now: LIFE_NOW,
  tz: LIFE_TZ,
  hello: { ready: 0, handled_today: 0, name: 'Oleks', brag: null, next: null, first_time: true },
  live: [],
  ready: [],
  coming: [],
  done_quietly: [],
  budget: { used: 0, max: 3 },
};

/** Mockup 03: nothing waiting; Coming up stays. */
export const LIFE_TODAY_CAUGHT_UP: LifeToday = {
  on: true,
  now: LIFE_NOW,
  tz: LIFE_TZ,
  hello: { ready: 0, handled_today: 0, name: 'Oleks', brag: null, next: { title: 'Anna’s gift ideas', ready_on: '2026-12-16' } },
  prepares: true,
  live: [],
  ready: [],
  coming: LIFE_TODAY.coming.slice(0, 4),
  done_quietly: [],
  budget: { used: 0, max: 3 },
};

/** Spec §13.2 Physio fixture: no car park found, and the map service failing. */
export const LIFE_PHYSIO_NO_PARKING: LiveItem = {
  moment_id: 'm-physio',
  title: 'Physio at 10:00',
  leave_by: '09:32',
  drive_min: 23,
  parking: { status: 'none', find: { google: 'https://www.google.com/maps/search/?api=1&query=parking+near+52.540,13.411', apple: 'https://maps.apple.com/?q=parking&sll=52.540,13.411' } },
  weather: null,
  go: maps('Kastanienallee 9, Berlin'),
  starts_at: '2026-12-15T09:00:00Z',
  changed: null,
};
