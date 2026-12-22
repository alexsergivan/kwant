// "Get to know you", the fixes from the walk with every Life change together (QA D1 to D3, design check 6, 7, 10 and
// "One voice"). The answers below are the server's own shapes: about.rs (import), composio key (409 key_refused, 422
// needs_project_key) and the bots grant (#2574).
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/life/onboarding'; export { LifeApiError } from './src/life/settings';`);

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
    assert.deepEqual(await m.onboardingSource.importContacts('sp1', 'BEGIN:VCARD'), { imported: 4, skipped: 1 });
  });
  await withServer([[200, { imported: 0, skipped: 0 }]], async () => {
    assert.deepEqual(await m.onboardingSource.importContacts('sp1', 'BEGIN:VCARD'), { imported: 0, skipped: 0 });
  });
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
  assert.equal(m.PINGS_OFF, 'Pings are off. “Leave now” shows only in Today.');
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
