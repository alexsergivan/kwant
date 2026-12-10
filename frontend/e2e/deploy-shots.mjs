// kd3a shots: every Kwant Deploy fixture (src/dev/deployFixtures.ts) as the real DeployCard, at 1440 and 390,
// dark and light, plus reduced motion and the "Allow is off" approval. No kwnt binary: Vite serves
// e2e/deploy-gallery/ with the app's own CSS and Tailwind. Not a CI check.
//
//   node e2e/deploy-shots.mjs [out dir]        (CHROME=/path/to/chrome to pick a browser)
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import react from '@vitejs/plugin-react';
const pw = await import(process.env.PW_CORE || 'playwright-core');

const root = fileURLToPath(new URL('..', import.meta.url));
const OUT = path.resolve(process.argv[2] || path.join(root, 'e2e', 'deploy-shots-out'));
fs.mkdirSync(OUT, { recursive: true });

const server = await createServer({ root, configFile: false, plugins: [react()], logLevel: 'warn', optimizeDeps: { entries: ['e2e/deploy-gallery/index.html'] }, server: { port: 0, host: '127.0.0.1' } });
await server.listen();
const { port } = server.httpServer.address();
const BASE = `http://127.0.0.1:${port}/e2e/deploy-gallery/index.html`;

const keys = (await server.ssrLoadModule('/src/dev/deployFixtures.ts')).DEPLOY_FIXTURE_KEYS;

const browser = await pw.chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : {});
const shots = [];
const errors = [];
try {
  for (const theme of ['dark', 'light']) {
    for (const width of [1440, 390]) {
      const page = await browser.newPage({ viewport: { width, height: 900 }, deviceScaleFactor: width === 390 ? 2 : 1 });
      page.on('pageerror', (e) => errors.push(`${theme} ${width}: ${e.message}`));
      page.on('console', (m) => m.type() === 'error' && !/favicon\.ico/.test(m.location()?.url ?? '') && errors.push(`${theme} ${width}: ${m.text()} ${m.location()?.url ?? ''}`));
      const shoot = async (k, extra = '', tag = k) => {
        await page.goto(`${BASE}?k=${k}&theme=${theme}${extra}`);
        await page.waitForSelector('[data-deploy-card]');
        await page.evaluate(() => document.fonts.ready);
        await page.waitForTimeout(250); // the 140 ms fade-in
        const file = path.join(OUT, `${tag}-${width}-${theme}.png`);
        await page.locator('[data-shot]').screenshot({ path: file });
        shots.push(path.basename(file));
      };
      for (const k of keys) await shoot(k);
      if (width === 1440) {
        await shoot('approval', '&disabled=1', 'approval-disabled');
        await shoot('uploading', '&motion=reduce', 'uploading-reduced-motion');
      }
      // Phone: the buttons are full width and 44 px tall.
      if (width === 390) {
        await page.goto(`${BASE}?k=approval&theme=${theme}`);
        await page.waitForSelector('[data-deploy-action]');
        const boxes = await page.$$eval('[data-deploy-action]', (bs) => bs.map((b) => b.getBoundingClientRect().height));
        if (boxes.some((hgt) => hgt < 44)) errors.push(`${theme} 390: a button is ${Math.min(...boxes)} px tall`);
        // Disclosure summaries ("Show all {n} files", "Show details") are 44 px tall on a phone too.
        for (const k of ['approval', 'failed_before_activation']) {
          await page.goto(`${BASE}?k=${k}&theme=${theme}`);
          await page.waitForSelector('[data-deploy-card] summary');
          const hs = await page.$$eval('[data-deploy-card] summary', (ss) => ss.map((x) => x.getBoundingClientRect().height));
          if (hs.some((hgt) => hgt < 44)) errors.push(`${theme} 390 ${k}: a summary is ${Math.min(...hs)} px tall`);
        }
        // Superseded: the body line keeps its own height; the link is the next line.
        await page.goto(`${BASE}?k=superseded&theme=${theme}`);
        await page.waitForSelector('[data-deploy-message] button');
        const sup = await page.$eval('[data-deploy-message] p.leading-snug', (x) => ({ h: x.getBoundingClientRect().height, lh: parseFloat(getComputedStyle(x).lineHeight), btn: !!x.querySelector('button') }));
        if (sup.btn || sup.h > sup.lh * 3 + 1) errors.push(`${theme} 390 superseded: body ${sup.h} px, button inside ${sup.btn}`);
      } else {
        await page.goto(`${BASE}?k=approval&theme=${theme}`);
        await page.waitForSelector('[data-deploy-action]');
        const w = await page.$eval('[data-deploy-card]', (c) => c.getBoundingClientRect().width);
        if (w > 672) errors.push(`${theme} 1440: the card is ${w} px wide`);
        const hs = await page.$$eval('[data-deploy-action]', (bs) => bs.map((b) => b.getBoundingClientRect().height));
        if (hs.some((hgt) => hgt !== 36)) errors.push(`${theme} 1440: button heights ${hs.join(', ')}`);
      }
      await page.close();
    }
  }
} finally {
  await browser.close();
  await server.close();
}
fs.writeFileSync(path.join(OUT, 'shots.json'), JSON.stringify({ shots, errors }, null, 2));
console.log(`${shots.length} shots in ${OUT}`);
if (errors.length) {
  console.error(errors.join('\n'));
  process.exitCode = 1;
}
