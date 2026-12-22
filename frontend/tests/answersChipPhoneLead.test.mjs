// answers-chip-phone-lead: at 390 px the Answers chip cut off both names ("web-te… Otto lea…"). On a phone, when a
// team's lead is known, it reads only "Answers: <lead> leads" (the header already names the team). Desktop and the
// aria-label keep both.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
const PHONE_QUERY = '(max-width: 767px)'; // src/layout.ts
let phoneNow = false;
dom.window.matchMedia = (q) => ({ matches: phoneNow && q === PHONE_QUERY, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
globalThis.fetch = dom.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ChatView } from './src/components/ChatView';
`);
const h = m.React.createElement;
const noop = () => {};
const members = [
  { id: 'k1', name: 'Otto', title: 'Lead', avatar_sprite: 'researcher' },
  { id: 'k2', name: 'Mila', title: 'Builds', avatar_sprite: 'builder' },
];
const propsOf = (over = {}) =>
  new Proxy(
    {
      title: '@kitchen-crew', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false,
      kwants: members, teams: [], teamMembers: members, teamLeadId: 'k1', teamName: 'kitchen-crew',
      home: { kind: 'team', team: { name: 'kitchen-crew', purpose: '', lead: 'Otto', members } },
      canRun: true, ...over,
    },
    { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
  );

/** Mounts the chat at one width and hands its Answers chip to `check`. */
const withChip = (phone, over, check) => {
  localStorage.clear();
  phoneNow = phone;
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  try {
    m.flushSync(() => root.render(h(m.ChatView, propsOf(over))));
    const chip = host.querySelector('[data-answers-chip]');
    assert.ok(chip, 'the Answers chip renders');
    check(chip);
  } finally {
    root.unmount();
    host.remove();
    phoneNow = false;
  }
};
// Compare booleans and text, never DOM nodes: a failing assert would print all of jsdom and run out of memory.
const words = (el) => el.textContent.replace(/\s+/g, ' ').trim();
const NAME = 'Answers: kitchen-crew team, Otto leads. Choose who answers';

test('phone: with a known lead the chip says only "<lead> leads", with the lead\'s face and no divider', () => {
  withChip(true, {}, (chip) => {
    assert.equal(!!chip.querySelector('[data-answer-name]'), false, 'the team name is not drawn');
    assert.match(words(chip), /^Answers:\s*Otto leads$/);
    const lead = chip.querySelector('[data-answer-lead]');
    assert.doesNotMatch(lead.className, /\bborder-l\b|\bpl-2\b|\bml-0\.5\b/, 'no line between "Answers:" and the face');
    assert.ok(lead.firstElementChild && lead.children.length === 2, 'the face stays before the words');
  });
});

test('phone: no lead known, the chip still names the team', () => {
  withChip(true, { teamLeadId: null }, (chip) => {
    assert.match(chip.querySelector('[data-answer-name]').textContent, /kitchen-crew/);
    assert.equal(!!chip.querySelector('[data-answer-lead]'), false, 'no lead to show');
  });
});

test('desktop: the chip still shows the team, the divider and the lead', () => {
  withChip(false, {}, (chip) => {
    assert.match(chip.querySelector('[data-answer-name]').textContent, /kitchen-crew/);
    const lead = chip.querySelector('[data-answer-lead]');
    assert.equal(words(lead), 'Otto leads');
    assert.equal(lead.className, 'flex items-center gap-1 min-w-0 pl-2 ml-0.5 border-l border-hairline text-zinc-300 font-normal');
  });
});

test('the aria-label names the team and the lead on both', () => {
  for (const phone of [true, false]) withChip(phone, {}, (chip) => assert.equal(chip.getAttribute('aria-label'), NAME));
});
