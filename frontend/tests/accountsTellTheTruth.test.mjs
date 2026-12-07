// accounts-tell-the-truth (#1797, #1798; autonomy/accounts-tell-the-truth/brief.md): an API key in the environment
// makes "This machine" Ready even with no CLI installed; uninstalled CLIs wait folded under "Not set up" and never
// count as "needs you"; a key saved while its provider couldn't be reached isn't green; a gave-up reply's main
// action fixes the account (Update key), Retry second, and the Needs-you strip doesn't say it again; the setup
// card offers Send again once an account works.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.CSS ??= { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };

const m = await loadBundled(`
  export { accountStatus, systemTitle, SYSTEM_KEY_DETAIL } from './src/components/EngineAccounts';
  export { AccountPriority } from './src/components/AccountPriority';
  export { accountState } from './src/profiles';
  export { accountGroups, accountWhere } from './src/failover';
  export { accountsNeedingYou } from './src/appsAccounts';
  export { parseInterruption, retryTargets, fixAccountLabel } from './src/interruptions';
  export { stripOnlyGaveUpNotice } from './src/askHere';
  export { InterruptedNotice } from './src/components/SystemNotice';
  export { SetupNeededCard } from './src/components/SetupNeededCard';
  export { AppsAccounts, hasReplaceableKey } from './src/components/AppsAccounts';
  export { AccountList } from './src/components/EngineAccounts';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
const h = m.createElement;
const NOW = Date.parse('2026-12-07T12:00:00Z');

const profile = (over) => ({
  id: 'p', engine: 'claude', name: 'This machine', kind: 'system', enabled: true, is_default: false, priority: 0,
  home_dir: null, has_key: false, signed_in: null, account_label: null, limited_until: null, last_error: null, ...over,
});
const engine = (id, over = {}) => ({ id, name: id, kind: 'cli', status: 'ready', detail: null, version: '1', models: [], checked_at: null, enabled: true, ready: true, uses: null, ...over });
const acct = (id, over = {}) => ({ id: `account:${id}`, kind: 'account', status: 'connected', used_by: [], ...over });
const auto = [{ id: 'k1', name: 'Ann' }, { id: 'k2', name: 'Ben' }];

// Oleks's fresh install (#1797): ANTHROPIC_API_KEY in the environment, no CLI installed at all.
const fresh = () => [
  profile({ id: 'sys-claude', priority: 10, signed_in: true, account_label: 'API key' }),
  profile({ id: 'sys-codex', engine: 'codex', priority: 20, signed_in: null }),
  profile({ id: 'sys-grok', engine: 'grok', priority: 30, signed_in: false }),
];
const freshEngines = [
  engine('claude', { status: 'not_installed', ready: false }),
  engine('codex', { status: 'not_installed', ready: false }),
  engine('grok', { status: 'not_installed', ready: false }),
];
const engineOf = (p) => freshEngines.find((e) => e.id === p.engine);

// ── 3. The env key is Ready; uninstalled CLIs are "Not set up" ─────────────────────────────────

test('an API key in the environment makes This machine Ready, even with the CLI not installed', () => {
  const [claude] = fresh();
  const s = m.accountStatus(claude, freshEngines[0], NOW);
  assert.deepEqual(s, { tone: 'ok', label: 'Ready', detail: 'API key on this computer' });
  // Not "Signed in": nobody signed in, a key runs it
  assert.equal(m.systemTitle(claude, s), 'On this computer');
  assert.equal(m.accountWhere(claude), 'API key on this computer');
  // Without the key it's still the CLI's own state
  assert.equal(m.accountStatus(profile({ signed_in: null }), freshEngines[0], NOW).label, 'Not installed');
  // Off still wins
  assert.equal(m.accountStatus({ ...claude, enabled: false }, freshEngines[0], NOW).label, 'Off');
  assert.equal(m.accountStatus(claude, { ...freshEngines[0], enabled: false }, NOW).label, 'Off');
});

test('the AI accounts card in Oleks’s state: Claude used first, Codex and Grok folded under Not set up', () => {
  const groups = m.accountGroups(fresh(), engineOf, NOW);
  assert.deepEqual(groups.used.map((p) => p.id), ['sys-claude']);
  assert.deepEqual(groups.notUsed.map((x) => [x.p.id, x.reason]), [['sys-codex', 'not_installed'], ['sys-grok', 'not_installed']]);

  const html = m.renderToStaticMarkup(h(m.AccountPriority, { profiles: fresh(), engines: freshEngines, onChanged: async () => {}, now: NOW }));
  assert.ok(!html.includes('No account is ready to use yet'), html);
  assert.match(html, /data-group="first"[\s\S]*Used first[\s\S]*data-account="sys-claude"/);
  assert.ok(html.includes('API key on this computer'), html);
  // Folded (no open attribute) and outside the "Not used" group
  assert.match(html, /<details data-group="not-set-up"[^>]*>/);
  assert.doesNotMatch(html, /<details data-group="not-set-up"[^>]*\sopen=""/);
  assert.match(html, /Not set up \(<!-- -->2<!-- -->\)|Not set up \(2\)/);
  assert.ok(!html.includes('data-group="not-used"'), 'nothing is off or signed out');
  // Mira's D1/O1: it looks like it opens (a chevron) and says what's inside
  const summary = html.slice(html.indexOf('data-group="not-set-up"'), html.indexOf('</summary>', html.indexOf('data-group="not-set-up"')));
  assert.match(summary, /lucide-chevron-right[^"]*"[^>]*|group-open:rotate-90/);
  assert.match(summary, /Codex, Grok/);
  // The used order is untouched: "If it runs out" is still there
  assert.ok(html.includes('If it runs out'));
});

test('with nothing ready, Not set up opens so its Set up buttons are in reach', () => {
  const none = fresh().map((p) => ({ ...p, signed_in: null, account_label: null }));
  const html = m.renderToStaticMarkup(h(m.AccountPriority, { profiles: none, engines: freshEngines, onChanged: async () => {}, now: NOW }));
  assert.ok(html.includes('No account is ready to use yet'));
  assert.match(html, /<details data-group="not-set-up"[^>]*\sopen=""/);
});

// ── 3. The needs-you count ─────────────────────────────────────────────────────────────────────

test('needs-you ignores unused not-installed CLIs, even when every auto bot points at them', () => {
  const conns = [
    acct('sys-claude', { used_by: auto }),
    acct('sys-codex', { status: 'needs_sign_in', used_by: auto }),
    acct('sys-grok', { status: 'needs_sign_in', used_by: auto }),
  ];
  const notSetUp = ['sys-codex', 'sys-grok'];
  // Claude is used: 0
  assert.equal(m.accountsNeedingYou(conns, ['sys-claude'], [], notSetUp), 0);
  // Main's bug: the card thought nothing was used and counted every broken account (2). Still 0.
  assert.equal(m.accountsNeedingYou(conns, [], [], notSetUp), 0);
  // A bot pinned to Codex can't run anywhere else: a real ask
  assert.equal(m.accountsNeedingYou(conns, ['sys-claude'], ['sys-codex'], notSetUp), 1);
  // A signed-out account that is installed still counts when nothing is used
  assert.equal(m.accountsNeedingYou([acct('w', { status: 'needs_sign_in', used_by: auto }), ...conns.slice(1)], [], [], notSetUp), 1);
});

// ── 1. A key saved while its provider couldn't be reached ──────────────────────────────────────

test('an API key saved unchecked is neither green nor amber', () => {
  const p = profile({ id: 'k', kind: 'api_key', name: 'Work', has_key: true, signed_in: null, last_error: 'unchecked' });
  const s = m.accountState(p, NOW);
  assert.equal(s.label, 'Not checked');
  assert.equal(s.tone, 'muted');
  assert.equal(s.detail, 'Saved; the key couldn’t be checked yet');
  // Once checked, the usual Ready
  assert.equal(m.accountState({ ...p, last_error: null, signed_in: true }, NOW).label, 'Ready');
  // It still takes turns (kwant tries it), so it stays in the used order
  const groups = m.accountGroups([p], () => undefined, NOW);
  assert.deepEqual(groups.used.map((x) => x.id), ['k']);
});

// ── 4. The gave-up notice ──────────────────────────────────────────────────────────────────────

const user = (id, text) => ({ id, sender_role: 'user', sender_id: 'me', text, meta: null });
// Shaped like routes.rs's give-up with profile_turn::gave_up_account
const gaveUp = (id, fix = 'update_key') => ({
  id,
  sender_role: 'kwant',
  sender_id: 'Ann',
  text: '⚠️ [Ann] The Claude account "Work" key was rejected. Update the key in Settings › This space › Apps & accounts.',
  meta: JSON.stringify({ kind: 'turn_failed', gave_up: true, account: { profile_id: 'prof-1', name: 'Work', engine: 'claude', fix } }),
});

test('a gave-up reply names the account to fix; an older reply without it stays as it was', () => {
  const i = m.parseInterruption(gaveUp('g1'));
  assert.equal(i.kind, 'failed');
  assert.deepEqual(i.account, { profileId: 'prof-1', name: 'Work', fix: 'update_key' });
  assert.equal(m.fixAccountLabel(i.account), 'Update key');
  assert.equal(m.fixAccountLabel(m.parseInterruption(gaveUp('g2', 'sign_in')).account), 'Sign in again');
  const plain = { ...gaveUp('g3'), meta: JSON.stringify({ kind: 'turn_failed', gave_up: true }) };
  assert.equal(m.parseInterruption(plain).account, undefined);
});

test('the notice’s main action is Update key, which opens the account; Retry comes second', () => {
  const opened = [];
  const interruption = m.parseInterruption(gaveUp('g1'));
  const props = { messageId: 'g1', interruption, retry: { text: 'hi', attachments: [] }, onRetry: () => {}, onFixAccount: (id) => opened.push(id) };
  const html = m.renderToStaticMarkup(h(m.InterruptedNotice, props));
  const fix = html.indexOf('data-fix-account="update_key"');
  const retry = html.indexOf('data-retry');
  assert.ok(fix > 0 && retry > fix, `Update key first, then Retry: ${html}`);
  assert.match(html, /<span>Update key<\/span>/);
  // Retry is the quiet button now, and the notice doesn't also say "Retry sends your message again."
  assert.doesNotMatch(html, /data-retry-line/);
  // Said once: the text has no count and no "claude"
  assert.doesNotMatch(html, /claude account|All \d|\d+ claude/);
  // Clicking it opens Apps & accounts at that account
  const host = document.createElement('div');
  host.innerHTML = html;
  assert.ok(host.querySelector('[data-fix-account]'));
  props.onFixAccount(interruption.account.profileId);
  assert.deepEqual(opened, ['prof-1']);
  // Without a way to open accounts (a read-only view), the notice is the plain Retry one
  const bare = m.renderToStaticMarkup(h(m.InterruptedNotice, { ...props, onFixAccount: undefined }));
  assert.doesNotMatch(bare, /data-fix-account/);
  assert.match(bare, /data-retry-line/);
});

test('the Needs-you strip steps aside while the same gave-up notice is in the chat', () => {
  const msgs = [user('u1', 'hi'), gaveUp('g1')];
  const stopped = { kind: 'stopped', message_id: 'g1' };
  assert.equal(m.stripOnlyGaveUpNotice([stopped], msgs), true);
  // Not loaded here (another chat, older page): the strip stays
  assert.equal(m.stripOnlyGaveUpNotice([stopped], [user('u1', 'hi')]), false);
  // Another ask joins: the strip stays
  assert.equal(m.stripOnlyGaveUpNotice([stopped, { kind: 'question' }], msgs), false);
  // A plain failure without an account to fix: the strip's Retry is still the one place
  const plain = { ...gaveUp('g1'), meta: JSON.stringify({ kind: 'turn_failed', gave_up: true }) };
  assert.equal(m.stripOnlyGaveUpNotice([stopped], [user('u1', 'hi'), plain]), false);
});

// ── 4. Send again on the setup card ────────────────────────────────────────────────────────────

const setupMsg = (id) => ({
  id,
  sender_role: 'kwant',
  sender_id: 'Ann',
  text: '⚠️ [Ann] No account can run bots here yet.',
  meta: JSON.stringify({ kind: 'setup_needed', reason: 'no_account' }),
});

test('the setup card offers Send again for the message, once an account works', () => {
  const msgs = [user('u1', 'Plan my week'), setupMsg('s1')];
  const targets = m.retryTargets(msgs);
  assert.deepEqual(targets.get('s1'), { text: 'Plan my week', attachments: [] });
  const base = { meta: { reason: 'no_account' }, botName: 'Ann', spaceName: 'Home', onOpenAccounts: () => {}, retry: targets.get('s1'), onSendAgain: () => {} };
  const fixed = m.renderToStaticMarkup(h(m.SetupNeededCard, { ...base, canRun: true }));
  assert.match(fixed, /data-setup-send-again[^>]*>[\s\S]*Send again/);
  assert.ok(fixed.includes('An account works in Home now.'));
  assert.ok(!fixed.includes('Send your message again'), 'the button says it; the text doesn’t repeat it');
  // Not fixed yet: Add an account, no Send again
  const broken = m.renderToStaticMarkup(h(m.SetupNeededCard, { ...base, canRun: false }));
  assert.doesNotMatch(broken, /data-setup-send-again/);
  assert.ok(broken.includes('Add an account'));
  // An older card (the person wrote since): no target, the old sentence
  const later = m.retryTargets([...msgs, user('u2', 'thanks')]);
  assert.equal(later.get('s1'), undefined);
  const old = m.renderToStaticMarkup(h(m.SetupNeededCard, { ...base, retry: null, canRun: true }));
  assert.ok(old.includes('Send your message again to get a reply.'));
});

// ── QA finding 1: Update key lands on that account's Replace key ───────────────────────────────

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};

test('Update key opens Sign-ins and settings and focuses that account’s Replace key, not the order row', async () => {
  const work = profile({ id: 'work-key', name: 'Work', kind: 'api_key', has_key: true, signed_in: false, last_error: 'auth', priority: 10 });
  const home = profile({ id: 'home-key', name: 'Home', kind: 'api_key', has_key: true, signed_in: true, priority: 20 });
  const sys = profile({ id: 'sys-claude', priority: 30, signed_in: true });
  const claude = engine('claude', { name: 'Claude' });
  const accounts = [work, home, sys];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const props = {
    spaceName: 'Home', spaceMode: 'ask', kwants: auto, phone: false,
    data: { connections: accounts.map((a) => acct(a.id, { name: a.name, status: a.id === 'work-key' ? 'needs_sign_in' : 'connected' })), counts: {}, vault: { status: 'ok' }, catalog: [] },
    profiles: accounts, engines: [claude],
    manageAccounts: () => h(m.AccountList, { engine: claude, accounts, onChanged: async () => {} }),
    advanced: () => h('p', null, 'ADVANCED'),
    section: 'accounts', sectionSeq: 1, focusAccount: 'work-key',
  };
  try {
    root.render(h(m.AppsAccounts, props));
    await settle();
    const manage = host.querySelector('[data-manage-accounts]');
    assert.ok(manage?.open, 'Sign-ins and settings is open');
    const card = manage.querySelector('[data-profile-id="work-key"]');
    assert.ok(card, 'the account’s own card carries its profile id');
    const focused = document.activeElement;
    assert.ok(card.contains(focused), `focus is in Work’s card, not ${focused?.outerHTML?.slice(0, 120)}`);
    assert.ok(focused.hasAttribute('data-key-button'), 'on the key button itself, not the ⋯ menu');
    assert.match(focused.textContent, /Replace key/);
    // The order list's row for the account isn't where focus went
    assert.ok(!host.querySelector('[data-account-order]')?.contains(focused));
  } finally {
    root.unmount();
    host.remove();
  }
});

test('only accounts with a key of their own land on Replace key; a sign-in keeps the order row', () => {
  assert.equal(m.hasReplaceableKey({ kind: 'api_key', has_key: true }), true);
  assert.equal(m.hasReplaceableKey({ kind: 'custom_api', has_key: true }), true);
  assert.equal(m.hasReplaceableKey({ kind: 'api_key', has_key: false }), false);
  assert.equal(m.hasReplaceableKey({ kind: 'cli_home', has_key: false }), false);
  // The built-in account's key lives in Settings or the environment, not in a card
  assert.equal(m.hasReplaceableKey({ kind: 'system', has_key: true }), false);
});
