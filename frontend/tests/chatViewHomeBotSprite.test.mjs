// home-bot-keeps-sprite (#2343): ChatView on its own draws the home bot's own creature on its replies, even when its
// kwants list is empty. The app today always hands ChatView a home bot that is also in that list, so this guards
// ChatView as a component; it does not reproduce a bug people can see.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  export { creatureFor } from './src/components/ModernAvatar';
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
`);

// A sprite whose creature differs from the one the name alone picks (TechLead's name picks the tech_lead colour).
const LEAD = { id: 'k-lead', name: 'TechLead', title: 'Tech lead', avatar_sprite: 'qa' };
const AT = new Date(new Date().setHours(8, 6, 0, 0)).toISOString();
const reply = (id, sender_id, text) => ({ id, sender_role: 'kwant', sender_id, text, meta: null, created_at: AT });
const row = (html, id) => {
  const at = html.indexOf(`data-message-id="${id}"`);
  assert.ok(at > 0, `row ${id}`);
  const start = html.lastIndexOf('<div', at);
  const next = html.indexOf('data-message-id="', at + 10);
  return html.slice(start, next < 0 ? undefined : html.lastIndexOf('<div', next));
};
const bodyOf = (sprite, bot) => ui.creatureFor(sprite, bot.name, bot.id).body.toLowerCase();
const avatarBodies = (r) => [...r.matchAll(/--kw-bd-body:(#[0-9a-f]{6})/gi)].map((m) => m[1].toLowerCase());

// kwants and teams are empty: only the chat's home knows the bot.
const html = ui.chat({
  title: LEAD.name, messages: [reply('byId', LEAD.id, 'On it.'), reply('byName', LEAD.name, 'Done.')],
  streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
  onSendMessage: async () => true, onResolveApproval: () => {}, kwants: [], teams: [], onContinueFrom: () => {},
  home: { kind: 'bot', bot: { id: LEAD.id, name: LEAD.name, title: LEAD.title, avatar_sprite: LEAD.avatar_sprite } },
});

test('the sprite changes the look, so the check below can tell a missing sprite apart', () => {
  assert.notEqual(bodyOf(LEAD.avatar_sprite, LEAD), bodyOf(undefined, LEAD));
});

test("with an empty kwants list, ChatView draws the home bot's replies with its own sprite (by id and by name)", () => {
  for (const id of ['byId', 'byName']) {
    const bodies = avatarBodies(row(html, id));
    assert.ok(bodies.length >= 1, `${id}: has an avatar`);
    for (const b of bodies) assert.equal(b, bodyOf(LEAD.avatar_sprite, LEAD), `${id}: the home bot's sprite, not a name-picked creature`);
  }
});
