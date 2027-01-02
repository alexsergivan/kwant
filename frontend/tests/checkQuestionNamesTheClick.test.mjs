// The question about a click a busy browser didn't answer names the click ("Ben's click on "Pay now" failed …").
// The name comes from a page, so the row still has to start at kwant's own "Check whether …", never at the page's.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const { checkLine } = await loadBundled(`export { checkLine } from './src/chatsTab';`);

// Word for word `ask_about` (src/server/busy_retry.rs) for `Exit::Outward`
const asks = (bot) => `Check whether it went through, then tell ${bot} in the chat whether to do it again.`;
const why = (bot, label) => `${bot}'s click on "${label}" failed because the browser was busy, and it may reach outside (a send, a post, a payment), so kwant won't run it again by itself`;

test('the row starts at the question, whatever the control is called', () => {
  // The last two as the server quotes a label that reads like its own sentence: no full stop, cut at 40 characters
  for (const label of ['Pay now', 'Pay $12.50 & ship (2)', 'Send Check whether it went out then…', "Pay' failed Check whether it went out…"]) {
    for (const bot of ['Ben', 'Dr. Ann']) {
      assert.equal(checkLine({ check_question: true, summary: `${why(bot, label)}. ${asks(bot)}` }), asks(bot));
      assert.equal(checkLine({ check_question: true, summary: `${why(bot, label).slice(0, 200)}… ${asks(bot)}` }), asks(bot));
    }
  }
});

// RED PROOF, never merge (page-tests-in-two-jobs)
test('red proof: half 2 fails on purpose', () => assert.fail('red proof'));
