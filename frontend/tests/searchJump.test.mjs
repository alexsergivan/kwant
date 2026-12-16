// #1812: Ctrl K finds bots, teams, channels and pages, not only messages.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/searchJump';`);

test('part of a bot name or title lists that bot, name starts first', () => {
  const bots = [
    { id: '1', name: 'Writer', title: 'Supports the blog' },
    { id: '2', name: 'Support agent 2', title: 'Help desk' },
    { id: '3', name: 'Support agent 1', title: 'Help desk' },
    { id: '4', name: 'Ops', title: 'On call' },
  ];
  const got = m.rankMatches('sup', bots, (b) => [b.name, b.title]).map((b) => b.id);
  assert.deepEqual(got, ['3', '2', '1'], 'names that start with it first, then a title that has it');
  assert.deepEqual(m.rankMatches('agent', bots, (b) => [b.name, b.title]).map((b) => b.id), ['3', '2'], 'a word inside the name');
  assert.deepEqual(m.rankMatches('desk', bots, (b) => [b.name, b.title], 1).map((b) => b.id), ['3'], 'limit');
  assert.deepEqual(m.rankMatches('', bots, (b) => [b.name, b.title]), []);
  assert.equal(m.matchRank('cafe', 'Café crew'), 0, 'accents fold');
});

test('pages: the main ones and every Settings tab; Mission board only where it is on', () => {
  const pages = m.jumpPages();
  const labels = pages.map((p) => p.label);
  for (const l of ['Needs you', 'Routines', 'Pocket apps', 'Plugins & MCPs', 'Settings › Bots', 'Settings › All spaces › Appearance']) assert.ok(labels.includes(l), l);
  assert.ok(!labels.includes('Mission board'));
  assert.ok(m.jumpPages({ missionBoard: true }).some((p) => p.label === 'Mission board' && p.view.kind === 'board'));
  assert.deepEqual(m.rankMatches('rout', pages, (p) => [p.label]).map((p) => p.id), ['routines', 'settings-routines']);
});

test('recent chats: newest first, no repeats, at most five', () => {
  for (const id of ['a', 'b', 'c', 'd', 'e', 'f']) m.noteOpened('bot', id);
  m.noteOpened('bot', 'd');
  m.noteOpened('channel', 'g');
  assert.deepEqual(m.recentChats().map((r) => r.id), ['g', 'd', 'f', 'e', 'c']);
});
