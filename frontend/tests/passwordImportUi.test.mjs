// cb7 import-browser-passwords, the card (Mira's design.md): the entry points, each stage's copy and
// buttons, and that no password from the file ever reaches the markup.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { SavedPasswordsPanel } from './src/components/SavedPasswordsPanel';
  import { PasswordImportCard } from './src/components/PasswordImportCard';
  export * from './src/passwordImport';
  const r = (C, p) => renderToStaticMarkup(React.createElement(C, p));
  const state = (p) => ({ logins: [], pending: null, loading: false, problem: null, reload() {}, ...p });
  export const panel = (s, p) => r(SavedPasswordsPanel, { sandboxId: 'k1', state: state(s), pageUrl: '', ...p });
  export const card = (initial, p) => r(PasswordImportCard, { sandboxId: 'k1', saved: [], bitwarden: false, onClose() {}, initial, ...p });
`);

const { panel, card } = m;
const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/’/g, "'").replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();
const buttons = (html) => [...html.matchAll(/<button[^>]*>([\s\S]*?)<\/button>/g)].map((x) => text(x[1]));
const login = (p) => ({ id: 'c1', origin: 'https://example.com', domain: 'example.com', username: 'alice', created_at: '2026-10-20T07:00:00Z', last_used: null, ...p });

const CSV = `name,url,username,password
example.com,https://example.com/,alice,DUMMY-PW-SAVED
github.com,https://github.com/,octo,DUMMY-PW-1
shop.test,https://shop.test/,,DUMMY-PW-2
app,android://x@com.example/,dave,DUMMY-PW-APP
github.com,https://github.com/login,octo,DUMMY-PW-TWICE
`;
const plan = m.planImport(CSV, [{ origin: 'https://example.com', username: 'alice' }]);

test('entry: an Import button after Add, and the empty list offers it with the pixel key', () => {
  const full = panel({ logins: [login()] });
  assert.ok(/aria-label="Import from a browser"/.test(full));
  assert.deepEqual(buttons(full).slice(0, 2), ['Add', 'Import']);
  const empty = panel({});
  assert.ok(text(empty).includes('Import from a browser'));
  assert.ok(/shape-rendering="crispEdges"/.test(empty), 'the kit pixel key, not a lucide icon');
  assert.equal(/Import from a browser/.test(panel({ problem: 'locked' })), false, 'hidden while the list has a problem');
});

test('open: the card replaces the search, list and footer', () => {
  const html = panel({ logins: [login()] }, { initialImport: {} });
  assert.ok(/data-password-import="pick"/.test(html));
  assert.equal(/Search saved logins/.test(html), false);
  assert.equal(/aria-label="Saved logins"/.test(html), false);
  assert.ok(/aria-label="Close import"/.test(html));
});

test('pick: says the file stays on the page, names every browser, Cancel only', () => {
  const t = text(card({}));
  assert.ok(t.includes('read on this page and never uploaded'));
  assert.ok(t.includes('Chrome, Edge, Brave, Opera, Vivaldi, Firefox and Safari'));
  assert.ok(t.includes('How do I export them?'));
  assert.deepEqual(buttons(card({})).filter((b) => b), ['Choose the export file', 'Cancel']);
  assert.ok(/accept="\.csv,text\/csv"/.test(card({})));
  assert.ok(text(card({ dragOver: true })).includes('Drop it to read it'));
});

test('pick errors: plain words, Choose another file, the how-to closed', () => {
  const unknown = card({ pickError: 'unknown-format' });
  assert.ok(/role="alert"/.test(unknown));
  assert.ok(text(unknown).includes("This isn't a browser password export."));
  assert.ok(text(unknown).includes('Headers that work'));
  assert.ok(text(unknown).includes('name,url,username,password'));
  assert.ok(buttons(unknown).includes('Choose another file'));
  assert.equal(/Reads exports from/.test(unknown), false);
  assert.ok(text(card({ pickError: 'empty' })).includes('This export has no logins in it.'));
  assert.ok(text(card({ pickError: 'too-big' })).includes("Couldn't read this file."));
});

test('preview: counts, the rows to add as site + username, skipped and can’t-use lists, never a password', () => {
  const html = card({ stage: 'preview', plan, fileName: 'Chrome Passwords.csv' });
  const t = text(html);
  assert.ok(t.includes('Chrome format, 5 rows'));
  assert.ok(/aria-label="2 to add, 2 already saved, 1 can't use"/.test(html.replace(/’/g, "'")));
  assert.ok(t.includes('github.com octo'));
  assert.ok(t.includes('shop.test No username'));
  assert.ok(t.includes('Already saved') && t.includes('Twice in this file'));
  assert.ok(t.includes('An app login, not a web address'));
  assert.deepEqual(buttons(html).slice(-2), ['Cancel', 'Import 2 logins']);
  assert.equal(/DUMMY-PW/.test(html), false, html);
});

test('preview edge cases: one login, nothing new, nothing usable, over the cap', () => {
  const one = m.planImport('name,url,username,password\na,https://a.test/,u,DUMMY-PW-A\n', []);
  assert.ok(buttons(card({ stage: 'preview', plan: one, fileName: 'a.csv' })).includes('Import 1 login'));
  const dupes = m.planImport('name,url,username,password\na,https://a.test/,u,DUMMY-PW-A\n', [{ origin: 'https://a.test', username: 'u' }]);
  assert.deepEqual(buttons(card({ stage: 'preview', plan: dupes, fileName: 'a.csv' })).slice(-1), ['Done']);
  const none = m.planImport('name,url,username,password\na,android://x@a/,u,DUMMY-PW-A\n', []);
  const noneHtml = card({ stage: 'preview', plan: none, fileName: 'a.csv' });
  assert.deepEqual(buttons(noneHtml).slice(-2), ['Choose another', 'Nothing to import']);
  assert.ok(/<details open=""/.test(noneHtml), 'the can’t-use list is open when nothing is usable');
  const rows = Array.from({ length: 2335 }, (_, i) => `s${i},https://s${i}.test/,u,DUMMY-PW-${i}`).join('\n');
  const big = card({ stage: 'preview', plan: m.planImport(`name,url,username,password\n${rows}\n`, []), fileName: 'big.csv' });
  assert.ok(text(big).includes('2,335 logins are new; 2,000 is the most per import.'));
  assert.ok(text(big).includes('the other 335'));
  assert.ok(buttons(big).includes('Import 2,000 logins'));
  assert.equal((big.match(/<li class="min-h-8/g) || []).length, 2000, 'lists only what will be sent');
});

test('importing: busy, cancel and close disabled, progress said', () => {
  const html = card({ stage: 'importing', plan, fileName: 'x.csv' });
  assert.ok(/aria-busy="true"/.test(html));
  assert.ok(text(html).includes('Adding 2 logins…'));
  assert.ok(/<button[^>]*disabled=""[^>]*aria-label="Close import"|aria-label="Close import"[^>]*disabled=""/.test(html));
});

test('server error and a locked Bitwarden keep the preview', () => {
  const err = card({ stage: 'preview', plan, fileName: 'x.csv', sendError: { kind: 'error', message: 'The server didn’t answer.' } });
  assert.ok(text(err).includes("Couldn't import. Nothing was added. The server didn't answer. The list is kept here"));
  assert.deepEqual(buttons(err).slice(-2), ['Cancel', 'Try again']);
  const maybe = card({ stage: 'preview', plan, fileName: 'x.csv', sendError: { kind: 'error', message: 'The server didn’t answer.', maybeAdded: true } });
  assert.ok(text(maybe).includes("Couldn't finish the import. The server didn't answer. Some logins may have been added."));
  assert.equal(text(maybe).includes('Nothing was added'), false, 'never claims nothing was added when a call broke mid-way');
  const locked = card({ stage: 'preview', plan, fileName: 'x.csv', sendError: { kind: 'locked', message: '' } }, { onUnlock() {} });
  assert.ok(text(locked).includes('Bitwarden is locked.'));
  assert.deepEqual(buttons(locked).slice(-2), ['Cancel', 'Unlock Bitwarden']);
});

test('result: added, delete-the-file warning, skipped and left out, failed rows; nothing added says so', () => {
  const outcome = { added: 2, skipped_duplicates: 1, failed: [{ origin: 'https://x.test', username: 'u', why: 'Bitwarden refused it' }], error: null, notSent: 0 };
  const html = card({ stage: 'result', plan, fileName: 'Chrome Passwords.csv', outcome });
  const t = text(html);
  assert.ok(t.includes('2 logins added'));
  assert.ok(t.includes('to this server, ready for the bots'));
  assert.ok(t.includes('Now delete Chrome Passwords.csv from your computer,'));
  assert.ok(t.includes('3 skipped, already saved'));
  assert.ok(t.includes("1 left out, they can't be used"));
  assert.ok(t.includes("1 didn't save") && t.includes("Bitwarden didn't accept it. Add it by hand."));
  assert.ok(/data-import-result="true" class="[^"]*kws-strip/.test(html), 'the result fades in');
  assert.deepEqual(buttons(html).slice(-1), ['Done']);
  assert.ok(text(card({ stage: 'result', plan, fileName: 'x', outcome }, { bitwarden: true })).includes('to your Bitwarden'));
  const none = card({ stage: 'result', plan, fileName: 'x', outcome: { ...outcome, added: 0 } });
  assert.ok(text(none).includes('Nothing was added'));
  assert.equal(/DUMMY-PW/.test(html + none), false);
  const stopped = card({ stage: 'result', plan, fileName: 'x', outcome: { ...outcome, error: 'x', cause: new Error('Failed to fetch'), notSent: 100 } });
  assert.ok(text(stopped).includes("The import stopped before the end. The server didn't answer. Import the same file again"));
});

test('error sentences: the server’s own, else “The server didn’t answer.”, never the list’s load text or a raw fetch error', async () => {
  const s = await loadBundled(`
    export { sendErrorText, whyText } from './src/components/PasswordImportCard';
    export { PasswordsError, PROBLEM_TEXT } from './src/savedPasswords';
  `);
  const E = (problem, status, msg) => new s.PasswordsError(problem, status, msg);
  assert.equal(s.sendErrorText(E('error', 500, s.PROBLEM_TEXT.error)), 'The server didn’t answer.');
  assert.equal(s.sendErrorText(new TypeError('Failed to fetch')), 'The server didn’t answer.');
  assert.equal(s.sendErrorText(E('error', 413, 'at most 2,000 logins at a time')), 'At most 2,000 logins at a time.');
  assert.equal(s.sendErrorText(E('error', 409, 'Use Bitwarden first.')), 'Use Bitwarden first.');
  assert.equal(s.whyText('no password'), 'No password');
  assert.equal(s.whyText('not an http(s) address'), 'No web address');
  assert.equal(s.whyText('the password vault is locked'), 'Bitwarden is locked. Unlock it and import again.');
  assert.equal(s.whyText('couldn’t be saved'), 'Couldn’t save it. Import again, or add it by hand.');
  assert.equal(s.whyText('something new'), 'Something new.');
});
