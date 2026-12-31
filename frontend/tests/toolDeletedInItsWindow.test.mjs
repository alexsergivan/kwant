// a-tool-deleted-in-its-window-is-no-longer-ready: you opened the tools window from a chat, deleted a tool there and closed
// the window, and the card in that chat still said "Ready" until the chat was opened again. The real app on a stand-in server.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server, showPanel } from './realApp.mjs';

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const card = (id, title, status = 'installed') => ({
  kind: 'mcp_suggestion', suggestion_id: id, kwant_id: 'art', registry_name: `io.example/${id}`, version: '1.0.0', title, description: '', reason: 'For the shop.',
  repository_url: null, transport: 'http', url: `https://${id}.example/mcp`, command: null, args: [], package: null, runs_on_your_computer: false,
  fixed_env: [], fixed_headers: [], inputs: [], status, server_id: status === 'installed' ? id : null, last_error: null,
});
const says = (id, sec, meta) => ({ id: `m-${id}`, channel_id: null, direct_kwant_id: 'art', thread_id: null, sender_role: 'kwant', sender_id: 'art', text: 'Suggests a tool', created_at: at(sec), meta: meta && JSON.stringify(meta) });
const row = (id) => ({ id: `mcp:${id}`, kind: 'mcp', name: id, status: 'connected', used_by: [] });
const tool = (id) => ({ id, name: id, transport: 'http', command: null, args: [], url: `https://${id}.example/mcp`, env: {}, headers: {}, enabled: true, timeout_secs: 60, created_at: at(900), disabled_for_kwants: [] });
const composio = { id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: true, can_connect: false, connection_id: 'cmp', enabled: true, logins_stored: 'composio', warning: '', add: '/api/connections/composio' };
const READY = 'Ready. GameArt can use it from its next reply.';
const REMOVED = 'Removed in Settings. GameArt carries on without it.';

describe('a tool deleted in the tools window is no longer "Ready" in the chat behind it', { skip: !findChrome() && 'no Chrome or Chromium here', concurrency: 2 }, () => {
  let browser, app;
  before(async () => {
    [browser, app] = await Promise.all([chromium.launch({ executablePath: findChrome(), args: ['--no-sandbox'] }), buildApp()]);
  });
  after(() => browser?.close());

  /** The chat with a card per tool in `cards`, and the tools Tasks and Files on the server. */
  const open = async (cards = [card('tasks', 'Tasks'), card('files', 'Files')]) => {
    const connections = [row('tasks'), row('files')], tools = [tool('tasks'), tool('files')];
    const messages = cards.length ? cards.map((c, n) => says(c.suggestion_id, 300 - n, c)) : [says('talk', 300, null)];
    const api = server({ turns: [], more: {
      '/api/channels/art/messages': messages, '/api/connections': { connections, catalog: [composio] }, '/api/mcp/servers': tools, '/api/kwants/art/mcp-servers': { server_ids: ['tasks', 'files'] },
      '/api/connections/composio/apps': { apps: [{ slug: 'gmail', name: 'Gmail', tools_count: 61 }], can_connect: false, warning: '' },
    } });
    const page = await openApp(browser, app, { width: 1280, chat: 'art', api });
    const s = { page, connections, messages, api, reads: 0, fails: false, line: (id) => page.locator(`[data-message-id="m-${id}"] [role="status"]`) };
    for (const c of cards) await s.line(c.suggestion_id).waitFor();
    await showPanel(page, true);
    await page.locator('[data-panel-tabbtn="tools"]').click();
    await page.locator('[data-manage-servers]').waitFor();
    await page.waitForLoadState('networkidle');
    // The cards' own reads: the sidebar's count asks with ?stored=1.
    await page.route((url) => url.pathname === '/api/connections' && !url.search, async (route) => {
      s.reads += 1;
      if (s.fails) await route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' });
      else await route.fallback();
    });
    await page.route('**/api/mcp/servers/*', async (route) => {
      const id = new URL(route.request().url()).pathname.split('/').pop();
      if (route.request().method() !== 'DELETE') return route.fallback();
      for (const list of [connections, tools]) list.splice(list.findIndex((x) => x.name === id), 1);
      return route.fulfill({ status: 204 });
    });
    // Every line a card has had, also one that is there for a single frame.
    await page.evaluate(() => {
      window.lines = {};
      const look = () => document.querySelectorAll('[data-message-id] [role="status"]').forEach((el) => {
        const had = (window.lines[el.closest('[data-message-id]').dataset.messageId] ??= []), line = el.textContent.trim();
        if (line && had.at(-1) !== line) had.push(line);
      });
      look();
      new MutationObserver(look).observe(document.body, { subtree: true, childList: true, characterData: true });
    });
    s.lines = (id) => page.evaluate((m) => window.lines[m], `m-${id}`);
    return s;
  };
  const openTools = async ({ page }) => {
    await page.locator('[data-manage-servers]').click();
    await page.locator('[data-server-card="files"]').waitFor();
  };
  const deleteTasks = async ({ page }) => {
    await page.locator('[data-server-card="tasks"]').getByRole('button', { name: 'Delete tasks' }).click();
    await page.locator('[data-server-card="tasks"]').getByRole('button', { name: 'Delete', exact: true }).click();
    await page.locator('[data-server-card="tasks"]').waitFor({ state: 'detached' });
  };
  const closeTools = async ({ page }) => {
    await page.keyboard.press('Escape');
    await page.locator('#mcp-title').waitFor({ state: 'detached' });
  };
  /** Waits until the card says `text`; else fails with what it says instead. */
  const shows = async (s, id, text) => {
    await s.line(id).getByText(text).waitFor({ timeout: 10000 }).catch(() => {});
    assert.equal((await s.line(id).textContent()).trim(), text);
  };
  const settle = ({ page }) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => setTimeout(done, 200))));
  /** Waits until the list was asked for, so a slow computer isn't taken for a missing read. */
  const read = async (s) => {
    for (const end = Date.now() + 10000; !s.reads; await new Promise((r) => setTimeout(r, 20))) assert.ok(Date.now() < end, 'closing the window asks for the list');
    await settle(s);
  };

  test('deleted, window closed: the card says "Removed" after one read, and the other tool stays "Ready"', async () => {
    const s = await open();
    await openTools(s);
    await deleteTasks(s);
    assert.equal(s.reads, 0, 'nothing is read while the window is open');
    await closeTools(s);
    await shows(s, 'tasks', REMOVED);
    await settle(s);
    assert.deepEqual([await s.lines('tasks'), await s.lines('files'), s.reads], [[READY, REMOVED], [READY], 1]);
  });

  test('deleted, and the window left for Plugins & MCPs: back in the chat the card says "Removed"', async () => {
    const s = await open();
    await openTools(s);
    await deleteTasks(s);
    await s.page.getByRole('button', { name: 'Add server' }).click();
    await s.page.locator('[data-add-tool] input').first().fill('gmail');
    await s.page.locator('[data-add-tool] [data-row-key="app-gmail"] [data-row-action]').click();
    await s.page.locator('#mcp-title').waitFor({ state: 'detached' });
    await s.line('tasks').waitFor({ state: 'detached' });
    await s.page.locator('[data-bot-row="art"] button').first().click();
    await s.line('tasks').waitFor();
    await shows(s, 'tasks', REMOVED);
    await shows(s, 'files', READY);
  });

  test('the list fails after the window closes: never "Removed"', async () => {
    const s = await open();
    await openTools(s);
    s.fails = true;
    await closeTools(s);
    await read(s);
    assert.deepEqual([await s.lines('tasks'), await s.lines('files'), s.reads], [[READY], [READY], 1]);
  });

  test('a tool installed while the window is open: "Ready" at once and after closing, never "Removed"', async () => {
    const s = await open([card('tasks', 'Tasks'), card('notes', 'Notes', 'pending')]);
    await openTools(s);
    s.connections.push(row('notes'));
    s.messages[1].meta = JSON.stringify(card('notes', 'Notes'));
    const suggestion = { id: 'notes', kwant_id: 'art', status: 'installed', server_id: 'notes', last_error: null, message_id: 'm-notes', created_at: at(200), card: card('notes', 'Notes') };
    await s.page.evaluate((e) => window.liveStreams.forEach((x) => x.onmessage?.({ data: JSON.stringify(e) })), { type: 'mcp_suggestion_updated', data: { suggestion } });
    await shows(s, 'notes', READY);
    await read(s);
    s.reads = 0;
    await closeTools(s);
    await read(s);
    assert.deepEqual([(await s.lines('notes')).slice(1), await s.lines('tasks'), s.reads], [[READY], [READY], 1]);
  });

  test('guard: a chat without an installed tool asks for nothing when the window closes', async () => {
    const s = await open([]);
    await openTools(s);
    await closeTools(s);
    await settle(s);
    assert.equal(s.reads, 0);
  });
});
