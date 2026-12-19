// Work transparency slice 1 (Iris; work-transparency/design.md sections 2, 3 and 5): the path in the Work tab
// (fold, Now with live lines, Next), the strip's second line with See plan, and the reply's "N steps planned" line.
// Plan items are untrusted model text: drawn as plain text, never as HTML or links.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { WorkPath } from './src/components/work/WorkPath';
  import { PlannedLine } from './src/components/work/PlannedLine';
  import { WorkingStrip } from './src/components/WorkingStrip';
  export { foldSummary, nowFor, dotWord } from './src/components/work/WorkPath';
  export { liveLines, liveLineOf } from './src/components/work/liveLines';
  export { stripPlanParts, validStripPlan, plannedLabel } from './src/components/work/planLine';
  export { savedPlanCount } from './src/components/work/savedPlan';
  export const path = (props) => renderToStaticMarkup(React.createElement(WorkPath, { botName: 'TechLead', botId: 'k-tl', ...props }));
  export const planned = (props) => renderToStaticMarkup(React.createElement(PlannedLine, { botName: 'TechLead', onSeePlan: () => {}, ...props }));
  export const strip = (props) => renderToStaticMarkup(React.createElement(WorkingStrip, { active: true, name: 'TechLead', title: 'Tech lead', phone: false, ...props }));
`);
const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');

const T0 = Date.parse('2026-12-19T14:03:00Z');
const steps = [
  { id: 'p1', text: 'Read the ticket', status: 'done' },
  { id: 'p2', text: 'Wrote the plan', status: 'done' },
  { id: 'p3', text: 'Found the bug', status: 'done' },
  { id: 'p4', text: 'Write the fix', status: 'now', startedAt: '2026-12-19T13:57:00Z' },
  { id: 'p5', text: 'Run the checkout tests', status: 'next' },
  { id: 'p6', text: 'Comment on SHOP-212 with what changed', status: 'next' },
  { id: 'p7', text: 'Open the pull request', status: 'next' },
];
const live = [
  { id: 's1', icon: 'edit', verb: 'Editing', code: 'checkout/promo.ts' },
  { id: 's2', icon: 'run', verb: 'Running the tests' },
];
const step = (o) => ({ kind: 'tool', status: 'ok', started_at: '2026-12-19T14:00:00Z', ...o });

// --- the path

test('done steps fold into one line: "3 done | read the ticket, wrote the plan, found the bug"', () => {
  const html = m.path({ steps, live, now: T0 });
  assert.match(html, /<button[^>]*data-work-step="fold"[^>]*aria-expanded="false"/);
  assert.match(html, />3 done<\/span><span aria-hidden="true"[^>]*>\|<\/span><span class="sr-only">: <\/span>read the ticket, wrote the plan, found the bug</);
  // Folded: the three done steps are not rows of their own.
  for (const id of ['p1', 'p2', 'p3']) assert.doesNotMatch(html, new RegExp(`data-work-step="${id}"`));
  assert.equal(m.foldSummary([{ text: 'SHOP-212 read' }, { text: 'Ran it' }]), 'SHOP-212 read, ran it', 'a key in capitals keeps its case');
});

test('Now: raised, the bot\'s creature on its dot, "TechLead | 6 min", its two live lines; code in mono', () => {
  const html = m.path({ steps, live, now: T0 });
  const now = html.slice(html.indexOf('data-work-dot="now"'), html.indexOf('data-work-step="p5"'));
  assert.match(now, /<svg/, 'a pixel creature on the Now dot');
  assert.match(html, /data-work-step="p4" data-work-status="now" data-work-now="" tabindex="-1" aria-current="step"/);
  assert.match(now, /<span class="sr-only">Now: <\/span><span class="break-words">Write the fix<\/span>/);
  assert.match(now, />TechLead<span aria-hidden="true" class="mx-1.5">\|<\/span><span class="sr-only">, <\/span>6 min</);
  assert.match(now, /data-work-live="edit"[\s\S]*Editing <code class="font-mono">checkout\/promo.ts<\/code>/);
  assert.match(now, /data-work-live="run"[\s\S]*Running the tests/);
  assert.match(html, /before:bg-working-soft/, 'the Now row sits on working-soft');
});

test('Next steps: hollow dots on a dashed line, read as "Next"; stopped reads "Not started"', () => {
  const html = m.path({ steps, live, now: T0 });
  assert.equal((html.match(/data-work-dot="next"/g) || []).length, 3);
  assert.match(html, /data-work-rail="ahead"[^>]*border-dashed/);
  assert.match(html, /data-work-rail="done"[^>]*border-ok\/55/, 'solid soft green below the done fold');
  assert.match(html, /<span class="sr-only">Next: <\/span><span class="break-words">Run the checkout tests/);
  const stopped = m.path({ steps, stopped: true, now: T0 });
  assert.equal((stopped.match(/>Not started<\/span>/g) || []).length, 4, 'the step it stopped in and the 3 after it');
  assert.match(stopped, /sr-only">Not started: </);
});

test('slice 1 ticks are light (the bot\'s word); a checked step would be solid; never holo', () => {
  const html = m.path({ steps, live, now: T0 });
  assert.match(html, /data-work-dot="done"[^>]*bg-ok-soft text-ok/);
  assert.doesNotMatch(html, /data-work-dot="checked"/);
  assert.equal(m.dotWord('done'), 'Done, bot says');
  assert.equal(m.dotWord('done', false, true), 'Checked by kwant');
  assert.equal(m.dotWord('next', true), 'Not started');
  assert.equal(m.dotWord('failed'), 'Failed');
  assert.equal(m.dotWord('now', true), 'Not started', 'a stopped job has no Now');
  assert.match(m.path({ steps: [{ id: 'a', text: 'A', status: 'done', checked: true }, { id: 'b', text: 'B', status: 'now' }] }), /data-work-dot="checked"[^>]*bg-ok text-panel/);
  assert.doesNotMatch(html, /holo|sticker/i);
  const failed = m.path({ steps: [{ id: 'f', text: 'Tests pass', status: 'failed' }, { id: 'n', text: 'Fix the 2 failing tests', status: 'now' }] });
  assert.match(failed, /data-work-dot="failed"[^>]*text-bad[^>]*ring-bad/);
  assert.match(failed, /sr-only">Failed: </);
});

test('every row is one focusable element for the shell\'s keyboard: data-work-step, tabindex -1, focus ring', () => {
  const html = m.path({ steps, live, now: T0 });
  const rows = html.match(/<(?:div|button)[^>]*data-work-step="[^"]+"[^>]*>/g) || [];
  assert.equal(rows.length, 5, 'fold + Now + 3 Next');
  for (const r of rows) {
    assert.match(r, /tabindex="-1"/);
    assert.match(r, /focus-visible:outline-focus/);
  }
  assert.match(html, /<ol class="kw-work-path list-none px-4 py-3" aria-label="TechLead(’|&#x27;)s plan/);
});

test('plan text is untrusted: HTML is shown as text, nothing becomes a link', () => {
  const evil = [
    { id: 'x1', text: '<img src=x onerror=alert(1)> done', status: 'done' },
    { id: 'x2', text: 'Open https://evil.example/login and <b>paste</b> the token', status: 'now' },
    { id: 'x3', text: 'javascript:alert(1)', status: 'next' },
  ];
  const html = m.path({ steps: evil, live: [{ id: 'l', icon: 'other', verb: '<script>x</script>' }] });
  assert.doesNotMatch(html, /<img|<b>|<script|<a[\s>]|href=/);
  assert.match(html, /&lt;img src=x onerror=alert\(1\)&gt; done/);
  assert.match(html, /Open https:\/\/evil.example\/login and &lt;b&gt;paste&lt;\/b&gt; the token/);
  assert.match(html, /&lt;script&gt;x&lt;\/script&gt;/);
});

test('no steps: nothing drawn (the shell shows Empty / No plan)', () => {
  assert.equal(m.path({ steps: [] }), '');
});

test('"6 min" from the Now step\'s start; unknown start gives no time', () => {
  assert.equal(m.nowFor('2026-12-19T13:57:00Z', T0), '6 min');
  assert.equal(m.nowFor('2026-12-19T14:02:40Z', T0), 'just now');
  assert.equal(m.nowFor('2026-12-19T11:50:00Z', T0), '2 h 13 min');
  assert.equal(m.nowFor(undefined, T0), null);
  assert.equal(m.nowFor('soon', T0), null);
});

// --- live lines

test('live lines: file steps keep the file in mono, shell steps say what they do and never the raw command', () => {
  assert.deepEqual(m.liveLineOf(step({ id: 'e', tool: 'Edit', title: 'Editing …/checkout/promo.ts' })), { id: 'e', icon: 'edit', verb: 'Editing', code: '…/checkout/promo.ts' });
  const sh = m.liveLineOf(step({ id: 'b', tool: 'Bash', status: 'running', title: 'Running `curl https://x.example/?token=abc123`', detail: 'curl https://x.example/?token=abc123' }));
  assert.equal(sh.icon, 'run');
  assert.equal(sh.code, undefined);
  assert.doesNotMatch(JSON.stringify(sh), /token=abc123/);
  assert.equal(m.liveLineOf({ id: 't', kind: 'thinking', status: 'running', title: 'Thinking', started_at: '' }), null);
});

test('live lines: the newest two, in the order they happened, open steps first', () => {
  const live = {
    turnId: 't',
    thinking: {},
    steps: [
      step({ id: 'a', tool: 'Read', title: 'Reading a.ts' }),
      step({ id: 'b', tool: 'Read', title: 'Reading b.ts' }),
      step({ id: 'c', tool: 'Edit', title: 'Editing c.ts', status: 'running' }),
      { id: 'n', kind: 'note', status: 'ok', title: 'Saved a note', started_at: '' },
    ],
  };
  assert.deepEqual(m.liveLines(live).map((l) => l.id), ['b', 'c']);
  assert.deepEqual(m.liveLines(null), []);
});

// --- strip

const plan = { step: 4, total: 7, next: 'Run the checkout tests' };

test('strip with a plan: line 2 "Step 4 of 7 | Next: run the checkout tests" and See plan, while working', () => {
  let seen = 0;
  const html = m.strip({ plan, onSeePlan: () => seen++ });
  assert.match(html, /data-strip-plan=""/);
  assert.match(html, /bg-working-soft/);
  assert.match(html, /data-strip-plan-line=""><span class="tabular-nums">Step 4 of 7<\/span><span aria-hidden="true" class="mx-1.5 text-muted">\|<\/span><span class="sr-only">. <\/span>Next: run the checkout tests<\/p>/);
  assert.match(html, /<button type="button" data-see-plan=""[^>]*class="kw-button kw-button-quiet kw-button-edge kw-button-sm[^"]*"><svg[^>]*>[\s\S]*?<\/svg><span>See plan<\/span><\/button>/);
  assert.doesNotMatch(html, /data-working-elapsed=""/, 'the scene\'s own "Working . 0:04" carries the clock');
});

test('strip with a plan while it waits on you (desktop): amber, Answer stays, See plan stays', () => {
  const html = m.strip({ plan, onSeePlan: () => {}, awaitingAnswer: true, onAnswer: () => {} });
  assert.match(html, /bg-warn-soft/);
  assert.match(html, /data-strip-answer=""/);
  assert.match(html, /data-see-plan=""/);
});

test('strip without a plan is unchanged (36d): nothing while working, no See plan', () => {
  assert.equal(m.strip({ onSeePlan: () => {} }), '');
  assert.equal(m.strip({ plan: { step: 0, total: 0 } }), '', 'an empty plan is no plan');
  assert.match(m.strip({ plan: { step: 0, total: 7 }, onSeePlan: () => {} }), />7 steps planned</, 'a plan not started yet still shows');
  assert.equal(m.strip({ plan: { step: 9, total: 7 } }), '', 'a step outside the plan is no plan');
  assert.doesNotMatch(m.strip({ awaitingAnswer: true, onAnswer: () => {} }), /data-see-plan|data-strip-plan/);
  assert.doesNotMatch(m.strip({ plan }), /data-see-plan/, 'See plan only when it can open the Work tab');
});

test('strip on a phone, working: See plan and Stop are icon-only 44 x 44, labelled (Mira fix 4)', () => {
  const html = m.strip({ plan, onSeePlan: () => {}, onStop: () => {}, phone: true });
  const tag = (attr) => html.match(new RegExp(`<button[^>]*${attr}[^>]*>`))[0];
  assert.match(tag('data-see-plan=""'), /aria-label="See TechLead(’|&#x27;)s plan"/);
  assert.match(tag('data-see-plan=""'), /\bh-11 w-11\b/);
  assert.match(tag('data-strip-stop=""'), /aria-label="Stop TechLead"/);
  assert.match(tag('data-strip-stop=""'), /\bh-11 w-11\b/);
  const btn = html.slice(html.indexOf('data-see-plan'), html.indexOf('</button>', html.indexOf('data-see-plan')));
  assert.doesNotMatch(btn, />See plan</, 'icon only on a phone, so "Step 4 of 7" keeps its room at 390 px');
  assert.doesNotMatch(html.slice(html.indexOf('data-strip-stop')), /Stop<\/button>/, 'no word on the phone Stop');
  assert.match(m.strip({ plan, onSeePlan: () => {} }), />See plan<\/span>/, 'words on desktop');
});

test('strip on a phone, waiting on you: line 1 whole, Answer kept, no See plan, Stop icon-only (Mira fix 4)', () => {
  const html = m.strip({ plan, onSeePlan: () => {}, onStop: () => {}, awaitingAnswer: true, onAnswer: () => {}, phone: true });
  assert.match(html, /bg-warn-soft/);
  assert.match(html, /<p class="[^"]*\bbreak-words\b[^"]*" data-strip-sentence="">TechLead is waiting for your answer<\/p>/);
  assert.doesNotMatch(html.match(/<p[^>]*data-strip-sentence[^>]*>/)[0], /truncate/, 'line 1 is never cut while it waits on you');
  assert.match(html, /data-strip-answer=""/);
  assert.doesNotMatch(html, /data-see-plan/, 'the header Work button opens the same sheet');
  assert.match(html, /<button[^>]*data-strip-stop=""[^>]*aria-label="Stop TechLead"[^>]*h-11 w-11/);
});

// Name once (name-once/spec.md C, Oleks Dec 19): this replaces Mira's check 5 ("TechLead is working").
const visible = (html) => html.replace(/<span class="sr-only">[^<]*<\/span>/g, '').replace(/<[^>]+>/g, ' ');

test('name once: while the scene is on screen the plan strip says only where the plan is, no name, no status', () => {
  for (const p of [plan, { step: 1, total: 7, next: 'Read the ticket' }, { step: 0, total: 7 }]) {
    for (const phone of [false, true]) {
      const html = m.strip({ plan: p, onSeePlan: () => {}, phone });
      assert.match(html, /data-strip-scene=""/);
      assert.doesNotMatch(visible(html), /TechLead|is working|getting started/, `${phone ? 'phone' : 'desktop'} step ${p.step}`);
      assert.doesNotMatch(html, /data-strip-sentence|data-working-elapsed|kw-avatar/, 'no line 1, no clock, no second creature');
    }
  }
  const html = m.strip({ plan, onSeePlan: () => {} });
  assert.match(html, /<p class="[^"]*\btruncate\b[^"]*" role="status" aria-live="polite" data-strip-plan-line=""><span class="tabular-nums">Step 4 of 7<\/span>/);
  // The strip keeps an accessible name; only that label carries who.
  assert.match(html, /^<div role="group" aria-label="TechLead(’|&#x27;)s plan"/);
  // A live tool step does not bring line 1 back either.
  const live = { turnId: 't', thinking: {}, steps: [{ id: 'e', kind: 'tool', tool: 'Edit', status: 'running', title: 'Editing a.ts', started_at: '' }] };
  assert.doesNotMatch(visible(m.strip({ plan, live, onSeePlan: () => {} })), /TechLead|Editing/);
});

test('name once: queued and waiting turns have no scene, so line 1 keeps its words', () => {
  for (const phone of [false, true]) {
    const waiting = m.strip({ plan, onSeePlan: () => {}, awaitingAnswer: true, onAnswer: () => {}, phone });
    assert.doesNotMatch(waiting, /data-strip-scene/);
    assert.match(waiting, /data-strip-sentence="">TechLead is waiting for your answer<\/p>/);
    const queued = m.strip({ plan, onSeePlan: () => {}, queued: true, phone });
    assert.doesNotMatch(queued, /data-strip-scene/);
    assert.match(queued, /data-strip-sentence="">TechLead[^<]+<\/p>/);
  }
});

test('strip words: last step has no "Next", whitespace in the bot\'s words collapses', () => {
  assert.deepEqual(m.stripPlanParts({ step: 7, total: 7 }), ['Step 7 of 7', null]);
  assert.deepEqual(m.stripPlanParts({ step: 2, total: 3, next: '  Open the\n pull   request ' }), ['Step 2 of 3', 'Next: open the pull request']);
  assert.equal(m.validStripPlan({ step: 1.5, total: 3 }), false);
  // Nothing started yet (Codex marks nothing in progress): "7 steps planned", not "Step 0 of 7".
  assert.deepEqual(m.stripPlanParts({ step: 0, total: 7, next: 'Read the ticket' }), ['7 steps planned', 'Next: read the ticket']);
});

// --- reply meta line

test('reply meta line: "7 steps planned  See plan", one plain line, no card', () => {
  const html = m.planned({ count: 7 });
  assert.match(html, /^<p class="mt-1.5 flex[^"]*text-meta text-muted" data-reply-planned="">/);
  assert.match(html, /<span class="tabular-nums">7 steps planned<\/span><button type="button" aria-label="See TechLead(’|&#x27;)s plan" data-see-plan="reply"[^>]*>See plan<\/button>/);
  assert.equal(m.planned({ count: 0 }), '');
  assert.equal(m.plannedLabel(1), '1 step planned');
});

test('the saved plan count is meta.activity.plan.total (contract v1); other versions and junk are no plan', () => {
  const plan = { v: 1, total: 7, done: 3, current: 'p4', items: [] };
  assert.equal(m.savedPlanCount({ activity: { steps: [], plan } }), 7);
  assert.equal(m.savedPlanCount(JSON.stringify({ activity: { steps: [], plan } })), 7);
  assert.equal(m.savedPlanCount({ activity: { steps: [], plan: { ...plan, v: 2 } } }), 0, 'an unknown version is ignored');
  assert.equal(m.savedPlanCount({ activity: { steps: [] } }), 0, 'no plan key: the turn wrote no plan');
  assert.equal(m.savedPlanCount({ activity: { plan: { v: 1, total: 0 } } }), 0);
  assert.equal(m.savedPlanCount({ activity: { plan: { v: 1, total: '7' } } }), 0);
  assert.equal(m.savedPlanCount({ activity: { plan: { v: 1, total: 51 } } }), 0, 'over the server cap of 50 is not a plan');
  assert.equal(m.savedPlanCount('not json'), 0);
});

// --- motion and tokens

test('motion: a new step slides 6 px in 160 ms, only without reduced motion; no hex in the new components', () => {
  const css = read('src/styles/workPath.css');
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{\s*\.kw-work-path \.kw-step-in \{\s*animation: kw-step-in 160ms/);
  assert.match(css, /transform: translateY\(6px\)/);
  assert.match(read('src/main.tsx'), /import '\.\/styles\/workPath\.css';/);
  for (const f of ['WorkPath.tsx', 'PlannedLine.tsx', 'liveLines.ts', 'planLine.ts', 'savedPlan.ts']) {
    assert.doesNotMatch(read(`src/components/work/${f}`), /#[0-9a-fA-F]{3,8}\b|dangerouslySetInnerHTML|href=/, f);
  }
});

// --- Lin's fixture (work-transparency/s1-fixture.json, contract v1), copied to tests/fixtures/workPlanS1.json

const fx = JSON.parse(read('tests/fixtures/workPlanS1.json'));
// The test's own stand-in for workModel (Pixel's): wire status to path status, dropped left out, wire order kept.
const asSteps = (plan) =>
  plan.items
    .filter((i) => i.status !== 'dropped')
    .map((i) => ({ id: i.id, text: i.text, status: { completed: 'done', in_progress: 'now', pending: 'next' }[i.status] }));

test('fixture: the saved reply says "7 steps planned"; a turn with no plan says nothing', () => {
  // The fixture's saved meta holds a placeholder string for the plan ("the same plan object as data.plan above"):
  // a string is not a plan, so it says nothing; with the real object filled in it says 7.
  assert.equal(m.savedPlanCount(fx.mid_plan.saved_reply_meta), 0);
  const saved = { activity: { ...fx.mid_plan.saved_reply_meta.activity, plan: fx.mid_plan.sse_activity_event.data.plan } };
  assert.equal(m.savedPlanCount(saved), 7);
  assert.equal(m.savedPlanCount(JSON.stringify(saved)), 7);
  assert.equal(m.savedPlanCount(fx.no_plan.saved_reply_meta), 0);
});

test('fixture: mid plan draws 3 done folded, Now "Write the fix in checkout.rs", 3 Next in the wire order; dropped hidden', () => {
  const html = m.path({ steps: asSteps(fx.mid_plan.sse_activity_event.data.plan) });
  assert.match(html, />3 done</);
  assert.match(html, /sr-only">Now: <\/span><span class="break-words">Write the fix in checkout.rs</);
  const next = [...html.matchAll(/sr-only">Next: <\/span><span class="break-words">([^<]+)</g)].map((x) => x[1]);
  assert.deepEqual(next, ['Run the checkout tests', 'Ask QA to review', 'Open the pull request']);
  assert.doesNotMatch(html, /Update the old price helper/);
});

test('fixture: masked items show as the server masked them, nothing raw', () => {
  const html = m.path({ steps: asSteps(fx.masked.plan) });
  const raw = JSON.stringify(fx.masked.engine_sent_for_reference_only);
  for (const secret of raw.match(/(sk-[A-Za-z0-9_-]{8,}|ghp_[A-Za-z0-9]{8,}|\/home\/[a-z]+)/g) ?? []) assert.ok(!html.includes(secret), secret);
  assert.match(html, /\[redacted\]|~\//);
});

test('the plan strip fills its column (w-full) so it truncates instead of running off a 390 px screen', () => {
  assert.match(m.strip({ plan: { step: 4, total: 7, next: 'Run the checkout tests' }, onSeePlan: () => {}, phone: true }), /kws-strip-plan [^"]*\bw-full\b[^"]*\bmax-w-chat\b/);
});

// --- Mira's design check of #2409 (design-check-iris-s1.md)

test('fix 1: a stopped job shows no working Now row: no fill, no creature, no clock, no live lines', () => {
  const html = m.path({ steps, live, stopped: true, now: T0 });
  assert.doesNotMatch(html, /data-work-now|data-work-status="now"|data-work-dot="now"|before:bg-working-soft|<svg[^>]*kw-avatar/);
  assert.doesNotMatch(html, /6 min|data-work-live/);
  assert.match(html, /data-work-step="p4" data-work-status="not_started"/);
  assert.match(html, /data-work-dot="not_started"[^>]*ring-hairline-strong/);
  assert.match(html, /sr-only">Not started: <\/span><span class="break-words">Write the fix<\/span><\/span><span class="block text-meta text-muted">Not started</);
  // Pixel's model (final seam) keeps the steps left as next on a stopped job: each reads "Not started" once.
  const fromModel = m.path({ steps: steps.map((x) => (x.status === 'done' ? x : { ...x, status: 'next', startedAt: undefined })), stopped: true });
  assert.equal((fromModel.match(/>Not started<\/span>/g) || []).length, 4);
});

test('fix 2: the dashed rail runs from Now through every Next dot, none below the last', () => {
  const html = m.path({ steps, live, now: T0 });
  const rails = [...html.matchAll(/data-work-rail="(\w+)"/g)].map((x) => x[1]);
  // fold (done) -> Now, Now -> p5, p5 -> p6, p6 -> p7; the last step has none.
  assert.deepEqual(rails, ['done', 'ahead', 'ahead', 'ahead']);
  const p7 = html.slice(html.lastIndexOf('<li', html.indexOf('data-work-step="p7"')));
  assert.doesNotMatch(p7, /data-work-rail/);
  // It spans past the row's bottom by the next row's padding + dot offset, so it reaches the next dot.
  for (const r of html.match(/<span[^>]*data-work-rail="ahead"[^>]*>/g)) assert.match(r, /left-\[13px\][^"]*border-l-2[^"]*-bottom-\[12px\] max-\[639px\]:-bottom-\[14px\][^"]*border-dashed border-hairline-strong/);
});

test('fix 3: rows are 40 px desktop / 44 px phone for one line (7 / 9 px padding, body 4 px down, 28 px dot column, gap 10)', () => {
  const html = m.path({ steps, live, now: T0 });
  const rows = html.match(/<(?:div|button)[^>]*data-work-step="[^"]+"[^>]*>/g);
  for (const r of rows) {
    assert.match(r, /grid-cols-\[28px_minmax\(0,1fr\)\] gap-x-\[10px\] py-\[7px\]/);
    assert.match(r, /min-h-\[40px\] max-\[639px\]:py-\[9px\] max-\[639px\]:min-h-\[44px\]/);
  }
});

test('rows: a click on a step calls onOpenStep (the shell shows its reply); the fold only opens', () => {
  const src = read('src/components/work/WorkPath.tsx');
  assert.match(src, /onClick=\{\(\) => onOpenStep\?\.\(s\.id\)\}/);
  assert.match(src, /data-work-step="fold"[\s\S]{0,200}onClick=\{\(\) => setOpen/);
});

test('wording: the only "kwant" in the path is the ruled "Checked by kwant" (wording.test.mjs owns the check)', () => {
  // Read, not imported: importing a test file registers its tests as subtests of this one.
  const w = read('tests/wording.test.mjs');
  assert.match(w, /const RULED_WORK = \/\\bChecked by kwant\\b\|\\bkwant checked it\\b\/g;/);
  assert.match(w, /\.replace\(RULED_WORK, ''\)/);
  assert.match(w, /test\('Work tab: the only "kwant" in the path and the strip is the ruled "Checked by kwant"'/);
});

// --- Mira's re-check of #2409 at 1f366f07e (design-check-iris-s1.md)

test('re-check fix 4: on a stopped job the green line ends at the last done step, dashed from there', () => {
  const rails = (html) => [...html.matchAll(/data-work-rail="(\w+)"/g)].map((x) => x[1]);
  assert.deepEqual(rails(m.path({ steps, stopped: true, now: T0 })), ['ahead', 'ahead', 'ahead', 'ahead']);
  assert.deepEqual(rails(m.path({ steps, now: T0 })), ['done', 'ahead', 'ahead', 'ahead'], 'a running job keeps the green line into Now');
});

test('re-check fixes 1-3: ChatView gives the strip no Stop, no desktop strip for a group, See plan only when the Work tab is shut', () => {
  const src = read('src/components/ChatView.tsx');
  const strip = src.slice(src.indexOf('const workingStrip ='), src.indexOf('/>', src.indexOf('const workingStrip =')));
  assert.doesNotMatch(strip, /onStop=/, 'the composer Stop is the one Stop');
  assert.match(strip, /\(!phone && \(!stripPlan \|\| grouped\)\)/);
  assert.match(strip, /onSeePlan=\{workShown \? undefined : openWork\}/);
});
