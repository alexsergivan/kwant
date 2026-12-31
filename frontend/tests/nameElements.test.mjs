// failed-page-check-names-its-element: a failed check on an element says which element, in one short line, and the guard
// (nameElements.mjs) never changes whether a check passes.
import { readFileSync } from 'node:fs';
import test from 'node:test';
import './nameElements.mjs';
import assert, { equal as namedEqual } from 'node:assert/strict';
import { JSDOM } from 'jsdom';

const { document } = new JSDOM(
  '<main><button class="kw-focus" aria-label="Undo">Undo</button><ul><li>Same</li><li>Same</li></ul></main>',
).window;
const undo = document.querySelector('button');
const [one, two] = document.querySelectorAll('li');
const UNDO = '<button aria-label="Undo" class="kw-focus">Undo</button>';

// Stands in for React's tree on the element: counts every look at it.
let looks = 0;
for (const el of [undo, one, two]) {
  Object.defineProperty(el, '__reactFiber$x', { enumerable: true, get: () => ((looks += 1), 'x'.repeat(5000)) });
}

/** What `check` throws. No assert in here: this file tests assert itself. */
function thrown(check) {
  try {
    check();
  } catch (err) {
    return err;
  }
  throw new Error(`passed, and should have failed: ${check}`);
}

const SAME = ['equal', 'strictEqual'];
const OTHER = ['notEqual', 'notStrictEqual'];

for (const name of [...SAME, ...OTHER]) {
  const same = SAME.includes(name);

  test(`${name}: passes and fails as Object.is says, with an element and without`, () => {
    const values = [undo, one, two, document, null, undefined, 0, -0, NaN, '', UNDO, 'a', {}, [undo]];
    for (const a of values) {
      for (const b of values) {
        const check = () => assert[name](a, b);
        if (Object.is(a, b) === same) check();
        else if (!(thrown(check) instanceof assert.AssertionError)) throw new Error('failed with something else');
      }
    }
  });

  test(`${name}: a failure names the element, never looks into it, and points at this file`, () => {
    looks = 0;
    const err = thrown(() => (same ? assert[name](undo, null) : assert[name](undo, undo)));
    if (looks !== 0) throw new Error(`looked into the element ${looks} times`);
    assert.ok(err.message.includes(UNDO), err.message);
    assert.ok(err.message.length < 200, err.message);
    assert.equal(err.actual, UNDO);
    assert.equal(err.expected, same ? null : UNDO);
    assert.equal(err.operator, same ? 'strictEqual' : 'notStrictEqual');
    assert.match(err.stack.split('\n').find((l) => /^ {4}at /.test(l)), /nameElements\.test\.mjs/);
  });

  test(`${name}: without an element a failure reads as Node writes it`, () => {
    const err = thrown(() => (same ? assert[name]('a', 'b') : assert[name]('a', 'a')));
    assert.match(err.message, same ? /^Expected values to be strictly equal:\n\n'a' !== 'b'\n$/ : /strictly unequal to: 'a'$/);
    assert.equal(err.generatedMessage, true);
    assert.match(err.stack.split('\n').find((l) => /^ {4}at /.test(l)), /nameElements\.test\.mjs/);
  });

  test(`${name}: the test's own message stays`, () => {
    const err = thrown(() => (same ? assert[name](undo, null, 'Undo is gone') : assert[name](undo, undo, 'Undo is gone')));
    assert.match(err.message, /^Undo is gone/);
    assert.equal(err.actual, UNDO);
  });
}

test('two elements that read the same are told apart', () => {
  const err = thrown(() => assert.equal(one, two));
  assert.equal(err.actual, '<li>Same</li>');
  assert.equal(err.expected, 'another <li>Same</li>');
});

test('a long element is cut', () => {
  const long = document.createElement('p');
  long.className = 'x '.repeat(500);
  long.textContent = 'word '.repeat(500);
  assert.ok(thrown(() => assert.equal(long, null)).actual.length < 200);
});

test('a stand-in for an element fails the same way', () => {
  assert.equal(thrown(() => assert.equal({ nodeType: 1, nodeName: 'P', attributes: 5 }, null)).actual, 'P');
});

test('a named import has the guard too', () => {
  assert.equal(thrown(() => namedEqual(undo, null)).actual, UNDO);
});

test('npm test loads the guard before every file', () => {
  const { scripts } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  assert.match(scripts.test, /--import \.\/tests\/nameElements\.mjs .*--test /);
});
