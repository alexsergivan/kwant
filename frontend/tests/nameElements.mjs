// A failed `assert.equal(element, null)` makes Node print everything that hangs on the element, React's whole tree
// included: one such failure grew to 10 GB and was killed before it could say which check it was. With this file loaded,
// `equal` and `notEqual` (and their strict twins) name the element instead: '<button aria-label="Undo">Undo</button>' !== null.
//
// It never decides whether a check passes. A check that holds, or has no element in it, goes to Node's own function as it is.
// A check that doesn't hold goes there too, with a short text in the element's place.
//
// `npm test` loads this before every test file. To run one file, load it the same way, or the check has no guard:
//   node --import ./tests/pinLocale.mjs --import ./tests/nameElements.mjs --test tests/x.test.mjs
import assert from 'node:assert/strict';
import { syncBuiltinESMExports } from 'node:module';

const isNode = (v) => v !== null && typeof v === 'object' && typeof v.nodeType === 'number' && typeof v.nodeName === 'string';
const cut = (s, n) => (s.length > n ? `${s.slice(0, n)}…` : s);

/** An element as one short line of markup, class and style last. Other objects by kind, everything else as it is. */
function short(v) {
  if (v === null || (typeof v !== 'object' && typeof v !== 'function')) return v;
  if (!isNode(v)) return Object.prototype.toString.call(v);
  try {
    const text = cut((v.textContent ?? '').replace(/\s+/g, ' ').trim(), 60);
    if (v.nodeType !== 1) return text ? `${v.nodeName} ${text}` : v.nodeName;
    const late = (a) => Number(a.name === 'class' || a.name === 'style');
    const attrs = [...(v.attributes ?? [])].sort((a, b) => late(a) - late(b)).map((a) => ` ${a.name}="${cut(a.value, 60)}"`);
    const tag = v.nodeName.toLowerCase();
    return `<${tag}${cut(attrs.join(''), 200)}>${text}</${tag}>`;
  } catch {
    return v.nodeName; // a test's own stand-in for an element, with less on it than a real one
  }
}

const here = import.meta.url;
function guard(real, holds) {
  return function (...args) {
    const [actual, expected, ...message] = args;
    try {
      if (args.length < 2 || !(isNode(actual) || isNode(expected)) || holds(actual, expected)) return real.apply(this, args);
      const a = short(actual);
      let e = short(expected);
      // Two elements can read the same. Node must still see two different values.
      if (actual !== expected && a === e) e = `another ${e}`;
      real.call(this, a, e, ...message);
    } catch (err) {
      // Take this file's own line out, so the first line of the stack is the test's.
      if (err instanceof assert.AssertionError) err.stack = err.stack.split('\n').filter((l) => !l.includes(here)).join('\n');
      throw err;
    }
    throw new Error('nameElements.mjs let a failed check through');
  };
}

assert.equal = assert.strictEqual = guard(assert.strictEqual, (a, b) => Object.is(a, b));
assert.notEqual = assert.notStrictEqual = guard(assert.notStrictEqual, (a, b) => !Object.is(a, b));
syncBuiltinESMExports(); // for `import { equal } from 'node:assert/strict'`
