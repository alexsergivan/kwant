// kwant Life F5 fixtures: one entry per cell of Mira's mockup 11-moments (renewal, return_by, parked), with its copy.
// Every fact carries a signal_id. The two parked-bar cells are the bar itself (`bar`), not a card. Used by
// tests/lifeMoments2.test.mjs and the shot harness.
import type { PrepCard, PrepLine } from './prepTypes';

const TEMPO = { name: 'Tempo', role: 'tech_lead' };
const NONE = { calendar: 0, reminders: 0, pockets: 0, sends: 0, spends: 0 };
const REMIND = { calendar: 1, reminders: 1, pockets: 0, sends: 0, spends: 0 };

// ---- Renewal: StreamCo free trial ----------------------------------------------------------------------------------

const SUB_SIG = 'sig_streamco_1206';
const trialLines = (url: string, sure: boolean): PrepLine[] => [
  {
    step: 'plan', state: 'ready', icon: 'receipt', mode: 'auto', label: 'Service and plan',
    parts: sure ? [{ fact: 'sub.service', strong: true }, ', ', { fact: 'sub.plan' }, ' plan'] : [{ fact: 'sub.service', strong: true }, ', plan not named'],
    facts: sure
      ? [{ key: 'sub.service', value: 'StreamCo', signal_id: SUB_SIG }, { key: 'sub.plan', value: 'Standard', signal_id: SUB_SIG }]
      : [{ key: 'sub.service', value: 'StreamCo', signal_id: SUB_SIG }],
  },
  {
    step: 'price', state: 'ready', icon: 'credit-card', mode: 'auto', label: 'Price after the trial',
    parts: sure
      ? ['Then ', { fact: 'sub.price', strong: true }, ' a month, from ', { fact: 'sub.renews_on' }]
      : ['Then ', { fact: 'sub.price', say_unsure: true }, ' a month'],
    facts: sure
      ? [{ key: 'sub.price', value: '€9.99', signal_id: SUB_SIG }, { key: 'sub.renews_on', value: 'Dec 21', signal_id: SUB_SIG }]
      : [{ key: 'sub.price', value: '€9.99', signal_id: SUB_SIG, uncertain: true }],
  },
  ...(sure
    ? [
        {
          step: 'remind', state: 'ready', icon: 'bell', mode: 'auto', label: 'Reminder',
          parts: ['I’ll remind you ', { fact: 'remind_at', strong: true }],
          facts: [{ key: 'remind_at', value: 'Dec 19 at 09:00', signal_id: SUB_SIG }],
        } as PrepLine,
      ]
    : []),
  {
    step: 'cancel', state: 'ready', icon: 'link', mode: 'auto', label: 'Cancel page',
    parts: sure ? ['Cancel page on ', { url: 'sub.cancel_url' }, ', the sender’s own site'] : [{ url: 'sub.cancel_url' }],
    facts: [{ key: 'sub.cancel_url', value: url, signal_id: SUB_SIG, uncertain: !sure }],
  },
];

const renewal = (over: Partial<PrepCard>): PrepCard => ({
  moment_id: 'm_streamco_trial',
  version: 2,
  kind: 'renewal',
  state: 'ready',
  title: 'Your StreamCo free trial ends Dec 20',
  tag: 'Free trial',
  why: {
    source: 'From your StreamCo email, Dec 6',
    quote: 'Your free trial ends on 20 December. After that, Standard is €9.99 a month.',
    rule: 'You turned on Renewals, so I remind you before a trial turns into a payment.',
    quotes: [{ text: 'Your free trial ends on 20 December. After that, Standard is €9.99 a month.', mark: 'free trial ends on 20 December', source: 'Your StreamCo email, Dec 6', signal_id: SUB_SIG }],
    notes: ['It read this 1 email only. No other mail was opened.'],
  },
  lines: trialLines('https://streamco.example/account/cancel', true),
  uncertain: [],
  changed: null,
  after_yes: REMIND,
  act_by: '2026-12-19T09:00:00Z',
  helper: TEMPO,
  ...over,
});

export const M2_TRIAL: PrepCard = renewal({});

export const M2_TRIAL_UNTRUSTED: PrepCard = renewal({
  moment_id: 'm_streamco_unchecked',
  tag: undefined,
  why: {
    source: 'From an email that says it’s StreamCo, Dec 6',
    quote: 'Your trial ends 20 December. Cancel here: streamco-billing.example/cancel',
    rule: 'You turned on Renewals, so I remind you before a trial turns into a payment.',
    notes: ['The sender didn’t pass the mail check (SPF and DKIM failed).'],
  },
  lines: trialLines('https://streamco-billing.example/cancel', false),
  uncertain: [{ key: 'sub.cancel_url', options: [], held: 'The sender didn’t pass the mail check, so the link isn’t clickable.' }],
});

export const M2_RENEWAL_ACCEPTED: PrepCard = renewal({
  state: 'accepted',
  title: 'Reminder set for Dec 19 at 09:00',
  sub: 'Cancel on StreamCo’s page, then tap Cancelled it',
});

// ---- Return: running shoes ------------------------------------------------------------------------------------------

const DELIVERY_SIG = 'sig_laufwerk_1210';
const ORDER_SIG = 'sig_laufwerk_1201';
const FIND_DROPOFF = [
  { link: 'Google Maps', href: 'https://www.google.com/maps/search/parcel+drop-off+near+me' },
  ', ',
  { link: 'Apple Maps', href: 'https://maps.apple.com/?q=parcel+drop-off' },
];
const returnLines = (dropoff: PrepLine): PrepLine[] => [
  {
    step: 'return_by', state: 'ready', icon: 'calendar', mode: 'auto', label: 'Return by',
    parts: ['Return by ', { fact: 'order.return_by', strong: true }, ', ', { fact: 'order.return_days' }, ' days after ', { fact: 'order.delivered_on' }],
    facts: [
      { key: 'order.return_by', value: 'Sat Jan 9', signal_id: ORDER_SIG },
      { key: 'order.return_days', value: '30', signal_id: ORDER_SIG },
      { key: 'order.delivered_on', value: 'Dec 10', signal_id: DELIVERY_SIG },
    ],
  },
  {
    step: 'item', state: 'ready', icon: 'package', mode: 'auto', label: 'What to return',
    parts: [{ fact: 'order.item' }, ', order ', { fact: 'order.number' }, ', ', { fact: 'order.shop' }],
    facts: [
      { key: 'order.item', value: 'Running shoes', signal_id: ORDER_SIG },
      { key: 'order.number', value: '4471', signal_id: ORDER_SIG },
      { key: 'order.shop', value: 'Laufwerk Berlin', signal_id: ORDER_SIG },
    ],
  },
  dropoff,
];

const DROPOFF_FOUND: PrepLine = {
  step: 'dropoff', state: 'ready', icon: 'map-pin', mode: 'auto', label: 'Drop-off',
  parts: [{ fact: 'dropoff.name', strong: true }, ', about ', { fact: 'dropoff.walk' }, ' walk, ', { fact: 'dropoff.hours' }],
  note: 'from OpenStreetMap',
  facts: [
    { key: 'dropoff.name', value: 'Parcel locker', signal_id: 'sig_osm_locker' },
    { key: 'dropoff.walk', value: '4 min', signal_id: 'sig_osm_locker' },
    { key: 'dropoff.hours', value: 'open 24 h', signal_id: 'sig_osm_locker' },
  ],
};
const DROPOFF_NONE: PrepLine = {
  step: 'dropoff', state: 'ready', icon: 'map-pin', mode: 'auto', label: 'Drop-off',
  parts: ['No drop-off info found nearby. Find one: ', ...FIND_DROPOFF],
  facts: [],
};
const DROPOFF_FAILED: PrepLine = {
  step: 'dropoff', state: 'failed', icon: 'map-pin', mode: 'auto', label: 'Drop-off',
  parts: ['I couldn’t check drop-off points: the map service didn’t answer. Find one: ', ...FIND_DROPOFF],
  facts: [],
};

const RETURN_QUOTE = '30 Tage Rückgaberecht ab Lieferung';
const ret = (over: Partial<PrepCard>): PrepCard => ({
  moment_id: 'm_laufwerk_4471',
  version: 2,
  kind: 'return_by',
  state: 'ready',
  title: 'Return the running shoes by Jan 9',
  why: {
    source: 'Delivery email, Dec 10',
    quote: 'Your order 4471 was delivered on 10 December.',
    rule: 'You turned on Returns, so I keep the return-by date for things you ordered.',
    chips: [
      { label: 'Delivery email, Dec 10', quote: 'Your order 4471 was delivered on 10 December.' },
      { label: 'Order email, Dec 1', quote: RETURN_QUOTE },
    ],
    quotes: [
      { text: 'Your order 4471 was delivered on 10 December.', mark: 'delivered on 10 December', source: 'Your Laufwerk Berlin delivery email, Dec 10', signal_id: DELIVERY_SIG },
      { text: RETURN_QUOTE, mark: '30 Tage Rückgaberecht', source: 'Your Laufwerk Berlin order email, Dec 1', signal_id: ORDER_SIG },
    ],
    notes: ['It read these 2 emails only. No other mail was opened.', 'Drop-off points: OpenStreetMap.'],
  },
  lines: returnLines(DROPOFF_FOUND),
  uncertain: [],
  changed: null,
  after_yes: REMIND,
  act_by: '2027-01-07T09:00:00Z',
  helper: TEMPO,
  ...over,
});

export const M2_RETURN: PrepCard = ret({});
export const M2_RETURN_NO_DROPOFF: PrepCard = ret({ lines: returnLines(DROPOFF_NONE) });
export const M2_RETURN_DROPOFF_FAILED: PrepCard = ret({ lines: returnLines(DROPOFF_FAILED) });

/** No delivered date in the mail: the card only asks the day it came (no return-by date, no guess). */
export const M2_RETURN_ASK: PrepCard = ret({
  moment_id: 'm_laufwerk_4471_ask',
  why: {
    source: 'Order email, Dec 1',
    quote: RETURN_QUOTE,
    rule: 'You turned on Returns, so I keep the return-by date for things you ordered.',
    quotes: [{ text: RETURN_QUOTE, mark: '30 Tage Rückgaberecht', source: 'Your Laufwerk Berlin order email, Dec 1', signal_id: ORDER_SIG }],
  },
  lines: [returnLines(DROPOFF_FOUND)[1]],
  uncertain: [
    {
      key: 'order.delivered_on',
      question: 'When did the running shoes arrive?',
      options: [],
      input: 'date',
      quotes: [{ text: RETURN_QUOTE, mark: '30 Tage Rückgaberecht', source: 'Your Laufwerk Berlin order email, Dec 1', signal_id: ORDER_SIG }],
      held: 'The return-by date waits for the day it came.',
    },
  ],
});

export const M2_RETURN_ACCEPTED: PrepCard = ret({
  state: 'accepted',
  title: 'Return set for Jan 9',
  sub: 'Reminder Jan 7, and a calendar note',
});

// ---- Parked ---------------------------------------------------------------------------------------------------------

const PARK_SIG = 'sig_parked_1452';
const parked = (over: Partial<PrepCard>): PrepCard => ({
  moment_id: 'm_parked_1452',
  version: 1,
  kind: 'parked',
  state: 'accepted',
  title: 'Your car',
  why: {
    source: 'You tapped I parked here',
    quote: 'I parked here, 14:52',
    rule: 'You tapped I parked here. kwant keeps the spot until you tap Found my car.',
  },
  lines: [
    {
      step: 'note', state: 'ready', icon: 'pencil', mode: 'auto', label: 'Your note',
      parts: ['“', { fact: 'car.note' }, '”'],
      facts: [{ key: 'car.note', value: 'Level 3, row C', signal_id: PARK_SIG }],
    },
    {
      step: 'saved', state: 'ready', icon: 'clock', mode: 'auto', label: 'Saved',
      parts: ['Saved ', { fact: 'car.saved_at', strong: true }],
      facts: [
        { key: 'car.saved_at', value: '14:52', signal_id: PARK_SIG },
        { key: 'car.lat', value: '52.5200', signal_id: PARK_SIG },
        { key: 'car.lon', value: '13.4050', signal_id: PARK_SIG },
        { key: 'car.accuracy_m', value: '15', signal_id: PARK_SIG },
      ],
    },
    {
      step: 'ticket', state: 'ready', icon: 'ticket', mode: 'auto', label: 'Ticket',
      parts: ['Ticket until ', { fact: 'car.ticket_until', strong: true }, '. I’ll nudge you at ', { fact: 'nudge_at' }],
      facts: [
        { key: 'car.ticket_until', value: '17:30', signal_id: PARK_SIG },
        { key: 'nudge_at', value: '17:15', signal_id: PARK_SIG },
      ],
    },
  ],
  uncertain: [],
  changed: null,
  after_yes: NONE,
  act_by: '2026-12-15T17:15:00Z',
  ...over,
});

export const M2_YOUR_CAR: PrepCard = parked({});

/** Over 500 m off: the server kept the note only, so there is no pin and no Walk there. */
export const M2_PARKED_ROUGH: PrepCard = parked({
  moment_id: 'm_parked_rough',
  title: 'Location too rough, saved your note',
  sub: '“Level 3, row C”, saved 14:52. The phone’s location was over 500 m off',
  lines: [
    {
      step: 'note', state: 'ready', icon: 'pencil', mode: 'auto', label: 'Your note',
      parts: ['“', { fact: 'car.note' }, '”'],
      facts: [{ key: 'car.note', value: 'Level 3, row C', signal_id: PARK_SIG }],
    },
  ],
});

/** One entry per 11-moments cell, in the mockup's order. `bar` cells are the I parked here bar on phone Today. */
export const MOMENTS2_ALL: { name: string; card?: PrepCard; bar?: { secure: boolean } }[] = [
  { name: 'trial-ends', card: M2_TRIAL },
  { name: 'link-not-checked', card: M2_TRIAL_UNTRUSTED },
  { name: 'after-the-yes', card: M2_RENEWAL_ACCEPTED },
  { name: 'return-deadline', card: M2_RETURN },
  { name: 'no-dropoff', card: M2_RETURN_NO_DROPOFF },
  { name: 'when-did-it-arrive', card: M2_RETURN_ASK },
  { name: 'dropoff-failed', card: M2_RETURN_DROPOFF_FAILED },
  { name: 'return-set', card: M2_RETURN_ACCEPTED },
  { name: 'i-parked-here', bar: { secure: true } },
  { name: 'your-car', card: M2_YOUR_CAR },
  { name: 'plain-http', bar: { secure: false } },
  { name: 'location-too-rough', card: M2_PARKED_ROUGH },
];
