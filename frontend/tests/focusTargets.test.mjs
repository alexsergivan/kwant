// guest-preview-tab-trap (autonomy/guest-preview-tab-trap/brief.md): the modal trap's list (focusTargets in escape.ts)
// holds only what Tab can reach. Controls disabled through an ancestor <fieldset disabled>, and anything inside an
// inert block, are left out, so the trap sees the real last item and wraps instead of letting Tab leave the dialog.
// jsdom has no layout (offsetParent is always null), so the tests stub offsetParent; without the stub the filter
// would drop everything but the focused element and the test would pass even without the fix.
import assert from 'node:assert/strict';
import test, { before, after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'KeyboardEvent']) {
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
const m = await loadBundled(`export { focusTargets } from './src/escape';`);

const proto = dom.window.HTMLElement.prototype;
const real = Object.getOwnPropertyDescriptor(proto, 'offsetParent');
before(() => Object.defineProperty(proto, 'offsetParent', { configurable: true, get() { return this.parentElement; } }));
after(() => Object.defineProperty(proto, 'offsetParent', real));

const fixture = () => {
  const host = document.createElement('div');
  host.innerHTML = `<div><button>Close</button><button>Back</button><form inert><fieldset disabled><input type="radio"><input><button>Go</button></fieldset></form><div inert><a href="#">x</a></div></div>`;
  document.body.appendChild(host);
  return host.firstElementChild;
};
const names = (els) => els.map((el) => el.textContent || el.outerHTML.slice(0, 30));

test('focusTargets: a disabled fieldset and an inert block add nothing to the trap', () => {
  const root = fixture();
  assert.deepEqual(names(m.focusTargets(root, null)), ['Close', 'Back']);
  root.parentElement.remove();
});

test('focusTargets: the focused element counts even when hidden; attribute-disabled and tabindex -1 do not', () => {
  const host = document.createElement('div');
  host.innerHTML = `<div><button>One</button><button disabled>Off</button><span tabindex="-1">Skip</span><span tabindex="0">Two</span><button hidden-box>Three</button></div>`;
  document.body.appendChild(host);
  const root = host.firstElementChild;
  const three = root.querySelector('[hidden-box]');
  Object.defineProperty(three, 'offsetParent', { configurable: true, get: () => null });
  assert.deepEqual(names(m.focusTargets(root, null)), ['One', 'Two']);
  assert.deepEqual(names(m.focusTargets(root, three)), ['One', 'Two', 'Three']);
  host.remove();
});

// dialog-focus-holds (autonomy/dialog-focus-holds/brief.md, Rigel's #1686 qa.md finding 1): the fixture above puts the
// disabled fieldset inside an inert form, so the inert filter alone drops it. This one has no inert block, so only
// `:disabled` (not `[disabled]`) leaves the fieldset's button out.
test('focusTargets: a disabled fieldset outside any inert block adds nothing', () => {
  const host = document.createElement('div');
  host.innerHTML = `<div><button>Close</button><fieldset disabled><button>X</button><input></fieldset></div>`;
  document.body.appendChild(host);
  assert.deepEqual(names(m.focusTargets(host.firstElementChild, null)), ['Close']);
  host.remove();
});

// export-everything-screen: "Confirm it's you" has its token field in a fold. Tab from the fold's own line has to go on
// into it, not back to the top, and what a shut fold hides is not the last thing Tab reaches.
test('focusTargets: a fold counts as its own line, and as what is in it only while it is open', () => {
  const host = document.createElement('div');
  host.innerHTML = `<div><button>Close</button><details><summary>Other setups</summary><p><button>Continue</button></p></details></div>`;
  document.body.appendChild(host);
  const root = host.firstElementChild;
  assert.deepEqual(names(m.focusTargets(root, null)), ['Close', 'Other setups']);
  root.querySelector('details').open = true;
  assert.deepEqual(names(m.focusTargets(root, null)), ['Close', 'Other setups', 'Continue']);
  host.remove();
});
