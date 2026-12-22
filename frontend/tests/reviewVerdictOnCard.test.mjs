// review-verdict-on-card (autonomy/review-verdict-on-card/brief.md): after a teammate finishes, the lead's
// fresh-eyes check (task_review) shows as one line on the result card instead of a second chat message
// ("I passed YuEResearcher's hardware lookup. PR #36 is merged ...", Dec 19 18:27:07). The verdict comes on the live
// Delegation (Lin's #2440): review_verdict "passed" | "sent_back", review_note, review_by, review_message_id.
// Red on main 98a8fabd5: the card has no [data-review-verdict] and delegationReview doesn't exist.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.fetch = async () => ({ ok: false, status: 404, json: async () => ({}) });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * as th from './src/threads';
  export { DelegationCard } from './src/components/DelegationCard';
`);
const { React, createRoot, th } = m;
const h = React.createElement;
const settle = async (n = 8) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const text = (e) => e.textContent.replace(/\s+/g, ' ').trim();
/** What a screen reader reads: the text without aria-hidden parts. */
const heard = (e) => {
  const c = e.cloneNode(true);
  for (const x of c.querySelectorAll('[aria-hidden="true"]')) x.remove();
  return text(c);
};

// The Dec 19 shape: StudioLead handed YuEResearcher a hardware lookup; the result message's meta.
const NOTE = 'PR #36 is merged on main and the docs list GPU memory per model, which is what the brief asked for.';
const rawMeta = (extra = {}) => ({
  kind: 'delegation_result', delegation_id: 'dlg-1', thread_id: 'th-1', specialist_id: 'k-yue', specialist_name: 'YuEResearcher',
  lead_id: 'k-studio', status: 'completed', title: 'Hardware lookup', ...extra,
});
const live = (review) => ({
  id: 'dlg-1', thread_id: 'th-1', lead_kwant_id: 'k-studio', specialist_kwant_id: 'k-yue', origin_channel_id: 'ch-1', origin_kwant_id: null,
  origin_thread_id: null, task: 'Find the GPU', title: 'Hardware lookup', status: 'completed', result_message_id: 'msg-1', error: null,
  created_at: '2026-12-19T18:20:00Z', started_at: '2026-12-19T18:20:01Z', ended_at: '2026-12-19T18:26:30Z',
  ...(review ? { review_verdict: review.verdict, review_note: review.note, review_by: review.by, review_message_id: review.on ?? 'msg-1',
    reviewed_at: '2026-12-19T18:27:07Z' } : {}),
});

async function card(meta, liveRec) {
  document.body.innerHTML = '';
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  const props = { meta: th.parseDelegationMeta(meta), text: 'The GPU list is in docs/hardware.md.', messageId: 'msg-1', live: liveRec,
    onOpenThread: () => {}, onCancel: async () => {} };
  root.render(h(m.DelegationCard, props));
  await settle();
  return { el, root, props, q: (x) => el.querySelector(x) };
}

test('pass: the card says who checked it, a holo Passed sticker and the note; heard as one sentence', async () => {
  const { q } = await card(rawMeta(), live({ verdict: 'passed', note: NOTE, by: 'StudioLead' }));
  const line = q('[data-review-verdict]');
  assert.ok(line, 'the review line shows');
  assert.equal(line.dataset.reviewVerdict, 'passed');
  assert.equal(line.querySelectorAll('[data-sticker="holo"]').length, 1, 'one holo sticker');
  assert.equal(document.querySelectorAll('[data-sticker="holo"]').length, 1, 'at most one holo per card');
  assert.equal(line.querySelector('.kw-chip-warn'), null);
  assert.equal(q('[data-review-note]').textContent, NOTE, 'the note as kwnt sent it, not rewritten');
  assert.equal(heard(line), `Checked by StudioLead: passed. ${NOTE}`);
  assert.match(text(line), /^Checked by StudioLead.*Passed/);
  // The lead's pixel avatar sits beside it
  assert.equal(line.querySelectorAll('.kw-avatar').length, 1, "the lead's pixel avatar shows beside it");
});

test('sent back: a plain amber chip, never holo, and the note', async () => {
  const { q } = await card(rawMeta(), live({ verdict: 'sent_back', note: 'The brief asked for VRAM per card; the result lists only model names.', by: 'StudioLead' }));
  const line = q('[data-review-verdict]');
  assert.equal(line.dataset.reviewVerdict, 'sent_back');
  assert.equal(document.querySelectorAll('[data-sticker]').length, 0, 'no sticker on a send-back');
  assert.ok(line.querySelector('.kw-chip.kw-chip-warn'), 'plain warn chip');
  assert.equal(heard(line), 'Checked by StudioLead: sent back. The brief asked for VRAM per card; the result lists only model names.');
  assert.match(text(line), /Sent back/);
});

test('no verdict yet, or an older message: the card renders exactly as before', async () => {
  for (const rec of [live(null), live(undefined), null]) {
    const { el, q } = await card(rawMeta(), rec);
    assert.equal(q('[data-review-verdict]'), null);
    assert.doesNotMatch(text(el), /Checked/);
  }
});

test('invalid review data shows nothing (never a guessed verdict)', async () => {
  for (const bad of ['maybe', 'pass', 'fail', 'PASSED', '', 42, null]) {
    const rec = { ...live({ verdict: 'passed', note: 'x', by: 'StudioLead' }), review_verdict: bad };
    const { q } = await card(rawMeta(), rec);
    assert.equal(q('[data-review-verdict]'), null, JSON.stringify(bad));
  }
});

test('a review about another result message shows nothing on this card (a send-back re-runs the hand-off)', async () => {
  for (const on of ['msg-2', '', null, undefined]) {
    const rec = { ...live({ verdict: 'sent_back', note: 'Missing VRAM.', by: 'StudioLead' }), review_message_id: on };
    const { q } = await card(rawMeta(), rec);
    assert.equal(q('[data-review-verdict]'), null, String(on));
  }
});

test('the message meta alone never shows a verdict (it lives on the delegation)', async () => {
  const { q } = await card(rawMeta({ review: { verdict: 'passed', note: 'Fine.', by: 'StudioLead' }, review_verdict: 'passed' }), null);
  assert.equal(q('[data-review-verdict]'), null);
});

test('a live delegation_updated with the verdict adds the line to an open card', async () => {
  const c = await card(rawMeta(), live(null));
  assert.equal(c.q('[data-review-verdict]'), null);
  c.root.render(h(m.DelegationCard, { ...c.props, live: live({ verdict: 'passed', note: NOTE, by: 'StudioLead' }) }));
  await settle();
  assert.ok(c.q('[data-review-verdict="passed"]'));
});

test('no note or no name still reads cleanly; the note is plain text, never HTML', async () => {
  const a = await card(rawMeta(), live({ verdict: 'passed', note: '', by: '' }));
  assert.equal(heard(a.q('[data-review-verdict]')), 'Checked: passed.');
  assert.equal(a.q('[data-review-verdict] .kw-avatar'), null, 'no avatar without a name');
  assert.equal(a.q('[data-review-note]'), null);
  const b = await card(rawMeta(), live({ verdict: 'sent_back', note: '<img src=x onerror=alert(1)> **bold**', by: 'StudioLead' }));
  assert.equal(b.q('[data-review-verdict] img'), null);
  assert.equal(b.q('[data-review-note]').textContent, '<img src=x onerror=alert(1)> **bold**');
});

test('the line is only on result cards, not on Delegated to / Still running cards', async () => {
  for (const kind of ['delegation_started', 'delegation_stalled']) {
    const { q } = await card(rawMeta({ kind, status: 'running' }), live({ verdict: 'passed', note: 'x', by: 'StudioLead' }));
    assert.equal(q('[data-review-verdict]'), null, kind);
  }
});

test('it wraps at 390 px: no nowrap or fixed width on the line', async () => {
  const { q } = await card(rawMeta(), live({ verdict: 'passed', note: 'x'.repeat(200), by: 'AVeryLongLeadNameWithoutAnySpacesAtAll' }));
  const line = q('[data-review-verdict]');
  assert.doesNotMatch(line.outerHTML, /whitespace-nowrap|\bw-\[\d/);
  assert.match(line.querySelector('p').className, /min-w-0/);
  assert.match(line.querySelector('p').className, /overflow-wrap:anywhere/);
});

// Rigel N1 (qa.md, Dec 20 04:07): the review lands 20-40 s after the hand-off completes. A phone that slept
// through that delegation_updated must refetch it on reconnect, or the card never shows "Checked by".
test('delegationsToRefresh: a finished hand-off still waiting for its review is refetched for 10 minutes', () => {
  const now = Date.parse('2026-12-20T04:10:00Z');
  const done = (ended, extra = {}) => ({ status: 'completed', result_message_id: 'm1', review_verdict: null, ended_at: ended, ...extra });
  const held = {
    fresh: done('2026-12-20T04:09:20Z'),
    edge: done('2026-12-20T04:00:00Z'),
    old: done('2026-12-20T03:59:59Z'),
    reviewed: done('2026-12-20T04:09:20Z', { review_verdict: 'passed' }),
    noresult: done('2026-12-20T04:09:20Z', { result_message_id: null }),
    failed: done('2026-12-20T04:09:20Z', { status: 'failed' }),
    noend: done(null),
    badend: done('not a date'),
    run: { status: 'running' },
  };
  assert.deepEqual(th.delegationsToRefresh(held, [], now), ['edge', 'fresh', 'run']);
  assert.equal(th.awaitsReview(undefined, now), false);
  assert.equal(th.REVIEW_WAIT_MS, 600000);
});
