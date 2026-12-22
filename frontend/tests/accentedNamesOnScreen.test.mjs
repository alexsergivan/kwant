// accented-names-on-screen (0.12.36): the page reads a name typed with its accents ("@José") the way the server does
// (#2658). The list after "@" stays open, the whole name is coloured, and the line under the message box names the bot
// that will answer. The texts and their names are the server's own table, tests/fixtures/typed_names.json.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'InputEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.fetch = dom.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { answerTarget, recipientsOf } from './src/botHome';
  export { askOf } from './src/workingGroup';
  export { mentionHandle } from './src/mentionHandle';
  export { plainInline } from './src/plainText';
  export { splitMentions } from './src/components/ideas/parts';
  export { PlainText } from './src/components/PlainText';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { ChatView, renderFormattedText } from './src/components/ChatView';
`);
const h = m.React.createElement;
const table = JSON.parse(readFileSync(new URL('../../tests/fixtures/typed_names.json', import.meta.url), 'utf8')).cases;
const E = 'e\u0301'; // an e with a separate accent

/** The coloured names in what `el` draws, without their "@". */
const coloured = (el) => {
  const div = document.createElement('div');
  div.innerHTML = m.renderToStaticMarkup(el);
  return [...div.querySelectorAll('span.text-sky-400')].map((s) => s.textContent.trim()).filter((t) => t.startsWith('@')).map((t) => t.slice(1));
};
const inYourMessage = (text) => coloured(h(m.PlainText, { content: text }));
const inAReply = (text) => coloured(h(m.MarkdownRenderer, { content: text }));
const inALine = (text) => coloured(h('div', null, m.renderFormattedText(text)));

// ------------------------------------------------------------------ what is coloured

for (const [where, read] of [['your message', inYourMessage], ["a bot's reply", inAReply], ['a line of plain text', inALine]]) {
  test(`${where} colours the names in the server's table, whole`, () => {
    assert.ok(table.length >= 13);
    for (const { text, names } of table) assert.deepEqual(read(text), names, text);
  });
}

test('a dotted name with accents is not a mention, wherever the accent is', () => {
  for (const t of ['@josé.pérez', '@jose.pérez', '@josé.perez hi', `@jos${E}.perez`]) {
    for (const read of [inYourMessage, inAReply, inALine]) assert.deepEqual(read(t), [], t);
  }
  // A full stop that ends the sentence is not part of the name.
  assert.deepEqual(inYourMessage('Ask @José. Then @Zoë.'), ['José', 'Zoë']);
});

test('nothing you typed is lost around a coloured name', () => {
  for (const { text } of table) {
    assert.equal(m.plainInline(text).map((p) => p.value).join(''), text);
    const div = document.createElement('div');
    div.innerHTML = m.renderToStaticMarkup(h('div', null, m.renderFormattedText(text)));
    assert.equal(div.textContent, text);
  }
});

// ------------------------------------------------------------------ the line under the message box

const line = (text, bots, teams = []) => {
  const a = m.answerTarget({ kind: 'space', text, names: [...bots.map(m.mentionHandle), ...teams], bots, teams });
  return a.kind === 'mention' ? a.label : null;
};

test('the line under the box: with Jos and José, @José is José and @Jos is Jos, in any order', () => {
  for (const bots of [['Jos', 'José'], ['José', 'Jos']]) {
    for (const typed of ['@José', '@JOSÉ', '@josé', `@Jos${E}`, 'hi @José, can you look?', '请 @José看一下']) assert.equal(line(typed, bots), '@Jose', `${typed} with ${bots}`);
    assert.equal(line('@Jos hi', bots), '@Jos');
    assert.equal(line('@Jose hi', bots), '@Jose');
  }
});

test('the line under the box: with only Jos, @José names nobody', () => {
  for (const typed of ['@José hi', `@Jos${E} hi`]) assert.equal(line(typed, ['Jos']), null, typed);
});

test('the line under the box: letters of their own stay (ø, ł), and a name found only by its accents is named', () => {
  assert.equal(line('@Øla hi', ['La']), null, '@Øla is not La');
  assert.equal(line('@Søren hi', ['Søren']), `@${m.mentionHandle('Søren')}`);
  assert.equal(line('@Łukasz hi', ['Łukasz', 'Ukasz']), `@${m.mentionHandle('Łukasz')}`);
});

test('the line under the box: a dotted name or an address with accents names nobody', () => {
  for (const t of ['@josé.pérez hi', `@jos${E}.perez hi`, 'josé@Jos hi']) assert.equal(line(t, ['Jos', 'José']), null, t);
});

test('the line under the box: a team typed exactly as it is called is named', () => {
  assert.equal(line('@Équipe hi', ['Jos'], ['Équipe']), '@Équipe');
});

// The server's pick at #2681 (`who` in src/server/routes.rs): the nearest team, unless a bot's name is nearer.
const BOTS = ['Ann', 'José'];
const TEAMS = ['Équipe', 'Opera', 'Josè'];
const TYPED_TEAMS = [
  ['@Équipe', 'Équipe'],
  ['@équipe', 'Équipe'],
  ['@E\u0301quipe', 'Équipe'], // the accent as a character of its own
  ['@Opéra', 'Opera'],
  ['@JOSÈ', 'Josè'], // not the bot José, whose name is further from it
];

test('the line under the box: a team is named in any case and with either way to write an accent, as the server finds it', () => {
  for (const [typed, team] of TYPED_TEAMS) {
    assert.equal(line(`${typed} please look`, BOTS, TEAMS), `@${team}`, typed);
    assert.deepEqual(inYourMessage(`${typed} please look`), [typed.slice(1)], `${typed} is coloured whole`);
  }
});

test('the line under the box: the nearest name wins, then the team, then the first in the list', () => {
  assert.equal(line('@JOSÉ hi', BOTS, TEAMS), '@Jose', 'the bot José is nearer than the team Josè');
  assert.equal(line('@josê hi', BOTS, TEAMS), '@Josè', 'as near as the bot: the team');
  assert.equal(line('@équipe hi', [], ['Equipe', 'Équipe']), '@Équipe');
  assert.equal(line('@èquipe hi', [], ['Equipe', 'Équipe']), '@Equipe');
  assert.equal(line('@Équipe hi', [], ['Équipe Ventes']), null, 'part of a name is nobody');
  for (const bots of [['José Luis', 'José-Luis'], ['José-Luis', 'José Luis']]) {
    assert.equal(m.answerTarget({ kind: 'space', text: '@José-Luis hi', names: [], bots }).who.name, 'José-Luis', bots.join());
  }
});

// ------------------------------------------------------------------ the list after "@"

const bot = (id, name) => ({ id, name, title: 'Helper', avatar_sprite: 'researcher' });
const noop = () => {};
const until = async (ok, ms = 2000) => {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 10))) if (ok()) return true;
  return ok();
};
/** The real chat with these bots, and what its list shows once `text` is in the box (null: closed). */
function chat(t, names, teams = []) {
  localStorage.clear();
  const members = names.map((n, i) => bot(`k${i + 1}`, n));
  const props = new Proxy(
    {
      title: '@helpers', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: members,
      teams: teams.map((name, i) => ({ id: `t${i + 1}`, name, lead_kwant_id: 'k1', member_kwants: ['k1'] })),
      teamMembers: members, teamLeadId: 'k1', teamName: 'helpers', canRun: true,
      home: { kind: 'team', team: { name: 'helpers', purpose: 'Helps.', lead: names[0], members } },
    },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(m.ChatView, props)));
  const field = () => host.querySelector('textarea[data-composer]');
  const rows = () => {
    const list = host.querySelector('#kw-mention-list');
    return list && [...list.querySelectorAll('[role="option"]')].map((o) => names.find((n) => o.textContent.includes(`@${m.mentionHandle(n)}Helper`)) ?? o.textContent);
  };
  const type = async (text, isComposing = false) => {
    const el = field();
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set.call(el, text);
    el.setSelectionRange(text.length, text.length);
    el.dispatchEvent(new window.InputEvent('input', { bubbles: true, isComposing }));
    await new Promise((r) => setTimeout(r, 60));
    return rows();
  };
  t.after(() => { root.unmount(); host.remove(); }); // also when the test fails, or the chat's timers keep node alive
  return { host, field, rows, type };
}

test('the list stays open while you type @José, and shows José, not Jos', async (t) => {
  const c = chat(t, ['Jos', 'José']);
  assert.deepEqual(await c.type('@Jos'), ['Jos', 'José']);
  assert.deepEqual(await c.type('@José'), ['José']);
  assert.deepEqual(await c.type(`@Jos${E}`), ['José'], 'a separate accent');
  assert.deepEqual(await c.type('hi @JOSÉ'), ['José']);
  // Enter picks it, and the box gets what the server reads.
  c.field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  assert.ok(await until(() => c.field().value === 'hi @Jose '), c.field().value);
});

test('the list finds a bot by any part of its name with accents, and @Øla does not find La', async (t) => {
  const c = chat(t, ['La', 'Søren', 'Zoë']);
  assert.deepEqual(await c.type('@Sø'), ['Søren']);
  assert.deepEqual(await c.type('@zoë'), ['Zoë']);
  assert.equal(await c.type('@Øla'), null);
});

test('the list stays open while a dead key waits for its letter (´ then é)', async (t) => {
  const c = chat(t, ['Jos', 'José']);
  await c.type('@Jos');
  assert.deepEqual(await c.type('@Jos´', true), ['Jos', 'José']);
  assert.deepEqual(await c.type('@José', false), ['José']);
  // Typed for real, ´ is not part of a name.
  assert.equal(await c.type('@Jos´', false), null);
});

test('the Answers chip keeps its "@" when you type a name with accents after it', async (t) => {
  const c = chat(t, ['Quant', 'José']);
  c.host.querySelector('[data-answers-chip]').dispatchEvent(new MouseEvent('click', { bubbles: true }));
  assert.ok(await until(() => !!c.rows()));
  for (const text of ['@José', '@José ']) {
    await c.type(text);
    await new Promise((r) => setTimeout(r, 60));
    assert.equal(c.field().value, text);
  }
});

// ------------------------------------------------------------------ the line and the card for dragged-in files

/** Who the real chat says will answer, and who its card gives a file dragged over it. */
async function told(c, text) {
  await c.type(text);
  const drag = async (type, on) => {
    const file = new dom.window.File(['x'], 'a.png', { type: 'image/png' });
    const e = new dom.window.Event(type, { bubbles: true, cancelable: true });
    Object.defineProperty(e, 'dataTransfer', { value: { types: ['Files'], files: [file], items: [{ kind: 'file', type: file.type, getAsFile: () => file, webkitGetAsEntry: () => ({ isDirectory: false, name: file.name }) }] } });
    on.dispatchEvent(e);
  };
  const heading = () => c.host.querySelector('[data-drop-heading]')?.textContent;
  await drag('dragenter', c.host.querySelector('[data-chat-header]'));
  assert.ok(await until(() => !!heading()), 'the card shows');
  const said = [c.host.querySelector('[data-answer-name]').textContent, heading()];
  window.dispatchEvent(new dom.window.Event('dragend'));
  assert.ok(await until(() => !heading()), 'the card goes');
  return said;
}

test('in the chat, the line and the card for dragged-in files name the team the server picks', async (t) => {
  const c = chat(t, BOTS, TEAMS);
  for (const [typed, team] of TYPED_TEAMS) assert.deepEqual(await told(c, `${typed} please look`), [team, `Drop to share with the ${team} team`], typed);
  assert.deepEqual(await told(c, '@José please look'), ['Jose', 'Drop to give José this file']);
});

test("in the chat, a team called like a bot's handle is not taken for that bot, nor the bot for the team", async (t) => {
  // José's handle is "Jose", so the line says "Jose" for both. The card tells them apart.
  const c = chat(t, BOTS, ['Jose']);
  assert.deepEqual(await told(c, '@Josê please look'), ['Jose', 'Drop to share with the Jose team'], 'as near: the team');
  assert.deepEqual(await told(c, '@José please look'), ['Jose', 'Drop to give José this file'], 'the bot is nearer');
  // With a team Josè as well, the handle must not stand in for a team that is as near.
  assert.equal(line('@josê hi', BOTS, ['Josè']), '@Josè');
});

// ------------------------------------------------------------------ who blinks, the working row, the Idea Jar

test('sending @José wakes José and not Jos', () => {
  const bots = [{ id: '1', name: 'Jos' }, { id: '2', name: 'José' }];
  assert.deepEqual(m.recipientsOf('@José hi', bots), ['2']);
  assert.deepEqual(m.recipientsOf(`@Jos${E} hi`, bots), ['2']);
  assert.deepEqual(m.recipientsOf('@Jos hi', bots), ['1']);
});

test("the working row quotes what you asked José under José, not under Jos", () => {
  const ask = [{ sender_role: 'user', text: '@José find three posts', created_at: '2026-12-22T10:00:00Z' }];
  const at = Date.parse('2026-12-22T10:00:01Z');
  assert.equal(m.askOf(ask, 'José', at), 'find three posts');
  assert.equal(m.askOf(ask, 'Jos', at), null);
  assert.equal(m.askOf([{ ...ask[0], text: `@Jos${E} find three posts` }], 'José', at), 'find three posts');
});

test('the Idea Jar colours the whole name with accents', () => {
  const names = (t) => m.splitMentions(t, ['Jos', 'José']).filter((p) => p.mention).map((p) => p.text);
  assert.deepEqual(names('ask @José and @Jos'), ['@José', '@Jos']);
  assert.deepEqual(names(`ask @Jos${E} now`), [`@Jos${E}`]);
  assert.deepEqual(names('@josé.pérez'), []);
});

// ------------------------------------------------------------------ a name without accents is unchanged

test('text without accents reads exactly as before (3,000 random texts against the old rules)', () => {
  let seed = 20261222;
  // mulberry32: a simpler generator repeats its texts
  const rnd = (n) => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * n);
  };
  const bits = ['@', '@', '@', 'Jos', 'jose', 'Quant', 'shop-helper', 'a_b', '7', ' ', ' ', '\n', '.', ',', '-', '_', '!', '(', '/', 'mr.absurdia', 'ann@acme.io', '@@', '日本', 'さん', '🙂', '×'];
  const bots = ['Quant', 'Jos', 'jose', 'a_b', 'shop-helper'];
  const old = /(@[a-zA-Z0-9_-]+)/g;
  for (let i = 0; i < 3000; i++) {
    const text = Array.from({ length: 1 + rnd(9) }, () => bits[rnd(bits.length)]).join('');
    const names = text.split(old).filter((p) => /^@[a-zA-Z0-9_-]+$/.test(p));
    assert.deepEqual(m.plainInline(text).filter((p) => p.kind === 'mention').map((p) => p.value), names, JSON.stringify(text));
    assert.deepEqual(inALine(text).map((n) => `@${n}`), names, JSON.stringify(text));
    const first = text.match(/(?:^|\s)@([a-zA-Z0-9_-]+)/)?.[1].toLowerCase();
    const hit = bots.map(m.mentionHandle).find((n) => n.toLowerCase() === first);
    assert.equal(line(text, bots), hit ? `@${hit}` : null, JSON.stringify(text));
  }
});

test('the list without accents is as before: any part of the name, title or handle; a space, a dot or ´ closes it', async (t) => {
  const c = chat(t, ['Quant', 'José', 'Shop helper']);
  assert.deepEqual(await c.type('@'), ['Quant', 'José', 'Shop helper']);
  assert.deepEqual(await c.type('@uan'), ['Quant']);
  assert.deepEqual(await c.type('@jose'), ['José']);
  assert.deepEqual(await c.type('@shophelper'), ['Shop helper']);
  assert.deepEqual(await c.type('@HELPER'), ['Quant', 'José', 'Shop helper'], 'the title');
  for (const text of ['@Quant ', '@Quant.', '@nobody', 'ann@Quant', '']) assert.equal(await c.type(text), null, text);
});
