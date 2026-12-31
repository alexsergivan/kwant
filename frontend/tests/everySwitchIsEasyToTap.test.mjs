// every-switch-is-easy-to-tap: on a phone the last eight on/off switches react in at least 44 x 44 px around what you see,
// without reaching another button, link or switch. Real taps on the real screens in a real browser: jsdom has no layout.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildSwitches, openSwitches } from './switchesPage.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const PHONES = [320, 390, 639];
const WIDER = [640, 1440];
/** Taps, in px from the middle of the track you see. `on`: near each edge of the area, where the switch must react. `off`:
 *  outside it, where it must not. With nothing else near, Chrome itself gives a tap up to 9 px beside a button to that
 *  button, so `off` is past that too; beside another button there is no such help. */
const ROW = { on: [[0, -21], [0, 21], [-29, 0], [29, 0]], off: [[0, -34], [0, 34], [-42, 0]], track: [36, 20], edge: { right: 13 } };
// More room to the right than to the left, where the name can have an icon that Chrome would rather pick.
const SKILL = { on: [[0, -21], [0, 21], [-17, 0], [25, 0]], off: [[-24, 0]], track: [32, 18], edge: { right: 11 }, wide: [32, 18] };
// The word beside it reacts too. More room above than below: Test connection can wrap to right under it.
const TOOL = { on: [[0, -26], [0, 16], [-21, 0], [21, 0]], off: [[0, -40], [-34, 0], [0, 34]], track: [32, 18], edge: { left: 15 }, wide: [null, 18] };
const TOOLS_ROW = { on: [[0, -20], [0, 20], [-180, 0], [26, 0]], track: [32, 18], edge: { right: 13 }, wide: [null, 34] };
const tool = (id) => ['PUT', `/api/mcp/servers/${id}`], ownSkill = (id) => ['PATCH', `/api/skills/${id}`];
const PLACES = [
  { place: 'UI sounds', view: 'general', switches: [{ name: 'UI sounds', ...ROW, off: [[0, -34], [-42, 0]] }] },
  { place: 'Vibration', view: 'general', switches: [{ name: 'Vibration', says: 'A short buzz when you send', ...ROW, off: [[0, 34], [-42, 0]] }] },
  { place: 'Bots can use their own tools', view: 'bots', switches: [{ name: 'Bots can use their own tools', says: 'Delegating to each other', ...ROW }] },
  { place: 'Show nudges', view: 'notifications', switches: [{ name: 'Show nudges', says: 'A short note at the top', ...ROW }] },
  { place: 'Use This machine', view: 'space', switches: [{ name: 'Use This machine', ...ROW }] },
  { place: 'a skill', view: 'skills', switches: [
    { name: 'orders: on', off_: 'orders: off', asks: ownSkill('short'), ...SKILL }, { name: 'post-the-offer: on', off_: 'post-the-offer: off', asks: ownSkill('shown'), ...SKILL },
    { name: 'weekly-price-list-for-every-shop-and-market: on', off_: 'weekly-price-list-for-every-shop-and-market: off', asks: ownSkill('long'), ...SKILL },
    { name: 'tidy-inbox: off', off_: 'tidy-inbox: on', asks: ownSkill('sleeping'), ...SKILL }] },
  { place: 'a tool server', view: 'tools', switches: [
    { name: 'Pause Files', off_: 'Turn on Files', asks: tool('files'), ...TOOL }, { name: 'Pause Shop', off_: 'Turn on Shop', asks: tool('shop'), ...TOOL },
    { name: 'Turn on Calendar', off_: 'Pause Calendar', asks: tool('calendar'), ...TOOL }] },
  { place: "a bot's tools", view: 'picker', switches: [{ name: 'Files', ...TOOLS_ROW, off: [[0, -34]] }, { name: 'Shop', ...TOOLS_ROW, off: [[0, 26]] }] },
];

/** In the page: the switch, the track you see, the area a tap reaches it in, its card, and what else that area meets. */
async function look({ names, measure }) {
  const box = (e) => { const { left, top, right, bottom, width, height } = e.getBoundingClientRect(); return { left, top, right, bottom, width, height }; };
  const nameOf = (e) => e.getAttribute('aria-label') ?? (e.getAttribute('aria-labelledby') ? document.getElementById(e.getAttribute('aria-labelledby')).textContent : e.textContent.trim());
  const seen = (e) => e.getClientRects().length > 0;
  const switches = [...document.querySelectorAll('[role="switch"]')].filter(seen), sw = switches.find((e) => names.includes(nameOf(e)));
  if (!sw) throw new Error(`no switch called ${names.join(' or ')}, only ${switches.map(nameOf).join(', ')}`);
  sw.scrollIntoView({ block: 'center' });
  for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r)); // a tap right after a scroll can land where things were
  const track = [sw, ...sw.querySelectorAll('span')].find((e) => { const b = box(e); return (b.width === 36 && b.height === 20) || (b.width === 32 && b.height === 18); });
  const t = box(track), x = (t.left + t.right) / 2, y = (t.top + t.bottom) / 2, whole = sw.closest('label') ?? sw;
  // What a tap elsewhere would change: the other switches, folds, dialogs and fields.
  const rest = JSON.stringify([switches.filter((e) => e !== sw).map((e) => [nameOf(e), e.getAttribute('aria-checked')]), [...document.querySelectorAll('[aria-expanded]')].map((e) => e.getAttribute('aria-expanded')), document.querySelectorAll('[role="dialog"], [role="alertdialog"]').length, document.querySelectorAll('button, input, textarea').length]);
  const tap = { x, y, track: t, on: sw.getAttribute('aria-checked') === 'true', rest };
  if (!measure) return tap;
  const hits = (dx, dy) => { const e = document.elementFromPoint(x + dx, y + dy); return !!e && whole.contains(e); };
  const reach = (dx, dy) => { let n = 0; while (n < 700 && hits(dx * (n + 0.5), dy * (n + 0.5))) n += 0.5; return n; };
  const area = { left: x - reach(-1, 0), right: x + reach(1, 0), top: y - reach(0, -1), bottom: y + reach(0, 1) };
  const card = box(sw.closest('ul.divide-y') ?? sw.closest('li, div.rounded-xl')), dialog = sw.closest('[role="dialog"]') ?? document;
  const others = [...dialog.querySelectorAll('button, a, input, summary, label, [role="switch"]')].filter((e) => e !== sw && e !== whole && seen(e));
  return {
    ...tap, area: { ...area, width: area.right - area.left, height: area.bottom - area.top },
    edge: { left: t.left - card.left, right: card.right - t.right }, leaves: area.top < card.top - 0.5 || area.bottom > card.bottom + 0.5 || area.left < card.left - 0.5 || area.right > card.right + 0.5,
    meets: others.filter((e) => { const o = box(e); return o.left < area.right - 0.5 && o.right > area.left + 0.5 && o.top < area.bottom - 0.5 && o.bottom > area.top + 0.5; }).map(nameOf),
    // Everything else in its card, pressed 1 px inside its upper, lower and left edge.
    lost: others.filter((e) => e.tagName === 'BUTTON' && (sw.closest('li, div.rounded-xl') ?? dialog).contains(e)).filter((e) => { const o = box(e); return ![[(o.left + o.right) / 2, o.top + 1], [(o.left + o.right) / 2, o.bottom - 1], [o.left + 1, (o.top + o.bottom) / 2]].every(([px, py]) => e.contains(document.elementFromPoint(px, py))); }).map(nameOf),
  };
}

describe('every on/off switch on a phone', { skip, concurrency: 4 }, () => {
  let browser, app;
  const opened = {};
  /** Runs `use` on one place's own page, after whatever else runs there: the places go side by side. */
  const on = (place, kind, use) => {
    const key = `${place.place}, ${kind}`, last = (opened[key] ??= openSwitches(browser, app, { view: place.view, width: kind === 'phone' ? 390 : 1440, touch: kind === 'phone' || place.place === 'Vibration' }));
    const turn = last.then(async (page) => { await use(page); return page; });
    opened[key] = turn.catch(() => last);
    return turn;
  };
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildSwitches(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(async () => {
    let errors;
    // Also when a page didn't open: a browser left open keeps this file from ever ending.
    try { errors = (await Promise.all(Object.values(opened))).flatMap((p) => p.errors); } finally { await browser?.close(); }
    assert.deepEqual(errors, []);
  });

  const size = async (page, width) => {
    await page.setViewportSize({ width, height: 900 });
    await frames(page);
  };
  const frames = (page) => page.evaluate(async () => { for (let i = 0; i < 3; i++) await new Promise((r) => requestAnimationFrame(r)); });
  const names = (s) => [s.name, s.off_ ?? s.name];
  const read = (page, s, measure = false) => page.evaluate(look, { names: names(s), measure });
  /** Waits for the switch to turn, then a little longer: a tap that counted twice would turn it back. */
  const turned = async (page, s, on) => {
    await page.waitForFunction(({ names, on }) => [...document.querySelectorAll(`[role="switch"][aria-checked="${on}"]`)].some((e) => names.includes(e.getAttribute('aria-label') ?? document.getElementById(e.getAttribute('aria-labelledby'))?.textContent ?? e.textContent.trim())), { names: names(s), on }, { timeout: 1000 }).catch(() => {});
    return read(page, s);
  };
  /** One press by `press`: exactly this switch turns, once, and nothing else happens. */
  const once = async (page, s, at, press) => {
    const was = await read(page, s);
    page.sent.length = 0;
    await press(was);
    const now = await turned(page, s, !was.on);
    assert.deepEqual({ on: now.on, sent: page.sent, rest: now.rest }, { on: !was.on, sent: s.asks ? [[...s.asks, !was.on]] : [], rest: was.rest }, at);
  };

  // One kind of check after the other, so the tests that run side by side are on different pages.
  for (const place of PLACES) {
    test(`${place.place}: a tap near each edge of its area turns it once and does nothing else`, () => on(place, 'phone', async (page) => {
      for (const width of PHONES) {
        await size(page, width);
        // Four taps, so it ends as it began.
        for (const s of place.switches) for (const [dx, dy] of s.on) await once(page, s, `${width} px, ${s.name}, ${dx} / ${dy} px from its middle`, (at) => page.touchscreen.tap(at.x + dx, at.y + dy));
      }
    }));
  }

  for (const place of PLACES) {
    test(`${place.place}: reacts in at least 44 x 44 px, inside its card, and meets nothing else`, () => on(place, 'phone', async (page) => {
      for (const width of PHONES) {
        await size(page, width);
        for (const s of place.switches) {
          const { x, y, area, meets, leaves, lost } = await read(page, s, true);
          assert.ok(area.width >= 43.5 && area.height >= 43.5, `${width} px, ${s.name}: ${area.width} x ${area.height} px`);
          assert.deepEqual({ meets, leaves, lost }, { meets: [], leaves: false, lost: [] }, `${width} px, ${s.name}`);
          // Chrome gives a tap near two things to the one it finds closer, so a real tap right at the edge beside the name or above
          // Test connection. Twice, so it ends as it began.
          const edge = { skills: [area.left + 1 - x, 0], tools: [0, area.bottom - 1 - y] }[place.view];
          if (edge) for (let i = 0; i < 2; i++) await once(page, s, `${width} px, ${s.name}, 1 px inside its area`, (at) => page.touchscreen.tap(at.x + edge[0], at.y + edge[1]));
        }
      }
    }));
  }

  for (const place of PLACES) {
    test(`guard: ${place.place}: a tap outside the area switches nothing`, () => on(place, 'phone', async (page) => {
      for (const width of PHONES) {
        await size(page, width);
        for (const s of place.switches) for (const [dx, dy] of s.off) {
          const was = await read(page, s), at = `${width} px, ${s.name}, ${dx} / ${dy} px from its middle`;
          page.sent.length = 0;
          await page.touchscreen.tap(was.x + dx, was.y + dy);
          await frames(page);
          const now = await read(page, s);
          assert.deepEqual([now.on, JSON.parse(now.rest)[0]], [was.on, JSON.parse(was.rest)[0]], at);
          // Right below a tool server's switch is Test connection, when it wraps. It may be pressed; no server may turn on or off.
          assert.deepEqual(page.sent.filter(([method, path]) => method !== 'POST' || !path.endsWith('/test')), [], at);
        }
      }
    }));
  }

  for (const place of PLACES) {
    test(`guard: ${place.place}: the space bar, and the word beside a tool server's switch, turn it once`, () => on(place, 'phone', async (page) => {
      await size(page, 390);
      for (const s of place.switches) for (let i = 0; i < 2; i++) {
        await once(page, s, `space bar on ${s.name}`, async () => { await page.getByRole('switch', { name: names(s)[i], exact: true }).focus(); await page.keyboard.press('Space'); });
      }
      if (place.view === 'tools') for (const s of place.switches) for (let i = 0; i < 2; i++) await once(page, s, `the word beside ${s.name}`, async () => { const { area, y } = await read(page, s, true); await page.touchscreen.tap(area.right - 4, y); });
    }));
  }

  for (const place of PLACES) {
    test(`guard: ${place.place}: the switch you see has its size, its place, its name and what it says, at every width`, async () => {
      const same = (widths) => async (page) => {
        for (const width of widths) {
          await size(page, width);
          for (const s of place.switches) {
            const { track, edge, area } = await read(page, s, true), [side, px] = Object.entries(s.edge)[0], sw = page.getByRole('switch', { name: s.name, exact: true });
            assert.deepEqual([track.width, track.height, Math.round(edge[side])], [...s.track, px], `${width} px, ${s.name}`);
            assert.equal(await sw.count(), 1, s.name);
            const says = await sw.evaluate((e) => (e.getAttribute('aria-describedby') ? document.getElementById(e.getAttribute('aria-describedby')).textContent.trim() : ''));
            assert.ok(s.says ? says.startsWith(s.says) : says === '', `${s.name}: ${says}`);
            // From 640 px a skill, a tool server and a row of a bot's tools react where they always did.
            if (width >= 640) for (const [i, want] of (s.wide ?? []).entries()) if (want !== null) assert.ok(Math.abs([area.width, area.height][i] - want) <= 1, `${width} px, ${s.name}: ${area.width} x ${area.height} px`);
          }
        }
      };
      await on(place, 'phone', same(PHONES));
      await on(place, 'desktop', same(WIDER));
    });
  }
});
