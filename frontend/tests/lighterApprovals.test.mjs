// Oleks (2026-12-05): "kwant promises that risky steps wait for your OK - we should make it not very strict,
// because this can be annoying." Plan: autonomy/lighter-approvals/plan.md. Pixel's parts 1 and 4: the setting
// says plainly what still asks, and a space that still asks before every step offers "Ask only when risky" once.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const mem = () => {
  const m = new Map();
  return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), removeItem: (k) => m.delete(k) };
};
globalThis.localStorage ??= mem();
globalThis.window ??= new EventTarget();

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { SpaceApprovalsSetting } from './src/components/ApprovalsSetting';
  import { ApprovalsTip } from './src/components/ApprovalsTip';
  export * from './src/approvalMode';
  export * from './src/approvalsTip';
  const r = (C, p) => renderToStaticMarkup(React.createElement(C, p));
  export const spaceSetting = (p) => r(SpaceApprovalsSetting, { spaceId: 'spc_1', spaceName: 'Work', value: 'smart', onChanged: () => {}, ...p });
  export const tip = (p) => r(ApprovalsTip, { spaceName: 'Work', allows: 3, onAccept: () => {}, onDismiss: () => {}, ...p });
`);

const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/’/g, "'").replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();

// ---- Part 1: the setting -------------------------------------------------------------------------

test('"Ask only when risky" says reading and everyday work run on their own, not "goes online asks"', () => {
  const smart = m.SPACE_OPTIONS.find((o) => o.value === 'smart');
  assert.match(smart.hint, /^Reading, looking things up online and everyday work in the space run on their own\./);
  assert.doesNotMatch(smart.hint, /goes online|installs something new/, 'going online to read and installing into the project no longer ask');
});

test('the setting lists what still asks under "Ask only when risky", in the plan’s order', () => {
  const smart = m.SPACE_OPTIONS.find((o) => o.value === 'smart');
  assert.deepEqual(smart.stillAsks, [
    'Sending or posting to people',
    'Publishing',
    'Pushing code',
    'Payments',
    'Signing in',
    'Changes outside the space',
    'System installs',
    'Secret files',
  ]);
  const t = text(m.spaceSetting({}));
  assert.match(t, /Still asks you: Sending or posting to people Publishing Pushing code Payments Signing in Changes outside the space System installs Secret files/);
  const html = m.spaceSetting({});
  assert.equal((html.match(/data-still-asks=""/g) || []).length, 1, 'one list, on the smart option only');
  assert.match(html, /role="list" aria-label="Still asks you"/, 'a list for screen readers (spans: it sits inside the option label)');
  assert.equal((html.match(/role="listitem"/g) || []).length, 8);
  assert.doesNotMatch(html, /role="listitem"[^>]*border/, 'plain tags, not buttons (Mira, Dec 5)');
});

test('Ask and Don’t ask keep no "still asks" list', () => {
  for (const v of ['ask', 'off']) assert.equal(m.SPACE_OPTIONS.find((o) => o.value === v).stillAsks, undefined);
});

// ---- Part 4: the one-time tip -------------------------------------------------------------------

const noon = Date.parse('2026-12-05T12:00:00');
const askOld = { id: 'spc_old', approvals: 'ask', approvals_chosen: false };

test('the tip is due after the 3rd allow in one day, only in a space that asks with no choice made', () => {
  const s = mem();
  assert.equal(m.recordAllow('spc_old', noon, s), 1);
  assert.equal(m.tipDue(askOld, noon, s), false);
  m.recordAllow('spc_old', noon + 1000, s);
  assert.equal(m.tipDue(askOld, noon, s), false, 'two is not enough');
  assert.equal(m.recordAllow('spc_old', noon + 2000, s), 3);
  assert.equal(m.tipDue(askOld, noon, s), true);
  // A space the person set to Ask on purpose, a smart one, or an older server that doesn't say: never.
  for (const other of [
    { ...askOld, approvals_chosen: true },
    { ...askOld, approvals: 'smart' },
    { ...askOld, approvals: 'off' },
    { id: 'spc_old', approvals: 'ask' },
  ]) assert.equal(m.tipDue(other, noon, s), false, JSON.stringify(other));
});

test('allows count per local day and per space', () => {
  const s = mem();
  m.recordAllow('spc_old', noon, s);
  m.recordAllow('spc_old', noon, s);
  m.recordAllow('spc_other', noon, s);
  assert.equal(m.tipDue(askOld, noon, s), false, 'another space’s allow doesn’t count here');
  const tomorrow = noon + 24 * 3600 * 1000;
  assert.equal(m.recordAllow('spc_old', tomorrow, s), 1, 'a new day starts again');
  assert.equal(m.tipDue(askOld, tomorrow, s), false);
});

test('Not now or a switch closes the tip for good in that space', () => {
  const s = mem();
  for (let i = 0; i < 3; i++) m.recordAllow('spc_old', noon, s);
  assert.equal(m.tipDue(askOld, noon, s), true);
  m.closeTip('spc_old', s);
  assert.equal(m.tipDue(askOld, noon, s), false);
  for (let i = 0; i < 5; i++) m.recordAllow('spc_old', noon + 86400000 * 2, s);
  assert.equal(m.tipDue(askOld, noon + 86400000 * 2, s), false, 'one time only');
});

test('a broken or missing store never throws and never shows the tip', () => {
  const broken = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); } };
  assert.equal(m.recordAllow('spc_old', noon, broken), 0);
  assert.equal(m.tipDue(askOld, noon, broken), false);
  const junk = mem();
  junk.setItem(m.TIP_KEY, '{nope');
  assert.equal(m.recordAllow('spc_old', noon, junk), 1);
});

test('the tip names the space, the count and what still asks, with the switch and Not now', () => {
  const html = m.tip({});
  const t = text(html);
  assert.match(html, /^<aside[^>]*aria-labelledby="/, 'an offer, not news: never announced on load');
  assert.match(t, /You allowed 3 steps in Work today/);
  assert.match(t, /Sending, publishing, pushing code, payments and signing in still ask you\./);
  assert.match(html, /data-approvals-tip-accept=""[^>]*>[^]*Ask only when risky/);
  assert.match(html, /data-approvals-tip-dismiss=""[^>]*>[^]*Not now/);
  assert.doesNotMatch(html, /#[0-9a-f]{6}/i, 'no hard-coded colours');
});

test('the tip shows saving and a refusal in words', () => {
  assert.match(m.tip({ busy: true }), /disabled=""[^>]*data-approvals-tip-accept/);
  const t = text(m.tip({ error: 'Move saved passwords to Bitwarden first.' }));
  assert.match(t, /Move saved passwords to Bitwarden first\./);
});
