// kwant Life G1o fixtures: `GET /api/life/sends/:id` answers, key for key as send_routes.rs `answer()` builds them, and
// the Prep cards that carry them. Used by tests and the shot harness only.
import type { PrepCard } from './prepTypes';

const HASH_A = '3f1c9a0de5b7482c96d1f0a4b8e27c5d3f1c9a0de5b7482c96d1f0a4b8e27c5d';
const HASH_B = '91b2d4c6e8f0a1b3c5d7e9f1a2b4c6d8e0f1a3b5c7d9e1f2a4b6c8d0e2f3a5b7';

export const LONG_ADDR = 'a.very.long.address.that.never.gets.cut.short.on.any.phone@family-and-friends.example-mail-provider.example.com';

export const EMAIL_DRAFT = {
  to: ['mum@example.com', LONG_ADDR],
  cc: ['jonas.weber@example.org'],
  subject: 'Dinner for your birthday',
  body: 'Hi Mum,\n\nWe’d love to take you out for your birthday. Does Friday at 7 work?\n\nLove,\nAlex',
  event: null,
  id: 'send_mum1',
  kind: 'email.send',
  state: 'draft',
  hash: HASH_A,
  recipients: [
    { addr: 'mum@example.com', origin: 'people', new_to_you: false },
    { addr: LONG_ADDR, origin: 'thread', new_to_you: false },
    { addr: 'jonas.weber@example.org', origin: 'typed', new_to_you: true },
  ],
  dropped: 0,
  route: 'gmail',
  expires_at: '2026-12-23T09:00:00Z',
  send_at: null as string | null,
  result: null as string | null,
  check_sent_first: false,
};

export const INVITE_DRAFT = {
  ...EMAIL_DRAFT,
  to: [],
  cc: [],
  subject: 'Birthday dinner',
  body: '',
  event: { title: 'Birthday dinner', start: '2027-05-04T19:00:00+01:00', end: '2027-05-04T21:00:00+01:00', tz: 'Europe/Lisbon', place: 'Casa do Rio, Alfama', guests: ['mum@example.com', 'jonas.weber@example.org'] },
  id: 'send_inv1',
  kind: 'calendar.invite',
  hash: HASH_B,
  recipients: [
    { addr: 'mum@example.com', origin: 'people', new_to_you: false },
    { addr: 'jonas.weber@example.org', origin: 'typed', new_to_you: true },
  ],
  route: 'calendar',
};

export const OTHER_HASH = HASH_B;

/** A Prep card whose send step carries its draft (`send_id`, which the server doesn't put on the line yet). */
export const sendCard = (over: Partial<PrepCard> = {}, sendId = 'send_mum1'): PrepCard => ({
  moment_id: 'lmom_mum',
  version: 4,
  kind: 'birthday_theirs',
  state: 'ready',
  title: 'Mum’s birthday is ready',
  why: { source: 'From your people', quote: 'Mum, December 29', rule: 'You turned on Birthdays.' },
  lines: [
    { step: 'gift', state: 'ready', icon: 'gift', mode: 'auto', label: 'Gift ideas', parts: ['3 gift ideas under ', { fact: 'budget', strong: true }], facts: [{ key: 'budget', value: '€40', signal_id: 'sig_people_mum' }] },
    { step: 'message', state: 'ready', icon: 'mail', mode: 'ask', label: 'Message to Mum', parts: ['A message to ', { fact: 'who' }], facts: [{ key: 'who', value: 'Mum', signal_id: 'sig_people_mum' }], send_id: sendId },
  ],
  uncertain: [],
  changed: null,
  after_yes: { calendar: 1, reminders: 2, pockets: 0, sends: 1, spends: 0 },
  act_by: '2026-12-29',
  helper: { name: 'Confetti', role: 'designer' },
  ...over,
});
