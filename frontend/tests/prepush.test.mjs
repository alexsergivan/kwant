// 0.8.0 B3 (Iris): the pre-push card (every state P0–P7, retried, the reason form, phone folding),
// the Inbox "Needs you" item, the "Checked with fresh eyes" chip (R1–R3) and the semgrep tile.
// Data is shaped like Juno's card_json (ba2157a5); see src/dev/prepushFixtures.ts.
process.env.TZ = 'UTC';
// 18d: a time from another day says its day ("on Nov 10 at 9:40 AM"). These fixtures are read late on their own
// day, so the copy below stays time only; the clock still ticks. The other-day copy has its own test.
const realNow = Date.now.bind(Date);
const fixtureShift = realNow() - Date.parse('2026-11-09T23:00:00Z');
Date.now = () => realNow() - fixtureShift;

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
  export * from './src/dev/freshEyes';
  export * as fx from './src/dev/prepushFixtures';
  export { parseReview } from './src/dev/types';
  export * as dfx from './src/dev/fixtures';
  export { PrepushCard } from './src/components/dev/PrepushCard';
  export { PrepushNeedsYou, PrepushThread, threadCards, usePrepushCards } from './src/components/dev/PrepushThread';
  export { FreshEyesChip } from './src/components/dev/FreshEyesChip';
  export { DevModeError } from './src/devMode';
  export { ReviewCard, semgrepTile } from './src/components/dev/ReviewCard';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const { fx } = m;
const h = m.createElement;
const html = (C, props) => m.renderToStaticMarkup(h(C, props));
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
const mount = async (C, props) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(C, props));
  await settle();
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return { host, rerender: async (p) => { root.render(h(C, p)); await settle(); } };
};
const text = (el) => el.textContent.replace(/[^\S\u00a0]+/g, ' ').trim();
const button = (host, t) => [...host.querySelectorAll('button')].find((b) => text(b).startsWith(t));
const click = async (el) => {
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
// prepush-bots-fix: the only press left on a held card is the person's quiet override.
const pushAnyway = async (host, reason = 'the key is a revoked test key') => {
  await click(button(host, 'Push anyway…'));
  const area = host.querySelector('[data-override-form] textarea');
  const set = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
  set.call(area, reason);
  area.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  host.querySelector('[data-override-form]').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
};
const type = async (el, value) => {
  const set = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
  set.call(el, value);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};

// ---------------------------------------------------------------------------------------------------
// Parsing and phases

test('every fixture parses and maps to Mira\'s phase', () => {
  const want = {
    PP_CHECKING: 'P1', PP_NO_CHANGE: 'P0', PP_CLEAR: 'P2', PP_BLOCKED: 'P3', PP_NEEDS_YOU: 'P4', PP_MANY: 'P3', PP_SEMGREP_ERROR: 'P2',
    PP_FAILED: 'P7', PP_REVIEW_ERROR: 'P7', PP_FAILED_NEEDS_YOU: 'P4', PP_OVERRIDDEN: 'P6', PP_RETRIED: 'RT',
  };
  for (const [k, phase] of Object.entries(want)) assert.equal(m.phaseOf(card(fx[k])), phase, k);
});

test('the parser refuses cards it cannot show honestly', () => {
  assert.equal(m.parsePrepush(null), null);
  assert.equal(m.parsePrepush({ ...fx.PP_CLEAR, status: 'merged_later' }).status, 'unknown', 'a newer status is kept, read-only (Ada Later 2)');
  assert.equal(m.parsePrepush({ ...fx.PP_CLEAR, status: 7 }), null, 'a status that is not a word is refused');
  assert.equal(m.parsePrepush({ ...fx.PP_CLEAR, branch: '' }), null);
  assert.equal(m.parsePrepush({ ...fx.PP_CLEAR, checks: [...fx.PP_CLEAR.checks, { key: 'osv', state: 'pass', text: 'x' }] }), null, 'an unknown row is never dropped silently');
  assert.equal(m.parsePrepush({ ...fx.PP_CLEAR, checks: [{ key: 'secrets', state: 'queued', text: 'Waiting' }] }), null, 'no queued state in the contract');
  const c = card({ ...fx.PP_BLOCKED, needs_you: true, tries: 1 });
  assert.equal(c.needs_you, true, 'needs_you is the server\'s word');
  assert.equal(card({ ...fx.PP_CLEAR, needs_you: true }).needs_you, false, 'only blocked or failed cards can need you');
  assert.equal(card({ ...fx.PP_CLEAR, diffstat: { files: -1, add: 1, del: 1 } }).diffstat, null);
  assert.equal(card(fx.PP_CLEAR).checks.find((k) => k.key === 'semgrep').required, false, 'semgrep never counts as required');
  assert.equal(card(fx.PP_CLEAR).reviewer.name, 'Iris');
  assert.equal(card(fx.PP_CLEAR).fresh_eyes.checked, true);
  assert.equal(m.parsePrepushList({ cards: [fx.PP_CLEAR, { junk: 1 }, fx.PP_BLOCKED] }).length, 2);
});

test('status chip: plain while checking, ok when clear, rose while the bot fixes, amber only when the person must act', () => {
  const chip = (k) => m.statusChip(card(fx[k]));
  assert.equal(chip('PP_NO_CHANGE'), null);
  assert.deepEqual(chip('PP_CHECKING'), { tone: 'plain', text: 'Checking', led: 'run' });
  assert.deepEqual(chip('PP_CLEAR'), { tone: 'ok', text: 'Clear', led: null });
  assert.deepEqual(chip('PP_BLOCKED'), { tone: 'plain', text: 'Fixing', led: 'run' }, 'prepush-bots-fix: the bot owns it, calm');
  assert.deepEqual(chip('PP_NEEDS_YOU'), { tone: 'warn', text: 'Needs you', led: null });
  assert.deepEqual(chip('PP_FAILED_NEEDS_YOU'), { tone: 'warn', text: 'Needs you', led: null });
  assert.equal(chip('PP_FAILED').tone, 'plain');
  assert.equal(chip('PP_OVERRIDDEN').text, 'Not pushed yet', 'chip-says-pushed-only-when-pushed: let go, but nothing has gone');
  assert.equal(chip('PP_OVERRIDDEN').tone, 'plain');
  for (const k of Object.keys(fx.PP_ALL)) {
    const c = chip(k);
    if (c?.tone === 'warn') assert.equal(m.phaseOf(card(fx[k])), 'P4', `${k}: amber only in P4`);
    if (m.botOwns(card(fx[k]))) assert.notEqual(c?.tone, 'bad', `${k}: never red while the bot owns it`);
  }
});

test('counts come from the server: open findings are its blockers, never a check that could not run', () => {
  assert.equal(m.openCount(card(fx.PP_NEEDS_YOU)), 1);
  assert.equal(m.openCount(card(fx.PP_FAILED)), 0, "kwant couldn't check is not a finding");
  assert.equal(m.openCount(card(fx.PP_REVIEW_ERROR)), 0, "a review that didn't finish is not a finding");
  assert.equal(m.inboxLine(card(fx.PP_NEEDS_YOU), 'Pixel'), "Pixel's push is waiting for you: 1 finding open");
  assert.equal(m.inboxLine(card(fx.PP_FAILED_NEEDS_YOU), 'Pixel'), "Pixel's push is waiting for you: the checks couldn't run");
  assert.equal(m.requiredPassed(card(fx.PP_CLEAR)), 5, 'semgrep not installed is not a passed check');
  assert.equal(m.clearedLine(card(fx.PP_CLEAR)), 'Cleared to push pixel/inbox-empty-state after 5 checks passed · 2:02\u00a0PM');
  assert.equal(m.foldLine(card(fx.PP_NEEDS_YOU)), '4 checks passed · registry · tamper · rules · review');
  assert.equal(m.overriddenLine(card(fx.PP_OVERRIDDEN), 'Pixel'), 'You let this push go at 2:09\u00a0PM with 1 finding open. It covers this commit only.', 'old server, no grant: unchanged');
});

test('a check that could not run never reads as passed', () => {
  for (const k of ['PP_FAILED', 'PP_REVIEW_ERROR', 'PP_FAILED_NEEDS_YOU']) {
    const c = card(fx[k]);
    for (const row of c.checks.filter((r) => r.state === 'error')) {
      assert.equal(m.STATE_LED[row.state], 'off');
      assert.equal(m.STATE_WORD[row.state], 'could not run');
      assert.ok(!m.passedRows(c).includes(row));
    }
  }
  const out = html(m.PrepushCard, { card: card(fx.PP_FAILED), bot: 'Pixel' });
  assert.doesNotMatch(out, /data-state="pass"/);
  assert.equal((out.match(/could not run:/g) || []).length, 8);
});

// ---------------------------------------------------------------------------------------------------
// Rendering, one state at a time

test('P0 nothing to push: one grey status line, no checks', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_NO_CHANGE), bot: 'Pixel' });
  assert.match(out, /data-prepush-phase="P0"/);
  assert.match(out, /role="status"/);
  assert.match(out, /has no new commits\. Nothing was pushed\./);
  assert.doesNotMatch(out, /data-check=/);
});

test('P1 running: every row runs with a static LED, the chip alone is live', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_CHECKING), bot: 'Pixel' });
  assert.match(out, /Before Pixel pushes/);
  assert.equal((out.match(/data-state="running"/g) || []).length, 8);
  assert.equal((out.match(/aria-live="polite"/g) || []).length, 1, 'only the status chip is live');
  assert.match(out, /data-prepush-chip[^>]*aria-live="polite"/);
  assert.match(out, /dv-led dv-led-still/);
  assert.match(out, /The push waits until these finish/);
  assert.doesNotMatch(out, /Push anyway/);
});

test('P2 clear: a card seen live shows Clear, then folds to P2b after about 2 s; history starts folded', async () => {
  const live = await mount(m.PrepushCard, { card: card(fx.PP_CLEAR), bot: 'Pixel', live: true });
  assert.equal(live.host.querySelector('[data-prepush-phase]').dataset.prepushPhase, 'P2');
  assert.match(text(live.host), /All clear\. Pixel can push now\./);
  assert.doesNotMatch(text(live.host), /Pushing now|Pushed /, 'kwant never sees the push itself');
  await new Promise((r) => setTimeout(r, 2100));
  await settle();
  assert.equal(live.host.querySelector('[data-prepush-phase]').dataset.prepushPhase, 'P2b');

  const hist = await mount(m.PrepushCard, { card: card(fx.PP_CLEAR), bot: 'Pixel' });
  assert.equal(hist.host.querySelector('[data-prepush-phase]').dataset.prepushPhase, 'P2b');
  assert.match(text(hist.host), /Cleared to push pixel\/inbox-empty-state after 5 checks passed · 2:02\u00a0PM/);
  await click(button(hist.host, 'Show checks'));
  assert.equal(hist.host.querySelector('[data-prepush-phase]').dataset.prepushPhase, 'P2');
  assert.equal(hist.host.querySelectorAll('[data-check]').length, 8);
});

test('P3 blocked: the bot is fixing it, check N, a quiet Push anyway, no amber, no try again', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_BLOCKED), bot: 'Pixel', onOverride: async () => {} });
  assert.match(out, /data-prepush-chip="true"[^>]*class="kw-chip shrink-0[^"]*"><span aria-hidden="true" data-s="run"[^>]*><\/span>Fixing</, 'a plain chip with a running light');
  assert.match(out, /Pixel is fixing it · check 1</, 'an old card without max_tries says only the number');
  assert.match(out, /Nothing for you to do\./);
  assert.match(out, />Push anyway…</);
  assert.doesNotMatch(out, /amber|warn/);
  assert.doesNotMatch(out, /role="alert"/);
  assert.doesNotMatch(out, /try again|Run the checks again|always|skip this check/i);
});

test('P4 needs you (an old card from before the hand-off rule): amber box, no try again, a quiet Push anyway', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU), bot: 'Pixel', onOverride: async () => {} });
  const box = host.querySelector('[data-needs-you]');
  assert.equal(box.getAttribute('role'), null, 'a card that mounts in P4 does not re-announce (Mira Later 5)');
  assert.match(text(box), /Pixel couldn’t clear 1 finding after 2 checks\. The bots stopped trying, so the push is waiting for you\. It’s also in your Inbox\./);
  const btns = [...box.querySelectorAll('button')].map(text);
  assert.deepEqual(btns, ['Push anyway…']);
  assert.doesNotMatch(box.querySelector('button').className, /warn/, 'never amber: the override is not the ask');
  assert.match(box.querySelector('button').className, /min-h-11/, '44 px on phone');
  assert.equal(box.querySelectorAll('[data-open-finding]').length, 1, 'one line per stuck finding');
  assert.doesNotMatch(text(host), /try again|Run the checks again/i);
});

test('P4 after failed checks: no Run the checks again', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_FAILED_NEEDS_YOU), bot: 'Pixel', onOverride: async () => {} });
  assert.match(out, /Pixel&#x27;s push couldn&#x27;t be checked after 2 checks\.<\/strong> The bots stopped trying/);
  assert.doesNotMatch(out, /Run the checks again|try again/);
});

test('P5 push anyway: required, autofocused, labelled; disabled under 10 characters; Cancel goes back', async () => {
  const sent = [];
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU), bot: 'Pixel', onOverride: async (c, r) => sent.push([c.id, r]) });
  await click(button(host, 'Push anyway…'));
  const form = host.querySelector('[data-override-form]');
  assert.ok(form);
  assert.equal(host.querySelector('[data-prepush-phase]').dataset.prepushPhase, 'P5');
  const area = form.querySelector('textarea');
  assert.equal(document.activeElement, area, 'autofocused');
  assert.ok(area.required);
  assert.match(area.className, /text-body/, 'no iOS zoom');
  assert.equal(form.querySelector(`label[for="${area.id}"]`).textContent, 'Your reason');
  const hint = document.getElementById(area.getAttribute('aria-describedby'));
  assert.match(hint.textContent, /at least 10 characters\. This push only; next time the checks run again\./);
  assert.doesNotMatch(text(form), /pull request/, 'the reason is not copied into the PR yet (contract q10)');
  const go = [...form.querySelectorAll('button')].find((b) => text(b) === 'Push anyway');
  assert.match(go.className, /bg-warn-soft text-warn/); // A2: the soft warn pair (warn text on warnSoft), like every status button
  assert.equal(go.disabled, true);
  await type(area, '   short   ');
  assert.equal(go.disabled, true, '"short" trimmed is under 10');
  await type(area, 'revoked test key');
  assert.equal(go.disabled, false);
  await click(button(form, 'Cancel'));
  assert.equal(host.querySelector('[data-override-form]'), null);
  assert.equal(host.querySelector('[data-prepush-phase]').dataset.prepushPhase, 'P4', 'Cancel returns to P4');
  await click(button(host, 'Push anyway…'));
  await type(host.querySelector('textarea'), 'the key is a revoked test key');
  host.querySelector('[data-override-form]').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.deepEqual(sent, [['pp_needs', 'the key is a revoked test key']]);
});

test('P5 shows the server\'s refusal and keeps the reason', async () => {
  const { host } = await mount(m.PrepushCard, {
    card: card(fx.PP_NEEDS_YOU), bot: 'Pixel', startOverride: true,
    onOverride: async () => { throw new Error('Give a reason of at least 10 characters.'); },
  });
  await type(host.querySelector('textarea'), '0123456789');
  host.querySelector('[data-override-form]').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.match(text(host.querySelector('[data-prepush-error] [role="alert"]')), /at least 10 characters/); // errors-once IR-02: the shared block
  assert.equal(host.querySelector('textarea').value, '0123456789');
});

test('P6 let go anyway: neutral chip that never says pushed, the time and the quoted reason; open findings stay rose; no actions', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_OVERRIDDEN), bot: 'Pixel', onOverride: async () => {} });
  assert.match(out, /class="kw-chip shrink-0[^"]*"[^>]*>Not pushed yet</);
  assert.doesNotMatch(out, /Pushed/);
  assert.match(out, /You let this push go at 2:09\u00a0PM with 1 finding open\./);
  assert.match(out, /<blockquote[^>]*>.*The key is a revoked test key/);
  assert.match(out, /data-check="secrets" data-state="hit"/);
  assert.doesNotMatch(out, /<button[^>]*>Push anyway/);
  assert.doesNotMatch(out, /Ask Pixel/);
});

test('P7 a check could not run: kwant runs it again by itself, nothing to press but the quiet override', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_FAILED), bot: 'Pixel', onOverride: async () => {} });
  assert.match(text(host), /Couldn't check/);
  assert.match(text(host), /A check couldn't run yet\. kwant runs it again by itself\. Nothing for you to do\./);
  assert.ok(!host.innerHTML.includes('amber'));
  assert.deepEqual([...host.querySelectorAll('button')].map(text).filter((t) => !/^Show|^Hide/.test(t)), ['Push anyway…']);
});

// prepush-bots-fix: the review-couldn't-run block has no button. Calm news while kwant re-runs it (P7), red only once
// kwant handed it off (P4). Never a "Run the checks again".
test('review could not run: no button in the block; info while kwant re-runs it, red after the hand-off', async () => {
  for (const [over, tone] of [[{}, 'info'], [{ needs_you: true }, 'bad']]) {
    const { host } = await mount(m.PrepushCard, { card: card({ ...fx.PP_REVIEW_COULDNT_RUN, ...over }), bot: 'Pixel', onOverride: async () => {} });
    const block = host.querySelector('[data-problem="prepush-review-couldnt-run"]');
    assert.equal(block.dataset.tone, tone);
    assert.equal(block.querySelectorAll('button').length, 0, 'no button in the block');
    assert.match(text(block), /Nothing was found in Pixel’s code\./);
    if (tone === 'info') assert.match(text(block), /kwant runs it again by itself/);
    // review_reason is the server's own words; the card adds no retry of its own.
    assert.doesNotMatch(host.innerHTML, /<button[^>]*>[^<]*(Run the checks again|try again)/i);
    assert.ok(button(host, 'Push anyway…'));
  }
});

test('review could not run: a failed Push anyway (not sent, 409, 503) is its own line under the block', async () => {
  const cases = [
    [new m.DevModeError(m.messageNotSent('Pixel'), 0, 'message_not_sent', 'Run the same push again.'), '[data-not-sent]'],
    [new m.DevModeError('This card moved on in the meantime. It shows where it is now.', 409, 'conflict'), '[data-prepush-error]'],
    [new m.DevModeError('Service Unavailable', 503, 'unavailable'), '[data-prepush-error]'],
  ];
  for (const [err, sel] of cases) {
    const { host } = await mount(m.PrepushCard, {
      card: card(fx.PP_REVIEW_COULDNT_RUN), bot: 'Pixel', onSendAgain: async () => {},
      onOverride: async () => { throw err; },
    });
    await pushAnyway(host);
    assert.ok(host.querySelector(sel), `${err.status} keeps ${sel}`);
  }
});

test('retried: one grey line', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_RETRIED), bot: 'Pixel' });
  assert.match(out, /data-prepush-phase="RT"/);
  assert.match(out, /You asked Pixel to fix this and push again\. Its next push of .*pixel\/inbox-empty-state.* is checked from try 1\./);
});

test('read-only cards (no handlers) show no buttons', () => {
  for (const k of ['PP_BLOCKED', 'PP_NEEDS_YOU', 'PP_FAILED']) {
    const out = html(m.PrepushCard, { card: card(fx[k]), bot: 'Pixel' });
    assert.doesNotMatch(out, /<button[^>]*>(Push anyway…|Ask Pixel|Run the checks again)/, k);
    assert.doesNotMatch(out, /try again|Run the checks again/i, `${k}: never asks for a retry`);
  }
});

test('rows: names, tool lines, hidden state words, Show opens the findings behind a hit', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_MANY), bot: 'Pixel' });
  const rows = [...host.querySelectorAll('[data-check]')];
  assert.deepEqual(rows.map((r) => r.dataset.check), ['secrets', 'pkgs', 'tests', 'risk', 'review', 'semgrep']);
  assert.match(text(rows[4]), /Fresh-eyes review.*Iris on claude.*1 finding to fix/);
  assert.match(text(rows[5]), /semgrep · optional/);
  assert.match(text(rows[0]), /^passed:/);
  assert.match(text(rows[2]), /^found a problem:/);
  assert.equal(rows[3].querySelector('button'), null, 'risk has nothing to Show');
  const show = rows[4].querySelector('button');
  assert.equal(show.getAttribute('aria-expanded'), 'false');
  await click(show);
  assert.equal(show.getAttribute('aria-expanded'), 'true');
  assert.match(text(rows[4]), /Sign-in redirect drops the return path/);
  assert.match(text(rows[4]), /frontend\/src\/auth\.ts:42/);
  await click(rows[5].querySelector('button'));
  assert.match(text(rows[5]), /innerHTML set from a variable/, 'finding text is shown as text, never HTML');
});

test('phone: passing rows fold into one, findings always show, not-installed semgrep is hidden', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU), bot: 'Pixel' });
  const fold = host.querySelector('[data-fold]');
  assert.match(fold.className, /sm:hidden/, 'the fold row is phone only');
  assert.match(text(fold), /4 checks passed · registry · tamper · rules · review/);
  const hidden = (k) => /max-sm:hidden/.test(host.querySelector(`[data-check="${k}"]`).className);
  assert.equal(hidden('secrets'), false, 'the finding stays');
  assert.equal(hidden('pkgs'), true);
  assert.equal(hidden('semgrep'), true);
  const t = fold.querySelector('button');
  await click(t);
  assert.equal(t.getAttribute('aria-expanded'), 'true');
  assert.equal(hidden('pkgs'), false);
  assert.equal(hidden('semgrep'), true, 'not installed stays hidden on phone');
  // P1 and P2 never fold
  assert.equal(html(m.PrepushCard, { card: card(fx.PP_CHECKING), bot: 'Pixel' }).includes('data-fold'), false);
});

test('the card never renders HTML from data', () => {
  const evil = { ...fx.PP_BLOCKED, branch: '<img src=x onerror=alert(1)>', blockers: [{ source: 'gitleaks', severity: 'critical', title: '<b>x</b>', file: null, line: null }] };
  const out = html(m.PrepushCard, { card: card(evil), bot: '<i>Pixel</i>' });
  assert.doesNotMatch(out, /<img|<b>x|<i>Pixel/);
});

// ---------------------------------------------------------------------------------------------------
// Thread, Inbox and the event

test('threadCards: this bot only, newest three, oldest first', () => {
  const cards = ['a', 'b', 'c', 'd'].map((id, i) => card({ ...fx.PP_CLEAR, id, created_at: 1000 + i }));
  cards.push(card({ ...fx.PP_CLEAR, id: 'other', kwant_id: 'k_vega', created_at: 5000 }));
  assert.deepEqual(m.threadCards(cards, 'k_pixel').map((c) => c.id), ['b', 'c', 'd']);
});

test('Inbox: one amber item per card that needs you; it resolves when the card moves on', async () => {
  const opened = [];
  // 0.9.7: PP_FAILED_NEEDS_YOU is an older card on the same branch, so only the newest (PP_NEEDS_YOU) shows.
  const cards = [card(fx.PP_NEEDS_YOU), card(fx.PP_BLOCKED), card(fx.PP_CLEAR), card(fx.PP_FAILED_NEEDS_YOU), card({ ...fx.PP_FAILED_NEEDS_YOU, id: 'pp_other', branch: 'pixel/other' })];
  const { host, rerender } = await mount(m.PrepushNeedsYou, { cards, names: { k_pixel: 'Pixel' }, onOpen: (c) => opened.push(c.id) });
  const items = [...host.querySelectorAll('[data-needs-prepush-item]')];
  assert.equal(items.length, 2);
  assert.deepEqual(items.map((i) => i.getAttribute('data-needs-prepush-item')).sort(), ['pp_needs', 'pp_other']);
  assert.match(text(items[0]), /Pixel.*Push waiting.*Pixel's push is waiting for you/);
  await click(items[0]);
  assert.equal(opened.length, 1);
  await rerender({ cards: [card(fx.PP_OVERRIDDEN), card(fx.PP_RETRIED)], names: { k_pixel: 'Pixel' }, onOpen: () => {} });
  assert.equal(host.querySelector('[data-needs-prepush]'), null);
});

test('usePrepushCards: lists once, refetches one card per dev_prepush event, and marks a card that turned clear as live', async () => {
  const calls = [];
  let next = fx.PP_CHECKING;
  const api = {
    list: async (s) => { calls.push(['list', s]); return [card(fx.PP_CHECKING)]; },
    get: async (id) => { calls.push(['get', id]); return card({ ...next, id }); },
  };
  let state;
  const Probe = () => { state = m.usePrepushCards('s_demo', true, api); return null; };
  await mount(Probe, {});
  assert.deepEqual(calls, [['list', 's_demo']]);
  assert.equal(state.cards[0].status, 'checking');
  window.dispatchEvent(new window.CustomEvent(m.PREPUSH_EVENT, { detail: { space_id: 'other', id: 'pp_check' } }));
  await settle();
  assert.equal(calls.length, 1, 'another space is ignored');
  next = fx.PP_CLEAR;
  window.dispatchEvent(new window.CustomEvent(m.PREPUSH_EVENT, { detail: { space_id: 's_demo', id: 'pp_check', status: 'clear' } }));
  await settle();
  assert.deepEqual(calls[1], ['get', 'pp_check']);
  assert.equal(state.cards.length, 1);
  assert.equal(state.cards[0].status, 'clear');
  assert.ok(state.live.has('pp_check'));
});

test('usePrepushCards does nothing with Dev mode off', async () => {
  const calls = [];
  const api = { list: async () => { calls.push('list'); return []; }, get: async () => { calls.push('get'); return null; } };
  const Probe = () => { m.usePrepushCards('s_demo', false, api); return null; };
  await mount(Probe, {});
  window.dispatchEvent(new window.CustomEvent(m.PREPUSH_EVENT, { detail: { space_id: 's_demo', id: 'x' } }));
  await settle();
  assert.deepEqual(calls, []);
});

test('API: override trims the reason; 400 reason_needed and 409 read plainly', async () => {
  const sent = [];
  const realFetch = g.fetch;
  const respond = [];
  g.fetch = async (url, init) => {
    sent.push([String(url), init?.method, init?.body]);
    const [status, body] = respond.shift();
    return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
  };
  try {
    respond.push([200, fx.PP_OVERRIDDEN]);
    const c = await m.prepushApi.override('pp_needs', '  the key is revoked  ');
    assert.equal(c.status, 'overridden');
    assert.equal(sent[0][0], '/api/dev/prepush/pp_needs/override');
    assert.equal(sent[0][1], 'POST');
    assert.deepEqual(JSON.parse(sent[0][2]), { reason: 'the key is revoked' });
    respond.push([400, { error: 'too short', code: 'reason_needed' }]);
    await assert.rejects(m.prepushApi.override('pp_needs', 'short'), /at least 10 characters/);
    respond.push([409, { error: 'only a blocked or failed card can be overridden', code: 'conflict' }]);
    await assert.rejects(m.prepushApi.override('pp_clear', 'the key is revoked'), /moved on/);
    assert.equal(m.prepushApi.retry, undefined, 'prepush-bots-fix: no retry from the page; kwant resumes the bot itself');
    respond.push([200, { cards: [fx.PP_CLEAR] }]);
    assert.equal((await m.prepushApi.list('s demo')).length, 1);
    assert.equal(sent.at(-1)[0], '/api/spaces/s%20demo/dev/prepush');
  } finally {
    g.fetch = realFetch;
  }
});

test('reasonOk: 10 trimmed characters, one push only', () => {
  assert.equal(m.reasonOk('123456789'), false);
  assert.equal(m.reasonOk('  123456789  '), false);
  assert.equal(m.reasonOk('1234567890'), true);
  assert.equal(m.MIN_REASON, 10);
});

// ---------------------------------------------------------------------------------------------------
// Checked with fresh eyes

test('fresh-eyes label: R1, R2 and R3 follow the contract', () => {
  const p = (v) => m.chipState(m.parseFreshEyes(v));
  assert.equal(p(fx.FE_TICKET), 'R1');
  assert.equal(p(fx.FE_SAW_CHAT), 'R2');
  assert.equal(p(fx.FE_FAILED), 'R3', 'a failed review shows no chip, never R2');
  assert.equal(p(null), 'R3');
  assert.equal(p(undefined), 'R3');
  assert.equal(p({ saw: ['diff'] }), 'R3', 'no checked flag');
  assert.deepEqual(m.parseFreshEyes({ checked: true, saw: ['diff', 'tests', 'diff', 'chat'], spec_source: 'odd' }).saw, ['diff'], 'unknown parts dropped');
});

test('popover lines come from saw and spec_source; no test-results line', () => {
  const lines = (v, o = {}) => m.sawLines(m.parseFreshEyes(v), { author: 'Pixel', ...o }).map((l) => `${l.ok ? '+' : '-'} ${l.text}`);
  assert.deepEqual(lines(fx.FE_TICKET, { ref: 'KW-212', diff: { files: 4, add: 86, del: 21 } }), [
    "+ the ticket's brief and done-when lines (KW-212)",
    '+ the diff (4 files, +86 −21)',
    "- Not Pixel's conversation or reasoning",
  ]);
  assert.deepEqual(lines(fx.FE_TASK), ["+ the task's brief", '+ the diff', "- Not Pixel's conversation or reasoning"]);
  assert.deepEqual(lines(fx.FE_PR), ["+ only the PR's title and description, in the author's own words", '+ the diff', "- Not Pixel's conversation or reasoning"]);
  assert.deepEqual(lines(fx.FE_AUDIT_WRITTEN), ["+ the owner's written spec", '+ the result', "- Not Pixel's conversation or reasoning"]);
  for (const v of [fx.FE_TICKET, fx.FE_TASK, fx.FE_PR, fx.FE_AUDIT_WRITTEN]) assert.ok(lines(v).every((l) => !/test/.test(l)));
  assert.equal(m.popoverTitle('Iris'), 'Iris reviewed with fresh eyes. They saw only what a new teammate would get:');
});

test('R1 chip: a real button; opens a labelled dialog; Esc closes it and focus returns', async () => {
  const { host } = await mount(m.FreshEyesChip, { label: m.parseFreshEyes(fx.FE_TICKET), reviewer: 'Iris', author: 'Pixel', specRef: 'KW-212' });
  const chip = host.querySelector('[data-fresh-eyes="R1"]');
  assert.equal(chip.tagName, 'BUTTON');
  assert.equal(chip.type, 'button');
  assert.equal(chip.getAttribute('aria-expanded'), 'false');
  assert.match(chip.className, /kw-chip/);
  assert.doesNotMatch(chip.className, /holo|accent|kw-chip-ok/, 'plain grey, never earned-looking');
  assert.match(chip.className, /focus-visible:ring-sky-400/);
  chip.focus();
  await click(chip);
  const pop = host.querySelector('[role="dialog"]');
  assert.equal(pop.getAttribute('aria-label'), 'How this review was run');
  assert.equal(chip.getAttribute('aria-controls'), pop.id);
  assert.equal(chip.getAttribute('aria-expanded'), 'true');
  assert.match(text(pop), /Iris reviewed with fresh eyes\. They saw only what a new teammate would get:/);
  assert.match(text(pop), /Not Pixel's conversation or reasoning/);
  document.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  assert.equal(host.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement, chip);
});

test('R1 chip closes on a click outside and when focus leaves it', async () => {
  const { host } = await mount(m.FreshEyesChip, { label: m.parseFreshEyes(fx.FE_PR), reviewer: 'Iris', author: 'Pixel' });
  const chip = host.querySelector('button');
  await click(chip);
  assert.ok(host.querySelector('[role="dialog"]'));
  document.body.dispatchEvent(new window.MouseEvent('mousedown', { bubbles: true }));
  await settle();
  assert.equal(host.querySelector('[role="dialog"]'), null);
  await click(chip);
  const out = document.createElement('button');
  document.body.appendChild(out);
  chip.dispatchEvent(new window.FocusEvent('focusout', { bubbles: true, relatedTarget: out }));
  await settle();
  assert.equal(host.querySelector('[role="dialog"]'), null);
});

test('R2 is a grey chip that is not a button; R3 renders nothing', () => {
  const r2 = html(m.FreshEyesChip, { label: m.parseFreshEyes(fx.FE_SAW_CHAT), reviewer: 'Iris', author: 'Pixel' });
  assert.match(r2, /^<span data-fresh-eyes="R2" class="kw-chip">Saw the author&#x27;s chat<\/span>$/);
  assert.equal(html(m.FreshEyesChip, { label: m.parseFreshEyes(fx.FE_FAILED), reviewer: 'Iris', author: 'Pixel' }), '');
  assert.equal(html(m.FreshEyesChip, { label: null, reviewer: 'Iris', author: 'Pixel' }), '');
});

test('review card: the chip sits right after the engine chip; old cards show none', () => {
  const raw = { ...m.dfx.REVIEW_294, fresh_eyes: fx.FE_TICKET };
  const r = m.parseReview(raw);
  assert.equal(r.fresh_eyes.checked, true);
  const out = html(m.ReviewCard, { card: r, now: m.dfx.FIXTURE_NOW });
  const engine = out.search(/(Different|Same) engine/);
  const fresh = out.indexOf('Checked with fresh eyes');
  assert.ok(engine > 0 && fresh > engine, 'after the engine chip');
  assert.equal(m.parseReview(m.dfx.REVIEW_294).fresh_eyes, null);
  assert.doesNotMatch(html(m.ReviewCard, { card: m.parseReview(m.dfx.REVIEW_294), now: m.dfx.FIXTURE_NOW }), /fresh eyes/);
});

test('semgrep tile: the real run, not installed is optional, and no more "in 0.7.x"', () => {
  assert.deepEqual(m.semgrepTile({ state: 'pass', count: 0, reason: null }), { state: 'pass', text: 'No matches' });
  assert.deepEqual(m.semgrepTile({ state: 'hit', count: 2, reason: null }), { state: 'hit', text: '2 matches · see finding' });
  assert.deepEqual(m.semgrepTile({ state: 'not_run', count: 0, reason: "semgrep isn't installed on the server" }), { state: 'later', text: 'Not installed. Optional.' });
  assert.deepEqual(m.semgrepTile({ state: 'not_run', count: 0, reason: 'the repo has no .semgrep.yml of its own' }), { state: 'later', text: 'Not installed. Optional.' });
  assert.deepEqual(m.semgrepTile({ state: 'not_run', count: 0, reason: 'semgrep took longer than 2 minutes' }), { state: 'not_run', text: "Didn't run: semgrep took longer than 2 minutes" });
  assert.equal(m.semgrepTile(null).state, 'later');
  const out = html(m.ReviewCard, { card: m.parseReview(m.dfx.REVIEW_294), now: m.dfx.FIXTURE_NOW });
  assert.doesNotMatch(out, /data-sec="Semgrep"[^]*?in 0\.7\.x/);
  const r = m.parseReview({ ...m.dfx.REVIEW_294, security: { ...m.dfx.REVIEW_294.security, semgrep: { state: 'hit', count: 1 } } });
  assert.deepEqual(r.security.semgrep, { state: 'hit', count: 1, reason: null });
});

// ---------------------------------------------------------------------------------------------
// #458 follow-ups (Ada review-458 Later 1–9, Mira ui-check-458 Later 1–6, Rigel qa-458 1–2)

test('Mira 5: role=alert only on the move into P4, not on mount or after Cancel', async () => {
  const { host, rerender } = await mount(m.PrepushCard, { card: card(fx.PP_BLOCKED), bot: 'Pixel', onOverride: async () => {} });
  await rerender({ card: card(fx.PP_NEEDS_YOU), bot: 'Pixel', onOverride: async () => {} });
  assert.equal(host.querySelector('[data-needs-you]').getAttribute('role'), 'alert');
  await click(button(host, 'Push anyway'));
  await click(button(host, 'Cancel'));
  assert.equal(host.querySelector('[data-needs-you]').getAttribute('role'), null);
});

test('Ada 3: Cancel and Esc put focus back on the Push anyway button that opened the form', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU), bot: 'Pixel', onOverride: async () => {} });
  await click(button(host, 'Push anyway'));
  await click(button(host, 'Cancel'));
  assert.equal(document.activeElement, button(host, 'Push anyway'));
  await click(button(host, 'Push anyway'));
  host.querySelector('textarea').dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  assert.equal(host.querySelector('[data-override-form]'), null);
  assert.equal(document.activeElement, button(host, 'Push anyway'));
});

test('Ada 6: the reason counts characters as the server does, not UTF-16 units', () => {
  assert.equal(m.reasonLength('🙂🙂🙂🙂🙂'), 5);
  assert.equal(m.reasonOk('🙂🙂🙂🙂🙂'), false, '5 emoji are 10 UTF-16 units but 5 characters');
  assert.equal(m.reasonOk('  revoked test key  '), true);
});

test('Ada 2: an unknown status shows as a read-only grey line, never dropped or actionable', async () => {
  const c = card({ ...fx.PP_OVERRIDDEN, status: 'merged_later' });
  assert.equal(m.phaseOf(c), 'UN');
  assert.equal(m.statusChip(c), null);
  assert.equal(m.canOverride(c), false);
  assert.equal(c.needs_you, false);
  assert.equal(m.parsePrepushList({ cards: [{ ...fx.PP_CLEAR, status: 'merged_later' }] }).length, 1);
  const out = html(m.PrepushCard, { card: c, bot: 'Pixel', onOverride: async () => {} });
  assert.match(out, /data-prepush-phase="UN"/);
  assert.match(out, /can&#x27;t show where it is yet/);
  assert.doesNotMatch(out, /<button/);
});

test('Mira 6: P2b renders the branch as code', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_CLEAR), bot: 'Pixel' });
  assert.match(out, /Cleared to push <code class="dv-sha dv-sha-wrap">/);
  assert.equal(m.clearedLine(card(fx.PP_CLEAR)).startsWith('Cleared to push '), true);
});

test('Mira 4: a hit the server does not count as a blocker says "doesn\'t block"; a blocker row does not', () => {
  const raw = {
    ...fx.PP_BLOCKED,
    checks: fx.PP_BLOCKED.checks.map((k) => (k.key === 'risk' ? { ...k, state: 'hit', text: 'Touches auth code' } : k)),
  };
  const c = card(raw);
  assert.equal(m.rowBlocks(c, 'risk'), false, 'risk never blocks on its own (contract §4.3)');
  assert.equal(m.rowBlocks(c, 'semgrep'), false);
  const out = html(m.PrepushCard, { card: c, bot: 'Pixel' });
  const risk = out.match(/<li data-check="risk"[\s\S]*?<\/li>/)[0];
  assert.match(risk, /doesn&#x27;t block/);
  for (const b of c.blockers) {
    const key = { gitleaks: 'secrets', packages: 'pkgs', tamper: 'tests', review: 'review' }[b.source];
    if (!key) continue;
    assert.equal(m.rowBlocks(c, key), true, `${key} holds the push`);
    const row = out.match(new RegExp(`<li data-check="${key}"[\\s\\S]*?</li>`))[0];
    assert.doesNotMatch(row, /doesn&#x27;t block/);
  }
});

test('Ada 5: a slow list never replaces a card an event already refreshed', () => {
  const old = card({ ...fx.PP_BLOCKED, updated_at: 1000 });
  const fresh = card({ ...fx.PP_BLOCKED, status: 'overridden', updated_at: 2000 });
  const other = card({ ...fx.PP_CLEAR, id: 'pp-other', updated_at: 5 });
  const merged = m.mergeList([fresh], [old, other]);
  assert.equal(merged.find((c) => c.id === fresh.id).status, 'overridden');
  assert.equal(merged.length, 2);
  assert.equal(m.mergeList([old], [fresh])[0].status, 'overridden', 'a newer list copy wins');
});

test('Ada 1: a failed list load is tried again on the next event and on window focus', async () => {
  let lists = 0;
  const api = {
    list: async () => {
      lists += 1;
      if (lists === 1) throw new Error('offline');
      return [card(fx.PP_NEEDS_YOU)];
    },
    get: async () => card(fx.PP_NEEDS_YOU),
  };
  let state;
  const Probe = () => {
    state = m.usePrepushCards('space-1', true, api);
    return null;
  };
  await mount(Probe, {});
  assert.equal(lists, 1);
  assert.equal(state.cards.length, 0);
  window.dispatchEvent(new window.Event('focus'));
  await settle();
  assert.equal(lists, 2, 'focus loads the list again after a failure');
  assert.equal(state.cards.length, 1);
  window.dispatchEvent(new window.Event('focus'));
  await settle();
  assert.equal(lists, 2, 'no reload once the list loaded');
});

test('Ada 7: when only the chat message failed, the card says the change applied', async () => {
  const { host } = await mount(m.PrepushCard, {
    card: card(fx.PP_NEEDS_YOU),
    bot: 'Pixel',
    onOverride: async () => {
      throw Object.assign(new Error(m.messageNotSent('Pixel')), { status: 0, code: 'message_not_sent' });
    },
  });
  await click(button(host, 'Push anyway'));
  await type(host.querySelector('textarea'), 'the key is a revoked test key');
  host.querySelector('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.match(text(host.querySelector('[role="alert"]')), /Done, but the message to Pixel didn't send\./);
  assert.equal(m.messageNotSent('Pixel'), "Done, but the message to Pixel didn't send. Tell Pixel in the chat.");
});

test('Mira 1: on desktop the popover sits under its own chip; Mira 2 and 3: chip LED gap, 44 px hit area', async () => {
  const out = html(m.FreshEyesChip, { label: card(fx.PP_CLEAR).fresh_eyes, reviewer: 'Iris', author: 'Pixel' });
  assert.match(out, /data-fresh-eyes="R1"/);
  const src = await import('node:fs').then((fs) => fs.readFileSync(new URL('../src/components/dev/FreshEyesChip.tsx', import.meta.url), 'utf8'));
  assert.doesNotMatch(src, /sm:left-0/);
  assert.match(src, /style=\{\{ left \}\}/);
  const css = await import('node:fs').then((fs) => fs.readFileSync(new URL('../src/styles/modern.css', import.meta.url), 'utf8'));
  assert.match(css, /@media \(max-width: 639px\) \{ \.fe-chip::after \{ inset: -10px -6px; \} \}/);
  assert.match(css, /\.dv-branch\.dv-branch-wrap \.h \{ white-space: normal;/, 'Ada 9: a long branch wraps instead of being cut off');
  const p1 = html(m.PrepushCard, { card: card(fx.PP_CHECKING), bot: 'Pixel' });
  assert.match(p1, /data-prepush-chip[^>]*>.*?class="[^"]*dv-led-still mx-0\.5/);
});

test('Rigel 1: refresh() fetches one card again, so a 409 leaves the card where it really is', async () => {
  let gets = 0;
  const api = { list: async () => [card(fx.PP_NEEDS_YOU)], get: async () => (gets++, card({ ...fx.PP_NEEDS_YOU, status: 'overridden', updated_at: 9e12 })) };
  let state;
  const Probe = () => {
    state = m.usePrepushCards('space-1', true, api);
    return null;
  };
  await mount(Probe, {});
  assert.equal(state.cards[0].status, 'blocked');
  await state.refresh(state.cards[0].id);
  await settle();
  assert.equal(gets, 1);
  assert.equal(state.cards[0].status, 'overridden');
});

test('#475 review 1: a 409 line survives the refetch and goes on the next change', async () => {
  const moved = 'This card moved on in the meantime. It shows where it is now.';
  const props = (c) => ({
    card: card(c),
    bot: 'Pixel',
    onOverride: async () => {
      throw new m.DevModeError(moved, 409, 'conflict');
    },
  });
  const { host, rerender } = await mount(m.PrepushCard, props(fx.PP_NEEDS_YOU));
  await pushAnyway(host);
  assert.equal(text(host.querySelector('[data-prepush-error] .kw-msg-head')), moved);
  await rerender(props({ ...fx.PP_NEEDS_YOU, status: 'overridden', override: fx.PP_OVERRIDDEN.override }));
  assert.equal(text(host.querySelector('[data-prepush-error] .kw-msg-head')), moved, 'still there after the refetch');
  await rerender(props({ ...fx.PP_CHECKING, id: fx.PP_NEEDS_YOU.id }));
  assert.equal(host.querySelector('[data-prepush-error] .kw-msg-head'), null, 'gone on the next change (checking)');
  await rerender(props({ ...fx.PP_CLEAR, id: fx.PP_NEEDS_YOU.id }));
  assert.doesNotMatch(text(host), /moved on in the meantime/);
});

test('#475 review 1: a 409 after the card already moved, and message_not_sent, keep nothing', async () => {
  let r;
  const { host, rerender } = await mount(m.PrepushCard, {
    card: card(fx.PP_NEEDS_YOU),
    bot: 'Pixel',
    onOverride: async () => {
      await r(card({ ...fx.PP_NEEDS_YOU, status: 'overridden', override: fx.PP_OVERRIDDEN.override }));
      throw new m.DevModeError('This card moved on in the meantime. It shows where it is now.', 409, 'conflict');
    },
  });
  r = (c) => rerender({ card: c, bot: 'Pixel', onOverride: async () => {} });
  await pushAnyway(host);
  await settle(); // onOverride's own rerender settles in parallel with click's; wait for the throw too
  assert.match(text(host.querySelector('[data-prepush-error] .kw-msg-head')), /moved on/);
  await r(card({ ...fx.PP_CHECKING, id: fx.PP_NEEDS_YOU.id }));
  assert.equal(host.querySelector('[data-prepush-error] .kw-msg-head'), null);
  const src = await import('node:fs').then((fs) => fs.readFileSync(new URL('../src/components/dev/PrepushCard.tsx', import.meta.url), 'utf8'));
  // errors-once IR-03 changed this: a message_not_sent is kept only when it carries the message, with one "Send again".
  assert.match(src, /e\.code === 'message_not_sent' \? e\.resend : null/, 'message_not_sent is kept only with the message to send again');
});

test('#475 review 2: a Push anyway that applied but whose message failed shows the alert on the pushed-anyway card', async () => {
  let r;
  const { host, rerender } = await mount(m.PrepushCard, {
    card: card(fx.PP_NEEDS_YOU),
    bot: 'Pixel',
    onOverride: async () => {
      await r(card(fx.PP_OVERRIDDEN));
      throw new m.DevModeError(m.messageNotSent('Pixel'), 0, 'message_not_sent');
    },
  });
  r = (c) => rerender({ card: c, bot: 'Pixel', onOverride: async () => {} });
  await pushAnyway(host);
  await settle(); // onOverride's own rerender settles in parallel with the submit's; wait for the throw too
  assert.ok(host.querySelector('[data-prepush-phase="P6"]'), 'the card is the pushed-anyway card');
  const alert = host.querySelector('[data-prepush-phase="P6"] [role="alert"]');
  assert.ok(alert, 'alert on the card');
  assert.equal(text(alert.querySelector('.kw-msg-head')), "Done, but the message to Pixel didn't send. Tell Pixel in the chat.");
  assert.ok(alert.classList.contains('kw-msg--bad'));
  await r(card({ ...fx.PP_CHECKING, id: fx.PP_OVERRIDDEN.id }));
  assert.equal(host.querySelector('[role="alert"]'), null, 'cleared by the next change');
});

test('#475 Mira must-fix 1: the branch on one-line cards wraps; "fixing it" with one blocker', async () => {
  const long = 'pixel/inbox-empty-state-for-new-spaces-with-no-bots';
  for (const c of [fx.PP_NO_CHANGE, fx.PP_RETRIED, { ...fx.PP_CLEAR, status: 'merged_later' }, fx.PP_CLEAR]) {
    const out = html(m.PrepushCard, { card: card({ ...c, branch: long }), bot: 'Pixel' });
    assert.match(out, new RegExp(`<code class="dv-sha dv-sha-wrap">${long}</code>`), c.id);
  }
  const css = await import('node:fs').then((fs) => fs.readFileSync(new URL('../src/styles/modern.css', import.meta.url), 'utf8'));
  assert.match(css, /\.dv-sha\.dv-sha-wrap \{ display: inline; height: auto; white-space: normal; overflow-wrap: anywhere;/);
  const one = card({ ...fx.PP_BLOCKED, blockers: fx.PP_BLOCKED.blockers.slice(0, 1) });
  assert.equal(m.openCount(one), 1);
  assert.match(html(m.PrepushCard, { card: one, bot: 'Pixel' }), /Pixel is fixing it · check 1/);
  const many = card(fx.PP_FIXING);
  assert.equal(m.openCount(many), 2);
  assert.match(html(m.PrepushCard, { card: many, bot: 'Pixel' }), /Pixel is fixing it · check 1 of 5/, 'one wording, whatever the count (brief)');
});

test('19d: Pushed · the time today, with the date on another day (localClock), and plain Pushed with no time', () => {
  const at = Date.UTC(2026, 10, 9, 14, 15);
  const sameDay = new Date(at); sameDay.setHours(23, 0, 0, 0);
  assert.equal(m.pushedLine(at, sameDay.getTime()), `Pushed · ${m.hhmm(at)}`);
  const later = at + 6 * 86_400_000;
  const day = new Date(at).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  assert.equal(m.pushedLine(at, later), `Pushed · ${day}, ${m.hhmm(at)}`);
  assert.equal(m.pushedLine(null, later), 'Pushed');
});

// prepush-last-try F (Oleks, Dec 3): "2 findings to fix" over 4+ untagged items. Show now lists the findings
// that hold the push first, tagged, then the rest under one small heading; in P4 they start open.
test('review Show: findings that hold the push come first and tagged; the rest under one heading', async () => {
  const c = card(fx.PP_NEEDS_YOU_REVIEW);
  const g = m.rowFindingGroups(c, 'review');
  assert.deepEqual(g.holds.map((f) => f.id), ['r11', 'r13'], 'server order kept');
  assert.deepEqual(g.noted.map((f) => f.id), ['r10', 'r12']);
  // Same source, title, file and line matches a blocker; an open critical/high one holds even when absent from it.
  const one = card({ ...fx.PP_NEEDS_YOU_REVIEW, blockers: fx.PP_NEEDS_YOU_REVIEW.blockers.slice(0, 1) });
  assert.deepEqual(m.rowFindingGroups(one, 'review').holds.map((f) => f.id), ['r11', 'r13']);
  const moved = card({ ...fx.PP_NEEDS_YOU_REVIEW, blockers: [{ ...fx.PP_NEEDS_YOU_REVIEW.blockers[0], line: 10 }] });
  assert.equal(m.findingHolds(moved, 'review', { ...g.holds[0], severity: 'medium' }), false, 'another line is another finding');
  assert.equal(m.findingHolds(c, 'review', { ...g.holds[0], severity: 'medium' }), true, 'in blockers holds whatever the severity');
  assert.equal(m.findingHolds(c, 'semgrep', { ...g.holds[0], source: 'semgrep' }), false, 'an open high semgrep finding never holds: semgrep is optional');
  assert.equal(m.findingHolds(c, 'semgrep', { ...g.holds[0], source: 'semgrep', severity: 'low' }), false, 'a low one not in blockers does not');
  assert.equal(m.findingHolds(c, 'risk', g.holds[0]), false, 'risk never holds');
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Quant', onOverride: async () => {} });
  const row = host.querySelector('[data-check="review"]');
  const items = [...row.querySelectorAll('[data-finding]')];
  assert.deepEqual(items.map((li) => li.dataset.finding), ['holds', 'holds', 'noted', 'noted']);
  assert.match(text(items[0]), /^Holds the push: Live config changed before the review ?docs\/deploy-notes\.md:9/);
  assert.match(text(items[1]), /^Holds the push: Two flags now fail closed/);
  for (const li of items.slice(2)) assert.equal(li.querySelector('[data-holds]'), null, 'a noted finding has no tag');
  // Mira (design-check #1572): noted titles at zinc-300, no brighter than the bad (rose) titles that hold the push.
  for (const li of items.slice(2)) assert.ok(li.querySelector('span.text-zinc-300'), 'noted title is zinc-300');
  assert.ok(items[0].querySelector('span.text-bad'));
  const head = row.querySelector('[data-noted-head]');
  assert.equal(text(head), "Also noted, doesn't hold the push");
  assert.ok(head.compareDocumentPosition(items[2]) & window.Node.DOCUMENT_POSITION_FOLLOWING, 'the heading sits above the noted ones');
  assert.equal(row.querySelectorAll('[data-noted-head]').length, 1, 'one heading');
  assert.doesNotMatch(row.innerHTML, /holo/, 'plain chip, never holo');
});

test('review Show: the row count and the tagged list agree', async () => {
  for (const raw of [fx.PP_NEEDS_YOU_REVIEW, fx.PP_MANY]) {
    const c = card(raw);
    const k = c.checks.find((x) => x.key === 'review');
    const n = Number(/^(\d+) findings? to fix/.exec(k.text)[1]);
    assert.equal(m.rowFindingGroups(c, 'review').holds.length, n, `${raw.id}: "${k.text}"`);
    const { host } = await mount(m.PrepushCard, { card: c, bot: 'Pixel' });
    const row = host.querySelector('[data-check="review"]');
    if (row.querySelector('[data-finding]') === null) await click(row.querySelector('button'));
    assert.equal(row.querySelectorAll('[data-holds]').length, n);
  }
  // Only noted findings (a soft row): no tag and no heading, the row already says it doesn't block.
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_MANY), bot: 'Pixel' });
  const tests = host.querySelector('[data-check="tests"]');
  await click(tests.querySelector('button'));
  assert.equal(tests.querySelectorAll('[data-holds]').length, 0);
  assert.equal(tests.querySelector('[data-noted-head]'), null);
  assert.match(text(tests), /A test now skips the empty inbox case/);
});

test('P4: the review findings start open, Hide still works; P3 starts closed and opens on the move to P4', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU_REVIEW), bot: 'Quant', onOverride: async () => {} });
  const show = host.querySelector('[data-check="review"] button');
  assert.equal(show.getAttribute('aria-expanded'), 'true');
  assert.ok(document.getElementById(show.getAttribute('aria-controls')), 'aria-controls names the open list');
  assert.equal(host.querySelectorAll('[data-finding]').length, 4);
  await click(show);
  assert.equal(show.getAttribute('aria-expanded'), 'false');
  assert.equal(text(show), 'Show Fresh-eyes review findings');
  assert.equal(host.querySelectorAll('[data-finding]').length, 0);

  const p3 = { ...fx.PP_NEEDS_YOU_REVIEW, id: 'pp_p3', tries: 1, needs_you: false };
  const { host: h2, rerender } = await mount(m.PrepushCard, { card: card(p3), bot: 'Quant' });
  assert.equal(h2.querySelector('[data-check="review"] button').getAttribute('aria-expanded'), 'false', 'P3: closed');
  await rerender({ card: card({ ...p3, tries: 2, needs_you: true }), bot: 'Quant' });
  assert.equal(h2.querySelector('[data-check="review"] button').getAttribute('aria-expanded'), 'true', 'the move to P4 opens it');
  // A gitleaks blocker holds the push too, so in P4 its row starts open as well.
  const { host: h3 } = await mount(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU), bot: 'Pixel' });
  assert.equal(h3.querySelector('[data-check="secrets"] button').getAttribute('aria-expanded'), 'true');
});

test('P4 footer: no button advice, only that the bots stopped trying', () => {
  const out = html(m.PrepushCard, { card: card(fx.PP_NEEDS_YOU_REVIEW), bot: 'Quant', onOverride: async () => {} });
  assert.match(out, /Quant couldn’t clear 2 findings after 2 checks\./);
  for (const k of ['PP_NEEDS_YOU_REVIEW', 'PP_FAILED_NEEDS_YOU', 'PP_HANDED_OFF']) {
    const f = m.footer(card(fx[k]), 'Quant');
    assert.equal(f, "The bots stopped trying, so the push is waiting for you. It’s also in your Inbox.", k);
    assert.doesNotMatch(f, /try again|Push anyway|override|ask the person/i, k);
  }
});

// prepush-last-try F (Ada, Dec 3): in P4 every row with a finding that holds the push starts open.
const expanded = (host, key) => host.querySelector(`[data-check="${key}"] button`)?.getAttribute('aria-expanded');

test('P4: a gitleaks blocker and a review blocker both start open; a noted-only row stays closed', async () => {
  const c = card(fx.PP_NEEDS_YOU_SECRETS);
  assert.equal(m.phaseOf(c), 'P4');
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Quant', onOverride: async () => {} });
  assert.equal(expanded(host, 'secrets'), 'true', 'secrets holds: open');
  assert.equal(expanded(host, 'review'), 'true', 'review holds: open');
  assert.equal(expanded(host, 'tests'), 'false', 'tests only notes: closed');
  assert.match(text(host.querySelector('[data-check="secrets"]')), /Holds the push: A key-shaped string in a test fixture/);
  assert.equal(host.querySelector('[data-check="tests"] [data-finding]'), null);
  // Hide works on each open row on its own.
  await click(host.querySelector('[data-check="secrets"] button'));
  assert.equal(expanded(host, 'secrets'), 'false');
  assert.equal(expanded(host, 'review'), 'true');
  // The noted-only row still opens on Show, untagged.
  await click(host.querySelector('[data-check="tests"] button'));
  assert.equal(host.querySelectorAll('[data-check="tests"] [data-holds]').length, 0);
});

test('not P4: nothing starts open; the move into P4 opens the holding rows only', async () => {
  const p3 = { ...fx.PP_NEEDS_YOU_SECRETS, id: 'pp_p3s', tries: 1, needs_you: false };
  assert.notEqual(m.phaseOf(card(p3)), 'P4');
  const { host, rerender } = await mount(m.PrepushCard, { card: card(p3), bot: 'Quant' });
  for (const key of ['secrets', 'tests', 'review']) assert.equal(expanded(host, key), 'false', `${key} closed outside P4`);
  assert.equal(host.querySelectorAll('[data-finding]').length, 0);
  for (const raw of [fx.PP_BLOCKED, fx.PP_MANY]) {
    const { host: h } = await mount(m.PrepushCard, { card: card(raw), bot: 'Pixel' });
    assert.equal(h.querySelectorAll('[aria-expanded="true"]').length, 0, `${raw.id}: nothing open`);
  }
  await rerender({ card: card({ ...p3, tries: 2, needs_you: true }), bot: 'Quant' });
  assert.equal(expanded(host, 'secrets'), 'true');
  assert.equal(expanded(host, 'review'), 'true');
  assert.equal(expanded(host, 'tests'), 'false');
});

// prepush-semgrep-never-blocks (Ada, Dec 5; Rigel, prepush-last-try qa.md finding 1). Semgrep is optional: the
// server never lists a semgrep finding in blockers, not even an ERROR (sent as high), so the card stays clear,
// the row says it doesn't block and Show only notes the findings.
test('a semgrep error never holds the push: the card is clear and the row says it doesn\'t block', async () => {
  const c = card(fx.PP_SEMGREP_ERROR);
  assert.equal(c.status, 'clear');
  assert.equal(m.phaseOf(c), 'P2');
  assert.equal(m.rowBlocks(c, 'semgrep'), false);
  assert.equal(m.openCount(c), 0);
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Quant' });
  assert.match(text(host), /Cleared to push pixel\/inbox-empty-state after 5 checks passed/, 'the same clear card as with no semgrep hit');
  await click(button(host, 'Show checks'));
  const row = host.querySelector('[data-check="semgrep"]');
  assert.equal(row.dataset.state, 'hit');
  assert.ok(row.querySelector('[data-soft]'), 'the row is soft');
  assert.match(text(row), /doesn't block/);
});

test('Show lists the semgrep error and the warning as noted, with no "Holds the push" tag', async () => {
  const c = card(fx.PP_SEMGREP_ERROR);
  const g = m.rowFindingGroups(c, 'semgrep');
  assert.deepEqual(g.holds, [], 'not even the error sent as high');
  assert.deepEqual(g.noted.map((f) => f.id), ['s1', 's2']);
  // Even a server that still listed it (an older one) can't make a semgrep finding hold on the card
  const listed = card({ ...fx.PP_SEMGREP_ERROR, blockers: [{ source: 'semgrep', severity: 'high', title: g.noted[0].title, file: g.noted[0].file, line: g.noted[0].line }] });
  assert.equal(m.findingHolds(listed, 'semgrep', g.noted[0]), false);
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Quant' });
  await click(button(host, 'Show checks'));
  const row = host.querySelector('[data-check="semgrep"]');
  await click(row.querySelector('button'));
  assert.deepEqual([...row.querySelectorAll('[data-finding]')].map((li) => li.dataset.finding), ['noted', 'noted']);
  assert.equal(host.querySelectorAll('[data-holds]').length, 0);
});

test('a semgrep low finding not in blockers stays noted and the row keeps "doesn\'t block"', async () => {
  const c = card(fx.PP_MANY);
  assert.equal(m.rowBlocks(c, 'semgrep'), false);
  assert.deepEqual(m.rowFindingGroups(c, 'semgrep').holds, []);
  assert.deepEqual(m.rowFindingGroups(c, 'semgrep').noted.map((f) => f.id), ['s1']);
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Pixel' });
  const row = host.querySelector('[data-check="semgrep"]');
  assert.ok(row.querySelector('[data-soft]'));
  assert.match(text(row), /doesn't block/);
  await click(row.querySelector('button'));
  assert.equal(row.querySelectorAll('[data-holds]').length, 0);
});

test('semgrep is never a required check, even with an error', () => {
  const c = card(fx.PP_SEMGREP_ERROR);
  assert.equal(c.checks.find((k) => k.key === 'semgrep').required, false);
  assert.equal(m.requiredPassed(c), 5);
});

// 0.11 prepush-design-check (Juno): the optional design row, from Hallmark's sloplint on the changed lines.
test('design row: optional, says it never blocks, Show lists the tells with their fix, the card stays clear', async () => {
  const c = card(fx.PP_DESIGN);
  assert.equal(c.status, 'clear');
  const row = c.checks.find((k) => k.key === 'design');
  assert.equal(row.required, false, 'design never counts as required');
  assert.equal(card({ ...fx.PP_DESIGN, checks: fx.PP_DESIGN.checks.map((k) => (k.key === 'design' ? { ...k, required: true } : k)) }).checks.find((k) => k.key === 'design').required, false, 'even when a server says so');
  assert.equal(m.requiredPassed(c), 5, 'the design row is never one of the passed checks');
  assert.equal(m.rowBlocks(c, 'design'), false);
  assert.deepEqual(m.rowFindings(c, 'design').map((f) => [f.source, f.line]), [['design', 14], ['design', 22]]);
  const g = m.rowFindingGroups(c, 'design');
  assert.equal(g.holds.length, 0, 'a design tell never holds the push');
  assert.equal(m.findingHolds(c, 'design', { ...g.noted[0], severity: 'high' }), false, 'not even one sent as high');
  assert.equal(m.CHECK_NAME.design, 'Screen design');
  assert.equal(m.toolLine('design', c), 'Hallmark sloplint · optional');
  assert.equal(m.FOLD_TOOL.design, 'design');
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Pixel' });
  assert.match(text(host), /Cleared to push pixel\/inbox-empty-state after 5 checks passed/, 'a clear card folds as before');
  await click(button(host, 'Show checks'));
  const el = host.querySelector('[data-check="design"]');
  assert.equal(el.dataset.state, 'hit');
  assert.match(text(el), /Screen design.*Hallmark sloplint · optional.*2 AI-design tells to look at · doesn't block/);
  await click(el.querySelector('button'));
  assert.match(text(el), /An eyebrow label over a heading/);
  assert.match(text(el), /Name the properties you animate/);
  assert.match(text(el), /InboxEmpty\.tsx:22/);
  assert.doesNotMatch(text(el), /Holds the push/);
});

test('design row: no screen files or no node is dim and hidden on phone; an old card without it still reads', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_CLEAR), bot: 'Pixel' });
  await click(button(host, 'Show checks'));
  const el = host.querySelector('[data-check="design"]');
  assert.equal(el.dataset.state, 'not_installed');
  assert.match(el.className, /max-sm:hidden/);
  const old = card({ ...fx.PP_CLEAR, checks: fx.PP_CLEAR.checks.filter((k) => k.key !== 'design') });
  assert.ok(old, 'a card from before 0.11 has no design row and still parses');
  assert.equal(old.checks.some((k) => k.key === 'design'), false);
});

// prepush-structure-check (Juno): the optional structure row, from Archify's Code Analysis on the base and head trees.
test('structure row: optional, says it never blocks, Show lists the new cycle with its fix, the card stays clear', async () => {
  const c = card(fx.PP_STRUCTURE);
  assert.equal(c.status, 'clear');
  const row = c.checks.find((k) => k.key === 'structure');
  assert.equal(row.required, false, 'structure never counts as required');
  assert.equal(card({ ...fx.PP_STRUCTURE, checks: fx.PP_STRUCTURE.checks.map((k) => (k.key === 'structure' ? { ...k, required: true } : k)) }).checks.find((k) => k.key === 'structure').required, false, 'even when a server says so');
  assert.equal(m.requiredPassed(c), 5, 'the structure row is never one of the passed checks');
  assert.equal(m.rowBlocks(c, 'structure'), false);
  assert.deepEqual(m.rowFindings(c, 'structure').map((f) => [f.source, f.file]), [['structure', 'frontend/src/inbox/store.ts']]);
  const g = m.rowFindingGroups(c, 'structure');
  assert.equal(g.holds.length, 0, 'a structure finding never holds the push');
  assert.equal(m.findingHolds(c, 'structure', { ...g.noted[0], severity: 'high' }), false, 'not even one sent as high');
  assert.equal(m.CHECK_NAME.structure, 'Code structure');
  assert.equal(m.toolLine('structure', c), 'Archify code analysis · optional');
  assert.equal(m.FOLD_TOOL.structure, 'structure');
  assert.deepEqual(m.rowFindings(c, 'review').map((f) => f.source), ['review'], 'the review row keeps only its own note');
  const { host } = await mount(m.PrepushCard, { card: c, bot: 'Pixel' });
  assert.match(text(host), /Cleared to push pixel\/inbox-empty-state after 5 checks passed/, 'a clear card folds as before');
  await click(button(host, 'Show checks'));
  const el = host.querySelector('[data-check="structure"]');
  assert.equal(el.dataset.state, 'hit');
  assert.match(text(el), /Code structure.*Archify code analysis · optional.*1 new structure problem to look at · doesn't block/);
  await click(el.querySelector('button'));
  assert.match(text(el), /A new import cycle between files/);
  assert.match(text(el), /Move what both sides need into a new file/);
  assert.match(text(el), /store\.ts/);
  assert.doesNotMatch(text(el), /Holds the push/);
});

test('structure row: not run (no node, other languages) is dim and hidden on phone; an old card without it still reads', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(fx.PP_STRUCTURE_NO_NODE), bot: 'Pixel' });
  await click(button(host, 'Show checks'));
  const el = host.querySelector('[data-check="structure"]');
  assert.equal(el.dataset.state, 'not_installed');
  assert.match(el.className, /max-sm:hidden/);
  assert.match(text(el), /Needs Node 22 or newer/);
  assert.equal(m.requiredPassed(card(fx.PP_STRUCTURE_NO_NODE)), 5);
  const old = card({ ...fx.PP_CLEAR, checks: fx.PP_CLEAR.checks.filter((k) => k.key !== 'structure') });
  assert.ok(old, 'a card from before the structure check has no structure row and still parses');
  assert.equal(old.checks.some((k) => k.key === 'structure'), false);
});

// ---------------------------------------------------------------------------------------------------
// prepush-card-says-how-compared: the server's compared_with.note, drawn once when kwant couldn't use the merge base

// The server's own sentences (src/server/dev/prepush.rs:1709 and :1718): the base is quoted in backticks.
const ALL_FILES_NOTE = "`main` isn't in this folder, and the repo has no origin to fetch it from, so every file in the push was checked.";
const TIP_NOTE = 'This push shares no history with `main`, so every file that differs from `main` was checked.';
const noteOf = (out) => {
  const host = document.createElement('div');
  host.innerHTML = out;
  return [...host.querySelectorAll('[data-prepush-compared]')];
};
const withCompared = (raw, cw) => ({ ...raw, card: { ...raw.card, compared_with: cw } });
// Full cards (a clear card seen live, before it folds): the one-line cards have no header to put the note under.
const FULL = [[fx.PP_BLOCKED, {}], [fx.PP_NEEDS_YOU, {}], [fx.PP_CLEAR, { live: true }], [fx.PP_OVERRIDDEN, {}], [fx.PP_FAILED, {}]];

test('compared with: an all_files or base_tip card parses the note and draws it once under the branch line', () => {
  const all = card(withCompared(fx.PP_BLOCKED, { how: 'all_files', note: ALL_FILES_NOTE }));
  assert.equal(all.compared_with?.how, 'all_files');
  assert.equal(all.compared_with?.note, ALL_FILES_NOTE);
  const out = html(m.PrepushCard, { card: all, bot: 'Pixel' });
  const [note, ...more] = noteOf(out);
  assert.equal(more.length, 0, 'the note is said once');
  assert.equal(note.textContent, ALL_FILES_NOTE.replace(/`/g, ''), 'the server\'s words, unchanged');
  assert.deepEqual([...note.querySelectorAll('code')].map((c) => c.textContent), ['main'], 'the quoted base is code, not backticks');
  assert.equal(out.split("isn&#x27;t in this folder").length - 1, 1, 'nowhere else on the card');
  assert.match(out, /<p data-prepush-compared="all_files" class="[^"]*text-meta text-zinc-400[^"]*">/);
  const header = out.slice(out.indexOf('<header'), out.indexOf('</header>'));
  assert.ok(header.indexOf('dv-branch') > 0 && header.indexOf('dv-branch') < header.indexOf('data-prepush-compared'), 'under the branch and diffstat line, inside the header');
  for (const [raw, props] of FULL) {
    const tip = html(m.PrepushCard, { card: card(withCompared(raw, { how: 'base_tip', note: TIP_NOTE })), bot: 'Pixel', ...props });
    const notes = noteOf(tip);
    assert.equal(notes.length, 1, raw.id);
    assert.equal(notes[0].dataset.prepushCompared, 'base_tip', raw.id);
    assert.equal(notes[0].textContent, TIP_NOTE.replace(/`/g, ''), raw.id);
    assert.equal(notes[0].querySelectorAll('code').length, 2, raw.id);
  }
  const odd = noteOf(html(m.PrepushCard, { card: card(withCompared(fx.PP_BLOCKED, { how: 'all_files', note: 'a lone ` stays text, <b>no html</b>' })), bot: 'Pixel' }));
  assert.equal(odd[0].textContent, 'a lone ` stays text, <b>no html</b>');
  assert.equal(odd[0].querySelectorAll('code, b').length, 0);
});

test('compared with: a merge_base card, or one with no compared_with, renders exactly as before', () => {
  for (const [raw, props] of [...FULL, [fx.PP_CLEAR, {}], [fx.PP_CHECKING, {}]]) {
    const before = html(m.PrepushCard, { card: card(raw), bot: 'Pixel', ...props });
    assert.doesNotMatch(before, /data-prepush-compared/);
    for (const cw of [{ how: 'merge_base', note: null }, { how: 'merge_base', note: "Compared with main as the repo's origin has it." }]) {
      assert.equal(html(m.PrepushCard, { card: card(withCompared(raw, cw)), bot: 'Pixel', ...props }), before, `${raw.id} ${cw.note ? 'merge_base + note' : 'merge_base'}`);
    }
  }
});

test('compared with: no how, a non-string note or junk draws nothing and never throws', () => {
  const before = html(m.PrepushCard, { card: card(fx.PP_BLOCKED), bot: 'Pixel' });
  for (const cw of [{ note: ALL_FILES_NOTE }, { how: 'all_files', note: 42 }, { how: 'all_files' }, { how: 7, note: ALL_FILES_NOTE }, { how: 'all_files', note: '   ' }, 'all_files', null, []]) {
    const c = card(withCompared(fx.PP_BLOCKED, cw));
    assert.equal(html(m.PrepushCard, { card: c, bot: 'Pixel' }), before, JSON.stringify(cw));
  }
});

// ---------------------------------------------------------------------------------------------------
// What the review didn't read: one line, plain when code, tests or docs were left out, calm when it was only data

const UNREAD = { files: 61, read: 32, names: ['src/server/Main.server.luau', 'src/shop.luau'], code: 20, tests: 3, docs: 2, data: 4 };
const withUnread = (raw, unread) => ({ ...raw, card: { ...raw.card, unread } });
const unreadLines = (out) => {
  const host = document.createElement('div');
  host.innerHTML = out;
  return [...host.querySelectorAll('[data-prepush-unread]')];
};

test('unread: a full card says once how many files the review read and names the first one it did not', () => {
  for (const [raw, props] of FULL.filter(([raw]) => !card(raw).review_failed)) {
    const lines = unreadLines(html(m.PrepushCard, { card: card(withUnread(raw, UNREAD)), bot: 'Pixel', ...props }));
    assert.equal(lines.length, 1, raw.id);
    assert.equal(lines[0].textContent, 'The review read 32 of 61 files. Not read: src/server/Main.server.luau and 28 more.', raw.id);
    assert.equal(lines[0].querySelector('code').textContent, 'src/server/Main.server.luau');
    assert.equal(lines[0].dataset.prepushUnread, 'code');
  }
  const one = m.unreadNote(card(withUnread(fx.PP_CLEAR, { ...UNREAD, files: 1, read: 0, names: ['src/<b>a</b>`.luau'], code: 1, tests: 0, docs: 0, data: 0 })));
  assert.equal(one.before + one.file + one.after, 'The review read 0 of 1 file. Not read: src/<b>a</b>`.luau.');
  const drawn = unreadLines(html(m.PrepushCard, { card: card(withUnread(fx.PP_CLEAR, { ...UNREAD, names: ['src/<b>a</b>`.luau'] })), bot: 'Pixel', live: true }))[0];
  assert.equal(drawn.querySelectorAll('b').length, 0, 'a file name is text');
});

test('unread: only data left out is a calm line that names no file, and the folded card stays quiet', () => {
  const data = { files: 61, read: 57, names: ['package-lock.json'], code: 0, tests: 0, docs: 0, data: 4 };
  const [line] = unreadLines(html(m.PrepushCard, { card: card(withUnread(fx.PP_CLEAR, data)), bot: 'Pixel', live: true }));
  assert.equal(line.textContent, 'The review read 57 of 61 files. The other 4 are data, lock, picture or generated files.');
  assert.equal(line.dataset.prepushUnread, 'calm');
  assert.equal(m.unreadNote(card(withUnread(fx.PP_CLEAR, { ...data, read: 60, data: 1 }))).before, 'The review read 60 of 61 files. The other one is a data, lock, picture or generated file.');
});

test('unread: a clear card that folded still says it when code was left out, and stays clear', async () => {
  const { host } = await mount(m.PrepushCard, { card: card(withUnread(fx.PP_CLEAR, UNREAD)), bot: 'Pixel' });
  assert.match(text(host), /^Cleared to push .+ passed .+ · the review read 32 of 61 files/);
  const calm = await mount(m.PrepushCard, { card: card(withUnread(fx.PP_CLEAR, { files: 5, read: 4, names: ['a.csv'], code: 0, tests: 0, docs: 0, data: 1 })), bot: 'Pixel' });
  assert.equal(calm.host.querySelector('[data-prepush-unread-short]'), null);
});

test('unread: a folded clear card for a push of one file says "file", not "files"', async () => {
  const one = { files: 1, read: 0, names: ['src/shop.luau'], code: 1, tests: 0, docs: 0, data: 0 };
  const { host } = await mount(m.PrepushCard, { card: card(withUnread(fx.PP_CLEAR, one)), bot: 'Pixel' });
  assert.equal(text(host.querySelector('[data-prepush-unread-short]')).trim(), '· the review read 0 of 1 file');
});

test('unread: the folded "Pushed" line says it too after a retry or Push anyway, and stays quiet for data only', async () => {
  const short = async (raw, unread) => {
    const { host } = await mount(m.PrepushCard, { card: card(withUnread(raw, unread)), bot: 'Pixel' });
    const line = host.querySelector('[data-pushed]');
    assert.ok(line, 'the folded card is the Pushed line');
    return { line: text(line), note: line.querySelector('[data-prepush-unread-short]') };
  };
  const retried = fx.PP_NEXT_PUSHED;
  const anyway = { ...retried, grant: { ...retried.grant, kind: 'override' } };
  for (const [raw, ok] of [[retried, 'your retry'], [anyway, 'your Push anyway']]) {
    const { line } = await short(raw, UNREAD);
    assert.ok(line.endsWith(`${ok} was the OK, so it didn't ask again. The review read 32 of 61 files.`), line);
    const one = await short(raw, { files: 1, read: 0, names: ['src/shop.luau'], code: 1, tests: 0, docs: 0, data: 0 });
    assert.ok(one.line.endsWith(' The review read 0 of 1 file.'), one.line);
    assert.equal((await short(raw, { files: 5, read: 4, names: ['a.csv'], code: 0, tests: 0, docs: 0, data: 1 })).note, null);
  }
});

test('unread: nothing when the review read it all, on an old card with only cut, on junk, or when no review ran', () => {
  for (const [raw, props] of [...FULL, [fx.PP_CLEAR, {}], [fx.PP_CHECKING, {}]]) {
    const before = html(m.PrepushCard, { card: card(raw), bot: 'Pixel', ...props });
    assert.doesNotMatch(before, /data-prepush-unread/);
    assert.equal(html(m.PrepushCard, { card: card({ ...raw, card: { ...raw.card, cut: 'diff cut, 29 files not read' } }), bot: 'Pixel', ...props }), before, `${raw.id} cut only`);
    for (const junk of [null, 'x', [], {}, { ...UNREAD, names: [] }, { ...UNREAD, read: 61 }, { ...UNREAD, read: -1 }, { ...UNREAD, files: '61' }]) {
      assert.equal(html(m.PrepushCard, { card: card(withUnread(raw, junk)), bot: 'Pixel', ...props }), before, `${raw.id} ${JSON.stringify(junk)}`);
    }
  }
  const failed = card({ ...fx.PP_CLEAR, card: { ...fx.PP_CLEAR.card, review_failed: true, unread: UNREAD } });
  assert.equal(m.unreadNote(failed), null);
});
