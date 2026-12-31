// quiz-ends-look-right: the big screen's Winners sticker, drawn by a real Chrome while the stars beside it twinkle.
// Chrome once drew the foil without the plate's round clip there: green corners past the edge and a white seam by the
// trophy. The page is the real one (guest/src with the fake box); jsdom draws nothing, so it can't answer this.
import { build } from 'esbuild';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { startFake } from '../guest/fake/server.mjs';
import { findChrome } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('the Winners sticker on the big screen', { skip }, () => {
  let dist, fake, browser;
  before(async () => {
    dist = mkdtempSync(join(tmpdir(), 'kwant-guest-'));
    await build({ entryPoints: { g: fileURLToPath(new URL('../guest/src/main.ts', import.meta.url)) }, outdir: dist, bundle: true, format: 'esm', target: 'es2020',
      define: { 'import.meta.env': '{}' }, loader: { '.woff2': 'file' }, publicPath: '/p/_a', logLevel: 'silent' });
    writeFileSync(join(dist, 'index.html'), '<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Quiz</title><link rel="stylesheet" href="/p/_a/g.css"><script type="module" src="/p/_a/g.js"></script></head><body><div id="app"></div><script type="application/json" id="pocket-boot">null</script></body></html>');
    fake = await startFake({ port: 0, dist });
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(async () => {
    await browser?.close();
    await fake?.close();
    if (dist) rmSync(dist, { recursive: true, force: true });
  });

  for (const [width, height] of [[1920, 1080], [1366, 768]]) {
    test(`looks the same with the stars twinkling as with the stars held still, at ${width}x${height}`, { timeout: 60_000 }, async () => {
      const page = await browser.newPage({ viewport: { width, height } });
      const reader = await browser.newPage(); // compares the pictures: the quiz page's own policy allows no data: images
      try {
        await page.goto(`http://127.0.0.1:${fake.port}/p/screen-winners#screen=tok-${width}`);
        await page.waitForSelector('.tvstars.twinkle ~ .tvwin .kw-sticker-holo');
        // The type is loaded, the stars move and nothing else does any more.
        await page.waitForFunction(() => document.fonts.status === 'loaded' && document.getAnimations().filter((a) => a.playState === 'running').length === 5
          && document.getAnimations().every((a) => a.playState !== 'running' || a.animationName === 'tv-twinkle'));
        const box = await page.locator('.bigsticker .kw-sticker').boundingBox();
        // The whole page each time, cut to the sticker below: asked for only a part, Chrome draws it anew and draws it right.
        const shot = async () => (await page.screenshot()).toString('base64');
        const moving = [await shot(), await shot(), await shot()];
        await page.evaluate(() => document.querySelector('.tvstars').classList.remove('twinkle'));
        await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
        const still = await shot();
        /** How many percent of the picture's pixels clearly have another colour. */
        const differ = (a, b) => reader.evaluate(async ([both, [x, y, w, hh]]) => {
          const [p, q] = await Promise.all(both.map(async (b64) => {
            const img = new Image();
            img.src = `data:image/png;base64,${b64}`;
            await img.decode();
            const c = new OffscreenCanvas(w, hh).getContext('2d');
            c.drawImage(img, -x, -y);
            return c.getImageData(0, 0, w, hh).data;
          }));
          let n = 0;
          for (let i = 0; i < p.length; i += 4) if (Math.max(...[0, 1, 2].map((k) => Math.abs(p[i + k] - q[i + k]))) > 40) n++;
          return (400 * n) / p.length;
        }, [[a, b], [box.x - 8, box.y - 8, box.width + 16, box.height + 16].map(Math.round)]);
        for (const m of moving) {
          const off = await differ(m, still);
          assert.ok(off < 1, `${off.toFixed(2)}% of the sticker is drawn in another colour while the stars twinkle`);
        }
      } finally {
        await Promise.all([page.close(), reader.close()]);
      }
    });
  }
});
