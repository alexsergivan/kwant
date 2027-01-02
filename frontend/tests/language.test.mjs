// The language switch: English UI text becomes Italian or German as it renders; text people and
// bots wrote is left alone, and React's own nodes are only changed in place.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/i18n/translate.ts'; export { dictFor } from './src/i18n/words.ts';`);
const it = m.dictFor('it');
const de = m.dictFor('de');

test('exact strings and patterns translate, keeping the spaces around them', () => {
  assert.equal(m.translateText(' Cancel ', it), ' Annulla ');
  assert.equal(m.translateText('Edit or delete Otto', de, true), 'Otto bearbeiten oder löschen');
  assert.equal(m.translateText('10 bots · 1 account', it), '10 bot · 1 account');
  assert.equal(m.translateText('Message Alex', it, true), 'Scrivi a Alex');
  assert.equal(m.translateText('Message Alex', it), null, 'as text it may be a name a person gave a chat');
  assert.equal(m.translateText('Something no one wrote down', it), null);
});

test('the page translates now and as it changes, but never replies, code or typed text', async () => {
  const dom = new JSDOM(`<body><button title="Close">Cancel</button><div class="markdown-content"><p>Cancel</p></div><pre>Delete</pre><textarea>Send</textarea><input placeholder="Search"></body>`);
  const doc = dom.window.document;
  globalThis.MutationObserver = dom.window.MutationObserver;
  m.translatePage(doc, de);
  const btn = doc.querySelector('button');
  assert.equal(btn.textContent, 'Abbrechen');
  assert.equal(btn.getAttribute('title'), 'Schließen');
  assert.equal(doc.querySelector('.markdown-content p').textContent, 'Cancel');
  assert.equal(doc.querySelector('pre').textContent, 'Delete');
  assert.equal(doc.querySelector('textarea').value, 'Send');
  assert.equal(doc.querySelector('input').getAttribute('placeholder'), 'Suchen');
  const text = btn.firstChild;
  text.nodeValue = 'Save';
  const added = doc.createElement('span');
  added.textContent = 'Needs you';
  doc.body.append(added);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(btn.firstChild, text, 'the same node, changed in place');
  assert.equal(text.nodeValue, 'Speichern');
  assert.equal(added.textContent, 'Wartet auf dich');
});

test('every row has both translations', () => {
  const keys = Object.keys(it.exact);
  assert.deepEqual(Object.keys(de.exact), keys);
  for (const k of keys) assert.ok(it.exact[k] && de.exact[k], k);
});
