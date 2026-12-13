// browser-outage-self-heals BR-01/BR-06 (Pixel, Dec 7 2026): kwant's browser stopped answering is said once, calmly,
// in the browser panel. Design: autonomy/browser-outage-self-heals/design/design.md. Audit: errors-said-once "Browser outage".
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  export { isBrowserOutage, outageCopy, outageStage, OUTAGE_SHOW_AFTER_MS, OUTAGE_LONG_AFTER_MS, OUTAGE_GAP_MS } from './src/browserOutage';
  export { BrowserOutageBlock } from './src/components/BrowserOutage';
  export { BrowserControlOverlay } from './src/components/BrowserControlOverlay';
  export { VirtualMachinePane } from './src/components/VirtualMachinePane';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);
const h = m.createElement;
const html = (el) => m.renderToStaticMarkup(el);
const FORBIDDEN = /Sandbox|Docker|\bhost\b|Try Restart browser|needs a look/i;

const VIEW = 'Browser service unavailable. Try Restart browser. If it keeps failing, the computer running kwant needs a look.';
const STATUS = 'Sandbox browser is unavailable. Check that Docker is running, then restart the browser.';

test('the unreachable texts are the outage; busy, reconnecting, held, bot busy and local mode are not', () => {
  assert.ok(m.isBrowserOutage(VIEW));
  assert.ok(m.isBrowserOutage(STATUS));
  assert.ok(m.isBrowserOutage('Could not reach the sandbox browser.'));
  assert.ok(m.isBrowserOutage('NewsScout’s browser stopped answering'), 'Kit’s new view text still matches');
  assert.ok(!m.isBrowserOutage(VIEW, { local: true }), 'local Chrome has its own advice');
  assert.ok(!m.isBrowserOutage("The browser isn't responding. Reconnecting…"));
  assert.ok(!m.isBrowserOutage("The browser isn't responding right now (it is overloaded, not gone). This is temporary: retry the same step in a minute."));
  assert.ok(!m.isBrowserOutage('The bot is finishing a step, try again in a moment.'));
  assert.ok(!m.isBrowserOutage('Browser is reconnecting. Try again when connected.'));
  assert.ok(!m.isBrowserOutage(null));
});

test('D1: the bot-only retry text still lands on the calm block and never in Show details', () => {
  const RETRY = "kwant's own browser is down right now, not yours to fix. kwant is bringing it back on its own: retry this step in a minute, or end your turn.";
  assert.ok(m.isBrowserOutage(RETRY), 'BROWSER_DOWN_RETRY is the outage, not a red banner');
  assert.ok(m.isBrowserOutage(RETRY.replace("'", '’')), 'curly apostrophe too');
  const copy = m.outageCopy('NewsScout', { raw: RETRY });
  assert.deepEqual(copy.details, [], 'the bot instruction never reaches the person');
  assert.ok(!JSON.stringify(copy).includes('end your turn'));
});

test('the words: the bot by name, kwant handles it, nothing to do; 15 min only lengthens the why', () => {
  const c = m.outageCopy('NewsScout', { raw: VIEW });
  assert.equal(c.head, 'NewsScout’s browser stopped answering');
  assert.equal(c.why, 'kwant is starting it again by itself. Nothing to do here.');
  assert.equal(m.outageCopy(null).head, 'The team’s browser stopped answering', 'matches the panel title with no bot');
  assert.deepEqual(c.details, [], 'old canned advice is not a reason, so it never reaches Show details');
  const long = m.outageCopy('NewsScout', { long: true, raw: 'connection refused', downSince: '16:02', restarts: 3 });
  assert.equal(long.why, 'kwant keeps trying. Browser steps wait until it answers.');
  assert.deepEqual(long.details, ['Down since 16:02', 'connection refused', 'kwant restarted it 3 times']);
  for (const t of [c.head, c.why, long.why]) assert.doesNotMatch(t, FORBIDDEN);
});

test('it shows after ~10 s (no flicker) and goes long at 15 min, never anything else', () => {
  assert.deepEqual(m.outageStage(null), { show: false, long: false });
  assert.deepEqual(m.outageStage(m.OUTAGE_SHOW_AFTER_MS - 1), { show: false, long: false });
  assert.deepEqual(m.outageStage(m.OUTAGE_SHOW_AFTER_MS), { show: true, long: false });
  assert.deepEqual(m.outageStage(m.OUTAGE_LONG_AFTER_MS), { show: true, long: true });
  assert.equal(m.OUTAGE_SHOW_AFTER_MS, 10_000);
  // The stream retries at most every 10 s and each retry clears the error for a moment: that gap must not restart the count
  assert.ok(m.OUTAGE_GAP_MS > 10_000);
});

test('the block: creature (kit tile 32 px), then one amber status, no button, no alert', () => {
  const out = html(h(m.BrowserOutageBlock, { bot: 'NewsScout', copy: m.outageCopy('NewsScout', { raw: 'connection refused' }) }));
  assert.match(out, /data-outage-avatar/);
  assert.match(out, /mb-\[14px\]/);
  assert.match(out, /data-outage-avatar=""><div class="kw-avatar[^"]*" style="width:32px;height:32px/, 'the kit tile nearest 36 px');
  assert.match(out, /class="kw-msg kw-msg--warn[^"]*max-w-\[380px\]/);
  assert.equal((out.match(/role="status"/g) ?? []).length, 1);
  assert.doesNotMatch(out, /role="alert"/);
  assert.doesNotMatch(out, /<button/);
  assert.match(out, /<summary>Show details<\/summary>/);
  assert.match(out, /connection refused/);
  assert.doesNotMatch(out.replace(/<details[\s\S]*<\/details>/, ''), FORBIDDEN);
});

const pane = (props) => html(h(m.VirtualMachinePane, { isOpen: true, onClose: () => {}, teamId: 'k1', teamName: 'NewsScout', isRunning: false, ...props }));

test('BR-01: the outage drops the red banner and the "needs a look" empty state', () => {
  const out = pane({ browserError: STATUS });
  assert.doesNotMatch(out, /role="alert"/, 'no red banner for this cause');
  assert.doesNotMatch(out.replace(/<[^>]*>/g, ' '), FORBIDDEN, 'no jargon in the visible text');
  assert.doesNotMatch(out, /Browser unavailable/);
  assert.match(out, /data-outage-waiting/, 'the first ~10 s: the dark pane, nothing new');
  assert.match(out, /browser is off/, 'the footer label stays');
});

test('other causes keep their own path: local mode keeps its Chrome advice', () => {
  const out = pane({ browserError: 'The bot browser could not start kwant’s Chrome on this computer: no Chrome' });
  assert.match(out, /role="alert"/);
  assert.doesNotMatch(out, /data-outage-waiting/);
});

test('BR-06: the phone overlay shows the same calm block instead of the red line', () => {
  const base = { botName: 'NewsScout', pageUrl: '', image: null, onFrameDone: () => {}, send: () => {}, busy: false, tapFocus: null, captcha: null, solved: false, onHandBack: () => {}, error: null };
  let out;
  try {
    out = html(h(m.BrowserControlOverlay, { ...base, outage: m.outageCopy('NewsScout') }));
  } catch (e) {
    // The overlay portals to document.body; without a DOM, check the source instead.
    const src = readFileSync(new URL('../src/components/BrowserControlOverlay.tsx', import.meta.url), 'utf8');
    assert.match(src, /outage && !solved && !captcha && !stepError \?/);
    assert.match(src, /<BrowserOutageBlock bot=\{botName\} copy=\{outage\} avatar=\{false\} \/>/);
    return;
  }
  assert.match(out, /kw-msg--warn/);
  assert.doesNotMatch(out, /text-bad/);
});

test('the pane passes no red error to the overlay for this cause', () => {
  const src = readFileSync(new URL('../src/components/VirtualMachinePane.tsx', import.meta.url), 'utf8');
  assert.match(src, /error=\{outageCause \? null : controlError \?\? null\}/);
  assert.match(src, /controlError && !botBusy && !heldElsewhere && !outageCause &&/);
});
