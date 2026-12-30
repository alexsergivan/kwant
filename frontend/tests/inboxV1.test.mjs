// 0.9.0 V1 review inbox (release-090/designs/v1-review-inbox.md, verification-plan.md D1–D5): the Approve all
// runner, the badge, H5 rank 3 "To review", the two-pane queue, and the Mission board / Dev desk entry points.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export * as store from './src/inboxStore';
  export { inboxApi, InboxError, inboxBadge, verdictShort, cmpSortKey, INBOX_FIXTURE, INBOX_FIXTURE_EMPTY, FIXTURE_BATCH, FIXTURE_REVIEW_ITEMS, FIXTURE_OLEKS_1054, OLEKS_1054_PATHS } from './src/api/inbox';
  export { attentionRows, attentionRank, PINNED_RANK, rollupLabel } from './src/chatsTab';
  export { InboxNew } from './src/components/InboxNew';
  export { TaskCard } from './src/components/MissionBoardView';
`);
const { React, store: s, inboxApi, InboxError } = m;
const html = (el) => m.renderToStaticMarkup(el);
const doc = (h) => new DOMParser().parseFromString(`<body>${h}</body>`, 'text/html');
const clone = (x) => JSON.parse(JSON.stringify(x));

const seed = (data = clone(m.INBOX_FIXTURE)) => {
  s.inboxStore.reset();
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  return data;
};

test('badge: counts.badge when the server sends it, else unseen + pre-push', () => {
  assert.equal(m.inboxBadge({ counts: { badge: 13 } }, { unseen: { total: 2 } }, 1), 13);
  assert.equal(m.inboxBadge({ counts: {} }, { unseen: { total: 2 } }, 1), 3);
  assert.equal(m.inboxBadge(null, null, 0), 0);
});

test('Approve all: one at a time with verdict_id; a stale item comes back on its own and the rest carry on', async () => {
  seed();
  const calls = [];
  inboxApi.verify = async (taskId, verdictId) => {
    calls.push([taskId, verdictId]);
    if (taskId === m.FIXTURE_BATCH[1].task_id) throw new InboxError(409, 'stale', 'stale', ['src/a.ts']);
  };
  await s.approveAll();
  const b = s.inboxStore.get().batch;
  assert.deepEqual(calls, m.FIXTURE_BATCH.map((i) => [i.task_id, i.verdict.id]), 'every item, in order, each with its verdict id');
  assert.deepEqual(b.rows.map((r) => r.status), ['approved', 'came_back', 'approved', 'approved', 'approved']);
  assert.equal(b.running, false);
  const back = s.inboxStore.get().data.items.find((i) => i.id === m.FIXTURE_BATCH[1].id);
  assert.equal(back?.group, 'failed_or_stuck', 'its own row in Failed or stuck');
  assert.match(s.inboxStore.get().notice.text, /Approved 4 of 5 · 1 came back/);
});

test('Approve all: "Stop after this one" finishes the current item and leaves the rest', async () => {
  seed();
  let n = 0;
  inboxApi.verify = async () => {
    n++;
    if (n === 2) s.stopAfterThisOne();
  };
  await s.approveAll();
  assert.deepEqual(s.inboxStore.get().batch.rows.map((r) => r.status), ['approved', 'approved', 'stopped', 'stopped', 'stopped']);
  assert.equal(n, 2);
});

test('Approve all: signed out halts the run; nothing after it is tried', async () => {
  seed();
  let n = 0;
  inboxApi.verify = async () => {
    if (++n === 2) throw new InboxError(401, 'Sign in again');
  };
  await s.approveAll();
  const b = s.inboxStore.get().batch;
  assert.deepEqual(b.rows.map((r) => r.status), ['approved', 'error', 'stopped', 'stopped', 'stopped']);
  assert.match(b.halted, /sign in again/);
  assert.equal(n, 2);
});

test('deep link: ?item= takes an item id or a task id; the crumb remembers where it came from', () => {
  const data = seed();
  const it = data.items.find((i) => i.kind === 'review');
  s.openItem(it.task_id, 'board');
  assert.equal(s.inboxStore.get().selectedId, it.id);
  assert.equal(s.inboxStore.get().crumb, 'board');
  s.inboxStore.patch({ data: null });
  s.openItem('r-later', null);
  assert.equal(s.inboxStore.get().pendingKey, 'r-later', 'resolved once the list loads');
});

test('H5 rank 3 is To review; the pinned block covers 1–4 and the rollup counts it', () => {
  const data = clone(m.INBOX_FIXTURE);
  const review = data.items.find((i) => i.kind === 'review' && i.group === 'to_review');
  assert.equal(m.attentionRank({ review }), 3);
  assert.equal(m.PINNED_RANK, 4);
  const kw = { id: review.kwant_id, name: review.kwant_name };
  const rows = m.attentionRows({ kwants: [kw, { id: 'zz', name: 'Zed' }], needs: [], failed: [], finished: [], busy: new Set(), status: {}, openedAt: {}, reviews: [review] });
  assert.equal(rows[0].rank, 3);
  assert.match(rows[0].line ?? rows[0].text ?? JSON.stringify(rows[0]), /To review/);
  assert.equal(m.rollupLabel({ needs: 0, stuck: 0, finished: 0, review: 2 }), '2 to review');
});

test('Inbox › New, wide: 392px queue, item pane with the first review selected, Low-risk card with Approve all N', () => {
  seed();
  s.select(null);
  const d = doc(html(React.createElement(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(m.INBOX_FIXTURE.now) })));
  assert.ok(d.querySelector('[data-inbox-new="wide"] .w-\\[392px\\]'));
  // 0.9.5 F: two sections; rows keep the server's group order inside them.
  assert.deepEqual([...d.querySelectorAll('[data-section]')].map((n) => n.getAttribute('data-section')), ['needs', 'done']);
  const groupsIn = (k) => [...new Set([...d.querySelectorAll(`[data-section="${k}"] [data-group]`)].map((n) => n.getAttribute('data-group')))];
  // E1 (new-look-needs-you): reviews wait on you too, so they close the Needs you list; Done is what finished.
  assert.deepEqual(groupsIn('needs'), ['waiting_on_you', 'failed_or_stuck', 'to_review']);
  assert.deepEqual(groupsIn('done'), ['finished']);
  const card = d.querySelector('[data-batch-card]');
  assert.ok(card);
  assert.match(d.querySelector('[data-approve-all]').textContent, /Approve all 5/);
  assert.ok(d.querySelector('[data-inline-approve]'), 'a one-tap row has inline Approve');
  assert.ok(d.querySelector('[data-item-pane]'));
});

test('Inbox › New, phone: a list; empty shows all clear', () => {
  seed(clone(m.INBOX_FIXTURE_EMPTY));
  const d = doc(html(React.createElement(m.InboxNew, { noLoad: true, wide: false })));
  assert.ok(d.querySelector('[data-inbox-new="list"]'));
  assert.ok(d.querySelector('[data-all-clear]'));
});

const task = (over = {}) => ({
  id: 't1', space_id: 's1', mission_id: 'm1', mission_title: 'M', title: 'Write the pricing copy', acceptance: '', state: 'review', priority: 1,
  owner_kwant_id: 'k_lin', owner_name: 'Lin', suggested_kwant_id: null, budget_tokens: 50000, spent_tokens: 12400,
  attempts: 0, max_attempts: 3, blocked_reason: null, source_kind: 'mission', source_id: 'm1',
  channel_id: 'c1', direct_kwant_id: null, thread_id: null, created_by: 'k_ada',
  created_at: '2026-10-27T09:00:00Z', updated_at: '2026-10-27T11:00:00Z', finished_at: null,
  depends_on: [], waiting_on: [], claim: null, needs_you: [], checks_summary: { status: 'passed', passed: 2, failed: 0, total: 2 }, ...over,
});

test('Mission board card in Review: one "Review" button (verdict under the title), Dismiss stays, no Mark verified or Send back', () => {
  const data = seed();
  const it = data.items.find((i) => i.kind === 'review' && i.verdict.result === 'pass' && i.verdict.confidence);
  const card = (p) => doc(html(React.createElement('ul', null, React.createElement(m.TaskCard, { task: task({ id: it.task_id }), names: {}, onOpen: () => {}, onQuick: () => {}, ...p }))));
  s.inboxNav.go = () => {};
  const d = card();
  assert.ok(d.querySelector('[data-card-review]'));
  assert.equal(d.querySelector('[data-card-action="verify"]'), null);
  assert.equal(d.querySelector('[data-card-action="reject"]'), null);
  assert.ok(d.querySelector('[data-card-action="cancel"]'), 'Dismiss stays');
  assert.equal(d.querySelector('[data-card-verdict]').textContent, m.verdictShort(it.verdict));
  s.inboxNav.go = null;
  const old = card();
  assert.equal(old.querySelector('[data-card-review]'), null, 'without the Inbox the old buttons stay');
  assert.ok(old.querySelector('[data-card-action="verify"]'));
});

// ---- D7 Being checked, V1-3 held count, V1-4 stale notice once ----

const withItems = (...extra) => {
  const data = clone(m.INBOX_FIXTURE);
  data.items = [...data.items.filter((i) => !extra.some((e) => e.id === i.id)), ...clone(extra)].sort(m.cmpSortKey);
  return seed(data);
};
const rowOf = (d, id) => d.querySelector(`[data-row="${id}"]`);
const wide = () => doc(html(React.createElement(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(m.INBOX_FIXTURE.now) })));

test('D7: the list row says "Being checked" while the verifier holds it, "Not checked yet" without a hold', () => {
  const FX = m.FIXTURE_REVIEW_ITEMS;
  withItems(FX.beingChecked, FX.notChecked);
  const d = wide();
  const being = rowOf(d, FX.beingChecked.id);
  assert.equal(being.querySelector('[data-verdict-word]').getAttribute('data-verdict-word'), 'being_checked');
  assert.match(being.textContent, /Being checked/);
  assert.doesNotMatch(being.textContent, /Not checked yet/);
  assert.match(rowOf(d, FX.notChecked.id).textContent, /Not checked yet/);
  assert.equal(being.querySelector('[data-inline-approve]'), null);
});

test('D7: inline Approve and Approve all leave a Being checked item out, even if the server offers it', async () => {
  const FX = m.FIXTURE_REVIEW_ITEMS;
  const offered = { ...FX.beingChecked, one_tap: true, batchable: true };
  const data = withItems(offered);
  data.batch = { ...data.batch, ids: [...data.batch.ids.slice(0, 2), offered.id, ...data.batch.ids.slice(2)] };
  s.inboxStore.patch({ data });
  assert.equal(rowOf(wide(), offered.id).querySelector('[data-inline-approve]'), null, 'no inline Approve');
  assert.equal(s.batchItems(data).some((i) => i.id === offered.id), false);
  const calls = [];
  inboxApi.verify = async (taskId) => calls.push(taskId);
  await s.approveAll();
  assert.deepEqual(calls, m.FIXTURE_BATCH.map((i) => i.task_id), 'only the five checked items');
  assert.equal(calls.includes(offered.task_id), false);
});

test('V1-3: denying every held action drops "N held" from the row at once, without a refresh', () => {
  const FX = m.FIXTURE_REVIEW_ITEMS;
  const two = {
    ...FX.passHeld,
    held_actions: [FX.passHeld.held_actions[0], { ...FX.passHeld.held_actions[0], approval_id: 'a-refund-2', summary: 'create second refund' }],
  };
  withItems(two);
  assert.equal(rowOf(wide(), two.id).querySelector('[data-held-count]').textContent, '2 held');
  s.markHeld(two.id, 'a-refund', 'denied');
  assert.equal(rowOf(wide(), two.id).querySelector('[data-held-count]').textContent, '1 held');
  s.markHeld(two.id, 'a-refund-2', 'denied');
  assert.equal(rowOf(wide(), two.id).querySelector('[data-held-count]'), null);
  assert.doesNotMatch(rowOf(wide(), two.id).textContent, /held/);
  // Resolved ones the server still lists (heldDenied: denied + expired) are not counted either.
  withItems(FX.heldDenied);
  assert.equal(rowOf(wide(), FX.heldDenied.id).querySelector('[data-held-count]'), null);
});

test('V1-4 (approve-clears-itself B): a stale inline Approve is said once, on its row; no status line, no "Failed or stuck"', async () => {
  const data = seed();
  const one = data.items.find((i) => i.kind === 'review' && i.one_tap);
  inboxApi.verify = async () => {
    throw new InboxError(409, 'stale', 'stale', ['README.md']);
  };
  s.select(null);
  await s.approveOne(one);
  const st = s.inboxStore.get();
  assert.equal(st.notice, null, 'no status line repeats it');
  const d = wide();
  const row = rowOf(d, one.id);
  // An older server (no `rechecking`): the person has to press Check again, so it waits in Needs you.
  assert.equal(row.getAttribute('data-group'), 'failed_or_stuck');
  assert.ok(row.closest('[data-section="needs"]'));
  assert.match(row.querySelector('[data-row-stale]').textContent, /^Needs a fresh check$/);
  assert.doesNotMatch(row.textContent, /Couldn’t approve|README\.md|Failed or stuck/);
  assert.equal(row.querySelector('[data-check-again]'), null, 'Check again lives in the pane');
  assert.equal(d.querySelector('[data-inbox-status]').textContent, '');
});

test('Oleks 10:54: while it is checked again the item stays in Review, out of Needs you, and the screen says it once', async () => {
  const item = clone(m.FIXTURE_OLEKS_1054);
  const data = withItems(item);
  inboxApi.verify = async () => {
    throw new InboxError(409, 'stale', 'stale', m.OLEKS_1054_PATHS, true);
  };
  // The reload after the 409: the server holds it with `rechecking` (part A); the files stay on the local copy.
  s.inboxSource.get = async () => ({ ...data, items: data.items.map((i) => (i.id === item.id ? { ...i, rechecking: true, one_tap: false, batchable: false } : i)) });
  await s.approveOne(data.items.find((i) => i.id === item.id));
  assert.equal(s.inboxStore.get().notice, null);
  s.select(item.id);
  const d = wide();
  const row = rowOf(d, item.id);
  assert.equal(row.getAttribute('data-group'), 'to_review', 'where the server has it');
  // new-look-needs-you E1: reviews sit at the end of the Needs you list, so the group (not the section) says it was not moved to Failed or stuck.
  assert.notEqual(row.getAttribute('data-group'), 'failed_or_stuck', 'not moved to Needs you');
  assert.match(row.querySelector('[data-row-rechecking]').textContent, /^Checking again$/);
  assert.equal(row.querySelector('[data-check-again]'), null);
  assert.equal(row.querySelector('[data-inline-approve]'), null);
  const text = d.body.textContent;
  // Once, in the pane: no "Couldn’t approve" anywhere, no path dump, nothing says Failed or stuck.
  // (The fixture's other item, a server error on Rotate the API key, keeps its own "Couldn’t approve".)
  assert.doesNotMatch(text, /Couldn’t approve.{0,3}Please|Failed or stuck/);
  assert.equal(text.split('Couldn’t approve').length - 1, 1);
  assert.equal(text.split('changed after the check').length - 1, 1);
  assert.equal(text.split('scratch/backtester/round7repro/main.go').length - 1, 0, 'only 2 files by name, then "and 6 more"');
  assert.match(d.querySelector('[data-changed-files]').textContent, /and 6 more/);
  assert.equal(d.querySelector('[data-verdict]').getAttribute('data-verdict'), 'rechecking');
  assert.equal(d.querySelector('[data-approve]'), null, 'no Looks good');
  assert.match(text, /in Review since/);
  // A fresh verdict from the server ends it: the item is back to normal with Looks good.
  const fresh = { ...clone(m.FIXTURE_OLEKS_1054), verdict: { ...m.FIXTURE_OLEKS_1054.verdict, id: 'v-1054-2', result: 'pass', confidence: 'high', line: 'Verifier: pass.' } };
  s.inboxSource.get = async () => ({ ...data, items: data.items.map((i) => (i.id === item.id ? fresh : i)) });
  await s.loadInbox();
  const after = s.inboxStore.get().data.items.find((i) => i.id === item.id);
  assert.equal(after.stale, null);
  assert.equal(after.verdict.id, 'v-1054-2');
});

test('a re-check whose fresh snapshot failed (old verdict id kept, no rechecking) ends "Checking again" on the next load (Juno part A)', async () => {
  const item = clone(m.FIXTURE_OLEKS_1054);
  const data = withItems(item);
  inboxApi.verify = async () => {
    throw new InboxError(409, 'stale', 'stale', m.OLEKS_1054_PATHS, true);
  };
  s.inboxSource.get = async () => ({ ...data, items: data.items.map((i) => (i.id === item.id ? { ...i, rechecking: true } : i)) });
  await s.approveOne(data.items.find((i) => i.id === item.id));
  await s.loadInbox();
  assert.equal(s.inboxStore.get().data.items.find((i) => i.id === item.id).stale.rechecking, true, 'kept while the server says rechecking');
  // The server released the hold: same verdict id, `rechecking` absent, still in Review.
  s.inboxSource.get = async () => clone(data);
  await s.loadInbox();
  const after = s.inboxStore.get().data.items.find((i) => i.id === item.id);
  assert.equal(after.verdict.id, item.verdict.id);
  assert.ok(!after.stale, 'no local copy left');
  assert.equal(after.group, 'to_review');
  assert.equal(rowOf(wide(), item.id).querySelector('[data-row-rechecking]'), null);
});

test('rechecking from the server: no inline Approve on the row and not in Approve all (Rigel QA)', () => {
  const b = clone(m.FIXTURE_BATCH[0]);
  const item = { ...clone(m.FIXTURE_OLEKS_1054), one_tap: true, batchable: true, rechecking: true };
  const data = withItems(item);
  data.batch = { ids: [...data.batch.ids, item.id], count: data.batch.count + 1 };
  s.inboxStore.patch({ data });
  assert.ok(!s.batchItems(data).some((i) => i.id === item.id), 'not in the batch');
  assert.ok(s.batchItems(data).some((i) => i.id === b.id));
  const d = wide();
  assert.equal(rowOf(d, item.id).querySelector('[data-inline-approve]'), null);
  assert.match(rowOf(d, item.id).querySelector('[data-row-rechecking]').textContent, /Checking again/);
});

test('Check again that starts no re-check leaves no "Checking again" overlay', async () => {
  const item = clone(m.FIXTURE_OLEKS_1054);
  const data = withItems(item);
  inboxApi.verify = async () => { throw new InboxError(409, 'stale', 'stale', ['scratch/backtester/round7repro/main.go'], false); };
  await s.approveOne(data.items.find((i) => i.id === item.id));
  assert.equal(s.inboxStore.get().data.items.find((i) => i.id === item.id).group, 'failed_or_stuck');
  inboxApi.runChecks = async () => ({ rechecking: false });
  await s.checkAgain(s.inboxStore.get().data.items.find((i) => i.id === item.id));
  const now = s.inboxStore.get().data.items.find((i) => i.id === item.id);
  assert.equal(now.group, 'to_review', 'back to the server’s copy');
  assert.ok(!now.stale);
});

test('a superseded 409 from Looks good: no notice, no move, the Inbox reloads', async () => {
  const item = clone(m.FIXTURE_OLEKS_1054);
  const data = withItems(item);
  let loads = 0;
  s.inboxSource.get = async () => { loads++; return data; };
  inboxApi.verify = async () => { throw new InboxError(409, 'a newer verdict exists', 'superseded', [], false); };
  await s.approveOne(data.items.find((i) => i.id === item.id));
  assert.equal(s.inboxStore.get().notice, null);
  assert.equal(s.inboxStore.get().data.items.find((i) => i.id === item.id).group, 'to_review');
  assert.ok(loads >= 1);
});

test('V1-4: the batch row of an item that came back shows "Came back"', async () => {
  seed();
  inboxApi.verify = async (taskId) => {
    if (taskId === m.FIXTURE_BATCH[1].task_id) throw new InboxError(409, 'stale', 'stale', ['src/a.ts']);
  };
  await s.approveAll();
  s.select('batch');
  const d = wide();
  const row = d.querySelector(`[data-batch-row="${m.FIXTURE_BATCH[1].id}"]`);
  assert.equal(row.getAttribute('data-status'), 'came_back');
  assert.equal(row.querySelector('[data-batch-word]').textContent, 'Came back');
  assert.match(row.textContent, /src\/a\.ts changed after its check/);
  assert.doesNotMatch(s.inboxStore.get().notice.text, /changed after its check/);
  assert.equal(d.querySelector(`[data-batch-row="${m.FIXTURE_BATCH[0].id}"] [data-batch-word]`).textContent, 'Approved');
});

// ---- inbox-batch-button-leaves: the moment after the last approval, while the new list is on its way ----

const B = m.FIXTURE_BATCH;
/** `seed`, without the local copies the tests above left of items that came back. */
const fresh = (data) => {
  B.forEach((i) => s.settleLocal(i.id));
  return seed(data);
};
/** Starts Approve all (or Try again) with the list request that follows it held open; `release` answers it. */
const heldRun = async (start = s.approveAll) => {
  let answer;
  s.inboxSource.get = () => new Promise((ok, no) => (answer = { ok, no }));
  const run = start();
  while (s.inboxStore.get().batch?.running) await new Promise((r) => setTimeout(r));
  return { release: async (data) => (answer.ok(data), run), fail: async () => (answer.no(new Error('Failed to fetch')), run) };
};
const sends = (refuse = () => {}) => {
  const calls = [];
  inboxApi.verify = async (taskId) => {
    calls.push(taskId);
    await refuse(taskId, calls.length);
  };
  return calls;
};
/** Elements below are checked as true or false: printing a live React element on a failure takes the test process down. */
const drawn = () => new Promise((r) => setTimeout(r, 30));
const listed = (d, id) => !!rowOf(d, id);

test('batch done, new list on its way: no "Approve all" button, and a second press sends nothing', async () => {
  fresh();
  const calls = sends();
  const seen = [];
  const off = s.inboxStore.subscribe(() => {
    const st = s.inboxStore.get();
    if (st.batch && !st.batch.running) seen.push([st.notice?.text, s.batchItems(st.data).length]);
  });
  const { release } = await heldRun();
  off();
  assert.deepEqual(seen[0], ['Approved 5 of 5.', 0], 'the card leaves in the same update that says so');
  const d = wide();
  assert.ok(!d.querySelector('[data-approve-all]'));
  assert.ok(!d.querySelector('[data-batch-card]'));
  assert.match(d.querySelector('[data-inbox-status]').textContent, /Approved 5 of 5/);
  assert.equal(d.querySelectorAll('[data-batch-row][data-status="approved"]').length, 5, 'the pane keeps its rows');
  await s.approveAll();
  assert.equal(calls.length, 5, 'nothing is sent twice');
  s.clearBatch();
  assert.ok(!wide().querySelector('[data-approve-all], [data-approve-all-pane]'), 'nor after Done');
  await release({ ...clone(m.INBOX_FIXTURE), batch: null, batch_items: [] });
});

test('batch done and the new list fails to load: still no "Approve all" button, and a second press sends nothing', async () => {
  fresh();
  const calls = sends();
  const { fail } = await heldRun();
  await fail();
  const d = wide();
  assert.ok(d.querySelector('[data-inbox-error]'));
  assert.ok(!d.querySelector('[data-approve-all]'));
  await s.approveAll();
  assert.equal(calls.length, 5);
});

test('batch done with one failed and one stopped: those two are still offered, and only they are sent again', async () => {
  for (const again of [s.approveAll, s.retryBatch ?? s.approveAll]) {
    fresh();
    let calls = sends((_, n) => {
      if (n !== 4) return;
      s.stopAfterThisOne();
      throw new InboxError(500, 'database is locked');
    });
    await heldRun();
    assert.deepEqual(s.inboxStore.get().batch.rows.map((r) => r.status), ['approved', 'approved', 'approved', 'error', 'stopped']);
    const d = wide();
    assert.match(d.querySelector('[data-approve-all]').textContent, /Approve all 2/);
    assert.match(d.querySelector('[data-batch-pane]').textContent, /Try all 2 again/);
    calls = sends();
    const second = await heldRun(again);
    assert.deepEqual(calls, [B[3].task_id, B[4].task_id]);
    assert.ok(!wide().querySelector('[data-approve-all]'));
    await second.release({ ...clone(m.INBOX_FIXTURE), batch: null, batch_items: [] });
  }
});

test('batch done with one failed: it has its own row, and Try again sends just that one, before and after the new list', async () => {
  for (const wait of [false, true]) {
    fresh();
    let calls = sends((id) => {
      if (id === B[1].task_id) throw new InboxError(500, 'database is locked');
    });
    const { release } = await heldRun();
    let d = wide();
    assert.ok(!d.querySelector('[data-approve-all]'), 'one is no batch');
    assert.ok(rowOf(d, B[1].id).querySelector('[data-inline-approve]'), 'offered on its own row');
    assert.equal(B.filter((i) => listed(d, i.id)).length, 1);
    // What the server sends for a single one left: a plain row, no card.
    const list = { ...clone(m.INBOX_FIXTURE), items: [...clone(m.INBOX_FIXTURE.items), clone(B[1])].sort(m.cmpSortKey), batch: null, batch_items: [] };
    if (wait) await release(list);
    let open;
    calls = [];
    inboxApi.verify = (taskId) => (calls.push(taskId), new Promise((r) => (open = r)));
    const ran = heldRun(s.retryBatch);
    d = wide();
    assert.ok(!rowOf(d, B[1].id), 'while it runs its row is the card');
    assert.match(d.querySelector('[data-approve-all]').textContent, /Approving 1 of 1/);
    open();
    const { release: end } = await ran;
    assert.deepEqual(calls, [B[1].task_id]);
    d = wide();
    assert.ok(!d.querySelector('[data-approve-all]'));
    assert.ok(!rowOf(d, B[1].id));
    await end({ ...clone(m.INBOX_FIXTURE), batch: null, batch_items: [] });
  }
});

test('batch done with one that came back: it is not offered again, and has its own row without Approve', async () => {
  for (const [kind, rechecking] of [['stale', false], ['stale', true], ['superseded', false]]) {
    fresh();
    sends((id) => {
      if (id === B[1].task_id) throw new InboxError(409, kind, kind, kind === 'stale' ? ['a.ts'] : [], rechecking);
    });
    const { release } = await heldRun();
    const d = wide();
    assert.ok(!d.querySelector('[data-approve-all]'), kind);
    assert.ok(rowOf(d, B[1].id), kind);
    assert.ok(!rowOf(d, B[1].id).querySelector('[data-inline-approve]'), kind);
    await release({ ...clone(m.INBOX_FIXTURE), batch: null, batch_items: [] });
  }
});

test('a list that lands mid-run no longer hides one that then fails: it is still offered', async () => {
  fresh();
  sends(async (id) => {
    if (id !== B[4].task_id) return;
    // The other four are approved: the server lists the last one alone, and the page keeps it out while the run goes on.
    s.inboxSource.get = async () => ({ ...clone(m.INBOX_FIXTURE), items: [...clone(m.INBOX_FIXTURE.items), clone(B[4])], batch: null, batch_items: [] });
    await s.loadInbox();
    s.inboxSource.get = () => new Promise(() => {});
    throw new InboxError(500, 'database is locked');
  });
  void s.approveAll();
  while (s.inboxStore.get().batch.running) await new Promise((r) => setTimeout(r));
  assert.ok(rowOf(wide(), B[4].id)?.querySelector('[data-inline-approve]'));
});

test('the server has the last word: what it offers after the batch, or newly checked during it, is shown', async () => {
  fresh();
  sends();
  const { release } = await heldRun();
  await release(clone(m.INBOX_FIXTURE));
  assert.match(wide().querySelector('[data-approve-all]').textContent, /Approve all 5/, 'offered a second time');
  // Two of them get a newer check while the run is still going.
  fresh();
  const newer = clone(m.INBOX_FIXTURE);
  for (const i of newer.batch_items.slice(0, 2)) i.verdict.id += '-newer';
  sends(async (_, n) => {
    if (n !== 5) return;
    const held = s.inboxSource.get;
    s.inboxSource.get = async () => newer;
    await s.loadInbox();
    s.inboxSource.get = held;
  });
  const { release: end } = await heldRun();
  assert.ok(s.batchItems(s.inboxStore.get().data).filter((i) => i.verdict.id.endsWith('-newer')).length === 2);
  await end(newer);
});

/** The real page with the batch open, and `run` with it; always taken down again. */
const page = async (data, run) => {
  fresh(data);
  sends();
  s.select('batch');
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  try {
    root.render(React.createElement(m.InboxNew, { noLoad: true, wide: true, now: Date.parse(m.INBOX_FIXTURE.now) }));
    await drawn();
    await run(host);
  } finally {
    root.unmount();
    host.remove();
  }
};

test('the card leaves with the focus in it: the pane takes it, or the status line when there is no pane', async () => {
  for (const [from, only] of [['[data-approve-all]', false], ['#inbox-opt-batch', false], ['[data-approve-all]', true]]) {
    await page({ ...clone(m.INBOX_FIXTURE), ...(only ? { items: [] } : {}) }, async (host) => {
      host.querySelector(from).focus();
      assert.ok(document.activeElement.closest('[data-batch-card]'));
      await heldRun();
      await drawn();
      assert.ok(!host.querySelector('[data-batch-card]'), 'the card is gone');
      assert.ok(document.activeElement.matches(only ? '[data-inbox-status]' : '[data-item-pane]'), `from ${from}: ${document.activeElement.tagName}`);
    });
  }
});

test('the card leaves while the focus is elsewhere: the focus stays where it is', async () => {
  await page(undefined, async (host) => {
    host.querySelector('[data-approve-all]').focus();
    const row = host.querySelector('[role="option"][data-option]');
    row.focus();
    await heldRun();
    await drawn();
    assert.ok(document.activeElement === row);
  });
});
