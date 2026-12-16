// sidebar-and-channels-tidy (UX polish #1818: #1801, #1804 on main, #1805), built to Mira's D2.
// Every test here fails on main (10aa389a9): the helpers are new, and the source checks pin the new layout.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import ts from 'typescript';

const load = async (path) => {
  const source = await readFile(new URL(path, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } });
  return import(`data:text/javascript;base64,${Buffer.from(outputText).toString('base64')}`);
};
const src = (p) => readFile(new URL(`../src/${p}`, import.meta.url), 'utf8');

const c = await load('../src/channels.ts');

const bots = [
  { id: 'wren', name: 'Wren', title: 'Lead' },
  { id: 'pike', name: 'Pike', title: 'Backtester' },
  { id: 'moss', name: 'Moss', title: 'Researcher' },
  { id: 'pip', name: 'Pip', title: 'Guide' },
];
const kitchen = { id: 't1', name: 'Kitchen', lead_kwant_id: 'pike', member_kwants: '["pike","moss"]' };
const ids = bots.map((b) => b.id);

test('#1805: the picker starts with the space lead only, never every bot', () => {
  assert.deepEqual(c.pickerDefault(bots, 'wren'), ['wren']);
  assert.deepEqual(c.pickerDefault(bots, 'gone'), ['wren'], 'a lead that is not a bot falls back to the first bot');
  assert.deepEqual(c.pickerDefault(bots, null), ['wren']);
  assert.deepEqual(c.pickerDefault([], 'wren'), []);
});

test('#1805: search finds a bot by name, title or team, with or without @', () => {
  const names = (q) => c.searchBots(bots, [kitchen], q).map((b) => b.name);
  assert.deepEqual(names(''), ['Wren', 'Pike', 'Moss', 'Pip']);
  assert.deepEqual(names('@pi'), ['Pike', 'Pip']);
  assert.deepEqual(names('research'), ['Moss']);
  assert.deepEqual(names('KITCH'), ['Pike', 'Moss']);
  assert.deepEqual(names('nobody'), []);
});

test('#1805: a team chip adds or removes the whole team and counts a part pick as "N of M"', () => {
  assert.deepEqual(c.teamChip(kitchen, ['wren'], ids), { pressed: false, count: '2' });
  assert.deepEqual(c.teamChip(kitchen, ['wren', 'moss'], ids), { pressed: false, count: '1 of 2' });
  assert.deepEqual(c.teamChip(kitchen, ['pike', 'moss'], ids), { pressed: true, count: '2' });
  assert.deepEqual(c.toggleTeam(['wren', 'moss'], kitchen, ids), ['wren', 'moss', 'pike']);
  assert.deepEqual(c.toggleTeam(['wren', 'moss', 'pike'], kitchen, ids), ['wren']);
});

test('#1805: the picked line, the header subtitle and the home hint', () => {
  assert.equal(c.pickedLine(1, 4), '1 of 4 picked');
  assert.equal(c.channelSubtitle(2), 'Channel · 2 bots');
  assert.equal(c.channelSubtitle(1), 'Channel · 1 bot');
  assert.equal(c.channelHomeHint(2), 'kwant picks who answers. Type @ and a name to ask one bot.');
  assert.match(c.channelHomeHint(1, 'Wren'), /^Wren answers every message here\. Add a bot and kwant picks who answers\.$/);
  assert.deepEqual(c.channelStarters('Wren'), ['@Wren what should we tackle first?', 'What can each of you help me with?']);
  assert.deepEqual(c.channelStarters(null), ['What should we tackle first?', 'What can each of you help me with?']);
  assert.deepEqual(c.channelStarters(null, 1), ['What should we tackle first?', 'What can you help me with?'], 'one bot is "you", not "each of you"');
});

test('#1868 design check: the edit picker lists the channel’s bots first, lead first, then sidebar order', () => {
  const list = [{ id: 'a' }, { id: 'b' }, { id: 'c' }, { id: 'fern' }, { id: 'e' }];
  assert.deepEqual(c.pickerOrder(list, ['fern'], 'fern'), ['fern', 'a', 'b', 'c', 'e']);
  assert.deepEqual(c.pickerOrder(list, ['fern', 'e', 'b'], 'fern'), ['fern', 'b', 'e', 'a', 'c']);
  assert.deepEqual(c.pickerOrder(list, ['gone'], null), ['a', 'b', 'c', 'fern', 'e'], 'unknown ids are skipped');
});

test('#1805: the modal is the D2 picker: search, team chips, checkbox rows, one error place', async () => {
  const m = await src('components/NewChannelModal.tsx');
  assert.doesNotMatch(m, /Every bot to start with/, 'no pre-check of every bot');
  assert.match(m, /pickerDefault\(kwants, spaceLeadId\)/);
  assert.match(m, /data-bot-search/);
  assert.match(m, /aria-label="Search bots"/);
  assert.match(m, /data-team-chip/);
  assert.match(m, /aria-pressed=\{chip\.pressed\}/);
  assert.match(m, /role="checkbox"/);
  assert.match(m, /aria-checked=/);
  assert.match(m, /<ModernAvatar/, 'a bot row shows its avatar');
  assert.match(m, /data-no-bot/);
  assert.match(m, /aria-live="polite"/);
  // An error is said once, above the buttons; the button never goes disabled, so focus is not lost.
  assert.equal((m.match(/role="alert"/g) ?? []).length, 1);
  assert.match(m, /The channel wasn’t created/);
  assert.match(m, /aria-disabled=/);
  assert.match(m, /Bots in #/, 'the same picker edits a channel’s bots');
});

test('#1805: a channel opens on its own home, and the header says "Channel · N bots"', async () => {
  const home = await src('components/ChannelHome.tsx');
  const chat = await src('components/ChatView.tsx');
  const app = await src('App.tsx');
  assert.match(home, /data-bot-home="channel"/);
  assert.match(home, /<ModernAvatar/);
  assert.match(home, /data-channel-add-bot/);
  assert.match(home, /data-channel-starter/);
  assert.match(home, /channelHomeHint\(/);
  assert.match(chat, /home\.kind === 'channel' && !!home\.channel/);
  assert.match(chat, /<ChannelHome /);
  assert.match(app, /channelSubtitle\(currentChannel \? channelBotIds\(currentChannel\)\.length : 0\)/);
  assert.match(app, /onSaveMembers=\{handleSaveChannelMembers\}/);
  assert.match(app, /method: 'PATCH',[\s\S]{0,120}member_kwants: members/);
});

test('#1801: the phone-app tip sits under the list, not inside it, and the list fades when more is below', async () => {
  const sidebar = await src('components/Sidebar.tsx');
  const css = await src('styles/modern.css');
  const row = await src('components/ScrollRow.tsx');
  const list = sidebar.indexOf('data-sidebar-list');
  const tip = sidebar.indexOf('<PhoneAppTip ');
  assert.ok(list > 0 && tip > 0);
  // The tip comes after the scroll area closes, before the footer (#2282: no Pip card below it any more;
  // plugins-page: the footer is one group, data-sidebar-foot).
  assert.ok(tip > list && sidebar.indexOf('data-sidebar-foot', tip) > tip, 'tip renders after the list, before the footer');
  assert.match(sidebar, /useMoreBelow\(listRef\)/);
  assert.match(sidebar, /kw-fade-bottom/);
  assert.match(css, /\.kw-fade-bottom\[data-more-below='true'\]/);
  assert.match(row, /export const moreBelow = /);
});

test('#1804: the inbox page is called "Needs you" everywhere on main, and an empty page says so once', async () => {
  const inbox = await src('components/InboxNew.tsx');
  const page = await src('components/InboxPage.tsx');
  const app = await src('App.tsx');
  assert.match(inbox, /<h2[^>]*>Needs you<\/h2>/);
  assert.match(inbox, /role="listbox"\s+aria-label="Needs you"/);
  assert.match(inbox, /'Needs you'\}/);
  assert.match(page, /aria-label="Needs you"/);
  assert.match(app, /path: \['Needs you'\]/);
  assert.doesNotMatch(inbox, /Nothing to review/, 'the pane no longer repeats the list’s empty state');
  assert.doesNotMatch(inbox, /data-pane-empty/);
  assert.match(inbox, /if \(wide && empty\) \{[\s\S]{0,400}data-inbox-empty>\s*\{header\}\s*\{queue\}/, 'an empty wide page is the list alone, no empty pane beside it');
});
