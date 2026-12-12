// errors-said-once PR 1 (Pixel, Dec 7 2026): the one message block, the plain-words map and the one toast host.
// Rule: mockup-kit/MESSAGES.md. Audit rows: SH-01 and P0 #10 (raw server text as the headline, no shared component).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { Message, PlainMessage, MessageChip, namedItems } from './src/components/Message';
  export { plainError, plainLine } from './src/plainWords';
  export { ToastHost, Toasts, TOAST_ICONS } from './src/components/Toasts';
  export { showToast, dismissToast, clearToasts, currentToasts, TOASTS_PER_STACK } from './src/toastStore';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);
const h = m.createElement;
const html = (el) => m.renderToStaticMarkup(el);
const count = (s, re) => (s.match(re) ?? []).length;
const RAW = /database is locked|HTTP \d{3}|kwant is restarting\b(?!\.)|disk is full|verifier is not running|Execution failed/;

// ---------- the message block ----------

test('a bad block is the one live alert, names its problem and has exactly one action', () => {
  const out = html(h(m.Message, { tone: 'bad', problem: 'send', head: 'Not sent to Pike', why: 'kwant’s database was busy. Your text is kept.', action: { label: 'Send again', onClick: () => {} } }));
  assert.equal(count(out, /role="alert"/g), 1);
  assert.equal(count(out, /role="status"|aria-live/g), 0, 'no second live region');
  assert.match(out, /class="kw-msg kw-msg--bad"/);
  assert.match(out, /data-problem="send"/);
  assert.equal(count(out, /<button/g), 1);
  assert.match(out, /<button[^>]*class="kw-msg-act"[^>]*>Send again<\/button>/);
  assert.match(out, /<p class="kw-msg-head">Not sent to Pike<\/p>/);
});

test('warn and info are calm: role=status and no button, even when an action is passed', () => {
  for (const tone of ['warn', 'info']) {
    const out = html(h(m.Message, { tone, problem: 'restart', head: 'kwant is restarting.', why: 'This comes back by itself.', action: { label: 'Try again', onClick: () => {} } }));
    assert.equal(count(out, /role="status"/g), 1, tone);
    assert.doesNotMatch(out, /role="alert"/, tone);
    assert.doesNotMatch(out, /<button/, `${tone}: kwant is handling it, so no button`);
  }
});

test('at most 2 named items show; the rest sit behind "Show all N"', () => {
  const paths = ['.remember/session.md', 'scratch/main.go', 'a.ts', 'b.ts', 'c.ts', 'd.ts', 'e.ts', 'f.ts', 'g.ts'];
  const out = html(h(m.Message, { tone: 'bad', problem: 'approve-stale', head: 'Files changed after the check', why: 'Nothing was approved.', items: paths, action: { label: 'Check again', onClick: () => {} } }));
  const visible = out.replace(/<details[\s\S]*?<\/details>/g, '');
  assert.match(visible, /\.remember\/session\.md, scratch\/main\.go and 7 more/);
  assert.doesNotMatch(visible, /c\.ts/, 'the third path is not in the visible text');
  assert.match(out, /<details class="kw-msg-more"><summary>Show all 9<\/summary>/);
  assert.equal(m.namedItems(['a', 'b']), 'a and b');
  assert.equal(count(html(h(m.Message, { tone: 'info', problem: 'x', head: 'h', items: ['a', 'b'] })), /Show all/g), 0);
});

test('raw text lives behind "Show details", never in the headline', () => {
  const out = html(h(m.Message, { tone: 'bad', problem: 'save', head: 'Couldn’t save the bot.', why: 'kwant’s database was busy.', details: 'database is locked', action: { label: 'Save', onClick: () => {} } }));
  const [before, after] = out.split('<details');
  assert.doesNotMatch(before, /database is locked/);
  assert.match(after, /<summary>Show details<\/summary>.*database is locked/s);
});

test('while the action runs, the button says so and is disabled; the block stays', () => {
  const out = html(h(m.Message, { tone: 'bad', problem: 'send', head: 'Not sent to Pike', action: { label: 'Send again', busy: true, busyLabel: 'Sending…', onClick: () => {} } }));
  assert.match(out, /<button[^>]*disabled=""[^>]*>Sending…<\/button>/);
  assert.match(out, /role="alert"/);
});

test('a chip is a status word: not live, no sentence', () => {
  const out = html(h(m.MessageChip, { tone: 'bad' }, 'Not approved'));
  assert.equal(out, '<span class="kw-msg-chip kw-msg-chip--bad">Not approved</span>');
});

// ---------- the plain-words map (MESSAGES.md copy table) ----------

const ctx = { what: 'approve', unchanged: 'Nothing was approved.' };

test('database is locked → "Couldn’t {do it}." + "kwant’s database was busy. Nothing was {changed}."', () => {
  const p = m.plainError(new Error('database is locked'), ctx);
  assert.deepEqual([p.tone, p.head, p.why, p.retry, p.raw], ['bad', 'Couldn’t approve.', 'kwant’s database was busy. Nothing was approved.', true, 'database is locked']);
  const body = m.plainError({ error: 'database is locked' }, ctx);
  assert.equal(body.head, 'Couldn’t approve.', 'a JSON body works too');
});

test('restarting / 503 is calm amber with no retry', () => {
  for (const err of [new Error('kwant is restarting'), Object.assign(new Error('Request failed'), { status: 503 })]) {
    const p = m.plainError(err, ctx);
    assert.deepEqual([p.tone, p.head, p.why, p.retry], ['warn', 'kwant is restarting.', 'This comes back by itself.', false]);
  }
});

test('HTTP 500 and "Something went wrong" say kwant hit an error, raw behind details', () => {
  const p = m.plainError(Object.assign(new Error('Something went wrong (HTTP 500).'), { status: 500 }), { what: 'make the space' });
  assert.equal(p.head, 'Couldn’t make the space.');
  assert.equal(p.why, 'kwant hit an error. Show details has the log line.');
  assert.equal(p.raw, 'Something went wrong (HTTP 500).');
});

test('disk full, checker down, already answered, gone, driver text', () => {
  assert.equal(m.plainError('disk is full', { what: 'attach' }).head, 'Couldn’t attach: the disk kwant runs on is full.');
  assert.equal(m.plainError('the verifier is not running', ctx).head, 'The checker isn’t running, so the checks couldn’t start.');
  const answered = m.plainError(Object.assign(new Error('already answered'), { status: 409 }), ctx);
  assert.deepEqual([answered.tone, answered.head, answered.retry], ['info', 'Already answered.', false], '409 is never red');
  const gone = m.plainError(Object.assign(new Error('not found'), { status: 404 }), ctx);
  assert.deepEqual([gone.tone, gone.head], ['info', 'This one is gone.']);
  const drv = m.plainError('Execution failed: grok exited 1 at pp_9f3a2c1d', { what: 'review', check: 'fresh-eyes review' });
  assert.equal(drv.head, 'The fresh-eyes review couldn’t run.');
  assert.match(drv.raw, /pp_9f3a2c1d/, 'the id only in details');
});

test('a server sentence written for people stays as the reason; anything raw never reaches head or why', () => {
  const human = m.plainError(new Error('That bot is paused. Resume it first'), { what: 'send your message' });
  assert.equal(human.why, 'That bot is paused. Resume it first.');
  for (const raw of ['database is locked', 'HTTP 502', 'disk is full', 'Execution failed: codex', 'ECONNRESET at socket', 'card pp_1234abcd failed', 'Couldn’t reach the box: connection refu…']) {
    const p = m.plainError(new Error(raw), { what: 'save the bot' });
    assert.doesNotMatch(`${p.head} ${p.why ?? ''}`, RAW, raw);
    assert.doesNotMatch(`${p.head} ${p.why ?? ''}`, /pp_[0-9a-f]{6,}|ECONNRESET|refu…/, raw);
  }
  assert.equal(m.plainLine({ head: 'Couldn’t approve.', why: 'kwant’s database was busy.' }), 'Couldn’t approve. kwant’s database was busy.');
});

test('a network failure says kwant didn’t answer', () => {
  const p = m.plainError(new TypeError('Failed to fetch'), { what: 'send your message' });
  assert.deepEqual([p.tone, p.head, p.why], ['bad', 'Couldn’t send your message.', 'kwant didn’t answer. Check the connection.']);
});

test('F1: a status that only exists as text ("HTTP 503", as the call sites throw it) still reaches the map', () => {
  const r = m.plainError(new Error('HTTP 503'), { what: 'send your message' });
  assert.deepEqual([r.kind, r.tone, r.head, r.retry], ['restarting', 'warn', 'kwant is restarting.', false]);
  assert.equal(m.plainError(new Error('HTTP 401'), ctx).kind, 'no-access');
  assert.equal(m.plainError(new Error('HTTP 404'), ctx).kind, 'gone');
  assert.equal(m.plainError(new Error('HTTP 500'), ctx).kind, 'server-error');
  assert.equal(m.plainError(Object.assign(new Error('x'), { status: 503 }), ctx).kind, 'restarting');
});

test('F2: a toast never points at "Show details" (a toast has none); a block still does', () => {
  const toast = m.plainError(new Error('HTTP 500'), { what: 'send your message', surface: 'toast' });
  assert.doesNotMatch(m.plainLine(toast), /Show details/);
  assert.equal(toast.why, 'kwant hit an error.');
  const block = m.plainError(new Error('HTTP 500'), { what: 'send your message' });
  assert.match(block.why, /Show details has the log line/);
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /plainError\(err, \{ \.\.\.ctx, surface: 'toast' \}\)/, 'failToast asks for toast words');
});

test('F3/F4: a code bug or "offline" in a sentence is not the network; a missing tool is not "gone"', () => {
  assert.notEqual(m.plainError(new TypeError('Cannot read properties of undefined (reading \'id\')'), ctx).kind, 'offline');
  assert.notEqual(m.plainError(new Error('Pike is offline right now.'), ctx).kind, 'offline');
  assert.equal(m.plainError(new TypeError('NetworkError when attempting to fetch resource.'), ctx).kind, 'offline');
  assert.equal(m.plainError(new TypeError('Load failed'), ctx).kind, 'offline');
  assert.notEqual(m.plainError(new Error('Executable not found in PATH: git'), ctx).kind, 'gone');
  assert.equal(m.plainError(new Error('Task not found'), ctx).kind, 'gone');
});

test('PlainMessage: a retry only where the map says one belongs', () => {
  const retry = { label: 'Try again', onClick: () => {} };
  const busy = html(h(m.PlainMessage, { error: m.plainError('database is locked', ctx), retry }));
  assert.match(busy, /role="alert"[^>]*data-problem="db-busy"/);
  assert.equal(count(busy, /<button/g), 1);
  const restarting = html(h(m.PlainMessage, { error: m.plainError('kwant is restarting', ctx), retry }));
  assert.doesNotMatch(restarting, /<button/);
  assert.match(restarting, /role="status"/);
});

// ---------- the one toast host (SH-01) ----------

test('the same problem key never stacks: it updates the one toast in place', () => {
  m.clearToasts();
  const a = m.showToast({ title: 'Couldn’t stop the reply.', detail: 'kwant’s database was busy.', tone: 'bad', key: 'stop-reply' });
  const b = m.showToast({ title: 'Couldn’t stop the reply.', detail: 'kwant hit an error.', tone: 'bad', key: 'stop-reply' });
  assert.equal(a, b);
  assert.equal(m.currentToasts().length, 1);
  assert.equal(m.currentToasts()[0].detail, 'kwant hit an error.');
  assert.equal(m.currentToasts()[0].seq, 1, 'its timer restarts');
  m.showToast({ title: 'Writer finished a task', tone: 'news' });
  m.showToast({ title: 'Writer finished a task', tone: 'news' });
  assert.equal(m.currentToasts().length, 2, 'without a key, the same words dedupe too');
  m.clearToasts();
});

test('F5: without a key, the same words with a different action stay two toasts', () => {
  m.clearToasts();
  m.showToast({ title: 'Needs you', detail: 'Approve the plan', tone: 'warn', action: { label: 'Open in Alpha', onClick: () => {} } });
  m.showToast({ title: 'Needs you', detail: 'Approve the plan', tone: 'warn', action: { label: 'Open in Beta', onClick: () => {} } });
  assert.deepEqual(m.currentToasts().map((t) => t.action.label), ['Open in Alpha', 'Open in Beta']);
  m.clearToasts();
});

test('each stack keeps its last 3', () => {
  m.clearToasts();
  for (let i = 0; i < 5; i++) m.showToast({ title: `t${i}` });
  m.showToast({ title: 'from another space', position: 'top', tone: 'news' });
  const all = m.currentToasts();
  assert.deepEqual(all.filter((t) => t.position === 'bottom').map((t) => t.title), ['t2', 't3', 't4']);
  assert.equal(all.filter((t) => t.position === 'top').length, 1);
  m.clearToasts();
});

test('the host draws both stacks in one live region, and the icon follows the tone', () => {
  m.clearToasts();
  m.showToast({ title: 'Couldn’t load earlier messages.', tone: 'bad' });
  m.showToast({ title: 'Deleted Wren.', tone: 'ok' });
  m.showToast({ title: 'Pike asked a question', tone: 'news', position: 'top' });
  const out = html(h(m.ToastHost));
  assert.equal(count(out, /role="status"|role="alert"|aria-live/g) , 2, 'role=status + aria-live on the host only');
  assert.match(out, /^<div role="status" aria-live="polite" data-toast-host="">/);
  assert.match(out, /data-toasts="top"/);
  assert.match(out, /data-toasts="bottom"/);
  assert.match(out, /data-toast="bad"[\s\S]*?lucide-circle-alert[^"]*text-bad/);
  assert.match(out, /data-toast="ok"[\s\S]*?lucide-check[^"]*text-ok/);
  assert.match(out, /data-toast="news"[\s\S]*?lucide-arrow-right-left[^"]*text-info/);
  assert.doesNotMatch(out, /text-warn/, 'no amber icon on a failure or a success');
  m.clearToasts();
});

test('App and Shell share the one host: Shell renders <ToastHost /> once, App keeps no stack of its own', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const shell = readFileSync(new URL('../src/Shell.tsx', import.meta.url), 'utf8');
  assert.equal(count(shell, /<ToastHost \/>/g), 1);
  assert.doesNotMatch(shell, /<Toasts\b/);
  assert.doesNotMatch(app, /<Toasts\b|<ToastHost\b/, 'App draws no toasts itself');
  assert.doesNotMatch(app, /setToasts|useState<Toast\[\]>/);
  assert.doesNotMatch(shell, /setToasts|useState<Toast\[\]>/);
  // A failure toast's words come from the map, never the raw err.message.
  assert.doesNotMatch(app, /pushToast\([^)]*err(?:\s+instanceof Error)?\s*\?\s*err\.message/);
  assert.doesNotMatch(app, /Request failed \(HTTP \$\{res\.status\}\)\. Try again/);
});
