// kwant Life F2 fixtures: one PrepCard per state, with the copy from Mira's mockups 04 (states) and 10 (sheets).
// Every fact carries a signal_id: the card never draws a fact without one. Used by tests and the shot harness.
import type { PrepCard, PrepLine, PrepReceipt } from './prepTypes';

const AFTER_TRIP = { calendar: 6, reminders: 3, pockets: 1, sends: 0, spends: 0 };
const NOMAD = { name: 'Nomad', role: 'research' };
const TEMPO = { name: 'Tempo', role: 'tech_lead' };
const CONFETTI = { name: 'Confetti', role: 'designer' };

const TRIP_WHY: PrepCard['why'] = {
  source: 'From your TAP email, Dec 12',
  quote: 'Booking confirmed: TP 1235 BER to LIS, Sat 3 May, 07:10',
  rule: 'You turned on Trips, so I prepare a trip as soon as it’s booked.',
  quotes: [
    { text: 'Booking confirmed: TP 1235 BER to LIS, Sat 3 May, 07:10. Return TP 1238, Thu 7 May, 18:40.', source: 'Your TAP email, Dec 12', signal_id: 'sig_tap_1212' },
    { text: 'Casa do Rio, Alfama. 4 nights. Check-in from 15:00.', source: 'Your Booking.com email, Dec 12', signal_id: 'sig_bkg_1212' },
  ],
  notes: [
    'It read these 2 emails only. No other mail was opened.',
    'Route to BER: OpenStreetMap. Weather: Open-Meteo.',
    'Passport date from the fact you saved on Oct 2.',
  ],
};

const facts: Record<string, PrepLine['facts'][number]> = {
  flight: { key: 'flight_out', value: 'TP 1235', signal_id: 'sig_tap_1212' },
  flightWhen: { key: 'flight_out_when', value: 'Sat May 3, 07:10 to 09:00', signal_id: 'sig_tap_1212' },
  seat: { key: 'seat', value: '14C', signal_id: 'sig_tap_1212' },
  back: { key: 'flight_back_when', value: 'Thu May 7, 18:40', signal_id: 'sig_tap_1212' },
  hotel: { key: 'hotel', value: 'Casa do Rio', signal_id: 'sig_bkg_1212' },
  hotelArea: { key: 'hotel_area', value: 'Alfama', signal_id: 'sig_bkg_1212' },
  nights: { key: 'nights', value: '4 nights', signal_id: 'sig_bkg_1212' },
  checkin: { key: 'checkin', value: '15:00', signal_id: 'sig_bkg_1212' },
  leave: { key: 'leave_by', value: '05:05', signal_id: 'sig_route_osm' },
  nudge: { key: 'nudge_at', value: '04:45', signal_id: 'sig_route_osm' },
  weather: { key: 'weather', value: '21°C and rain on Tuesday', signal_id: 'sig_meteo' },
  packCount: { key: 'pack_count', value: '14 things', signal_id: 'sig_meteo' },
  passport: { key: 'passport_valid', value: '2029', signal_id: 'sig_fact_passport' },
  people: { key: 'travellers', value: 'Anna and Marco', signal_id: 'sig_tap_1212' },
};

const TRIP_LINES: PrepLine[] = [
  {
    step: 'flights', state: 'ready', icon: 'plane', mode: 'auto', label: 'Flights into your calendar',
    parts: [{ fact: 'flight_out', strong: true }, ' ', { fact: 'flight_out_when' }, ', seat ', { fact: 'seat' }, '. Back ', { fact: 'flight_back_when' }],
    facts: [facts.flight, facts.flightWhen, facts.seat, facts.back],
    block: {
      id: 'life-flights', type: 'facts', title: 'Flights', source: { kind: 'slot' }, provenance: { kind: 'kwant_data', ref: 'task:life-flights' },
      items: [
        { id: 'f0', label: 'Out', value: 'TP 1235, Sat May 3, 07:10 to 09:00' },
        { id: 'f1', label: 'Seat', value: '14C' },
        { id: 'f2', label: 'Back', value: 'Thu May 7, 18:40' },
      ],
    },
  },
  {
    step: 'stay', state: 'ready', icon: 'bed', mode: 'auto', label: 'Hotel and check-in',
    parts: [{ fact: 'hotel', strong: true }, ', ', { fact: 'hotel_area' }, '. ', { fact: 'nights' }, ', check-in from ', { fact: 'checkin' }, ' ', { ok: 'booked' }],
    facts: [facts.hotel, facts.hotelArea, facts.nights, facts.checkin],
  },
  {
    step: 'leave_by', state: 'ready', icon: 'clock', mode: 'auto', label: 'Leave-by nudge',
    parts: ['Leave home ', { fact: 'leave_by', strong: true }, '. I’ll nudge you at ', { fact: 'nudge_at' }],
    facts: [facts.leave, facts.nudge],
  },
  {
    step: 'packing', state: 'ready', icon: 'luggage', mode: 'auto', label: 'Packing list',
    parts: ['Packing list for ', { fact: 'weather' }, ', ', { fact: 'pack_count' }],
    facts: [facts.weather, facts.packCount],
    block: {
      id: 'life-packing', type: 'steps', title: 'Packing list', variant: 'checklist', source: { kind: 'slot' }, provenance: { kind: 'kwant_data', ref: 'pocket:lisbon-pack' },
      items: [
        { id: 'p0', text: 'Passport', done: false },
        { id: 'p1', text: 'Rain jacket', done: false },
        { id: 'p2', text: 'Phone charger and plug adapter', done: false },
      ],
    },
  },
  {
    step: 'passport', state: 'ready', icon: 'id-card', mode: 'auto', label: 'Passport check',
    parts: ['Passport valid until ', { fact: 'passport_valid' }, ' ', { ok: 'fine' }, ', no visa needed'],
    facts: [facts.passport],
  },
  {
    step: 'out_of_office', state: 'ready', icon: 'mail', mode: 'ask', draft: true, label: 'Out-of-office reply',
    parts: ['Out-of-office reply ', { pill: 'draft, not sent', tone: 'draft' }],
    facts: [],
  },
  {
    step: 'split', state: 'ready', icon: 'link', mode: 'ask', label: 'Split link',
    parts: ['Split link for ', { fact: 'travellers' }, ' to add trip costs'],
    facts: [facts.people],
  },
];

const TRIP_STEPS: PrepCard['steps'] = [
  { step: 'flights', title: 'Put both flights in your calendar', reason: 'TP 1235 out on May 3, TP 1238 back on May 7.', mode: 'auto' },
  { step: 'leave_by', title: 'Nudge you to leave at 04:45', reason: 'Go opens Live traffic in Maps, so the time is yours to check.', mode: 'auto' },
  { step: 'stay', title: 'Add the hotel and check-in from 15:00', reason: 'From your Booking.com email.', mode: 'auto' },
  { step: 'packing', title: 'Save the packing list in Notes', reason: '14 things for 21°C and rain on Tuesday.', mode: 'auto' },
  { step: 'out_of_office', title: 'Turn on the out-of-office reply', reason: 'It stays a draft until you say send.', mode: 'ask' },
  { step: 'split', title: 'Share the split link with Anna and Marco', reason: 'Nothing is shared until you tap Share.', mode: 'ask' },
  { step: 'check_in', title: 'Remind you to check in online', reason: 'TAP opens check-in 36 hours before.', mode: 'ask' },
];

const base = (over: Partial<PrepCard>): PrepCard => ({
  moment_id: 'm_lisbon_0503',
  version: 3,
  kind: 'trip',
  state: 'ready',
  title: 'Lisbon, May 3 to 7 is ready',
  why: TRIP_WHY,
  lines: TRIP_LINES,
  uncertain: [],
  changed: null,
  after_yes: AFTER_TRIP,
  act_by: '2027-05-02T09:00:00Z',
  helper: NOMAD,
  steps: TRIP_STEPS,
  steps_sub: 'Lisbon, May 3 to 7. 4 run on their own, 3 ask you first.',
  ...over,
});

export const PREP_READY_TRIP: PrepCard = base({});

export const PREP_NOTICED_TRIP: PrepCard = base({
  state: 'noticed',
  title: 'Lisbon, May 3 to 7',
  summary: 'I spotted a trip. I’ll start preparing it tonight, or now if you like.',
  lines: [],
});

export const PREP_PREPARING_TRIP: PrepCard = base({
  state: 'preparing',
  title: 'Preparing Lisbon, May 3 to 7',
  progress: { done: 3, total: 6 },
  eta: 'Ready in about 2 minutes. You can close the app.',
  lines: TRIP_LINES.slice(0, 6).map((l, i) => ({ ...l, state: i < 3 ? 'done' : i === 3 ? 'now' : 'todo' })),
});

export const PREP_CHANGED_TRIP: PrepCard = base({
  changed: { text: 'Rain moved to Monday, so I added an umbrella to the packing list.', receipt_id: 'r_umbrella' },
});


export const PREP_DOING_TRIP: PrepCard = base({
  state: 'doing',
  version: 4,
  title: 'Setting up Lisbon',
  progress: { done: 2, total: 4 },
  lines: [
    { ...TRIP_LINES[0], state: 'done' },
    { ...TRIP_LINES[2], state: 'done' },
    { ...TRIP_LINES[3], state: 'now' },
    { ...TRIP_LINES[6], state: 'todo' },
  ],
});

const TRIP_RECEIPTS: PrepReceipt[] = [
  { receipt_id: 'r_cal', icon: 'calendar', summary: '6 items in your calendar', action: { label: 'Open', href: 'https://calendar.example/lisbon' }, undo: 'undoable' },
  { receipt_id: 'r_rem', icon: 'bell', summary: '3 reminders, first May 2 at 07:10', action: { label: 'See' }, undo: 'undoable' },
  { receipt_id: 'r_pack', icon: 'notebook', summary: 'Packing list in Notes, 14 things', action: { label: 'Open', href: 'https://notes.example/lisbon-pack' }, undo: 'undoable' },
  { receipt_id: 'r_split', icon: 'link', summary: 'Split link ready to share', action: { label: 'Share', text: 'https://kwant.example/p/lisbon-split' }, undo: 'not_undoable' },
];

export const PREP_ACCEPTED_TRIP: PrepCard = base({
  state: 'accepted',
  version: 4,
  title: 'On it. Lisbon is going into your calendar',
  receipts: TRIP_RECEIPTS.slice(0, 2),
});

export const PREP_DONE_TRIP: PrepCard = base({
  state: 'done',
  version: 6,
  title: 'Lisbon trip is set',
  done_at: 'Done 14:02',
  checked: true,
  receipts: TRIP_RECEIPTS,
  signoff: 'Packed by Nomad. Have a lovely trip.',
});

export const PREP_SNOOZED_TRIP: PrepCard = base({
  state: 'snoozed',
  title: 'Lisbon comes back tomorrow at 9:00',
  snooze_until: 'tomorrow at 9:00',
  sub: 'Nothing changes until then',
});

export const PREP_NEVER_TRIP: PrepCard = base({
  state: 'never',
  title: 'I won’t prepare trips anymore',
  sub: 'Turn it back on in Settings, Life',
});

export const PREP_NEEDS_TRIP: PrepCard = base({
  title: 'I couldn’t find your Lisbon hotel',
  summary: 'The flights are ready. No hotel email came in, so I left the hotel and check-in out. Forward the booking, or tell me where you’re staying.',
  lines: [TRIP_LINES[0], { ...TRIP_LINES[1], state: 'failed', parts: undefined, facts: [] }, TRIP_LINES[2]],
  needs: { primary: 'Tell me the hotel', secondary: 'Ready without it' },
});

export const PREP_UNSURE_TRIP: PrepCard = base({
  title: 'When do you fly back, May 7 or May 8?',
  uncertain: [
    {
      key: 'flight_back_date',
      question: 'When do you fly back, May 7 or May 8?',
      options: ['May 7', 'May 8'],
      quotes: [
        { text: 'Return TP 1238 LIS to BER, Thu 7 May, 18:40', mark: 'Thu 7 May', source: 'Your TAP email, Dec 12', signal_id: 'sig_tap_1212' },
        { text: 'Check-out Fri 8 May, before 11:00', mark: 'Fri 8 May', source: 'Your Booking.com email, Dec 12', signal_id: 'sig_bkg_1212' },
      ],
      held: 'The return trip waits until you pick. The rest is ready.',
    },
  ],
});

const APPT_WHY: PrepCard['why'] = {
  source: 'From your calendar',
  quote: 'Dentist, Dr. Weber, tomorrow 15:30, Torstraße 12',
  rule: 'You turned on Appointments, so I work out the leave-by time the day before.',
  quotes: [{ text: 'Dentist, Dr. Weber, tomorrow 15:30, Torstraße 12', source: 'Your calendar', signal_id: 'sig_cal_dentist' }],
  notes: ['Route: OpenStreetMap, about 18 min at this time of day.', 'Parking: OpenStreetMap.'],
};

const apptLeave = (value: string): PrepLine => ({
  step: 'leave_by', state: 'ready', icon: 'car', mode: 'auto', label: 'Leave-by nudge',
  parts: ['Leave around ', { fact: 'leave_by', strong: true }, ', ', { fact: 'drive' }],
  facts: [
    { key: 'leave_by', value: value.split('|')[0], signal_id: 'sig_route_osm' },
    { key: 'drive', value: value.split('|')[1], signal_id: 'sig_route_osm' },
  ],
});

const appt = (over: Partial<PrepCard>): PrepCard => ({
  moment_id: 'm_dentist_1215',
  version: 1,
  kind: 'appointment',
  state: 'ready',
  title: 'Dentist tomorrow at 15:30',
  why: APPT_WHY,
  lines: [],
  uncertain: [],
  changed: null,
  after_yes: { calendar: 0, reminders: 1, pockets: 0, sends: 0, spends: 0 },
  act_by: '2026-12-15T13:30:00Z',
  helper: TEMPO,
  steps: [{ step: 'leave_by', title: 'Nudge you to leave around 14:55', reason: 'About 18 min by car at this time of day.', mode: 'auto' }],
  steps_sub: 'Dentist tomorrow. 1 runs on its own.',
  ...over,
});

export const PREP_APPT_PARKING: PrepCard = appt({
  lines: [
    apptLeave('14:55|18 min by car at this time of day'),
    {
      step: 'parking', state: 'ready', icon: 'parking', mode: 'auto', label: 'Parking',
      parts: [{ fact: 'garage', strong: true }, ', ', { fact: 'walk' }, ', ', { fact: 'open' }],
      facts: [
        { key: 'garage', value: 'Garage Mitte', signal_id: 'sig_osm_parking' },
        { key: 'walk', value: 'about 3 min walk', signal_id: 'sig_osm_parking' },
        { key: 'open', value: 'open 24 h', signal_id: 'sig_osm_parking' },
      ],
      note: 'from OpenStreetMap',
    },
  ],
});

const FIND_PARKING = [
  { link: 'Google Maps', href: 'https://www.google.com/maps/search/parking+near+Torstra%C3%9Fe+12' },
  ', ',
  { link: 'Apple Maps', href: 'https://maps.apple.com/?q=parking&near=Torstra%C3%9Fe+12' },
] as const;

export const PREP_APPT_NOPARK: PrepCard = appt({
  lines: [
    apptLeave('14:50|18 min by car at this time of day, plus 5 min to find parking'),
    {
      step: 'parking', state: 'ready', icon: 'parking', mode: 'auto', label: 'Parking',
      parts: ['No parking info found nearby. Find parking: ', ...FIND_PARKING],
      facts: [],
    },
  ],
});

export const PREP_APPT_PARKFAIL: PrepCard = appt({
  lines: [
    apptLeave('14:50|18 min by car at this time of day'),
    {
      step: 'parking', state: 'failed', icon: 'parking', mode: 'auto', label: 'Parking',
      parts: ['I couldn’t check parking: the map service didn’t answer. Find parking: ', ...FIND_PARKING],
      facts: [],
    },
  ],
});

export const PREP_BIRTHDAY: PrepCard = {
  moment_id: 'm_anna_bday',
  version: 2,
  kind: 'birthday_theirs',
  state: 'ready',
  title: 'Anna’s birthday is Saturday',
  why: {
    source: 'From your contacts',
    quote: 'Anna Keller, birthday March 14',
    rule: 'You turned on Birthdays, so I start a week ahead.',
    quotes: [{ text: 'Anna Keller, birthday March 14', source: 'Your contacts', signal_id: 'sig_contact_anna' }],
  },
  lines: [
    {
      step: 'reminder', state: 'ready', icon: 'bell', mode: 'auto', label: 'Reminder',
      parts: ['A reminder on ', { fact: 'remind_on', strong: true }, ' to call her'],
      facts: [{ key: 'remind_on', value: 'Saturday at 10:00', signal_id: 'sig_contact_anna' }],
    },
    {
      step: 'gift', state: 'ready', icon: 'gift', mode: 'ask', label: 'Gift ideas',
      parts: ['3 gift ideas from ', { fact: 'wishlist' }, ' ', { pill: 'asks you first', tone: 'ask' }],
      facts: [{ key: 'wishlist', value: 'her wishlist pocket', signal_id: 'sig_pocket_wish' }],
    },
  ],
  uncertain: [],
  changed: null,
  after_yes: { calendar: 0, reminders: 1, pockets: 1, sends: 0, spends: 0 },
  act_by: '2027-03-13T09:00:00Z',
  helper: CONFETTI,
};

/** Every state, in the order of mockup 04 (the shot harness walks this). */
export const PREP_ALL: { name: string; card: PrepCard }[] = [
  { name: 'noticed', card: PREP_NOTICED_TRIP },
  { name: 'preparing', card: PREP_PREPARING_TRIP },
  { name: 'ready', card: PREP_READY_TRIP },
  { name: 'changed', card: PREP_CHANGED_TRIP },
  { name: 'accepted', card: PREP_ACCEPTED_TRIP },
  { name: 'doing', card: PREP_DOING_TRIP },
  { name: 'done', card: PREP_DONE_TRIP },
  { name: 'snoozed', card: PREP_SNOOZED_TRIP },
  { name: 'never', card: PREP_NEVER_TRIP },
  { name: 'needs-you', card: PREP_NEEDS_TRIP },
  { name: 'uncertain', card: PREP_UNSURE_TRIP },
  { name: 'appt-parking', card: PREP_APPT_PARKING },
  { name: 'appt-no-parking', card: PREP_APPT_NOPARK },
  { name: 'appt-parking-failed', card: PREP_APPT_PARKFAIL },
  { name: 'birthday', card: PREP_BIRTHDAY },
];
