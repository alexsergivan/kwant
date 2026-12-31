// The cards that ask where to keep a token, a login or a link, in a real browser with a made-up server and fake tokens:
// one sentence for a locked Bitwarden, a keyboard ring you can tell from the first button, and one button that leads.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { buildPage, chrome } from './routinesPage.mjs';
import { standStill } from './standStill.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const ENTRY = `
import { createRoot } from 'react-dom/client';
import { SetupSheet } from './src/components/TelegramCard';
import { telegramApi, parseStatus } from './src/telegram';
import { ArchivedSpacesModal } from './src/components/Spaces';
import { OffConfirm } from './src/components/ApprovalsSetting';
import { ExposedBanner } from './src/components/PasswordStorePanel';
import { applyAppearance } from './src/appearance';
const q = new URLSearchParams(location.search), noop = () => {};
localStorage.setItem('kwant_theme', q.get('theme'));
applyAppearance(); document.documentElement.dataset.theme = q.get('theme');
window.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };
const passwords = { status: { store: 'local', locked: false, local_count: 2, bitwarden: null, approvals_off: true, exposed: true, risk_accepted: false }, problem: null, reload: noop, set: noop };
const VIEWS = {
  telegram: () => <SetupSheet status={parseStatus({ state: 'off' })} api={telegramApi} start="token" onStatus={noop} onClose={noop} />,
  restore: () => <ArchivedSpacesModal onClose={noop} onRestored={noop} />,
  others: () => <div className="p-4 space-y-4"><OffConfirm title="Turn off approvals?" busy={false} onCancel={noop} onConfirm={noop} passwords={passwords} /><ExposedBanner store={passwords} /></div>,
};
const View = VIEWS[q.get('view')];
createRoot(document.getElementById('root')).render(<div className="kw-canvas h-screen w-screen text-zinc-100 overflow-y-auto font-sans"><View /></div>);
`;
const LOCAL = { store: 'local', locked: false, local_count: 0, bitwarden: null, approvals_off: true, exposed: false, risk_accepted: false };
const LOCKED = { ...LOCAL, store: 'bitwarden', locked: true, bitwarden: { server_url: 'https://vault.bitwarden.com', email: 'demo@example.com', login: 'password', unlocked: false } };
const UNLOCKED = { ...LOCKED, locked: false, bitwarden: { ...LOCKED.bitwarden, unlocked: true } };
const ASKS = { error: 'this server’s built-in password store only takes passwords while every space and bot asks first', needs_bitwarden: true, can_accept: true };
const paste = async (page) => { await page.locator('[data-tg-token]').fill('123456:FAKE-token-for-tests-only'); await page.locator('[data-tg-check]').click(); };
/** `first`: what the page reads until the token is sent; `store`: what is true from then on. */
const CARDS = {
  'before the token': { view: 'telegram', store: LOCAL, at: '[data-save-first-save]' },
  'before the token, Bitwarden locked': { view: 'telegram', store: LOCKED, at: '[data-save-first-bitwarden]', says: '[data-save-first]' },
  'at the save': { view: 'telegram', first: { ...LOCAL, approvals_off: false }, store: LOCAL, go: paste, at: '[data-needs-bitwarden-save]' },
  'at the save, Bitwarden locked': { view: 'telegram', first: UNLOCKED, store: LOCKED, go: paste, at: '[data-needs-bitwarden] button', says: '[data-needs-bitwarden]' },
  'restoring a space': { view: 'restore', store: { ...LOCAL, local_count: 2 }, go: (page) => page.getByRole('button', { name: 'Restore' }).click(), at: '[data-restore-save]' },
  others: { view: 'others', store: LOCAL, at: '[data-exposed] [data-move-first] button' },
};

describe('save cards', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildPage(ENTRY); // first: a browser left open by a failed build would keep the run waiting
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  const html = readFileSync(`${root}index.html`, 'utf8').replace(/<script type="module"[^>]*><\/script>/, '<link rel="stylesheet" href="/app.css"><script src="/app.js"></script>');
  const fonts = `${root}src/assets/fonts/`;
  const on = async (card, use) => {
    const { view, store, first = store, go, at } = CARDS[card], errors = [];
    let sent = false;
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, reducedMotion: 'reduce', locale: 'en-US' });
    try {
      const page = await context.newPage();
      page.setDefaultTimeout(20000);
      page.on('pageerror', (e) => errors.push(e.message));
      await page.route('**/*', (route) => {
        const { pathname: path } = new URL(route.request().url()), file = path.split('/').pop();
        const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
        if (path === '/') return route.fulfill({ contentType: 'text/html', body: html });
        if (path === '/app.js') return route.fulfill({ contentType: 'text/javascript', body: app.js });
        if (path === '/app.css') return route.fulfill({ contentType: 'text/css', body: app.css });
        if (file.endsWith('.woff2') && readdirSync(fonts).includes(file)) return route.fulfill({ contentType: 'font/woff2', body: readFileSync(fonts + file) });
        if (path === '/api/passwords/store') return json(sent ? store : first);
        if (path === '/api/connections/telegram/token') return (sent = true), store.locked ? json({ error: { code: 'vault_locked', message: 'Unlock your saved passwords first, then try again.' } }, 423) : json(ASKS, 409);
        if (path === '/api/spaces/spc_old') return json({ ...ASKS, local_count: 2 }, 409);
        if (path === '/api/spaces') return json([{ id: 'spc_old', name: 'Old projects', icon: 'box', color: null, archived_at: '2026-10-01T00:00:00Z', counts: { bots: 2, ready_accounts: 1 } }]);
        return json([]);
      });
      await page.goto(`http://localhost/?${new URLSearchParams({ theme: 'dark', view })}`, { waitUntil: 'commit' });
      await go?.(page);
      await page.locator(at).first().waitFor();
      await page.evaluate(() => document.fonts.ready);
      await page.mouse.move(0, 0);
      await use(page, at);
      assert.deepEqual(errors, []);
    } finally { await context.close(); }
  };

  const dress = (page, theme) => page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);

  for (const card of ['before the token, Bitwarden locked', 'at the save, Bitwarden locked'])
    test(`${card}: the sentence fits a token, a login and a link`, () => on(card, async (page) => {
      const said = await page.locator(`${CARDS[card].says} p`).first().textContent();
      assert.equal(said.trim(), 'Bitwarden is locked. Unlock it to save there.');
    }));

  /** From the left edge of the control with focus outwards: the button, 1 px out (the gap), 3 px out (the ring), and how
   *  far apart they are, as contrast. Read from a picture of the page. */
  const measure = async (page, at) => {
    const ring = await standStill(page, () => {
      const e = document.activeElement, s = getComputedStyle(e), { x, y, width, height } = e.getBoundingClientRect();
      return { style: s.outlineStyle, width: s.outlineWidth, offset: s.outlineOffset, box: { x, y, width, height } };
    });
    assert.ok(await page.locator(at).first().evaluate((e) => e === document.activeElement), 'the first button has the focus');
    const png = (await page.screenshot()).toString('base64');
    return { ...ring, ...(await page.evaluate(async ({ png, box }) => {
      const img = new Image(); img.src = `data:image/png;base64,${png}`; await img.decode();
      const c = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }).getContext('2d'); c.drawImage(img, 0, 0);
      const px = (out) => [...c.getImageData(Math.round((box.x - out) * devicePixelRatio), Math.round((box.y + box.height / 2) * devicePixelRatio), 1, 1).data].slice(0, 3);
      const lin = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4), light = ([r, g, b]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b) + 0.05;
      const apart = (a, b) => Math.round((Math.max(light(a), light(b)) / Math.min(light(a), light(b))) * 100) / 100;
      const [button, gap, line] = [px(-4), px(1), px(3)];
      return { button, gap, line, lineToGap: apart(line, gap), gapToButton: apart(gap, button), lineToButton: apart(line, button) };
    }, { png, box: ring.box })) };
  };
  const RINGS = Object.keys(CARDS).filter((card) => card !== 'others');
  for (const card of RINGS)
    test(`${card}: the ring on the first button stands apart from it, dark and light, at 390 and 1440 px`, (t) => on(card, async (page, at) => {
      for (const width of [390, 1440]) for (const theme of ['dark', 'light']) {
        await page.setViewportSize({ width, height: 900 });
        await dress(page, theme);
        await page.locator(at).first().focus();
        await page.keyboard.press('Shift+Tab'); // from the keyboard, as a ring shows only then
        await page.keyboard.press('Tab');
        const m = await measure(page, at), where = `${width} px, ${theme}`;
        t.diagnostic(`${where}: ring to gap ${m.lineToGap}, gap to button ${m.gapToButton}, ring to button ${m.lineToButton}; button ${m.button}, gap ${m.gap}, ring ${m.line}`);
        assert.deepEqual([m.style, m.width, m.offset], ['solid', '2px', '2px'], where);
        assert.ok(m.lineToGap >= 3 && m.gapToButton >= 3, `${where}: ring to gap ${m.lineToGap}, gap to button ${m.gapToButton}`);
      }
    }));

  const LOOK = (e) => { const s = getComputedStyle(e); return { fill: s.backgroundColor, border: `${s.borderTopWidth} ${s.borderTopColor}`, ink: s.color, weight: s.fontWeight }; };
  test('restoring a space: Use Bitwarden is outlined, as on the card before the token, and as high as the first button', async () => {
    const looks = async (page, button) => {
      const seen = {};
      for (const theme of ['dark', 'light']) { await dress(page, theme); seen[theme] = await standStill(page, `() => (${LOOK})(document.querySelector('${button}'))`); }
      return seen;
    };
    let want;
    await on('before the token', async (page) => { want = await looks(page, '[data-save-first-bitwarden]'); });
    await on('restoring a space', async (page, at) => {
      const use = '[data-restore-accept-risk] [data-move-first] button', high = (sel) => page.locator(sel).evaluate((e) => Math.round(e.getBoundingClientRect().height));
      assert.deepEqual(await looks(page, use), want);
      assert.equal(await high(use), await high(at));
    });
  });

  test('the two other places: moving the passwords to Bitwarden stays the violet button', () => on('others', async (page) => {
    const violet = await page.evaluate(() => `rgb(${getComputedStyle(document.documentElement).getPropertyValue('--kw-sky-500').trim().split(/\s+/).join(', ')})`);
    const fills = await page.locator('[data-move-first] button').evaluateAll((all) => all.map((e) => getComputedStyle(e).backgroundColor));
    assert.deepEqual(fills, [violet, violet]);
  }));
});
