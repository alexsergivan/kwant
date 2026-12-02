// santa-public v2 (santa-public/plan.md, Iris's part): the desk's "Your Secret Santa is ready" card, the made_with strip,
// the organizer page (#remote=<token> and #host=<key>) and the Santa pages with asks off, in a real Chrome under pa1's
// pocket CSP, from the fakes (desk-santa*, santa-v2-*, santahost-*). Shoots 390 px (2x, light and dark) and 1440.
// Fails on: a CSP violation or page error, any request that is not same-origin (the QR is drawn here), sideways
// scrolling, a visible tap target under 44 px, internal words on screen, a key left in the address bar.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/santa-v2.mjs <out dir>
// Needs the built page in frontend/dist/pocket (npm run build:guest).
import fs from 'node:fs';
import path from 'node:path';
import { startFake } from '../fake/server.mjs';
import { CSP } from '../fake/views.mjs';
import { HOST_KEY } from '../fake/santa-host.mjs';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'guest-shots');
fs.mkdirSync(out, { recursive: true });
const fake = await startFake({ port: 0, actionDelayMs: 150 });
const origin = `http://127.0.0.1:${fake.port}`;
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
let n = 0;

async function open(code, { width = 390, height = 844, dark = false, seated = false, hash = '', store = {} } = {}) {
  const mobile = width < 800;
  const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: mobile ? 2 : 1, isMobile: mobile, hasTouch: mobile, locale: 'en-US', timezoneId: 'Europe/Lisbon', colorScheme: dark ? 'dark' : 'light' });
  await ctx.addInitScript((s) => {
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
    for (const [k, v] of Object.entries(s)) localStorage.setItem(k, v);
  }, store);
  if (seated) await ctx.addCookies([{ name: `kp_${code}`, value: 'fake', url: `${origin}/api/pocket/${code}` }]);
  const page = await ctx.newPage();
  const log = [];
  page.on('console', (m) => /Content.Security.Policy|Refused to/i.test(m.text()) && log.push(`console: ${m.text()}`));
  page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
  page.on('request', (r) => {
    const u = r.url();
    if (!u.startsWith('http://127.0.0.1:') && !u.startsWith('ws://127.0.0.1:') && !u.startsWith('data:')) log.push(`third-party request: ${u}`);
  });
  const res = await page.goto(`${origin}/p/${code}${hash}`);
  if (res.headers()['content-security-policy'] !== CSP) problems.push(`${code}: wrong CSP header`);
  return { ctx, page, log, width };
}

async function shot(p, file, wait) {
  try {
    await p.page.waitForSelector(wait, { timeout: 15000 });
  } catch {
    problems.push(`${file}: never showed ${wait}`);
  }
  await p.page.waitForTimeout(400);
  await p.page.screenshot({ path: path.join(out, `${file}.png`), fullPage: true });
  for (const x of await p.page.evaluate(() => window.__violations)) problems.push(`${file}: CSP violation: ${x}`);
  for (const x of p.log.splice(0)) problems.push(`${file}: ${x}`);
  const layout = await p.page.evaluate(() => {
    const small = [];
    for (const el of document.querySelectorAll('button, input:not(.vh), select, a')) {
      const r = (el.tagName === 'INPUT' && el.closest('label')) ? el.closest('label').getBoundingClientRect() : el.getBoundingClientRect(); // a box inside its label: the label is the target
      if (!r.width || !r.height || getComputedStyle(el).visibility === 'hidden') continue;
      if (el.closest('p, li, footer') && el.tagName === 'A' && !el.classList.contains('gbtn')) continue; // inline text links
      if (r.height < 44 || r.width < 44) small.push(`${el.tagName.toLowerCase()}.${el.className} "${(el.textContent || '').trim().slice(0, 24)}" ${Math.round(r.width)}x${Math.round(r.height)}`);
    }
    return { sw: document.documentElement.scrollWidth, small, hash: location.hash, txt: document.body.innerText };
  });
  if (layout.sw > p.width) problems.push(`${file}: scrolls sideways (${layout.sw} px)`);
  for (const s of layout.small) problems.push(`${file}: tap target under 44 px: ${s}`);
  if (/undefined|\bnull\b|NaN|\[object/.test(layout.txt)) problems.push(`${file}: internal words on screen`);
  if (layout.hash) problems.push(`${file}: the link's fragment stayed in the address bar`);
  n++;
  return layout.txt;
}

const seatSanta = { 'kp-santa-open:%:p1': '1' };
const santaStore = (code) => Object.fromEntries(Object.entries(seatSanta).map(([k, v]) => [k.replace('%', code), v]));

for (const [w, h, sfx] of [[390, 844, '390'], [1440, 900, '1440']]) {
  for (const dark of w === 390 ? [false, true] : [false]) {
    const tag = `${sfx}${dark ? '-dark' : ''}`;
    let p = await open('desk-santa', { width: w, height: h, dark, seated: true });
    const t = await shot(p, `desk-ready-card-${tag}`, '[data-santa-card] .sc-qr svg');
    if (!/Save your organizer link/.test(t)) problems.push(`desk-ready-card-${tag}: no organizer link`);
    if (!/#host=•{12}/.test(t)) problems.push(`desk-ready-card-${tag}: organizer link not masked`);
    if ((await p.page.content()).includes('fake-host-key')) problems.push(`desk-ready-card-${tag}: the host key is in the page`);
    await p.ctx.close();
    // "I've saved it" on this phone: the step folds to one line.
    p = await open('desk-santa', { width: w, height: h, dark, seated: true, store: { 'kw-santa-saved:santahost-office': '1' } });
    const f = await shot(p, `desk-ready-card-saved-${tag}`, '[data-santa-card] .sc-fold');
    if (/Save your organizer link/.test(f)) problems.push(`desk-ready-card-saved-${tag}: not folded`);
    await p.ctx.close();
    p = await open('santa-v2-match', { width: w, height: h, dark, seated: true, store: santaStore('santa-v2-match') });
    const mt = await shot(p, `santa-match-asks-off-${tag}`, '[data-made-with]');
    if (/Santa asks/.test(mt)) problems.push(`santa-match-asks-off-${tag}: asks section shown`);
    await p.ctx.close();
    p = await open('santa-v2-reveal', { width: w, height: h, dark, seated: true, store: santaStore('santa-v2-reveal') });
    await shot(p, `santa-reveal-end-card-${tag}`, '[data-made-card]');
    await p.ctx.close();
    p = await open('santahost-office', { width: w, height: h, dark, hash: `#remote=${HOST_KEY}` });
    await shot(p, `host-collecting-${tag}`, '.sh-qr svg');
    await p.ctx.close();
    p = await open('santahost-drawn', { width: w, height: h, dark, hash: `#host=${HOST_KEY}` });
    await shot(p, `host-drawn-${tag}`, '[data-k="reveal"]');
    await p.ctx.close();
  }
}
// 390 only: the noorg card, the desk join with the strip, the join page, the blocked draw and the draw confirm.
{
  let p = await open('desk-santa-noorg', { seated: true });
  await shot(p, 'desk-ready-card-noorg-390', '[data-santa-card]');
  if (await p.page.$('[data-santa-card] .sc-org')) problems.push('desk-ready-card-noorg-390: organizer link shown');
  await p.ctx.close();
  // M1: the make desk's join screen speaks Santa (Mira D1), never the hotel desk.
  for (const [w, h, tag] of [[390, 844, '390'], [1440, 900, '1440']]) {
    p = await open('desk-santa-join', { width: w, height: h });
    await shot(p, `desk-join-strip-${tag}`, '[data-made-with]');
    const txt = await p.page.locator('main').innerText();
    if (/stay|check-out|Wi-Fi|parking|extra night|house guide/i.test(txt)) problems.push(`desk-join-strip-${tag}: hotel copy on the Santa desk`);
    if (!/one QR code for everyone/.test(txt)) problems.push(`desk-join-strip-${tag}: Mira's D1 say bubble missing`);
    await p.ctx.close();
  }
  // santa-desk-come-back: the maker's own phone keeps the organizer link; when the seat lapses (401) the make desk
  // lands on its join screen (never the hotel "Welcome back") with one quiet line back to the organizer page.
  p = await open('desk-santa', { seated: true });
  await shot(p, 'desk-come-back-card-390', '[data-santa-card] .sc-org');
  const kept = await p.page.evaluate(() => localStorage.getItem('kw-santa-org:desk-santa'));
  if (!kept || JSON.parse(kept).delete_on !== '2026-12-25') problems.push(`desk-come-back: organizer link not kept (${kept})`);
  await p.ctx.clearCookies();
  await p.page.reload();
  const back = await shot(p, 'desk-come-back-join-390', '[data-org-back] a');
  if (/Welcome back|Open my chat/.test(back)) problems.push('desk-come-back-join-390: hotel rejoin screen on a make desk');
  if ((await p.page.getAttribute('[data-org-back] a', 'href')) !== JSON.parse(kept ?? '{}').organizer_url) problems.push('desk-come-back-join-390: line does not link the kept organizer page');
  if ((await p.page.evaluate(() => { const c = document.body.cloneNode(true); c.querySelector('[data-org-back] a')?.removeAttribute('href'); return c.outerHTML; })).includes('fake-host-key')) problems.push('desk-come-back-join-390: the key is in the page outside the link');
  await p.ctx.close();
  for (const dark of [false, true]) {
    const tag = `390${dark ? '-dark' : ''}`;
    p = await open('desk-santa-join', { dark, store: { 'kw-santa-org:desk-santa-join': JSON.stringify({ code: 'santahost-office', organizer_url: 'https://santa.kwant.si/p/santahost-office#host=fake-host-key-0123456789abcdef', delete_on: '2099-12-25' }) } });
    const j = await shot(p, `desk-join-organizer-line-${tag}`, '[data-org-back] a');
    if (!/Running this Secret Santa\? Open your organizer page/.test(j)) problems.push(`desk-join-organizer-line-${tag}: line missing`);
    const r = await p.page.locator('[data-org-back] a').boundingBox();
    if (!r || r.height < 44) problems.push(`desk-join-organizer-line-${tag}: link under 44 px tall (${r?.height})`);
    await p.ctx.close();
    p = await open('desk-santa-join', { dark });
    await shot(p, `desk-join-no-organizer-line-${tag}`, '[data-made-with]');
    if (await p.page.$('[data-org-back]')) problems.push(`desk-join-no-organizer-line-${tag}: line shown with nothing kept`);
    await p.ctx.close();
  }
  // D2: Santa's greeting; a starter fills the composer (nothing is sent).
  p = await open('desk-santa-greet', { seated: true });
  await shot(p, 'desk-greet-390', '.gstart, [data-made-with]');
  const chip = p.page.locator('button', { hasText: 'Office party' }).first();
  await chip.click();
  await p.page.waitForTimeout(300);
  if ((await p.page.inputValue('#d-say')) !== 'Office party, 8 people, €25, gifts on Dec 18') problems.push('desk-greet-390: starter did not fill the composer');
  if ((await p.page.locator('.gm.me, [data-from="guest"]').count()) > 0) problems.push('desk-greet-390: starter was sent');
  await shot(p, 'desk-greet-filled-390', '#d-say');
  await p.ctx.close();
  // kwant.si/santa's Start: ?say= waits in the composer, wiped from the address bar, never sent.
  p = await open('desk-santa-greet', { seated: true, hash: `?say=${encodeURIComponent('Family Santa, 6 people, €30, gifts on Dec 24. Keep Mia and Sam apart.')}` });
  await shot(p, 'desk-say-prefill-390', '#d-say');
  if (!/Family Santa/.test(await p.page.inputValue('#d-say'))) problems.push('desk-say-prefill-390: not prefilled');
  if (p.page.url().includes('say=')) problems.push('desk-say-prefill-390: ?say= stayed in the address bar');
  await p.ctx.close();
  p = await open('santa-v2-join');
  await shot(p, 'santa-join-strip-390', '[data-made-with]');
  // M2: the friends' keep line names the public box, not the organizer's computer.
  const keep = await p.page.locator('[data-keep]').innerText();
  if (!/^Kept on [\w.:-]+ until /.test(keep) || /computer/.test(keep)) problems.push(`santa-join-strip-390: keep line "${keep}"`);
  await p.ctx.close();
  p = await open('santahost-blocked', { hash: `#host=${HOST_KEY}` });
  await shot(p, 'host-blocked-390', '#sh-why');
  await p.ctx.close();
  p = await open('santahost-empty', { hash: `#remote=${HOST_KEY}` });
  await p.page.waitForSelector('[data-k="draw"]', { timeout: 15000 }).catch(() => {});
  await shot(p, 'host-empty-390', '.sh-qr svg');
  await p.ctx.close();
  p = await open('santahost-office', { hash: `#remote=${HOST_KEY}` });
  await p.page.waitForSelector('[data-k="draw"]');
  await p.page.click('[data-k="draw"]');
  await shot(p, 'host-draw-confirm-390', '[data-k="draw-yes"]');
  await p.ctx.close();
  // Live box fixes (Ada, Dec 1): keep line without "0 days after", tab titles, No reveal, End with a confirm.
  p = await open('santa-v2-join-keep');
  await shot(p, 'live-santa-join-keep-390', '[data-keep]');
  const keep0 = await p.page.locator('[data-keep]').innerText();
  if (/\(|computer/.test(keep0)) problems.push(`live-santa-join-keep-390: keep line "${keep0}"`);
  if ((await p.page.title()) !== 'Office Secret Santa') problems.push(`live-santa-join-keep-390: title "${await p.page.title()}"`);
  await p.ctx.close();
  p = await open('desk-santa', { seated: true });
  await p.page.waitForSelector('[data-santa-card]');
  if ((await p.page.title()) !== 'Secret Santa') problems.push(`live desk: title "${await p.page.title()}"`);
  await p.ctx.close();
  // The fake keeps one box per code, so 1440 goes first and only 390 really ends it.
  for (const [w, h, tag] of [[1440, 900, '1440'], [390, 844, '390']]) {
    p = await open('santahost-noreveal', { width: w, height: h, hash: `#host=${HOST_KEY}` });
    await p.page.waitForSelector('[data-k="end"]');
    if (!/No reveal/.test(await p.page.locator('.sh-head .sh-hint').innerText())) problems.push(`live-host-noreveal-${tag}: no "No reveal"`);
    if (!/^Organizer · /.test(await p.page.title())) problems.push(`live-host-noreveal-${tag}: title "${await p.page.title()}"`);
    await shot(p, `live-host-noreveal-end-${tag}`, '[data-k="end"]');
    await p.page.click('[data-k="end"]');
    await shot(p, `live-host-end-confirm-${tag}`, '[data-k="end-yes"]');
    if (tag === '1440') {
      await p.ctx.close();
      continue;
    }
    await p.page.click('[data-k="end-yes"]');
    await p.page.waitForSelector('[data-k="end"]', { state: 'detached' });
    await shot(p, `live-host-ended-${tag}`, '.sh-card');
    await p.ctx.close();
  }
}

await browser.close();
await fake.close();
console.log(`${n} shots in ${out}`);
if (problems.length) {
  console.log(problems.join('\n'));
  process.exit(1);
}
console.log('santa-v2 e2e: OK');
