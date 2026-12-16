// errors-said-once B3 (autonomy/review-runs-elsewhere/brief.md, Oleks Dec 7 11:07 "this situation is very confusing!"):
// Quant's push was held by its pre-push card, and the Needs-you box under it repeated the hold in Quant's own words,
// with the card id, "Override that card in kwant, or fix Builder's engine tools" and "Answer Quant". The card is the one
// place: the box now only points at it ("Quant's push of <branch> is waiting on its checks" + Open the check).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export * from './src/askHere';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { needsYouRows } from './src/chatsTab';
`);
const h = m.React.createElement;
const noop = () => {};

const BRANCH = 'feat/min-roundup-2026-12-07';
const CARD = 'pp_f6d31ab98b194e1da481dee7aef6b2ba';
// Quant's reply, word for word from Oleks's screenshot.
const SAID = `Blocked: the push of ${BRANCH} is held by pre-push card ${CARD} (Builder's review engine failed, same as the Risk failure last time). Override that card in kwant, or fix Builder's engine tools, then say "push" and I'll send 7dcfcda and open the PR.`;
const ask = (over = {}) => ({
  kind: 'stopped', id: 'w1', kwant_id: 'quant', kwant_name: 'Quant', title: SAID, summary: SAID, status: 'open',
  timestamp: '2026-12-07T11:07:00Z', link: { thread_id: null, channel_id: null, direct_kwant_id: 'quant' }, message_id: 'm1', retry: null, ...over,
});
// The fields parseCard always fills. Since #1822 (B1) a blocked card with nothing for the bot to fix is P7,
// so the default blocked card holds one finding the bot can fix: P3, as these tests mean.
const FINDING = { id: 'f1', source: 'semgrep', severity: 'high', title: 'A semgrep finding', file: null, line: null, detail: null, open: true };
const card = (over = {}) => ({ id: CARD, kwant_id: 'quant', branch: BRANCH, status: 'blocked', updated_at: 2, checks: [], blockers: [FINDING], reviewer: null, review_failed: false, ...over });

const strip = (asks) => {
  const html = m.renderToStaticMarkup(h(m.NeedsYouStrip, { asks, onAction: noop, onDismiss: noop, now: Date.parse('2026-12-07T11:10:00Z') }));
  return new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html');
};

test("Oleks's case: the box points at the card and doesn't repeat the hold", () => {
  // With #1822 the card shows this as P7: a check couldn't run (failed). prepush-bots-fix: kwant re-runs it by itself.
  const [a] = m.markHolds([ask()], [card({ status: 'failed' })]);
  assert.deepEqual(a.prepush_hold, { card: CARD, branch: BRANCH, choices: 'fixing' });
  const d = strip([a]);
  const box = d.querySelector('[data-needs-you-strip]');
  const text = box.textContent;
  assert.equal(d.querySelector('[data-strip-line]').textContent, `Quant’s push of ${BRANCH} is waiting on its checks.`);
  assert.match(d.querySelector('[data-strip-kind]').textContent, /^Push on hold/);
  assert.equal(d.querySelector('[data-strip-hint]').textContent, 'Quant is fixing it, and the checks run again by themselves. Nothing to do here.');
  // Nothing of the bot's copy: no card id, no "override", no engine to fix, no "Answer Quant".
  for (const bad of [/pp_/, /override/i, /engine/i, /Answer Quant/, /Waiting for your answer/, /Done, clear it/]) assert.doesNotMatch(text, bad);
  // One button to the card, and an unambiguous clear.
  const act = box.querySelector('[data-strip-action]');
  assert.equal(act.getAttribute('data-strip-action'), 'check');
  assert.equal(act.textContent, 'Open the check');
  assert.equal(act.getAttribute('aria-label'), 'Open the check on Quant’s push');
  const clear = box.querySelector('[data-strip-dismiss]');
  assert.equal(clear.textContent, 'Mark handled');
  assert.equal(clear.getAttribute('aria-label'), 'Mark handled. Hides this, doesn’t answer Quant or push.');
  // The composer isn't "Answer Quant…" for it: the choice is on the card.
  assert.equal(m.isBlockedOnPerson(a), false);
});

test('a failed card (P7, a check that couldn’t run) is a hold too; a clear, pushed or overridden card is not', () => {
  assert.ok(m.prepushHoldFor(ask(), [card({ status: 'failed' })]));
  for (const status of ['clear', 'pushed', 'overridden', 'checking', 'retried', 'superseded']) {
    assert.equal(m.prepushHoldFor(ask(), [card({ status })]), null, status);
  }
});

test('only the same bot’s card, named by id or branch; a bare "pre-push" only when there is one held card', () => {
  assert.equal(m.prepushHoldFor(ask(), [card({ kwant_id: 'lin' })]), null);
  assert.deepEqual(m.prepushHoldFor(ask({ title: `Blocked: ${BRANCH} won't push.`, summary: '' }), [card({ id: 'pp_other' })]), { card: 'pp_other', branch: BRANCH, choices: 'fixing' });
  const bare = ask({ title: 'Blocked: the pre-push check holds my push.', summary: '' });
  assert.ok(m.prepushHoldFor(bare, [card()]));
  assert.equal(m.prepushHoldFor(bare, [card(), card({ id: 'pp_2', branch: 'feat/other' })]), null);
  // An ask about something else keeps its own words and button.
  const other = ask({ title: 'Blocked: what are the shop’s opening hours?', summary: '' });
  assert.equal(m.prepushHoldFor(other, [card()]), null);
  const [kept] = m.markHolds([other], [card()]);
  assert.equal(kept, other);
  assert.equal(m.askAction(kept), 'reply');
});

test('the app marks the strip’s asks from the pre-push cards and opens the card for Open the check', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /const asks = markHolds\(asksHere\(\[\.\.\.awayItems, \.\.\.awayFailed\.filter\(isHandOff\)\], askHere\), devOn \? prepush\.cards : \[\]\);/);
  assert.match(app, /if \(action === 'check'\) \{\s*const card = prepush\.cards\.find\(\(c\) => c\.id === item\.prepush_hold\?\.card\);[\s\S]{0,900}if \(!here\) return openPrepush\(card\);\s*jumpToCard\(card\.id\);\s*if \(keyboard\) here\.focus\(\{ preventScroll: true \}\);/);
  // Mira fix 2: only a keyboard start moves focus, and it goes to the card root (never its buttons).
  assert.match(app, /const keyboard = from instanceof HTMLElement && from\.matches\(':focus-visible'\);/);
  const thread = readFileSync(new URL('../src/components/dev/PrepushThread.tsx', import.meta.url), 'utf8');
  assert.match(thread, /tabIndex=\{-1\}/);
  assert.match(thread, /focus-visible:ring-2/);
  assert.equal((readFileSync(new URL('../src/components/dev/PrepushCard.tsx', import.meta.url), 'utf8').match(/data-prepush-actions/g) ?? []).length, 4); // errors-once IR-01: the couldn't-run block's one action is the shared Message block's own button
  assert.match(app, /stripHoldCard=\{stripHoldCard\}/);
});

test('the sidebar row says "Push on hold", and its tooltip line is the pointer, not the bot’s sentence', () => {
  const rows = m.needsYouRows(m.markHolds([ask()], [card()]), {}, new Set(['quant']), {});
  const row = rows.find((r) => r.kwant_id === 'quant');
  assert.equal(row.line, 'Push on hold');
  assert.equal(m.askLine(row.item), `Quant’s push of ${BRANCH} is waiting on its checks.`);
  assert.equal(m.askKind(row.item, m.askAction(row.item)), 'Push on hold');
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /needs: needsYouRows\(markHolds\(awayItems, devOn \? prepush\.cards : \[\]\), needsYouByKwant,/);
});

// Round 2 (Mira's design check at f664dd7b, Rigel's F1).
test('Rigel F1: a branch counts only as a whole name in a line about a push', () => {
  const main = card({ branch: 'main' });
  // "remains" holds "main", and there is no push in it: the real question stays.
  assert.equal(m.prepushHoldFor(ask({ title: 'Blocked: how much budget remains for the launch?', summary: '' }), [main]), null);
  assert.equal(m.prepushHoldFor(ask({ title: 'Blocked: the main question is the price.', summary: '' }), [main]), null);
  assert.ok(m.prepushHoldFor(ask({ title: 'Blocked: the push of main is held.', summary: '' }), [main]));
  // feat/x is not feat/x-2.
  assert.equal(m.namesBranch('Blocked: the push of feat/x-2 waits.', 'feat/x'), false);
  assert.equal(m.namesBranch('Blocked: the push of feat/x waits.', 'feat/x'), true);
  assert.equal(m.namesBranch(`Blocked: the push of ${BRANCH}.`, BRANCH), true);
  // A card id still matches on its own.
  assert.ok(m.prepushHoldFor(ask({ title: `held by ${CARD}`, summary: '' }), [card()]));
});

test('prepush-bots-fix: the hint never asks the person to try again or push anyway', () => {
  const hint = (c) => {
    const [a] = m.markHolds([ask()], [c]);
    return m.askHint(a, m.askAction(a), 'Quant');
  };
  const FIXING = 'Quant is fixing it, and the checks run again by themselves. Nothing to do here.';
  const STUCK = 'The bots couldn’t clear it. Its check card says what is stuck.';
  assert.equal(hint(card({ status: 'blocked', needs_you: false })), FIXING); // P3
  assert.equal(hint(card({ status: 'failed', needs_you: false })), FIXING); // P7
  assert.equal(hint(card({ status: 'failed', needs_you: true })), STUCK); // P4 failed
  assert.equal(hint(card({ status: 'blocked', needs_you: true })), STUCK); // P4 blocked
  for (const choices of ['fixing', 'stuck', null]) assert.doesNotMatch(m.holdHint(choices, 'Quant'), /try again|push anyway|run the checks/i, String(choices));
  const doc = strip(m.markHolds([ask()], [card({ status: 'blocked', needs_you: false })]));
  assert.doesNotMatch(doc.body.textContent, /run the checks again|try again|push anyway/i);
  // A card the server says the bot owns never reaches the strip: no Needs you while the bot fixes it.
  assert.deepEqual(m.markHolds([ask()], [card({ fixing: true })]), []);
  assert.deepEqual(m.markHolds([ask()], [card({ fixing: true, status: 'failed' })]), []);
  const other = ask({ id: 'w9', kwant_id: 'lin', title: 'Blocked: which colour?', summary: '' });
  assert.deepEqual(m.markHolds([ask(), other], [card({ fixing: true })]), [other]);
  // After the hand-off (fixing false, needs_you) it is back, saying what is stuck.
  const [back] = m.markHolds([ask()], [card({ fixing: false, needs_you: true })]);
  assert.equal(back.prepush_hold.choices, 'stuck');
});

test('Mira fix 1: the strip steps aside while the held card’s buttons are on screen or followed, only for a lone hold', () => {
  const [held] = m.markHolds([ask()], [card()]);
  assert.equal(m.onlyHeldPush([held]), CARD);
  assert.equal(m.onlyHeldPush([held, ask({ id: 'w2', title: 'Blocked: which colour?', summary: '' })]), null);
  assert.equal(m.onlyHeldPush([ask()]), null);
  const base = { strip: true, onlyApproval: false, cardInView: false, followingCard: false, onlyHold: true };
  assert.equal(m.stripStepsAside({ ...base, holdInView: true }), true);
  assert.equal(m.stripStepsAside({ ...base, followingHold: true }), true);
  assert.equal(m.stripStepsAside({ ...base }), false); // scrolled away: the box is back
  assert.equal(m.stripStepsAside({ ...base, onlyHold: false, holdInView: true }), false); // a second ask keeps it
  // The approval rule is unchanged.
  assert.equal(m.stripStepsAside({ strip: true, onlyApproval: true, cardInView: true, followingCard: false }), true);
});
