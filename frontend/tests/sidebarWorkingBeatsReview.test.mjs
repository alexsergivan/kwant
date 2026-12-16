// Oleks, Dec 6: "architect is working but in sidebar it still waiting for me". A bot with a result to review (rank 3)
// kept "Waiting for you · To review: …" on its team row while its chat header said Working. A working bot's list row
// now says Working; the review stays in the Inbox and the team header's "N to review". Asks still win.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const s = await loadBundled(`export * from './src/statusLine';`);
const read = (f) => readFileSync(new URL(`../${f}`, import.meta.url), 'utf8');

const review = { rank: 3, line: 'To review: binance PR #10' };

test('a working bot drops its review, failure or finished line from its list row', () => {
  assert.equal(s.listRowAttention(review, 'Working on the weekly plan'), undefined);
  assert.equal(s.listRowAttention(review, 'Working here'), undefined);
  assert.equal(s.listRowAttention({ rank: 2, line: 'Failed: deploy' }, 'Working here'), undefined);
  assert.equal(s.listRowAttention({ rank: 4, line: 'Finished: legend' }, 'Double-checking the result'), undefined);
});

test('an open ask, a queued turn or an idle bot keeps its attention line', () => {
  const ask = { rank: 1, line: 'Asked you a question' };
  assert.equal(s.listRowAttention(ask, 'Working here'), ask);
  assert.equal(s.listRowAttention(review, undefined), review);
  assert.equal(s.listRowAttention(review, 'Waiting to work here'), review);
  assert.equal(s.listRowAttention(review, 'Needs you in the browser'), review);
  assert.equal(s.listRowAttention(undefined, 'Working here'), undefined);
});

test('the row then reads Working, the same word as the chat header', () => {
  const att = s.listRowAttention(review, 'Working on the weekly plan');
  const busyLine = att ? att.line : 'Working on the weekly plan';
  const sl = s.rowStatus({ busyLine, warn: false, asked: false, attRank: att?.rank, attLine: !!att, status: 'working' });
  assert.deepEqual(sl, { kind: 'working', detail: 'on the weekly plan' });
  assert.equal(s.botStatusLine('working').kind, sl.kind);
});

test('only list rows use the rule; phone Chats rows keep their section line, the team count keeps the review', () => {
  const src = read('src/components/Sidebar.tsx');
  assert.match(src, /const listAtt = !pin && !chat \? listRowAttention\(attOf\.get\(k\.id\), busyKwants\[k\.id\]\) : undefined;/);
  assert.match(src, /const att = pin\?\.att \?\? chat\?\.att \?\? listAtt;/);
  assert.match(src, /const r = rankOf\.get\(id\);\n\s+if \(r === 1\) c\.needs\+\+;\n\s+else if \(r === 2\) c\.stuck\+\+;\n\s+else if \(r === 3\) c\.review\+\+;/);
});
