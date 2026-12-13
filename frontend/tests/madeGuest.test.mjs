// pa12 P2: the ready-made blocks of a "Make your own" pocket (autonomy/pocket-apps/pa12/P2/brief.md, blocks.md). The
// view mapping (junk dropped, a count stays a count), every block on the phone, the big screen and the host remote from
// the fake box's two section-1 examples, hostile guest text drawn as text, the actions each block sends, and that no
// view the fake box gives a phone or a screen carries a secret before the reveal. The browser half is guest/e2e/made.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { readFileSync, readdirSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';
import { MadeBox, madeScenes } from '../guest/fake/made.mjs';

const dom = new JSDOM('<!doctype html><html><body><div id="app"></div></body></html>', { url: 'http://localhost/p/made-shelf', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'SVGElement']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { madeFrom, blockFrom, secondsLeft, clock, MAX_BLOCKS } from './guest/src/made/view';
  export { drawBlocks, stepBar, newUi } from './guest/src/made/blocks';
  export { MadeApp } from './guest/src/made/app';
`);

const SURFACE = { '': 'phone', 'screen-': 'screen', 'remote-': 'remote' };
const env = (pre, scene) => new MadeBox(`${pre}made-${scene}`).env(true);
const viewOf = (pre, scene) => m.madeFrom(env(pre, scene)).view;

/** Draws one surface of a scene into a fresh section; `sent` collects what the blocks send. */
// The clock is read after the box is built: the box stamps its timer's ends_at, so a clock read first could run a
// millisecond behind it and round 0:22 up to 0:23 on a slow runner.
function draw(pre, scene, { now, reply = null } = {}) {
  const v = viewOf(pre, scene);
  now ??= Date.now();
  const sent = [];
  const ui = m.newUi(() => {});
  const c = { v, surface: SURFACE[pre], send: async (name, body) => (sent.push({ name, body }), reply), ui, now, skew: 0 };
  const root = document.createElement('div');
  root.append(...(pre === 'remote-' ? [m.stepBar(c)].filter(Boolean) : []), ...m.drawBlocks(c));
  return { root, v, sent, ui, text: root.textContent.replace(/\s+/g, ' ') };
}
const types = (root) => [...root.querySelectorAll('[data-block]')].map((e) => e.dataset.block);
const settle = () => new Promise((r) => setTimeout(r, 0));

test('view: a made state maps; another kit, junk and unknown blocks are dropped', () => {
  assert.equal(m.madeFrom(null), undefined);
  assert.equal(m.madeFrom({ ...env('', 'shelf'), pocket: { kit: 'quiz' } }), undefined);
  const e = env('', 'shelf');
  e.view.app.blocks = [{ type: 'say', text: 'Hi' }, { type: 'script', src: 'x.js' }, { type: 'form', into: 'Bad Name', fields: [{ name: 'a', type: 'text' }] }, { type: 'board', from: 'shelf' }, null, 7];
  e.view.collections.junk = { rows: 'no' };
  e.view.collections.Bad = { count: 3 };
  e.view.collections.neg = { count: -1 };
  const v = m.madeFrom(e).view;
  assert.deepEqual(v.blocks.map((b) => b.type), ['say']);
  assert.deepEqual(Object.keys(v.collections).sort(), ['picks', 'shelf'], 'rows that are not a list, a bad name and a negative count are dropped');
  assert.equal(m.madeFrom(env('', 'shelf')).version, 1);
  assert.equal(m.blockFrom({ type: 'form', into: 'x', fields: [{ name: 'c', type: 'choice', of: ['only one'] }] }), undefined, 'a choice needs two options');
  const many = env('', 'shelf');
  many.view.app.blocks = Array.from({ length: 40 }, () => ({ type: 'turn' }));
  assert.equal(m.madeFrom(many).view.blocks.length, m.MAX_BLOCKS);
});

test('view: a `mine` collection reaches the screen and the remote as a count only, the phone as its own rows', () => {
  const phone = viewOf('', 'opening');
  assert.deepEqual(phone.collections.guesses.rows.map((r) => r.values.text), ['Moby-Dick']);
  assert.ok(phone.collections.guesses.rows.every((r) => r.mine));
  for (const pre of ['screen-', 'remote-']) {
    const v = viewOf(pre, 'opening');
    assert.equal(v.collections.guesses.rows, undefined, pre);
    assert.equal(v.collections.guesses.count, 3, pre);
  }
  // The fake box never puts another guest's `mine` row, or a secret before the reveal, in any serialized view.
  for (const pre of ['', 'screen-', 'remote-']) {
    const s = JSON.stringify(env(pre, 'opening'));
    assert.doesNotMatch(s, /Robinson Crusoe|Moby Dick"|Ishmael|thirteen/i, pre);
  }
  assert.match(JSON.stringify(env('screen-', 'opening-revealed')), /Call me Ishmael/);
});

test('timer: seconds left on the box clock; a stopped timer shows its stored seconds', () => {
  const t = { ends_at: 100_000, seconds: 30, running: true };
  assert.equal(m.secondsLeft(t, 78_000), 22);
  assert.equal(m.secondsLeft(t, 78_000, 2_000), 20);
  assert.equal(m.secondsLeft(t, 200_000), 0);
  assert.equal(m.secondsLeft({ ends_at: null, seconds: 12, running: false }, 0), 12);
  assert.equal(m.secondsLeft(null, 0), null);
  assert.deepEqual([0, 9, 61, 600].map(m.clock), ['0:00', '0:09', '1:01', '10:00']);
});

test('phone: the shelf draws say, form and board; a vote and an add send the right actions', async () => {
  const d = draw('', 'shelf');
  assert.deepEqual(types(d.root), ['say', 'form', 'board']);
  assert.match(d.text, /Add a book you would swap/);
  // The tally is the box's: 3 for s1, 1 for s3, and the bar beside each.
  const rows = [...d.root.querySelectorAll('.mopt-row')];
  assert.equal(rows.length, 4);
  assert.deepEqual(rows.map((r) => r.querySelector('.mn').textContent), ['3', '0', '1', '0']);
  assert.equal(rows[0].querySelector('button').getAttribute('aria-pressed'), 'true', 'my pick is pressed');
  assert.equal(d.root.querySelectorAll('svg.mbar').length, 4);
  rows[2].querySelector('button').click();
  await settle();
  assert.deepEqual(d.sent.at(-1), { name: 'vote', body: { collection: 'picks', value: 's3' } });
  // The form: typed drafts go out as values; an empty form asks first and sends nothing.
  const form = d.root.querySelector('form');
  form.dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  assert.equal(d.sent.length, 1);
  assert.equal(d.ui.errors.get('b1'), 'Fill in at least one box first.');
  d.ui.drafts.set('b1-title', '  Middlemarch ');
  d.ui.drafts.set('b1-genre', 'novel');
  form.dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  await settle();
  assert.deepEqual(d.sent.at(-1), { name: 'put', body: { collection: 'shelf', values: { title: 'Middlemarch', genre: 'novel' } } });
  assert.equal(d.ui.drafts.has('b1-title'), false, 'a sent draft is cleared');
  // Every input has a label; the choice is a fieldset with a legend.
  for (const i of d.root.querySelectorAll('input:not([type=radio])')) assert.ok(d.root.querySelector(`label[for="${i.id}"]`), i.id);
  assert.equal(d.root.querySelector('fieldset legend').textContent, 'Kind of book');
});

test('phone: a refusal is shown by its block in the box’s words', async () => {
  const d = draw('', 'shelf', { reply: 'This is closed for now.' });
  d.root.querySelector('.mopt-row button').click();
  await settle();
  assert.equal(d.ui.errors.get('b2'), 'This is closed for now.');
});

test('phone: locked lists close the form and the vote; the empty shelf says so', () => {
  const l = draw('', 'shelf-locked');
  assert.equal(l.root.querySelector('form button[type=submit]').textContent, 'Closed for now');
  assert.ok(l.root.querySelector('form button[type=submit]').disabled);
  assert.equal(l.root.querySelectorAll('button.mvote').length, 0, 'no vote buttons while locked');
  const e = draw('', 'shelf-empty');
  assert.match(e.text, /Nothing to vote on yet\./);
});

test('phone: the opening-line game draws every block and sends `answer`', async () => {
  const d = draw('', 'opening');
  assert.deepEqual(types(d.root), ['say', 'timer', 'turn', 'form', 'scores', 'reveal']);
  assert.match(d.text, /Round 1: which book opens like this\?/);
  assert.match(d.root.querySelector('[role=timer]').textContent, /^0:2[12]$/);
  assert.match(d.text, /Your turn/);
  assert.match(d.text, /Then Ana/);
  assert.match(d.text, /Your guess: Moby-Dick/);
  assert.deepEqual([...d.root.querySelectorAll('.mscores li')].map((li) => li.textContent), ['1Ana2', '2You1', '3Ben1', '4Cleo0']);
  assert.match(d.text, /The answers show after the last round\./);
  assert.equal(d.root.querySelectorAll('button').length, 1, 'only the form’s own button: the host’s controls are not on a phone');
  d.ui.drafts.set('b3-text', 'Moby-Dick');
  d.root.querySelector('form').dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  await settle();
  assert.deepEqual(d.sent, [{ name: 'answer', body: { collection: 'guesses', values: { text: 'Moby-Dick' } } }]);
  const r = draw('', 'opening-revealed');
  assert.deepEqual([...r.root.querySelectorAll('.mreveal li')].map((li) => li.textContent), ['Call me Ishmael.', 'It was a bright cold day in April, and the clocks were striking thirteen.']);
  assert.match(r.text, /Ben's turn/);
});

test('screen: blocks draw with no buttons and no inputs; counts for `mine`', () => {
  for (const scene of ['shelf', 'opening', 'opening-revealed']) {
    const d = draw('screen-', scene);
    assert.equal(d.root.querySelectorAll('button, input, form').length, 0, scene);
  }
  const s = draw('screen-', 'shelf');
  assert.deepEqual(types(s.root), ['say', 'board', 'list']);
  assert.match(s.text, /The Left Hand of Darkness · novel/);
  const o = draw('screen-', 'opening');
  assert.deepEqual(types(o.root), ['say', 'timer', 'turn', 'list', 'scores', 'reveal']);
  assert.match(o.text, /3 guesses in/);
  assert.match(o.text, /Mo's turn/);
  assert.doesNotMatch(o.text, /Your turn|You\b/);
});

test('remote: the host’s buttons follow `can`, and write with host actions', async () => {
  const d = draw('remote-', 'opening');
  assert.deepEqual(types(d.root), ['step', 'timer', 'turn', 'form', 'scores', 'reveal']);
  assert.match(d.text, /Step 2 of 4/);
  const labels = [...d.root.querySelectorAll('button')].map((b) => b.textContent);
  assert.deepEqual(labels, ['Next step', 'Stop', 'Next turn', 'Skip', 'Lock', 'Reveal']);
  assert.match(d.text, /3 guesses in/, 'the form block names its count with its own noun');
  for (const b of d.root.querySelectorAll('button')) b.click();
  await settle();
  assert.deepEqual(d.sent.map((s) => s.name), ['step', 'timer_stop', 'turn_next', 'turn_skip', 'lock', 'reveal']);
  assert.deepEqual(d.sent[4].body, { collection: 'guesses' });
  const r = draw('remote-', 'opening-revealed');
  assert.deepEqual([...r.root.querySelectorAll('button')].map((b) => b.textContent), ['Start', 'Next turn', 'Skip', 'Unlock']);
  assert.equal(r.root.querySelectorAll('button.mvote').length, 0);
});

test('headings are the author’s labels, never a collection key; nouns, hidden counts, count-only, own rows', async () => {
  const d = draw('', 'swap', { reply: 'You can add up to 1 here.' });
  const heads = [...d.root.querySelectorAll('.mbh')].map((e) => e.textContent);
  assert.deepEqual(heads, ['On the shelf', 'Vote for the next read', 'Wish list']);
  assert.doesNotMatch(d.text, /\b(shelf|picks|wishes)\b(?! )/);
  // Own row: "You" and Take back; others' rows have neither.
  const mine = d.root.querySelector('.mrow.me');
  assert.match(mine.textContent, /A Wizard of Earthsea.*You.*Take back/);
  assert.equal(d.root.querySelectorAll('.mrow:not(.me) button').length, 0);
  // No tally from the box: no numbers, the counts stay hidden.
  assert.equal(d.root.querySelectorAll('.mn, .mbar').length, 0);
  assert.match(d.text, /The counts are hidden for now\./);
  assert.doesNotMatch(d.text, /votes? in/, 'a phone holds only its own ballot, so it never says how many are in');
  assert.match(draw('screen-', 'swap').text, /4 votes in\. The counts are hidden for now\./);
  assert.match(d.text, /3 wishes in/);
  // A refusal shows under its block, in the box's words.
  d.root.querySelector('[data-block=form] input').value = 'x';
  d.ui.drafts.set('b1-title', 'Ulysses');
  d.root.querySelector('[data-block=form] form').dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  await settle();
  assert.equal(d.ui.errors.get('b1'), 'You can add up to 1 here.');
  // The vote line at 0 and 1, and a closed vote on the phone.
  const v = viewOf('', 'swap');
  const line = (n, locked = false) => {
    const c = { v: { ...v, collections: { ...v.collections, picks: { count: n, locked } } }, surface: locked ? 'phone' : 'screen', send: async () => null, ui: m.newUi(() => {}), now: 0, skew: 0 };
    return m.drawBlocks(c).find((e) => e.dataset.block === 'board').textContent;
  };
  assert.match(line(0), /No votes yet\./);
  assert.match(line(1), /1 vote in\.$|1 vote in\.(?!.*hidden)/);
  assert.match(line(2, true), /Voting is closed\./);
  // The remote's reveal without a `hidden` line speaks to the host.
  assert.match(draw('remote-', 'opening').text, /Hidden until you press Reveal\./);
  // A box `rank` lets equal points share a place.
  const e = env('', 'opening-revealed');
  e.view.scores = [{ player: 'g1', points: 2, rank: 1 }, { player: 'g2', points: 2, rank: 1 }, { player: 'g3', points: 1, rank: 3 }];
  const c = { v: m.madeFrom(e).view, surface: 'phone', send: async () => null, ui: m.newUi(() => {}), now: 0, skew: 0 };
  const sc = m.drawBlocks(c).find((x) => x.dataset.block === 'scores');
  assert.deepEqual([...sc.querySelectorAll('.mrank')].map((x) => x.textContent), ['1', '1', '3']);
});

test('hostile guest text is drawn as text, never as markup', () => {
  for (const pre of ['', 'screen-']) {
    const d = draw(pre, 'hostile');
    assert.equal(d.root.querySelectorAll('img, script, svg:not(.px):not(.mbar)').length, 0, pre);
    assert.match(d.text, /<img src=x onerror=alert\(1\)>/);
  }
});

test('app: an unseated phone joins, then draws; an ended pocket says so; a spent screen link says so', async () => {
  const { startFake } = await import('../guest/fake/server.mjs');
  const f = await startFake({ port: 0, actionDelayMs: 0 });
  const base = `http://127.0.0.1:${f.port}`;
  const appEnv = { fetch: (u, o) => fetch(base + u, o), setTimeout, clearTimeout, setInterval, clearInterval, now: () => Date.now(), location: { pathname: '/p/x', protocol: 'http:', host: `127.0.0.1:${f.port}` } };
  try {
    const root = document.createElement('div');
    const a = new m.MadeApp(root, appEnv, 'made-shelf-join', 'phone');
    await a.start(null);
    assert.equal(root.querySelector('main').dataset.screen, 'join');
    assert.match(root.textContent, /Join the book swap/);
    root.querySelector('#mname').value = 'Mo';
    root.querySelector('#mname').dispatchEvent(new dom.window.Event('input'));
    root.querySelector('form').dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
    for (let i = 0; i < 20 && root.querySelector('main').dataset.screen !== 'live'; i++) await new Promise((r) => setTimeout(r, 20));
    assert.equal(root.querySelector('main').dataset.screen, 'live');
    assert.ok(root.querySelector('[data-block=board]'));
    a.live.stop();
    const e = document.createElement('div');
    const b = new m.MadeApp(e, appEnv, 'made-ended', 'phone');
    await b.start(null);
    assert.equal(e.querySelector('main').dataset.screen, 'ended');
    assert.match(e.textContent, /Thanks for swapping!/);
    b.live.stop();
    const s = document.createElement('div');
    const tv = new m.MadeApp(s, appEnv, 'screen-made-shelf', 'screen', 'used');
    await tv.start(null);
    assert.equal(s.querySelector('main').dataset.screen, 'signed-out');
    assert.match(s.textContent, /This big-screen link was already used/);
    assert.match(s.textContent, /press Big screen on its card in kwant\.\s*Links also stop working 10 minutes after they're made\./);
    const rr = document.createElement('div');
    const rm = new m.MadeApp(rr, appEnv, 'remote-made-shelf', 'remote', 'used');
    await rm.start(null);
    assert.match(rr.textContent, /This link was already used or is too old/);
    assert.match(rr.textContent, /press Open the remote again\. Each link works once, for 10 minutes\./);
  } finally {
    await f.close();
  }
});

test('money: the view maps; a bad total or a zero settle line is dropped, not drawn', () => {
  const v = viewOf('', 'money');
  assert.equal(v.money.total_text, '€45.00');
  assert.deepEqual(v.money.settle.map((l) => [l.from, l.to, l.cents]), [['g1', 'g2', 1500], ['g3', 'g2', 1500]]);
  assert.deepEqual(v.money.my_shares, { c1: 1500 });
  assert.equal(viewOf('screen-', 'money').money.my_shares, null, 'the screen gets no shares of its own');
  const e = env('', 'money');
  e.view.money.settle.push({ from: 'g4', to: 'g2', cents: 0, text: '€0.00' });
  assert.equal(m.madeFrom(e).view.money.settle.length, 2);
  delete e.view.money.total_text;
  assert.equal(m.madeFrom(e).view.money, null);
  assert.deepEqual(v.blocks.map((b) => b.type), ['form', 'money']);
  assert.equal(v.blocks[0].action, 'split_add');
});

test('money: the split_add form sends text, ids and the guest as payer; a refusal goes under its field', async () => {
  const d = draw('', 'money-empty', { reply: 'amount: this app counts money in EUR only, not USD.' });
  assert.match(d.text, /No costs yet/);
  const amount = d.root.querySelector('input[inputmode=decimal]');
  assert.ok(amount, 'the amount is a text input with a decimal keyboard');
  assert.equal(amount.type, 'text');
  assert.equal(d.root.querySelector('.mcur').textContent, 'EUR', 'the currency shows beside the amount');
  assert.match(amount.getAttribute('aria-describedby'), /-cur/);
  // No picker for who paid: the guest is the payer.
  assert.doesNotMatch(d.text, /Paid by/i);
  const people = d.root.querySelector('fieldset.mpeople');
  assert.ok(people, 'the split is a chip picker');
  const boxes = [...people.querySelectorAll('input[type=checkbox]')];
  assert.equal(boxes.length, 4, 'one chip per player');
  assert.match(people.textContent, /\(you\)/);
  d.ui.drafts.set('b0-amount', '$5');
  assert.doesNotMatch(d.text, /Closed for now/);
  document.body.append(d.root);
  boxes[1].click();
  d.root.remove();
  assert.equal(d.ui.drafts.get('b0-split'), 'g2', 'a chip click picks that person');
  d.ui.drafts.set('b0-split', 'g1,g2');
  d.ui.drafts.set('b0-what', 'Taxi');
  d.root.querySelector('form').dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  await settle();
  const sent = d.sent.at(-1);
  assert.equal(sent.name, 'split_add');
  assert.equal(sent.body.amount, '$5', 'the amount goes out as typed text; the box checks it');
  assert.equal(sent.body.paid_by, 'g1');
  assert.deepEqual(sent.body.split, ['g1', 'g2']);
  assert.equal(sent.body.what, 'Taxi');
  assert.equal(sent.body.collection, undefined);
  // The box's 400 line shows under the amount, not as the form's line.
  assert.equal(d.ui.errors.get('b0'), undefined);
  const under = [...d.ui.errors.entries()].find(([k]) => k.endsWith(':amount'));
  assert.ok(under, 'the error sits under the amount field');
  assert.match(under[1], /^This app counts money in EUR only/);
});

// made-money-form-client-id: one client_id per cost draft, kept across failed sends, so the box adds a resent cost once.
test('money: a resent cost keeps its client_id; a new cost after a success gets a new one', async () => {
  const v = viewOf('', 'money-empty');
  const sent = [];
  const replies = ["Couldn't reach the app. Check your connection and try again.", 'amount: write the amount like 12.50.', null, null];
  const ui = m.newUi(() => {});
  const c = { v, surface: 'phone', send: async (name, body) => (sent.push({ name, body }), replies.shift()), ui, now: Date.now(), skew: 0 };
  const submit = () => {
    const root = document.createElement('div');
    root.append(...m.drawBlocks(c));
    root.querySelector('form').dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  };
  ui.drafts.set('b0-amount', '12.50');
  ui.drafts.set('b0-split', 'g1,g2');
  submit();
  await settle();
  const first = sent[0].body.client_id;
  assert.equal(typeof first, 'string', 'a split_add sends a client_id');
  assert.ok(first.length >= 1 && first.length <= 40, 'it fits CLIENT_ID_MAX');
  // A network error, then a refusal for a field: neither added the cost, so both resends carry the same id.
  submit();
  await settle();
  assert.equal(sent[1].body.client_id, first, 'a resend after a failed send keeps the same client_id');
  submit();
  await settle();
  assert.equal(sent[2].body.client_id, first, 'a resend after a field refusal keeps it too');
  assert.equal(ui.drafts.get('b0-amount'), undefined, 'the success cleared the draft');
  ui.drafts.set('b0-amount', '4.00');
  ui.drafts.set('b0-split', 'g1');
  submit();
  await settle();
  assert.equal(typeof sent[3].body.client_id, 'string');
  assert.notEqual(sent[3].body.client_id, first, 'the next cost gets a new client_id');
  assert.equal(sent[3].body.paid_by, 'g1');
});

test('money: the fake box adds a cost once per client_id and guest', () => {
  const box = new MadeBox('made-money-empty');
  const coll = box.spec.actions.split.collection;
  const cost = { amount: '12.50', split: ['g1', 'g2'], paid_by: 'g1', client_id: 'c1abc' };
  assert.equal(box.act('split_add', cost, false).status, 200);
  const again = box.act('split_add', cost, false);
  assert.equal(again.status, 200, 'a resend is fine');
  assert.equal(box.rows[coll].length, 1, 'and adds nothing');
  box.me = 'g2';
  assert.equal(box.act('split_add', { ...cost, paid_by: 'g2' }, false).status, 200);
  assert.equal(box.rows[coll].length, 2, "another guest's same id is their own cost");
  assert.equal(box.act('split_add', { ...cost, client_id: undefined }, false).status, 200);
  assert.equal(box.rows[coll].length, 3, 'no client_id is a plain add');
});

test('money: the box refuses "$5" in a EUR app with a line for the amount', () => {
  const box = new MadeBox('made-money-empty');
  const r = box.act('split_add', { amount: '$5', split: ['g1'], paid_by: 'g1' }, false);
  assert.equal(r.status, 400);
  assert.match(r.body.message, /^amount: /);
});

test('money: a people field with max 1 is a radio group', () => {
  const e = env('', 'money-empty');
  e.view.app.blocks[0].fields[1] = { ...e.view.app.blocks[0].fields[1], max: 1 };
  const v = m.madeFrom(e).view;
  const c = { v, surface: 'phone', send: async () => null, ui: m.newUi(() => {}), now: Date.now(), skew: 0 };
  const root = document.createElement('div');
  root.append(...m.drawBlocks(c));
  const people = root.querySelector('fieldset.mpeople');
  assert.equal(people.querySelectorAll('input[type=radio]').length, 4);
  assert.equal(people.querySelectorAll('input[type=checkbox]').length, 0);
});

test('money: a people field caps the picks at its max', () => {
  const e = env('', 'money-empty');
  e.view.app.blocks[0].fields[1] = { ...e.view.app.blocks[0].fields[1], max: 2 };
  const v = m.madeFrom(e).view;
  const c = { v, surface: 'phone', send: async () => null, ui: m.newUi(() => {}), now: Date.now(), skew: 0 };
  const root = document.createElement('div');
  root.append(...m.drawBlocks(c));
  const people = root.querySelector('fieldset.mpeople');
  assert.match(people.textContent, /up to 2/);
  c.ui.drafts.set('b0-split', 'g1,g2');
  const again = document.createElement('div');
  again.append(...m.drawBlocks(c));
  const boxes = [...again.querySelectorAll('fieldset.mpeople input[type=checkbox]')];
  assert.deepEqual(boxes.map((b) => b.checked), [true, true, false, false]);
  assert.ok(boxes[2].disabled && boxes[3].disabled, 'a third pick is closed while two are picked');
});

test('money: Mark paid only on my own lines; it sends settle with the line', async () => {
  const d = draw('', 'money');
  assert.match(d.text, /Total spent/);
  assert.match(d.text, /€45\.00/);
  assert.match(d.text, /You owe\s*€15\.00/, 'no minus after owes');
  assert.doesNotMatch(d.text, /−€/);
  const marks = [...d.root.querySelectorAll('button')].filter((b) => /Mark paid/.test(b.textContent));
  assert.equal(marks.length, 1, "Ben's line to Ana has no button on Mo's phone");
  assert.match(marks[0].getAttribute('aria-label'), /Ana/);
  document.body.append(d.root);
  marks[0].click();
  await settle();
  assert.deepEqual(d.sent.at(-1), { name: 'settle', body: { from: 'g1', to: 'g2', cents: 1500 } });
  // The button is replaced once it works, so focus lands on the "Who pays whom" heading, not on body (QA S1).
  assert.equal(document.activeElement.textContent, 'Who pays whom');
  d.root.remove();
  // My shares: the dinner, what I owe for it.
  assert.match(d.text, /Dinner at the harbour/);
});

test('money: Undo only where `mine`; it sends undo_paid with the payment id', async () => {
  const d = draw('', 'money-paid');
  const undo = [...d.root.querySelectorAll('button')].filter((b) => /^Undo/.test(b.textContent));
  assert.equal(undo.length, 1);
  undo[0].click();
  await settle();
  assert.deepEqual(d.sent.at(-1), { name: 'undo_paid', body: { payment_id: 'm1' } });
  const s = draw('', 'money-settled');
  assert.match(s.text, /Everyone is square/);
  assert.equal([...s.root.querySelectorAll('button')].filter((b) => /^Undo/.test(b.textContent)).length, 1, "Ana's mark on Ben's line has no Undo for Mo");
  const h = draw('', 'money-host');
  assert.equal([...h.root.querySelectorAll('button')].filter((b) => /^Undo/.test(b.textContent)).length, 0, 'the host’s mark has no Undo on a phone');
  assert.match(h.text, /marked by the host/i);
  const r = draw('remote-', 'money-host');
  assert.equal([...r.root.querySelectorAll('button')].filter((b) => /^Undo/.test(b.textContent)).length, 1, 'the host can undo it from the remote');
  assert.match(r.text, /marked by you/, 'the host reads their own mark as theirs on the remote');
  assert.doesNotMatch(r.text, /marked by the host/);
});

test('money: the big screen shows the total and balances only, no buttons', () => {
  const empty = draw('screen-', 'money-empty');
  assert.match(empty.text, /No costs yet\./);
  assert.doesNotMatch(empty.text, /is square/);
  for (const scene of ['money', 'money-paid', 'money-settled']) {
    const d = draw('screen-', scene);
    assert.equal(d.root.querySelectorAll('button, input, form').length, 0, scene);
    assert.match(d.text, /Total spent/, scene);
    assert.doesNotMatch(d.text, /Mark paid|Undo|pays/, scene);
  }
});

test('money: a 404 `gone` undo just refreshes, with no toast; a 403 `not_yours` shows its own line', async () => {
  const { startFake } = await import('../guest/fake/server.mjs');
  const f = await startFake({ port: 0, actionDelayMs: 0 });
  const base = `http://127.0.0.1:${f.port}`;
  const appEnv = { fetch: (u, o) => fetch(base + u, o), setTimeout, clearTimeout, setInterval, clearInterval, now: () => Date.now(), location: { pathname: '/p/x', protocol: 'http:', host: `127.0.0.1:${f.port}` } };
  try {
    const root = document.createElement('div');
    const a = new m.MadeApp(root, appEnv, 'made-money-settled', 'phone');
    await a.start(null);
    assert.equal(await a.send('undo_paid', { payment_id: 'nope' }), null, 'gone is not an error');
    assert.equal(document.querySelector('.toast'), null);
    const no = await a.send('undo_paid', { payment_id: 'm2' });
    assert.match(no, /Only Ana \(who marked it\) or the host can undo this/);
    a.live.stop();
  } finally {
    await f.close();
  }
});

test('source: the made chunk keeps the guest rules (text nodes only, no style attributes, no hex)', () => {
  const dir = new URL('../guest/src/made/', import.meta.url);
  for (const f of readdirSync(dir)) {
    const s = readFileSync(new URL(f, dir), 'utf8');
    assert.doesNotMatch(s, /innerHTML|outerHTML|insertAdjacentHTML|\.style\b|setAttribute\(\s*['"]style/, f);
    if (f.endsWith('.css')) assert.doesNotMatch(s, /#[0-9a-fA-F]{3,8}\b/, f);
  }
  assert.ok(Object.keys(madeScenes).length >= 6);
});

test('a refusal naming a plain field stays under the form, in the box’s words (QA M1)', async () => {
  // A put form: the box words refusals as "<field>: ...", and text fields draw no line of their own.
  const d = draw('', 'shelf', { reply: 'title: use other words.' });
  const form = d.root.querySelector('[data-block=form] form');
  const key = [...d.root.querySelectorAll('[data-block]')].findIndex((e) => e.dataset.block === 'form');
  d.ui.drafts.set(`b${key}-title`, 'Ulysses');
  form.dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  await settle();
  assert.equal(d.ui.errors.get(`b${key}`), 'title: use other words.');
  assert.equal([...d.ui.errors.keys()].filter((k) => k.includes(':')).length, 0);
  // The split_add form: "what: ..." is a text field too, so it shows under the form, not swallowed.
  const e = draw('', 'money-empty', { reply: 'what: use other words.' });
  e.ui.drafts.set('b0-amount', '5');
  e.ui.drafts.set('b0-split', 'g1');
  e.ui.drafts.set('b0-what', 'see evil.com');
  e.root.querySelector('form').dispatchEvent(new dom.window.Event('submit', { cancelable: true }));
  await settle();
  assert.equal(e.ui.errors.get('b0'), 'what: use other words.');
  assert.equal([...e.ui.errors.keys()].filter((k) => k.includes(':')).length, 0);
});
