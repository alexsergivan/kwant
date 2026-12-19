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
  assert.match(html, /data-work-step="p4" data-work-now="" tabindex="-1"[^>]*aria-current="step"/);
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
  assert.equal((stopped.match(/>Not started<\/p>/g) || []).length, 3);
  assert.match(stopped, /sr-only">Not started: </);
});

test('slice 1 ticks are light (the bot\'s word); a checked step would be solid; never holo', () => {
  const html = m.path({ steps, live, now: T0 });
  assert.match(html, /data-work-dot="done"[^>]*bg-ok-soft text-ok/);
  assert.doesNotMatch(html, /data-work-dot="checked"/);
  assert.equal(m.dotWord({ status: 'done' }), 'Done, bot says');
  assert.equal(m.dotWord({ status: 'done', checked: true }), 'Checked by kwant');
  assert.equal(m.dotWord({ status: 'failed' }), 'Failed');
  assert.match(m.path({ steps: [{ id: 'a', text: 'A', status: 'done', checked: true }, { id: 'b', text: 'B', status: 'now' }] }), /data-work-dot="checked"[^>]*bg-ok text-panel/);
  assert.doesNotMatch(html, /holo|sticker/i);
  const failed = m.path({ steps: [{ id: 'f', text: 'Tests pass', status: 'failed' }, { id: 'n', text: 'Fix the 2 failing tests', status: 'now' }] });
  assert.match(failed, /data-work-dot="failed"[^>]*text-bad ring-bad/);
  assert.match(failed, /sr-only">Failed: </);
});

test('every row is one focusable element for the shell\'s keyboard: data-work-step, tabindex -1, focus ring', () => {
  const html = m.path({ steps, live, now: T0 });
  const rows = html.match(/<(?:div|button)[^>]*data-work-step="[^"]+"[^>]*>/g) || [];
  assert.equal(rows.length, 5, 'fold + Now + 3 Next');
  for (const r of rows) {
    assert.match(r, /tabindex="-1"/);
    assert.match(r, /focus-visible:outline-\[var\(--kw-focus\)\]/);
  }
  assert.match(html, /<ol class="kw-work-path list-none" aria-label="TechLead’s plan|<ol class="kw-work-path list-none" aria-label="TechLead&#x27;s plan/);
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
  assert.match(html, /data-working-elapsed=""/);
});

test('strip with a plan while it waits on you: amber, Answer stays, See plan stays', () => {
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

test('strip on a phone: See plan is a 44 px target (kw-button-sm), its name kept for screen readers', () => {
  const html = m.strip({ plan, onSeePlan: () => {}, phone: true });
  assert.match(html, /data-see-plan=""[^>]*aria-label="See TechLead(’|&#x27;)s plan"/);
  const btn = html.slice(html.indexOf('data-see-plan'), html.indexOf('</button>', html.indexOf('data-see-plan')));
  assert.doesNotMatch(btn, />See plan</, 'icon only on a phone, so "Step 4 of 7" keeps its room at 390 px');
  assert.match(m.strip({ plan, onSeePlan: () => {} }), />See plan<\/span>/, 'words on desktop');
  assert.match(read('src/styles/modern.css'), /\.kw-button, \.kw-btn-primary, \.kw-btn-ghost, \.kw-button-sm \{ min-height: 44px; \}/);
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
