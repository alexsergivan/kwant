import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const s = await loadBundled(`export * from './src/mcpSuggestions';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { McpSuggestionCard } from './src/components/McpSuggestionCard';
  export const render = (props) => renderToStaticMarkup(React.createElement(McpSuggestionCard, props));
`);

const httpMeta = (over = {}) => ({
  kind: 'mcp_suggestion', suggestion_id: 's1', kwant_id: 'k1', registry_name: 'io.example/echo', version: '1.2.0',
  title: 'Echo', description: 'Repeats what you send.', reason: 'You asked me to echo things.',
  repository_url: 'https://github.com/example/echo', transport: 'http', url: 'https://echo.example/mcp',
  command: null, args: [], package: null, runs_on_your_computer: false, fixed_env: [], fixed_headers: [],
  inputs: [{ name: 'Authorization', kind: 'header', description: 'Your Echo key', required: true, secret: true, template: 'Bearer {api_key}', placeholder: null }],
  status: 'pending', server_id: null, last_error: null, ...over,
});
const stdioMeta = (over = {}) =>
  httpMeta({
    transport: 'stdio', url: null, command: 'npx', args: ['-y', '@example/echo-mcp@1.2.0'], package: 'npm @example/echo-mcp@1.2.0',
    runs_on_your_computer: true, fixed_env: ['LOG_LEVEL'],
    inputs: [{ name: 'ECHO_KEY', kind: 'env', description: 'Key', required: true, secret: true, template: null, placeholder: null },
             { name: 'ECHO_REGION', kind: 'env', description: '', required: false, secret: false, template: null, placeholder: 'eu' }],
    ...over,
  });
const noop = async () => ({});
const props = (meta, over = {}) => ({
  meta: s.parseSuggestionMeta(meta), messageId: 'm1', kwantName: 'Scout', kwantId: 'k1',
  onInstall: noop, onDismiss: async () => {}, onSignIn: async () => {}, ...over,
});

test('card meta parses from a string or object and ignores other kinds', () => {
  const m = s.parseSuggestionMeta(JSON.stringify(httpMeta()));
  assert.equal(m.title, 'Echo');
  assert.equal(m.inputs[0].template, 'Bearer {api_key}');
  assert.equal(s.parseSuggestionMeta({ kind: 'ask_user', question_id: 'q' }), null);
  assert.equal(s.parseSuggestionMeta('nope'), null);
  assert.equal(s.parseSuggestionMeta({ kind: 'mcp_suggestion' }), null, 'needs an id and a name');
  assert.equal(s.parseSuggestionMeta(httpMeta({ status: 'weird' })).status, 'pending');
  assert.equal(s.parseSuggestionMeta(httpMeta({ inputs: [{ name: 'X', kind: 'cookie' }, 3] })).inputs.length, 0);
});

test('registry links are only clickable when they are http(s)', () => {
  assert.equal(s.parseSuggestionMeta(httpMeta({ repository_url: 'javascript:alert(1)' })).repository_url, null);
  assert.equal(s.parseSuggestionMeta(httpMeta({ repository_url: 'not a url' })).repository_url, null);
  assert.equal(s.safeLink('https://github.com/x'), 'https://github.com/x');
});

test('the live record wins; a finished suggestion never goes back to pending', () => {
  const m = s.parseSuggestionMeta(httpMeta());
  const live = { id: 's1', kwant_id: 'k1', status: 'installed', server_id: 'srv', last_error: null, message_id: 'm1', created_at: 'x' };
  assert.equal(s.suggestionView(m, live).status, 'installed');
  assert.equal(s.suggestionView(m, { ...live, id: 'other' }).status, 'pending');
  let map = s.applySuggestion({}, live);
  map = s.applySuggestion(map, { ...live, status: 'pending' });
  assert.equal(map.s1.status, 'installed');
  map = s.applySuggestion({}, { ...live, status: 'installing' });
  map = s.applySuggestion(map, { ...live, status: 'pending', last_error: 'bad key' });
  assert.equal(map.s1.last_error, 'bad key', 'a failed install returns to pending with its error');
});

test('a template asks only for the key; the body carries what was typed, trimmed', () => {
  const [auth] = s.parseSuggestionMeta(httpMeta()).inputs;
  const l = s.inputLabel(auth);
  assert.equal(l.label, 'API key');
  assert.match(l.note, /Bearer <api key>/);
  assert.deepEqual(s.installPayload([auth], { 'header:Authorization': '  abc ' }), { body: { headers: { Authorization: 'abc' } }, missing: [] });
  assert.deepEqual(s.installPayload([auth], {}).missing, ['API key']);
  const env = s.parseSuggestionMeta(stdioMeta()).inputs;
  assert.deepEqual(s.installPayload(env, { 'env:ECHO_KEY': 'k', 'env:ECHO_REGION': ' ' }).body, { env: { ECHO_KEY: 'k' } }, 'blank optional fields are left out');
  assert.equal(s.inputLabel(env[0]).label, 'ECHO_KEY');
  assert.equal(s.humanizeSlot('accessToken'), 'Access token');
  assert.equal(s.templateSlot('{a} {b}'), null, 'several slots: typed as is');
});

test('http card: online service, the address, a password field for the key, Install and Not now', () => {
  const html = ui.render(props(httpMeta()));
  assert.match(html, /Scout<\/span> suggests a tool/);
  assert.match(html, /Online service/);
  assert.doesNotMatch(html, /Runs on your computer/);
  assert.match(html, /Installing connects to:/);
  assert.match(html, /https:\/\/echo\.example\/mcp/);
  assert.match(html, /You asked me to echo things\./);
  assert.match(html, /type="password"[^>]*autoComplete="new-password"|autoComplete="new-password"[^>]*type="password"/);
  assert.match(html, />API key</);
  assert.match(html, />Install</);
  assert.match(html, />Not now</);
  assert.match(html, /href="https:\/\/github\.com\/example\/echo"[^>]*rel="noopener noreferrer"/);
});

test('stdio card: "Runs on your computer" with the exact command; optional fields say so', () => {
  const html = ui.render(props(stdioMeta()));
  assert.match(html, /Runs on your computer/);
  assert.match(html, /Installing runs this command:/);
  assert.match(html, /npx -y @example\/echo-mcp@1\.2\.0/);
  assert.match(html, /Also sets: LOG_LEVEL/);
  assert.match(html, /\(optional\)/);
  assert.match(html, /type="text"[^>]*placeholder="eu"/);
});

test('a failed install keeps the form and offers to try again', () => {
  const html = ui.render(props(httpMeta({ last_error: "The server didn't start: transport error: HTTP 401 Unauthorized (sign in to this server from the Tools screen)" })));
  assert.match(html, /role="alert"[^>]*>.*It didn’t install\. The server turned down the key\. Check it and try again\./s);
  assert.doesNotMatch(html, /Tools screen|transport error/);
  assert.match(html, />Try again</);
  assert.match(html, /type="password"/, 'the field is still there');
});

test('only the key is marked when the tool\'s server turned it down; when it couldn\'t be sent or started, no field is', () => {
  const fields = (last_error) => {
    const inputs = [{ name: 'X-Shop', kind: 'header', required: true, secret: false }, { name: 'X-Key', kind: 'header', required: true, secret: true }];
    return [...ui.render(props(httpMeta({ last_error, inputs }))).matchAll(/<input[^>]*>/g)].map(([tag]) => /aria-invalid="true"/.test(tag));
  };
  assert.ok(readFileSync(new URL('../../src/server/mcp_suggest.rs', import.meta.url), 'utf8').includes('"The server didn\'t start: '), 'the server still says it this way');
  assert.deepEqual(fields("The server didn't start: transport error: HTTP 401 Unauthorized"), [false, true]);
  assert.deepEqual(fields('X-Shop must be one line of at most 8192 characters'), [true, false], 'kwant names the field');
  for (const failed of ["The server didn't start: timed out", 'Failed to fetch', 'Request failed (HTTP 502).', 'forbidden']) assert.deepEqual(fields(failed), [false, false], failed);
  assert.match(ui.render(props(httpMeta({ last_error: 'forbidden' }))), /It didn’t install\. forbidden\./, "kwant's own 403 isn't about the key");
});

test('after a reload the card says the same: only a value that can be the reason is worth a check', () => {
  const says = (last_error, over = {}) => ui.render(props(httpMeta({ last_error, inputs: [{ name: 'X-Shop', kind: 'header', required: true, secret: false }], ...over }))).match(/It didn’t install\. ([^<]*)</)[1].replaceAll('&#x27;', "'");
  assert.equal(says("The server didn't start: timed out"), "The server didn't start: timed out. Check what you typed and try again.");
  assert.equal(says('X-Shop is required'), 'X-Shop is required. Check what you typed and try again.');
  assert.equal(says('an MCP server with that name already exists'), 'an MCP server with that name already exists. You can try again.');
  assert.equal(says("The server didn't start: timed out.", { inputs: [] }), "The server didn't start: timed out. You can try again.");
});

test('failure wording: a refused key is named; other errors keep their detail', () => {
  const inputs = [{ name: 'X-Key', kind: 'header', required: true, secret: true }];
  const raw = "The server didn't start: transport error: HTTP 401 Unauthorized (sign in to this server from the Tools screen)";
  assert.equal(s.failureText(raw, inputs), 'The server turned down the key. Check it and try again.');
  assert.equal(s.failureText("The server didn't start: connection refused", inputs), "The server didn't start: connection refused. Check what you typed and try again.");
});

test("the server's reasons are kwant's sentences, and only a reason that names a field starts with its name", () => {
  const rust = (f) => readFileSync(new URL(f, import.meta.url), 'utf8').split('#[cfg(test)]')[0];
  const suggest = rust('../../src/server/mcp_suggest.rs'), routes = suggest.slice(suggest.lastIndexOf('async fn load('));
  const said = [...suggest.slice(suggest.indexOf('fn bot_gone('), suggest.indexOf('fn bot_gone(') + 250).matchAll(/"error": "([^"]+)"/g), ...routes.matchAll(/"((?:\\"|[^"\\\n])*[a-z] (?:\\"|[^"\\\n])*)"/g)].map((x) => x[1]).filter((t) => !/^(unknown error|suggested MCP server)/.test(t));
  assert.ok(said.length >= 8, `${said.length}: the reasons are found`);
  for (const t of said) assert.match(t, /^(The server didn't start: |(?!.*\b(?:server|agent|suggestion is)\b)[A-Z])/, t);
  const resolve = rust('../../src/mcp/registry.rs').split('pub fn resolve(')[1].split('pub fn fill_template')[0];
  const reasons = [...resolve.matchAll(/format!\("([^"]+)"/g)].map((x) => x[1]);
  assert.equal(reasons.length, 4);
  for (const t of reasons) assert.match(t, /^(\{\} |This tool )/, t);
});

test("when the server says another try can't help, the card doesn't offer one; without that it reads as before", async () => {
  const gone = 'The bot that suggested this tool no longer exists.';
  assert.equal(s.failureText(gone, [], false), gone);
  assert.equal(s.failureText(gone, []), `${gone} You can try again.`);
  const refused = (answer) => Promise.reject(Object.assign(new Error('no'), { answer }));
  const shown = [], show = (now) => shown.push(now.status);
  assert.deepEqual(await s.sendSuggestion(Promise.resolve(1), show), { res: 1 });
  assert.deepEqual(await s.sendSuggestion(refused({ retry: false }), show), { error: 'no', retry: false });
  assert.deepEqual(await s.sendSuggestion(refused({ retry: false, gone: true }), show), { gone: true });
  for (const answer of [undefined, null, {}, { retry: true }, { suggestion: null }, { suggestion: { id: 's1', status: 'pending' } }]) assert.deepEqual(await s.sendSuggestion(refused(answer), show), { error: 'no' });
  assert.deepEqual(shown, []);
  for (const status of ['installed', 'dismissed', 'installing']) assert.deepEqual(await s.sendSuggestion(refused({ retry: false, suggestion: { id: 's1', status } }), show), {});
  assert.deepEqual(shown, ['installed', 'dismissed', 'installing']);
});

test('installing, installed, needs sign-in and dismissed states', () => {
  const installing = ui.render(props(httpMeta({ status: 'installing' })));
  assert.match(installing, /Installing and testing…/);
  assert.match(installing, /disabled=""/);

  const ready = ui.render(props(httpMeta({ status: 'installed', server_id: 'srv' })));
  assert.match(ready, /Ready\. Scout can use it from its next reply\./);
  assert.doesNotMatch(ready, /type="password"|>Install</);

  const signIn = ui.render(props(httpMeta({ status: 'installed', server_id: 'srv' }), { serverState: 'needs_sign_in' }));
  assert.match(signIn, /Sign in to Echo so Scout can use it/);
  assert.match(signIn, />Sign in</);

  const no = ui.render(props(httpMeta({ status: 'dismissed' })));
  assert.match(no, /Not installed\. Scout carries on without it\./);
  assert.doesNotMatch(no, /<form/);
});
