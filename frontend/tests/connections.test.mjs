// Connections (docs/connections.md): the helpers and calls behind Plugins & MCPs. The page itself is in
// pluginsPage.test.mjs; Composio's own card is in composioTile.test.mjs.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const m = await loadBundled(`export * from './src/connections';`);
const WARNING = "Composio keeps your app sign-ins on Composio's servers, not in kwnt's vault, and your bots' tool calls through it pass through Composio.";
test('every status has words, not just a colour', () => {
  for (const s of ['connected', 'needs_sign_in', 'limited', 'error', 'off', 'locked', 'unknown', 'new_thing']) assert.ok(m.statusBadge(s).label);
  assert.equal(m.statusBadge('weird').label, 'Not checked');
});

test('used-by reads as a sentence and stays short', () => {
  const b = (n) => Array.from({ length: n }, (_, i) => ({ id: `k${i}`, name: `Bot${i}` }));
  assert.equal(m.usedByText(b(1), 'connected'), 'Bot0');
  assert.equal(m.usedByText(b(3), 'connected'), 'Bot0, Bot1 and Bot2');
  assert.equal(m.usedByText(b(6), 'connected'), 'Bot0, Bot1 and 4 more');
  assert.equal(m.usedByText([], 'off'), 'No bot while it’s off');
  assert.equal(m.usedByText([], 'connected'), 'No bot uses it');
});

test('only https composio.dev addresses are accepted, and the key is optional', () => {
  assert.equal(m.isComposioUrl('https://backend.composio.dev/v3/mcp/abc/mcp?user_id=1'), true);
  assert.equal(m.isComposioUrl('https://composio.dev/x'), true);
  assert.equal(m.isComposioUrl('http://backend.composio.dev/x'), false);
  assert.equal(m.isComposioUrl('https://composio.dev.evil.example/x'), false);
  assert.equal(m.isComposioUrl('https://evilcomposio.dev/x'), false);
  assert.ok('error' in m.composioBody('', '', false));
  assert.ok('error' in m.composioBody('https://example.com/mcp', 'k', false));
  assert.deepEqual(m.composioBody(' https://backend.composio.dev/m ', '', false), { url: 'https://backend.composio.dev/m', enabled: false });
  assert.deepEqual(m.composioBody('https://backend.composio.dev/m', ' key ', true), { url: 'https://backend.composio.dev/m', api_key: 'key', enabled: true });
  assert.match(m.composioErrorText(new m.ConnectionsError('x', 409)), /already added/);
});

test('a key Composio turned down keeps the server\'s words; "already added" has the same code, but isn\'t the key\'s fault', () => {
  const rust = readFileSync(new URL('../../src/server/connections.rs', import.meta.url), 'utf8');
  const added = rust.match(/"(Composio is already added\.[^"]*)", "replace_key"/)[1];
  const no = (text, action = 'replace_key', status = 409) => new m.ConnectionsError(text, status, action);
  assert.deepEqual([m.composioKeyRefused(no('No to this key.')), m.composioErrorText(no('No to this key.'))], [true, 'No to this key.']);
  assert.equal(m.composioKeyRefused(no(added)), false);
  assert.match(m.composioErrorText(no(added)), /already added\. Change it under Other things/);
  assert.equal(m.composioKeyRefused(no('Try again in a minute.', 'try_again', 502)), false);
});

const apps = [
  { slug: 'gmail', name: 'Gmail', description: 'Read and send mail.', logo: null, tools_count: 23, no_auth: false },
  { slug: 'hackernews', name: 'Hacker News', description: '', logo: null, tools_count: 4, no_auth: true },
];

test('the search and connect calls go to kwnt, never straight to Composio', async () => {
  const prev = globalThis.fetch;
  const seen = [];
  globalThis.fetch = async (url, init = {}) => {
    seen.push([String(url), init.method]);
    return new Response(JSON.stringify(String(url).endsWith('/connect') ? { redirect_url: 'https://connect.composio.dev/x', warning: WARNING } : { apps, can_connect: true, warning: WARNING }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  };
  try {
    assert.equal((await m.connectionsApi.searchComposioApps('g mail&x')).apps.length, 2);
    assert.equal((await m.connectionsApi.connectComposioApp('gmail')).redirect_url, 'https://connect.composio.dev/x');
  } finally {
    globalThis.fetch = prev;
  }
  assert.deepEqual(seen, [
    ['/api/connections/composio/apps?q=g%20mail%26x', 'GET'],
    ['/api/connections/composio/apps/gmail/connect', 'POST'],
  ]);
});

const noop = () => {};

test('Add a tool is Find a tool over the built-in grid, with Add by address, and never says MCP', async () => {
  const cat = await loadBundled(`
    import React from 'react';
    import { renderToStaticMarkup } from 'react-dom/server.browser';
    import { AddToolPicker } from './src/components/McpServersModal';
    export const render = (props) => renderToStaticMarkup(React.createElement(AddToolPicker, props));
  `);
  const api = { list: async () => ({ connections: [], catalog: [] }), apps: async () => ({ apps: [] }), addKey: noop, replaceKey: noop, connect: noop, directory: async () => null };
  const html = cat.render({ onPick: noop, onCustom: noop, onDirectory: noop, onChooseBots: noop, findApi: api });
  assert.ok(html.includes('placeholder="Find a tool, like gmail, stripe or a database"'));
  assert.ok(html.includes('All built-in tools') && html.includes('data-builtin-grid'));
  assert.ok(html.includes('Add by address') && html.includes('Paste a command or web address from any tool’s instructions.'));
  assert.ok(!/MCP|Custom server|server URL|connector/.test(html.replace(/<[^>]+>/g, ' ')), 'no MCP words on the main path');
});
