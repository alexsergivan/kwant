// A red button (delete a bot, revoke, stop) can be read, at rest and with the mouse on it, in both looks. A stronger red ground
// on hover took the words below 4.5 to 1 in light, just when a person decides whether to press. This finds every button with
// red words on a red ground, however faint, that changes on hover, also when the words and the ground stand in different
// strings, and puts a real mouse on each in a real browser with the app's own stylesheet. Red buttons without a ground at
// rest (outlined ones that only have hover:bg-bad/10) aren't measured here.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright-core';
import { buttonClasses } from './buttonClasses.mjs';
import { buildApp, findChrome } from './realApp.mjs';

const src = new URL('../src/', import.meta.url);
/** Red words on a red ground of any strength, with a hover of its own. */
const isRedButton = (classes) => classes.includes('text-bad') && (classes.includes('kw-hover-bad') || classes.includes('hover:bg-bad/25')
  || (classes.some((c) => /^bg-bad(-soft)?(\/|$)/.test(c)) && classes.some((c) => c.startsWith('hover:'))));
const found = new Map(); // the classes, sorted → the classes and the files they stand in
const add = (text, file) => {
  const classes = text.trim().split(/\s+/);
  if (!isRedButton(classes)) return;
  const key = [...classes].sort().join(' ');
  if (!found.has(key)) found.set(key, { classes: classes.join(' '), files: new Set() });
  found.get(key).files.add(file);
};
// What the buttons really get, their parts put together
const { buttons: pressed, cut } = buttonClasses();
for (const { classes, file } of pressed) add(classes, file);
// And every single string, for one that reaches its button in a way the first search can't follow; parts of one already found are left out
const known = [...found.values()].map((b) => new Set(b.classes.split(' ')));
const strings = (text) => [text, text.replace(/\$\{[^{}]*\}/g, ' ')].flatMap((t) => t.split(/["'`\n]|\$\{[^{}]*\}/));
for (const file of readdirSync(src, { recursive: true }).map((f) => f.replaceAll('\\', '/')).filter((f) => /\.tsx?$/.test(f)).sort()) for (const text of strings(readFileSync(new URL(file, src), 'utf8'))) if (!known.some((all) => text.trim().split(/\s+/).every((c) => all.has(c)))) add(text, file);
const buttons = [...found.values()].map((b) => ({ classes: b.classes, files: [...b.files].join(', ') }));

// This one has a fainter ground than bg-bad-soft at rest. That is fine only with exactly these classes, in this one file, on the
// near-white surface it stands on in light, measured in the app. Changed or used elsewhere it is held to every surface, like the
// others, as it is under the mouse. A new one takes bg-bad-soft.
const NEAR_WHITE = [{ // Roll back
  file: 'components/ReviewItemView.tsx', on: [248, 247, 252],
  classes: 'inline-flex items-center justify-center gap-1.5 rounded-xl px-3.5 min-h-[36px] max-md:min-h-[44px] text-meta font-semibold transition-colors kw-focus disabled:cursor-not-allowed border border-bad/40 bg-bad/[0.06] text-bad kw-hover-bad disabled:opacity-50',
}];
const ownSurface = ({ classes, files }) => NEAR_WHITE.find((n) => n.file === files && n.classes === classes)?.on;
// Buttons that were too low for a thumb: at least 44 px on a phone
const THUMB = ['ChatView', 'DelegationCard', 'EngineAccounts', 'ManageTeamModal', 'ThreadBar'].map((n) => `components/${n}.tsx`);

const over = ([r, g, b, a], under) => [r, g, b].map((v, i) => v * a + under[i] * (1 - a));
const lum = (c) => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
/** The least contrast between a button's words and its ground, on any of the app's surfaces. */
const worst = (look, surfaces) => Math.min(...surfaces.map((s) => {
  const ground = over(look.ground, s);
  return ratio(over(look.words, ground), ground);
}));

test('a red button is found when its words and its ground stand in different strings', () => {
  const dir = `${mkdtempSync(join(tmpdir(), 'red-buttons-'))}/`;
  try {
    writeFileSync(`${dir}shared.ts`, "export const red = 'text-bad font-medium';\nexport const TONES = { calm: 'text-ok', rose: 'bg-bad/8 hover:bg-bad/15' };\n");
    writeFileSync(`${dir}Page.tsx`, `import { red, TONES as tones } from './shared';
const ground = 'bg-bad/10 hover:bg-bad/20';
export const Page = ({ tone, sure }) => <>
  <button className={\`\${red} \${ground}\`}>shared</button>
  <button className={['text-bad',
    'bg-bad-soft hover:bg-bad/30'].join(' ')}>a list over two lines</button>
  <button className={\`px-2
    text-bad \${sure ? 'bg-bad/20 hover:bg-bad/30' : 'bg-raised'}\`}>a choice</button>
  <button className={\`\${red} \${tones[tone]}\`}>a colour list</button>
  <button className={red}>no ground</button>
  <p className="text-bad bg-bad/10">a label</p>
</>;
`);
    const lines = buttonClasses(dir).buttons.filter((b) => isRedButton(b.classes.split(' '))).map((b) => b.line);
    assert.deepEqual(lines, [4, 5, 7, 9]);
  } finally { rmSync(dir, { recursive: true }); }
});

test('"Confirm Delete?" answers the mouse like "Delete Team"', () => {
  const both = pressed.filter((b) => b.file === 'components/ManageTeamModal.tsx' && /(^| )bg-bad/.test(b.classes));
  assert.equal(both.length, 2);
  for (const { classes } of both) assert.match(classes, /(^| )kw-hover-bad( |$)/);
});

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
describe('red buttons with the mouse on them', { skip }, () => {
  let browser;
  const seen = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildApp('export {};'), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    await Promise.all(['light', 'dark'].map(async (theme) => (seen[theme] = await measure(theme, app.css))));
  });
  after(() => browser?.close());

  /** Every button at rest, under the mouse, with keyboard focus, and with both. */
  async function measure(theme, css) {
    const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(20000); // a busy computer can need more than 5 s for one hover
    // Without transitions, so that no colour is read halfway
    await page.setContent(`<html data-theme="${theme}"><style>${css} * { transition: none !important; }</style><body style="overflow:auto">${buttons.map((b) => `<div style="display:flex;padding:8px"><button type="button" class="${b.classes}">Delete</button><i>next</i></div>`).join('')}</body></html>`);
    const surfaces = await page.evaluate(() => ['canvas', 'panel', 'raised', 'sunken', 'overlay', 'bad-soft'].map((n) => getComputedStyle(document.documentElement).getPropertyValue(`--kw-${n}-rgb`).trim().split(' ').map(Number)));
    const look = (el) => el.evaluate((b) => {
      const s = getComputedStyle(b), box = b.getBoundingClientRect(), next = b.nextElementSibling.getBoundingClientRect();
      const colour = (c) => { const n = c.match(/[\d.]+/g).map(Number); return n.length === 4 ? n : [...n, 1]; };
      return { words: colour(s.color), ground: colour(s.backgroundColor), paint: [s.backgroundColor, s.borderColor, s.boxShadow].join(' | '), shadow: s.boxShadow, outline: `${s.outlineStyle} ${s.outlineWidth} ${s.outlineColor}`, place: [box.width, box.height, next.x] };
    });
    const all = [];
    for (const [i, button] of (await page.locator('button').all()).entries()) {
      const one = { ...buttons[i] };
      await page.mouse.move(1190, 1);
      one.rest = await look(button);
      await button.hover();
      one.mouse = await look(button);
      await page.keyboard.press('Tab');
      one.both = await look(button);
      await page.mouse.move(1190, 1);
      one.focus = await look(button);
      one.off = {};
      for (const how of ['disabled', 'aria-disabled']) {
        await button.evaluate((b, how) => { b.blur(); b.setAttribute(how, 'true'); }, how);
        const rest = await look(button);
        await button.hover({ force: true });
        one.off[how] = [rest, await look(button)];
        await page.mouse.move(1190, 1);
        await button.evaluate((b, how) => b.removeAttribute(how), how);
      }
      all.push(one);
    }
    await page.setViewportSize({ width: 390, height: 800 });
    for (const [i, button] of (await page.locator('button').all()).entries()) all[i].phone = await look(button);
    await page.close();
    return { all, surfaces };
  }

  test('all of them are found', () => {
    const files = new Set(buttons.flatMap((b) => b.files.split(', ')));
    for (const file of ['DeleteBotDialog', 'CodingAgents', 'McpServersModal', 'results/Pocket', 'ApprovalsSetting', 'TeamNeedsCard',
      'ChatView', 'DelegationCard', 'EngineAccounts', 'ManageTeamModal', 'MissionWatch', 'ReviewItemView', 'SkillsPanel', 'SpaceDocsTab', 'ThreadBar', 'WorkingMonitor']) assert.ok(files.has(`components/${file}.tsx`), `${file} has one`);
    assert.deepEqual(cut, [], 'a className with more outcomes than buttonClasses.mjs reads');
  });

  for (const theme of ['light', 'dark']) {
    test(`their words can be read (${theme})`, (t) => {
      const bad = [];
      for (const { rest, mouse, classes, files } of seen[theme].all) {
        const own = theme === 'light' && ownSurface({ classes, files });
        const still = worst(rest, own ? [own] : seen[theme].surfaces), under = worst(mouse, seen[theme].surfaces);
        t.diagnostic(`${still.toFixed(2)} at rest, ${under.toFixed(2)} under the mouse: ${files}`);
        if (still < 4.5) bad.push(`${still.toFixed(2)} to 1 at rest in ${files}: "${classes}"`);
        if (under < 4.5) bad.push(`${under.toFixed(2)} to 1 under the mouse in ${files}: "${classes}"`);
      }
      assert.deepEqual(bad, [], 'red words need 4.5 to 1: use bg-bad-soft for the ground and kw-hover-bad (modern.css) for the hover');
    });
  }

  test('they answer the mouse without changing size or moving what is beside them', () => {
    for (const { all } of Object.values(seen)) for (const { rest, mouse, files } of all) {
      assert.notEqual(mouse.paint, rest.paint, `${files}: nothing changes under the mouse`);
      assert.deepEqual(mouse.place, rest.place, files);
    }
  });

  test('the ones that were too low are 44 px high on a phone, and only there', () => {
    const low = [];
    for (const file of THUMB) for (const { phone, rest, files, classes } of seen.light.all.filter((b) => b.files.split(', ').includes(file))) {
      if (phone.place[1] < 44) low.push(`${phone.place[1]} px in ${files}: "${classes}"`);
      assert.ok(rest.place[1] < 44, `${files}: ${rest.place[1]} px high on a wide screen`);
    }
    // And the calm button beside three of them, so that the safe choice is never the smaller target
    for (const [file, own, some] of [['EngineAccounts', 'bg-zinc-800/70', 'some'], ['DelegationCard', 'bg-sky-500/10', 'every'], ['ThreadBar', 'bg-zinc-800/80', 'every']]) {
      const beside = pressed.filter((b) => b.file === `components/${file}.tsx` && b.classes.split(' ').includes(own));
      if (!beside.length || !beside[some]((b) => b.classes.split(' ').includes('max-sm:min-h-[44px]'))) low.push(`the calm button (${own}) beside it in ${file}`);
    }
    assert.deepEqual(low, []);
  });

  test('a switched-off one does not answer the mouse', () => {
    for (const { all } of Object.values(seen)) for (const { off, files, classes } of all) if (classes.includes('kw-hover-bad')) for (const [how, [rest, mouse]] of Object.entries(off)) assert.equal(mouse.paint, rest.paint, `${files}: ${how}`);
  });

  test('the focus ring stays with the mouse on them', () => {
    for (const { all } of Object.values(seen)) for (const { focus, both, files } of all) {
      assert.equal(both.outline, focus.outline, files);
      if (focus.shadow !== 'none') assert.ok(both.shadow.endsWith(focus.shadow), `${files}: ${focus.shadow} became ${both.shadow}`);
      if (files.includes('WorktreesTab')) assert.match(focus.shadow, / 2px/, 'its ring is a shadow');
    }
  });
});
