// "New" stickers retire 14 days after the release that brought them (its bundled What's new "date"), or
// once used, whichever comes first. A release with no dated entry shows nothing, so a month-old "New"
// never comes back on a fresh browser, device or origin (Oleks, Dec 6: the @ button's "New").
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export * from './src/whatsNew';
  export { whatsNewFor } from './src/whatsNewContent';
`);
after(() => m.setNewClock(null));

const store = () => {
  const mem = new Map();
  return { getItem: (k) => (mem.has(k) ? mem.get(k) : null), setItem: (k, v) => void mem.set(k, v) };
};
const at = (y, mo, d, h = 12) => new Date(y, mo - 1, d, h).getTime();

// Stickers from before the bundled What's new (0.7.6 on) have no dated entry: retired for good.
const UNDATED = ['mention'];

test('guard: every NewId names its release, and every one after 0.6.9 has a dated bundled What\'s new entry', () => {
  const files = new Set(readdirSync(new URL('../src/whatsnew/', import.meta.url)).filter((n) => n.endsWith('.json')).map((n) => n.slice(0, -5)));
  const src = readFileSync(new URL('../src/whatsNew.ts', import.meta.url), 'utf8');
  const union = src.match(/export type NewId = ([^;]+);/)[1].match(/'([a-z-]+)'/g).map((s) => s.slice(1, -1));
  assert.deepEqual([...m.NEW_IDS].sort(), [...union].sort(), 'NEW_IDS lists every NewId');
  for (const id of m.NEW_IDS) {
    const v = m.newSince(id);
    if (UNDATED.includes(id)) {
      assert.equal(v, '0.6.9', `${id} came in 0.6.9`);
      assert.equal(m.newUntil(id), null, `${id}: 0.6.9 has no dated entry, so it never shows`);
      continue;
    }
    assert.ok(files.has(v), `${id}: src/whatsnew/${v}.json exists (a new sticker needs its release's What's new entry)`);
    assert.match(m.whatsNewFor(v)?.date ?? '', /^\d{4}-\d{2}-\d{2}$/, `${id}: ${v} has a dated, valid bundled entry`);
    assert.ok(m.newUntil(id) > 0, `${id}: has a retire time`);
  }
});

test('today (Dec 6, 2026): mention, home-team and home-assistant are gone; the December ones still show', () => {
  const now = at(2026, 12, 6, 11);
  const s = store();
  for (const id of ['mention', 'home-team', 'home-assistant']) assert.equal(m.isNewThing(id, s, now), false, `${id} retired`);
  for (const id of ['frameworks', 'pocket-apps', 'new-pocket-app', 'dev-map']) assert.equal(m.isNewThing(id, s, now), true, `${id} still new`);
});

test('14 days after the release date, by the device clock: 0.10.3 (Dec 1) through Dec 14, 0.10.9 (Dec 4) through Dec 17', () => {
  const s = store();
  assert.equal(m.newUntil('frameworks'), new Date(2026, 11, 15).getTime());
  assert.equal(m.newUntil('dev-map'), new Date(2026, 11, 18).getTime());
  assert.equal(m.isNewThing('frameworks', s, new Date(2026, 11, 15).getTime() - 1), true, 'last moment of Dec 14');
  assert.equal(m.isNewThing('frameworks', s, new Date(2026, 11, 15).getTime()), false, 'gone at Dec 15');
  assert.equal(m.isNewThing('dev-map', s, at(2026, 12, 17, 23)), true);
  assert.equal(m.isNewThing('dev-map', s, at(2026, 12, 18, 0)), false);
  assert.equal(m.isNewThing('home-team', s, at(2026, 11, 30, 23)), true, '0.9.21 (Nov 17) through Nov 30');
  assert.equal(m.isNewThing('home-team', s, at(2026, 12, 1, 0)), false);
});

test('used first: gone before the 14 days are up; no storage still shows nothing', () => {
  const s = store();
  const dec2 = at(2026, 12, 2);
  assert.equal(m.isNewThing('pocket-apps', s, dec2), true);
  m.markNewSeen('pocket-apps', s);
  assert.equal(m.isNewThing('pocket-apps', s, dec2), false);
  assert.equal(m.isNewThing('new-pocket-app', s, dec2), true, 'each thing on its own');
  assert.equal(m.isNewThing('new-pocket-app', null, dec2), false);
});

test('"now" defaults to the injectable clock', () => {
  const s = store();
  m.setNewClock(() => at(2026, 12, 10));
  assert.equal(m.isNewThing('frameworks', s), true);
  m.setNewClock(() => at(2026, 12, 20));
  assert.equal(m.isNewThing('frameworks', s), false);
  m.setNewClock(null);
});

// Dec 15: frameworks.test.mjs looked for the 0.10.3 "frameworks" sticker by the real clock, so the frontend job
// went red on every PR at 00:00 UTC, 14 days after 0.10.3 (devMap.test.mjs's "dev-map" was due Dec 18).
test('guard: a test that looks for a sticker by id keeps it showing, whatever the date', () => {
  const dir = new URL('./', import.meta.url);
  const bombs = [];
  for (const name of readdirSync(dir).filter((n) => n.endsWith('.test.mjs'))) {
    const src = readFileSync(new URL(name, dir), 'utf8');
    if (!/data-new-tag="[a-z-]+"/.test(src)) continue;
    if (!/liveStickers:|setNewClock\(/.test(src)) bombs.push(name);
  }
  assert.deepEqual(bombs, [], 'pass { liveStickers: [version] } to loadBundled, or pin the clock with setNewClock');
});

// #1802: a fresh install shows no stickers for what it shipped with, and only one sticker is on screen.
test('a feature that was already there at install gets no sticker; one that came later still does', () => {
  const now = at(2026, 12, 6, 11);
  assert.equal(m.isNewThing('frameworks', store(), now, '0.10.3'), false, 'installed at 0.10.3');
  assert.equal(m.isNewThing('frameworks', store(), now, '0.12.0'), false, 'installed later');
  assert.equal(m.isNewThing('dev-map', store(), now, '0.10.3'), true, '0.10.9 came after the install');
  assert.equal(m.isNewThing('frameworks', store(), now, null), true, 'unknown install: dates alone decide');
});

test('the starters sticker is gone', () => {
  assert.ok(!m.NEW_IDS.includes('starters'));
});

test('at most one sticker: the newest mounted one owns the slot, and the next takes over when it goes', () => {
  assert.equal(m.newSlotOwner(), null);
  m.holdNewSlot('pocket-apps', true);
  m.holdNewSlot('home-assistant', true);
  m.holdNewSlot('home-assistant', true);
  assert.equal(m.newSlotOwner(), 'pocket-apps', '0.10.3 beats 0.9.21');
  m.holdNewSlot('space-move', true);
  assert.equal(m.newSlotOwner(), 'space-move');
  m.holdNewSlot('space-move', false);
  m.holdNewSlot('pocket-apps', false);
  m.holdNewSlot('home-assistant', false);
  assert.equal(m.newSlotOwner(), 'home-assistant', 'still one of two home-assistant stickers mounted');
  m.holdNewSlot('home-assistant', false);
  assert.equal(m.newSlotOwner(), null);
});
