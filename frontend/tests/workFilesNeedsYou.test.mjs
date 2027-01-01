// a-big-temp-folder-says-so (autonomy/a-big-temp-folder-says-so, Mira's words.md): a chat whose working files take up a
// lot of space, or fill a nearly full disk, is a Needs you row with one button. The words are hers, letter for letter.
import assert from 'node:assert/strict';
import test from 'node:test';
import { DISK, GB, LIST, NAMES, SPACE, button, card, cards, channel, json, load, main, mount, part, press, section, settle, srv, thread } from './workFilesPage.mjs';

const m = await load(`export { WorkFilesNeedsYou } from './src/components/WorkFilesNeedsYou';`);
const h = (...a) => m.createElement(...a);

/** The Inbox's part of the page, with the heading a focus goes back to. `count()` is what it reports for the number. */
async function inbox(...rows) {
  if (rows.length) srv.rows = rows;
  await m.workFilesStore.show(SPACE);
  let n = 0;
  const page = await mount(h('div', null, h('h3', { id: 'inbox-needs' }, 'Needs you'), h(m.WorkFilesNeedsYou, { spaceId: SPACE, names: NAMES, onWaiting: (x) => (n = x) })));
  return { ...page, count: () => n };
}
const said = (el) => el.querySelector('[role="status"]').textContent;
/** An answer the test gives when it wants. */
function held() {
  let give;
  const p = new Promise((r) => (give = r));
  srv.answer = () => p;
  return async (b, status) => (give(b instanceof Response ? b : json(b, status)), settle());
}
/** A press that is answered so, with the list the server has after it. */
async function pressed(row, answer, after = []) {
  const page = await inbox(row);
  srv.answer = () => {
    srv.rows = after;
    if (answer instanceof Error) throw answer;
    return answer instanceof Response ? answer : json(answer);
  };
  await press(card(page.host, row.chat));
  return { ...page, row: card(page.host, row.chat) };
}

// ── Section 3: the row ──

const loss = (Who, who) => `${Who} downloaded or made these while working. If you clear them, ${who} may have to do some of that again. Your own files and files shared in this chat stay.`;
const LOSS = { bot: loss('Nova', 'Nova'), channel: loss('The bots', 'the bots'), gone: loss('A bot', 'a bot') };
for (const [what, row, name, whose, below] of [
  ['a thread', thread(), 'Nova · Weekly report', 'Nova’s', LOSS.bot],
  ['a main chat', main(), 'Nova · Main chat', 'Nova’s', LOSS.bot],
  ['a channel', channel(), '#general', 'The bots’', LOSS.channel],
  ['a thread whose bot is gone', thread({ kwant_id: null }), 'Weekly report', 'A bot’s', LOSS.gone],
]) {
  test(`${what}: a big folder, and a disk that is almost full`, async () => {
    const { host, count } = await inbox(row);
    let el = card(host, row.chat);
    assert.equal(part(el, 'row-name'), name);
    assert.equal(el.querySelector('[data-row-name]').title, name);
    assert.equal(part(el, 'row-status'), 'Taking up a lot of space');
    assert.equal(part(el, 'row-sentence'), `${whose} working files from this chat take up 12.8 GB.`);
    assert.equal(part(el, 'work-files-loss'), below);
    assert.equal(button(el).textContent, 'Clear working files');
    assert.equal(!!el.querySelector('.lucide-hard-drive'), row.kind === 'channel', 'a channel has the disk tile, a bot its avatar');
    srv.rows = [{ ...row, ...DISK }];
    await m.workFilesStore.refresh();
    await settle();
    el = card(host, row.chat);
    assert.equal(part(el, 'row-status'), 'Disk almost full');
    assert.equal(part(el, 'row-sentence'), `kwant has only 3.2 GB of disk space left. ${whose} working files from this chat take up 4.1 GB.`);
    assert.equal(part(el, 'work-files-loss'), below);
    assert.equal(button(el).textContent, 'Clear working files');
    assert.equal(count(), 1);
    assert.ok(section(host).hasAttribute('data-needs-you'));
    assert.equal(section(host).querySelector('h3').textContent, 'Needs you: working files');
  });
}

test('with less than 100 MB free, 0 too, kwant has no disk space left', async () => {
  for (const [free, first] of [[0, 'kwant has no disk space left.'], [99_999_999, 'kwant has no disk space left.'], [100_000_000, 'kwant has only 100 MB of disk space left.']]) {
    const { host, unmount } = await inbox(thread({ ...DISK, size: GB, free }));
    assert.equal(part(card(host), 'row-sentence'), `${first} Nova’s working files from this chat take up 1 GB.`);
    unmount();
  }
});

test('several chats: the largest first, and two rows don’t sound the same', async () => {
  const { host, count } = await inbox(main({ size: 6 * GB }), channel({ size: 9 * GB }), thread());
  assert.deepEqual(cards(host).map((c) => c.dataset.workFiles), ['t1', 'ch1', 'nova']);
  assert.equal(count(), 3);
  const heard = cards(host).map((c) => button(c).getAttribute('aria-describedby').split(' ').map((id) => document.getElementById(id).textContent).join(' '));
  assert.deepEqual(heard, [
    'Nova · Weekly report Nova’s working files from this chat take up 12.8 GB.',
    '#general The bots’ working files from this chat take up 9 GB.',
    'Nova · Main chat Nova’s working files from this chat take up 6 GB.',
  ]);
});

test('no rows, an older server, or something that isn’t a list: nothing at all', async () => {
  for (const list of [() => json({ rows: [] }), () => json({ error: 'not found' }, 404), () => json([]), () => new Response('<html>'), () => json({ rows: [null, { chat: 't1' }, thread({ size: '12' }), thread({ case: 'other' })] })]) {
    srv.list = list;
    const { host, unmount, count } = await inbox();
    assert.ok(!section(host));
    assert.equal(count(), 0);
    unmount();
  }
});

// ── Section 4: after pressing ──

test('while it runs the button says Clearing…, keeps the focus and takes no second press, and the row no longer counts', async () => {
  const { host, count } = await inbox(thread());
  const answer = held();
  await press(card(host));
  assert.deepEqual(srv.presses, [`POST ${LIST}/t1/clear`]);
  const b = button(card(host));
  assert.equal(b.textContent, 'Clearing…');
  assert.equal(b.getAttribute('aria-disabled'), 'true');
  assert.ok(document.activeElement === b);
  assert.ok(!card(host).querySelector('.animate-spin'), 'no spinner');
  assert.equal(count(), 0);
  b.click();
  await settle();
  assert.equal(srv.presses.length, 1);
  // The server drops the row before it answers: it stays until the answer says what happened.
  srv.rows = [];
  await m.workFilesStore.refresh();
  await settle();
  assert.equal(button(card(host)).textContent, 'Clearing…');
  await answer({ result: 'cleared', size: 12.9 * GB, free: 52 * GB });
  assert.equal(part(card(host), 'row-status'), 'Cleared 12.9 GB');
});

const FREED = { result: 'cleared', size: 4.4 * GB };
for (const [what, row, answer, status, sentence, icon] of [
  ['cleared, a big folder', thread(), { result: 'cleared', size: 13.1 * GB, free: 53 * GB }, 'Cleared 13.1 GB', 'The chat is still there, with the files shared in it.', 'check'],
  ['cleared, and the disk has space again', thread(DISK), { ...FREED, free: 7.6 * GB }, 'Cleared 4.4 GB', 'kwant now has 7.6 GB of disk space left.', 'check'],
  ['cleared, exactly 5 GB free', thread(DISK), { ...FREED, free: 5 * GB }, 'Cleared 4.4 GB', 'kwant now has 5 GB of disk space left.', 'check'],
  ['cleared, and the disk is still almost full', channel(DISK), { ...FREED, free: 4.2 * GB }, 'Cleared 4.4 GB', 'kwant still has only 4.2 GB of disk space left.', 'check'],
  ['cleared, and the disk is still full', thread(DISK), { ...FREED, free: 0 }, 'Cleared 4.4 GB', 'kwant still has no disk space left.', 'check'],
  ['already empty', thread(), { result: 'empty', size: 0, free: 53 * GB }, 'Already cleared', null, 'check'],
  ['a turn is running, one bot', thread(), { result: 'waiting', size: 12.8 * GB, free: 40 * GB }, 'Waiting for Nova to finish', 'Nova may still need these files, so kwant clears them right after.', 'clock'],
  ['a turn is running, a channel', channel(), { result: 'waiting', size: 12.8 * GB, free: 40 * GB }, 'Waiting for the bots to finish', 'The bots may still need these files, so kwant clears them right after.', 'clock'],
  ['a turn is running, the bot is gone', thread({ kwant_id: null }), { result: 'waiting', size: 12.8 * GB, free: 40 * GB }, 'Waiting for a bot to finish', 'A bot may still need these files, so kwant clears them right after.', 'clock'],
]) {
  test(`${what}: its line and sentence, said once, the focus on it, and it stops counting`, async () => {
    const waiting = answer.result === 'waiting';
    const p = await pressed(row, answer, waiting ? [{ ...row, state: 'waiting' }] : []);
    assert.equal(part(p.row, 'row-status'), status);
    assert.equal(part(p.row, 'row-sentence'), sentence);
    assert.ok(p.row.querySelector(`[data-row-status] .lucide-${icon}`));
    assert.ok(part(p.row, 'row-name'), 'the chat’s name stays');
    assert.equal(part(p.row, 'work-files-loss'), null);
    assert.ok(!button(p.row));
    assert.equal(said(p.row), [`${status}.`, sentence].filter(Boolean).join(' '));
    assert.equal(p.row.querySelectorAll('[role]').length, 1, 'the visible lines have no role');
    assert.ok(document.activeElement === p.row.querySelector('[data-row-status]'));
    assert.equal(p.count(), 0);
    assert.ok(!section(p.host).hasAttribute('data-needs-you'), 'the all-clear line can come back');
  });
}

test('the line that is announced is there from the start, empty', async () => {
  const { host } = await inbox(thread());
  const line = card(host).querySelector('[role="status"]');
  assert.equal(line.textContent, '');
  srv.answer = () => ((srv.rows = []), json({ result: 'empty', size: 0, free: 0 }));
  await press(card(host));
  assert.ok(card(host).querySelector('[role="status"]') === line);
});

test('one of two rows cleared: the other still counts, and no row changes places', async () => {
  const { host, count } = await inbox(thread(), channel({ size: 9 * GB }));
  srv.answer = () => ((srv.rows = [channel({ size: 30 * GB })]), json({ result: 'cleared', size: 2 * GB, free: 50 * GB }));
  await press(card(host));
  assert.deepEqual(cards(host).map((c) => c.dataset.workFiles), ['t1', 'ch1']);
  assert.equal(count(), 1);
  assert.ok(section(host).hasAttribute('data-needs-you'));
});

test('cleared stays for this visit and is gone on the next; waiting is still there until it is cleared', async () => {
  let p = await pressed(thread(), { result: 'cleared', size: 12.8 * GB, free: 53 * GB });
  await m.workFilesStore.refresh();
  await settle();
  assert.equal(part(card(p.host), 'row-status'), 'Cleared 12.8 GB', 'a new list doesn’t take it away');
  p.unmount();
  await settle();
  p = await inbox();
  assert.ok(!section(p.host));
  p.unmount();
  p = await pressed(thread(), { result: 'waiting', size: 0, free: 0 }, [thread({ state: 'waiting' })]);
  p.unmount();
  await settle();
  p = await inbox();
  assert.equal(part(card(p.host), 'row-status'), 'Waiting for Nova to finish');
  assert.equal(p.count(), 0);
  assert.equal(said(card(p.host)), '', 'found so: not announced');
  srv.rows = [];
  await m.workFilesStore.refresh();
  await settle();
  assert.ok(!section(p.host));
});

test('a cleared chat that fills up again is a new row', async () => {
  const p = await pressed(thread(), { result: 'cleared', size: 12.8 * GB, free: 53 * GB });
  srv.rows = [thread({ size: 5.5 * GB })];
  await m.workFilesStore.refresh();
  await settle();
  assert.equal(part(card(p.host), 'row-sentence'), 'Nova’s working files from this chat take up 5.5 GB.');
  assert.equal(p.count(), 1);
});

test('a list that was read before the answer doesn’t bring the row back', async () => {
  const { host } = await inbox(thread());
  const answer = held();
  await press(card(host));
  let late;
  srv.list = () => new Promise((r) => (late = r));
  void m.workFilesStore.refresh();
  await settle();
  const old = late;
  srv.list = null;
  srv.rows = [];
  await answer({ result: 'cleared', size: 12.8 * GB, free: 53 * GB });
  old(json({ rows: [thread()] }));
  await settle();
  assert.equal(part(card(host), 'row-status'), 'Cleared 12.8 GB');
});

test('a row that goes by itself with the focus in it hands the focus to the heading; without it the focus stays', async () => {
  const { host } = await inbox(thread(), channel({ size: 9 * GB }));
  button(card(host)).focus();
  srv.rows = [thread()];
  await m.workFilesStore.refresh();
  await settle();
  assert.ok(document.activeElement === button(card(host)), 'the other row went');
  srv.rows = [];
  await m.workFilesStore.refresh();
  await settle();
  assert.ok(!section(host));
  assert.equal(document.activeElement.id, 'inbox-needs');
});

// ── Section 5: when clearing failed ──

const LEFT = 'That didn’t work, so some or all of these files are still there. Try again in a minute.';
const SILENT = 'kwant didn’t answer. Try again in a minute.';
const drive = (who) => `There’s a drive connected among these files, so kwant deleted nothing. Ask ${who} to disconnect it, then try again.`;
for (const [what, row, answer, line, size] of [
  ['some of it is still there', thread(), { result: 'left', size: 3.3 * GB, free: 49 * GB }, LEFT, '3.3 GB'],
  ['a drive, one bot', main(), { result: 'drive', size: 13 * GB, free: 40 * GB }, drive('Nova'), '13 GB'],
  ['a drive, a channel', channel(), { result: 'drive', size: 13 * GB, free: 40 * GB }, drive('a bot in this chat'), '13 GB'],
  ['a drive, the bot is gone', thread({ kwant_id: null }), { result: 'drive', size: 13 * GB, free: 40 * GB }, drive('a bot'), '13 GB'],
  ['kwant said no', thread(), json({ error: 'boom' }, 500), LEFT, '12.8 GB'],
  ['no connection', thread(), new TypeError('Failed to fetch'), SILENT, '12.8 GB'],
  ['a gateway in between', thread(), new Response('<html>Bad gateway', { status: 502 }), SILENT, '12.8 GB'],
  ['something else answered', thread(), new Response('<html>Sign in to the Wi-Fi'), SILENT, '12.8 GB'],
]) {
  test(`failed, ${what}: the row stays with its size and counts, says why, and Try again works`, async () => {
    const kept = [{ ...row, size: answer.size ?? row.size }];
    const p = await pressed(row, answer, kept);
    assert.equal(part(p.row, 'work-files-error'), line);
    assert.equal(p.row.querySelector('[data-work-files-error]').getAttribute('role'), 'alert');
    assert.ok(part(p.row, 'row-sentence').endsWith(`working files from this chat take up ${size}.`));
    assert.equal(part(p.row, 'row-status'), 'Taking up a lot of space');
    assert.ok(part(p.row, 'work-files-loss'));
    assert.equal(button(p.row).textContent, 'Try again');
    assert.ok(button(p.row).querySelector('.lucide-rotate-ccw'));
    assert.ok(document.activeElement === button(p.row), 'the focus stays on the button');
    assert.equal(p.count(), 1);
    assert.ok(section(p.host).hasAttribute('data-needs-you'));
    const next = held();
    await press(p.row);
    assert.equal(srv.presses.length, 2);
    assert.equal(button(p.row).textContent, 'Clearing…');
    assert.equal(part(p.row, 'work-files-error'), null);
    srv.rows = [];
    await next({ result: 'cleared', size: 3.3 * GB, free: 52 * GB });
    assert.equal(part(p.row, 'row-status'), 'Cleared 3.3 GB');
  });
}

for (const [failed, line] of [['left', LEFT], ['drive', drive('Nova')]]) {
  test(`failed after waiting for the turn (${failed}): the row comes back with why, and counts again`, async () => {
    const p = await pressed(thread(), { result: 'waiting', size: 0, free: 0 }, [thread({ state: 'waiting' })]);
    srv.rows = [thread({ size: 7 * GB, failed })];
    await m.workFilesStore.refresh();
    await settle();
    assert.equal(part(p.row, 'work-files-error'), line);
    assert.equal(part(p.row, 'row-sentence'), 'Nova’s working files from this chat take up 7 GB.');
    assert.equal(button(p.row).textContent, 'Try again');
    assert.equal(said(p.row), '');
    assert.equal(p.count(), 1);
    srv.answer = () => ((srv.rows = []), json({ result: 'empty', size: 0, free: 0 }));
    await press(p.row);
    assert.equal(said(p.row), 'Already cleared.');
  });
}

test('the Inbox closes while it clears: a failure is there on the next visit, a success isn’t', async () => {
  for (const [body, rows, line] of [[{ result: 'drive', size: 12.8 * GB, free: 40 * GB }, [thread()], drive('Nova')], [{ result: 'cleared', size: 12.8 * GB, free: 53 * GB }, [], null]]) {
    const p = await inbox(thread());
    const answer = held();
    await press(card(p.host));
    p.unmount();
    assert.equal(m.workFilesStore.waiting(SPACE), 0);
    srv.rows = rows;
    await answer(body);
    assert.equal(m.workFilesStore.waiting(SPACE), rows.length);
    const { host, unmount } = await inbox();
    assert.equal(card(host) && part(card(host), 'work-files-error'), line);
    unmount();
  }
});

test('an answer that comes after a switch to another space changes nothing there', async () => {
  const p = await inbox(thread());
  const answer = held();
  await press(card(p.host));
  p.unmount();
  srv.rows = [thread(), channel()];
  await m.workFilesStore.show(null);
  await m.workFilesStore.show(SPACE);
  await answer({ result: 'drive', size: 1 * GB, free: 1 * GB });
  assert.equal(m.workFilesStore.waiting('another'), 0);
  assert.deepEqual(m.workFilesStore.items(SPACE).map((i) => i.failure), [null, null]);
});
