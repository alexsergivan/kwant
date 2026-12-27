process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'CustomEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * from './src/dev/prepush';
  export * from './src/askHere';
  export * as fx from './src/dev/prepushFixtures';
  export { PrepushCard } from './src/components/dev/PrepushCard';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const { fx } = m;
const h = m.createElement;

// prepush-bots-fix (Oleks, Dec 14: "All these blockers have to be fixed by kwant bots automatically!!! Why it says ask
// to try again????"). Spec: /home/maus/shared/ship-software-safely/autonomy/prepush-bots-fix/brief.md, "Card and strip".
// One test per state the card can be in under the new rule, plus old cards from before PR B's fields.
const card = (raw) => {
  const c = m.parsePrepush(raw);
  assert.ok(c, 'fixture parses');
  return c;
};
const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  document.body.replaceChildren();
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = async (c, bot = 'StudioLead') => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.PrepushCard, { card: c, bot, onOverride: async () => {} }));
  await settle();
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return host;
};
const text = (el) => el.textContent.replace(/[^\S ]+/g, ' ').trim();
const pressable = (host) => [...host.querySelectorAll('button')].map(text).filter((t) => !/^Show|^Hide/.test(t));
const RETRY = /try again|Run the checks again|Ask \S+ to/i;

/** What the brief forbids while the bot owns the push. */
const assertBotOwns = (host, where) => {
  assert.doesNotMatch(text(host), RETRY, `${where}: never asks the person for a retry`);
  assert.equal(host.querySelector('[data-needs-you]'), null, `${where}: no Needs you`);
  assert.equal(host.querySelectorAll('[role="alert"]').length, 0, `${where}: nothing red is announced`);
  assert.doesNotMatch(host.innerHTML, /warn/, `${where}: no amber`);
  assert.deepEqual(pressable(host), ['Push anyway…'], `${where}: the quiet override is the only press`);
  const anyway = [...host.querySelectorAll('button')].find((b) => text(b) === 'Push anyway…');
  assert.match(anyway.className, /bg-transparent/, `${where}: quiet, never the ask`);
};

test('fixing, check 1 of 5: the line, the open findings, a plain Fixing chip', async () => {
  const c = card(fx.PP_FIXING);
  assert.equal(c.fixing, true);
  assert.equal(c.try_no, 1);
  assert.equal(c.max_tries, 5);
  assert.equal(m.phaseOf(c), 'P3');
  assert.deepEqual(m.statusChip(c), { tone: 'plain', text: 'Fixing', led: 'run' });
  const host = await mount(c);
  assert.equal(text(host.querySelector('[data-fixing-line]')), 'StudioLead is fixing it · check 1 of 5');
  assert.equal(host.querySelector('[data-prepush-fixing] [role="status"]')?.contains(host.querySelector('[data-fixing-line]')), true, 'a polite status');
  const open = [...host.querySelectorAll('[data-open-finding]')].map(text);
  assert.equal(open.length, 2, 'both findings');
  assert.match(open[0], /@types\/react/);
  assert.match(open[1], /Band DELETE has no auth/);
  assert.match(open[1], /web\/src\/app\/api\/bands\/\[id\]\/route\.ts:14/);
  assert.equal(host.querySelectorAll('[data-answer]').length, 0, 'no answers yet');
  assert.match(text(host), /Nothing for you to do\./);
  assertBotOwns(host, 'check 1');
});

test('fixing, check 2 of 5: an answered finding shows the answer and "Next check reviews it"', async () => {
  const host = await mount(card(fx.PP_FIXING_ANSWERED));
  assert.equal(text(host.querySelector('[data-fixing-line]')), 'StudioLead is fixing it · check 2 of 5');
  const li = [...host.querySelectorAll('[data-open-finding]')].find((l) => /@types\/react/.test(text(l)));
  assert.match(text(li.querySelector('[data-answer]')), /^StudioLead’s answer: @types\/react is the type package for react itself/);
  assert.equal(li.querySelector('[data-verdict]').dataset.verdict, 'waiting');
  assert.match(text(li.querySelector('[data-verdict]')), /Next check reviews it/);
  assertBotOwns(host, 'check 2');
});

test('fixing, check 3 of 5: a cleared answer moves under Answered with its verdict and why', async () => {
  const host = await mount(card(fx.PP_FIXING_CLEARED));
  assert.equal(text(host.querySelector('[data-fixing-line]')), 'StudioLead is fixing it · check 3 of 5');
  assert.equal(host.querySelectorAll('[data-open-finding]').length, 1, 'only the auth finding is open');
  const done = host.querySelector('[data-answered]');
  assert.ok(done, 'an Answered list');
  const v = done.querySelector('[data-verdict="cleared"]');
  assert.match(text(v), /^Cleared/);
  assert.match(text(v), /It is the official react types package\./);
  assert.match(v.innerHTML, /kw-chip-ok/, 'a plain ok chip, not a holo sticker');
  assertBotOwns(host, 'check 3');
});

test('handed off: Needs you, one line per stuck finding with the answer and "Still open", no try-again', async () => {
  const c = card(fx.PP_HANDED_OFF);
  assert.equal(m.phaseOf(c), 'P4');
  assert.equal(c.needs_you, true);
  const host = await mount(c);
  const box = host.querySelector('[data-needs-you]');
  assert.ok(box, 'Needs you after the hand-off');
  assert.match(text(box), /The bots stopped trying, so the push is waiting for you\./);
  assert.match(text(box), /after 4 checks/);
  const stuck = box.querySelector('ul[aria-label="Still stuck"]');
  assert.ok(stuck, 'the stuck list');
  const lines = [...stuck.querySelectorAll('[data-open-finding]')];
  assert.equal(lines.length, 1, 'one line per stuck finding');
  assert.match(text(lines[0]), /Band DELETE has no auth/);
  assert.match(text(lines[0]), /StudioLead’s answer: The route sits behind the admin middleware\./);
  assert.match(text(lines[0]), /Still open/);
  assert.match(text(lines[0]), /The middleware matcher skips \/api\/bands/);
  assert.doesNotMatch(text(host), RETRY);
  assert.deepEqual(pressable(host), ['Push anyway…'], 'no try-again button');
  assert.doesNotMatch([...box.querySelectorAll('button')].map((b) => b.className).join(' '), /warn/, 'Push anyway… is not amber');
  // Mira's design check #1: the amber box holds only what is stuck; the answered list follows it on the card surface.
  assert.equal(box.querySelector('[data-answered]'), null, 'no Answered list inside the amber box');
  assert.equal(box.querySelector('.kw-chip-ok'), null, 'no green chip on the amber tint');
  const after = host.querySelector('[data-answered-after] [data-answered]');
  assert.ok(after, 'Answered comes after the box');
  assert.ok(box.compareDocumentPosition(after) & 4, 'and below it');
  assert.match(text(after), /Cleared/);
});

test('the bot stopped without pushing a fix: Needs you, why, and what to do, the same on card, strip and Inbox', async () => {
  const c = card(fx.PP_STOPPED);
  assert.equal(m.phaseOf(c), 'P4');
  const host = await mount(c);
  const box = host.querySelector('[data-needs-you]');
  assert.ok(box, 'Needs you');
  assert.match(text(box), /^StudioLead stopped without pushing a fix\. The push waits for you: tell StudioLead here to fix it and push again\. It’s also in your Inbox\./);
  assert.equal(box.querySelectorAll('[data-open-finding]').length, 2, 'what is still open');
  assert.equal(host.querySelector('[data-fixing-line]'), null, 'nobody is fixing it');
  assert.doesNotMatch(text(host), /Nothing for you to do|is fixing it|bots stopped trying/);
  assert.deepEqual(pressable(host), ['Push anyway…']);
  assert.equal(m.holdChoices(c), 'stopped');
  assert.equal(m.holdHint('stopped', 'StudioLead'), 'StudioLead stopped without pushing a fix. Its check card says what’s still open.');
  assert.equal(m.inboxLine(c, 'StudioLead'), "StudioLead's push is waiting for you: 2 findings open");
  // A server without the flag, and a card no longer held, keep the words they had
  assert.match(m.footer(card({ ...fx.PP_STOPPED, stopped_without_push: undefined }), 'StudioLead'), /^The bots stopped trying/);
  assert.equal(card({ ...fx.PP_STOPPED, status: 'superseded', needs_you: false }).stopped_without_push, undefined);
});

test('a check kwant re-runs by itself (P7): calm, "Checking again", nothing to press but the quiet override', async () => {
  for (const raw of [fx.PP_RECHECKING, fx.PP_REVIEW_RECHECKING]) {
    const c = card(raw);
    assert.equal(m.phaseOf(c), 'P7', raw.id);
    assert.deepEqual(m.statusChip(c), { tone: 'plain', text: 'Checking again', led: 'run' }, raw.id);
    const host = await mount(c);
    assert.match(text(host), /kwant runs it again by itself/);
    const block = host.querySelector('[data-problem="prepush-review-couldnt-run"]');
    if (block) assert.equal(block.dataset.tone, 'info', `${raw.id}: calm news`);
    assertBotOwns(host, raw.id);
  }
});

test('fixing wins over needs_you: no Needs you, out of the Inbox list and the strip', async () => {
  const c = card(fx.PP_FIXING_SAYS_NEEDS);
  assert.equal(c.needs_you, false, 'a card the bot owns never needs you');
  assert.equal(m.phaseOf(c), 'P3');
  assert.deepEqual(m.needsYou([c]).map((x) => x.id), []);
  assert.deepEqual(m.needsYou([card(fx.PP_HANDED_OFF)]).map((x) => x.id), ['pp_handed'], 'the hand-off is in the Inbox');
  const host = await mount(c);
  assertBotOwns(host, 'fixing + needs_you');
  const ask = { kind: 'stopped', id: 'w1', kwant_id: c.kwant_id, kwant_name: 'StudioLead', title: `Choose push anyway there: ${c.branch}`, summary: '', status: 'open', timestamp: '2026-12-14T21:00:00Z', link: { thread_id: null, channel_id: null, direct_kwant_id: c.kwant_id } };
  assert.deepEqual(m.markHolds([ask], [c]), [], 'the bot’s "choose push anyway" never reaches the strip while it owns the push');
  const [after] = m.markHolds([ask], [card(fx.PP_HANDED_OFF)].map((x) => ({ ...x, kwant_id: c.kwant_id, branch: c.branch })));
  assert.equal(after.prepush_hold.choices, 'stuck');
  assert.doesNotMatch(m.holdHint('stuck', 'StudioLead'), RETRY);
  assert.doesNotMatch(m.holdHint('fixing', 'StudioLead'), /push anyway|try again/i);
});

test('old cards without fixing / try / max_tries / answers still render', async () => {
  for (const k of ['PP_BLOCKED', 'PP_NEEDS_YOU', 'PP_FAILED', 'PP_CLEAR', 'PP_REVIEW_COULDNT_RUN']) {
    const c = card(fx[k]);
    assert.equal(c.fixing, null, k);
    assert.equal(c.max_tries, null, k);
    assert.deepEqual(c.answers, [], k);
    const host = await mount(c);
    assert.ok(host.querySelector('[data-prepush-phase]'), k);
    assert.doesNotMatch(text(host), RETRY, `${k}: no retry on an old card either`);
  }
  const old = await mount(card(fx.PP_BLOCKED));
  assert.equal(text(old.querySelector('[data-fixing-line]')), 'StudioLead is fixing it · check 1', 'no made-up "of N" without the server’s limit');
});

test('answers parse: verdict words, a reviewer given as text or object, junk dropped', () => {
  const c = card({
    ...fx.PP_FIXING,
    answers: [
      { finding: 'A', answer: 'a', verdict: 'accepted', why: 'ok', reviewer: 'Iris' },
      { finding: 'B', answer: 'b', verdict: 'still_open', why: 'no', reviewer: { name: 'Mira' } },
      { finding: 'C', answer: 'c' },
      { answer: 'no finding' },
      'junk',
    ],
  });
  assert.deepEqual(c.answers.map((a) => [a.finding, a.verdict, a.by]), [['A', 'cleared', 'Iris'], ['B', 'open', 'Mira'], ['C', null, null]]);
});

test('the source has no retry the person can press, on the card or the strip', async () => {
  const { readFileSync } = await import('node:fs');
  const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
  const cardSrc = read('src/components/dev/PrepushCard.tsx');
  assert.doesNotMatch(cardSrc, /to try again`|'Run the checks again'|>\s*Run the checks again/);
  assert.doesNotMatch(cardSrc, /onRetry/);
  assert.doesNotMatch(read('src/App.tsx'), /prepushRetry|retryMessage/);
  assert.doesNotMatch(read('src/askHere.ts'), /ask \$\{[^}]+\} to try again|run the checks again, or push anyway/);
});

test('an older server reason that ends "then run the checks again" loses that clause, keeps the sign-in', () => {
  assert.equal(
    m.noRerunAsk('Nothing here could run the review with tools off. Sign in to Claude or Codex in Settings › This space › Apps & accounts, then run the checks again.'),
    'Nothing here could run the review with tools off. Sign in to Claude or Codex in Settings › This space › Apps & accounts.',
  );
  assert.equal(m.noRerunAsk('Builder is busy.'), 'Builder is busy.');
  assert.equal(m.noRerunAsk(null), null);
});

test("PR B's real shape (Kit's impl.md): answers as {title, answer, verdict} with not_answerable, try and max_tries at the top", async () => {
  const c = card({
    ...fx.PP_FIXING,
    card: { ...fx.PP_FIXING.card, answers: undefined },
    answers: [
      { title: 'Band DELETE has no auth', answer: 'Behind the admin middleware.', verdict: 'still_open' },
      { title: 'A key-shaped string', answer: 'It is a test key.', verdict: 'not_answerable' },
      { title: 'New npm package `@types/react` is one letter off the popular preact', answer: 'Types for react.', verdict: 'cleared' },
    ],
    try: 2, tries: 2, max_tries: 5, fixing: true,
  });
  assert.deepEqual(c.answers.map((a) => a.verdict), ['open', 'fix_only', 'cleared']);
  assert.equal(m.checkOf(c), 'check 2 of 5');
  assert.deepEqual(m.verdictWords(c.answers[1]), { tone: 'bad', text: 'Only a fix clears this' });
  const host = await mount(c);
  const auth = [...host.querySelectorAll('[data-open-finding]')].find((l) => /Band DELETE/.test(text(l)));
  assert.equal(auth.querySelector('[data-verdict]').dataset.verdict, 'open');
  assertBotOwns(host, 'PR B shape');
});

test("PR B a848c93e7: each answer carries why and reviewer; the card names the reviewer once", async () => {
  const c = card({
    ...fx.PP_FIXING,
    card: { ...fx.PP_FIXING.card, answers: undefined },
    answers: [
      { title: 'Band DELETE has no auth', answer: 'Behind the admin middleware.', verdict: 'still_open', why: 'Rex did raise it again.', reviewer: 'Rex' },
      { title: 'A key-shaped string', answer: 'It is a test key.', verdict: 'not_answerable', why: 'A possible secret can only be fixed, not answered.' },
    ],
    try: 3, max_tries: 5, fixing: true,
  });
  assert.equal(c.answers[0].by, 'Rex');
  assert.equal(c.answers[1].by, null);
  assert.equal(m.whyLine(c.answers[0]), 'Rex did raise it again.');
  assert.equal(m.whyLine({ ...c.answers[0], why: 'Still unauthenticated.' }), 'Rex: Still unauthenticated.');
  assert.equal(m.whyLine(c.answers[1]), 'A possible secret can only be fixed, not answered.');
  const host = await mount(c);
  const t = text(host);
  assert.match(t, /Rex did raise it again\./);
  assert.doesNotMatch(t, /Rex: Rex/);
  assertBotOwns(host, 'PR B why/reviewer');
});

// prepush-no-history (Oleks, Dec 17: "It says ... kwant runs it again by itself ... but seems like nothing happens"):
// a push kwant couldn't check at all is never re-run on its own, so its card never says it is.
test('a push kwant couldn\'t check never promises a re-run', async () => {
  // The new server: needs_you, so it is the hand-off (P4), not "Checking again"
  const handed = card({ ...fx.PP_FAILED, id: 'pp_nohist', couldnt_check: true, needs_you: true, fixing: false });
  assert.equal(handed.couldnt_check, true);
  assert.equal(m.phaseOf(handed), 'P4');
  const p4 = m.footer(handed, 'StudioLead');
  assert.doesNotMatch(p4, /runs it again by itself|stopped trying/);
  // M1 (Mira's copy.md): it says who starts the re-check, and never "push it anyway" (the button is beside it)
  assert.equal(p4, 'kwant couldn’t check this push, and nothing checks it again on its own. There’s nothing for StudioLead to fix; the lines above say what held it. Ask StudioLead to run the same push again (10 minutes or more after this card) and kwant checks it again.');
  assert.doesNotMatch(p4, /push it anyway|override/i);
  // Checks that ran past their time limit are never checked again, so that card doesn't offer the re-check
  const slow = card({ ...fx.PP_FAILED, id: 'pp_nohist_slow', couldnt_check: true, needs_you: true, fixing: false, card: { ...fx.PP_FAILED.card, timed_out: true } });
  assert.equal(slow.timed_out, true);
  assert.equal(m.footer(slow, 'StudioLead'), 'The checks ran past their time limit, so kwant couldn’t check this push, and it won’t check this commit again. There’s nothing for StudioLead to fix.');
  assert.equal(handed.timed_out, false);
  // M2: a P7 card with the mark (no server makes one) says the same words as P4
  const old = card({ ...fx.PP_RECHECKING, id: 'pp_nohist_old', couldnt_check: true });
  assert.equal(m.phaseOf(old), 'P7');
  const f = m.footer(old, 'StudioLead');
  assert.doesNotMatch(f, /runs it again by itself/);
  assert.equal(f, p4);
  // Without the mark nothing changes
  assert.equal(card(fx.PP_RECHECKING).couldnt_check, false);
});
