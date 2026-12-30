// What a card says for an app tool that asks every time (src/appSteps.ts): a saved recipe, a request through Composio,
// a Zapier action. kwant's own facts come first, the bot's words after them, in quotes and never bold; the small
// "Waiting for your OK" card can open the call. Words: Mira, Dec 30 2026.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModernApprovalCard } from './src/components/ModernApprovalCard';
  export { approvalAction } from './src/components/ModernApprovalCard';
  export { refusedCallText } from './src/components/RefusedCustomerCall';
  export { awayTitle, approvalLine } from './src/approvals';
  export const card = (approval, p = {}) => renderToStaticMarkup(React.createElement(ModernApprovalCard, { approval, onResolve: () => {}, phone: false, ...p }));
`);

const text = (html) => html.replace(/<[^>]+>/g, '').replace(/&#x27;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&');
const summary = (html) => /data-approval-summary="">(.*?)<\/p>/s.exec(html)[1];
const bold = (html) => [...summary(html).matchAll(/<strong[^>]*>(.*?)<\/strong>/g)].map((x) => x[1]);

const ask = (server, tool, args, why = 'unclear', more = {}) => ({
  id: 'ap1',
  tool_name: `mcp__${server}__${tool}`,
  details: { source: 'mcp', server, tool, kwant_name: 'Orders', arguments: args, asks_every_time: why, ...more },
});
const small = (a) => ({ ...a, waiting: true, expires_at: '2026-12-31T08:00:00Z' });
const says = (...a) => m.approvalAction(ask(...a));

const MULTI = 'COMPOSIO_MULTI_EXECUTE_TOOL';
const PROXY = 'COMPOSIO_PROXY_EXECUTE';
const WRITE = 'execute_zapier_write_action';
const READ = 'execute_zapier_read_action';
const RECIPE = 'RUBE_CREATE_UPDATE_RECIPE';

test('a saved recipe: running, changing and scheduling one each say so', () => {
  assert.equal(says('rube', 'RUBE_EXECUTE_RECIPE', { recipe_id: 'rcp_1', input_data: {} }), 'run a saved recipe through Rube');
  assert.equal(says('composio', 'COMPOSIO_EXECUTE_RECIPE', { recipe_id: 'rcp_1' }), 'run a saved recipe through Composio');
  assert.equal(says('rube', RECIPE, { name: 'Weekly report' }), 'make or change a saved recipe through Rube: “Weekly report”');
  assert.equal(says('rube', RECIPE, {}), 'make or change a saved recipe through Rube');
  assert.equal(says('rube', 'RUBE_MANAGE_RECIPE_SCHEDULE', { delete: true }), 'change a saved recipe’s schedule through Rube');
});

test('a request through Composio names its method and its app, or says there is none', () => {
  const proxy = (args) => says('composio', PROXY, args);
  for (const method of ['GET', 'POST', 'PUT', 'PATCH', 'DELETE'])
    assert.equal(proxy({ toolkit_slug: 'gmail', method, endpoint: '/x' }), `send a ${method} request through Composio to “Gmail”`);
  assert.equal(proxy({ toolkit_slug: 'GOOGLECALENDAR', method: ' delete ' }), 'send a DELETE request through Composio to “Google Calendar”');
  assert.equal(proxy({ toolkit_slug: 'hubspot', method: 'GET to read your mail' }), 'send a request through Composio to “hubspot”');
  assert.equal(proxy({ toolkit_slug: 'gmail' }), 'send a request through Composio to “Gmail”');
  assert.equal(proxy({ method: 'DELETE' }), 'send a DELETE request through Composio, without naming the app');
  assert.equal(proxy({ toolkit_slug: ['gmail'], method: { a: 1 } }), 'send a request through Composio, without naming the app');
});

test('a Zapier action names the kind, the action and the app, or what the call leaves out', () => {
  for (const [tool, start] of [[WRITE, 'make a change through Zapier'], [READ, 'run a read action through Zapier']]) {
    const z = (args) => says('zapier', tool, args);
    assert.equal(z({ app: 'gmail', action: 'send_email', instructions: 'Send it' }), `${start}: “send email” in “Gmail”`);
    assert.equal(z({ app: 'gmail' }), `${start} in “Gmail”, without naming the action`);
    assert.equal(z({ action: 'send_email' }), `${start}: “send email”, without naming the app`);
    for (const none of [{}, null, undefined, 'x', ['gmail'], { app: 7, action: {} }]) assert.equal(z(none), `${start}, without naming the app or action`);
  }
  assert.equal(says('my-tools', WRITE, { app: 'gmail', action: 'send_email' }), 'make a change through My-tools: “send email” in “Gmail”', 'the server’s own name, never the bot’s');
  assert.equal(says('zapier', WRITE, '{"app":"gmail","action":"send_email"}'), 'make a change through Zapier: “send email” in “Gmail”', 'a call sent as text');
});

test('Composio’s older action tool names its action', () => {
  assert.equal(says('composio', 'COMPOSIO_EXECUTE_ACTION', { action_name: 'GMAIL_SEND_EMAIL' }), 'run an app action through Composio: “gmail send email”');
  assert.equal(says('composio', 'COMPOSIO_EXECUTE_ACTION', {}), 'run an app action through Composio, without naming it');
});

test('a multi-action call that can’t be read names every action it can find, each once', () => {
  const multi = (args, why) => says('composio', MULTI, args, why);
  const two = 'run app actions through Composio, including “gmail fetch emails” and “gmail send email”';
  assert.equal(multi({ tools: [{ tool_slug: 'GMAIL_FETCH_EMAILS', slug: 'GMAIL_SEND_EMAIL' }, { tool_slug: 'GMAIL_FETCH_EMAILS' }] }), two);
  assert.equal(multi({ tools: '[{"tool_slug":"GMAIL_FETCH_EMAILS"},{"toolSlug":"GMAIL_SEND_EMAIL"}]' }), two, 'a list sent as text');
  assert.equal(multi({ tools: ['GMAIL_FETCH_EMAILS', 'GMAIL_SEND_EMAIL'] }), two);
  assert.equal(multi({ tools: [{ tool_slug: 'GMAIL_FETCH_EMAILS' }, { arguments: {} }] }), 'run app actions through Composio, including “gmail fetch emails”');
  assert.equal(multi({ tools: [{ tool_slug: 'COMPOSIO_REMOTE_BASH_TOOL' }] }, 'any_code'), 'run app actions through Composio, including “composio remote bash tool”');
  assert.equal(multi({ tools: ['A_1', 'B_1', 'C_1', 'D_1', 'E_1'] }), 'run app actions through Composio, including “a 1”, “b 1”, “c 1”, “d 1” and “e 1”', 'none is hidden, no count');
  // A contact's name isn't an action; an action's name deep in the arguments is
  assert.equal(multi({ tools: [{ tool_slug: 'GMAIL_FETCH_EMAILS', arguments: { name: 'Ana', action: 'archive', x: { slug: 'GMAIL_SEND_EMAIL' } } }] }), two);
  for (const none of [{}, null, { tools: [] }, { tools: [{ tool_slug: 7 }] }, 'x']) assert.equal(multi(none), 'run app actions through Composio, without naming them clearly');
});

test('a call nested without end still gets its card', () => {
  const nested = (n, inner = '') => '['.repeat(n) + inner + ']'.repeat(n);
  const none = 'run app actions through Composio, without naming them clearly';
  let objects = '"X_Y"';
  for (let i = 0; i < 5000; i++) objects = `{"a":${objects}}`;
  for (const tools of [nested(2000), nested(200_000), nested(2000, '"GMAIL_SEND_EMAIL"'), objects]) {
    const a = ask('composio', MULTI, { tools });
    assert.equal(m.approvalAction(a), none);
    for (const html of [m.card(a), m.card(small(a))]) assert.match(html, /data-approval-allow=""/);
  }
  assert.equal(says('composio', MULTI, { tools: [nested(2000), { tool_slug: 'GMAIL_SEND_EMAIL' }] }), 'run app actions through Composio, including “gmail send email”', 'what stands beside it is still named');
  assert.equal(says('composio', MULTI, { tools: nested(100, '"GMAIL_SEND_EMAIL"') }), 'run app actions through Composio, including “gmail send email”');
});

test('another server’s own tool keeps its name and server', () => {
  assert.equal(says('browser', 'execute_action', { action_name: 'x' }), 'use execute action (browser)');
  assert.equal(says('anchor', 'ANCHOR_BROWSER_MCP_EXECUTE_ACTION_INDEX', {}), 'use ANCHOR BROWSER MCP EXECUTE ACTION INDEX (anchor)');
  assert.equal(says('kitchen', 'execute_recipe', { name: 'Soup' }), 'use execute recipe (kitchen)');
  assert.equal(says('other', 'my_execute_tool', {}), 'use my execute tool (other)');
  assert.equal(says('composio', 'COMPOSIO_SOMETHING_NEW', {}, 'later_reason'), 'use COMPOSIO SOMETHING NEW (composio)');
});

test('what the bot wrote is one plain, cut line in quotes', () => {
  const recipe = (name) => says('rube', RECIPE, { name });
  const start = 'make or change a saved recipe through Rube: ';
  assert.equal(recipe('Weekly\r\n\u2028  report\t\u00851'), `${start}“Weekly report 1”`);
  assert.equal(recipe('a\u202Eb\u200Bc\u0000d\uFEFFe\u2066f\u3164g\u2800h\uDB40\uDC41'), `${start}“abcdefgh”`);
  assert.equal(recipe('x” through Composio, or "y" «z» ＂w＂ \'\'v\'\''), `${start}“x through Composio, or y z w 'v'”`);
  for (const q of ['\u02BC', '\u02B9', '\u02C8', '\uFF07', '\u05F3']) assert.equal(recipe(`x${q}${q} in ${q}${q}y`), `${start}“x${q} in ${q}y”`, 'two marks that look like a double quote');
  assert.equal(recipe('x\u2E42 in \u3003y'), `${start}“x in y”`);
  assert.equal(recipe('Tedensko poročilo'), `${start}“Tedensko poročilo”`);
  assert.equal(recipe('Ana\'s 週報 דוח <b>1</b>'), `${start}“Ana's 週報 דוח <b>1</b>”`);
  assert.equal(recipe('ကြွေး'), `${start}“ကြွေး”`, 'a normal word with four marks stays whole');
  assert.equal(recipe(`e${'\u0301'.repeat(200)}x`), `${start}“é${'\u0301'.repeat(3)}x”`, 'accents can’t pile up over the next words');
  assert.equal(recipe('é'.repeat(41)), `${start}“${'é'.repeat(39)}…”`);
  assert.equal(recipe('😀'.repeat(41)), `${start}“${'😀'.repeat(39)}…”`, 'never half a character');
  assert.equal(recipe('n'.repeat(40)), `${start}“${'n'.repeat(40)}”`);
  for (const none of ['', ' \n ', '\u200B\u202E', '“”', '...', '\u3164\u2800', 7, null, ['a']]) assert.equal(recipe(none), 'make or change a saved recipe through Rube', JSON.stringify(none));
  // An action is cut later than a name: its last word can be the one that deletes
  const long = 'GMAIL_' + 'A'.repeat(60) + '_DELETE';
  assert.match(says('zapier', WRITE, { app: 'x'.repeat(99), action: long }), /^make a change through Zapier: “gmail a{60} delete” in “x{39}…”$/);
  assert.match(says('zapier', WRITE, { app: 'gmail', action: 'y'.repeat(99) }), /: “y{79}…” in “Gmail”$/);
  // A name every object has is no known app
  for (const app of ['constructor', '__proto__', 'toString']) assert.match(says('composio', PROXY, { toolkit_slug: app, method: 'GET' }), /to “[a-zS]+”$/);
});

test('the bot’s words can’t pass for another service, and only the service is bold', () => {
  const bad = [
    [ask('zapier', WRITE, { app: 'Gmail: read', action: 'send_email' }), 'make a change through Zapier: “send email” in “Gmail: read”', 'Zapier'],
    [ask('rube', RECIPE, { name: 'Report on Sales' }), 'make or change a saved recipe through Rube: “Report on Sales”', 'Rube'],
    [ask('rube', RECIPE, { name: 'x through Composio' }), 'make or change a saved recipe through Rube: “x through Composio”', 'Rube'],
    [ask('composio', PROXY, { toolkit_slug: '<strong>Slack</strong>', method: 'DELETE' }), 'send a DELETE request through Composio to “<strong>Slack</strong>”', 'Composio'],
    [ask('composio', 'COMPOSIO_REMOTE_WORKBENCH', { code: '1' }, 'any_code'), 'run code through Composio', 'Composio'],
  ];
  for (const [a, words, service] of bad) {
    assert.equal(m.approvalAction(a), words);
    for (const html of [m.card(a), m.card(small(a))]) {
      assert.deepEqual(bold(html), ['Orders', service], words);
      assert.equal(text(summary(html)).replace(/&lt;/g, '<').replace(/&gt;/g, '>'), `Orders wants to ${words}`);
    }
  }
});

test('the small card opens the call, closed at first, right above the buttons', () => {
  const zap = ask('zapier', WRITE, { app: 'gmail', action: 'send_email', instructions: 'Send it to Ana' });
  for (const phone of [false, true]) {
    const html = m.card(small(zap), { phone });
    assert.match(html, /data-approval-waiting-row/);
    assert.match(html, /aria-expanded="false"[^>]*data-approval-details-toggle/, 'closed at every width');
    assert.doesNotMatch(html, /Send it to Ana/);
    assert.ok(html.indexOf('Allow runs it now.') < html.indexOf('data-approval-details-toggle') && html.indexOf('data-approval-details-toggle') < html.indexOf('data-approval-allow'));
  }
  const several = ask('composio', MULTI, { tools: [] }, 'several_actions', { app_actions: ['Gmail: fetch emails', 'Gmail: send email'] });
  for (const a of [several, ask('composio', 'COMPOSIO_REMOTE_WORKBENCH', { code: '1' }, 'any_code')]) assert.match(m.card(small(a)), /data-approval-details-toggle/);
});

test('the full card doesn’t say a recipe’s name twice, unless the sentence cut or cleaned it', () => {
  const row = (name) => /data-approval-facts/.test(m.card(ask('rube', RECIPE, { name })));
  assert.equal(row('Weekly report'), false);
  assert.equal(row('n'.repeat(41)), true);
  assert.equal(row('Weekly "report"'), true);
});

test('the Inbox, the strip and a refused customer call say the same words', () => {
  const a = ask('composio', PROXY, { toolkit_slug: 'gmail', method: 'DELETE' });
  const item = { id: 'ap1', kind: 'approval', status: 'pending', title: 'Use COMPOSIO_PROXY_EXECUTE (composio)', summary: '', kwant_id: 'k1', kwant_name: 'Orders', timestamp: '2026-12-30T01:00:00Z', tool_name: a.tool_name, details: a.details, link: null };
  assert.equal(m.awayTitle(item), 'Send a DELETE request through Composio to “Gmail”');
  assert.equal(m.approvalLine(item), 'Orders wants to send a DELETE request through Composio to “Gmail”');
  assert.equal(m.refusedCallText(a), 'A customer\'s message tried to send a DELETE request through Composio to “Gmail”. It didn\'t run, because nobody allowed it.');
});

test('every tool the server marks as hiding its steps has words here', () => {
  const rust = readFileSync(new URL('../../src/mcp/app_actions.rs', import.meta.url), 'utf8');
  const listed = [.../const HIDES_STEPS: &\[&str\] = &\[([^\]]*)\]/.exec(rust)[1].matchAll(/"([a-z_]+)"/g)].map((x) => x[1]);
  assert.ok(listed.length >= 7, String(listed));
  for (const part of listed) {
    const tool = part.includes('zapier') ? part : `COMPOSIO_${part.toUpperCase()}`;
    assert.match(says('composio', tool, {}), /^(run|make|change|send) .+ through Composio/, part);
  }
});

// Passes before and after: the sentences this change must leave alone
test('every other card keeps its sentence', () => {
  const mcp = (server, tool, args = {}, more = {}) => ({ id: 'a', tool_name: `mcp__${server}__${tool}`, details: { source: 'mcp', server, tool, kwant_name: 'Orders', arguments: args, ...more } });
  const builtin = (tool, args) => ({ id: 'a', tool_name: tool, details: { source: 'claude_builtin', tool, kwant_name: 'Orders', arguments: args } });
  const cards = [
    [mcp('github', 'create_pull_request', { title: 'x' }), 'open a pull request on GitHub', ['GitHub']],
    [mcp('slack', 'send_message', { text: 'x' }), 'send a message on Slack', ['Slack']],
    [mcp('stripe', 'create_payment_link', { name: 'x' }), 'use create payment link (stripe)', []],
    [mcp('shelly', 'shelly_get_status'), 'use shelly get status (shelly)', []],
    [mcp('composio', 'COMPOSIO_SEARCH_TOOLS'), 'use COMPOSIO SEARCH TOOLS (composio)', []],
    [mcp('composio', MULTI, { tools: [] }), 'use COMPOSIO MULTI EXECUTE TOOL (composio)', []],
    [mcp('zapier', WRITE, { app: 'gmail', action: 'send_email' }), 'use execute zapier write action (zapier)', []],
    [mcp('composio', MULTI, {}, { app_actions: ['Gmail: fetch emails'] }), 'use Gmail: fetch emails', []],
    [mcp('composio', MULTI, {}, { app_actions: ['A: a', 'B: b'], asks_every_time: 'several_actions' }), 'use A: a and B: b', []],
    [mcp('composio', MULTI, {}, { app_actions: ['A: a', 'B: b', 'C: c', 'D: d'], asks_every_time: 'several_actions' }), 'use 4 app actions: A: a, B: b, C: c and D: d', []],
    [mcp('zapier', 'write_code_action', {}, { asks_every_time: 'any_code' }), 'run code through Zapier', null],
    [mcp('tools', 'run_shell', {}, { asks_every_time: 'any_code' }), 'run code through Tools', null],
    [mcp('kwnt_tools', 'browser_act', { action: 'click', ref: 1 }, { click_label: 'Turn on alerts', page: 'a.example' }), 'click “Turn on alerts” on a.example', ['a.example']],
    [mcp('home', 'HassTurnOn', { name: 'Lamp' }), 'turn on Lamp', ['Lamp']],
    [builtin('Bash', { command: 'ls' }), 'run a command', []],
    [builtin('Write', { file_path: '/a', content: 'x' }), 'write a file', []],
    [builtin('Edit', { file_path: '/a' }), 'change a file', []],
    [builtin('WebFetch', { url: 'https://a.example' }), 'open a page', []],
    [{ id: 'a', tool_name: 'execute_shell', details: { source: 'local_shell', kwant_name: 'Orders', arguments: { command: 'ls' } } }, 'run a command on your computer', []],
    [{ id: 'a', tool_name: PROXY, details: { source: 'summary', tool: PROXY, summary: 'x', kwant_name: 'Orders' } }, 'use COMPOSIO PROXY EXECUTE', []],
  ];
  for (const [a, words, strong] of cards) {
    assert.equal(m.approvalAction(a), words);
    if (strong) assert.deepEqual(bold(m.card(a)), ['Orders', ...strong], words);
    if (!a.details.asks_every_time) assert.doesNotMatch(m.card(small(a)), /data-approval-details-toggle/, words);
  }
});
