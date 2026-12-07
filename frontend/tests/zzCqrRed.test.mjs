// rigel QA for ci-queue-relief #1840: a deliberately failing test. Never merge.
import assert from 'node:assert/strict';
import test from 'node:test';

test('cqr red proof: this assertion fails on purpose', () => {
  assert.equal(1 + 1, 3);
});
