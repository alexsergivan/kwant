// The choice before a Telegram token, a calendar link or a contacts file is kept on this server: the card GitHub and
// Jira have, or the second net when the server asks only at the save. What was typed stays in every case. A made-up
// server and fake tokens only.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.window.matchMedia = g.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });

const BOT = { username: 'shop_helper_bot', name: 'Shop helper' };
const LOCAL = { store: 'local', locked: false, local_count: 0, bitwarden: null, approvals_off: true, exposed: false, risk_accepted: false };
const VAULT = { server_url: 'https://vault.bitwarden.com', email: 'demo@example.com', login: 'password', unlocked: true };
const OPEN_VAULT = { ...LOCAL, store: 'bitwarden', bitwarden: VAULT };
const LOCKED_VAULT = { ...LOCAL, store: 'bitwarden', locked: true, bitwarden: { ...VAULT, unlocked: false } };
const LIFE = { on: true, quiet_max: 3, quiet_from: '22:00', quiet_to: '07:00', geo_on: true, prep_bot: null, kinds: {}, my_birthday: null, hosted: false, forward_address: null };
const ASKS = { error: 'this server’s built-in password store only takes passwords while every space and bot asks first', needs_bitwarden: true, can_accept: true };

let server;
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
/** What a save answers: 409 while this server's store isn't settled, 423 while Bitwarden is locked, else null. */
const refusal = (body, locked) => {
  const s = server.store;
  if (body.accept_risk) s.risk_accepted = true;
  if (s.store === 'local' && s.approvals_off && !s.risk_accepted) return json(ASKS, 409);
  return s.locked ? json(locked, 423) : null;
};
g.fetch = g.window.fetch = async (url, init = {}) => {
  const path = String(url).split('?')[0];
  const method = init.method ?? 'GET';
  const body = init.body ? JSON.parse(init.body) : undefined;
  server.calls.push([method, path, body]);
  if (path === '/api/passwords/store') {
    server.reads++;
    if (server.storeFails) return json({ error: 'busy' }, 500);
    return json(server.reads === 1 && server.firstRead ? server.firstRead : server.store);
  }
  if (path === '/api/passwords/bitwarden/unlock') return json((server.store = structuredClone(OPEN_VAULT)));
  if (path === '/api/spaces') return json([{ id: 'spc_default', name: 'Work', approvals: 'smart' }]);
  if (path === '/api/spaces/spc_default/approvals') return (server.store.approvals_off = false), json({ approvals: body.approvals });
  if (path === '/api/connections/telegram/token')
    return refusal(body, { error: { code: 'vault_locked', message: 'Unlock your saved passwords first, then try again.' } }) ?? server.after ?? json({ state: 'token_saved', bot: BOT, status: 'listening' });
  if (path === '/api/connections/telegram/pair') return json({ link: 'https://t.me/shop_helper_bot?start=FAKE', expires_at: new Date(Date.now() + 600_000).toISOString(), qr_svg: '' });
  if (/^\/api\/spaces\/[^/]+\/life$/.test(path)) return json(LIFE);
  if (path === '/api/life/sources' && method === 'GET') return json({ sources: [] });
  if (path === '/api/life/sources')
    return refusal(body, { error: 'Unlock your saved passwords first.', code: 'vault_locked' }) ?? json({ id: `src_${body.kind}`, kind: body.kind, label: body.name ?? 'Family calendar', enabled: true, last_sync_at: null, last_status: 'ok', last_error: null });
  return json([]);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SetupSheet } from './src/components/TelegramCard';
  export { telegramApi, parseStatus } from './src/telegram';
  export { LifeSettings } from './src/components/life/LifeSettings';
  export { lifeStore } from './src/life/lifeStore';
`);
const h = m.React.createElement;
const settle = async (n = 25) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const $ = (sel) => document.querySelector(sel);
const button = (text, from = document) => [...from.querySelectorAll('button')].find((b) => b.textContent.trim() === text);
const click = async (el) => {
  assert.ok(el, 'something to press');
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true, cancelable: true }));
  await settle();
};
const type = async (el, value) => {
  assert.ok(el, 'a field to type in');
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(el, value);
  el.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
};
/** Waits for something a short timer brings (the focus on the card). */
const until = async (f) => {
  for (let i = 0; i < 100 && !f(); i++) await new Promise((r) => setTimeout(r, 10));
  return f();
};
let root = null;
const unmount = () => (root?.unmount(), (root = null));
const mount = async (t, el, over = {}) => {
  unmount();
  server = { store: structuredClone(LOCAL), calls: [], reads: 0, ...over };
  document.body.innerHTML = '';
  const host = document.createElement('div');
  document.body.appendChild(host);
  root = m.createRoot(host);
  t.after(unmount);
  root.render(el);
  await settle();
};
const TOKEN = '123456:FAKE-token-for-tests-only';
const sheet = (t, over, status = { state: 'off' }) => mount(t, h(m.SetupSheet, { status: m.parseStatus(status), api: m.telegramApi, start: 'token', onStatus() {}, onClose() {} }), over);
const life = (t, over) => (m.lifeStore._reset(), mount(t, h(m.LifeSettings, { spaceId: 'spc_1', phone: false, onOpenExport() {} }), over));
const sent = (path) => server.calls.filter(([meth, p]) => p === path && meth !== 'GET').map(([, , b]) => b);
const tokens = () => sent('/api/connections/telegram/token');
const sources = () => sent('/api/life/sources');
const field = () => $('[data-tg-token]');
const paste = async (value = TOKEN) => {
  await type(field(), value);
  await click($('[data-tg-check]'));
};
const signIn = async (form) => {
  assert.ok(form, 'the Bitwarden form');
  if (form.querySelector('input[type="email"]')) await type(form.querySelector('input[type="email"]'), 'demo@example.com');
  [...form.querySelectorAll('input[type="password"]')].pop().value = 'demo-not-a-password';
  await click([...form.querySelectorAll('button')].find((b) => /^(Connect|Unlock)$/.test(b.textContent.trim())));
};

// ------------------------------------------------------------------ Telegram: the card first

test('Telegram: the card comes before the token field, with its own reason, three ways on and the focus on the first', async (t) => {
  await sheet(t);
  const card = $('[data-save-first="store"]');
  assert.ok(card, 'the card');
  assert.equal(field(), null, 'no token field yet');
  assert.deepEqual([...card.querySelectorAll('button')].map((b) => b.textContent.trim()), ['Save it on this server', 'Use Bitwarden', 'Make every bot ask first']);
  const why = card.querySelector('[data-save-first-why]').textContent;
  assert.match(why, /Telegram/);
  assert.doesNotMatch(why, /repos/, 'not GitHub’s reason');
  assert.ok($('[data-tg-privacy]'), 'the privacy note stays');
  assert.equal($('[data-tg-check]').disabled, true);
  assert.ok(await until(() => document.activeElement === card.querySelector('[data-save-first-save]')), 'the first way on has the focus');
});

test('Telegram: Save it on this server opens the field, and the save says so', async (t) => {
  await sheet(t);
  await click($('[data-save-first-save]'));
  assert.equal($('[data-save-first]'), null);
  assert.equal(document.activeElement, field(), 'the token field has the focus');
  assert.deepEqual(tokens(), [], 'nothing is sent before the token');
  await paste();
  assert.deepEqual(tokens(), [{ token: TOKEN, accept_risk: true }]);
  assert.equal($('[data-tg-sheet]').dataset.tgSheet, 'pair');
});

test('Telegram: Make every bot ask first switches them, then the save needs no yes', async (t) => {
  await sheet(t);
  await click($('[data-save-first-ask]'));
  assert.ok(field());
  assert.match($('[data-save-ready]').textContent, /now asks/);
  await paste();
  assert.deepEqual(tokens(), [{ token: TOKEN }]);
});

test('Telegram: Use Bitwarden connects it in place, then the save needs no yes', async (t) => {
  await sheet(t);
  await click($('[data-save-first-bitwarden]'));
  await signIn($('[data-bitwarden-form="connect"]'));
  assert.match($('[data-save-ready]').textContent, /Bitwarden is connected/);
  await paste();
  assert.deepEqual(tokens(), [{ token: TOKEN }]);
});

test('Telegram: a locked Bitwarden offers Unlock only, then the field', async (t) => {
  await sheet(t, { store: structuredClone(LOCKED_VAULT) });
  const card = $('[data-save-first="locked"]');
  assert.ok(card);
  assert.deepEqual([...card.querySelectorAll('button')].map((b) => b.textContent.trim()), ['Unlock Bitwarden']);
  assert.ok(await until(() => document.activeElement === card.querySelector('button')), 'the focus waits for the button');
  await click(card.querySelector('button'));
  await signIn($('[data-bitwarden-form="unlock"]'));
  await paste();
  assert.deepEqual(tokens(), [{ token: TOKEN }]);
});

test('Telegram: a rejected token is replaced by the same rule', async (t) => {
  await sheet(t, {}, { state: 'rejected', bot: BOT, error: 'token_rejected' });
  assert.ok($('[data-save-first="store"]'));
  assert.equal(field(), null);
});

test('Telegram: approvals changed in another window open the field when the person comes back', async (t) => {
  await sheet(t);
  assert.ok($('[data-save-first]'));
  server.store.approvals_off = false;
  window.dispatchEvent(new window.Event('focus'));
  await settle();
  assert.equal($('[data-save-first]'), null);
  assert.ok(field());
});

test('Telegram: no card after an earlier yes, with bots that ask, with Bitwarden open, or when the store can’t be read', async (t) => {
  const cases = { 'an earlier yes': { store: { ...LOCAL, risk_accepted: true } }, 'every bot asks': { store: { ...LOCAL, approvals_off: false } }, 'Bitwarden open': { store: structuredClone(OPEN_VAULT) }, 'no answer': { store: { ...LOCAL, risk_accepted: true }, storeFails: true } };
  for (const [name, over] of Object.entries(cases)) {
    for (const status of [{ state: 'off' }, { state: 'rejected', bot: BOT, error: 'token_rejected' }]) {
      await sheet(t, over, status);
      assert.equal($('[data-save-first]'), null, name);
      assert.equal(document.activeElement, field(), `${name}: the field has the focus`);
      await paste();
      assert.deepEqual(tokens(), [{ token: TOKEN }], name);
    }
  }
});

// ------------------------------------------------------------------ Telegram: the second net

test('Telegram: a 409 after the field was filled keeps the token and asks under it; the yes sends the same save again', async (t) => {
  await sheet(t, { firstRead: { ...LOCAL, approvals_off: false } });
  await paste();
  const card = $('[data-needs-bitwarden]');
  assert.ok(card, 'the choice, not an error line');
  assert.equal($('[data-tg-error]'), null);
  assert.equal(field().value, TOKEN);
  assert.ok(await until(() => document.activeElement === button('Save it on this server', card)), 'the first way on has the focus');
  assert.match(card.textContent, /Your token stays in this form/);
  assert.doesNotMatch(card.textContent, /built-in password store|409/, 'our words, not the raw answer');
  await click(button('Save it on this server', card));
  assert.deepEqual(tokens(), [{ token: TOKEN }, { token: TOKEN, accept_risk: true }]);
  assert.equal($('[data-tg-sheet]').dataset.tgSheet, 'pair');
});

test('Telegram: when approvals change again before the save, the choice doesn’t stand under “now asks”', async (t) => {
  await sheet(t);
  await click($('[data-save-first-ask]'));
  assert.ok($('[data-save-ready]'));
  server.store.approvals_off = true;
  await paste();
  assert.ok($('[data-needs-bitwarden]'));
  assert.equal($('[data-save-ready]'), null);
  assert.equal(field().value, TOKEN);
});

test('Telegram: Not now closes the choice and keeps the token', async (t) => {
  await sheet(t, { firstRead: { ...LOCAL, approvals_off: false } });
  await paste();
  await click(button('Not now'));
  assert.equal($('[data-needs-bitwarden]'), null);
  assert.equal(field().value, TOKEN);
  assert.equal(document.activeElement, field());
  assert.equal(tokens().length, 1);
});

test('Telegram: when Telegram refuses the token after the yes or the unlock, the token field gets the focus back', async (t) => {
  const refused = () => json({ error: { code: 'token_rejected', message: 'Telegram didn’t accept this token.' } }, 400);
  const back = () => {
    assert.equal(tokens().length, 2, 'sent again');
    assert.equal($('[data-needs-bitwarden]'), null, 'the card is gone');
    assert.ok($('[data-tg-error]'), 'the reason');
    assert.ok(document.activeElement === field(), 'the token field has the focus');
  };
  await sheet(t, { firstRead: { ...LOCAL, approvals_off: false }, after: refused() });
  await paste();
  $('[data-needs-bitwarden-save]').focus();
  await click($('[data-needs-bitwarden-save]'));
  back();

  await sheet(t, { store: structuredClone(LOCKED_VAULT), firstRead: OPEN_VAULT, after: refused() });
  await paste();
  await click(button('Unlock Bitwarden', $('[data-needs-bitwarden]')));
  const unlock = $('[data-bitwarden-form="unlock"]');
  unlock.querySelector('input[type="password"]').focus();
  await signIn(unlock);
  back();
});

test('Telegram: Bitwarden locked at the save offers Unlock, keeps the token and saves it after', async (t) => {
  await sheet(t, { store: structuredClone(LOCKED_VAULT), firstRead: OPEN_VAULT });
  await paste();
  const card = $('[data-needs-bitwarden]');
  assert.ok(card);
  assert.equal(button('Save it on this server', card), undefined);
  assert.equal(field().value, TOKEN);
  await click(button('Unlock Bitwarden', card));
  await signIn($('[data-bitwarden-form="unlock"]'));
  assert.deepEqual(tokens(), [{ token: TOKEN }, { token: TOKEN }]);
  assert.equal($('[data-tg-sheet]').dataset.tgSheet, 'pair');
});

// ------------------------------------------------------------------ Life

const LINK = 'https://calendar.example.com/private-abc/basic.ics';
const calendar = () => $('[data-life-row="calendar"]');
const addLink = async () => {
  await type(calendar().querySelector('input'), LINK);
  await click(button('Add calendar'));
};

test('Life: a calendar link is asked about under its field, stays there, and the yes sends the same link again', async (t) => {
  await life(t);
  assert.equal($('[data-needs-bitwarden]'), null, 'nothing up front');
  await addLink();
  const card = calendar().querySelector('[data-needs-bitwarden]');
  assert.ok(card);
  assert.ok(await until(() => document.activeElement === button('Save it on this server', card)), 'the first way on has the focus');
  assert.equal(calendar().querySelector('input').value, LINK);
  assert.match(card.textContent, /calendar/);
  assert.match(card.textContent, /Your link stays in this form/);
  assert.doesNotMatch(calendar().textContent, /built-in password store|locked away/, 'the line under the field doesn’t contradict the card');
  await click(button('Save it on this server', card));
  assert.deepEqual(sources(), [{ kind: 'ics', url: LINK }, { kind: 'ics', url: LINK, accept_risk: true }]);
  assert.match(calendar().textContent, /Connected/);
});

test('Life: Not now keeps the link; a locked Bitwarden offers Unlock and saves the link after', async (t) => {
  await life(t);
  await addLink();
  await click(button('Not now'));
  assert.equal($('[data-needs-bitwarden]'), null);
  assert.equal(calendar().querySelector('input').value, LINK);
  assert.equal(document.activeElement, calendar().querySelector('input'));
  server.store = structuredClone(LOCKED_VAULT);
  await click(button('Add calendar'));
  assert.equal(button('Save it on this server'), undefined);
  await click(button('Unlock Bitwarden'));
  await signIn($('[data-bitwarden-form="unlock"]'));
  assert.equal(sources().length, 3);
  assert.ok(sources().every((b) => !('accept_risk' in b)));
  assert.match(calendar().textContent, /Connected/);
});

test('Life: a contacts file asks nothing up front; if the server asks, the file waits and the yes sends it again', async (t) => {
  await life(t);
  const vcf = 'BEGIN:VCARD\nVERSION:3.0\nFN:Anna\nBDAY:--1223\nEND:VCARD';
  const input = $('[data-vcard-input]');
  Object.defineProperty(input, 'files', { value: [{ name: 'contacts.vcf', size: vcf.length, text: async () => vcf }], configurable: true });
  input.dispatchEvent(new window.Event('change', { bubbles: true }));
  await settle();
  const card = $('[data-life-contacts-ask] [data-needs-bitwarden]');
  assert.ok(card);
  assert.doesNotMatch(card.textContent, /built-in password store/);
  assert.ok(await until(() => document.activeElement === button('Save it on this server', card)), 'the first way on has the focus');
  await click(button('Save it on this server', card));
  const body = { kind: 'vcard', text: vcf, name: 'contacts.vcf' };
  assert.deepEqual(sources(), [body, { ...body, accept_risk: true }]);
  assert.match($('[data-life-row="contacts"]').textContent, /contacts\.vcf · birthdays only/);
});

test('Life: no choice after an earlier yes', async (t) => {
  await life(t, { store: { ...LOCAL, risk_accepted: true } });
  await addLink();
  assert.equal($('[data-needs-bitwarden]'), null);
  assert.deepEqual(sources(), [{ kind: 'ics', url: LINK }]);
});
