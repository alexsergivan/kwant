// screen-control-s4a: the states of "Let bots see and use this Mac's screen", as words, chips and switch, without a
// browser. The answers are GET /api/screen's (server branch #2236).
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  import * as s from './src/screenControl';
  export const model = s;
  export { appSettingsPageForRow } from './src/nav';
`).catch(() => null); // no such module: each test fails by its own name
const s = m?.model;

const answer = (over = {}) => ({
  available: true,
  reason: null,
  os: null,
  enabled: true,
  bots_on: [],
  ...over,
  helper: { state: 'ready', got_mb: 12, total_mb: 12, error: null, ...over.helper },
  permissions: { accessibility: 'granted', screen_recording: 'granted', ...over.permissions },
});
const row = (over, pending) => s.rowView(s.parseScreen(answer(over)), pending);
const none = { accessibility: 'missing', screen_recording: 'missing' };

test('every state gives its chip, its line and its switch', () => {
  const cases = [
    ['off', { enabled: false, permissions: none }, null, null, null, true, false],
    ['checking', { enabled: false }, true, 'Checking…', null, true, true],
    ['getting', { helper: { state: 'downloading', got_mb: 4.1 } }, null, 'Getting ready', null, true, true],
    ['failed', { helper: { state: 'failed', error: 'checksum' } }, null, null, 'The download didn’t match its check, so nothing was installed.', true, true],
    ['failed', { helper: { state: 'failed', error: 'network' } }, null, null, 'kwant couldn’t reach the download. Check your connection.', true, true],
    ['failed', { helper: { state: 'failed', error: 'disk' } }, null, null, 'kwant couldn’t save it on this Mac. Check that there’s free space.', true, true],
    ['needs', { permissions: none }, null, 'Needs 2 permissions', null, true, true],
    ['needs', { permissions: { screen_recording: 'denied' } }, null, 'Needs 1 permission', null, true, true],
    ['ready', {}, null, 'Ready', 'Accessibility and Screen Recording are allowed.', true, true],
    ['ready', { bots_on: ['a', 'b'] }, null, 'Ready', 'Accessibility and Screen Recording are allowed.', true, true],
    ['vm', { available: false, reason: 'vm' }, null, null, 'Unavailable in VM mode. Choose Local computer above to turn it on.', false, false],
    ['not_mac', { available: false, reason: 'not_mac', os: 'linux' }, null, null, 'Unavailable: kwant is running on Linux here, and this needs kwant on a Mac.', false, false],
    ['not_mac', { available: false, reason: 'not_mac', os: 'windows' }, null, null, 'Unavailable: kwant is running on Windows here, and this needs kwant on a Mac.', false, false],
    ['not_mac', { available: false, reason: 'not_mac' }, null, null, 'Unavailable: this needs kwant on a Mac.', false, false],
  ];
  for (const [kind, over, pending, chip, line, enabled, checked] of cases) {
    const got = row(over, pending);
    assert.deepEqual([got.kind, got.chip?.label ?? null, got.line, !got.disabled, got.checked], [kind, chip, line, enabled, checked], JSON.stringify(over));
  }
});

test('turning it off shows off at once, whatever the Mac still misses', () => {
  assert.deepEqual([row({ permissions: none }, false).kind, row({ permissions: none }, false).checked], ['off', false]);
});

test('a helper that was removed while the switch is on says so', () => {
  assert.equal(row({ helper: { state: 'none' } }).kind, 'gone');
});

test('anything but the right shape is no state at all', () => {
  assert.ok(s.parseScreen(answer()));
  for (const bad of [null, undefined, [], 'x', {}, { ...answer(), enabled: 'true' }, { ...answer(), helper: null }, { ...answer(), bots_on: {} }, answer({ helper: { state: 'soon' } }), answer({ permissions: { accessibility: 'maybe' } })])
    assert.equal(s.parseScreen(bad), null, JSON.stringify(bad));
});

test('the download says how much is in, and nothing while the size is unknown', () => {
  const fig = (helper) => s.downloadFigure(s.parseScreen(answer({ helper: { state: 'downloading', ...helper } })).helper);
  assert.equal(fig({ got_mb: 4.1, total_mb: 12 }), '4.1 of 12 MB');
  assert.equal(fig({ got_mb: 4.1, total_mb: null }), null);
});

test('who can use it: names from this space, the rest as a count', () => {
  const bots = [{ id: 'm', name: 'Mia' }, { id: 'a', name: 'Ada' }, { id: 'k', name: 'Kai' }, { id: 'z', name: 'Zoe' }];
  const line = (ids) => s.botsLine(ids, bots)?.text ?? null;
  assert.equal(line([]), null);
  assert.equal(line(['m']), 'On for 1 bot: Mia.');
  assert.equal(line(['m', 'a']), 'On for 2 bots: Mia and Ada.');
  assert.equal(line(['m', 'a', 'k', 'z', 'q']), 'On for 5 bots: Mia, Ada, Kai and 2 more.');
  assert.equal(line(['m', 'q']), 'On for 2 bots: Mia and 1 more.');
  assert.equal(line(['q']), 'On for 1 bot in another space.');
  assert.equal(line(['q', 'r']), 'On for 2 bots in other spaces.');
});

test('the live region speaks when the count or the state changes, never on the first look or per download step', () => {
  const v = (over) => s.parseScreen(answer(over));
  assert.equal(s.screenNews(null, v()), null);
  assert.equal(s.screenNews(v({ permissions: none }), v({ permissions: { accessibility: 'missing' } })), 'macOS permissions: 1 of 2 allowed.');
  assert.equal(s.screenNews(v({ permissions: none }), v()), 'Ready. Accessibility and Screen Recording are allowed.');
  assert.equal(s.screenNews(v({ helper: { state: 'downloading', got_mb: 1 } }), v({ helper: { state: 'downloading', got_mb: 2 } })), null);
});

test('the tools row: its line, its link and its switch in every case', () => {
  const tool = (over, on, free = false) => s.toolsRowView(over && s.parseScreen(answer(over)), on, free);
  const normal = { sub: 'Sees everything on your screen. Clicks and types after you allow.', warn: false, link: false, disabled: false };
  assert.deepEqual(tool({}, false), normal);
  assert.deepEqual(tool({}, true), normal);
  assert.deepEqual(tool({ permissions: none }, false), normal, 'not ready matters only to a bot that has it on');
  assert.deepEqual(tool({ enabled: false }, true), { sub: 'Off for every bot in Settings › General › Computer.', warn: false, link: true, disabled: true });
  assert.deepEqual(tool({ permissions: none }, true), { sub: 'Needs 2 macOS permissions in Settings › General › Computer.', warn: true, link: true, disabled: false });
  assert.equal(tool({ permissions: { accessibility: 'denied' } }, true).sub, 'Needs 1 macOS permission in Settings › General › Computer.');
  assert.equal(tool({ helper: { state: 'failed', error: 'disk' } }, true).sub, 'Needs the screen helper. Get it in Settings › General › Computer.');
  assert.equal(tool({ helper: { state: 'none' } }, true).sub, 'Needs the screen helper. Get it in Settings › General › Computer.');
  assert.equal(tool({}, true, true).sub, 'Sees everything on your screen without asking (approvals off). Clicks and typing still ask you.');
  for (const reason of ['vm', 'not_mac']) assert.equal(tool({ available: false, reason }, true), null);
  assert.equal(tool(null, true), null);
});

test('the row belongs to the General page, so a link to it opens there', () => {
  assert.equal(s.SCREEN_LABEL, 'Let bots see and use this Mac’s screen');
  assert.equal(m.appSettingsPageForRow('screen-control'), 'general');
});
