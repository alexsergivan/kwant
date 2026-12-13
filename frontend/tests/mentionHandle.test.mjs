import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import ts from 'typescript';

// display-name-spaces: the same vectors as the server's mention_handle (src/router/tags.rs).
const source = await readFile(new URL('../src/mentionHandle.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } });
const { mentionHandle, legacyHandle, isMentionable, MAX_HANDLE_CHARS } = await import(`data:text/javascript;base64,${Buffer.from(outputText).toString('base64')}`);

// names-and-handles (#1806): one table for both copies of the rule (src/router/tags.rs reads it too).
const table = JSON.parse(await readFile(new URL('../../tests/fixtures/mention_handles.json', import.meta.url), 'utf8'));

test('handles follow the shared table', () => {
  assert.ok(table.cases.length >= 20);
  for (const { name, handle, legacy } of table.cases) {
    assert.equal(mentionHandle(name), handle, JSON.stringify(name));
    assert.equal(legacyHandle(name), legacy ?? handle, JSON.stringify(name));
    if (/[A-Za-z0-9]/.test(name)) {
      assert.ok(isMentionable(handle) && handle.length <= MAX_HANDLE_CHARS, `${JSON.stringify(name)} -> ${handle}`);
    }
  }
});

test('an emoji-and-symbols name gets an ASCII handle; a name with no ASCII letter is not mentionable', () => {
  assert.equal(mentionHandle('Customer Success & Ops 🚀'), 'CustomerSuccessOps');
  assert.equal(isMentionable(mentionHandle('Помощник')), false);
  assert.equal(mentionHandle('a'.repeat(40)).length, MAX_HANDLE_CHARS);
});

test('the picker inserts the handle and the new-bot form shows it', async () => {
  const chat = await readFile(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(chat, /const mentionText = `@\$\{item\.handle \?\? item\.name\} `;/);
  assert.match(chat, /handle: mentionHandle\(k\.name\)/);
  const popover = await readFile(new URL('../src/components/MentionPopover.tsx', import.meta.url), 'utf8');
  assert.match(popover, /@\{item\.handle \?\? item\.name\}/);
  const modal = await readFile(new URL('../src/components/NewAgentModal.tsx', import.meta.url), 'utf8');
  assert.match(modal, /`Teammates @mention it as @\$\{handle\}\.`/);
  assert.match(modal, /const handle = mentionHandle\(name\);/);
  assert.doesNotMatch(modal, /cannot contain spaces/);
  // "Wrong bot?" asks the other bot by its handle, and the bot chat's label shows the handle
  const app = await readFile(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /handleSendMessage\(`@\$\{handle\} \$\{question\.text\}`\)/);
  assert.match(app, /`@\$\{mentionHandle\(currentKwant\.name\)\}`/);
});
