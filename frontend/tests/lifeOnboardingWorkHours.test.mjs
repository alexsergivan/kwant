// G1j ↔ G1b contract: work_hours goes out as {from, to, days} and comes back as "HH:MM-HH:MM mon,tue,…".
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/life/onboarding';`);

// The value G1b's about.rs work_hours() stores for a PUT body (days in Monday-first order, joined by commas).
const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];
const serverValue = (w) => `${w.from}-${w.to} ${DAYS.filter((d) => w.days.includes(d)).join(',')}`;

test('a saved Mon–Fri 09:00–18:00 round-trips through the server shape', () => {
  const body = m.workHoursBody(m.WORK_DEFAULT);
  assert.deepEqual(body, { from: '09:00', to: '18:00', days: ['mon', 'tue', 'wed', 'thu', 'fri'] });
  assert.deepEqual(Object.keys(body).sort(), ['days', 'from', 'to'], 'deny_unknown_fields: only from, to and days');
  const stored = serverValue(body);
  assert.equal(stored, '09:00-18:00 mon,tue,wed,thu,fri');
  const back = m.parseWorkHours(stored);
  assert.deepEqual(back, body);
  assert.ok(m.sameWorkHours(back, m.WORK_DEFAULT), 'an unchanged saved value is not sent again');
});

test('a changed time and other days round-trip too, days kept in server order', () => {
  const w = { from: '08:30', to: '17:00', days: ['sat', 'mon', 'mon', 'wed'] };
  const body = m.workHoursBody(w);
  assert.deepEqual(body.days, ['mon', 'wed', 'sat']);
  assert.deepEqual(m.parseWorkHours(serverValue(body)), body);
  assert.equal(m.workDaysText(body.days), 'Monday, Wednesday and Saturday');
  assert.equal(m.workDaysText(m.WEEKDAYS), 'Monday to Friday');
});

test('anything not in the server shape reads as not told', () => {
  for (const v of ['09:00-18:00', { hours: '09:00-18:00', days: 31 }, { from: '09:00', to: '18:00', days: ['mon'] }, '9:00-18:00 mon', '09:00-09:00 mon', '09:00-18:00 xyz', '25:00-18:00 mon', null, undefined]) {
    assert.equal(m.parseWorkHours(v), null, JSON.stringify(v));
  }
});

test('Send me these steps is plain text with Google’s own label and no address of the person', () => {
  const g = m.linkStepsText('google');
  assert.match(g, /^How to find your calendar’s private link\n1\. Open calendar\.google\.com on a computer\./);
  assert.match(g, /Secret address in iCal format/);
  assert.doesNotMatch(g, /I only read|never send/i);
  assert.match(m.linkStepsText('todoist'), /Settings, then Integrations, then Calendar feed/);
});
