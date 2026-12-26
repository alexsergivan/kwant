// The live connection says "signed out": the sign-in screen shows at once, also when the start screen's own check would
// never be answered. Before, the app then stayed open without live updates for good.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
after(() => dom.window.close());

let checks = 0;
let hang = false;
g.fetch = g.window.fetch = (url) => {
  if (String(url) !== '/api/auth/status') return Promise.resolve(new Response('{}'));
  checks++;
  return hang ? new Promise(() => {}) : Promise.resolve(new Response(JSON.stringify({ auth_required: true, authenticated: true })));
};
const m = await loadBundled(`
  export { createElement } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { AuthGate } from './src/components/AuthGate';
`);
// The event App.tsx fires when the live connection's check says "signed out".
const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
const auth = readFileSync(new URL('../src/auth.ts', import.meta.url), 'utf8');
const fired = app.match(/onSignedOut: \(\) => window\.dispatchEvent\(new Event\((\w+)\)\)/)[1];
const SIGNED_OUT = auth.match(new RegExp(`${fired} = '([^']+)'`))[1];

const text = () => document.body.textContent;
async function until(what, get) {
  for (const end = Date.now() + 5000; !get(); await new Promise((r) => setTimeout(r, 10))) {
    if (Date.now() > end) assert.fail(`still missing: ${what}. On screen: ${text().slice(0, 200)}`);
  }
}
async function open(t) {
  checks = 0;
  hang = false;
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  t.after(() => {
    m.flushSync(() => root.unmount());
    host.remove();
  });
  m.flushSync(() => root.render(m.createElement(m.AuthGate, null, 'The app')));
  await until('the app', () => text().includes('The app'));
}
const fire = (name) => m.flushSync(() => dom.window.dispatchEvent(new dom.window.Event(name)));

test('Signed out, and the start screen’s own check would hang: the sign-in screen shows', async (t) => {
  await open(t);
  hang = true;
  fire(SIGNED_OUT);
  await until('the sign-in screen', () => text().includes('Your session ended. Sign in again to continue.'));
  assert.doesNotMatch(text(), /The app/);
  assert.equal(checks, 1, 'nobody asks a second time');
});

test('A 401 from any other request still asks first, so one odd answer closes nothing (guard)', async (t) => {
  await open(t);
  fire('kwnt:unauthorized');
  await until('a second check', () => checks === 2);
  await new Promise((r) => setTimeout(r, 30));
  assert.match(text(), /The app/);
});
