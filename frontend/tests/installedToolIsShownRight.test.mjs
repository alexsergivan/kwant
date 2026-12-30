// installed-tool-is-shown-right: a chat that already shows an installed tool said "Removed in Settings" about a second one
// you had just installed in another window, until the chat was opened again: its list of tools was older than the install.
// Two windows of the real app on one stand-in server.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const card = (id, title, status, server_id) => ({
  kind: 'mcp_suggestion', suggestion_id: id, kwant_id: 'art', registry_name: `io.example/${id}`, version: '1.0.0', title, description: '', reason: 'For the shop.',
  repository_url: null, transport: 'http', url: `https://${id}.example/mcp`, command: null, args: [], package: null, runs_on_your_computer: false,
  fixed_env: [], fixed_headers: [], inputs: [], status, server_id, last_error: null,
});
const says = (id, text, sec, meta = null) => ({ id, channel_id: null, direct_kwant_id: 'art', thread_id: null, sender_role: 'kwant', sender_id: 'art', text, created_at: at(sec), meta: meta && JSON.stringify(meta) });
const row = (id, status = 'connected') => ({ id: `mcp:${id}`, kind: 'mcp', name: id, status });
const READY = 'Ready. GameArt can use it from its next reply.';
const REMOVED = 'Removed in Settings. GameArt carries on without it.';
const SIGN_IN = 'Installed. Sign in to Notes so GameArt can use it.';

describe('a tool you just installed never says "Removed"', { skip: !findChrome() && 'no Chrome or Chromium here', concurrency: 2 }, () => {
  let browser, app;
  before(async () => {
    [browser, app] = await Promise.all([chromium.launch({ executablePath: findChrome(), args: ['--no-sandbox'] }), buildApp()]);
  });
  after(() => browser?.close());

  /** A stand-in server: Tasks is installed, Notes is suggested. `notes` is how Notes is listed once it's installed. */
  const standIn = (notes = row('notes')) => {
    const connections = [row('tasks')], windows = [];
    const suggestion = (status, server_id) => ({ id: 'notes', kwant_id: 'art', status, server_id, last_error: null, message_id: 'm-notes', created_at: at(200), card: card('notes', 'Notes', status, server_id) });
    const messages = [says('m-tasks', 'Suggests a tool', 300, card('tasks', 'Tasks', 'installed', 'tasks')), says('m-notes', 'Suggests a tool', 200, card('notes', 'Notes', 'pending', null))];
    const api = server({ turns: [], more: { '/api/channels/art/messages': messages, '/api/connections': { connections }, '/api/mcp/suggestions': [suggestion('pending', null)] } });
    const live = (event) => Promise.all(windows.map(({ page }) => page.evaluate((e) => window.liveStreams.forEach((s) => s.onmessage?.({ data: JSON.stringify(e) })), event)));
    /** The install as the server does it: the tool is saved, every window hears of it, and then Install gets its answer. */
    const install = async (route) => {
      connections.push(notes);
      messages[1].meta = JSON.stringify(card('notes', 'Notes', 'installed', 'notes'));
      api['/api/mcp/suggestions'] = [suggestion('installed', 'notes')];
      await live({ type: 'mcp_suggestion_updated', data: { suggestion: suggestion('installed', 'notes') } });
      await route?.fulfill({ contentType: 'application/json', body: JSON.stringify({ suggestion: suggestion('installed', 'notes'), server: { id: 'notes' }, test: { ok: true }, oauth_required: notes.status === 'needs_sign_in' }) });
    };
    /** Opens the chat in one more window. `reads` counts its lists of tools; `list` answers one its own way. */
    const open = async () => {
      const page = await openApp(browser, app, { width: 1280, chat: 'art', api });
      const w = { page, reads: 0, list: null, line: (id) => page.locator(`[data-message-id="m-${id}"] [role="status"]`) };
      await w.line('tasks').getByText(READY).waitFor();
      await page.waitForLoadState('networkidle');
      await page.route(/\/api\/connections(\?|$)/, async (route) => {
        w.reads += 1;
        if (w.list) await w.list(route, w.reads);
        else await route.fallback();
      });
      await page.route('**/api/mcp/suggestions/notes/install', install);
      // Every line the card has had, also one that is there for a single frame.
      await page.evaluate(() => {
        window.lines = [];
        const look = () => {
          const line = document.querySelector('[data-message-id="m-notes"] [role="status"]')?.textContent.trim();
          if (line && window.lines.at(-1) !== line) window.lines.push(line);
        };
        look();
        new MutationObserver(look).observe(document.body, { subtree: true, childList: true, characterData: true });
      });
      w.lines = async () => (await page.evaluate(() => window.lines)).filter((l) => !/^(Only you|Installing)/.test(l));
      windows.push(w);
      return w;
    };
    return { api, connections, live, install, open };
  };
  const pressInstall = (w) => w.page.locator('[data-message-id="m-notes"] button:text-is("Install")').click();
  /** Waits until the card says `text`; else fails with what it says instead. */
  const shows = async (w, id, text) => {
    await w.line(id).getByText(text).waitFor({ timeout: 10000 }).catch(() => {});
    assert.equal((await w.line(id).textContent()).trim(), text);
  };
  const settle = (w) => w.page.evaluate(() => new Promise((done) => requestAnimationFrame(() => setTimeout(done, 200))));
  const openSettings = async (w) => {
    await w.page.locator('[data-space-settings-open]').click();
    await w.page.locator('[data-space-settings]').waitFor();
  };
  const closeSettings = async (w) => {
    await w.page.keyboard.press('Escape');
    await w.page.locator('[data-space-settings]').waitFor({ state: 'detached' });
  };

  test('installed in another window: it says Ready at once, after one new read of the list', async () => {
    const s = standIn(), here = await s.open(), other = await s.open();
    await pressInstall(other);
    await shows(here, 'notes', READY);
    await settle(here);
    assert.deepEqual([await here.lines(), here.reads], [[READY], 1]);
    await shows(here, 'tasks', READY);
  });

  test('the window where Install is pressed: the live update comes before the answer, and it never says "Removed"', async () => {
    const s = standIn(), here = await s.open();
    await pressInstall(here);
    await shows(here, 'notes', READY);
    await settle(here);
    assert.deepEqual(await here.lines(), [READY]);
  });

  test('installed in another window and it needs a sign-in: it says so, with the button', async () => {
    const s = standIn(row('notes', 'needs_sign_in')), here = await s.open();
    await s.install();
    await shows(here, 'notes', SIGN_IN);
    await here.page.locator('[data-message-id="m-notes"] button:text-is("Sign in")').waitFor();
    assert.ok(!(await here.lines()).includes(REMOVED), String(await here.lines()));
  });

  test('the list answers late, and one asked for before the install answers in between: never "Removed"', async () => {
    const s = standIn(), here = await s.open(), held = [];
    here.list = (route) => { held.push({ route, connections: [...s.connections] }); };
    const release = async (n) => {
      await held[n].route.fulfill({ contentType: 'application/json', body: JSON.stringify({ connections: held[n].connections }) });
      await settle(here);
    };
    await openSettings(here);
    await closeSettings(here);
    const older = held.length;
    assert.ok(older > 0, 'closing Settings asks for the list');
    await s.install();
    await shows(here, 'notes', READY);
    for (let n = 0; n < older; n++) await release(n);
    assert.deepEqual(await here.lines(), [READY], 'after the older list');
    assert.ok(held.length > older, 'the install asks for the list again');
    for (let n = older; n < held.length; n++) await release(n);
    assert.deepEqual(await here.lines(), [READY], 'after the new one');
  });

  test('the list fails after the install: never "Removed"', async () => {
    const s = standIn(), here = await s.open();
    here.list = (route) => route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' });
    await s.install();
    await shows(here, 'notes', READY);
    await settle(here);
    assert.deepEqual([await here.lines(), here.reads], [[READY], 1]);
    await shows(here, 'tasks', READY);
  });

  test('guard: a tool that was really removed in Settings still says so', async () => {
    const s = standIn(), here = await s.open();
    await s.install();
    await openSettings(here);
    s.connections.splice(0, 2);
    await closeSettings(here);
    await shows(here, 'tasks', REMOVED);
    await shows(here, 'notes', REMOVED);
  });

  test('guard: ten ordinary messages cause no new read of the list, and closing Settings does', async () => {
    const s = standIn(), here = await s.open();
    for (let n = 1; n <= 10; n++) await s.live({ type: 'message_added', data: { message: says(`plain${n}`, `Message ${n}`, 100 - n) } });
    await here.page.getByText('Message 10', { exact: true }).first().waitFor();
    await settle(here);
    assert.equal(here.reads, 0);
    await openSettings(here);
    await closeSettings(here);
    await settle(here);
    assert.ok(here.reads > 0);
  });
});
