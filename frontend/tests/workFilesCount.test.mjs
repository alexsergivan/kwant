// a-big-temp-folder-says-so: the Needs you number counts chats with a lot of working files on every page, not only while
// the Inbox is open. The real app in jsdom, with a made-up server.
import assert from 'node:assert/strict';
import test from 'node:test';
import { GB, SPACE, card, cards, channel, json, load, main, mount, part, press, section, settle, srv, stream, thread } from './workFilesPage.mjs';

const m = await load(`
  export { SpaceApp } from './src/App';
  export { loadInbox, inboxStore } from './src/inboxStore';
`);
const h = (...a) => m.createElement(...a);

const noop = () => {};
async function app(initialView) {
  const space = { id: SPACE, name: 'Default', icon: 'x', color: 'amber', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 1, unread: 0 } };
  const page = await mount(h(m.SpaceApp, { space, spaces: [space], initialView, initialTarget: initialView ? null : { botId: 'nova' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop }));
  await m.loadInbox();
  await settle(40);
  return page.host;
}
const pill = (host) => host.querySelector('[data-needs-you-row] [data-inbox-pill]')?.textContent ?? null;
const send = async (event) => {
  stream.onmessage({ data: JSON.stringify(event) });
  await settle(40);
};
const changed = (space_id = SPACE) => send({ type: 'work_files', data: { space_id } });

test('with the Inbox closed the sidebar counts the rows, and follows the server’s event', async () => {
  srv.rows = [thread(), channel(), main({ state: 'waiting' })];
  const host = await app(null);
  assert.ok(!host.querySelector('[data-inbox-new]'), 'the Inbox is closed');
  assert.equal(pill(host), '2');
  srv.rows = [thread()];
  await changed('another_space');
  assert.equal(pill(host), '2', 'not this space’s event');
  await changed();
  assert.equal(pill(host), '1');
  srv.rows = [];
  await changed();
  assert.equal(pill(host), null);
});

test('after the connection dropped the list is read again', async () => {
  const host = await app(null);
  assert.equal(pill(host), null);
  srv.rows = [thread()];
  const first = stream;
  first.onopen(new Event('open'));
  first.onerror(new Event('error'));
  for (const until = Date.now() + 20_000; stream === first; ) {
    assert.ok(Date.now() < until, 'the app never connected again');
    await settle();
  }
  assert.equal(pill(host), null, 'not before it is connected');
  stream.onopen(new Event('open'));
  await settle(40);
  assert.equal(pill(host), '1');
});

test('on the Inbox the row is counted once, stands after the budgets, and a press during a turn drops the number', async () => {
  srv.rows = [thread()];
  const host = await app({ kind: 'inbox', tab: 'new' });
  assert.equal(cards(host).length, 1);
  assert.equal(part(card(host), 'row-name'), 'Nova · Weekly report', 'with the app’s own names');
  assert.equal(pill(host), '1');
  srv.answer = () => ((srv.rows = [thread({ state: 'waiting' })]), json({ result: 'waiting', size: 12.8 * GB, free: 40 * GB }));
  await press(card(host));
  await settle(40);
  assert.equal(pill(host), null);
  assert.equal(part(card(host), 'row-status'), 'Waiting for Nova to finish');
  srv.rows = [];
  await changed();
  assert.ok(!section(host), 'cleared after the turn');
});

test('the last row goes by itself with the focus in it, and nothing else is in the list: the focus goes to the page’s title', async () => {
  for (const row of [thread(), thread({ state: 'waiting' })]) {
    srv.rows = [row];
    const host = await app({ kind: 'inbox', tab: 'new' });
    assert.ok(!document.getElementById('inbox-needs'), 'an empty list has no heading');
    card(host).querySelector(row.state === 'open' ? 'button' : '[data-row-status]').focus();
    assert.ok(card(host).contains(document.activeElement));
    srv.rows = [];
    await changed();
    assert.ok(!section(host));
    const title = host.querySelector('[data-page-header] h1');
    assert.equal(title.textContent, 'Needs you');
    assert.ok(document.activeElement === title);
    host.remove();
  }
});
