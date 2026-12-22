// kg1b pocket-share-sheet (autonomy/pocket-share-sheet/brief.md; design.md §B.4, b07/b08): the Share sheet's copy
// invite (ok and failure, chip for 1.5 s), the 300-character cap and counter, Share… only with navigator.share, the
// NoLinkYet path, loading and failed reads, the first-run timer, Esc; and Try as a guest, which can't submit and
// sends nothing to the box. Plus the entry buttons on the chat card's join box.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'SubmitEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'HTMLTextAreaElement', 'HTMLInputElement', 'HTMLFormElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
const clipboard = {
  text: null,
  fail: false,
  writeText: async (t) => {
    if (clipboard.fail) throw new Error('denied');
    clipboard.text = t;
  },
};
Object.defineProperty(g.navigator, 'clipboard', { value: clipboard, configurable: true });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * from './src/pocketShare';
  export { PocketShareSheet, PocketGuestPreview, ShareButtons } from './src/components/PocketShareSheet';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { POCKET_FIXTURES } from './src/components/results/fixtures';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
const realFetch = g.fetch;
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  localStorage.clear();
  clipboard.text = null;
  clipboard.fail = false;
  delete g.navigator.share;
  g.fetch = realFetch;
});
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  const v = { host, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const key = async (el, k) => {
  el.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: k, bubbles: true }));
  await settle();
};
const $ = (sel) => document.body.querySelector(sel);
const typeIn = async (el, value) => {
  const set = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set;
  set.call(el, value);
  el.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
};

const URL_ANY = 'https://quiz-x.trycloudflare.com/p/fq7k2m';
const JOIN = { mode: 'anywhere', anywhere_url: URL_ANY, wifi_url: 'http://192.168.1.20:8790/p/fq7k2m' };
const POCKET = { code: 'fq7k2m', title: 'Friday quiz', kit: 'quiz', when: 'Fri 6 PM', join: JOIN };
const sheet = (over = {}, props = {}) => h(m.PocketShareSheet, { pocket: { ...POCKET, ...over }, onClose: () => {}, phone: false, ...props });

// ---------------------------------------------------------------------------------------------------
// The pure parts

test('shareUrl: the anywhere link first, then Wi-Fi; never a non-http link', () => {
  assert.equal(m.shareUrl(JOIN), URL_ANY);
  assert.equal(m.shareUrl({ ...JOIN, anywhere_url: null }), JOIN.wifi_url);
  assert.equal(m.shareUrl({ anywhere_url: 'javascript:alert(1)', wifi_url: null }), null);
  assert.equal(m.shareUrl(null), null);
});

test('the invite fits 300 characters: a long name is cut, the link never is', () => {
  const msg = m.inviteMessage('Friday quiz', URL_ANY, 'Fri 6 PM');
  assert.equal(msg, `Join Friday quiz, Fri 6 PM!\nScan the QR or open:\n${URL_ANY}`);
  const long = m.inviteMessage('x'.repeat(500), URL_ANY, 'Fri 6 PM');
  assert.ok(long.length <= m.INVITE_MAX, `${long.length} chars`);
  assert.ok(long.endsWith(URL_ANY), 'the link stays whole');
  assert.match(long, /…, Fri 6 PM!/);
  assert.equal(m.inviteCount('abc'), '3 / 300 characters');
  assert.equal(m.clampInvite('y'.repeat(400)).length, 300);
});

test('cardWhen and inviteWhen: day and time, or nothing', () => {
  assert.equal(m.cardWhen('Fri, Nov 27 · 8:00 PM · 4 rounds · 12 max'), 'Fri, Nov 27, 8:00 PM');
  assert.equal(m.cardWhen('4 rounds · 12 max'), null);
  assert.equal(m.cardWhen(null), null);
  const now = new Date('2026-12-01T10:00:00Z');
  assert.equal(m.inviteWhen('2026-12-04T17:00:00Z', now, 'en-US'), 'Fri 6 PM');
  assert.equal(m.inviteWhen('2026-12-24T17:00:00Z', now, 'en-US'), 'Dec 24, 6 PM');
  assert.equal(m.inviteWhen('2026-11-01T17:00:00Z', now, 'en-US'), null, 'a time gone by');
  assert.equal(m.inviteWhen('nope', now), null);
});

test('stepLine: seconds since the tap; null with no start time', () => {
  assert.equal(m.stepLine(1000, 42_000), 'Step 3 of 3 · 41 seconds so far');
  assert.equal(m.stepLine(1000, 1200), 'Step 3 of 3 · 1 second so far');
  assert.equal(m.stepLine(null, 42_000), null);
  assert.equal(m.stepLine(undefined), null);
  assert.equal(m.stepLine(50_000, 42_000), null, 'a start in the future is a clock change, never shown');
});

test('guestFirstScreen: the guest page’s own words per kit', () => {
  assert.deepEqual(m.guestFirstScreen('quiz'), { button: 'Join the quiz', pick: 'Pick your creature', name: true });
  assert.equal(m.guestFirstScreen('queue').name, false);
  assert.deepEqual(m.guestFirstScreen('nope'), { button: 'Join', pick: null, name: true });
});

// ---------------------------------------------------------------------------------------------------
// The Share sheet

test('the sheet: title, QR, link, the prefilled invite with its counter', async () => {
  await mount(sheet());
  const d = $('[data-share-sheet]');
  assert.equal(d.dataset.shareSheet, 'link');
  assert.equal(d.getAttribute('role'), 'dialog');
  assert.equal(d.getAttribute('aria-modal'), 'true');
  assert.equal(document.getElementById(d.getAttribute('aria-labelledby')).textContent, 'Share Friday quiz');
  assert.ok(d.textContent.includes(URL_ANY), 'the link shows');
  const ta = $('[data-invite]');
  assert.equal(ta.value, `Join Friday quiz, Fri 6 PM!\nScan the QR or open:\n${URL_ANY}`);
  assert.equal(ta.maxLength, 300);
  assert.equal($('[data-invite-count]').textContent, `${ta.value.length} / 300 characters`);
  assert.equal($('[data-share-step]'), null, 'no start time: no timer line');
  assert.equal(d.querySelectorAll('.kw-sticker-holo, [data-tone="holo"]').length, 0, 'no holo here');
});

test('copy invite: the ok chip "Copied" for 1.5 s, announced; the button stays', async () => {
  await mount(sheet());
  await click($('[data-action="copy-invite"]'));
  assert.equal(clipboard.text, $('[data-invite]').value);
  const live = $('[data-copied]');
  assert.equal(live.getAttribute('aria-live'), 'polite');
  assert.equal(live.dataset.copied, 'yes');
  assert.ok(live.querySelector('.kw-chip.kw-chip-ok'));
  assert.equal(live.textContent.trim(), 'Copied');
  assert.ok($('[data-action="copy-invite"]'), 'the button stays, so focus does');
  await new Promise((r) => setTimeout(r, m.COPIED_MS + 100));
  await settle();
  assert.equal($('[data-copied]').textContent, '', 'gone after 1.5 s');
});

test('copy invite failure: "Couldn\'t copy", a plain chip', async () => {
  clipboard.fail = true;
  await mount(sheet());
  await click($('[data-action="copy-invite"]'));
  const live = $('[data-copied]');
  assert.equal(live.dataset.copied, 'failed');
  assert.equal(live.textContent.trim(), "Couldn't copy");
  assert.equal(live.querySelector('.kw-chip-ok'), null);
});

test('phone: the Copy slot turns into the chip in its own box; still a button; sr-only announcement', async () => {
  await mount(sheet({}, { phone: true }));
  const before = $('[data-action="copy-invite"]').className;
  assert.match(before, /min-h-\[52px\]/);
  await click($('[data-action="copy-invite"]'));
  const chip = $('[data-action="copy-invite"]');
  assert.equal(chip.tagName, 'BUTTON', 'still a button');
  assert.equal(chip.dataset.copiedChip, 'yes');
  assert.ok(chip.classList.contains('kw-chip') && chip.classList.contains('kw-chip-ok'));
  for (const c of ['min-h-[52px]', 'rounded-xl', 'justify-center', 'text-body', 'flex-1']) assert.ok(chip.classList.contains(c), c);
  assert.equal(chip.textContent.trim(), 'Copied');
  const live = $('[data-copied]');
  assert.ok(live.classList.contains('sr-only'), 'announcement is sr-only on phone');
  assert.equal(live.getAttribute('aria-live'), 'polite');
  assert.equal(live.textContent.trim(), 'Copied');
  assert.equal(live.querySelector('.kw-chip'), null, 'no floating chip');
  clipboard.text = '';
  await click(chip);
  assert.equal(clipboard.text, $('[data-invite]').value, 'a second tap copies again');
  await new Promise((r) => setTimeout(r, m.COPIED_MS + 100));
  await settle();
  assert.equal($('[data-action="copy-invite"]').dataset.copiedChip, undefined, 'back to the button');
  assert.match($('[data-action="copy-invite"]').textContent, /Copy invite message/);
});

test('phone: a failed copy shows a plain "Couldn\'t copy" chip in the slot', async () => {
  clipboard.fail = true;
  await mount(sheet({}, { phone: true }));
  await click($('[data-action="copy-invite"]'));
  const chip = $('[data-action="copy-invite"]');
  assert.equal(chip.dataset.copiedChip, 'failed');
  assert.ok(chip.classList.contains('kw-chip'));
  assert.equal(chip.classList.contains('kw-chip-ok'), false);
  assert.equal(chip.textContent.trim(), "Couldn't copy");
});

test('the invite is editable, capped at 300, and the counter follows; Copy sends the edited text', async () => {
  await mount(sheet());
  const ta = $('[data-invite]');
  await typeIn(ta, 'Come play!');
  assert.equal($('[data-invite-count]').textContent, '10 / 300 characters');
  await typeIn($('[data-invite]'), 'z'.repeat(350));
  assert.equal($('[data-invite]').value.length, 300);
  assert.equal($('[data-invite-count]').textContent, '300 / 300 characters');
  await click($('[data-action="copy-invite"]'));
  assert.equal(clipboard.text, 'z'.repeat(300));
});

test('Share… hides without navigator.share; with it, passes title, text and url', async () => {
  delete g.navigator.share;
  const a = await mount(sheet());
  assert.equal($('[data-action="web-share"]'), null);
  a.done();
  mounted.delete(a);
  const calls = [];
  g.navigator.share = async (data) => void calls.push(data);
  await mount(sheet());
  const b = $('[data-action="web-share"]');
  assert.match(b.textContent, /Share…/);
  await click(b);
  assert.deepEqual(calls, [{ title: 'Friday quiz', text: $('[data-invite]').value, url: URL_ANY }]);
});

test('no link: NoLinkYet instead of the QR and link, and no copy buttons', async () => {
  await mount(sheet({ join: { mode: 'none', anywhere_url: null, wifi_url: null, wifi_note: 'this_computer_only' } }));
  const d = $('[data-share-sheet]');
  assert.equal(d.dataset.shareSheet, 'no-link');
  assert.ok($('[data-share-no-link]'));
  assert.equal($('[data-share-no-link] [data-no-link-hint]').textContent.trim(), "You pick how phones join on the app's card in your chat.");
  assert.equal($('[data-invite]'), null);
  assert.equal($('[data-action="copy-invite"]'), null);
  assert.equal($('[data-action="web-share"]'), null);
  assert.equal(d.querySelector('svg[aria-label*="QR"], [data-qr]'), null, 'no QR');
});

test('no join given: one read; loading, then the link; a failed read offers Try again', async () => {
  let n = 0;
  let fail = true;
  g.fetch = async (url) => {
    n++;
    assert.match(String(url), /\/api\/pockets\/fq7k2m/);
    if (fail) return { ok: false, status: 500, json: async () => ({ error: 'boom' }) };
    return { ok: true, status: 200, json: async () => ({ pocket: { code: 'fq7k2m', kit: 'quiz', title: 'Friday quiz', state: 'open' }, summary: null, removed: 0, join: JOIN }) };
  };
  await mount(sheet({ join: undefined }));
  assert.equal($('[data-share-sheet]').dataset.shareSheet, 'failed');
  assert.match($('[data-share-failed]').textContent, /Couldn't read the link/);
  fail = false;
  await click([...$('[data-share-failed]').querySelectorAll('button')].find((b) => b.textContent === 'Try again'));
  assert.equal($('[data-share-sheet]').dataset.shareSheet, 'link');
  assert.equal(n, 2);
});

test('the timer line: only on the first run, and dropped without a start time', async () => {
  const now = () => 50_000;
  const a = await mount(sheet({}, { startedAt: 9_000, now }));
  assert.equal($('[data-share-step]').textContent, 'Step 3 of 3 · 41 seconds so far');
  a.done();
  mounted.delete(a);
  await mount(sheet({}, { startedAt: 9_000, now }));
  assert.equal($('[data-share-step]'), null, 'the second run doesn’t count');
});

test('Esc and the X close the sheet; phone is a bottom sheet', async () => {
  let closed = 0;
  await mount(sheet({}, { onClose: () => closed++, phone: true }));
  const d = $('[data-share-sheet]');
  assert.match(d.className, /bottom-0/);
  assert.match(d.className, /motion-reduce:animate-none/);
  await key(d, 'Escape');
  assert.equal(closed, 1);
  await click(d.querySelector('[aria-label="Close"]'));
  assert.equal(closed, 2);
});

test('Esc still closes the sheet after editing the invite, with focus on a button', async () => {
  let closed = 0;
  await mount(sheet({}, { onClose: () => closed++ }));
  const d = $('[data-share-sheet]');
  const ta = $('[data-invite]');
  ta.focus();
  await typeIn(ta, 'Come play!');
  $('[aria-label="Close"]').focus();
  await key(d, 'Escape');
  assert.equal(closed, 1, 'the invite is a throwaway template, so an edit never holds Esc');
});

test('Esc still closes the sheet with focus in the edited invite', async () => {
  let closed = 0;
  await mount(sheet({}, { onClose: () => closed++, phone: true }));
  const ta = $('[data-invite]');
  ta.focus();
  await typeIn(ta, 'Come play!');
  assert.equal(document.activeElement, ta);
  await key(ta, 'Escape');
  assert.equal(closed, 1);
});

// ---------------------------------------------------------------------------------------------------
// Try as a guest

test('the guest preview: the bar, Back to my card, and nothing can submit or reach the box', async () => {
  let fetched = 0;
  g.fetch = async () => (fetched++, { ok: true, status: 200, json: async () => ({}) });
  let closed = 0;
  await mount(h(m.PocketGuestPreview, { pocket: POCKET, onClose: () => closed++, phone: true }));
  const d = $('[data-guest-preview]');
  assert.equal(d.dataset.guestPreview, 'full');
  const bar = $('[data-guest-bar]');
  assert.match(bar.textContent, /Guest preview/);
  assert.match(bar.textContent, /Nothing you do here counts/);
  const form = $('[data-guest-form]');
  assert.ok(form.hasAttribute('inert'), 'inert');
  assert.equal(form.querySelector('fieldset').disabled, true, 'the fieldset is disabled');
  assert.equal($('[data-guest-submit]').textContent, 'Join the quiz');
  assert.ok(form.querySelector('fieldset').matches(':disabled'));
  for (const c of form.querySelectorAll('input, button')) assert.ok(c.matches(':disabled'), `${c.outerHTML.slice(0, 40)} is disabled`);
  // A submit attempt: the click on a disabled submit does nothing, and a forced submit is stopped.
  await click($('[data-guest-submit]'));
  const ev = new dom.window.Event('submit', { bubbles: true, cancelable: true });
  form.dispatchEvent(ev);
  await settle();
  assert.equal(ev.defaultPrevented, true, 'a forced submit is stopped');
  assert.equal(fetched, 0, 'nothing reached the box');
  assert.equal(closed, 0);
  await click($('[data-action="back-to-card"]'));
  assert.equal(closed, 1);
});

test('the guest preview on desktop: a phone frame; Esc closes', async () => {
  let closed = 0;
  await mount(h(m.PocketGuestPreview, { pocket: { ...POCKET, kit: 'queue', title: 'Desk queue' }, onClose: () => closed++, phone: false }));
  assert.equal($('[data-guest-preview]').dataset.guestPreview, 'framed');
  assert.ok($('[data-phone-frame] [data-guest-bar]'));
  assert.equal($('[data-guest-submit]').textContent, 'Take a ticket');
  assert.equal($('[data-guest-form] input[type="text"]'), null, 'queue asks no name');
  await key($('[data-guest-preview]'), 'Escape');
  assert.equal(closed, 1);
});

// guest-preview-tab-trap: Tab and Shift+Tab stay inside the preview. jsdom has no layout, so offsetParent is stubbed
// (each element's parent); without it the trap's filter leaves only the focused element and the test proves nothing.
async function withLayout(fn) {
  const proto = dom.window.HTMLElement.prototype;
  const real = Object.getOwnPropertyDescriptor(proto, 'offsetParent');
  Object.defineProperty(proto, 'offsetParent', { configurable: true, get() { return this.parentElement; } });
  try {
    await fn();
  } finally {
    Object.defineProperty(proto, 'offsetParent', real);
  }
}
const focusName = () => {
  const a = document.activeElement;
  return a ? a.getAttribute('aria-label') || a.textContent.trim() || a.tagName : null;
};
const tab = async (shift = false) => {
  const ev = new dom.window.KeyboardEvent('keydown', { key: 'Tab', shiftKey: shift, bubbles: true, cancelable: true });
  window.dispatchEvent(ev);
  await settle();
  return ev;
};
for (const [phone, want] of [[false, 'Close the guest preview'], [true, 'Back to my card']]) {
  test(`the guest preview (${phone ? 'phone' : 'desktop'}): Tab from Back to my card stays inside`, () =>
    withLayout(async () => {
      await mount(h(m.PocketGuestPreview, { pocket: POCKET, onClose: () => {}, phone }));
      const d = $('[data-guest-preview]');
      $('[data-action="back-to-card"]').focus();
      const ev = await tab();
      assert.equal(ev.defaultPrevented, true, 'the trap handled Tab');
      assert.ok(d.contains(document.activeElement), 'focus is still in the preview');
      assert.equal(focusName(), want);
    }));
}
test('the guest preview (desktop): Shift+Tab from Close wraps to Back to my card', () =>
  withLayout(async () => {
    await mount(h(m.PocketGuestPreview, { pocket: POCKET, onClose: () => {}, phone: false }));
    $('[aria-label="Close the guest preview"]').focus();
    const ev = await tab(true);
    assert.equal(ev.defaultPrevented, true, 'the trap handled Shift+Tab');
    assert.ok($('[data-guest-preview]').contains(document.activeElement), 'focus is still in the preview');
    assert.equal(focusName(), 'Back to my card');
  }));

// ---------------------------------------------------------------------------------------------------
// The entry buttons

test('ShareButtons open the sheet and the preview', async () => {
  const v = await mount(h(m.ShareButtons, { pocket: POCKET, className: 'x' }));
  await click(v.host.querySelector('[data-action="share"]'));
  assert.ok($('[data-share-sheet]'));
  await key($('[data-share-sheet]'), 'Escape');
  assert.equal($('[data-share-sheet]'), null);
  await click(v.host.querySelector('[data-action="try-as-guest"]'));
  assert.ok($('[data-guest-preview]'));
});

test('the chat card’s join box carries Share and Try as a guest', async () => {
  g.fetch = async () => {
    throw new Error('offline');
  };
  const F = m.POCKET_FIXTURES;
  const block = structuredClone(F.ready.results.blocks[0]);
  const v = await mount(h(m.MarkdownRenderer, { content: F.ready.reply, results: { version: 1, blocks: [block] }, messageId: 'm-ready' }));
  const entry = v.host.querySelector('[data-share-entry]');
  assert.ok(entry, 'the entry row');
  assert.ok(entry.querySelector('[data-action="share"]'));
  assert.ok(entry.querySelector('[data-action="try-as-guest"]'));
  await click(entry.querySelector('[data-action="share"]'));
  assert.match(document.getElementById($('[data-share-sheet]').getAttribute('aria-labelledby')).textContent, /^Share /);
});

// quiz-share-reads-draft: before pocket_open there is no box, and the card's code is the quiz draft's id (qd_…).
// Share must not read /api/pockets/qd_… (a 404) and must not show "Couldn't read the link from your box.".
const readyCard = async (over) => {
  const F = m.POCKET_FIXTURES;
  const block = { ...structuredClone(F.ready.results.blocks[0]), ...over };
  return mount(h(m.MarkdownRenderer, { content: F.ready.reply, results: { version: 1, blocks: [block] }, messageId: 'm-ready-qd' }));
};

test('quiz-share-reads-draft: Share on a Ready quiz with no box yet says when the link comes, reads nothing, no error', async () => {
  const asked = [];
  g.fetch = async (url) => {
    asked.push(String(url));
    return { ok: false, status: 404, json: async () => ({ error: 'not_found' }) };
  };
  const v = await readyCard({ code: 'qd_fq7k2m', draft: 'qd_fq7k2m', join: null });
  asked.length = 0;
  await click(v.host.querySelector('[data-share-entry] [data-action="share"]'));
  const d = $('[data-share-sheet]');
  assert.ok(d, 'the sheet opens');
  assert.ok(!$('[data-share-failed]'), 'no "Couldn\'t read the link" alert');
  assert.ok(!d.querySelector('[role="alert"]'), 'no alert at all');
  assert.deepEqual(asked.filter((u) => u.includes('/api/pockets/')), [], 'no read of /api/pockets/qd_…');
  assert.equal(d.dataset.shareSheet, 'no-box');
  assert.match($('[data-share-no-box]')?.textContent ?? '(no [data-share-no-box])', /The link is made when you open the quiz/);
  assert.ok(!$('[data-action="copy-invite"]'), 'nothing to copy yet');
  // Try as a guest draws the guest page here and needs no box: it still opens, and still reads nothing.
  await key(d, 'Escape');
  await click(v.host.querySelector('[data-share-entry] [data-action="try-as-guest"]'));
  assert.ok($('[data-guest-preview]'));
  assert.deepEqual(asked.filter((u) => u.includes('/api/pockets/')), []);
});

test('quiz-share-reads-draft: a real box whose read fails still shows the alert with Try again', async () => {
  g.fetch = async () => ({ ok: false, status: 500, json: async () => ({ error: 'boom' }) });
  const v = await readyCard({ code: 'fq7k2m', draft: 'qd_fq7k2m', join: null });
  await click(v.host.querySelector('[data-share-entry] [data-action="share"]'));
  assert.equal($('[data-share-sheet]').dataset.shareSheet, 'failed');
  assert.match($('[data-share-failed]').textContent, /Couldn't read the link from your box\./);
  assert.ok([...$('[data-share-failed]').querySelectorAll('button')].find((b) => b.textContent === 'Try again'));
  assert.ok(!$('[data-share-no-box]'), 'no no-box line on a real box');
});

// no-link-yet-says-when (#2011's design check): before pocket_open the quiz card's join box says *when* the Wi-Fi
// address comes. Opening makes the box, the card's code turns into the box's own and its first read carries
// wifi_url (src/pocket/address.rs join). Once there is a box, "when you open the quiz" would be wrong, so a real box
// with no address yet, the Share sheet (it only shows NoLinkYet when there is a box) and other kits keep the old line.
const WAIT_LINE = "Your box hasn't said its Wi-Fi address yet. It shows here as soon as it does.";
const QUIZ_WHEN_LINE = "Your box hasn't said its Wi-Fi address yet. It shows here when you open the quiz.";

test('no-link-yet-says-when: a Ready quiz with no box yet says the address shows when you open the quiz', async () => {
  g.fetch = async () => ({ ok: false, status: 404, json: async () => ({ error: 'not_found' }) });
  const v = await readyCard({ code: 'qd_fq7k2m', draft: 'qd_fq7k2m', join: null });
  const line = v.host.querySelector('[data-join="full"] [data-no-link]');
  assert.ok(line, 'the join box has a no-link line');
  assert.equal(line.textContent, QUIZ_WHEN_LINE);
});

test('no-link-yet-says-when: a quiz that already has a box keeps "as soon as it does"', async () => {
  g.fetch = async () => {
    throw new Error('offline');
  };
  const v = await readyCard({ code: 'fq7k2m', draft: 'qd_fq7k2m', join: null });
  assert.equal(v.host.querySelector('[data-join="full"] [data-no-link]').textContent, WAIT_LINE);
});

// anywhere-tab-no-box-line (Mira's design-check.md): the From anywhere tab on a quiz with no box yet said "isn't set up
// on this box yet. Same Wi-Fi works now." There is no box, and Same Wi-Fi only works once the quiz is opened, so it says
// when the link is made instead. A quiz that already has a box keeps the old line.
const ANYWHERE_LINE = "The from-anywhere link isn't set up on this box yet. Same Wi-Fi works now.";
const ANYWHERE_WHEN_LINE = 'The from-anywhere link is made when you open the quiz.';
const pickAnywhere = async (v) => {
  const radios = [...v.host.querySelectorAll('[data-join="full"] [role="radio"]')];
  const any = radios.find((r) => r.textContent.includes('From anywhere'));
  assert.ok(any, 'the From anywhere tab');
  await click(any);
  assert.equal(any.getAttribute('aria-checked'), 'true');
};

test('anywhere-tab-no-box-line: From anywhere on a Ready quiz with no box yet says the link is made when you open the quiz', async () => {
  g.fetch = async () => ({ ok: false, status: 404, json: async () => ({ error: 'not_found' }) });
  const v = await readyCard({ code: 'qd_fq7k2m', draft: 'qd_fq7k2m', join: null });
  await pickAnywhere(v);
  const line = v.host.querySelector('[data-join="full"] [data-no-link]');
  assert.ok(line, 'the join box has a no-link line');
  assert.equal(line.textContent, ANYWHERE_WHEN_LINE);
  assert.doesNotMatch(v.host.textContent, /Same Wi-Fi works now/);
  assert.doesNotMatch(line.textContent, /this box/);
});

test('anywhere-tab-no-box-line: From anywhere on a quiz that already has a box keeps the old line', async () => {
  g.fetch = async () => {
    throw new Error('offline');
  };
  const v = await readyCard({ code: 'fq7k2m', draft: 'qd_fq7k2m', join: null });
  await pickAnywhere(v);
  assert.equal(v.host.querySelector('[data-join="full"] [data-no-link]').textContent, ANYWHERE_LINE);
});

test('no-link-yet-says-when: the Share sheet with a box and no address keeps "as soon as it does"', async () => {
  await mount(sheet({ join: { mode: 'none', anywhere_url: null, wifi_url: null } }));
  assert.equal($('[data-share-no-link] [data-no-link]').textContent, WAIT_LINE);
});
