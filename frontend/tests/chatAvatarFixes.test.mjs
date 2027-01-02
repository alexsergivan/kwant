// chat-avatar-fixes (Mira's 0.12.14 picture check): in a bot's chat, another bot's message wears that bot's avatar,
// mood and reply-thread colour, not the chat's home bot's; and a message avatar's working ring is not clipped by the
// lazy row's paint containment.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  export { creatureFor } from './src/components/ModernAvatar';
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
`);

const LEAD = { id: 'k-lead', name: 'TechLead', title: 'Tech lead', avatar_sprite: 'tech_lead' };
const QA = { id: 'k-qa', name: 'QA', title: 'QA', avatar_sprite: 'qa' };
const DEV = { id: 'k-dev', name: 'Dev', title: 'Developer', avatar_sprite: 'devops' };
const AT = new Date(new Date().setHours(8, 6, 0, 0)).toISOString();
const reply = (id, sender_id, text, meta = null) => ({ id, sender_role: 'kwant', sender_id, text, meta, created_at: AT });
const props = (messages, extra = {}) => ({
  title: LEAD.name, messages, streamingText: '', streamingThinking: '', isStreaming: false,
  pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: () => {},
  kwants: [LEAD, QA, DEV], teams: [], onContinueFrom: () => {},
  home: { kind: 'bot', bot: { id: LEAD.id, name: LEAD.name, avatar_sprite: LEAD.avatar_sprite } }, ...extra,
});
const row = (html, id) => {
  const at = html.indexOf(`data-message-id="${id}"`);
  assert.ok(at > 0, `row ${id}`);
  const start = html.lastIndexOf('<div', at);
  const next = html.indexOf('data-message-id="', at + 10);
  return html.slice(start, next < 0 ? undefined : html.lastIndexOf('<div', next));
};
// Each drawn avatar carries its creature's body colour; the reply bubble's thread carries the same colour.
const bodyOf = (bot) => ui.creatureFor(bot.avatar_sprite, bot.name, bot.id).body.toLowerCase();
const threadOf = (r) => r.match(/--kw-thread:(#[0-9a-f]{6})/i)?.[1]?.toLowerCase();
const avatarBodies = (r) => [...r.matchAll(/--kw-bd-body:(#[0-9a-f]{6})/gi)].map((m) => m[1].toLowerCase());

const html = ui.chat(props([
  reply('lead1', LEAD.name, 'On it.'),
  reply('qa1', QA.name, 'Blocked: the build is red.'),
  reply('qa2', QA.id, 'Blocked again, sent by id.'),
  reply('ghost1', 'Ghost', 'Someone the chat does not know.'),
  reply('routed1', QA.name, 'Laya handed this to Dev.', JSON.stringify({ routing: { kwant_id: DEV.id, kwant_name: DEV.name, basis: 'role' } })),
]));

test('the three looks differ, so the checks below can tell them apart', () => {
  assert.notEqual(bodyOf(QA), bodyOf(LEAD));
  assert.notEqual(bodyOf(DEV), bodyOf(LEAD));
  assert.notEqual(bodyOf(DEV), bodyOf(QA));
});

test("another bot's message in a bot's chat wears the sender's avatar and thread colour, by name or id", () => {
  for (const id of ['qa1', 'qa2']) {
    const r = row(html, id);
    assert.match(r, />QA</, `${id}: named QA`);
    const bodies = avatarBodies(r);
    assert.ok(bodies.length >= 1, `${id}: has an avatar`);
    for (const b of bodies) assert.equal(b, bodyOf(QA), `${id}: avatar is QA's, not TechLead's (desktop and phone)`);
    assert.equal(threadOf(r), bodyOf(QA), `${id}: reply thread is QA's colour`);
  }
});

test("the home bot's own reply keeps its look", () => {
  const r = row(html, 'lead1');
  for (const b of avatarBodies(r)) assert.equal(b, bodyOf(LEAD));
  assert.equal(threadOf(r), bodyOf(LEAD));
});

test('a routed reply keeps the routed bot; an unknown sender falls back to the home bot', () => {
  const routed = row(html, 'routed1');
  for (const b of avatarBodies(routed)) assert.equal(b, bodyOf(DEV), 'routed: Dev');
  const ghost = row(html, 'ghost1');
  assert.ok(avatarBodies(ghost).length >= 1);
  for (const b of avatarBodies(ghost)) assert.equal(b, bodyOf(LEAD), 'unknown: home bot');
});

test("the mood follows the sender: the avatar is QA's bot, not the chat's", () => {
  const src = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  // ModernAvatar reads the mood and working state from kwantId; the sender must come before the chat's home bot.
  const line = src.match(/const replyKwantId = isUser[^;]+;/)?.[0] ?? '';
  assert.ok(line, 'replyKwantId is defined');
  const sender = line.search(/senderBot\?\.id|botOf\(msg\.sender_id/);
  const homeAt = line.search(/home(BotId|\?\.kind)/);
  assert.ok(sender > 0 && homeAt > 0 && sender < homeAt, 'sender before home bot');
});

// The ring sits outside the avatar tile: outline 1.5 px with a 2 px gap (working, waiting) or the holo foil ring
// (2 px gap + up to 2.5 px), so it reaches up to 4.5 px past the row's top and left edges.
const css = readFileSync(new URL('../src/styles/modern.css', import.meta.url), 'utf8');
const RING_REACH = 4.5;

test("a lazy row's paint clip leaves room for the avatar ring, and the row still skips off-screen work", () => {
  const rule = css.match(/\.kw-row-lazy:not\(:hover\)[^{]*\{([^}]*)\}/)?.[1] ?? '';
  assert.match(rule, /content-visibility:\s*auto/, 'off-screen rows still skip style, layout and paint');
  assert.match(css, /\.kw-row-lazy \{\s*contain-intrinsic-size:\s*auto 160px;\s*\}/);
  const margin = rule.match(/overflow-clip-margin:\s*([\d.]+)px/);
  assert.ok(margin, 'the clip edge moves out past the ring');
  assert.ok(Number(margin[1]) >= RING_REACH, `clip margin ${margin?.[1]} px covers the ${RING_REACH} px ring`);
  // No padding or margin trick: the text must not move.
  assert.doesNotMatch(rule, /(?<![-\w])(padding|margin)(-[a-z]+)?\s*:/);
});
