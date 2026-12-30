// inbox-line-names-the-zone: an Inbox line puts a routine's own time next to "ran ...", which is on this device's
// clock. When the two clocks differ at the moment of the run, the line names the routine's zone, in the words of
// the Routines page. The device is in Berlin here; `inboxAway095` keeps a device on UTC with a routine on UTC.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';
import { withLocale } from './pinLocale.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };
const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { metaLine, scheduleShort } from './src/doneAway';
  export { describeSchedule } from './src/continuity';
  export * as fx from './src/doneAwayFixture';
  export { DoneItemView } from './src/components/DoneDetail';
`);
const { fx } = m;
const JANUARY = '2026-01-07T06:08:00Z'; // a Wednesday; Berlin is UTC+1
const JULY = '2026-07-08T06:08:00Z'; // a Wednesday; Berlin is UTC+2

const weekly = (time, tz, ...weekdays) => ({ type: 'weekly', time, weekdays: weekdays.length ? weekdays : ['wed'], tz });
/** The line of a run that started at `ranAt`, read a minute later unless `now` says otherwise. */
const line = (schedule, ranAt, { now = Date.parse(ranAt) + 60_000, run = {}, item = {} } = {}) =>
  m.metaLine(
    { ...fx.AWAY_ROUTINE_REVIEW, timestamp: ranAt, ...item },
    { ...fx.AWAY_ROUTINE, schedule },
    { ...fx.AWAY_RUN, trigger: 'schedule', started_at: ranAt, ...run },
    now,
  );

test('zone: a routine on UTC, read in Berlin, says UTC', () => {
  assert.equal(line(weekly('06:08', 'UTC'), JANUARY), 'Ben · routine, every Wed 6:08\u00a0AM UTC · ran 7:08\u00a0AM on schedule');
  assert.equal(line(weekly('06:08', 'Etc/UTC'), JULY), 'Ben · routine, every Wed 6:08\u00a0AM UTC · ran 8:08\u00a0AM on schedule');
});

test('zone: a routine on Kyiv time, read in Berlin, says Kyiv time', () => {
  assert.equal(line(weekly('09:00', 'Europe/Kyiv', 'mon'), '2026-01-05T07:00:00Z'), 'Ben · routine, every Mon 9:00\u00a0AM Kyiv time · ran 8:00\u00a0AM on schedule');
});

test('zone: a zone half an hour off is another clock', () => {
  assert.equal(line(weekly('09:00', 'Asia/Kolkata'), '2026-01-07T03:30:00Z'), 'Ben · routine, every Wed 9:00\u00a0AM Kolkata time · ran 4:30\u00a0AM on schedule');
});

test('zone: Berlin and Vienna are one clock, so nothing is added', () => {
  for (const at of [JANUARY, JULY]) assert.doesNotMatch(line(weekly('07:08', 'Europe/Vienna'), at), /time|Vienna/, at);
  assert.equal(line(weekly('07:08', 'Europe/Berlin'), JANUARY), 'Ben · routine, every Wed 7:08\u00a0AM · ran 7:08\u00a0AM on schedule');
  assert.equal(line(weekly('07:08', 'Europe/Vienna'), JANUARY), 'Ben · routine, every Wed 7:08\u00a0AM · ran 7:08\u00a0AM on schedule');
});

test('zone: Lagos in January is Berlin’s clock, also when read in July', () => {
  const want = 'every Wed 7:08\u00a0AM · ran ';
  assert.ok(line(weekly('07:08', 'Africa/Lagos'), JANUARY).includes(want));
  assert.ok(line(weekly('07:08', 'Africa/Lagos'), JANUARY, { now: Date.parse(JULY) }).includes(want));
});

test('zone: Lagos in July is another clock, also when read in January', () => {
  assert.equal(line(weekly('07:08', 'Africa/Lagos'), JULY), 'Ben · routine, every Wed 7:08\u00a0AM Lagos time · ran 8:08\u00a0AM on schedule');
  assert.equal(line(weekly('07:08', 'Africa/Lagos'), JULY, { now: Date.parse('2027-01-06T09:00:00Z') }), 'Ben · routine, every Wed 7:08\u00a0AM Lagos time · ran Jul 8, 2026, 8:08\u00a0AM on schedule');
});

test('zone: on the night the clocks change, the minute of the run decides', () => {
  // Berlin goes from UTC+1 to UTC+2 at 01:00 UTC on Mar 29, 2026, and back at 01:00 UTC on Oct 25. Lagos stays UTC+1.
  const lagos = (time) => weekly(time, 'Africa/Lagos', 'sun');
  assert.equal(line(lagos('01:59'), '2026-03-29T00:59:00Z'), 'Ben · routine, every Sun 1:59\u00a0AM · ran 1:59\u00a0AM on schedule');
  assert.equal(line(lagos('02:00'), '2026-03-29T01:00:00Z'), 'Ben · routine, every Sun 2:00\u00a0AM Lagos time · ran 3:00\u00a0AM on schedule');
  assert.equal(line(lagos('01:59'), '2026-10-25T00:59:00Z'), 'Ben · routine, every Sun 1:59\u00a0AM Lagos time · ran 2:59\u00a0AM on schedule');
  assert.equal(line(lagos('02:00'), '2026-10-25T01:00:00Z'), 'Ben · routine, every Sun 2:00\u00a0AM · ran 2:00\u00a0AM on schedule');
});

test('zone: the same time on another day is another clock', () => {
  process.env.TZ = 'Pacific/Honolulu'; // UTC-10; Kiritimati is UTC+14, a whole day ahead
  try {
    assert.equal(line(weekly('09:00', 'Pacific/Kiritimati'), '2026-01-06T19:00:00Z'), 'Ben · routine, every Wed 9:00\u00a0AM Kiritimati time · ran 9:00\u00a0AM on schedule');
  } finally {
    process.env.TZ = 'Europe/Berlin';
  }
});

test('zone: every kind of schedule with a time names it', () => {
  const said = (s) => line(s, JANUARY).split(' · ')[1];
  assert.equal(said({ type: 'daily', time: '06:08', tz: 'UTC' }), 'routine, every day 6:08\u00a0AM UTC');
  assert.equal(said(weekly('06:08', 'UTC', 'mon', 'wed')), 'routine, every Mon, Wed 6:08\u00a0AM UTC');
  assert.equal(said({ type: 'monthly', time: '06:08', days: [7, 'last'], tz: 'UTC' }), 'routine, monthly on the 7th and last day 6:08\u00a0AM UTC');
  assert.equal(said({ type: 'cron', expression: '8 6 * * wed', tz: 'UTC' }), 'routine, every Wed 6:08\u00a0AM UTC');
});

test('zone: a schedule without a time in it stays as it is', () => {
  const said = (s) => line(s, JANUARY).split(' · ')[1];
  assert.equal(said({ type: 'once', at: JANUARY }), 'routine, once');
  assert.equal(said({ type: 'interval', every_minutes: 120 }), 'routine, every 2 h');
  assert.equal(said({ type: 'cron', expression: '0 9 * * MON#2', tz: 'UTC' }), 'routine, on a custom rule');
});

test('zone: a missing or unknown zone, or no time of the run, leaves the line as it was', () => {
  for (const tz of [undefined, null, '', 'Mars/Olympus', 'not a zone']) {
    assert.equal(line(weekly('06:08', tz), JANUARY), 'Ben · routine, every Wed 6:08\u00a0AM · ran 7:08\u00a0AM on schedule', String(tz));
  }
  assert.equal(line(weekly('06:08', 'UTC'), JANUARY, { run: { started_at: 'nope' }, item: { timestamp: 'nope' } }), 'Ben · routine, every Wed 6:08\u00a0AM');
  assert.equal(m.scheduleShort(weekly('06:08', 'UTC')), 'every Wed 6:08\u00a0AM', 'on its own, with no moment to compare');
});

test('zone: without the run’s own start, the item’s time decides', () => {
  const july = { item: { timestamp: JULY }, now: Date.parse(JULY) + 60_000 };
  const want = 'Ben · routine, every Wed 7:08\u00a0AM Lagos time · ran 8:08\u00a0AM on schedule';
  assert.equal(line(weekly('07:08', 'Africa/Lagos'), JANUARY, { ...july, run: { started_at: 'nope' } }), want);
  assert.equal(line(weekly('07:08', 'Africa/Lagos'), JANUARY, { ...july, run: { started_at: null } }), want);
});

test('zone: the run’s own start decides, not the later time of its item', () => {
  // The run starts a minute before Berlin's clock goes forward; its item is stamped after that.
  const item = { timestamp: '2026-03-29T01:05:00Z' };
  assert.equal(line(weekly('01:59', 'Africa/Lagos', 'sun'), '2026-03-29T00:59:00Z', { item, now: Date.parse('2026-03-29T01:06:00Z') }), 'Ben · routine, every Sun 1:59\u00a0AM · ran 1:59\u00a0AM on schedule');
});

test('zone: a run you started yourself names it too', () => {
  assert.equal(line(weekly('09:00', 'UTC'), JANUARY, { run: { trigger: 'manual' } }), 'Ben · routine, every Wed 9:00\u00a0AM UTC · ran 7:08\u00a0AM because you pressed Run now');
});

test('zone: on a 24-hour device', () => {
  withLocale('en-GB', () => {
    assert.equal(line(weekly('06:08', 'UTC'), JANUARY), 'Ben · routine, every Wed 06:08 UTC · ran 07:08 on schedule');
    assert.equal(line(weekly('07:08', 'Europe/Vienna'), JANUARY), 'Ben · routine, every Wed 07:08 · ran 07:08 on schedule');
  });
});

test('zone: the words are the ones the Routines page has', () => {
  for (const tz of ['UTC', 'Europe/Kyiv', 'America/New_York', 'America/Argentina/Buenos_Aires', 'Etc/GMT-3', 'Etc/GMT+5']) {
    const words = m.describeSchedule({ type: 'daily', time: '06:08', tz }).split(', ')[1];
    assert.ok(line({ type: 'daily', time: '06:08', tz }, JANUARY).includes(`every day 6:08\u00a0AM ${words} · ran `), `${tz}: ${words}`);
  }
});

test('zone: the opened Inbox item shows it', () => {
  const routine = { ...fx.AWAY_ROUTINE, schedule: weekly('06:08', 'UTC') };
  const run = { ...fx.AWAY_RUN, trigger: 'schedule', started_at: JANUARY };
  const html = m.renderToStaticMarkup(
    m.React.createElement(m.DoneItemView, { item: { ...fx.AWAY_ROUTINE_REVIEW, timestamp: JANUARY }, d: { ...fx.AWAY_DETAIL, routine, run }, place: null, now: Date.parse(JANUARY) + 60_000 }),
  );
  assert.match(html, /data-done-meta="true">Ben · routine, every Wed 6:08\u00a0AM UTC · ran 7:08\u00a0AM on schedule</);
});
