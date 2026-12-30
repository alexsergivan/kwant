// The open chat while the live stream isn't open: what is read, and when a read is left out.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const { readWithoutLive } = await loadBundled(`export { readWithoutLive } from './src/withoutLive';`);

function chat({ busy = false } = {}) {
  const c = { busy, sending: false, now: 0, log: [], onTurns: () => {}, onChat: () => {} };
  c.live = readWithoutLive({
    clock: () => c.now,
    busy: () => c.busy,
    sending: () => c.sending,
    readChat: async () => { c.log.push('chat'); await c.onChat(); },
    readTurns: async () => { c.log.push('turns'); await c.onTurns(); },
    readCards: async () => { c.log.push('cards'); await c.onTurns(); },
  });
  c.next = async () => {
    c.log.length = 0;
    await c.live.read();
    return c.log.join(' ');
  };
  return c;
}

test('While a reply runs, every read takes the chat', async () => {
  const c = chat({ busy: true });
  assert.equal(await c.next(), 'chat cards');
  assert.equal(await c.next(), 'chat turns');
  assert.equal(await c.next(), 'chat turns');
  assert.equal(await c.next(), 'chat cards');
});

test('A quiet chat is read every third time', async () => {
  const c = chat();
  assert.equal(await c.next(), 'chat cards');
  assert.equal(await c.next(), 'turns');
  assert.equal(await c.next(), 'turns');
  assert.equal(await c.next(), 'chat cards');
});

test('Read once a minute only, a quiet chat is read every time, so a short reply is not missed', async () => {
  const c = chat();
  for (let i = 0; i < 4; i++) {
    c.now += 60_000;
    assert.equal(await c.next(), 'chat cards');
  }
  c.now += 5000;
  assert.equal(await c.next(), 'turns');
});

test('The reply ended during the read: the chat is read once more, so the reply shows at once', async () => {
  const c = chat({ busy: true });
  await c.next();
  c.onTurns = () => { c.busy = false; };
  assert.equal(await c.next(), 'chat turns chat');
});

test('A message on its way: nothing is read, and not after the turns either', async () => {
  const c = chat({ busy: true });
  c.sending = true;
  assert.equal(await c.next(), '');
  c.sending = false;
  c.onTurns = () => { c.busy = false; c.sending = true; };
  assert.equal(await c.next(), 'chat cards');
});

test('A slow read is never doubled, and a failed one does not stop the next', async () => {
  const c = chat({ busy: true });
  let go;
  c.onChat = () => new Promise((r) => (go = r));
  const first = c.live.read();
  assert.equal(c.live.reading(), true);
  await c.live.read();
  assert.deepEqual(c.log, ['chat']);
  c.onChat = () => {};
  go();
  await first;
  assert.equal(c.live.reading(), false);
  c.onTurns = () => { throw new Error('HTTP 502'); };
  await c.next();
  assert.equal(c.live.reading(), false);
  c.onTurns = () => {};
  assert.equal(await c.next(), 'chat turns');
});
