// "Review in Inbox" opens that task or says it isn't there. It never opens another one: with "Looks good" beside it and
// "Back to Mission board" above, somebody could approve the wrong task. The real button on the Mission board, the real
// one on the Dev desk, and an address with `?item=`, each with the real Inbox. Made-up tasks.
// Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/inbox', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'MutationObserver', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.fetch = dom.window.fetch = async () => new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } });

const scrolledTo = [];
dom.window.Element.prototype.scrollIntoView = function () {
  scrolledTo.push(this.getAttribute('data-option'));
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export * as store from './src/inboxStore';
  export { inboxApi, INBOX_FIXTURE, FIXTURE_REVIEW_ITEMS } from './src/api/inbox';
  export { InboxNew } from './src/components/InboxNew';
  export { TaskDetailBody } from './src/components/MissionBoardView';
  export { ReviewCard } from './src/components/dev/ReviewCard';
  export { REVIEW_294 } from './src/dev/fixtures';
  export { parseReview } from './src/dev/types';
`);
const { store: s } = m;
const h = m.React.createElement;
const noop = () => {};
const DEV_CARD = m.parseReview(m.REVIEW_294);
const NOW = Date.parse(m.INBOX_FIXTURE.now);
const { oneTap, notChecked } = m.FIXTURE_REVIEW_ITEMS;
const PR = 'https://github.com/example/coin-shop/pull/7';

// ---------- The made-up Inbox ----------

const item = (id, title, over = {}) => ({ ...structuredClone(notChecked), id: `r-${id}`, task_id: id, title, one_tap: false, ...over });
const SHOP = item('shop', 'Balance the coin shop prices', { evidence: { ...structuredClone(notChecked.evidence), pr: { ...structuredClone(oneTap.evidence.pr), url: PR, number: 7 } } });
const SIGN = item('sign', 'Draw the shop sign');
const MAP = item('map', 'Check the map');
const old = (i) => ({ ...i, older: true });
const list = (items, older = 0) => ({ ...structuredClone(m.INBOX_FIXTURE), items: structuredClone(items), batch: null, batch_items: [], counts: { waiting_on_you: 0, failed_or_stuck: 0, to_review: items.length, finished: 0, to_review_older: older } });

let calls = [];
/** What the server answers: the list, and the older results (an Error, or a promise, for a server that fails or takes long). */
const server = (items, older = []) => {
  calls = [];
  const n = Array.isArray(older) ? older.length : 1;
  s.inboxSource.get = async () => (calls.push('list'), items instanceof Error ? Promise.reject(items) : list(items, n));
  s.olderSource.get = async () => {
    calls.push('older');
    if (older instanceof Error) throw older;
    const got = await older;
    return list([...items, ...got.map(old)], n);
  };
};

// ---------- The three ways in, and the page they open ----------

let roots = [];
let watched = null;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  roots.push(root);
  m.flushSync(() => root.render(el));
  return host;
};
/** The Inbox, noting every task its pane showed, however briefly. */
const openInbox = (wide = true) => {
  const shown = [];
  const crumbs = [];
  const host = document.createElement('div');
  document.body.append(host);
  const note = () => {
    const id = host.querySelector('[data-review-item]')?.getAttribute('data-review-item') ?? null;
    if (id && shown.at(-1) !== id) shown.push(id);
  };
  watched = new MutationObserver(note);
  watched.observe(host, { childList: true, subtree: true, attributes: true });
  const root = m.createRoot(host);
  roots.push(root);
  m.flushSync(() => root.render(h(m.InboxNew, { titled: true, wide, now: NOW, onOpen: noop, deskItems: [], onCrumb: (c) => crumbs.push(c) })));
  note();
  const q = (sel) => host.querySelector(sel);
  return {
    host, shown, crumbs, q,
    pane: () => q('[data-item-pane]'),
    text: () => (q('[data-item-pane]')?.textContent ?? '').replace(/\s+/g, ' ').trim(),
    open: () => q('[data-review-item]')?.getAttribute('data-review-item') ?? null,
    picked: () => [...host.querySelectorAll('[role="option"][aria-selected="true"]')].map((e) => e.getAttribute('data-option')),
    row: (id) => q(`[data-option="${id}"]`),
    leave: async () => {
      m.flushSync(() => root.unmount());
      roots = roots.filter((r) => r !== root);
      host.remove();
      await settle();
    },
  };
};
const press = async (el) => {
  m.flushSync(() => el.dispatchEvent(new MouseEvent('click', { bubbles: true })));
  await settle();
};
const boardTask = {
  id: 'shop', space_id: 's1', mission_id: null, mission_title: null, title: 'Balance the coin shop prices', acceptance: '', state: 'review', priority: 1, owner_kwant_id: 'k1', owner_name: 'GameEconomy',
  suggested_kwant_id: null, budget_tokens: 0, spent_tokens: 0, attempts: 0, max_attempts: 3, blocked_reason: null, source_kind: 'delegation', source_id: 'd1', channel_id: null, direct_kwant_id: null, thread_id: null,
  created_by: 'k2', created_at: '2026-12-20T09:00:00Z', updated_at: '2026-12-20T11:00:00Z', finished_at: null, depends_on: [], waiting_on: [], claim: null, needs_you: [], flags: [], reviewer: null,
  checks_summary: { status: 'not_checked', passed: 0, failed: 0, needs_approval: 0, required_needs_approval: 0, waiting: 0, total: 0 },
};
/** The list the app read before the button was pressed. */
const cached = async (items, older = 0) => {
  s.inboxSource.get = async () => list(items, older);
  await s.loadInbox();
};
const WAYS = {
  'the Mission board': async (wide) => {
    let page;
    s.inboxNav.go = () => (page = openInbox(wide));
    const board = mount(h(m.TaskDetailBody, { detail: { task: boardTask, checks: [], evidence: [], events: [] }, names: {}, now: NOW, onAction: noop, onApproveCheck: noop }));
    await press(board.querySelector('[data-drawer-review-open]'));
    return page;
  },
  // Its button is only there while the list the app has knows the task: the page's own load is what misses it.
  'the Dev desk': async (wide) => {
    let page;
    s.inboxNav.go = () => (page = openInbox(wide));
    const had = s.inboxStore.get().data;
    m.flushSync(() => s.inboxStore.patch({ data: list([SHOP, ...(had?.items ?? []).filter((i) => i.id !== SHOP.id)]) }));
    const desk = mount(h(m.ReviewCard, { card: { ...DEV_CARD, pr: 7, links: { ...DEV_CARD.links, pr: PR } }, now: NOW, onFinding: noop }));
    await press(desk.querySelector('[data-review-in-inbox] button'));
    return page;
  },
  'an address with ?item=': async (wide) => {
    window.history.replaceState(null, '', '/s/spc_default/inbox?item=shop');
    const page = openInbox(wide);
    await settle();
    return page;
  },
};
const itemParam = () => new URLSearchParams(window.location.search).get('item');

afterEach(async () => {
  watched?.disconnect();
  roots.forEach((r) => m.flushSync(() => r.unmount()));
  roots = [];
  s.inboxNav.go = null;
  await settle(2);
  document.body.replaceChildren();
  s.inboxStore.reset();
  window.history.replaceState(null, '', '/s/spc_default/inbox');
});

const MISSING = /This task isn’t in the InboxIt may be done already, or have nothing for you to decide right now\./;

for (const [way, go] of Object.entries(WAYS)) {
  test(`from ${way}: the pane never shows a task other than the one asked for`, async () => {
    for (const older of [[], [MAP], new Error('boom'), new Promise(noop)]) {
      await cached([SIGN]);
      server([SIGN], older);
      const page = await go(true);
      assert.deepEqual(page.shown.filter((id) => id !== 'r-shop'), []);
      assert.equal(page.open(), null);
      assert.deepEqual(page.picked(), []);
      assert.equal(/Looks good|Roll back|Draw the shop sign/.test(page.text()), false);
      await page.leave();
      s.inboxStore.reset();
      window.history.replaceState(null, '', '/s/spc_default/inbox');
    }
  });

  test(`from ${way}: a task the Inbox doesn’t have is said to be missing, on a computer and on a phone`, async () => {
    for (const wide of [true, false]) {
      await cached([SIGN]);
      server([SIGN]);
      const page = await go(wide);
      assert.match(page.text(), MISSING);
      assert.equal(page.q('[data-asked-for] [role="status"]') !== null, true, 'said aloud');
      await page.leave();
      s.inboxStore.reset();
      window.history.replaceState(null, '', '/s/spc_default/inbox');
    }
  });

  test(`from ${way}: a task among the older results opens, with its row in sight`, async () => {
    const many = Array.from({ length: 30 }, (_, n) => item(`o${n}`, `Old task ${n}`, { timestamp: new Date(NOW - (20 + n) * 86400000).toISOString() }));
    await cached([SIGN], 31);
    server([SIGN], [...many, { ...SHOP, timestamp: new Date(NOW - 90 * 86400000).toISOString() }]);
    scrolledTo.length = 0;
    const page = await go(true);
    assert.equal(page.open(), 'r-shop');
    assert.deepEqual(scrolledTo.filter(Boolean), ['r-shop']);
    assert.deepEqual(page.shown.filter((id) => id !== 'r-shop'), []);
    assert.equal(page.q('[data-older-row]').getAttribute('aria-expanded'), 'true');
    assert.deepEqual(page.picked(), ['r-shop']);
    assert.equal(calls.filter((c) => c === 'older').length, 1, 'read once');
  });
}

test('a task the list on screen doesn’t have yet: the page’s own load has it, and it opens without the older results', async () => {
  await cached([SIGN]);
  server([SIGN, SHOP], [MAP]);
  const page = await WAYS['the Mission board'](true);
  assert.equal(page.open(), 'r-shop');
  assert.deepEqual(page.shown, ['r-shop']);
  assert.deepEqual(calls, ['list']);
});

const FAILED = { ...structuredClone(m.INBOX_FIXTURE.items.find((i) => i.kind !== 'review')), id: 'w1', kind: 'delegation', status: 'failed', group: 'failed_or_stuck', task_id: 'shop', title: 'Balance the coin shop prices', sort_key: [2, 0, 0, 'a', 'w1'] };
test('the task also has a failed row of its own: its review opens, not the first item', async () => {
  await cached([FAILED, SIGN, SHOP]);
  server([FAILED, SIGN, SHOP]);
  assert.equal((await WAYS['the Mission board'](true)).open(), 'r-shop');
});

test('the task is only a row that doesn’t open in the pane: it says so, the row comes into sight and nothing else opens', async () => {
  await cached([SIGN, FAILED]);
  server([SIGN, FAILED]);
  scrolledTo.length = 0;
  const page = await WAYS['the Mission board'](true);
  assert.match(page.text(), /This task has nothing to reviewYou’ll find it in the list\./);
  assert.equal(page.pane().getAttribute('aria-label'), 'This task has nothing to review');
  assert.deepEqual([page.open(), page.shown, page.picked()], [null, [], []]);
  assert.deepEqual(scrolledTo.filter(Boolean), ['w1']);
  await page.leave();
  s.inboxStore.reset();
  await cached([SIGN, FAILED]);
  scrolledTo.length = 0;
  const phone = await WAYS['the Mission board'](false);
  assert.equal(phone.pane(), null, 'a phone shows the list, at that row');
  assert.deepEqual(scrolledTo.filter(Boolean), ['w1']);
});

test('the older results can’t be read: it says so, and Try again finds the task', async () => {
  await cached([SIGN]);
  server([SIGN], new Error('boom'));
  const page = await WAYS['the Mission board'](true);
  assert.match(page.text(), /Couldn’t look for this task/);
  assert.match(page.q('[data-asked-for] [role="alert"]').textContent, /The older results didn’t load\./);
  assert.equal(MISSING.test(page.text()), false, 'not said to be missing: nobody knows');
  assert.equal(page.q('[data-older-row]').getAttribute('aria-expanded'), 'false', 'said once, not in the Older row too');
  server([SIGN], [SHOP]);
  await press(page.q('[data-look-again]'));
  assert.equal(page.open(), 'r-shop');
  assert.equal(document.activeElement === page.pane(), true, 'the focus is in the pane, not lost with the button');
});

test('the list itself can’t be read: nothing of the old one opens, it is said once, and one Retry looks again', async () => {
  const said = (page) => [...page.host.querySelectorAll('[role="alert"]')].filter((e) => e.textContent.trim()).length;
  const again = (page) => [...page.host.querySelectorAll('button')].filter((b) => /^(Retry|Try again)$/.test(b.textContent.trim()));
  await cached([SIGN]);
  server(new Error('boom'));
  const page = await WAYS['the Mission board'](true);
  assert.equal(page.open(), null);
  assert.match(page.q('[data-asked-for] [role="status"]').textContent, /Couldn’t look for this taskRetry the list to look again\./);
  assert.deepEqual([said(page), again(page).length], [1, 1]);
  assert.equal(/opacity-/.test(page.pane().className), false, 'the pane stays easy to read');
  server([SIGN]);
  await press(again(page)[0]);
  assert.match(page.text(), MISSING);
  await page.leave();
  s.inboxStore.reset();
  await cached([SIGN]);
  server(new Error('boom'));
  const phone = await WAYS['the Mission board'](false);
  assert.match(phone.q('[data-asked-for] [role="alert"]').textContent, /Couldn’t look for this taskThe Inbox didn’t load\./);
  assert.deepEqual([said(phone), again(phone).length], [1, 1]);
});

test('the older results take long: it says it is looking, and picking a row ends that', async () => {
  let answer;
  await cached([SIGN]);
  server([SIGN], new Promise((ok) => (answer = ok)));
  const page = await WAYS['the Mission board'](true);
  assert.equal(page.pane().getAttribute('aria-label'), 'Looking for this task');
  assert.equal(/Looking for/.test(page.text()), false, 'not in the first moment, so it doesn’t flash');
  await new Promise((r) => setTimeout(r, 260));
  assert.match(page.text(), /Looking for this task…/);
  await press(page.row('r-sign'));
  assert.equal(page.open(), 'r-sign');
  answer([SHOP]);
  await settle();
  assert.equal(page.open(), 'r-sign', 'the late answer takes nothing away');
});

test('not in the Inbox: something opens again by itself once the person picked something or left', async () => {
  await cached([SIGN, MAP]);
  server([SIGN, MAP]);
  const page = await WAYS['the Mission board'](true);
  assert.match(page.text(), MISSING);
  await press(page.row('r-map'));
  assert.equal(page.open(), 'r-map');
  server([SIGN]);
  await s.loadInbox();
  await settle();
  assert.equal(page.open(), 'r-sign', 'the picked one was settled elsewhere: the next one opens, as before');
  await page.leave();
  s.inboxStore.patch({ selectedId: null });
  const missed = await WAYS['the Mission board'](true);
  assert.match(missed.text(), MISSING);
  await missed.leave();
  window.history.replaceState(null, '', '/s/spc_default/inbox'); // as the app does on the way out
  const later = openInbox();
  await settle();
  assert.equal(MISSING.test(later.text()), false);
  assert.equal(later.open(), 'r-sign');
  assert.equal(later.q('[data-crumb]'), null, 'the way back went with it');
});

test('not in the Inbox: it opens by itself when a later list has it', async () => {
  await cached([SIGN]);
  server([SIGN]);
  const page = await WAYS['the Mission board'](true);
  assert.match(page.text(), MISSING);
  server([SIGN, SHOP]);
  await s.loadInbox();
  await settle();
  assert.equal(page.open(), 'r-shop');
});

test('nothing at all in the Inbox: the list says so once, and the task is still said to be missing', async () => {
  await cached([]);
  server([]);
  const page = await WAYS['the Mission board'](true);
  assert.match(page.text(), MISSING);
  assert.equal(page.host.querySelectorAll('[data-all-clear]').length, 1);
  assert.ok(page.q('[data-crumb="board"]') !== null, 'and the way back is there');
});

test('the way back is there: the Mission board from the board, on a phone the list from an address', async () => {
  await cached([SIGN]);
  server([SIGN]);
  const board = await WAYS['the Mission board'](true);
  assert.match(board.text(), MISSING);
  await press(board.q('[data-crumb="board"]'));
  assert.deepEqual(board.crumbs, ['board']);
  await board.leave();
  const phone = await WAYS['an address with ?item='](false);
  assert.match(phone.text(), MISSING);
  await press(phone.q('[data-item-back]'));
  assert.equal(phone.pane(), null);
  assert.ok(phone.row('r-sign') !== null, 'the list');
});

test('a reload keeps asking for the task that wasn’t there; the page’s own pick is dropped without a word', async () => {
  server([SIGN]);
  const page = await WAYS['an address with ?item='](true);
  assert.match(page.text(), MISSING);
  assert.equal(itemParam(), 'shop', 'still in the address');
  await page.leave();

  // Opened with no task in mind: the first item opens and goes into the address. After a reload it is gone.
  s.inboxStore.reset();
  window.history.replaceState(null, '', '/s/spc_default/inbox');
  const plain = openInbox();
  await settle();
  assert.equal(plain.open(), 'r-sign');
  assert.equal(itemParam(), 'r-sign');
  await plain.leave();
  s.inboxStore.reset();
  server([MAP], [SHOP]);
  const again = openInbox();
  await settle();
  assert.equal(again.open(), 'r-map');
  assert.equal(MISSING.test(again.text()), false);
});

test('Refresh keeps an older result open', async () => {
  await cached([SIGN], 1);
  server([SIGN], [SHOP]);
  const page = await WAYS['the Mission board'](true);
  assert.equal(page.open(), 'r-shop');
  await s.refreshInbox();
  await settle();
  assert.equal(page.open(), 'r-shop');
  assert.deepEqual(page.shown, ['r-shop']);
  assert.equal(page.q('[data-older-row]').getAttribute('aria-expanded'), 'false', 'its row closes, as before');
});

test('an answer to an earlier “Looks good” arrives: it ends only the search for its own task', async () => {
  const plain = globalThis.fetch;
  /** "Looks good" on the open item, then away to the board: the answer comes when the test says so. */
  const approveThenAsk = async (first, items, older) => {
    let answer;
    globalThis.fetch = window.fetch = (url, init) =>
      /\/verify$/.test(String(url)) ? new Promise((ok) => (answer = () => ok(plain(url, init)))) : plain(url, init);
    await cached([first, MAP], 1);
    server([first, MAP], older);
    const before = openInbox();
    await settle();
    assert.equal(before.open(), first.id);
    await press([...before.pane().querySelectorAll('button')].find((b) => /Looks good/.test(b.textContent)));
    assert.equal(typeof answer, 'function', 'the answer is on its way');
    await before.leave();
    server(items, older);
    const page = await WAYS['the Mission board'](true);
    assert.deepEqual([page.open(), page.shown.filter((id) => id !== 'r-shop')], [null, []], 'asked for, and not there');
    answer();
    await settle(30);
    return page;
  };
  try {
    for (const older of [[SIGN], new Promise(noop)]) {
      const page = await approveThenAsk(SIGN, [MAP], older);
      assert.deepEqual([page.open(), page.shown, page.picked()], [null, [], []], 'another task’s answer opens nothing');
      if (Array.isArray(older)) assert.match(page.text(), MISSING);
      else assert.equal(page.pane().getAttribute('aria-label'), 'Looking for this task');
      await page.leave();
      s.inboxStore.reset();
      window.history.replaceState(null, '', '/s/spc_default/inbox');
    }
    const own = await approveThenAsk(SHOP, [MAP], [SIGN]);
    assert.equal(own.open(), 'r-map', 'its own answer ends it: the next one opens');
  } finally {
    globalThis.fetch = window.fetch = plain;
  }
});

test('an address whose task is only in the list from before: it is looked for again, and nothing else opens', async () => {
  for (const wide of [true, false]) {
    for (const older of [[MAP], [SHOP], new Error('boom')]) {
      await cached([SIGN, SHOP], 1);
      s.select('r-sign'); // another one was open last
      server([SIGN], older);
      const page = await WAYS['an address with ?item='](wide);
      assert.deepEqual(page.shown.filter((id) => id !== 'r-shop'), []);
      if (older[0] === SHOP) assert.equal(page.open(), 'r-shop', 'it had moved to the older results');
      else {
        assert.equal(page.open(), null);
        assert.match(page.text(), older instanceof Error ? /Couldn’t look for this task/ : MISSING);
      }
      await page.leave();
      s.inboxStore.reset();
      window.history.replaceState(null, '', '/s/spc_default/inbox');
    }
  }
});

test('guard: opened without a task, the first item is open on a computer and nothing is said', async () => {
  server([SIGN, MAP], [SHOP]);
  const page = openInbox();
  await settle();
  assert.equal(page.open(), 'r-sign');
  assert.equal(/isn’t in the Inbox|Looking for/.test(page.host.textContent), false);
  assert.deepEqual(calls, ['list'], 'the older results stay unread');
});

test('guard: a task the Inbox has opens at once, from each way in', async () => {
  for (const go of Object.values(WAYS)) {
    await cached([SIGN, SHOP]);
    server([SIGN, SHOP]);
    const page = await go(true);
    assert.equal(page.open(), 'r-shop');
    await page.leave();
    s.inboxStore.reset();
    window.history.replaceState(null, '', '/s/spc_default/inbox');
  }
});

test('guard: settled elsewhere while it is open, the next one opens', async () => {
  await cached([SHOP, SIGN]);
  server([SHOP, SIGN]);
  const page = await WAYS['the Mission board'](true);
  assert.equal(page.open(), 'r-shop');
  server([SIGN]);
  await s.loadInbox();
  await settle();
  assert.equal(page.open(), 'r-sign');
  assert.equal(MISSING.test(page.text()), false);
});

test('guard: after “Looks good” the next one opens', async () => {
  m.inboxApi.verify = async () => ({});
  await cached([SHOP, SIGN]);
  server([SHOP, SIGN]);
  const page = await WAYS['the Mission board'](true);
  server([SIGN]);
  await press([...page.pane().querySelectorAll('button')].find((b) => /Looks good/.test(b.textContent)));
  assert.equal(page.open(), 'r-sign');
});
