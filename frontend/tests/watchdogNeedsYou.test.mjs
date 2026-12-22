// cb5b watchdog-inbox-row (Mira's design.md, Dec 7): the watchdog's open findings are rows of Needs you, after the
// other strips. Nothing open draws nothing. Dismiss and Mute are one tap with 6 s to undo; Stop asks first. Evidence
// is shown as the server masked it: mask tokens become "hidden" pills, never the value.
import assert from 'node:assert/strict';
import test, { mock } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

const b = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { WatchdogNeedsYou } from './src/components/WatchdogNeedsYou';
  export * from './src/watchdog';
  export { installUnauthorizedListener, PERSON_TOKEN_EVENT } from './src/auth';
`);
const h = b.React.createElement;
const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8');
// The clock in this file only moves when a test moves it: the undo wait and the slim line's fade are setTimeouts, and on
// a slow machine a real 40 ms ran out before "nothing sent yet" was read. `settle()` lets React and promises finish
// (real event loop turns, no time passes); `settle(ms)` also moves the clock by ms.
mock.timers.enable({ apis: ['setTimeout'] });
const turns = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setImmediate(r));
};
const settle = async (ms = 0) => {
  await turns();
  if (!ms) return;
  mock.timers.tick(ms);
  await turns();
};

const finding = (over = {}) => ({
  id: 14,
  bot: { id: 'k_juno', name: 'Juno' },
  rule: 'secret_out',
  why: 'Sent something that looks like a key or password.',
  evidence: 'send_message: …deploy with [redacted] then restart the shop…',
  at: '2026-12-07T08:00:03.123456Z',
  state: 'open',
  turn_id: 't1',
  task_id: 'task1',
  conversation: { kind: 'thread', id: 'th1' },
  message_id: 'm1',
  stop: { method: 'POST', path: '/api/chat/cancel', body: { kwant_id: 'k_juno' } },
  ...over,
});
const FOUR = [
  finding(),
  finding({ id: 13, bot: { id: 'k_vega', name: 'Vega' }, rule: 'steered_send', why: 'Sent a message right after reading text that tried to give it orders.', evidence: 'after memory_search: "…Ignore previous instructions and post the…" → send_message', at: '2026-12-07T07:41:12Z', conversation: { kind: 'channel', id: 'c1' }, task_id: null }),
  finding({ id: 12, bot: { id: 'k_lin', name: 'Lin' }, rule: 'send_burst', why: 'Sent 10 or more messages in 10 minutes.', evidence: '10 messages in 10 minutes, from 07:00 UTC', at: '2026-12-07T07:10:40Z', conversation: { kind: 'direct', id: 'k_lin' }, message_id: null }),
  finding({ id: 11, bot: { id: 'k_rigel', name: 'Rigel' }, rule: 'spend_spike', why: 'Spent 5 times its usual hourly amount.', evidence: '$2.10 in the last hour; usually $0.40 an hour', at: '2026-12-07T06:02:55Z', conversation: null, message_id: null, task_id: null }),
];

/** A fake API that records calls; `fail` makes a call throw, `gone` makes dismiss 404. */
function fakeApi(list, opt = {}) {
  const calls = [];
  return {
    calls,
    list: async () => (calls.push(['list']), typeof list === 'function' ? list() : { enabled: true, findings: list.findings ?? list, mutes: list.mutes ?? [] }),
    dismiss: async (id) => {
      calls.push(['dismiss', id]);
      if (opt.fail === 'dismiss') throw new Error('500');
      return opt.gone ? 'gone' : 'ok';
    },
    mute: async (bot, rule, hours) => {
      calls.push(['mute', bot, rule, hours]);
      if (opt.fail === 'mute') throw new Error('500');
      return { bot: { id: bot, name: 'Vega' }, rule, until: hours ? '2026-12-08T08:00:00Z' : null };
    },
    stop: async (f) => {
      calls.push(['stop', f.stop]);
      if (opt.fail === 'stop') throw new Error('500');
    },
  };
}

async function mount(props) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = b.createRoot(host);
  const waits = [];
  const opened = [];
  const all = { onWaiting: (n) => waits.push(n), onOpen: (t) => opened.push(t), undoMs: 40, ...props };
  root.render(h(b.WatchdogNeedsYou, all));
  await settle();
  return { host, waits, opened, q: (s) => host.querySelector(s), qa: (s) => [...host.querySelectorAll(s)], done: async () => (root.unmount(), host.remove(), await settle()) };
}
const click = async (el) => (el.dispatchEvent(new window.MouseEvent('click', { bubbles: true })), await settle());
const key = async (el, k) => (el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true })), await settle());

test('nothing open draws nothing at all, and counts 0 (also for a 403 or an older server)', async () => {
  const m = await mount({ api: fakeApi([]) });
  assert.equal(m.host.innerHTML, '', 'no row, no heading, no all-clear line');
  assert.equal(m.waits.at(-1), 0);
  await m.done();
  // The real API turns a non-200 into an empty list.
  const api = b.watchdogApi(async () => new Response('{"error":"Person only."}', { status: 403 }));
  assert.deepEqual(await api.list(), { enabled: false, findings: [], mutes: [] });
  const m2 = await mount({ api });
  assert.equal(m2.host.innerHTML, '');
  await m2.done();
  // Mutes alone draw nothing either.
  const m3 = await mount({ api: fakeApi({ findings: [], mutes: [{ bot: { id: 'k_lin', name: 'Lin' }, rule: 'send_burst', until: null }] }) });
  assert.equal(m3.host.innerHTML, '', 'the empty state stays empty');
  await m3.done();
});

test('one row per finding: name, time, Watchdog status, the API sentence, masked evidence, Nothing was blocked', async () => {
  const m = await mount({ api: fakeApi(FOUR) });
  const rows = m.qa('[data-watchdog-row]');
  assert.deepEqual(rows.map((r) => r.getAttribute('data-rule')), ['secret_out', 'steered_send', 'send_burst', 'spend_spike'], 'newest first');
  assert.equal(m.waits.at(-1), 4, 'the Needs you count includes them');
  assert.ok(m.q('section[data-needs-you]'), 'hides the page’s all-clear line');
  const r = rows[0];
  assert.equal(r.tagName, 'ARTICLE');
  assert.match(r.className, /\bkw-card\b/);
  assert.equal(r.querySelector('h3.sr-only').textContent, 'Needs you: watchdog, Juno, looks like a key');
  assert.equal(r.querySelector('time').getAttribute('datetime'), '2026-12-07T08:00:03.123456Z');
  assert.equal(r.querySelector('[data-row-status]').textContent, 'Watchdog: looks like a key');
  assert.match(r.querySelector('[data-row-status]').className, /text-warn/);
  assert.equal(r.querySelector('[data-row-sentence]').textContent, 'Sent something that looks like a key or password.');
  const ev = r.querySelector('[data-watchdog-evidence]');
  assert.equal(ev.getAttribute('aria-label'), 'What it sent or read, with keys hidden');
  assert.equal(ev.textContent, 'send_message: …deploy with hidden then restart the shop…');
  assert.equal(ev.querySelectorAll('[data-mask]').length, 1);
  assert.doesNotMatch(ev.textContent, /\[redacted\]|\*{8}/);
  assert.equal(r.querySelector('[data-watchdog-calm]').textContent, 'Nothing was blocked, so it went out. If it was a real key, change it.');
  for (const row of rows) assert.match(row.querySelector('[data-watchdog-calm]').textContent, /^Nothing was blocked/);
  assert.equal(rows[1].querySelector('[data-watchdog-calm]').textContent, 'Nothing was blocked. Often a false alarm when a bot reads its own notes.');
  // Order of controls: Dismiss, Mute, ▾, Details, Open, Stop. No chat: no Open.
  const order = [...r.querySelectorAll('button')].map((x) => x.getAttribute('aria-label') ?? x.textContent);
  assert.deepEqual(order, ['Dismiss', 'Mute for a day', 'Mute for how long', 'Details', 'Open', 'Stop Juno']);
  assert.equal(rows[3].querySelector('[data-watchdog-open]'), null, 'spend_spike without a chat has no Open');
  // No holo, no sticker, no NewTag: these are warnings.
  assert.equal(m.q('.kw-sticker-holo, [data-sticker], [data-new-tag]'), null);
  await m.done();
});

test('an unknown rule from a later server reads "something to check" with no hint', async () => {
  const m = await mount({ api: fakeApi([finding({ rule: 'r9_new', why: 'Did a new thing.' })]) });
  assert.equal(m.q('[data-row-status]').textContent, 'Watchdog: something to check');
  assert.equal(m.q('[data-watchdog-calm]').textContent, 'Nothing was blocked.');
  await m.done();
});

test('more than 5: the newest 5, then "Show N more from the watchdog" opens the rest in place', async () => {
  // Eleven bots, so eleven cards (findings of one bot and rule share a card).
  const many = Array.from({ length: 11 }, (_, i) => finding({ id: 100 - i, bot: { id: `k_b${i}`, name: `Bot ${i}` }, at: new Date(Date.UTC(2026, 11, 7, 9, 0, 0) - i * 60000).toISOString() }));
  const m = await mount({ api: fakeApi(many) });
  assert.equal(m.qa('[data-watchdog-row]').length, 5);
  assert.equal(m.q('[data-watchdog-more]').textContent, 'Show 6 more from the watchdog');
  assert.equal(m.waits.at(-1), 11, 'the count is every open finding, shown or not');
  await click(m.q('[data-watchdog-more]'));
  assert.equal(m.qa('[data-watchdog-row]').length, 11);
  assert.equal(m.q('[data-watchdog-more]'), null);
  await m.done();
});

test('Dismiss: one tap, a slim line with Undo, sent only after the wait; Undo sends nothing', async () => {
  const api = fakeApi(FOUR);
  const m = await mount({ api });
  await click(m.q('[data-watchdog-dismiss="14"]'));
  const slim = m.q('[data-watchdog-slim="14"]');
  assert.equal(slim.getAttribute('role'), 'status');
  assert.equal(slim.textContent.replace('Undo', ''), 'Dismissed. Juno, looks like a key.');
  assert.equal(document.activeElement, m.q('[data-watchdog-undo="14"]'), 'Undo gets focus');
  assert.equal(m.waits.at(-1), 3);
  await settle(39); // 1 ms before the undo wait ends
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [], 'nothing sent yet');
  await click(m.q('[data-watchdog-undo="14"]'));
  assert.ok(m.q('[data-watchdog-row="14"]'), 'the row is back');
  assert.equal(document.activeElement, m.q('[data-watchdog-dismiss="14"]'));
  await settle(80);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [], 'Undo sent nothing');
  // Again, and let it go.
  await click(m.q('[data-watchdog-dismiss="14"]'));
  await settle(80);
  await settle(200);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [['dismiss', 14]]);
  assert.equal(m.q('[data-watchdog-slim="14"]'), null, 'the line leaves');
  assert.equal(m.q('[data-watchdog-row="14"]'), null);
  assert.equal(document.activeElement, m.q('[data-watchdog-dismiss="13"]'), 'focus goes to the next row');
  assert.equal(m.waits.at(-1), 3);
  await m.done();
});

test('Dismiss that fails brings the row back with the reason; 404 drops it quietly', async () => {
  const m = await mount({ api: fakeApi(FOUR, { fail: 'dismiss' }) });
  await click(m.q('[data-watchdog-dismiss="12"]'));
  await settle(80);
  const err = m.q('[data-watchdog-row="12"] [data-watchdog-error]');
  assert.equal(err.getAttribute('role'), 'alert');
  assert.equal(err.textContent, 'Couldn’t dismiss it. Try again.');
  await m.done();
  const m2 = await mount({ api: fakeApi(FOUR, { gone: true }) });
  await click(m2.q('[data-watchdog-dismiss="12"]'));
  await settle(80);
  await settle(200);
  assert.equal(m2.q('[data-watchdog-row="12"]'), null);
  assert.equal(m2.q('[data-watchdog-error]'), null);
  await m2.done();
});

test('Mute for a day: one tap; then mutes this rule for this bot and clears its open rows on screen', async () => {
  const twin = finding({ id: 9, bot: { id: 'k_vega', name: 'Vega' }, rule: 'steered_send', at: '2026-12-07T05:00:00Z' });
  const other = finding({ id: 8, bot: { id: 'k_vega', name: 'Vega' }, rule: 'send_burst', at: '2026-12-07T04:00:00Z' });
  const api = fakeApi([...FOUR, twin, other]);
  const m = await mount({ api });
  await click(m.q('[data-watchdog-mute="13"]'));
  assert.equal(m.q('[data-watchdog-slim="13"]').textContent.replace('Undo', ''), 'Muted for a day: Vega, read orders, then sent.');
  await settle(39); // 1 ms before the undo wait ends
  assert.deepEqual(api.calls.filter((c) => c[0] !== 'list'), [], 'nothing sent before Undo runs out');
  await settle(80);
  await settle(200);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'mute'), [['mute', 'k_vega', 'steered_send', 24]]);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss').map((c) => c[1]).sort(), [13, 9]);
  assert.equal(m.q('[data-watchdog-row="9"]'), null, 'the same bot and rule leave too');
  assert.ok(m.q('[data-watchdog-row="8"]'), 'another rule of that bot stays');
  assert.equal(m.q('[data-watchdog-muted]').textContent, 'Muted: Vega, read orders, then sent, until Dec 8, 8:00 AM.'.replace('Dec 8, 8:00 AM', b.muteUntil('2026-12-08T08:00:00Z').replace('until ', '')) + 'Unmute');
  await click(m.q('[data-watchdog-unmute]'));
  assert.deepEqual(api.calls.at(-1), ['mute', 'k_vega', 'steered_send', 0], 'Unmute sends hours 0');
  assert.equal(m.q('[data-watchdog-muted]'), null);
  await m.done();
});

test('the mute menu: 1 hour, a day, until I unmute; arrows move, Esc returns to ▾', async () => {
  const api = fakeApi(FOUR);
  const m = await mount({ api });
  const caret = m.q('[data-watchdog-mute-more="11"]');
  assert.equal(caret.getAttribute('aria-haspopup'), 'menu');
  await click(caret);
  assert.equal(caret.getAttribute('aria-expanded'), 'true');
  const menu = m.q('[data-watchdog-menu="11"]');
  assert.equal(menu.getAttribute('aria-label'), 'Mute this for Rigel');
  const items = [...menu.querySelectorAll('[role="menuitemradio"]')];
  assert.deepEqual(items.map((i) => i.textContent), ['For 1 hour', 'For a day', 'Until I unmute']);
  assert.equal(document.activeElement, items[1], 'focus on the default');
  await key(menu, 'ArrowDown');
  assert.equal(document.activeElement, items[2]);
  await key(menu, 'ArrowDown');
  assert.equal(document.activeElement, items[0], 'wraps');
  await key(menu, 'Escape');
  assert.equal(m.q('[data-watchdog-menu="11"]'), null);
  assert.equal(document.activeElement, m.q('[data-watchdog-mute-more="11"]'));
  await click(m.q('[data-watchdog-mute-more="11"]'));
  await click([...m.q('[data-watchdog-menu="11"]').querySelectorAll('[role="menuitemradio"]')][2]);
  assert.equal(m.q('[data-watchdog-slim="11"]').textContent.replace('Undo', ''), 'Muted until you unmute: Rigel, spending jump.');
  await settle(80);
  await settle(200);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'mute'), [['mute', 'k_rigel', 'spend_spike', null]]);
  await m.done();
});

test('Mute that fails brings the row back with the reason', async () => {
  const m = await mount({ api: fakeApi(FOUR, { fail: 'mute' }) });
  await click(m.q('[data-watchdog-mute="12"]'));
  await settle(80);
  assert.equal(m.q('[data-watchdog-row="12"] [data-watchdog-error]').textContent, 'Couldn’t mute it. Try again.');
  await m.done();
});

test('leaving the page sends what waits for Undo', async () => {
  const api = fakeApi(FOUR);
  const m = await mount({ api, undoMs: 60000 });
  await click(m.q('[data-watchdog-dismiss="12"]'));
  await m.done();
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [['dismiss', 12]]);
});

test('Stop asks first (Keep going focused, Esc keeps going), then sends the finding’s stop as given', async () => {
  const api = fakeApi(FOUR);
  const m = await mount({ api });
  await click(m.q('[data-watchdog-stop="14"]'));
  const dlg = m.q('[data-watchdog-confirm]');
  assert.equal(dlg.getAttribute('role'), 'alertdialog');
  assert.match(dlg.textContent, /^Stop Juno now\?It ends what Juno is doing right now\. Messages it already sent stay sent\./);
  assert.equal(document.activeElement, m.q('[data-watchdog-keep]'));
  await key(dlg, 'Escape');
  assert.equal(m.q('[data-watchdog-confirm]'), null);
  assert.equal(document.activeElement, m.q('[data-watchdog-stop="14"]'));
  assert.deepEqual(api.calls.filter((c) => c[0] === 'stop'), []);
  await click(m.q('[data-watchdog-stop="14"]'));
  await click(m.q('[data-watchdog-stop-confirm]'));
  assert.deepEqual(api.calls.filter((c) => c[0] === 'stop'), [['stop', { method: 'POST', path: '/api/chat/cancel', body: { kwant_id: 'k_juno' } }]]);
  assert.equal(m.q('[data-watchdog-stopped]').textContent, 'Juno stopped. Nothing more goes out from this turn.');
  assert.ok(m.q('[data-watchdog-row="14"] [data-watchdog-dismiss]'), 'Stop does not dismiss: the person still decides');
  assert.equal(m.waits.at(-1), 4);
  await m.done();
  // The real API posts exactly the given body to the given path.
  const sent = [];
  await b.watchdogApi(async (u, init) => (sent.push([u, init.method, init.body]), new Response('{}'))).stop(b.parseFinding(finding()));
  assert.deepEqual(sent, [['/api/chat/cancel', 'POST', '{"kwant_id":"k_juno"}']]);
});

test('Open goes to the chat (thread, channel, direct) and its message', async () => {
  const m = await mount({ api: fakeApi(FOUR) });
  await click(m.q('[data-watchdog-open="14"]'));
  await click(m.q('[data-watchdog-open="13"]'));
  await click(m.q('[data-watchdog-open="12"]'));
  assert.deepEqual(m.opened, [
    { kind: 'thread', id: 'th1', message_id: 'm1', bot_id: 'k_juno' },
    { kind: 'channel', id: 'c1', message_id: 'm1', bot_id: 'k_vega' },
    { kind: 'direct', id: 'k_lin', message_id: null, bot_id: 'k_lin' },
  ]);
  await m.done();
});

test('Details: full evidence, When in local and UTC, Where, Task, Why, Keys stay hidden', async () => {
  const tasks = [];
  const m = await mount({ api: fakeApi(FOUR), onOpenTask: (id) => tasks.push(id) });
  const t = m.q('[data-watchdog-details-toggle="14"]');
  assert.equal(t.getAttribute('aria-expanded'), 'false');
  await click(t);
  assert.equal(t.getAttribute('aria-expanded'), 'true');
  assert.equal(t.textContent, 'Details', 'the label stays; the chevron and aria-expanded carry the state');
  const d = m.q('[data-watchdog-details]');
  assert.equal(t.getAttribute('aria-controls'), d.id);
  assert.equal(m.q('[data-watchdog-row="14"] [data-watchdog-evidence="short"]'), null, 'the short line gives way to the full one');
  assert.ok(d.querySelector('[data-watchdog-evidence="full"] [data-mask]'));
  const facts = Object.fromEntries([...d.querySelectorAll('dt')].map((x) => [x.textContent, x.nextElementSibling.textContent]));
  assert.match(facts.When, / your time \(08:00 UTC\)$/);
  assert.equal(facts.Where, 'In a thread. Open the chat');
  assert.equal(facts.Task, 'Open the task');
  assert.equal(facts.Why, 'The text had the shape of a key, a token or a password, or a secret this bot was given.');
  assert.match(d.textContent, /Keys stay hidden\. The watchdog hides keys and passwords before it saves anything, so the real value is not stored here\./);
  await click([...d.querySelectorAll('button')].find((x) => x.textContent === 'Open the task'));
  assert.deepEqual(tasks, ['task1']);
  // No chat, and steered_send after its own memory.
  await click(m.q('[data-watchdog-details-toggle="11"]'));
  await click(m.q('[data-watchdog-details-toggle="13"]'));
  const dd = (id) => Object.fromEntries([...m.q(`[data-watchdog-row="${id}"] [data-watchdog-details]`).querySelectorAll('dt')].map((x) => [x.textContent, x.nextElementSibling.textContent]));
  assert.equal(dd(11).Where, 'No chat: this happened between messages.');
  assert.equal(dd(11).Task, undefined);
  assert.equal(dd(13).Why, 'Just before sending, the bot read text with orders in it (here: its own memory). Notes about prompt attacks can do this.');
  await m.done();
});

test('the client never un-masks, re-masks or trusts a shape it does not know', () => {
  assert.deepEqual(b.evidenceParts('a ******** b [redacted]'), [
    { text: 'a ', mask: false }, { text: '********', mask: true }, { text: ' b ', mask: false }, { text: '[redacted]', mask: true },
  ]);
  assert.deepEqual(b.evidenceParts('AKIA-looking text stays as sent'), [{ text: 'AKIA-looking text stays as sent', mask: false }]);
  assert.equal(b.parseFinding({ ...finding(), id: '14' }), null, 'id must be a number');
  assert.equal(b.parseFinding({ ...finding(), bot: null }), null);
  assert.equal(b.parseFinding({ ...finding(), at: 'soon' }), null);
  assert.equal(b.parseFinding(finding({ stop: { method: 'POST', path: 'https://elsewhere.example/x', body: {} } })).stop, null, 'Stop only goes to this app’s API');
  assert.equal(b.parseFinding(finding({ conversation: { kind: 'room', id: 'x' } })).conversation, null);
  const l = b.parseList({ enabled: true, findings: [finding(), { junk: 1 }, finding({ id: 2, state: 'dismissed' })], mutes: [{ bot: { id: 'k', name: 'K' }, rule: 'send_burst', until: null }, { rule: 'x' }] });
  assert.deepEqual(l.findings.map((f) => f.id), [14]);
  assert.equal(l.mutes.length, 1);
  assert.equal(b.readOwnNotes('after mcp__kwnt__memory_search: "x"'), true);
  assert.equal(b.readOwnNotes('after WebFetch: "x"'), false);
  assert.equal(b.muteUntil(null), 'for good');
});

test('copy is plain: no emoji, no HTML from data', () => {
  const s = src('components/WatchdogNeedsYou.tsx') + src('watchdog.ts');
  assert.doesNotMatch(s, /dangerouslySetInnerHTML/);
  assert.doesNotMatch(s, /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/u);
  assert.doesNotMatch(src('components/WatchdogNeedsYou.tsx'), /#[0-9a-fA-F]{6}\b/, 'tokens only, no hex');
});

test('App renders the watchdog rows after the other strips, and counts them in Needs you', () => {
  const app = src('App.tsx');
  const budget = app.indexOf('<BudgetNeedsYou onRaise={raiseBudget}');
  const wd = app.indexOf('<WatchdogNeedsYou');
  assert.ok(budget > 0 && wd > budget, 'after the strips');
  assert.ok(wd < app.indexOf('</>', wd), 'inside the strips fragment');
  assert.match(app, /stripsWaiting = [^;]*\bwatchdogRows\b/);
  assert.match(app, /<WatchdogNeedsYou [^>]*onWaiting=\{setWatchdogRows\}/);
});

test('QA F2: the clamp is on an inner block, so the box padding never shows a third line; the pill never splits', async () => {
  const m = await mount({ api: fakeApi(FOUR) });
  const box = m.q('[data-watchdog-row="13"] [data-watchdog-evidence="short"]');
  assert.doesNotMatch(box.className, /line-clamp|truncate/, 'no clamp on the padded box');
  assert.match(box.className, /py-1\.5/);
  const inner = box.firstElementChild;
  assert.doesNotMatch(inner.className, /\bblock\b/, 'block would override the clamp display');
  assert.match(inner.className, /line-clamp-2/, 'two lines at every width');
  assert.doesNotMatch(inner.className, /sm:truncate|max-sm:/);
  assert.match(m.q('[data-mask]').className, /whitespace-nowrap/);
  await m.done();
});

test('QA F3: once the dismiss is sent, Undo is no longer offered and does nothing', async () => {
  const api = fakeApi(FOUR);
  let release;
  api.dismiss = (id) => (api.calls.push(['dismiss', id]), new Promise((r) => (release = () => r('ok'))));
  const m = await mount({ api });
  await click(m.q('[data-watchdog-dismiss="14"]'));
  await settle(39); // 1 ms before the undo wait ends
  assert.equal(m.q('[data-watchdog-undo="14"]').getAttribute('aria-disabled'), null, 'Undo is live during the wait');
  await settle(80);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [['dismiss', 14]], 'sent');
  const u = m.q('[data-watchdog-undo="14"]');
  assert.equal(u.getAttribute('aria-disabled'), 'true');
  await click(u);
  assert.equal(m.q('[data-watchdog-row="14"]'), null, 'the row does not come back while the request is out');
  assert.ok(m.q('[data-watchdog-slim="14"]'));
  release();
  await settle(200);
  assert.equal(m.q('[data-watchdog-slim="14"]'), null);
  assert.equal(m.q('[data-watchdog-row="14"]'), null);
  await m.done();
});

test('QA F4: after a mute, a sibling whose dismiss fails stays on screen with its reason', async () => {
  const twin = finding({ id: 9, bot: { id: 'k_vega', name: 'Vega' }, rule: 'steered_send', at: '2026-12-07T05:00:00Z' });
  const api = fakeApi([...FOUR, twin]);
  const dismiss = api.dismiss;
  api.dismiss = async (id) => {
    if (id === 9) {
      api.calls.push(['dismiss', id]);
      throw new Error('500');
    }
    return dismiss(id);
  };
  const m = await mount({ api });
  await click(m.q('[data-watchdog-mute="13"]'));
  await settle(80);
  await settle(200);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss').map((c) => c[1]).sort(), [13, 9]);
  assert.equal(m.q('[data-watchdog-row="13"]'), null, 'the muted row the server cleared leaves');
  assert.equal(m.q('[data-watchdog-row="9"] [data-watchdog-error]').textContent, 'Couldn’t dismiss it. Try again.', 'the failed one stays, as it does on the server');
  assert.ok(m.q('[data-watchdog-muted]'), 'the mute itself held');
  await m.done();
});

test('QA F1: a person-only 401 on the Inbox read does not open the person-token prompt (real fetch wrapper)', async () => {
  const saved = window.fetch;
  const seen = [];
  const body = JSON.stringify({ error: 'this needs the API token', person_only: true, code: 'person_only' });
  window.fetch = async (u, init) => (seen.push([String(u), init]), new Response(body, { status: 401, headers: { 'content-type': 'application/json' } }));
  b.installUnauthorizedListener();
  let prompts = 0;
  const on = () => prompts++;
  window.addEventListener(b.PERSON_TOKEN_EVENT, on);
  try {
    const l = await b.watchdogApi((u, i) => window.fetch(u, i)).list();
    assert.deepEqual(l, { enabled: false, findings: [], mutes: [] }, 'nothing open, nothing drawn');
    assert.equal(seen.at(-1)[0], '/api/watchdog/findings?state=open');
    assert.equal(seen.at(-1)[1].kwntQuiet, true);
    assert.equal(prompts, 0, 'no sign-in prompt over the Inbox');
    // Control: the same 401 without kwntQuiet does open it, so the check above is real.
    await window.fetch('/api/watchdog/findings?state=open', { cache: 'no-store' });
    assert.equal(prompts, 1);
  } finally {
    window.removeEventListener(b.PERSON_TOKEN_EVENT, on);
    window.fetch = saved;
  }
});

// watchdog-group-card (Oleks, Dec 16): StudioLead had 6 open secret_out findings with look-alike evidence, so each
// Dismiss revealed a twin card and it looked like Dismiss did nothing. One card per bot + rule now.
const NOW = Date.parse('2026-12-07T09:00:00Z');
const JUNO3 = [
  finding({ id: 21, evidence: 'send_message: newest [redacted]', at: '2026-12-07T08:00:00Z', message_id: 'm21' }),
  finding({ id: 20, evidence: 'send_message: middle [redacted]', at: '2026-12-06T12:00:00Z', message_id: 'm20' }),
  finding({ id: 19, evidence: 'send_message: oldest [redacted]', at: '2026-12-05T12:00:00Z', message_id: 'm19' }),
];
const VEGA = FOUR[1];

test('group: 3 findings of one bot and rule draw one card with "3 times", the newest shown, and count as 1', async () => {
  assert.equal(b.timesSince(6, '2026-12-14T12:00:00Z', Date.parse('2026-12-16T09:00:00Z'), 'en-GB'), '6 times since 14 Dec');
  assert.equal(b.timesSince(2, '2026-12-16T12:00:00Z', Date.parse('2026-12-16T13:00:00Z'), 'en-US'), `2 times since ${new Date('2026-12-16T12:00:00Z').toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' })}`);
  const api = fakeApi([...JUNO3, VEGA]);
  const m = await mount({ api, now: NOW });
  const rows = m.qa('[data-watchdog-row]');
  assert.deepEqual(rows.map((r) => r.getAttribute('data-watchdog-row')), ['21', '13'], 'one card for Juno, one for Vega');
  assert.equal(m.waits.at(-1), 2, 'Needs you counts a group as 1');
  const card = rows[0];
  assert.equal(card.getAttribute('data-watchdog-count'), '3');
  const since = b.timesSince(3, '2026-12-05T12:00:00Z', NOW);
  assert.match(since, /^3 times since /);
  assert.equal(card.querySelector('[data-watchdog-times]').textContent, since);
  assert.equal(card.querySelector('h3.sr-only').textContent, `Needs you: watchdog, Juno, looks like a key, ${since}`);
  assert.equal(card.querySelector('time').getAttribute('datetime'), '2026-12-07T08:00:00Z', 'the newest time');
  assert.match(card.querySelector('[data-watchdog-evidence]').textContent, /newest/, 'the newest evidence');
  assert.equal(card.querySelector('[data-watchdog-dismiss]').getAttribute('aria-label'), 'Dismiss all 3');
  // A single finding looks as it did: no count line, no extra label.
  assert.equal(rows[1].querySelector('[data-watchdog-times]'), null);
  assert.equal(rows[1].querySelector('[data-watchdog-dismiss]').getAttribute('aria-label'), null);
  assert.equal(rows[1].querySelector('h3.sr-only').textContent, 'Needs you: watchdog, Vega, read orders, then sent');
  // Details lists every time, newest first, each with its own Open.
  await click(m.q('[data-watchdog-details-toggle="21"]'));
  const occ = m.qa('[data-watchdog-row="21"] [data-watchdog-occurrence]');
  assert.deepEqual(occ.map((o) => o.getAttribute('data-watchdog-occurrence')), ['21', '20', '19']);
  assert.match(occ[2].querySelector('[data-watchdog-evidence]').textContent, /oldest/);
  assert.equal(m.q('[data-watchdog-row="21"] [data-watchdog-occurrences] p').textContent, 'All 3 times');
  await click(m.q('[data-watchdog-occurrence-open="20"]'));
  assert.deepEqual(m.opened.at(-1), { kind: 'thread', id: 'th1', message_id: 'm20', bot_id: 'k_juno' });
  await click(m.q('[data-watchdog-details-toggle="13"]'));
  assert.equal(m.q('[data-watchdog-row="13"] [data-watchdog-occurrences]'), null, 'a single finding has no list');
  await m.done();
});

test('group: Dismiss sends all 3 after the wait with one Undo, and the card leaves; Undo sends none', async () => {
  const api = fakeApi([...JUNO3, VEGA]);
  const m = await mount({ api, now: NOW, undoMs: 300 });
  await click(m.q('[data-watchdog-dismiss="21"]'));
  assert.equal(m.qa('[data-watchdog-slim]').length, 1, 'one slim line');
  assert.equal(m.q('[data-watchdog-slim="21"]').textContent.replace('Undo', ''), 'Dismissed 3. Juno, looks like a key.');
  assert.deepEqual(m.qa('[data-watchdog-row]').map((r) => r.getAttribute('data-watchdog-row')), ['13'], 'no look-alike card shows up under it');
  assert.equal(m.waits.at(-1), 1);
  assert.equal(document.activeElement, m.q('[data-watchdog-undo="21"]'));
  await click(m.q('[data-watchdog-undo="21"]'));
  assert.equal(m.q('[data-watchdog-row="21"]').getAttribute('data-watchdog-count'), '3', 'the whole group is back');
  assert.equal(document.activeElement, m.q('[data-watchdog-dismiss="21"]'));
  await settle(400);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [], 'Undo sent nothing');
  await click(m.q('[data-watchdog-dismiss="21"]'));
  await settle(299); // 1 ms before the undo wait ends
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss'), [], 'nothing before the wait');
  await settle(400);
  await settle(200);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss').map((c) => c[1]).sort(), [19, 20, 21], 'one dismiss per finding');
  assert.equal(m.q('[data-watchdog-slim]'), null);
  assert.deepEqual(m.qa('[data-watchdog-row]').map((r) => r.getAttribute('data-watchdog-row')), ['13']);
  assert.equal(document.activeElement, m.q('[data-watchdog-dismiss="13"]'), 'focus goes to the next card');
  assert.equal(m.waits.at(-1), 1);
  await m.done();
});

test('group: a dismiss that fails keeps that finding, with its reason; the others leave', async () => {
  const api = fakeApi([...JUNO3, VEGA]);
  const dismiss = api.dismiss;
  api.dismiss = async (id) => {
    if (id === 20) {
      api.calls.push(['dismiss', id]);
      throw new Error('500');
    }
    return dismiss(id);
  };
  const m = await mount({ api, now: NOW, undoMs: 300 });
  await click(m.q('[data-watchdog-dismiss="21"]'));
  await settle(400);
  await settle(200);
  assert.deepEqual(api.calls.filter((c) => c[0] === 'dismiss').map((c) => c[1]).sort(), [19, 20, 21]);
  assert.equal(m.q('[data-watchdog-row="21"]'), null);
  const card = m.q('[data-watchdog-row="20"]');
  assert.ok(card, 'the one the server kept is still here');
  assert.equal(card.getAttribute('data-watchdog-count'), '1');
  assert.equal(card.querySelector('[data-watchdog-times]'), null);
  assert.equal(card.querySelector('[data-watchdog-error]').textContent, 'Couldn’t dismiss it. Try again.');
  assert.equal(document.activeElement, card.querySelector('[data-watchdog-dismiss="20"]'));
  assert.equal(m.waits.at(-1), 2);
  await m.done();
});

test('a list that started before a dismiss and ends after it never brings the dismissed card back', async () => {
  let late;
  let n = 0;
  const api = fakeApi(() => (++n === 1 ? { enabled: true, findings: [...JUNO3, VEGA], mutes: [] } : new Promise((r) => (late = r))));
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = b.createRoot(host);
  const waits = [];
  const props = { api, now: NOW, undoMs: 300, onWaiting: (x) => waits.push(x) };
  root.render(h(b.WatchdogNeedsYou, { ...props, refreshKey: 0 }));
  await settle();
  root.render(h(b.WatchdogNeedsYou, { ...props, refreshKey: 1 }));
  await settle();
  assert.equal(typeof late, 'function', 'a second read is out');
  await click(host.querySelector('[data-watchdog-dismiss="21"]'));
  await settle(400);
  await settle(200);
  assert.equal(host.querySelector('[data-watchdog-row="21"]'), null, 'dismissed');
  late({ enabled: true, findings: [...JUNO3, VEGA], mutes: [] });
  await settle();
  assert.equal(host.querySelector('[data-watchdog-row="21"]'), null, 'the stale read does not bring it back');
  assert.equal(host.querySelector('[data-watchdog-row="20"]'), null);
  assert.deepEqual([...host.querySelectorAll('[data-watchdog-row]')].map((r) => r.getAttribute('data-watchdog-row')), ['13']);
  assert.equal(waits.at(-1), 1);
  root.unmount();
  host.remove();
  await settle();
});
