// "Get to know you", the fixes from the walk with every Life change together (QA D1 to D3, design check 6, 7, 10 and
// "One voice"). The answers below are the server's own shapes: about.rs (import), composio key (409 key_refused, 422
// needs_project_key) and the bots grant (#2574).
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/life/onboarding'; export { LifeApiError } from './src/life/settings'; export { seenRow } from './src/components/life/onboarding/botsGrant';`);

/** Answers the next calls with `answers` in order and records what was sent. */
async function withServer(answers, run) {
  const real = globalThis.fetch;
  const sent = [];
  globalThis.fetch = async (url, init = {}) => {
    const [status, body] = answers[Math.min(sent.length, answers.length - 1)];
    sent.push({ url: String(url), method: init.method ?? 'GET', body: init.body });
    return new Response(body === undefined ? null : JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
  };
  try {
    return await run(sent);
  } finally {
    globalThis.fetch = real;
  }
}
const refusal = (status, body, act) => withServer([[status, body]], () => act().then(() => assert.fail('it did not fail'), (e) => e));

test('D1: the contacts file counts what the server says it imported', async () => {
  await withServer([[200, { imported: 4, skipped: 1 }]], async () => {
    assert.equal((await m.onboardingSource.importContacts('sp1', 'BEGIN:VCARD')).imported, 4);
  });
  await withServer([[200, { imported: 0, skipped: 0 }]], async () => {
    assert.equal((await m.onboardingSource.importContacts('sp1', 'BEGIN:VCARD')).imported, 0);
  });
});

test('F7: "Your list is full" comes only from over_cap, never from contacts without a birthday', async () => {
  const sue = { name: 'Soon Sue', birthday: '12-28' };
  const says = (body, next = sue) => withServer([[200, body]], async () => m.contactsSaid(await m.onboardingSource.importContacts('sp1', 'BEGIN:VCARD'), next));
  assert.equal(await says({ imported: 4, skipped: 3, over_cap: 0 }), 'Found 4 birthdays. Next up: Soon Sue, Dec 28.');
  assert.equal(await says({ imported: 4, skipped: 3 }), 'Found 4 birthdays. Next up: Soon Sue, Dec 28.', 'a server without over_cap');
  assert.equal(await says({ imported: 0, skipped: 3, over_cap: 0 }, null), 'No birthdays in that file. Add them one by one above.');
  assert.equal(await says({ imported: 0, skipped: 3 }, null), 'No birthdays in that file. Add them one by one above.');
  assert.equal(await says({ imported: 2, skipped: 7, over_cap: 3 }), 'Found 2 birthdays. Next up: Soon Sue, Dec 28. Your list is full at 200, so I left 3 out.');
  assert.equal(await says({ imported: 0, skipped: 7, over_cap: 3 }), 'Your list is full at 200, so I left 3 out.', 'there were birthdays, so it doesn’t say there were none');
});

test('F8: reading the list again keeps a bots’ sign-in that is still open', () => {
  const wait = { offered: true, on: false, busy: false, waiting: { url: 'https://composio.test/s' }, note: 'Finish signing in to Gmail for your bots.' };
  const off = { offered: true, on: false };
  const on = { offered: true, on: true };
  assert.deepEqual(m.seenRow(wait, off), wait);
  assert.deepEqual(m.seenRow(wait, on), { ...on, busy: false, waiting: null, note: null }, 'finished meanwhile: on');
  assert.equal(m.seenRow(wait, undefined).offered, false, 'the app is gone');
  assert.deepEqual(m.seenRow({ ...wait, waiting: null, busy: true }, off).busy, true, 'a change still being answered stays');
  assert.equal(m.seenRow({ ...wait, waiting: null, note: 'That didn’t save.' }, off).note, 'That didn’t save.');
  assert.deepEqual(m.seenRow(undefined, on), { ...on, busy: false, waiting: null, note: null });
});

test('F9: Next on another device saves nothing the person didn’t change', () => {
  const saved = { quiet_max: 5, quiet_from: '20:00', quiet_to: '09:00' };
  const hours = { from: '20:00', to: '09:00' };
  const shown = { where: 'today', max: 5, ...hours };
  assert.deepEqual(m.nudgePatch(saved, {}, shown), {}, 'Only in Today came from the browser, not from the person');
  assert.deepEqual(m.nudgePatch(saved, { where: true }, shown), { quiet_max: 0 }, 'picked: pings off');
  assert.deepEqual(m.nudgePatch(saved, { max: true }, shown), {}, 'the browser said no after a number was picked');
  assert.deepEqual(m.nudgePatch(saved, { where: true }, { ...shown, where: 'telegram' }), {}, 'the same 5');
  assert.deepEqual(m.nudgePatch(saved, { where: true, max: true }, { ...shown, where: 'telegram', max: 6 }), { quiet_max: 6 });
  assert.deepEqual(m.nudgePatch(saved, { where: true, max: true }, { ...shown, where: 'telegram', max: 0 }), { quiet_max: 0 }, '0 picked there');
  assert.deepEqual(m.nudgePatch({ ...saved, quiet_max: 0 }, { where: true }, { ...shown, where: 'phone', max: 3 }), { quiet_max: 3 }, 'pings on again');
});

test('F13: nothing is picked while nudges are on and this browser can’t ping', () => {
  const kept = (where) => ({ where, max: 5 });
  for (const k of [null, kept('today'), kept('phone')]) assert.deepEqual(m.nudgeChoice(5, k, false), { where: null, max: 5 }, `remembered here: ${k?.where}`);
  assert.deepEqual(m.nudgeChoice(5, kept('telegram'), false), { where: 'telegram', max: 5 });
  assert.deepEqual(m.nudgeChoice(5, null, true), { where: 'phone', max: 5 });
  for (const granted of [true, false]) for (const k of [null, kept('today'), kept('phone'), { where: 'phone', max: 0 }]) assert.equal(m.nudgeChoice(0, k, granted).where, 'today', 'saved 0 is Only in Today');
  const saved = { quiet_max: 5, quiet_from: '20:00', quiet_to: '09:00' };
  const shown = { where: null, max: 6, from: '20:00', to: '09:00' };
  for (const t of [{}, { where: true }, { max: true }]) assert.deepEqual(m.nudgePatch(saved, t, shown), {}, 'nothing picked sends no number');
});

test('F13: the line says why nothing is picked, and the saved number only when it is known', () => {
  const stays = 'If you don’t pick, nothing changes: up to 5 nudges a day, wherever you’ve already set them up.';
  assert.equal(m.nothingPicked('default', 5), `Nudges aren’t on in this browser yet. Pick My phone and it’ll ask if that’s OK. ${stays}`);
  assert.equal(m.nothingPicked('denied', 5), `This browser doesn’t allow notifications. ${stays}`);
  assert.equal(m.nothingPicked('unsupported', 5), `This browser can’t show notifications. ${stays}`);
  assert.equal(m.nothingPicked('denied', 1, true), 'If you don’t pick, nothing changes: up to 1 nudge a day, wherever you’ve already set them up.');
  assert.equal(m.nothingPicked('denied', null), 'This browser doesn’t allow notifications. If you don’t pick, nothing changes.');
  assert.equal(m.nothingPicked('unsupported', null, true), 'If you don’t pick, nothing changes.');
});

test('F13: a refusal of My phone names the pick it kept, or none', () => {
  const site = 'To use My phone, allow them in the browser’s site settings, then pick it again.';
  const home = 'To use My phone, add kwant to your home screen and open it from there.';
  assert.equal(m.phoneRefused('denied', 'today'), `This browser doesn’t allow notifications, so I’ve kept Only in Today. ${site}`);
  assert.equal(m.phoneRefused('denied', 'telegram'), `This browser doesn’t allow notifications, so I’ve kept Telegram. ${site}`);
  assert.equal(m.phoneRefused('denied', null), `This browser doesn’t allow notifications. ${site}`);
  assert.equal(m.phoneRefused('default', 'telegram'), 'My phone isn’t on yet, so I’ve kept Telegram. Tap My phone again when you’re ready, and choose Allow when the browser asks.');
  assert.equal(m.phoneRefused('default', null), 'My phone isn’t on yet. Tap it again when you’re ready, and choose Allow when the browser asks.');
  assert.equal(m.phoneRefused('unsupported', 'today'), `This browser can’t show notifications, so I’ve kept Only in Today. ${home}`);
  assert.equal(m.phoneRefused('unsupported', null), `This browser can’t show notifications. ${home}`);
});

test('F10: settings that couldn’t be read are never overwritten with the defaults on screen', () => {
  const shown = { where: 'today', max: 3, from: '22:00', to: '07:00' };
  assert.deepEqual(m.nudgePatch(null, {}, shown), {});
  assert.deepEqual(m.nudgePatch(null, { where: true }, { ...shown, where: 'telegram' }), {}, 'the 3 is a guess');
  assert.deepEqual(m.nudgePatch(null, { where: true }, shown), { quiet_max: 0 });
  assert.deepEqual(m.nudgePatch(null, { where: true, from: true }, { ...shown, where: 'telegram', from: '21:00' }), { quiet_from: '21:00' }, 'only the time that was changed');
});

test('D2: a key Composio rejects says so, not that Composio is out of reach', async () => {
  const e = await refusal(409, { error: 'key_refused', code: 'key_refused', message: 'Composio said no.' }, () => m.onboardingSource.saveKey('sp1', 'ak_wrong'));
  assert.equal(e.reason, 'key_refused');
  const p = m.keyProblem(e);
  assert.equal(p.s, 'refused');
  assert.match(p.text, /^Composio didn’t accept that key\./);
  assert.doesNotMatch(p.text, /reach/);
});

test('D3: a mistyped key says it doesn’t look like a Composio key; only the bots’ own key says that', async () => {
  const typo = m.keyProblem(await refusal(422, { error: 'needs_project_key', code: 'needs_project_key', message: 'x' }, () => m.onboardingSource.saveKey('sp1', 'hello')));
  assert.equal(typo.s, 'refused');
  assert.match(typo.text, /^That doesn’t look like a Composio key\./);
  assert.doesNotMatch(typo.text, /bots/);
  const bots = m.keyProblem(await refusal(409, { error: 'same_as_bots', code: 'same_as_bots', message: 'x' }, () => m.onboardingSource.saveKey('sp1', 'ak_bots')));
  assert.match(bots.text, /your bots’ project/);
});

test('Composio really out of reach still offers another try', () => {
  assert.equal(m.keyProblem(new TypeError('Failed to fetch')).s, 'down');
  assert.equal(m.keyProblem(new m.LifeApiError('x', 502, 'try_again')).s, 'down');
});

test('Mira 6: "Only in Today" sends no pings, is kept, and gives the number back later', () => {
  const store = new Map();
  const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) } });
  try {
    const today = { where: 'today', max: 5 };
    assert.equal(m.nudgeMax(today), 0, 'the server is told no pings');
    m.keepNudgeChoice('sp1', today);
    assert.equal(m.readNudgeChoice('sp2'), null, 'another space keeps its own choice');
    assert.deepEqual(m.nudgeChoice(0, m.readNudgeChoice('sp1'), true), today, 'it comes back as Only in Today, with a phone allowed too');
    assert.equal(m.nudgeMax({ where: 'phone', max: 5 }), 5, 'picking My phone again brings the 5 back');
    store.set('kwnt.life.nudges.sp1', '{broken');
    assert.equal(m.readNudgeChoice('sp1'), null);
    assert.equal(m.nudgeChoice(0, null, true).where, 'today', 'pings off on the server reads as Only in Today in a new browser');
  } finally {
    if (had) Object.defineProperty(globalThis, 'localStorage', had);
    else delete globalThis.localStorage;
  }
  assert.equal(m.PINGS_OFF, 'Daily nudges are off, and everything is in Today. If something can’t wait, like “Leave now”, I can still ping a phone or Telegram you’ve set up.');
});

test('Mira 7: bots are on only when the server says on', async () => {
  const url = 'https://composio.test/sign-in';
  await withServer([[200, { state: 'on', on: true }], [200, { state: 'waiting', on: false, url }], [200, {}], [204, undefined]], async (sent) => {
    assert.equal((await m.onboardingSource.bots('sp1', 'src_1', true)).on, true);
    assert.deepEqual(await m.onboardingSource.bots('sp1', 'src_1', true, true), { state: 'waiting', on: false, url, message: null });
    assert.equal((await m.onboardingSource.bots('sp1', 'src_1', true)).on, false, 'an empty answer is not a yes');
    assert.equal((await m.onboardingSource.bots('sp1', 'src_1', true)).on, false, 'no answer is not a yes');
    assert.deepEqual(sent.slice(0, 2).map((s) => JSON.parse(s.body)), [{ on: true }, { on: true, done: true }]);
  });
  assert.equal(m.parseBots({ state: 'waiting', url: 'javascript:alert(1)' }).url, null);
});

test('Mira 7: a failure goes back to off with her sentence', async () => {
  const e = await refusal(502, { state: 'failed', on: false, code: 'grant_failed', error: 'x', message: 'x' }, () => m.onboardingSource.bots('sp1', 'src_1', true));
  assert.equal(m.botsFailed(true, e), 'That didn’t save. Your bots can’t use it yet.');
  assert.equal(m.botsFailed(true, new TypeError('Failed to fetch')), 'That didn’t save. Your bots can’t use it yet.');
  assert.equal(m.botsFailed(false, e), 'That didn’t save. Your bots can still use it.');
});

test('Mira 7: the saved grants are read per source, off unless the server says on', async () => {
  await withServer([[200, { sources: [{ id: 'a', bots: { offered: true, on: true } }, { id: 'b', bots: { offered: true } }, { id: 'c', bots: { offered: false, on: false } }, { id: 'd' }, null] }]], async () => {
    assert.deepEqual(await m.onboardingSource.botsSeen('sp1'), { a: { offered: true, on: true }, b: { offered: true, on: false }, c: { offered: false, on: false } });
  });
});

test('Mira 10: the next birthday counts from today and starts over after New Year’s Eve', () => {
  const ana = { name: 'Ana', birthday: '01-05' };
  const max = { name: 'Max', birthday: '06-14' };
  const eva = { name: 'Eva', birthday: '12-24' };
  const none = { name: 'Jo', birthday: null };
  const all = [max, none, ana, eva];
  assert.equal(m.nextBirthday(all, new Date(2026, 11, 22)), eva);
  assert.equal(m.nextBirthday(all, new Date(2026, 11, 24)), eva, 'a birthday today is next');
  assert.equal(m.nextBirthday(all, new Date(2026, 11, 25)), ana, 'after the last one of the year comes January');
  assert.equal(m.nextBirthday(all, new Date(2026, 1, 1)), max);
  assert.equal(m.nextBirthday([none]), null);
});

test('One voice: a tile doesn’t repeat "when you tap Send"; the step’s bubble says it once', () => {
  assert.deepEqual(m.metaParts('reads to learn · sends only when you tap Send · sign-in kept by Composio'), ['Reads to learn', 'Sign-in kept by Composio']);
});
