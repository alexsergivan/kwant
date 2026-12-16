// review-runs-elsewhere B (Iris, Dec 7): Oleks, "also this situation is very confusing!". Quant's push was
// held only because the fresh-eyes reviewer's engine couldn't run, yet the card said "Quant is fixing them.
// … Try 1 of 2." with 0 findings, the review row showed raw cut-off driver text, and a card id reached the
// screen. These tests pin: a card held only by a check that couldn't run is P7 (calm, "Run the checks
// again"), the review row is one plain line, and no "pp_" id or driver text reaches the DOM.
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
  export * as fx from './src/dev/prepushFixtures';
  export { PrepushCard } from './src/components/dev/PrepushCard';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const { fx } = m;
const h = m.createElement;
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
const mount = async (props) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.PrepushCard, props));
  await settle();
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return host;
};
const text = (el) => el.textContent.replace(/[^\S ]+/g, ' ').trim();
const button = (host, t) => [...host.querySelectorAll('button')].find((b) => text(b).startsWith(t));
const click = async (el) => {
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const noop = async () => {};
const props = (c) => ({ card: c, bot: 'Quant', onOverride: noop });

/** Everything a person can see or hear: text, and every attribute except data-* hooks used for scrolling. */
const visible = (host) => {
  const attrs = [...host.querySelectorAll('*')].flatMap((el) => [...el.attributes].filter((a) => !a.name.startsWith('data-')).map((a) => a.value));
  return `${host.textContent}\n${attrs.join('\n')}`;
};
const RAW = /pp_[0-9a-z]|driver failed|Execution failed|kwnt st|grok CLI|no tools/i;
const assertClean = (host, where) => {
  const v = visible(host);
  assert.doesNotMatch(v, RAW, `${where}: no card id or driver text reaches the screen`);
};

// Every way a card can be held with nothing for the bot to fix.
const nothingToFixCards = () => {
  const old = fx.PP_REVIEW_FAILED_OLD;
  return [
    ['old failed review', old],
    ['old failed review, server flag missing', { ...old, card: { ...old.card, review_failed: undefined } }],
    ['kwant couldn\'t check', { ...old, checks: old.checks.map((k) => ({ ...k, state: 'error', text: "Didn't run: the repo's git couldn't be read (exit code 128)" })), blockers: [{ source: 'kwant', severity: 'high', title: "kwant couldn't check this push: the repo's git couldn't be read (exit code 128)" }] }],
    ['blocked, no blockers at all', { ...fx.PP_BLOCKED, id: 'pp_empty', checks: fx.PP_CLEAR.checks, blockers: [] }],
  ];
};

test('B1: a blocked card held only by a check that couldn\'t run is P7, and the card never says "fixing"', async () => {
  for (const [name, raw] of nothingToFixCards()) {
    const c = card(raw);
    assert.equal(m.openCount(c), 0, name);
    assert.equal(m.phaseOf(c), 'P7', name);
    assert.deepEqual(m.statusChip(c), { tone: 'plain', text: "Couldn't check", led: null }, name);
    assert.doesNotMatch(m.footer(c, 'Quant'), /fixing|Try \d of/, name);
    const host = await mount(props(c));
    assert.equal(host.querySelector('[data-prepush-phase]').getAttribute('data-prepush-phase'), 'P7', name);
    assert.doesNotMatch(text(host), /is fixing|Try \d of|\d+ to fix/, `${name}: no "fixing" with 0 findings`);
    // prepush-bots-fix: kwant runs it again by itself; the person gets no retry button.
    assert.ok(!button(host, 'Run the checks again'), `${name}: no Run the checks again`);
    assert.ok(button(host, 'Push anyway'), `${name}: the quiet override stays`);
    assert.ok(!button(host, 'Ask Quant'), `${name}: the bot isn't asked to fix anything`);
    // B4: calm. Nothing amber until the person opens Push anyway.
    assert.doesNotMatch(host.innerHTML, /warn/, `${name}: no amber on a card kwant is handling`);
    assertClean(host, name);
  }
});

test('B1: P3 copy with 0 findings never says "fixing", whatever the phase', () => {
  for (const [name, raw] of nothingToFixCards())
    for (const tries of [1, 2])
      for (const needs_you of [false, true]) {
        const c = card({ ...raw, tries, needs_you });
        const words = [m.footer(c, 'Quant'), m.phaseOf(c) === 'P4' ? m.needsYouLead(c, 'Quant') : '', m.inboxLine(c, 'Quant')].join(' ');
        assert.doesNotMatch(words, /is fixing|Fix what|to fix them/, `${name} tries=${tries} needs_you=${needs_you}`);
      }
});

test('the review row says it couldn\'t run in one plain line; reasons wait behind Show', async () => {
  const old = card(fx.PP_REVIEW_FAILED_OLD);
  assert.equal(m.rowWords(old.checks[4], old).text, "Couldn't run here. Tried Builder.");
  const now = card(fx.PP_REVIEW_COULDNT_RUN);
  assert.equal(m.phaseOf(now), 'P7');
  assert.equal(m.rowWords(now.checks[4], now).text, "Couldn't run here. Tried Iris and Builder.");
  assert.equal(m.footer(now, 'Quant'), "The fresh-eyes review couldn't run yet. There's nothing for Quant to fix. kwant runs it again by itself. Nothing for you to do.");

  // errors-once IR-01 (mockup 01): the row says it once; the reasons live behind the card's one block's Show details.
  const host = await mount(props(now));
  const row = host.querySelector('[data-check="review"]');
  assert.match(text(row), /Couldn't run here\. Tried Iris and Builder\./);
  assert.ok(!row.querySelector('button'), 'the row has no Show of its own');
  const block = host.querySelector('[data-problem="prepush-review-couldnt-run"]');
  // Pixel's shared block: the reasons sit in a native <details>, folded until "Show details" opens it.
  const more = [...block.querySelectorAll('details.kw-msg-more')].find((d) => /Show details/.test(text(d.querySelector('summary'))));
  assert.ok(more, 'Show details in the block');
  assert.equal(more.open, false, 'reasons start hidden');
  assert.deepEqual([...more.querySelectorAll('li')].map(text), ['Iris: its engine was busy past the time limit', "Builder: its engine can't review with tools off"]);
  assertClean(host, 'review row opened');

  // An old card has no short reasons: nothing to show, and certainly not the raw error.
  const hostOld = await mount(props(old));
  assert.ok(!button(hostOld.querySelector('[data-check="review"]'), 'Show'), 'no Show without plain reasons');
  assertClean(hostOld, 'old card');
});

test('a review that ran on another bot: the normal verdict plus a quiet "Reviewed by"', async () => {
  const c = card(fx.PP_REVIEW_ELSEWHERE);
  assert.equal(m.phaseOf(c), 'P2');
  assert.deepEqual(m.rowWords(c.checks[4], c), { text: 'Nothing to fix, 1 note', quiet: "Reviewed by Iris (Builder's engine couldn't)" });
  const host = await mount({ ...props(c), live: true });
  const q = host.querySelector('[data-check="review"] [data-review-quiet]');
  assert.equal(text(q), "· Reviewed by Iris (Builder's engine couldn't)");
  assert.match(q.className, /text-zinc-400/, 'quiet, not a warning');
  assertClean(host, 'ran elsewhere');

  const two = card({ ...fx.PP_REVIEW_ELSEWHERE, card: { ...fx.PP_REVIEW_ELSEWHERE.card, review_tried: [{ name: 'Builder', ran: false }, { name: 'Rex', ran: false }, { name: 'Iris', ran: true }] } });
  assert.equal(m.rowWords(two.checks[4], two).quiet, "Reviewed by Iris (Builder's and Rex's engines couldn't)");
});

test('no-tools-unblocks: a review that ran on another engine is a normal result plus one quiet line, no red box', async () => {
  const c = card(fx.PP_REVIEW_RAN_ON);
  assert.equal(m.phaseOf(c), 'P2');
  assert.equal(m.reviewCouldntRun(c), false);
  assert.deepEqual(m.rowWords(c.checks[4], c), { text: 'Nothing to fix, 1 note', quiet: "Builder's review ran on Codex (its own engine can't turn tools off)" });
  const host = await mount({ ...props(c), live: true });
  const q = host.querySelector('[data-check="review"] [data-review-quiet]');
  assert.equal(text(q), "· Builder's review ran on Codex (its own engine can't turn tools off)");
  assert.match(q.className, /text-zinc-400/, 'quiet, not a warning');
  assert.doesNotMatch(text(host), /couldn.t run/i);
  assertClean(host, 'ran on another engine');

  const held = card({ ...fx.PP_REVIEW_RAN_ON, card: { ...fx.PP_REVIEW_RAN_ON.card, review_ran_on: { engine: 'Claude', held: true, line: "Builder's review ran on Claude with every tool blocked." } } });
  assert.equal(m.rowWords(held.checks[4], held).quiet, "Builder's review ran on Claude with every tool blocked");
  // Driver text never reaches the row
  const raw = card({ ...fx.PP_REVIEW_RAN_ON, card: { ...fx.PP_REVIEW_RAN_ON.card, review_ran_on: { engine: 'Codex', line: 'execution failed: stderr' } } });
  assert.equal(raw.review_ran_on, null);
});

test('B4: while kwant tries another reviewer the card stays calm', async () => {
  const c = card(fx.PP_REVIEW_TRYING);
  assert.equal(m.phaseOf(c), 'P1');
  assert.equal(m.rowWords(c.checks[4], c).quiet, "Builder's engine couldn't, trying Iris");
  const host = await mount(props(c));
  // errors-once mockup 02: one calm amber status says it (no alert, nothing red); the row doesn't say it again.
  assert.doesNotMatch(host.innerHTML, /text-bad|bg-bad/);
  assert.equal(host.querySelectorAll('[role="alert"]').length, 0);
  assert.equal(host.querySelectorAll('[data-problem]').length, 1);
  assert.equal(host.querySelector('[data-problem]').getAttribute('role'), 'status');
  assertClean(host, 'trying');
});

test('a real HIGH finding from a reviewer still holds the push and the bot fixes it (P3)', async () => {
  const c = card(fx.PP_MANY);
  assert.equal(m.phaseOf(c), 'P3');
  assert.equal(m.openCount(c), 1);
  const host = await mount(props(c));
  assert.match(text(host), /Quant is fixing it · check 1/);
  assert.ok(button(host, 'Push anyway'));
});

test('an old failed-review card that reached Needs you: amber, no retry button, only the quiet override', async () => {
  const c = card({ ...fx.PP_REVIEW_FAILED_OLD, tries: 2, needs_you: true });
  assert.equal(m.phaseOf(c), 'P4');
  const host = await mount(props(c));
  assert.ok(!button(host, 'Run the checks again'));
  assert.ok(button(host, 'Push anyway'));
  assert.ok(!button(host, 'Ask Quant'));
  assertClean(host, 'needs you');
});

test('after "Run the checks again" the story says so, never "fixing"', async () => {
  const pressed = card(fx.PP_REVIEW_FAILED_RETRIED);
  const s = m.storyOf(pressed, [pressed], 'Quant', null, fx.PP_T0 + 5 * 60_000);
  assert.equal(s.step, 'fixing');
  assert.equal(s.now, 'Waiting for Quant to push again…');
  assert.match(s.lead, /^You asked for the checks to run again\./);
  // Mira design check FIX 1: the lead says why the checks wait on the bot.
  assert.match(s.lead, /They (run when Quant pushes \S+ again, and once they pass the push goes without asking you|run from try 1 when Quant pushes \S+ again)\.$/);
  assert.doesNotMatch(s.lead, /Quant's next push/);
  assert.equal(m.footer(pressed, 'Quant'), 'You asked for the checks to run again.');
  const next = card({ ...fx.PP_REVIEW_FAILED_OLD, id: 'pp_next' });
  assert.equal(m.afterRetryLine(next, Date.now(), pressed).startsWith('After you asked to run the checks again'), true);
  const host = await mount({ ...props(pressed), story: s });
  assert.doesNotMatch(text(host), /fixing|fix this/);
  assertClean(host, 'retried');
  // A card with a real finding keeps today's words.
  const fix = card({ ...fx.PP_BLOCKED, status: 'retried' });
  assert.match(m.storyOf(fix, [fix], 'Quant', null, fx.PP_T0 + 5 * 60_000).lead, /^You asked Quant to fix this and push again\./);
});

test('plainRowText keeps plain reasons and drops engine output', () => {
  assert.equal(m.plainRowText('Didn\'t run: gitleaks isn\'t installed'), 'Didn\'t run: gitleaks isn\'t installed');
  assert.equal(m.plainRowText("Didn't run: the repo's git couldn't be read (exit code 128)"), "Didn't run: the repo's git couldn't be read.");
  assert.equal(m.plainRowText(`Didn't finish: ${fx.RAW_REVIEW_ERROR}`), "Didn't finish: Builder's engine can't run a card turn with no tools, so it wasn't run.");
  assert.equal(m.plainRowText('Execution failed: claude driver failed'), "Didn't run.");
  assert.equal(m.plainRowText('held by pp_f6d31ab98b194e1da481dee7aef6b2ba'), "Didn't run.");
});

test('prepush-bots-fix: the card has no retry button at all, so no "Starting…" label either', async () => {
  const src = (await import('node:fs')).readFileSync(new URL('../src/components/dev/PrepushCard.tsx', import.meta.url), 'utf8');
  assert.doesNotMatch(src, />\s*Run the checks again|'Run the checks again'|to try again`/);
  assert.doesNotMatch(src, /busy === 'retry'/);
});
