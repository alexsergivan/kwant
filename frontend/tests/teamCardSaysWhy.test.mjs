// team-card-says-why (autonomy/team-card-says-why/brief.md, Mira N6 in new-look-buddies/design-check.md): a team's home
// cards say why a bot is Stuck or Done, in the same words as that bot's sidebar row. The detail comes from the attention
// rows (rank 2 what broke, rank 4 what finished), only when it agrees with the card's own word and ring.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { BotHome } from './src/components/BotHome';
  export { attentionRows } from './src/chatsTab';
  export { moodStatus, cardLines, cardDetail, rowStatus, statusLineText } from './src/statusLine';
  export { moodTurnEnded, clearMoods } from './src/kwantMood';
  export const render = (props) => renderToStaticMarkup(React.createElement(BotHome, { prompts: [], onPick: () => {}, ...props }));
`);

const read = (f) => readFileSync(new URL(`../${f}`, import.meta.url), 'utf8');
const bot = (n) => ({ id: n.toLowerCase(), name: n, title: `${n}'s job`, avatar_sprite: 'default' });
const members = ['Lin', 'Juno', 'Vega'].map(bot);
const home = { kind: 'team', team: { name: 'Backend', lead: 'Lin', members } };
const now = Date.now();
const item = (kind, kwant_id, title, status = 'failed') => ({
  kind, id: `${kind}-${kwant_id}`, kwant_id, kwant_name: kwant_id, title, summary: '', status,
  timestamp: new Date(now - 60_000).toISOString(), link: { kwant_id },
});
// The attention rows exactly as App builds them: Lin failed, Juno finished, Vega has nothing.
const attention = m.attentionRows({
  kwants: members, needs: [],
  failed: [item('failed', 'lin', 'the supplier site is down')],
  finished: [item('finished', 'juno', 'Launch plan', 'completed')],
  now,
});
// That bot's sidebar row, with the inputs Sidebar.tsx passes for an attention line (busyLine is the line itself).
const sidebarRow = (id) => {
  const a = attention.find((r) => r.kwant.id === id);
  return m.rowStatus({ busyLine: a.line, warn: false, asked: false, attRank: a.rank, attLine: true, status: 'available' });
};
const card = (html, id) => {
  const a = html.indexOf(`data-team-card="${id}"`);
  return html.slice(a, html.indexOf('</div></div>', a));
};
const cardLine = (c) => (c.match(/class="kw-sl [^"]*" data-kind="(\w+)" title="([^"]*)"/) ?? []).slice(1);

const setMoods = () => {
  m.clearMoods();
  m.moodTurnEnded('lin', 'failed');
  m.moodTurnEnded('juno', 'completed');
};

test('the attention rows give Lin rank 2 and Juno rank 4; cardLines keeps just those two', () => {
  const lines = m.cardLines(attention);
  assert.deepEqual(lines, { lin: { rank: 2, line: 'Failed: the supplier site is down' }, juno: { rank: 4, line: 'Finished: Launch plan' } });
  assert.equal(m.cardLines(undefined), undefined, 'before the Inbox loads: nothing');
  assert.deepEqual(m.cardLines([{ kwant: { id: 'a' }, rank: 1, line: 'Asked you a question' }, { kwant: { id: 'b' }, rank: 3, line: 'To review: x' }, { kwant: { id: 'c' }, rank: 2 }]), {});
});

test('a Stuck card and a Done card carry the same detail as the bot sidebar row', () => {
  setMoods();
  const html = m.render({ home, team: members, cardLines: m.cardLines(attention) });
  const lin = card(html, 'lin');
  const juno = card(html, 'juno');
  assert.deepEqual(sidebarRow('lin'), { kind: 'stuck', detail: 'the supplier site is down' });
  assert.deepEqual(sidebarRow('juno'), { kind: 'done', detail: 'Launch plan' });
  assert.deepEqual(cardLine(lin), ['stuck', m.statusLineText(sidebarRow('lin'))]);
  assert.deepEqual(cardLine(juno), ['done', m.statusLineText(sidebarRow('juno'))]);
  assert.match(lin, /<span class="kw-sl-word font-semibold">Stuck<\/span><span class="kw-sl-detail"> · the supplier site is down<\/span>/);
  assert.match(juno, /<span class="kw-sl-word font-semibold">Done<\/span><span class="kw-sl-detail"> · Launch plan<\/span>/);
  m.clearMoods();
});

test('an H4 stuck line reads the same on the card as on the row', () => {
  const a = m.attentionRows({ kwants: members, needs: [], h4: { lin: { status: 'stuck', since: new Date(now).toISOString(), stuck: { tries: 2, gave_up_at: new Date(now).toISOString() } } }, now });
  const row = a.find((r) => r.kwant.id === 'lin');
  assert.equal(row.rank, 2);
  const want = m.rowStatus({ busyLine: row.line, warn: false, asked: false, attRank: 2, attLine: true, status: 'available' });
  assert.deepEqual(m.moodStatus('failed', "Lin's job", m.cardDetail('failed', m.cardLines(a).lin)), want);
  assert.equal(want.detail, 'the AI stopped answering');
});

test('no attention row: no detail, the card reads as before', () => {
  setMoods();
  const html = m.render({ home, team: members });
  assert.deepEqual(cardLine(card(html, 'lin')), ['stuck', 'Stuck']);
  assert.deepEqual(cardLine(card(html, 'juno')), ['done', 'Done']);
  assert.ok(!card(html, 'lin').includes('kw-sl-detail'));
  const html2 = m.render({ home, team: members, cardLines: {} });
  assert.deepEqual(cardLine(card(html2, 'lin')), ['stuck', 'Stuck']);
  assert.deepEqual(m.moodStatus('failed'), { kind: 'stuck' });
  assert.deepEqual(m.moodStatus('finished', 'Writer'), { kind: 'done' });
  assert.deepEqual(m.moodStatus('failed', undefined, 'Failed:'), { kind: 'stuck' }, 'a bare lead word leaves no detail');
  m.clearMoods();
});

test('mood and rank disagree: no detail, so the card never gives a reason its word and ring contradict', () => {
  setMoods();
  // Lin is failed but carries a rank 4 line; Juno is finished but carries a rank 2 line; Vega is idle with a rank 2 line.
  const swapped = { lin: { rank: 4, line: 'Finished: Launch plan' }, juno: { rank: 2, line: 'Failed: the supplier site is down' }, vega: { rank: 2, line: 'Stuck: x' } };
  const html = m.render({ home, team: members, cardLines: swapped });
  assert.deepEqual(cardLine(card(html, 'lin')), ['stuck', 'Stuck']);
  assert.deepEqual(cardLine(card(html, 'juno')), ['done', 'Done']);
  assert.deepEqual(cardLine(card(html, 'vega')), ['standing', "Standing by · Vega&#x27;s job"]);
  for (const mood of ['working', 'thinking', 'needs_you', 'idle', 'resting', undefined]) {
    assert.equal(m.cardDetail(mood, { rank: 2, line: 'Stuck: x' }), undefined, String(mood));
    assert.equal(m.cardDetail(mood, { rank: 4, line: 'Finished: x' }), undefined, String(mood));
  }
  assert.equal(m.cardDetail('failed', undefined), undefined);
  m.clearMoods();
});

test('the standing branch and the lead pill stay as they were', () => {
  assert.deepEqual(m.moodStatus('idle', 'Writer', 'Stuck: x'), { kind: 'standing', detail: 'Writer' });
  assert.deepEqual(m.moodStatus('needs_you', 'Writer', 'Stuck: x'), { kind: 'waiting' });
  assert.deepEqual(m.moodStatus('working', 'Writer', 'Finished: x'), { kind: 'working' });
  const src = read('src/components/BotHome.tsx');
  assert.match(src, /lineKind=\{isLead \? moodStatus\(moods\[k\.id\]\)\.kind : 'none'\}/);
  assert.match(src, /moodStatus\(moods\[k\.id\], k\.title, cardDetail\(moods\[k\.id\], cardLines\?\.\[k\.id\]\)\)/);
});

test('the wiring: App builds cardLines from attention and passes it through ChatView to BotHome', () => {
  const app = read('src/App.tsx');
  assert.match(app, /const teamCardLines = cardLines\(attention\);/);
  assert.match(app, /<ChatView\s+spaceId=\{space\.id\}\s+cardLines=\{teamCardLines\}/);
  assert.match(read('src/components/ChatView.tsx'), /<BotHome[\s\S]{0,600}cardLines=\{cardLines\}/);
  // The sidebar row still shows an attention line as its busy line (the words the card copies).
  assert.match(read('src/components/Sidebar.tsx'), /attLine: !!attLine && busyLine === attLine/);
});
