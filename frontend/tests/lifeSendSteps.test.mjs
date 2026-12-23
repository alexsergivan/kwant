// kwant Life, Apps step: "Copy these steps" (no share sheet) goes through copyText, so it works at a plain http
// address, and it says "Copied" only when the steps were copied.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://192.168.1.20:8787/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'location', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'SubmitEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = g.matchMedia = (query) => ({ media: query, matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;
g.fetch = g.window.fetch = async () => new Response('{}', { status: 404, headers: { 'Content-Type': 'application/json' } });

const { React, createRoot, AppsStep, linkStepsText } = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { AppsStep } from './src/components/life/onboarding/AppsStep';
  export { linkStepsText } from './src/life/onboarding';
`);

const COPIED = 'Copied. Paste them into a note or a message to yourself.';
const FAILED = 'I couldn’t copy them. Open this page on a computer instead.';
const STEPS = `${linkStepsText('google')}\nhttp://192.168.1.20:8787/`;

let taken = [];
const setClipboard = (value) => Object.defineProperty(dom.window.navigator, 'clipboard', { value, configurable: true });
/** A plain http address: no clipboard, only the browser's own Copy, which works or refuses. */
const http = (works) => {
  setClipboard(undefined);
  document.execCommand = (cmd) => {
    assert.equal(cmd, 'copy');
    const el = document.activeElement;
    taken.push(el.value.slice(el.selectionStart, el.selectionEnd));
    return works;
  };
};
/** An https address: the clipboard takes the text or says no. */
const https = (works) => {
  document.execCommand = () => assert.fail('the clipboard is there, so the older way is not used');
  setClipboard({
    writeText: async (t) => {
      taken.push(t);
      if (!works) throw new DOMException('Write permission denied.', 'NotAllowedError');
    },
  });
};

let unmount = () => {};
afterEach(() => {
  unmount();
  document.body.replaceChildren();
  taken = [];
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const link = { id: 'calendar_link', group: 'calendar', kind: 'calendar', name: 'Calendar link', meta: 'Reads only', reads: 'Events', sends: false, kept: 'kwant', route: 'link', state: 'not_connected' };
const ob = { step: 'apps', skipped: [], later_at: null, done_at: null, started_at: null, first_read_at: null, life_on: true, can_quick_connect: { mode: 'off', reason: 'needs_key' }, tiles: [link] };

/** The Apps step with "Any calendar, by its link" open: its Copy button and the line under it. */
async function openSteps() {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  unmount = () => root.unmount();
  root.render(React.createElement(AppsStep, { spaceId: 'sp1', phone: false, headingRef: null, setSaver() {}, advance() {}, ob, setOb() {} }));
  await settle();
  host.querySelector('[data-ob-tile="calendar_link"] button').click();
  await settle();
  const box = host.querySelector('[data-ob-send-steps="copy"]');
  assert.ok(box, 'no share sheet here, so it offers to copy');
  return { button: box.querySelector('button'), said: () => box.querySelector('[role="status"]').textContent };
}

for (const [name, works, want] of [
  ['Copy these steps: copied, and it says so', true, COPIED],
  ['Copy these steps: couldn’t copy, so it never says "Copied"', false, FAILED],
]) {
  test(name, async () => {
    const { button, said } = await openSteps();
    assert.equal(button.textContent, 'Copy these steps');
    assert.equal(said(), '');
    for (const address of [http, https]) {
      address(works);
      taken = [];
      button.focus();
      button.click();
      assert.deepEqual(taken, [STEPS], `${address.name}: the copy runs during the click itself`);
      await settle();
      assert.equal(said(), want, address.name);
    }
  });
}
