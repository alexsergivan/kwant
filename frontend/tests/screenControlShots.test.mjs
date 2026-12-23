// screen-control-s4b: "What Mia saw", the pictures of this Mac's screen under a bot's message, and the viewer.
// Rows as the server posts them (#2236): one message per picture, `made_with: "screen"`. Made-up names only.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame', 'MutationObserver']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
g.ResizeObserver = dom.window.ResizeObserver;
g.CSS ??= { escape: (v) => String(v) };
g.fetch = dom.window.fetch = async () => new Response('[]', { headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ChatView } from './src/components/ChatView';
  export { ImageViewer } from './src/components/Attachments';
  export { arrangeSharedFiles, groupScreenShots } from './src/sharedFiles';
`);

const MIA = '7a1d2c3b-0000-4000-8000-0000000000a1';
const kwants = [{ id: MIA, name: 'Mia', title: '', avatar_sprite: 'mouse' }];
const at = (s) => new Date(Date.UTC(2026, 11, 22, 9, 0, s)).toISOString();
const you = (id, s) => ({ id, sender_role: 'user', sender_id: 'me', text: 'Write the note', created_at: at(s), tokens_used: 0 });
const reply = (id, s) => ({ id, sender_role: 'kwant', sender_id: 'Mia', text: 'The note is written.', created_at: at(s), tokens_used: 0 });
const pic = (n, s, over = {}) => ({
  id: `s${n}`, sender_role: 'kwant', sender_id: 'Mia', text: `Shared screen-zoom-${n}.png`, created_at: at(s), tokens_used: 0,
  meta: JSON.stringify({ kind: 'file', kwant_id: MIA, auto: true, made_with: 'screen', attachments: [{ id: `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`, name: `screen-zoom-${n}.png`, mime: 'image/png', size: 5000 + n }], ...over }),
});
const pics = (n) => Array.from({ length: n }, (_, i) => pic(i + 1, i + 1));

let unmount = [];
afterEach(() => {
  for (const u of unmount) u();
  unmount = [];
});
const chat = (messages, live = false) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  unmount.push(() => (root.unmount(), host.remove()));
  m.flushSync(() => root.render(m.React.createElement(m.ChatView, {
    title: 'Mia', subtitle: '', messages, streamingText: live ? 'Writing' : '', streamingThinking: '', isStreaming: live, streamingSpeakerName: live ? 'Mia' : undefined,
    pendingApprovals: [], onSendMessage() {}, onResolveApproval() {}, kwants, teams: [],
  })));
  return host;
};
const group = (h) => h.querySelector('[data-screen-shots]');
const tiles = (h) => [...h.querySelectorAll('[data-shot]')].map((x) => Number(x.getAttribute('data-shot')));
const click = (el) => m.flushSync(() => el.click());
const viewer = () => document.querySelector('[role="dialog"]');
const key = (k) => m.flushSync(() => document.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })));

test('after the run: the newest is large, all are small below, in one group under the reply', () => {
  const h = chat([you('u', 0), ...pics(3), reply('r', 10)]);
  assert.equal(h.querySelectorAll('[data-screen-shots]').length, 1);
  assert.equal(group(h).getAttribute('data-screen-shots'), 'done');
  assert.equal(group(h).getAttribute('aria-label'), 'What Mia saw');
  assert.ok(h.querySelector('[data-shot-large] img').src.includes('000000000003'));
  assert.deepEqual(tiles(h), [1, 2, 3]);
  assert.ok(h.textContent.indexOf('The note is written.') < h.textContent.indexOf('What Mia saw'));
});

test('while the bot works: small ones only', () => {
  const h = chat([you('u', 0), ...pics(2)], true);
  assert.equal(group(h).getAttribute('data-screen-shots'), 'running');
  assert.ok(!h.querySelector('[data-shot-large]'));
  assert.deepEqual(tiles(h), [1, 2]);
});

test('nothing is said that the server didn’t send: no file name, step, app or time', () => {
  const h = chat([you('u', 0), ...pics(3), reply('r', 10)]);
  assert.doesNotMatch(h.innerHTML, /screen-zoom/);
  assert.ok(!h.querySelector('[data-shared-auto]'));
  assert.equal(group(h).textContent.replace(/\d+/g, '#'), 'What Mia sawOpen # screenshots#');
});

test('six show; with seven, the last five and a “+2” that opens the first', () => {
  assert.deepEqual(tiles(chat([you('u', 0), ...pics(6), reply('r', 10)])), [1, 2, 3, 4, 5, 6]);
  const h = chat([you('u', 0), ...pics(7), reply('r', 10)]);
  assert.deepEqual(tiles(h), [3, 4, 5, 6, 7]);
  const more = h.querySelector('[data-shots-more]');
  assert.equal(more.textContent, '+2');
  click(more);
  assert.ok(viewer().textContent.includes('Screenshot 1 of 7'));
});

test('each opens in the chat’s viewer, which steps with buttons and arrow keys and stops at both ends', () => {
  const h = chat([you('u', 0), ...pics(3), reply('r', 10)]);
  const second = h.querySelector('[data-shot="2"]');
  assert.equal(second.getAttribute('aria-label'), 'Open screenshot 2 of 3');
  second.focus();
  click(second);
  const label = (t) => viewer().querySelector(`[aria-label="${t}"]`);
  assert.ok(viewer().textContent.includes('Screenshot 2 of 3'));
  click(label('Next picture'));
  assert.ok(viewer().textContent.includes('Screenshot 3 of 3'));
  assert.equal(label('Next picture').getAttribute('aria-disabled'), 'true');
  key('ArrowRight');
  assert.ok(viewer().textContent.includes('Screenshot 3 of 3'));
  key('ArrowLeft');
  key('ArrowLeft');
  assert.ok(viewer().textContent.includes('Screenshot 1 of 3'));
  key('Escape');
  assert.ok(!viewer());
  assert.ok(document.activeElement === second, 'the focus goes back to the picture');
});

test('one picture: the large one alone, with nothing to step through', () => {
  const h = chat([you('u', 0), pic(1, 1), reply('r', 10)]);
  assert.deepEqual(tiles(h), []);
  assert.ok(!h.querySelector('[data-shots-open]'));
  click(h.querySelector('[data-shot-large]'));
  assert.ok(viewer().textContent.includes('Screenshot'));
  assert.ok(!viewer().querySelector('[aria-label="Next picture"]'));
});

test('a picture that won’t load leaves its place, not a broken image', () => {
  const h = chat([you('u', 0), ...pics(2), reply('r', 10)]);
  const img = h.querySelector('[data-shot="1"] img');
  m.flushSync(() => img.dispatchEvent(new window.Event('error')));
  assert.ok(h.querySelector('[data-shot="1"] [data-shot-broken]'));
});

test('two looks with the same name and size are two pictures, oldest first', () => {
  const same = (n, s) => {
    const p = pic(n, s);
    p.meta = p.meta.replace(/screen-zoom-\d/, 'screen-zoom-1').replace(/"size":\d+/, '"size":5000');
    return p;
  };
  const a = m.groupScreenShots(m.arrangeSharedFiles([you('u', 0), same(1, 1), same(2, 2), same(3, 3), reply('r', 10)], kwants), kwants);
  assert.deepEqual([...a.shots.values()].map((l) => l.map((x) => x.id)), [['s1', 's2', 's3']]);
  assert.equal(a.earlier.size, 0);
});

// ---- what must stay as it was; these pass on the old code too

test('guard: a file any other tool made is drawn as it was, and so is an older server’s chat', () => {
  const h = chat([you('u', 0), pic(1, 1, { made_with: 'images' }), reply('r', 10)]);
  assert.ok(!group(h));
  assert.ok(h.querySelector('[data-shared-auto]'));
  assert.ok(h.innerHTML.includes('screen-zoom-1.png'));
});

test('guard: the viewer for a single picture has no step buttons and keeps its file name', () => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  unmount.push(() => (root.unmount(), host.remove()));
  m.flushSync(() => root.render(m.React.createElement(m.ImageViewer, { file: { id: 'f1', name: 'cat.png', mime: 'image/png', size: 9 }, onClose() {} })));
  assert.ok(viewer().textContent.includes('cat.png'));
  assert.ok(!viewer().querySelector('[aria-label$="picture"]'));
});
