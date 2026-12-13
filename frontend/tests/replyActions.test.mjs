// replies-never-empty (#1807): the Stopped line a Stop leaves, and a reply with no words, get no 👍/👎 and no Copy.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/replyActions';`);
const chat = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');

test('a reply with words gets the thumbs and Copy', () => {
  assert.equal(m.replyRateable('Here are both prices.', null), true);
  assert.equal(m.replyRateable('Here are both prices.', JSON.stringify({ ran_on: { model: 'claude-haiku-4-5' } })), true);
  assert.equal(m.replyRateable('Two problems.', { kind: 'turn_failed' }), true, 'only the Stopped line and empty replies lose them');
});

test('the line a Stop leaves gets neither', () => {
  assert.equal(m.replyRateable('Stopped. You stopped this reply.', JSON.stringify({ kind: 'stopped_by_person' })), false);
  assert.equal(m.replyRateable('Stopped. You stopped this reply.', { kind: 'stopped_by_person', activity: { steps: [] } }), false);
});

test('a reply with no words gets neither', () => {
  for (const text of ['', '   ', '\n\n', null, undefined]) assert.equal(m.replyRateable(text, null), false, JSON.stringify(text));
});

test('ChatView draws the thumbs and Copy only for a rateable reply', () => {
  assert.match(chat, /const rateable = replyRateable\(text, msg\.meta\);/);
  assert.match(chat, /\{onReact && rateable && \(\s*<ReactionButtons/);
  assert.match(chat, /\{rateable && <CopyGhost copied=/);
  assert.equal(chat.match(/<ReactionButtons\b/g).length, 1, 'one place draws the thumbs');
  assert.equal(chat.match(/<CopyGhost\b/g).length, 1, 'one place draws Copy');
});
