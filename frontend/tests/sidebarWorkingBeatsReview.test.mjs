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

// sidebar-quiet-bot-keeps-its-review: a bot parked on a usage limit has no turn running, so its row says what waits on
// the person (stuck, to review, finished). A bot whose model went silent still has its turn, so only a failure shows.
// The lines come from h4Status's own builders, so a changed sentence can't slip past the rule.
const h4 = await loadBundled(`export * from './src/h4Status';`);
const now = Date.parse('2026-12-21T15:40:00Z');
const ranked = [
  { rank: 2, line: 'Failed: deploy' },
  { rank: 3, line: 'To review: binance PR #10' },
  { rank: 4, line: 'Finished: legend' },
];
const h4Line = (over) => ({ kwant_id: 'k1', held: [], ...over });
const limitLines = ['2026-12-21T16:42:00Z', '2026-12-22T09:10:00Z', '2027-01-20T09:10:00Z', undefined].map((back_at) =>
  h4.h4LimitLine(h4Line({ status: 'queued', reason_code: 'usage_limit', back_at }), now));
const quietLines = ['Claude', 'Codex', undefined].flatMap((label) => ['2026-12-21T15:36:00Z', undefined].map((since) =>
  h4.h4QuietLine(h4Line({ status: 'quiet', reason_code: 'model_silent', since, waits_on: { kind: 'model', label } }))));

/** The row's status as Sidebar builds it, and the header's as App does (its `working` is read from App.tsx below). */
const rowOf = (att, line, status) => {
  const shown = s.listRowAttention(att, line);
  const { asked, attLine } = s.attentionRowInput(shown);
  return s.rowStatus({ busyLine: asked?.line ?? attLine ?? line, warn: att.rank === 1, asked: !!asked, attRank: shown?.rank, attLine: !!attLine, status });
};
const headOf = (att, line, working) =>
  s.headStatusLine({ working, subtitle: 'Role', attention: s.attentionStatus(att, { working: s.liveLineHides(line, att.rank) }) });

test('a bot parked on a usage limit keeps its failure, review or finished line', () => {
  for (const line of limitLines) {
    assert.ok(line);
    for (const att of ranked) assert.equal(s.listRowAttention(att, line), att, `${line} · rank ${att.rank}`);
  }
});

test('a bot whose model went silent keeps its failure', () => {
  for (const line of quietLines) {
    assert.ok(line);
    assert.equal(s.listRowAttention(ranked[0], line), ranked[0], line);
  }
});

test('a bot whose model went silent still says Working over a review or a finished item: its turn is running', () => {
  for (const line of quietLines) for (const att of ranked.slice(1)) assert.equal(s.listRowAttention(att, line), undefined, `${line} · rank ${att.rank}`);
});

test('a task named after a limit or a silence is still a working bot', () => {
  for (const line of ['Working on Back to school · usage limit', 'Working on No word from Claude', 'Working on Waits for the usage limit']) {
    for (const att of ranked) assert.equal(s.listRowAttention(att, line), undefined, line);
  }
});

test('the chat header says the same as the row for a parked, a silent and a working bot', () => {
  const words = { 2: 'Stuck · deploy', 3: 'To review · binance PR #10', 4: 'Done · legend' };
  for (const att of ranked) {
    for (const line of limitLines) {
      assert.equal(s.statusLineText(rowOf(att, line, 'queued')), words[att.rank], `row: ${line}`);
      assert.equal(s.statusLineText(headOf(att, line, false)), words[att.rank], `header: ${line}`);
    }
    for (const line of quietLines) {
      const row = rowOf(att, line, 'working');
      const head = headOf(att, line, true);
      assert.equal(row.kind, att.rank === 2 ? 'stuck' : 'working', `row: ${line} · rank ${att.rank}`);
      assert.equal(head.kind, row.kind, `header: ${line} · rank ${att.rank}`);
    }
    assert.equal(rowOf(att, 'Working here', 'working').kind, 'working');
    assert.equal(headOf(att, 'Working here', true).kind, 'working');
  }
  const ask = { rank: 1, line: 'Asked you a question', needs: { line: 'Asked you a question' } };
  for (const line of [...limitLines, ...quietLines, 'Working here']) {
    assert.equal(rowOf(ask, line, 'needs_you').kind, 'waiting', line);
    assert.equal(headOf(ask, line, false).kind, 'waiting', line);
  }
});

test('App builds the header from the row\'s own rule', () => {
  assert.ok(/attentionStatus\(botWaits, \{\s*working: liveLineHides\(busyKwants\[botWaits\.kwant\.id\], botWaits\.rank\),/.test(read('src/App.tsx')), 'headAttention asks liveLineHides');
});

// sidebar-parked-bot-standing-by: a bot parked on a usage limit with nothing waiting has no turn running. Its row said
// "Working · Back 16:42 · usage limit" while its chat header said "Standing by"; now both stand by, the limit line kept.
test('a parked bot\'s limit line reads Standing by, its words kept', () => {
  const back = h4.h4LimitLine(h4Line({ status: 'queued', reason_code: 'usage_limit', back_at: '2026-12-21T16:42:00Z' }), now);
  assert.match(back, /^Back .+ · usage limit$/);
  assert.deepEqual(s.busyStatus(back), { kind: 'standing', detail: back });
  assert.equal(s.statusLineText(s.busyStatus(back)), `Standing by · ${back}`);
});

test('a parked bot with no time to come back reads Standing by', () => {
  const waits = h4.h4LimitLine(h4Line({ status: 'queued', reason_code: 'usage_limit' }), now);
  assert.equal(waits, 'Waits for the usage limit');
  assert.deepEqual(s.busyStatus(waits), { kind: 'standing', detail: waits });
});

test('a parked bot with nothing waiting says Standing by in its row and its header', () => {
  for (const line of limitLines) {
    const row = s.rowStatus({ busyLine: line, warn: false, asked: false, attLine: false, status: 'queued' });
    const head = s.headStatusLine({ working: false, subtitle: 'Role', attention: s.attentionStatus(undefined, { working: s.liveLineHides(line, 5) }) });
    assert.equal(row.kind, 'standing', `row: ${line}`);
    assert.equal(s.statusLineText(row), `Standing by · ${line}`, `row: ${line}`);
    assert.equal(head.kind, row.kind, `header: ${line}`);
    assert.equal(s.botStatusLine('queued', { busyLine: line }).kind, 'standing', `card: ${line}`);
  }
});

test('working, silent and queued lines keep their kinds', () => {
  assert.equal(s.busyStatus('Working on the weekly plan').kind, 'working');
  assert.equal(s.busyStatus('Double-checking the result').kind, 'working');
  for (const line of ['Working on Back to school · usage limit', 'Working on Waits for the usage limit']) assert.equal(s.busyStatus(line).kind, 'working', line);
  for (const line of quietLines) assert.equal(s.busyStatus(line).kind, 'working', line);
  assert.deepEqual(s.busyStatus('Waiting to work here'), { kind: 'standing', detail: 'queued here' });
  assert.equal(s.busyStatus('Asked you a question').kind, 'waiting');
  assert.equal(s.busyStatus('Needs you in the browser').kind, 'waiting');
});
