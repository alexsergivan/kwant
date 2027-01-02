// claude's `Workflow` starts several helpers at once. Its card says so in kwant's words, names what they are for when
// the server could read it, keeps the script behind "Show details" and offers no Always. The step says "Started" when
// it has ended, never "done": the helpers work on after it. Words: Mira, Dec 29 2026.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModernApprovalCard, builtinView } from './src/components/ModernApprovalCard';
  export { builtinView };
  export { readableStepTitle } from './src/toolLabel';
  export { workingLabel } from './src/workingStrip';
  export { awayTitle } from './src/approvals';
  export const card = (approval, p = {}) => renderToStaticMarkup(React.createElement(ModernApprovalCard, { approval, onResolve: () => {}, phone: false, ...p }));
  export const opened = (approval) => {
    // The fold's content, as the card draws it once it is open: React's server renderer can't press the button
    const real = React.useState;
    React.useState = (v) => real(typeof v === 'function' && v() === false ? true : v);
    try { return renderToStaticMarkup(React.createElement(ModernApprovalCard, { approval, onResolve: () => {}, phone: false })); } finally { React.useState = real; }
  };
`);

const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/&#x27;/g, "'").replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&amp;/g, '&').replace(/ +/g, ' ');
const SCRIPT = "export const meta = { name: 'lab', description: 'lab run' }\nawait agent('Find the bug')\nlog('<b>x</b>')";
const NOTE = 'Each helper uses your Claude plan or credit, so this can use more of it than a normal reply.';

const ask = (args, more = {}) => ({
  id: 'ap1',
  tool_name: 'Workflow',
  details: { source: 'claude_builtin', tool: 'Workflow', kwant_name: 'Drafter', arguments: args, asks_every_time: 'several_helpers', ...more },
});

test('the card says what it starts and what that uses, then what it is for', () => {
  const t = text(m.card(ask({ script: SCRIPT }, { helpers_for: 'lab run' })));
  assert.match(t, /Approval needed .*Drafter wants to start several helpers at once .*Each helper uses .* normal reply\. .*For lab run .*Show details/s);
  assert.ok(t.includes(NOTE));
  assert.doesNotMatch(t, /workflow|script|agent/i, 'nothing of the raw call before it is opened');
});

test('without a name the row is gone, whatever the call says itself', () => {
  for (const args of [{ script: 'await agent(1)' }, { name: 'lab', title: 'Lab', script: 'await agent(1)' }, {}, null]) {
    const html = m.card(ask(args));
    assert.doesNotMatch(html, /data-approval-facts/, JSON.stringify(args));
    assert.ok(text(html).includes(NOTE));
  }
});

test('no Always and no sentence about it, also from an older server or a short summary', () => {
  const cards = [
    ask({ script: SCRIPT }),
    ask({ script: SCRIPT }, { asks_every_time: undefined }),
    ask({ script: SCRIPT }, { grant: { kind: 'app_tool', target: 'Workflow', label: 'using Workflow' } }),
    { id: 'ap2', tool_name: 'Workflow', details: { source: 'summary', tool: 'Workflow', kwant_name: 'Drafter', summary: 'script: x' } },
  ];
  for (const a of cards) {
    const html = m.card(a);
    assert.doesNotMatch(html, /Always|data-approval-always|data-approval-asks-every-time/);
    assert.match(html, /data-approval-allow=""/);
    assert.match(text(html), /Drafter wants to start several helpers at once/);
    assert.ok(text(html).includes(NOTE));
  }
  // claude's other tools keep theirs
  assert.match(m.card({ id: 'ap3', tool_name: 'KillShell', details: { source: 'claude_builtin', tool: 'KillShell', arguments: {} } }), /Always allow in this chat/);
});

test('the details start closed on a wide screen and hold the script with its own lines', () => {
  const a = ask({ script: SCRIPT }, { helpers_for: 'lab run' });
  assert.match(m.card(a), /aria-expanded="false"[^>]*data-approval-details-toggle/);
  const html = m.opened(a);
  assert.match(html, /<pre[^>]*>export const meta = [^<]*\nawait agent\([^<]*\nlog\(&#x27;&lt;b&gt;x/, 'text, never markup');
  assert.equal(html.match(/<pre/g).length, 1);
  // Bash's details stay open on a wide screen
  assert.match(m.card({ id: 'ap3', tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', cwd: '/tmp', arguments: { command: 'ls' } } }), /aria-expanded="true"/);
});

test('what stands beside the script is never hidden, and a call without one shows as it came', () => {
  const both = text(m.opened(ask({ script: SCRIPT, scriptPath: '/tmp/other.js', args: { n: 2 } })));
  assert.match(both, /Find the bug.*scriptPath.*\/tmp\/other\.js.*"n": 2/s);
  assert.match(text(m.opened(ask({ name: 'deep-research' }))), /"name": "deep-research"/);
  for (const script of ['', 7, ['x']]) assert.match(text(m.opened(ask({ script }))), /"script":/, JSON.stringify(script));
});

test('another server’s workflow tool is another tool', () => {
  const a = { id: 'ap4', tool_name: 'mcp__github__workflow', details: { source: 'mcp', server: 'github', tool: 'workflow', kwant_name: 'Drafter', arguments: { name: 'ci.yml' } } };
  const html = m.card(a);
  assert.match(text(html), /Drafter wants to use workflow \(github\)/);
  assert.doesNotMatch(html, /data-approval-helpers/);
  assert.match(html, /Always allow/);
});

test('the small waiting card says it too and can be opened', () => {
  const small = (more) => m.card({ ...ask({ script: SCRIPT, name: 'lab' }, more), waiting: true, expires_at: '2026-12-31T08:00:00Z' });
  const html = small({ helpers_for: 'lab run' });
  assert.match(text(html), /Waiting for your OK .*Drafter wants to start several helpers at once .*Each helper uses .* normal reply\. .*For lab run .*Drafter carried on without this step\..*Allow runs it now\..*Show details/s);
  assert.ok(text(html).includes(NOTE));
  assert.match(html, /aria-expanded="false"[^>]*data-approval-details-toggle/);
  // Without a name the cost stays and the row is gone, whatever the call says itself
  const noName = small();
  assert.ok(text(noName).includes(NOTE));
  assert.doesNotMatch(noName, /data-approval-facts/);
  // Any other call that waits: neither of them
  const other = m.card({ id: 'ap5', tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', cwd: '/tmp', arguments: { command: 'ls' } }, waiting: true, expires_at: '2026-12-31T08:00:00Z' });
  assert.match(text(other), /Waiting for your OK/);
  assert.doesNotMatch(other, /data-approval-helpers|data-approval-facts/);
});

test('the step: starting while it runs, started when it has ended', () => {
  const step = 'Starting several helpers';
  for (const [title, status, words] of [
    [`${step}: lab run`, 'running', `${step}: lab run`],
    [`${step}: lab run`, 'ok', 'Started several helpers: lab run'],
    [`${step}: lab run`, 'failed', `${step}: lab run`],
    [`${step}: lab run`, 'declined', `${step}: lab run`],
    [step, undefined, step],
    [step, 'ok', 'Started several helpers'],
    [`${step} today`, 'ok', `${step} today`],
    [`Waiting for your approval: ${step}`, 'waiting', 'Waiting for your OK: starting several helpers'],
    [`Waiting for your approval: ${step}: lab run`, 'waiting', 'Waiting for your OK: starting several helpers'],
    [`Waiting for your approval: ${step}: lab run`, 'ok', 'You said OK: starting several helpers'],
    [`Waiting for your approval: ${step}`, 'declined', 'You said no: starting several helpers'],
    ['Starting a helper: Find the bug', 'ok', 'Starting a helper: Find the bug'],
  ])
    assert.equal(m.readableStepTitle(title, status), words, `${title} ${status}`);
  const live = { steps: [{ id: 's1', kind: 'tool', tool: 'Workflow', status: 'running', title: `${step}: lab run` }] };
  assert.equal(m.workingLabel({ live }), 'starting several helpers: lab run');
});
