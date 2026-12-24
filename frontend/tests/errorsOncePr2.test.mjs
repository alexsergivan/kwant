// errors-said-once PR 2 (Pixel, Dec 7 2026): a failed send keeps the text (PX-01/11/13), Approve all says it once
// (IN-08), a failed Save shows next to Save (PX-04/07), plus Rigel's F5-F7 on the plain-words map.
// Rule: mockup-kit/MESSAGES.md; mockups 03 and 04 in errors-said-once/design.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'getComputedStyle', 'localStorage', 'sessionStorage', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });

const m = await loadBundled(`
  export { plainError, notSentTo } from './src/plainWords';
  export { batchSummary } from './src/components/InboxNew';
  export { botSaveError } from './src/components/NewAgentModal';
  export { PlainMessage } from './src/components/Message';
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
`);
const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), 'utf8');
const ctx = { what: 'approve' };
const rows = (statuses, raw = 'database is locked') =>
  statuses.map((status, i) => ({ id: `r${i}`, task_id: `t${i}`, title: `Item ${i}`, kwant_id: `k${i}`, kwant_name: `Bot ${i}`, status, ...(status === 'error' ? { raw } : {}) }));

// ---------- PX-01 / PX-11 / PX-13: a failed send keeps the text ----------

test('PX-01: "Not sent to Pike" + the cause + "Your text is kept." (mockup 03), with one Send again', () => {
  const p = m.notSentTo(new Error('database is locked'), 'Pike');
  assert.deepEqual([p.tone, p.head, p.why, p.retry], ['bad', 'Not sent to Pike', 'kwant’s database was busy. Your text is kept.', true]);
  assert.equal(p.raw, 'database is locked', 'raw only behind Show details');
  const restarting = m.notSentTo(new Error('HTTP 503'), 'Pike');
  assert.deepEqual([restarting.tone, restarting.retry], ['warn', false]);
  assert.match(restarting.why, /Your text is kept\./);
  assert.equal(m.notSentTo(new Error('HTTP 500'), 'Pike').head, 'Not sent to Pike');
});

test('PX-01: the chat composer gets the text and files back on a failed send, and App shows no toast while it is open', () => {
  const chat = src('components/ChatView.tsx');
  assert.match(chat, /setInputVal\(\(now\) => \(now \? now : draftText\)\)/, 'the text comes back');
  assert.match(chat, /setUploads\(\(now\) => \(now\.length \? now : draftUploads\)\)/, 'the files come back');
  assert.match(chat, /problem="chat-send"/);
  assert.match(chat, /label: 'Send again'/);
  const app = src('App.tsx');
  const fail = app.slice(app.indexOf("console.error('Failed sending chat:'"), app.indexOf("console.error('Failed sending chat:'") + 1200);
  assert.match(fail, /if \(openCtxRef\.current === targetId\) \{[\s\S]*setSendFail\(/, 'composer on screen: the line, not a toast');
  assert.doesNotMatch(fail.slice(0, fail.indexOf('} else {')), /failToast/);
});

test('PX-11: Pip keeps the text and offers one Send again instead of "Try again." with no button', () => {
  const pip = src('components/PipHome.tsx');
  assert.doesNotMatch(pip, /Couldn't send that\. Try again\./);
  assert.match(pip, /const problem = notSentTo\(err, 'Pip', draft \? q : undefined\);[\s\S]{0,300}setError\(problem\);/);
  assert.match(pip, /problem="pip-send"[\s\S]{0,300}label: 'Send again'/);
});

// ---------- IN-08: Approve all says it once ----------

test('IN-08: none approved is one red summary (mockup 04): "None of the 5 were approved", cause once, "Try all 5 again"', () => {
  const s = m.batchSummary(rows(['error', 'error', 'error', 'error', 'error']));
  assert.equal(s.head, 'None of the 5 were approved');
  assert.equal(s.why, 'kwant’s database was busy, so nothing changed. All 5 are still waiting here.');
  assert.deepEqual(s.details, ['database is locked (5 times)']);
  assert.equal(s.retry, 5);
  assert.equal(s.tone, 'bad');
});

test('IN-08: some approved, some not; a stopped batch; nothing failed gives no summary', () => {
  const some = m.batchSummary(rows(['approved', 'error', 'approved', 'error', 'approved']));
  assert.equal(some.head, '2 of 5 weren’t approved');
  assert.equal(some.why, 'kwant’s database was busy, so they didn’t change. 2 are still waiting here.');
  const halted = m.batchSummary(rows(['error', 'stopped', 'stopped']), 'You need to sign in again, so the batch stopped.');
  assert.equal(halted.head, 'None of the 3 were approved');
  assert.equal(halted.why, 'You need to sign in again, so the batch stopped. All 3 are still waiting here.');
  assert.equal(m.batchSummary(rows(['approved', 'approved', 'came_back'])), null);
});

test('IN-08: rows get a "Not approved" chip, never the sentence; no green notice, no "finished" when it failed', () => {
  const inbox = src('components/InboxNew.tsx');
  assert.match(inbox, /<MessageChip tone="bad"[^>]*>Not approved<\/MessageChip>/);
  assert.match(inbox, /problem="approve-all"/);
  const store = src('inboxStore.ts');
  assert.doesNotMatch(store, /Couldn’t approve: \$\{why\}/, 'no sentence per row');
  assert.match(store, /const notice = failed \|\| done\.halted \? null/, 'the summary is the one place');
  assert.doesNotMatch(store, /tone: back \|\| done\.halted \? 'info' : 'ok'/, 'never green for 0 approved');
});

// ---------- PX-04 / PX-07: a failed Save shows next to Save ----------

test('PX-04: a failed bot Save is plain words in the sticky footer; a check before saving gets no retry', () => {
  const busy = m.botSaveError('database is locked', true);
  assert.deepEqual([busy.tone, busy.head, busy.why, busy.retry], ['bad', 'Couldn’t save the bot.', 'kwant’s database was busy. Nothing was saved.', true]);
  const named = m.botSaveError('Nothing was saved. Fix the entry marked above, then save again.', true);
  assert.equal(named.retry, false);
  assert.doesNotMatch(named.why, /Nothing was saved\..*Nothing was saved/);
  const modal = src('components/NewAgentModal.tsx');
  const footer = modal.slice(modal.indexOf('data-form-footer'));
  assert.match(footer.slice(0, 600), /problem="bot-save"/, 'inside the footer, above Save');
  assert.doesNotMatch(modal, /\{error && <p className="text-meta text-bad">\{error\}<\/p>\}/);
});

test('PX-07: the team Save error sits in a sticky footer right above Save, not at the top of the modal', () => {
  const modal = src('components/ManageTeamModal.tsx');
  const formAt = modal.indexOf('<form ref={formRef}');
  assert.ok(formAt > 0);
  // DeleteNote (its own component, below Delete) has role=alert; the modal itself has nothing above the form.
  assert.doesNotMatch(modal.slice(modal.indexOf('export const ManageTeamModal'), formAt), /role="alert"|bg-bad\/10/, 'nothing at the top');
  assert.match(modal, /className="sticky bottom-0[^"]*" data-form-footer>\s*\{saveFail && <PlainMessage[^>]*problem="team-save"/);
});

// ---------- the map: Rigel's F5-F7 ----------

test('F5: 502 and 504 count as restarting (a deploy behind a proxy)', () => {
  for (const s of ['HTTP 502', 'HTTP 504', '502']) assert.equal(m.plainError(new Error(s), ctx).kind, 'restarting', s);
  assert.equal(m.plainError(new Error('HTTP 500'), ctx).kind, 'server-error');
});

test('F6: a thrown code error goes behind Show details, never the reason', () => {
  for (const s of ["Cannot read properties of undefined (reading 'id')", 'x.map is not a function', 'foo is not defined']) {
    const p = m.plainError(new Error(s), { what: 'save the bot' });
    assert.ok(!p.why || !p.why.includes(s.slice(0, 12)), s);
    assert.equal(p.raw, s);
  }
});

test('F7: only "HTTP nnn" or a bare "nnn" is a status; "500 files changed" is a sentence', () => {
  assert.notEqual(m.plainError(new Error('500 files changed'), ctx).kind, 'server-error');
  assert.equal(m.plainError(new Error('500'), ctx).kind, 'server-error');
  assert.equal(m.plainError(new Error('HTTP 404'), ctx).kind, 'gone');
});

// ---------- Mira's PR 1 notes for PR 2 ----------

test('IN-08 rows: the chip is the one red mark, no red icon beside it (mockup 04)', () => {
  const inbox = src('components/InboxNew.tsx');
  const error = /^\s*error: \{[^\n]*$/m.exec(inbox.slice(inbox.indexOf('const ROW_STATUS')))[0];
  assert.doesNotMatch(error, /AlertTriangle|text-bad" aria-hidden/);
});

test('the toast × is 32 px to hit at 1440 and 44 px on a phone, with the focus ring', () => {
  const toasts = src('components/Toasts.tsx');
  const btn = toasts.slice(toasts.indexOf('aria-label="Dismiss"'), toasts.indexOf('<X ', toasts.indexOf('aria-label="Dismiss"')));
  for (const c of ['kw-focus', 'w-8', 'h-8', 'max-sm:w-11', 'max-sm:h-11']) assert.ok(btn.includes(c), c);
});

test('PX-01: the send line sits right above the field (the New tag room it once sat above is gone since #1802)', () => {
  const chat = src('components/ChatView.tsx');
  const line = chat.indexOf('problem="chat-send"'), form = chat.indexOf('data-composer-form', line);
  assert.ok(line > 0 && line < form);
  assert.equal(chat.indexOf('data-new-tag-room'), -1);
});

test('PX-01: the text that comes back gets its full height (a phone wraps it to two lines)', () => {
  const chat = src('components/ChatView.tsx');
  const restore = chat.slice(chat.indexOf('setInputVal((now) => (now ? now : draftText));'), chat.indexOf('recipientsOf(inputVal'));
  assert.match(restore, /afterRender\(\(\) => \{[\s\S]*scrollHeight/);
});

// ---------- Rigel's PR 2 QA (qa.md "PR 2"): F1-F4 ----------

test('QA F1: a send that fails after the person moved to another chat never restores its text there', () => {
  const chat = src('components/ChatView.tsx');
  assert.match(chat, /const contextKeyRef = useRef\(contextKey\);\s*contextKeyRef\.current = contextKey;/, 'the open chat is tracked');
  const body = chat.slice(chat.indexOf('const draftText = inputVal;'), chat.indexOf('setInputVal((now) => (now ? now : draftText))'));
  assert.match(body, /const draftKey = contextKey;/, 'the send remembers its chat');
  assert.match(body, /if \(contextKeyRef\.current !== draftKey\) return;/, 'and gives nothing back once the chat changed');
  assert.match(chat, /typeof r === 'string' && contextKeyRef\.current === draftKey/, 'the /idea drop does the same');
});

test('QA F2: emptying the box lets the "Not sent" line go, so new text never gets "Your text is kept"', () => {
  const chat = src('components/ChatView.tsx');
  assert.match(chat, /if \(sendFail\?\.retry && !val\.trim\(\) && uploads\.length === 0\) onDismissSendFail\?\.\(\);/);
});

test('QA F3: a 401 with an {error:"unauthorized"} body still reads as the access token', () => {
  const p = m.notSentTo(Object.assign(new Error('unauthorized'), { status: 401 }), 'Pike');
  assert.equal(p.why, 'kwant needs your access token again. Your text is kept.');
  assert.match(src('App.tsx'), /throw Object\.assign\(new Error\(message\), \{ status: res\.status(, code)? \}\);/, 'the send keeps the status');
  const locked = m.notSentTo(Object.assign(new Error('database is locked'), { status: 500 }), 'Pike');
  assert.equal(locked.why, 'kwant’s database was busy. Your text is kept.', 'a 500 body still wins over the status');
});

test('QA F4: one left is singular ("1 of 2 wasn’t approved … it didn’t change")', () => {
  const s = m.batchSummary(rows(['approved', 'error']));
  assert.equal(s.head, '1 of 2 wasn’t approved');
  assert.equal(s.why, 'kwant’s database was busy, so it didn’t change. It is still waiting here.');
  assert.equal(m.batchSummary(rows(['approved', 'error', 'error'])).head, '2 of 3 weren’t approved');
});

// ---------- Mira's design check D1/D2 (design-check-pr2.md) ----------

test('Mira D1: a finished batch with a summary has no "keeps going" strip, and its button reads Close', () => {
  const inbox = src('components/InboxNew.tsx');
  const strip = inbox.indexOf('The batch keeps going');
  assert.ok(strip > 0);
  assert.match(inbox.slice(strip - 400, strip), /\{!finished && \(\s*<p [^>]*data-batch-leave>/, 'the strip shows only while the batch runs');
  assert.equal(inbox.split('The batch keeps going').length, 2, 'said in one place only');
  assert.match(inbox, /onClick=\{clearBatch\}[^>]*data-batch-done>\s*\{summary \? 'Close' : 'Done'\}/, 'Close after a failed batch, same clearBatch');
  // the summary that switches it to Close is set for 0 approved (mockup 04)
  assert.ok(m.batchSummary(rows(['error', 'error'])));
});

test('Mira D2: a failed Save message has no button of its own; Save below is the one retry, and there is 1 role=alert', () => {
  for (const [file, problem] of [['components/NewAgentModal.tsx', 'bot-save'], ['components/ManageTeamModal.tsx', 'team-save']]) {
    const modal = src(file);
    const at = modal.indexOf(`problem="${problem}"`);
    const tag = modal.slice(modal.lastIndexOf('<PlainMessage', at), modal.indexOf('/>', at) + 2);
    assert.doesNotMatch(tag, /retry=/, `${file}: no retry in the message`);
    assert.doesNotMatch(modal, /Save again|label: isEdit \? 'Save again' : 'Try again'/, `${file}: no second Save`);
  }
  for (const error of [m.botSaveError('database is locked', true), m.botSaveError('database is locked', false), m.plainError('HTTP 500', { what: 'save the team', unchanged: 'Nothing was saved.' })]) {
    const html = m.renderToStaticMarkup(m.React.createElement(m.PlainMessage, { error, problem: 'bot-save' }));
    assert.equal(html.split('role="alert"').length - 1, 1, 'exactly one alert');
    assert.doesNotMatch(html, /<button/, 'no button in the message');
    assert.match(html, /Nothing was saved\./);
  }
});
