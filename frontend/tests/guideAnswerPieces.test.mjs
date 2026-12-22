// kg6b guide-answer-pieces (Iris): Pip's answer in chat. The routing line for basis "guide", the "kwant guide"
// tag on Pip's replies (matched by GET /api/guide's id, which App passes in), the path chips, the source line and
// Show me (Pixel's kg5 spotlight in ../guide) from the turn's kwant_help result, and the not-sure block (design.md A.4,
// A.5, A.7, C). Pip's mood is the bots' own useKwantMood (kg5 reads it), so kg6b adds none.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { createRoot } from 'react-dom/client';
  import { flushSync } from 'react-dom';
  import { ChatView } from './src/components/ChatView';
  import { GuideAnswerPieces } from './src/components/GuideAnswer';
  export * as ga from './src/guideAnswer';
  export * as rr from './src/routeReason';
  export * as gd from './src/guide';
  export * as fx from './src/dev/guideFixtures';
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
  export const pieces = (answer, replyText = '') => renderToStaticMarkup(React.createElement(GuideAnswerPieces, { answer, replyText }));
  export const mountPieces = (answer, replyText = '') => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    flushSync(() => root.render(React.createElement(GuideAnswerPieces, { answer, replyText })));
    return { host, done: () => { root.unmount(); host.remove(); } };
  };
`);
const { ga, rr, gd, fx } = m;

const text = (html) =>
  html.replace(/<[^>]+>/g, ' ').replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/&gt;/g, '>').replace(/\s+/g, ' ').trim();
const base = { title: 'Pip', subtitle: '', pendingApprovals: [], isStreaming: false, onSendMessage: () => {}, onResolveApproval: () => {}, spaceId: 'sp1' };
const chatOf = (messages, over = {}) => m.chat({ ...base, messages, ...over });

const PIP = { guideId: 'pip' };
afterEach(() => gd.endShowMe());

// ---- routeReason 'guide' ----

test("routeReason: basis 'guide' says the server's sentence with the guide's own name", () => {
  const r = { basis: 'guide', kwantName: 'Pip', reason: 'This is about kwant itself, so Pip answers it' };
  assert.equal(rr.pickedLine(r), 'This is about kwant itself, so Pip answers it.');
  assert.equal(rr.routeReasonText(r), 'This is about kwant itself, so Pip answers it.');
  assert.equal(rr.routeLineWhy(r), 'This is about kwant itself.', 'name-once: the routing line names the guide already');
  assert.equal(rr.routeWhyText(r), 'This is about kwant itself, so Pip answers it.');
  // A clash made it "Pip Guide": the line follows the real name, not the server's fixed "Pip".
  assert.equal(rr.pickedLine({ ...r, kwantName: 'Pip Guide' }), 'This is about kwant itself, so Pip Guide answers it.');
  // The role is not said twice on the live line.
  assert.equal(rr.routeRole({ basis: 'guide', kwantName: 'Pip', kwantTitle: 'kwant guide' }), null);
  // Other bases are unchanged.
  assert.equal(rr.pickedLine({ basis: 'concierge', kwantName: 'Concierge' }), 'No specialist fits, answering generally.');
  assert.equal(rr.pickedLine({ basis: 'skills', kwantName: 'Lin' }), null);
});

// ---- parsing the kwant_help result ----

test('a found result gives the path, the source and the Show me target; an MCP-wrapped result reads the same', () => {
  const a = ga.parseGuideAnswer(JSON.stringify(fx.kwantHelpFound()));
  assert.deepEqual(a, {
    kind: 'found',
    path: ['Settings', 'All spaces', 'Bots on their own', 'Pocket apps'],
    source: { title: 'Pocket apps', url: 'https://kwant.si/pocket-apps#off', version: '0.10.1' },
    showMe: { screen_id: 'settings/app/bots', control_id: 'pocket-apps' },
  });
  const wrapped = JSON.stringify({ content: [{ type: 'text', text: JSON.stringify(fx.kwantHelpFound()) }] });
  assert.deepEqual(ga.parseGuideAnswer(wrapped), a);
});

test('a not-found result gives the say line and the closest page; never a path of its own', () => {
  const a = ga.parseGuideAnswer(JSON.stringify(fx.kwantHelpNotFound()));
  assert.equal(a.kind, 'notsure');
  assert.match(a.say, /^I couldn’t find “export a chat as a PDF” in the kwant 0\.10\.1 manual, so I won’t guess\.$/);
  assert.deepEqual(a.closest, { title: 'Import & export', path: ['Settings', 'This space', 'Import & export'], url: 'https://kwant.si/docs/import-export' });
  const bare = ga.parseGuideAnswer(JSON.stringify({ found: false, say: 'I couldn’t find “x” in the kwant 0.10.1 manual, so I won’t guess.', live: {} }));
  assert.equal(bare.closest, null);
});

test('anything unreadable falls back to the plain reply: bad JSON, no say, a half path, a non-https link', () => {
  for (const bad of ['', 'not json', '[]', '{"found":"yes"}', JSON.stringify({ found: false }), JSON.stringify({ found: false, say: '' })]) {
    assert.equal(ga.parseGuideAnswer(bad), null, bad);
  }
  const odd = ga.parseGuideAnswer(
    JSON.stringify({ ...fx.kwantHelpFound(), path: ['Settings', 3, 'Bots'], source: { title: 'Pocket apps', url: 'javascript:alert(1)' }, show_me: { screen_id: 'x' } }),
  );
  assert.deepEqual(odd.path, [], 'a path with a non-label part is dropped whole, never shown half');
  assert.equal(odd.source.url, null, 'only https links');
  assert.equal(odd.source.version, null);
  assert.deepEqual(odd.showMe, { screen_id: 'x', control_id: '' }, 'a screen with no control is Take me there');
  for (const control_id of [7, 'x'.repeat(121), ['a']]) {
    const bad = ga.parseGuideAnswer(JSON.stringify({ ...fx.kwantHelpFound(), show_me: { screen_id: 'x', control_id } }));
    assert.equal(bad.showMe, null, `a control id that is not one drops the button: ${JSON.stringify(control_id).slice(0, 20)}`);
  }
  assert.equal(ga.parseGuideAnswer(JSON.stringify({ ...fx.kwantHelpFound(), show_me: { control_id: 'a' } })).showMe, null, 'no screen, no button');
  const httpLink = ga.parseGuideAnswer(JSON.stringify({ ...fx.kwantHelpFound(), source: { title: 'P', url: 'http://kwant.si/x' } }));
  assert.equal(httpLink.source.url, null);
});

test("guideAnswerOf picks the turn's last kwant_help call that worked, under either tool name", () => {
  const calls = [fx.helpCall(fx.kwantHelpNotFound(), 'kwant_help'), { name: 'web_search', status: 'ok', result: '{}' }, fx.helpCall(fx.kwantHelpFound())];
  assert.equal(ga.guideAnswerOf(JSON.stringify(calls)).kind, 'found');
  const failedLast = [fx.helpCall(fx.kwantHelpNotFound(), 'kwant_help'), fx.helpCall(fx.kwantHelpFound(), 'kwant_help', 'error')];
  assert.equal(ga.guideAnswerOf(failedLast).kind, 'notsure', 'a failed call is skipped');
  assert.equal(ga.guideAnswerOf(JSON.stringify([{ name: 'web_search', status: 'ok', result: '{}' }])), null);
  assert.equal(ga.guideAnswerOf(null), null);
  assert.equal(ga.isKwantHelpTool('mcp__kwnt_tools__kwant_help'), true);
  assert.equal(ga.isKwantHelpTool('kwant_helper'), false);
});

// ---- the pieces ----

test('found: Where path chips, the source line with its version and link, in that order (A.4)', () => {
  const html = m.pieces(ga.parseGuideAnswer(JSON.stringify(fx.kwantHelpFound())));
  const t = text(html);
  assert.match(t, /Where: Settings › All spaces › Bots on their own › Pocket apps/);
  assert.match(html, /role="group" aria-label="Where: Settings › All spaces › Bots on their own › Pocket apps"/);
  assert.match(t, /From the kwant 0\.10\.1 manual · Pocket apps \(opens in a new tab\)/);
  assert.match(html, /<a href="https:\/\/kwant\.si\/pocket-apps#off" target="_blank" rel="noopener noreferrer"/);
  assert.ok(t.indexOf('Where:') < t.indexOf('From the kwant'), 'path, then source');
});

test("Show me calls Pixel's spotlight with the screen, the control and the path for its tip (A.5, kg5 entry)", () => {
  const a = ga.parseGuideAnswer(JSON.stringify(fx.kwantHelpFound()));
  assert.match(m.pieces(a), /<button type="button"[^>]*data-guide-show-me=""[^>]*>.*Show me<\/button>/);
  const { host, done } = m.mountPieces(a);
  try {
    host.querySelector('[data-guide-show-me]').click();
    const req = gd.currentShowMe();
    assert.ok(req, 'a spotlight request was made');
    assert.deepEqual(req.steps, [
      {
        screen_id: 'settings/app/bots',
        control_id: 'pocket-apps',
        tip: "Here's Pocket apps, in Settings › All spaces › Bots on their own.",
        path: ['Settings', 'All spaces', 'Bots on their own', 'Pocket apps'],
      },
    ]);
  } finally {
    done();
  }
  // The tip is one sentence (A.5), never a bare breadcrumb.
  assert.equal(ga.showMeTip(['Settings', 'Pocket apps']), "Here's Pocket apps, in Settings.");
  assert.equal(ga.showMeTip(['Inbox']), "Here's Inbox.");
  assert.equal(ga.showMeTip([]), 'Here it is.');
  // No target at all: no button.
  assert.doesNotMatch(m.pieces({ ...a, showMe: null }), /Show me|Take me there/);
});

test('a screen-only entry (control_id null, as kwant_help.rs sends it) gets Take me there: screen, no control, path for the tip (A.5)', () => {
  const a = ga.parseGuideAnswer(JSON.stringify({ ...fx.kwantHelpFound(), show_me: { screen_id: 'settings/app/bots', control_id: null } }));
  assert.deepEqual(a.showMe, { screen_id: 'settings/app/bots', control_id: '' });
  const html = m.pieces(a);
  assert.match(html, /<button type="button"[^>]*data-guide-show-me="screen"[^>]*>.*Take me there<\/button>/);
  assert.doesNotMatch(html, /Show me/);
  const { host, done } = m.mountPieces(a);
  try {
    host.querySelector('[data-guide-show-me]').click();
    const req = gd.currentShowMe();
    assert.ok(req, 'a request was made');
    assert.equal(req.steps.length, 1);
    assert.equal(req.steps[0].screen_id, 'settings/app/bots');
    assert.equal(req.steps[0].control_id, '');
    assert.ok(gd.isScreenOnly(req.steps[0]), "kg5 reads it as screen only: no ring, no wait, never \"I couldn't find it\"");
    assert.deepEqual(req.steps[0].path, ['Settings', 'All spaces', 'Bots on their own', 'Pocket apps']);
    assert.equal(gd.screenOnlyTip(req.steps[0].path), "You're in Pocket apps.");
  } finally {
    done();
  }
});

test('not sure: the server line is added only when the reply left it out; the closest page opens; no Show me', () => {
  const a = ga.parseGuideAnswer(JSON.stringify(fx.kwantHelpNotFound()));
  const silent = text(m.pieces(a, 'Hmm.'));
  assert.match(silent, /I couldn’t find “export a chat as a PDF” in the kwant 0\.10\.1 manual, so I won’t guess\. The closest page is Import & export ?\./);
  const said = m.pieces(a, fx.guideMessages.notFound()[1].text);
  assert.doesNotMatch(said, /data-guide-say/, 'never twice');
  assert.match(text(said), /Where: Settings › This space › Import & export/);
  assert.match(said, /<a href="https:\/\/kwant\.si\/docs\/import-export"[^>]*data-guide-closest=""/);
  assert.match(text(said), /Open Import & export \(opens in a new tab\)/);
  // Mira's check: the visible ↗ like the source link, and the press that respects reduced motion.
  assert.match(said, /data-guide-closest=""[^>]*>.*<svg[^>]*lucide-external-link/);
  assert.match(said, /active:translate-y-px motion-reduce:active:translate-y-0[^"]*"[^>]*data-guide-closest/);
  assert.doesNotMatch(said, /Show me/, 'closest has no control ids, so no Show me');
  assert.equal(ga.saysLine('I couldn\'t find "export a chat as a PDF" in the kwant 0.10.1 manual, so I won\'t guess.', a.say), true, 'straight quotes and markdown aside');
});

// ---- in the chat ----

test("in a chat: Pip's reply gets the tag and its pieces once App passes /api/guide's id; without it it's a plain reply", () => {
  const msgs = fx.guideMessages.found();
  const before = chatOf(msgs);
  assert.doesNotMatch(before, /data-guide-tag|data-guide-answer/);
  const html = chatOf(msgs, { ...PIP, kwants: [{ id: 'pip', name: 'Pip', title: 'kwant guide', avatar_sprite: '' }], home: { kind: 'bot', bot: { id: 'pip', name: 'Pip' } } });
  assert.match(html, />kwant guide</);
  assert.match(html, /data-guide-answer="found"/);
  assert.match(text(html), /Where: Settings › All spaces › Bots on their own › Pocket apps/);
  assert.equal((html.match(/data-guide-tag/g) ?? []).length, 1, 'only on the bot reply');
});

test('#general: the routing line for basis guide sits above Pip’s reply, as text; the reply gets its pieces', () => {
  const html = chatOf(fx.guideMessages.general(), { title: '#general' });
  assert.match(html, /data-guide-route=""/);
  assert.match(text(html), /This is about kwant itself, so Pip answers it\. Pip kwant guide/);
  assert.match(text(html), /From the kwant 0\.10\.1 manual · Teams/);
});

test('not found in a chat: the reply sits in the left-ruled block and the line is not repeated', () => {
  const html = chatOf(fx.guideMessages.notFound(), { ...PIP, kwants: [{ id: 'pip', name: 'Pip', title: 'kwant guide', avatar_sprite: '' }], home: { kind: 'bot', bot: { id: 'pip', name: 'Pip' } } });
  assert.match(html, /data-guide-notsure=""/);
  // Once in the conversation: the bubble holds the reply's line and no added copy (the raw result stays in the
  // tool-call details, as for every tool).
  assert.doesNotMatch(html, /data-guide-say/);
  assert.equal((html.match(/<p[^>]*>I couldn’t find “export a chat as a PDF”/g) ?? []).length, 1);
  assert.match(html, /data-guide-closest=""/);
});

test('another bot that used kwant_help, and other bases, stay exactly as they are', () => {
  const html = chatOf(fx.guideMessages.otherBot(), { ...PIP, kwants: [{ id: 'w', name: 'Writer', title: 'Writer', avatar_sprite: '' }] });
  assert.doesNotMatch(html, /data-guide-/);
  // Even in Pip's own chat, where the home bot is Pip.
  const inPips = chatOf(fx.guideMessages.otherBot(), { ...PIP,
    kwants: [{ id: 'pip', name: 'Pip', title: 'kwant guide', avatar_sprite: '' }, { id: 'w', name: 'Writer', title: 'Writer', avatar_sprite: '' }],
    home: { kind: 'bot', bot: { id: 'pip', name: 'Pip' } },
  });
  assert.doesNotMatch(inPips, /data-guide-/);
  const routed = fx.guideMessages.general();
  routed[1].meta = JSON.stringify({ routing: { kwant_id: 'w', kwant_name: 'Writer', basis: 'skills', reason: 'Writer fits' } });
  routed[1].sender_id = 'Writer';
  assert.doesNotMatch(chatOf(routed, { ...PIP, kwants: [{ id: 'w', name: 'Writer', title: 'Writer', avatar_sprite: '' }] }), /data-guide-/);
});
