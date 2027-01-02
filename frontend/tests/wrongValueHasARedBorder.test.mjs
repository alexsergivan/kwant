// wrong-value-has-a-red-border: a red border means that what is typed or picked here is wrong. When sending or saving
// failed, only the words say so, and a screen reader isn't told the value is wrong either.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildRings, hasFocus, openRings, readRing } from './focusRingsPage.mjs';
import { redBorder, setTheme } from './fieldMistakePlaces.mjs';
import { answer, BACK, NOTNOW, SENT, TOOL_FINAL, TOOL_SAYS, WAYS, WRONG } from './wrongValuePlaces.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

/** In the page: marks what has the border, the field or the box around it, and says how the field looks. */
const look = ([at, box]) => {
  const e = document.querySelector(at);
  let b = e;
  if (box) for (b = e.parentElement; b && getComputedStyle(b).borderTopWidth === '0px'; ) b = b.parentElement;
  document.querySelector('[data-edge]')?.removeAttribute('data-edge');
  b.dataset.edge = '';
  return { invalid: e.getAttribute('aria-invalid') === 'true', focus: document.activeElement === e, width: getComputedStyle(b).borderTopWidth, shadow: /[1-9]px/.test(getComputedStyle(e).boxShadow) };
};
/** In the page: the two colours kwant's rings come in, the same violet from two names. */
const violets = () => ['var(--kw-focus)', 'rgb(var(--kw-sky-400))'].map((c) => { const e = document.body.appendChild(document.createElement('i')); e.style.color = c; const { color } = getComputedStyle(e); e.remove(); return color; });

const CSS_ID = (id) => id.replace(/[^\w-]/g, '\\$&');

describe('a wrong value has a red border', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildRings();
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  const on = async (view, width, use) => {
    const page = await openRings(browser, app, { view, width });
    try { await use(page); assert.deepEqual(page.errors, []); } finally { await page.context().close(); }
  };
  const isRed = async (page, { place, at, box, own, offset = '2px' }, width) => {
    await page.locator(`${at}[aria-invalid="true"]`).first().waitFor();
    await hasFocus(page, at, `${place}, ${width} px`);
    for (const theme of ['dark', 'light']) {
      await setTheme(page, theme);
      const where = `${place}, ${width} px, ${theme}`, now = await page.evaluate(look, [at, box]), ring = await page.evaluate(readRing, '[data-edge]');
      assert.deepEqual([now.focus, now.width, await page.evaluate(redBorder, at)], [true, '1px', 1], `${where}: red while you are in it`);
      if (own) assert.ok(now.shadow, `${where}: its ring`);
      else assert.deepEqual([ring.style, ring.width, ring.offset, ring.cut, (await page.evaluate(violets)).includes(ring.color)], ['solid', '2px', offset, [], true], `${where}: kwant's ring, whole (${ring.color})`);
      await page.evaluate(() => { globalThis.was = document.activeElement; was.blur(); });
      if (await page.locator(`${at}[aria-invalid="true"]`).count()) assert.equal(await page.evaluate(redBorder, at), 1, `${where}: red without the focus`);
      await page.evaluate(() => was.focus());
    }
  };

  for (const p of WRONG) {
    test(`${p.place}: a wrong value has a solid red border and kwant's ring, dark and light`, async () => {
      await Promise.all([390, 1440].map((width) => on(p.view, width, async (page) => {
        await page.keyboard.press('Tab');
        await p.open?.(page);
        for (const make of [p.wrong, p.refused].filter(Boolean)) { await make(page); await isRed(page, p, width); }
        if (p.fine) assert.deepEqual([await page.evaluate(redBorder, p.fine), await page.locator(p.fine).getAttribute('aria-invalid') === 'true'], [null, false], 'the other field is fine');
      })));
    });
    if (p.failed) test(`${p.place}: when a good value couldn't be sent or saved, only the words say so`, async () => {
      await on(p.view, 390, async (page) => {
        await p.open?.(page);
        await p.failed(page);
        const words = page.locator('[role="alert"]').filter({ hasText: p.says });
        await words.first().waitFor();
        await page.locator(p.at).first().focus();
        for (const theme of ['dark', 'light']) {
          await setTheme(page, theme);
          assert.deepEqual([(await page.evaluate(look, [p.at, p.box])).invalid, await page.evaluate(redBorder, p.at)], [false, null], `${p.place}, ${theme}`);
        }
      });
    });
  }

  for (const { place, view, at, open, path, go, more, never } of SENT) {
    test(`${place}: however sending a good value fails, the field stays plain and only the words say so`, async () => {
      await on(view, 390, async (page) => {
        await open?.(page);
        for (const [way, how] of Object.entries({ ...WAYS, ...more })) {
          await answer(page, path, how);
          const sent = page.waitForRequest((r) => r.method() !== 'GET');
          await go(page);
          await sent;
          const alert = page.locator('[role="alert"], [data-dv-link-form] [aria-live="polite"]').filter({ hasText: /\S/ }).first();
          await alert.waitFor();
          const said = await alert.innerText();
          if (never) assert.doesNotMatch(said, never, `${way}: the value isn't blamed`);
          assert.equal(await page.locator('[aria-invalid="true"]').count(), 0, `${way}: not marked for a screen reader`);
          for (const theme of ['dark', 'light']) { await setTheme(page, theme); assert.equal(await page.evaluate(redBorder, at), null, `${way}, ${theme}: plain`); }
          assert.match(await page.locator(at).first().getAttribute('aria-describedby') ?? (view === 'tool' ? 'x' : ''), /./, `${way}: the words belong to the field`);
          await page.locator(at).first().fill('');
        }
      });
    });
  }

  // suggested-tool-says-what-failed
  const toolSays = (page) => page.locator('form [role="alert"]').innerText();
  const tool = SENT.find((p) => p.view === 'tool');
  for (const { what, how, says } of TOOL_SAYS) {
    test(`a suggested tool, ${what}: the words say that`, async () => {
      await on('tool', 390, async (page) => {
        await answer(page, tool.path, how);
        // Without an answer Chromium, Firefox and Safari each have their own words for it.
        for (const browserSays of how ? [null] : [null, 'NetworkError when attempting to fetch resource.', 'Load failed']) {
          if (browserSays) await page.evaluate((m) => { window.fetch = async () => { throw new TypeError(m); }; }, browserSays);
          await tool.go(page);
          await page.locator('form [role="alert"]').waitFor();
          await page.locator('form [type="submit"]:text-is("Try again")').waitFor();
          assert.equal(await toolSays(page), `It didn’t install. ${says}`);
        }
      });
    });
  }

  // suggested-tool-reasons-in-kwants-words
  for (const { what, status, error } of TOOL_FINAL) {
    test(`a suggested tool, ${what}: only the reason, no "Try again", and the focus is on "Not now"`, async () => {
      await on('tool', 390, async (page) => {
        await answer(page, tool.path, { status, body: { error, retry: false } });
        await tool.go(page);
        await page.locator('form [role="alert"]').waitFor();
        assert.equal(await toolSays(page), `It didn’t install. ${error}`);
        assert.deepEqual(await page.locator('form button').allInnerTexts(), ['Not now']);
        assert.ok(await page.waitForFunction((at) => document.activeElement === document.querySelector(at), NOTNOW));
      });
    });
  }

  test('a suggested tool whose bot was deleted: Install and "Not now" both close the card and say so', async () => {
    for (const status of [404, 409]) for (const press of ['Install', 'Not now']) await on('tool', 390, async (page) => {
      await answer(page, '**/api/mcp/suggestions/s1/*', { status, body: { error: 'Other words, only for older pages.', retry: false, gone: true } });
      if (press === 'Install') await tool.go(page);
      else await page.locator(NOTNOW).press('Enter');
      await page.locator('form').waitFor({ state: 'detached' });
      assert.deepEqual([await page.locator('[role="status"]').innerText(), await page.locator('[role="alert"], button').count()], ['Not installed. The bot that suggested this tool no longer exists.', 0], `${status}, ${press}`);
    });
  });

  test('when "Not now" fails the card says what happened, not "dismiss" and not the browser\'s words', async () => {
    const ways = [[null, 'Couldn’t reach the server. Check your connection and try again.'], [{ status: 502, contentType: 'text/html', body: '<html>bad gateway</html>' }, '“Not now” wasn’t saved. Request failed (HTTP 502). You can try again.'], [{ status: 500, body: { error: 'It broke' } }, '“Not now” wasn’t saved. It broke. You can try again.']];
    await on('tool', 390, async (page) => {
      for (const [how, says] of ways) {
        await answer(page, '**/api/mcp/suggestions/s1/dismiss', how);
        await page.locator(NOTNOW).press('Enter');
        await page.locator('[role="alert"]', { hasText: says }).waitFor();
        assert.equal(await page.locator('[role="alert"]').innerText(), says);
      }
    });
  });

  test('a suggested tool installed or put away in another window: the card says so at once, without an error or another request', async () => {
    const settled = (over) => ({ status: 409, body: { error: 'This tool is settled.', retry: false, suggestion: { id: 's1', kwant_id: 'k1', server_id: null, last_error: null, message_id: 'm1', created_at: 'x', ...over } } });
    const cases = [[{ status: 'installed', server_id: 'srv' }, 'Ready. Ann can use it from its next reply.'], [{ status: 'dismissed' }, 'Not installed. Ann carries on without it.']];
    for (const [over, says] of cases) for (const press of ['Install', 'Not now']) await on('tool', 390, async (page) => {
      await answer(page, '**/api/mcp/suggestions/s1/*', settled(over));
      const sent = [];
      page.on('request', (r) => r.url().includes('/api/mcp/') && sent.push(r.url()));
      if (press === 'Install') await tool.go(page);
      else await page.locator(NOTNOW).press('Enter');
      await page.locator('form').waitFor({ state: 'detached' });
      assert.deepEqual([await page.locator('[role="status"]').innerText(), await page.locator('[role="alert"]').count(), sent.length], [says, 0, 1], press);
    });
  });

  test('a suggested tool with a field left blank only says which one to fill in', async () => {
    await on('tool', 390, async (page) => {
      await page.locator('form input[type="text"]').fill('ann');
      await page.locator('form input[type="password"]').fill(' ');
      await page.keyboard.press('Enter');
      await page.locator('form [role="alert"]').waitFor();
      assert.equal(await toolSays(page), 'It didn’t install. Fill in X-Key first.');
    });
  });

  test("a suggested tool: a refused key and a blank one are red with kwant's ring, the other field is plain, and a plain field shows the focus, dark and light", async () => {
    const SHOP = 'form input[type="text"]', KEY = 'form input[type="password"]';
    const violet = () => { const e = document.body.appendChild(document.createElement('i')); e.style.color = 'rgb(var(--kw-sky-500))'; const { color } = getComputedStyle(e); e.remove(); return color; };
    await Promise.all([390, 1440].map((width) => on('tool', width, async (page) => {
      const plain = async (at, why) => {
        await page.locator(at).focus();
        for (const theme of ['dark', 'light']) {
          await setTheme(page, theme);
          const where = `${why}, ${width} px, ${theme}`;
          assert.deepEqual([(await page.evaluate(look, [at])).invalid, await page.evaluate(redBorder, at)], [false, null], `${where}: plain`);
          assert.equal(await page.locator(at).evaluate((e) => getComputedStyle(e).borderTopColor), await page.evaluate(violet), `${where}: its border shows the focus`);
        }
      };
      await answer(page, tool.path, TOOL_SAYS.find((t) => /turned the key down/.test(t.what)).how);
      await tool.go(page);
      await isRed(page, { place: 'a refused key', at: KEY }, width);
      await plain(SHOP, 'the other field');
      await answer(page, tool.path, null);
      await tool.go(page);
      await page.locator('form [role="alert"]:has-text("reach the server")').waitFor();
      for (const at of [SHOP, KEY]) await plain(at, `${at} without a connection`);
      await page.locator(KEY).fill(' ');
      await page.keyboard.press('Enter');
      await isRed(page, { place: 'a blank key', at: KEY }, width);
      await page.locator(KEY).fill('key');
      await plain(KEY, 'the key once it is filled in');
    })));
  });

  /** Sends it, and answers only once the focus is where `meanwhile` leaves it. */
  const sendHeld = async (page, { path, how, ready }, send, meanwhile) => {
    let go;
    const held = new Promise((r) => { go = r; });
    await ready(page);
    await page.route(path, async (route) => { await held; return how ? route.fulfill({ status: how.status, contentType: 'application/json', body: JSON.stringify(how.body) }) : route.abort(); });
    const sent = page.waitForRequest((r) => r.method() !== 'GET');
    await send();
    await sent;
    await meanwhile();
    go();
    await page.locator('[role="alert"]').filter({ hasText: /\S/ }).first().waitFor();
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  };
  const has = (page, at) => page.evaluate((s) => document.activeElement === document.querySelector(s), at);
  const lost = (page) => page.waitForFunction(() => document.activeElement === document.body);

  for (const p of BACK) {
    test(`after a failed send the focus is back, by keyboard and by mouse: ${p.place}`, async () => {
      const ways = { 'Enter on the button': (page) => page.locator(p.press).press('Enter'), 'the mouse': (page) => page.locator(p.press).click(), ...(p.field && { 'Enter in the field': (page) => page.locator(p.field).press('Enter') }) };
      for (const [way, send] of Object.entries(ways)) await on(p.view, 390, async (page) => {
        await sendHeld(page, p, () => send(page), () => lost(page));
        assert.ok(await has(page, p.to), `${way}: on ${await page.evaluate(() => document.activeElement.outerHTML.slice(0, 120))}`);
      });
    });
  }

  test('after a failed send the focus stays where the person put it meanwhile, and nothing takes it when it was elsewhere', async () => {
    for (const p of BACK) await on(p.view, 1440, async (page) => {
      const away = p.away ?? '#away';
      if (!p.away) await page.evaluate(() => { const b = document.createElement('button'); b.id = 'away'; document.body.append(b); });
      await sendHeld(page, p, () => page.locator(p.press).press('Enter'), async () => { await lost(page); await page.locator(away).first().focus(); });
      assert.ok(await has(page, away), `${p.place}: moved meanwhile`);
    });
    const p = BACK.at(-1);
    await on(p.view, 1440, async (page) => {
      await sendHeld(page, p, () => page.evaluate(() => { document.activeElement.blur(); document.querySelector('form').requestSubmit(); }), () => lost(page));
      assert.ok(await page.evaluate(() => document.activeElement === document.body), 'it was not in the form');
    });
  });

  test("Composio's key: a refused one says so, and doesn't say Composio is already added", async () => {
    const key = WRONG.find((p) => p.view === 'connect-key');
    await on(key.view, 390, async (page) => {
      await key.wrong(page);
      assert.match(await page.locator('[data-sheet-error="1"]').innerText(), /^Composio didn't accept this key\. Copy your key again/);
    });
  });

  test('the base branch stays marked until it is changed itself, and Create waits for that', async () => {
    const base = WRONG.find((p) => p.place === "the base branch's name");
    await on(base.view, 1440, async (page) => {
      await base.open(page);
      await base.wrong(page);
      const marked = () => page.locator(`${base.at}[aria-invalid="true"]`).count(), create = page.locator('[data-wt-dialog="create"] [type="submit"]');
      assert.equal(await page.locator(`#${CSS_ID(await page.locator(base.at).getAttribute('aria-describedby'))}`).textContent(), 'That base branch doesn’t exist here.');
      await page.locator('[data-wt-branch-input]').fill('ann/prices-2');
      assert.deepEqual([await marked(), await create.isDisabled()], [1, true], 'another name for the new branch');
      await page.locator(base.at).fill('develop');
      assert.deepEqual([await marked(), await page.locator('[data-wt-base-error]').count(), await create.isDisabled()], [0, 0, false], 'another base');
    });
  });

  test('a default branch that is not on this computer: "From" says "Pick a branch", Create waits, and the branch picked is sent', async () => {
    await Promise.all([390, 1440].map((width) => on('branches', width, async (page) => {
      const sent = [];
      await page.route('**/dev/worktrees/branches*', (route) => route.fulfill({ contentType: 'application/json', body: JSON.stringify({ branches: [{ name: 'lin/worktree-routes', remote: false, checked_out_at: null }, { name: 'origin/main', remote: true, checked_out_at: null }] }) }));
      await page.route('**/api/spaces/sp1/dev/worktrees', (route) => { sent.push(route.request().postDataJSON()); return route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"no","code":"git_failed"}' }); });
      await WRONG.find((p) => p.place === 'the base branch from the list').open(page);
      const from = page.locator('select[data-wt-base]'), create = page.locator('[data-wt-dialog="create"] [type="submit"]'), preview = page.locator('[data-wt-preview]');
      const now = async () => [await from.evaluate((e) => e.selectedOptions[0].text), await from.getAttribute('aria-invalid'), await create.isDisabled()];
      await from.waitFor();
      assert.deepEqual(await now(), ['Pick a branch', null, true]);
      const [words, room] = await from.evaluate((e) => {
        const s = getComputedStyle(e), c = document.createElement('canvas').getContext('2d');
        c.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
        return [c.measureText('Pick a branch').width, e.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) - 20]; // 20: the arrow
      });
      assert.ok(words <= room, `${width} px: the words are whole, ${words} in ${room}`);
      assert.match(await preview.textContent(), /from …\)/);
      await page.locator('[data-wt-branch-input]').press('Enter');
      assert.deepEqual(sent, [], 'nothing is sent before a branch is picked');
      await from.selectOption('lin/worktree-routes');
      assert.deepEqual(await now(), ['lin/worktree-routes', null, false]);
      assert.match(await preview.textContent(), /from lin\/worktree-routes\)/);
      assert.deepEqual(await from.locator('option').allTextContents(), ['lin/worktree-routes']);
      await create.click();
      await page.locator('[data-wt-dialog-error]').waitFor();
      assert.deepEqual(sent, [{ team_id: 't-shop', branch: 'ann/prices', base: 'lin/worktree-routes' }]);
    })));
  });

  test('a letter\'s entry stays marked when another one is removed', async () => {
    await on('letter-amounts', 390, async (page) => {
      await page.locator('[aria-label="Amounts 2"]').press('Enter');
      await page.locator('[aria-label="Amounts 2"][aria-invalid="true"]').waitFor();
      await page.locator('[aria-label="Remove amounts 1"]').click();
      assert.deepEqual(await page.locator('[data-list] input').evaluateAll((all) => all.map((e) => [e.value, e.getAttribute('aria-invalid')])), [['99', 'true']]);
    });
  });

  test('"Repo to watch": after a failed save the field is plain and still shows the focus, and so does "Team" above it, dark and light', async () => {
    const repo = SENT.find((p) => p.view === 'repo-team');
    await Promise.all([390, 1440].map((width) => on(repo.view, width, async (page) => {
      await repo.open(page);
      await answer(page, repo.path, WAYS[500]);
      await repo.go(page);
      await page.locator('[data-dv-link-form] [aria-live="polite"]').filter({ hasText: /\S/ }).waitFor();
      for (const at of [repo.at, '[data-dv-team-pick]']) {
        if (at !== repo.at) await page.keyboard.press('Shift+Tab');
        for (const theme of ['dark', 'light']) {
          await setTheme(page, theme);
          const where = `${at}, ${width} px, ${theme}`, now = await page.evaluate(look, [at]), ring = await page.evaluate(readRing, at);
          assert.deepEqual([now.focus, now.invalid, await page.evaluate(redBorder, at)], [true, false, null], `${where}: plain, with the focus`);
          assert.deepEqual([ring.style, ring.width, ring.offset, ring.cut, (await page.evaluate(violets)).includes(ring.color)], ['solid', '2px', '2px', [], true], `${where}: kwant's ring, whole (${ring.color})`);
        }
      }
    })));
  });

  test('the "Team" picker above "Repo to watch" on a phone is 44 px high, like the field under it; on a desktop it keeps its 34 px', async () => {
    await Promise.all([320, 390, 1440].map((width) => on('repo-team', width, async (page) => {
      await page.locator('[data-dv-norepo-action]').first().focus();
      await page.keyboard.press('Enter');
      await page.locator('[data-dv-team-pick]').waitFor();
      const heights = await Promise.all(['[data-dv-team-pick]', '[data-dv-link-form] input'].map(async (at) => (await page.locator(at).boundingBox()).height));
      assert.deepEqual(heights, width < 640 ? [44, 44] : [34, 34], `${width} px`);
    })));
  });
});
