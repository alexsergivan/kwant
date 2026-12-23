// kwant Life F3 (autonomy/kwant-life/spec.md §9, §11 F3, §13.5a, Lin review R4; design 09-settings-life-*, kwant-cloud
// 06-calendar-*): Settings › Life and the space's Life switch. Nothing calls the network until S2 is live
// (lifeApi.ready). With the stub: the five groups in order, seven kinds, My birthday's date, the quiet budget, maps
// lookups, the two locked Never rows, the calendar link (with its help sheet), contacts, the Tell box, the forward
// address on self-hosted only, and Forget my Life data. Every change shows the server's answer.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLSelectElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'SubmitEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
// The window's width answers min-/max-width queries, so a test can turn a tablet (jsdom starts at 1024 px, a desktop).
let width = 1024;
const queries = new Set();
g.window.matchMedia = g.matchMedia = (query) => {
  const min = /min-width:\s*([\d.]+)px/.exec(query);
  const max = /max-width:\s*([\d.]+)px/.exec(query);
  const list = {
    media: query,
    get matches() {
      return !!(min || max) && (!min || width >= Number(min[1])) && (!max || width <= Number(max[1]));
    },
    on: new Set(),
    addEventListener: (_, fn) => (list.on.add(fn), queries.add(list)),
    removeEventListener: (_, fn) => (list.on.delete(fn), list.on.size || queries.delete(list)),
    addListener() {},
    removeListener() {},
  };
  return list;
};
const resize = async (px) => {
  width = px;
  for (const l of [...queries]) for (const fn of [...l.on]) fn({ matches: l.matches, media: l.media });
  await settle();
};
g.IS_REACT_ACT_ENVIRONMENT = false;
const fetched = [];
g.fetch = async (url) => (fetched.push(String(url)), { ok: false, status: 404, json: async () => ({}), clone() { return this; } });

const m = await loadBundled(`
  import React from 'react';
  export { React };
  export { createRoot } from 'react-dom/client';
  export * as st from './src/life/settings';
  export * as life from './src/life/lifeStore';
  export * as nav from './src/nav';
  export { LifeSettings, LifeSwitchCard, LIFE_HEAD, LIFE_OFF_LINE, LIFE_OFF_LINE_FORGOT } from './src/components/life/LifeSettings';
  export { CALENDAR_HELP } from './src/components/life/CalendarHelpSheet';
`);
const { React, createRoot, st, life } = m;
/** The real fetch-backed source, kept before any stub replaces it. */
const realSource = { ...st.lifeSettingsSource };
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const click = (el) => el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
const key = (el, k) => el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
const type = (el, v) => {
  const proto = el.tagName === 'SELECT' ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, v);
  el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
};

const KINDS_ON = { trip: true, birthday_mine: true, birthday_theirs: true, appointment: true, renewal: true, return_by: true, parked: true };
const base = () => ({ on: true, quiet_max: 3, quiet_from: '22:00', quiet_to: '07:00', geo_on: true, prep_bot: null, kinds: { ...KINDS_ON }, my_birthday: null, hosted: false, forward_address: null });

/** A stub of Vega's S2 (and S4's sources): records every call and answers like the server would. */
function stubServer(start = base(), sources = []) {
  const calls = [];
  const srv = { s: structuredClone(start), sources: structuredClone(sources), calls, fail: null };
  const guard = (name) => {
    if (srv.fail) {
      const f = srv.fail;
      throw new st.LifeApiError(f.message ?? 'nope', f.status, f.reason ?? null);
    }
    void name;
  };
  Object.assign(st.lifeSettingsSource, {
    get: async (space) => (calls.push(['get', space]), guard('get'), structuredClone(srv.s)),
    put: async (space, patch) => {
      calls.push(['put', space, structuredClone(patch)]);
      guard('put');
      const { kinds, ...rest } = patch;
      srv.s = { ...srv.s, ...rest, kinds: { ...srv.s.kinds, ...(kinds ?? {}) } };
      return structuredClone(srv.s);
    },
    sources: async (space) => (calls.push(['sources', space]), structuredClone(srv.sources)),
    addSource: async (space, body) => {
      calls.push(['add', space, structuredClone(body)]);
      guard('add');
      const src = body.kind === 'ics'
        ? { id: 'src_ics', kind: 'ics', label: 'Google Calendar · …a3f9', enabled: true, last_sync_at: null, last_status: 'ok', last_error: null, found: { trips: 2, birthdays: 3, appointments: 6 } }
        : { id: 'src_vcf', kind: 'vcard', label: body.name, enabled: true, last_sync_at: null, last_status: 'ok', last_error: null };
      srv.sources.push(src);
      return src;
    },
    removeSource: async (space, id) => (calls.push(['remove', space, id]), guard('remove'), void (srv.sources = srv.sources.filter((x) => x.id !== id))),
    tell: async (space, text) => (calls.push(['tell', space, text]), guard('tell')),
    // S2: deletes the life_spaces row, so Life is off with default settings; answers {forgot, on: false}.
    forget: async (space) => {
      calls.push(['forget', space]);
      guard('forget');
      srv.sources = [];
      srv.s = { ...base(), on: false };
      return { on: false };
    },
  });
  return srv;
}

async function mount(srv, props = {}) {
  document.body.innerHTML = '';
  life.lifeStore._reset();
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.LifeSettings, { spaceId: 'spc_1', phone: false, onOpenExport: () => srv.calls.push(['export']), ...props }));
  await settle();
  const q = (x) => el.querySelector(x);
  const qa = (x) => [...el.querySelectorAll(x)];
  const btn = (t) => qa('button').find((b) => b.textContent.trim() === t);
  return { el, root, q, qa, btn, text: () => el.textContent.replace(/\s+/g, ' '), sw: (label) => q(`[role="switch"][aria-label="${label}"]`) };
}

// ---------------------------------------------------------------------------

test('until S2 is live nothing calls the network: the switch reads off and the Life tab and General row are gated', async () => {
  const before = fetched.length;
  assert.equal(st.lifeApi.ready, false);
  assert.deepEqual(await life.lifeSwitchSource.get('spc_1'), { on: false });
  assert.equal(fetched.length, before, 'no request while S2 is not wired');
  const src = readFileSync(new URL('../src/components/SpaceSettings.tsx', import.meta.url), 'utf8');
  assert.match(src, /TABS\.filter\(\(t\) => t\.id !== 'life' \|\| lifeApi\.ready\)/, 'the Life tab waits for S2');
  assert.match(src, /\{lifeApi\.ready && <LifeSwitchCard/, 'the General switch waits for S2');
  assert.ok(src.indexOf('<DevModeSettings') < src.indexOf('<LifeSwitchCard'), 'the Life switch sits right after Dev mode');
  // The address resolves (a link to it is safe) and the tab sits second, after General.
  assert.deepEqual(m.nav.parseView('settings/life')?.view, { kind: 'settings', scope: 'space', tab: 'life' });
  assert.equal(m.nav.SPACE_SETTINGS_TABS[1], 'life');
  assert.equal(m.nav.SPACE_SETTINGS_TAB_LABELS.life, 'Life');
});

test('once ready, the switch reads S2', async () => {
  const srv = stubServer({ ...base(), on: true });
  st.lifeApi.ready = true;
  try {
    assert.deepEqual(await life.lifeSwitchSource.get('spc_9'), { on: true });
    assert.deepEqual(srv.calls[0], ['get', 'spc_9']);
  } finally {
    st.lifeApi.ready = false;
  }
});

test('parse: missing fields fall back to the spec defaults, unknown kinds stay on, a bad birthday is dropped', () => {
  const s = st.parseLifeSettings({ on: true, kinds: { trip: false }, my_birthday: '02-30', quiet_max: 42 });
  assert.equal(s.quiet_max, 10, 'clamped to 0–10');
  assert.equal(s.quiet_from, '22:00');
  assert.equal(s.quiet_to, '07:00');
  assert.equal(s.geo_on, true);
  assert.equal(s.kinds.trip, false);
  assert.equal(s.kinds.parked, true);
  assert.equal(s.my_birthday, null, 'Feb 30 is not a date');
  assert.equal(s.hosted, false);
  assert.equal(st.parseLifeSettings({ quiet_max: 3 }), null, 'no on: not a Life answer');
});

test('calendar link: webcal becomes https, the calendar page is named as the mistake, an .ics and an iCloud link pass', () => {
  assert.deepEqual(st.checkCalendarLink('  webcal://p52-caldav.icloud.com/published/2/MTIz  '), { ok: true, url: 'https://p52-caldav.icloud.com/published/2/MTIz' });
  assert.equal(st.checkCalendarLink('https://calendar.google.com/calendar/ical/x%40gmail.com/private-abc/basic.ics').ok, true);
  assert.equal(st.checkCalendarLink('https://outlook.office365.com/owa/calendar/abc/def/calendar.ics').ok, true);
  assert.deepEqual(st.checkCalendarLink('https://calendar.google.com/calendar/u/0/r'), { ok: false, why: 'calendar_page' });
  assert.deepEqual(st.checkCalendarLink('https://outlook.live.com/calendar/0/view/month'), { ok: false, why: 'calendar_page' });
  assert.deepEqual(st.checkCalendarLink('https://www.icloud.com/calendar/'), { ok: false, why: 'calendar_page' });
  assert.deepEqual(st.checkCalendarLink('my calendar'), { ok: false, why: 'not_a_link' });
  assert.deepEqual(st.checkCalendarLink('javascript:alert(1)'), { ok: false, why: 'not_a_link' });
  assert.deepEqual(st.checkCalendarLink(''), { ok: false, why: 'empty' });
  assert.match(st.CALENDAR_WHY.calendar_page, /calendar page, not the calendar link/);
});

test('words: found line, birthday text, vCard check', () => {
  assert.equal(st.foundLine({ trips: 2, birthdays: 3, appointments: 6 }), 'Found 2 trips, 3 birthdays and 6 appointments in the next 4 months.');
  assert.equal(st.foundLine({ trips: 1 }), 'Found 1 trip in the next 4 months.');
  assert.equal(st.foundLine({ trips: 0 }), 'Nothing coming up in the next 4 months yet.');
  assert.equal(st.foundLine(null), null);
  assert.equal(st.birthdayText('01-02'), 'Jan 2');
  assert.equal(st.birthdayText('1990-12-31'), 'Dec 31');
  assert.equal(st.birthdayText('13-01'), null);
  assert.equal(st.checkVcard('a.vcf', 10, 'BEGIN:VCARD\nFN:Anna\nEND:VCARD'), null);
  assert.match(st.checkVcard('notes.txt', 10, 'hello'), /isn’t a contacts file/);
  assert.match(st.checkVcard('big.vcf', 6 * 1024 * 1024, ''), /over 5 MB/);
});

test('on: head, five groups in the design order, seven kinds, locked Never rows without a switch', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  assert.equal(v.q('[data-life-settings]').dataset.state, 'on');
  assert.ok(v.text().includes(m.LIFE_HEAD));
  assert.equal(m.LIFE_HEAD, 'Runs in your kwant, on your AI plan. Nothing is sent or bought without your yes.');
  assert.ok(v.q('[data-mood-glyph="star"]'), 'the creature has its star while Life is on');
  assert.deepEqual(v.qa('[data-life-group]').map((x) => x.dataset.lifeGroup), ['looks', 'quiet', 'prepares', 'alone', 'data']);
  const prep = v.q('[data-life-group="prepares"]');
  assert.deepEqual([...prep.querySelectorAll('[role="switch"]')].map((x) => x.getAttribute('aria-label')), ['Trips', 'My birthday', 'Friends’ birthdays', 'Appointments', 'Renewals and trials', 'Returns', 'Where I parked']);
  for (const id of ['spend', 'send']) {
    const row = v.q(`[data-life-row="${id}"]`);
    assert.ok(row.textContent.includes('Never'));
    assert.equal(row.querySelector('[role="switch"]'), null, `${id} has no switch`);
  }
  assert.ok(v.q('[data-life-row="spend"]').textContent.includes('kwant shows prices. You buy.'));
  assert.ok(v.q('[data-life-row="send"]').textContent.includes('Drafts only. You tap Send.'));
  assert.equal(v.q('[data-life-row="forward"]'), null, 'no bot address: no forward row');
  v.root.unmount();
});

test('the forward address shows on self-hosted only; kwant Cloud hides it even if one arrives', async () => {
  let v = await mount(stubServer({ ...base(), forward_address: 'home+life@bots.example.com' }));
  assert.ok(v.q('[data-life-row="forward"]').textContent.includes('home+life@bots.example.com'));
  v.root.unmount();
  v = await mount(stubServer({ ...base(), hosted: true, forward_address: 'home+life@bots.example.com' }));
  assert.equal(v.q('[data-life-row="forward"]'), null);
  assert.ok(v.q('[data-life-row="calendar"]'), 'the calendar link is the first source on Cloud');
  assert.ok(v.q('[data-life-row="tell"]'), 'with the Tell box beside it');
  v.root.unmount();
});

test('switch: off saves on:false, hides Today and the groups, keeps one sentence and Your data; on again brings them back', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  assert.equal(life.lifeStore.isOn('spc_1'), true);
  click(v.sw('Life'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { on: false }]);
  assert.equal(life.lifeStore.isOn('spc_1'), false, 'Today goes away at once');
  assert.equal(v.q('[data-life-settings]').dataset.state, 'off');
  assert.ok(v.text().includes(m.LIFE_OFF_LINE));
  assert.deepEqual(v.qa('[data-life-group]').map((x) => x.dataset.lifeGroup), ['data']);
  assert.ok(v.q('[data-mood-glyph="moon"]'));
  click(v.sw('Life'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { on: true }]);
  assert.equal(v.qa('[data-life-group]').length, 5);
  v.root.unmount();
});

test('the switch follows a life event from another device', async () => {
  const v = await mount(stubServer());
  life.lifeStore.event({ space_id: 'spc_1', on: false });
  await settle();
  assert.equal(v.q('[data-life-settings]').dataset.state, 'off');
  v.root.unmount();
});

test('kinds and maps: one switch saves one change and shows the server’s answer', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  click(v.sw('Trips'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { kinds: { trip: false } }]);
  assert.equal(v.sw('Trips').getAttribute('aria-checked'), 'false');
  assert.equal(v.sw('Appointments').getAttribute('aria-checked'), 'true');
  click(v.sw('Look up maps and weather'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { geo_on: false }]);
  assert.ok(v.q('[data-life-row="geo"]').textContent.includes('Off: cards show Maps links only'));
  v.root.unmount();
});

test('maps and weather says what is shared: your start and destination, never event titles or notes', async () => {
  const v = await mount(stubServer());
  const text = v.q('[data-life-row="geo"]').textContent;
  assert.ok(text.includes('Shares your start and destination with public map and weather services, never event titles or notes'), text);
  assert.ok(!/never names|rounded/.test(text), 'the place goes out as written, and it can hold a name');
  v.root.unmount();
});

test('a failed save keeps the old value and says so', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  srv.fail = { status: 500, message: 'The server is busy. Try again in a moment.' };
  click(v.sw('Returns'));
  await settle();
  assert.equal(v.sw('Returns').getAttribute('aria-checked'), 'true');
  assert.ok(v.q('[role="alert"]').textContent.includes('The server is busy'));
  v.root.unmount();
});

test('quiet budget: the stepper saves 0–10 and stops at the ends; quiet hours save both times', async () => {
  const srv = stubServer({ ...base(), quiet_max: 9 });
  const v = await mount(srv);
  click(v.q('[aria-label="More nudges"]'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { quiet_max: 10 }]);
  assert.equal(v.q('[data-quiet-max]').textContent, '10');
  assert.equal(v.q('[aria-label="More nudges"]').disabled, true);
  click(v.q('[data-life-row="quiet-hours"] button'));
  await settle();
  const [from, to] = v.qa('[data-life-row="quiet-hours"] input[type="time"]');
  type(from, '23:00');
  type(to, '06:30');
  await settle();
  click(v.btn('Save'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { quiet_from: '23:00', quiet_to: '06:30' }]);
  assert.ok(v.q('[data-life-row="quiet-hours"]').textContent.includes('23:00 to 06:30'));
  assert.ok(v.q('[data-life-group="quiet"]').textContent.includes('“Leave now” always comes through'));
  v.root.unmount();
});

test('My birthday: add the date with month and day, it shows as told, and can be removed', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  click(v.q('[data-birthday-edit]'));
  await settle();
  const [month, day] = v.qa('[data-life-row="birthday_mine"] select');
  type(month, '2');
  await settle();
  assert.equal(day.querySelectorAll('option').length, 29, 'February has 29 days to pick from');
  type(month, '1');
  type(day, '2');
  await settle();
  click(v.btn('Save'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { my_birthday: '01-02' }]);
  assert.ok(v.q('[data-life-row="birthday_mine"]').textContent.includes('Jan 2 · from you'));
  click(v.q('[data-birthday-edit]'));
  await settle();
  click(v.btn('Remove date'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { my_birthday: null }]);
  v.root.unmount();
});

test('calendar: a page address is refused before any call, a webcal link is added as https, then shows what kwant found', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  const input = v.q('[data-life-row="calendar"] input');
  type(input, 'https://calendar.google.com/calendar/u/0/r');
  await settle();
  click(v.btn('Add calendar'));
  await settle();
  assert.ok(!srv.calls.some((c) => c[0] === 'add'), 'nothing sent');
  assert.equal(input.getAttribute('aria-invalid'), 'true');
  assert.ok(v.q('[data-life-row="calendar"] [role="alert"]').textContent.includes('calendar page, not the calendar link'));
  type(input, 'webcal://calendar.google.com/calendar/ical/x/private-abc/basic.ics');
  await settle();
  click(v.btn('Add calendar'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['add', 'spc_1', { kind: 'ics', url: 'https://calendar.google.com/calendar/ical/x/private-abc/basic.ics' }]);
  const row = v.q('[data-life-row="calendar"]');
  assert.ok(row.textContent.includes('Connected'));
  assert.ok(row.textContent.includes('Google Calendar · …a3f9'), 'the redacted label, never the secret link');
  assert.ok(!row.textContent.includes('private-abc'));
  assert.ok(row.textContent.includes('Found 2 trips, 3 birthdays and 6 appointments in the next 4 months.'));
  click(v.btn('Remove'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['remove', 'spc_1', 'src_ics']);
  assert.ok(v.q('[data-life-row="calendar"] input'), 'back to the field');
  v.root.unmount();
});

test('calendar: the server’s refusal shows under the field in its words', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  srv.fail = { status: 400, reason: 'public_only', message: 'kwant can’t read addresses inside your own network.' };
  type(v.q('[data-life-row="calendar"] input'), 'https://192.168.1.4/cal.ics');
  await settle();
  click(v.btn('Add calendar'));
  await settle();
  assert.ok(v.q('[data-life-row="calendar"] [role="alert"]').textContent.includes('inside your own network'));
  v.root.unmount();
});

test('help sheet: Google first, arrows move between three tabs, Escape closes it and focus returns', async () => {
  const v = await mount(stubServer());
  const open = v.q('[data-calendar-help-open]');
  open.focus();
  click(open);
  await settle();
  const sheet = document.querySelector('[data-calendar-help] [role="dialog"]');
  assert.ok(sheet, 'opens');
  assert.equal(sheet.getAttribute('aria-modal'), 'true');
  const tabs = [...sheet.querySelectorAll('[role="tab"]')];
  assert.deepEqual(tabs.map((t) => t.textContent), ['Google', 'iCloud', 'Outlook']);
  assert.equal(tabs[0].getAttribute('aria-selected'), 'true');
  assert.match(tabs[0].className, /bg-accent text-on-accent/, 'the picked tab’s label is readable on the accent in both themes');
  assert.ok(sheet.textContent.includes('Secret address in iCal format'));
  assert.equal(document.activeElement?.textContent, 'Where do I find my calendar link?', 'focus starts on the title');
  key(tabs[0], 'ArrowRight');
  await settle();
  assert.equal(tabs[1].getAttribute('aria-selected'), 'true');
  assert.ok(sheet.textContent.includes('Public Calendar'));
  key(tabs[1], 'End');
  await settle();
  assert.ok(sheet.textContent.includes('Publish a calendar'));
  assert.ok(sheet.textContent.includes('Anyone with this link can read that calendar'));
  for (const app of Object.values(m.CALENDAR_HELP)) assert.equal(app.steps.length, 4, `${app.tab}: four steps`);
  key(document.body, 'Escape');
  await settle();
  assert.equal(document.querySelector('[data-calendar-help]'), null, 'closed');
  assert.equal(document.activeElement, open, 'focus back on the link');
  v.root.unmount();
});

test('contacts: a non-vCard file is refused on the device; a .vcf is sent as text, never as a path', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  const input = v.q('[data-vcard-input]');
  const pick = async (file) => {
    Object.defineProperty(input, 'files', { value: [file], configurable: true });
    input.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
  };
  await pick({ name: 'notes.txt', size: 5, text: async () => 'hello' });
  assert.ok(!srv.calls.some((c) => c[0] === 'add'));
  assert.ok(v.q('[data-life-row="contacts"]').textContent.includes('isn’t a contacts file'));
  const vcf = 'BEGIN:VCARD\nVERSION:3.0\nFN:Anna\nBDAY:--1223\nEND:VCARD';
  await pick({ name: 'contacts.vcf', size: vcf.length, text: async () => vcf });
  assert.deepEqual(srv.calls.at(-1), ['add', 'spc_1', { kind: 'vcard', text: vcf, name: 'contacts.vcf' }]);
  assert.ok(v.q('[data-life-row="contacts"]').textContent.includes('contacts.vcf · birthdays only'));
  v.root.unmount();
});

test('Tell box: sends the words and says what happens next', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  type(v.q('[data-life-row="tell"] input'), 'Mum visits Jan 10 to 14');
  await settle();
  click(v.btn('Tell'));
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['tell', 'spc_1', 'Mum visits Jan 10 to 14']);
  assert.ok(v.q('[data-life-row="tell"]').textContent.includes('I’ll prepare it and show you in Today'));
  assert.equal(v.q('[data-life-row="tell"] input').value, '');
  v.root.unmount();
});

test('Your data: Export opens the whole-kwant export; Forget asks first, Keep it does nothing, Forget it all deletes', async () => {
  const srv = stubServer({ ...base() }, [{ id: 'src_ics', kind: 'ics', label: 'Google Calendar · …a3f9', enabled: true, last_sync_at: null, last_status: 'ok', last_error: null }]);
  const v = await mount(srv);
  click(v.btn('Export'));
  assert.deepEqual(srv.calls.at(-1), ['export']);
  click(v.btn('Forget'));
  await settle();
  assert.ok(v.q('[data-forget-confirm]').textContent.includes('This can’t be undone.'));
  click(v.btn('Keep it'));
  await settle();
  assert.equal(v.q('[data-forget-confirm]'), null);
  assert.ok(!srv.calls.some((c) => c[0] === 'forget'));
  click(v.btn('Forget'));
  await settle();
  click(v.btn('Forget it all'));
  await settle();
  assert.ok(srv.calls.some((c) => c[0] === 'forget' && c[1] === 'spc_1'));
  assert.ok(v.q('[data-life-row="forget"]').textContent.includes('Done. Everything Life knew here is gone.'), 'Done stays after the screen goes to off');
  assert.equal(srv.sources.length, 0, 'the calendar source is gone too');
  v.root.unmount();
});

test('a bot’s token (403): says only the person can change Life and turns the controls off', async () => {
  const srv = stubServer();
  const v = await mount(srv);
  srv.fail = { status: 403, message: st.ONLY_YOU };
  click(v.sw('Trips'));
  await settle();
  assert.ok(v.q('[role="alert"]').textContent.includes('Only you can change Life'));
  assert.ok(v.qa('[role="switch"]').every((x) => x.disabled), 'every switch is off-limits');
  v.root.unmount();
});

test('loading, then a load error with Try again', async () => {
  const srv = stubServer();
  let release;
  st.lifeSettingsSource.get = () => new Promise((r) => (release = r));
  let v = await mount(srv);
  assert.equal(v.q('[data-life-settings]').dataset.state, 'loading');
  assert.ok(v.text().includes('Loading Life settings…'));
  release(base());
  await settle();
  assert.equal(v.q('[data-life-settings]').dataset.state, 'on');
  v.root.unmount();
  st.lifeSettingsSource.get = async () => {
    throw new st.LifeApiError('life 500', 500);
  };
  v = await mount(srv);
  assert.equal(v.q('[data-life-settings]').dataset.state, 'error');
  assert.ok(v.btn('Try again'));
  v.root.unmount();
});

test('General: the Life card shows the switch and opens the Life tab', async () => {
  const srv = stubServer({ ...base(), on: false });
  document.body.innerHTML = '';
  life.lifeStore._reset();
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  let opened = 0;
  root.render(h(m.LifeSwitchCard, { spaceId: 'spc_1', onOpen: () => opened++ }));
  await settle();
  const sw = el.querySelector('[role="switch"]');
  assert.equal(sw.getAttribute('aria-checked'), 'false');
  click(sw);
  await settle();
  assert.deepEqual(srv.calls.at(-1), ['put', 'spc_1', { on: true }]);
  assert.equal(life.lifeStore.isOn('spc_1'), true);
  click(el.querySelector('[data-life-open]'));
  assert.equal(opened, 1);
  root.unmount();
});

test('Forget: afterwards the switch reads off and the screen re-reads the server (S2 resets the space)', async () => {
  const srv = stubServer({ ...base(), quiet_max: 7, my_birthday: '03-14' });
  const v = await mount(srv);
  assert.equal(v.sw('Life').getAttribute('aria-checked'), 'true');
  click(v.btn('Forget'));
  await settle();
  click(v.btn('Forget it all'));
  await settle();
  assert.equal(v.sw('Life').getAttribute('aria-checked'), 'false');
  assert.equal(v.q('[data-life-settings]').dataset.state, 'off');
  assert.ok(v.q('[data-life-off]'));
  assert.equal(life.lifeStore.isOn('spc_1'), false);
  const i = srv.calls.findIndex((c) => c[0] === 'forget');
  assert.ok(srv.calls.slice(i + 1).some((c) => c[0] === 'get'), 'GET again after forget');
  v.root.unmount();
});

test('Forget with the vault locked (423 vault_locked): nothing goes, the question stays open with the server’s sentence', async () => {
  const srv = stubServer(base(), [{ id: 'src_ics', kind: 'ics', label: 'Google Calendar · …a3f9', enabled: true, last_sync_at: null, last_status: 'ok', last_error: null }]);
  const v = await mount(srv);
  click(v.btn('Forget'));
  await settle();
  srv.fail = { status: 423, reason: 'vault_locked', message: 'Unlock the vault, then try again.' };
  click(v.btn('Forget it all'));
  await settle();
  assert.ok(v.q('[data-forget-confirm]'), 'the confirm panel stays open');
  assert.equal(v.q('[data-forget-locked]').textContent.trim(), 'Unlock the vault, then try again.');
  assert.ok(!v.q('[data-life-row="forget"]').textContent.includes('Done.'));
  assert.equal(v.sw('Life').getAttribute('aria-checked'), 'true');
  assert.equal(life.lifeStore.isOn('spc_1'), true);
  click(v.btn('Keep it'));
  await settle();
  assert.equal(v.q('[data-forget-confirm]'), null);
  v.root.unmount();
});

test('S2 errors: {error, code} becomes the message and reason; 423 is locked; PUT never sends hosted/forward_address', async () => {
  const sent = [];
  const answers = [
    { status: 400, body: { error: 'Nudges a day must be 0 to 10.', code: 'bad_quiet_max' } },
    { status: 423, body: { error: 'Unlock the vault first.', code: 'vault_locked', locked: true } },
    { status: 400, body: { error: 'old', reason: 'public_only' } },
    { status: 200, body: { forgot: { sources: 1 }, on: false } },
  ];
  const prev = g.fetch;
  g.fetch = async (url, init) => {
    sent.push([String(url), init?.method, init?.body ?? null]);
    const a = answers.shift();
    return { ok: a.status < 300, status: a.status, json: async () => a.body, clone() { return this; } };
  };
  try {
    await assert.rejects(realSource.put('spc_1', { quiet_max: 3 }), (e) => e instanceof st.LifeApiError && e.status === 400 && e.reason === 'bad_quiet_max' && e.message === 'Nudges a day must be 0 to 10.');
    await assert.rejects(realSource.forget('spc_1'), (e) => e.locked && e.reason === 'vault_locked' && e.message === 'Unlock the vault first.');
    await assert.rejects(realSource.addSource('spc_1', { kind: 'ics', url: 'https://x.test/a.ics' }), (e) => e.reason === 'public_only');
    assert.deepEqual(await realSource.forget('spc_1'), { on: false });
  } finally {
    g.fetch = prev;
  }
  assert.ok(!/hosted|forward_address/.test(sent[0][2]));
});

test('phone: groups read Looks → Prepares → Quiet → Alone → Data in the DOM too (Tab follows the screen); switches are 48×28', async () => {
  const srv = stubServer();
  const v = await mount(srv, { phone: true });
  assert.deepEqual(v.qa('[data-life-group]').map((g2) => g2.dataset.lifeGroup), ['looks', 'prepares', 'quiet', 'alone', 'data']);
  assert.ok(v.sw('Life').className.includes('h-7 w-12'));
  v.root.unmount();
  const d = await mount(stubServer(), { phone: false });
  assert.deepEqual(d.qa('[data-life-group]').map((g2) => g2.dataset.lifeGroup), ['looks', 'quiet', 'prepares', 'alone', 'data'], 'desktop keeps its two columns');
  d.root.unmount();
});

test('tablet (768–1023 px): one column reads Looks → Prepares → Quiet → Alone → Data, with the desktop’s control sizes', async () => {
  for (const px of [768, 900, 1023]) {
    await resize(px);
    const v = await mount(stubServer(), { phone: false });
    assert.deepEqual(v.qa('[data-life-group]').map((g2) => g2.dataset.lifeGroup), ['looks', 'prepares', 'quiet', 'alone', 'data'], `${px} px`);
    assert.ok(v.sw('Life').className.includes('h-6 w-10'));
    v.root.unmount();
  }
  await resize(1024);
});

test('turning a tablet (900 ↔ 1100 px) keeps typed text, open editors and focus', async () => {
  try {
    await resize(900);
    const v = await mount(stubServer(), { phone: false });
    const tell = v.q('[data-life-row="tell"] input');
    type(tell, 'Mum visits Jan 10 to 14');
    type(v.q('[data-life-row="calendar"] input'), 'webcal://p01-cal');
    click(v.q('[data-birthday-edit]'));
    click(v.q('[data-life-row="quiet-hours"] button'));
    await settle();
    type(v.q('[data-life-row="birthday_mine"] select'), '5');
    const from = v.q('[data-life-row="quiet-hours"] input[type=time]');
    type(from, '21:15');
    await settle();
    const order = () => v.qa('[data-life-group]').map((g2) => g2.dataset.lifeGroup);
    for (const [px, want, held] of [
      [1100, ['looks', 'quiet', 'prepares', 'alone', 'data'], tell],
      [900, ['looks', 'prepares', 'quiet', 'alone', 'data'], from],
    ]) {
      held.focus();
      await resize(px);
      assert.deepEqual(order(), want, `${px} px`);
      assert.equal(v.q('[data-life-row="tell"] input'), tell, 'the same box, not a new one');
      assert.equal(tell.value, 'Mum visits Jan 10 to 14');
      assert.equal(v.q('[data-life-row="calendar"] input').value, 'webcal://p01-cal');
      assert.equal(v.q('[data-life-row="birthday_mine"] select')?.value, '5', 'the birthday editor stays open on May');
      assert.equal(v.q('[data-life-row="quiet-hours"] input[type=time]')?.value, '21:15');
      assert.equal(document.activeElement, held, `${px} px: focus stays where it was`);
    }
    v.root.unmount();
  } finally {
    await resize(1024);
  }
});

test('calendar link: from 1024 px the field has the whole row and the button sits under it; 768–1023 px and phone are unchanged', async () => {
  const parts = async (phone) => {
    const v = await mount(stubServer(), { phone });
    const input = v.q('[data-life-row="calendar"] input');
    const cls = (el) => el.className.split(/\s+/);
    const out = { row: cls(input.parentElement), input: cls(input), button: cls(v.btn('Add calendar')) };
    assert.equal(v.btn('Add calendar').parentElement, input.parentElement);
    v.root.unmount();
    return out;
  };
  const desk = await parts(false);
  assert.ok(desk.row.includes('lg:flex-col'), 'stacked from lg');
  assert.ok(!desk.row.includes('flex-col'), 'side by side below lg');
  assert.ok(desk.input.includes('w-full') && desk.button.includes('lg:w-full'), 'both full width from lg');
  assert.ok(!desk.button.includes('w-full'), 'the button keeps its own width below lg');
  for (const c of [...desk.input, ...desk.button]) assert.ok(!c.includes('min-h-'), `desktop heights: ${c}`);
  const phone = await parts(true);
  assert.ok(phone.row.includes('flex-col') && phone.button.includes('w-full'));
  assert.ok(phone.input.includes('min-h-[44px]') && phone.button.includes('min-h-[44px]'));
});

test('each group is written once', () => {
  const src = readFileSync(new URL('../src/components/life/LifeSettings.tsx', import.meta.url), 'utf8');
  for (const t of ['Where kwant looks', 'What kwant prepares', 'Quiet', 'What kwant may do alone', 'Your data']) assert.equal(src.split(`<Group title="${t}"`).length - 1, 1, t);
  assert.equal(src.split('<YourData ').length - 1, 2, 'Your data: once with Life on, once with it off');
});

test('My birthday’s link sits in the text line: the 44 px target is a hit area, not line height', async () => {
  const v = await mount(stubServer(), { phone: true });
  const link = v.q('[data-birthday-edit]');
  const cls = link.className.split(/\s+/);
  assert.ok(link.hasAttribute('data-compact'), 'the phone 44 px button rule in modern.css leaves it alone');
  assert.ok(!cls.some((c) => /min-h|inline-flex/.test(c)), 'nothing makes the line taller');
  // 16 px of text + 16 above + 12 below (the row's own padding, so the next row stays free) = 44.
  for (const c of ['relative', 'after:absolute', 'after:inset-x-0', 'after:-top-4', 'after:-bottom-3', "after:content-['']"]) assert.ok(cls.includes(c), c);
  v.root.unmount();
});

test('after Forget: the off line no longer says anything is kept, and focus lands on the Done line', async () => {
  const v = await mount(stubServer());
  click(v.btn('Forget'));
  await settle();
  click(v.btn('Forget it all'));
  await settle();
  const offLine = v.q('[data-life-off]').textContent;
  assert.ok(!/kept/i.test(offLine), offLine);
  assert.equal(offLine.trim(), m.LIFE_OFF_LINE_FORGOT);
  assert.ok(v.q('[data-life-row="forget"]').textContent.includes('gone'));
  assert.ok(document.activeElement?.hasAttribute('data-forget-done'), 'focus is on the Done line, not body');
  v.root.unmount();
  const fresh = await mount(stubServer({ ...base(), on: false }));
  assert.ok(fresh.q('[data-life-off]').textContent.includes('What Life already knows is kept.'));
  fresh.root.unmount();
});

test('calendar link: a bad link turns the field ring bad (not hairline); the help sheet keeps focus inside from its title', async () => {
  const v = await mount(stubServer());
  const input = v.q('[data-life-row="calendar"] input');
  assert.ok(input.className.includes('ring-hairline-strong') && !input.className.includes('ring-bad'));
  type(input, 'not a link');
  v.q('[data-life-row="calendar"] form').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.ok(input.className.includes('ring-bad') && !input.className.includes('ring-hairline-strong'));
  click(v.qa('button').find((b) => /Where do I find/.test(b.textContent)));
  await settle();
  const dlg = document.querySelector('[data-calendar-help] [role=dialog]');
  assert.ok(document.activeElement?.hasAttribute('data-sheet-title'));
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
  assert.ok(dlg.contains(document.activeElement), 'Shift+Tab from the title stays in the sheet');
  assert.equal(document.activeElement.textContent.trim(), 'Got it');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
  assert.ok(dlg.contains(document.activeElement));
  assert.equal(document.activeElement.getAttribute('aria-label'), 'Close');
  v.root.unmount();
});

test('General: on a phone the Life card’s switch is the 48×28 phone size, with the large corner radius', async () => {
  stubServer();
  document.body.innerHTML = '';
  life.lifeStore._reset();
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.LifeSwitchCard, { spaceId: 'spc_1', phone: true, onOpen() {} }));
  await settle();
  assert.ok(el.querySelector('[role="switch"]').className.includes('h-7 w-12'));
  assert.ok(el.querySelector('[data-life-switch-card]').className.includes('rounded-[var(--kw-r-lg)]'));
  root.unmount();
});

test('copy and look: no claims Life sends, pays or books by itself; no hard-coded colours; no holo', () => {
  for (const f of ['../src/components/life/LifeSettings.tsx', '../src/components/life/CalendarHelpSheet.tsx', '../src/life/settings.ts']) {
    const src = readFileSync(new URL(f, import.meta.url), 'utf8');
    assert.doesNotMatch(src, /#[0-9a-fA-F]{3,8}\b(?![^'"`]*\})/, `${f}: no hex colours`);
    assert.doesNotMatch(src, /\b(zinc|sky|slate|gray)-\d{2,3}\b/, `${f}: kit tokens, not stock Tailwind shades`);
    assert.doesNotMatch(src, /holo/i, `${f}: no holo in settings`);
    assert.doesNotMatch(src, /kwant (sends|pays|books|buys) /i, `${f}: kwant never sends, pays or books by itself`);
    assert.doesNotMatch(src, /this Mac/, `${f}: works in your own kwant and on Cloud`);
  }
});
