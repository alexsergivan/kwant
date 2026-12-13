// Fake `made` pocket (pa12 P2) for the ready-made blocks, in the shapes of pa12/plan.md section 1 and P2/blocks.md
// inside pa1's v1 envelope. Codes `made-<scene>` are the phone, `screen-made-<scene>` the big screen and
// `remote-made-<scene>` the host remote (server.mjs routes them here). `MadeBox` plays the box: it keeps the rows,
// applies each collection's read rule per viewer (the table in plan.md section 1), counts the ballots and takes the
// actions of section 2, so a walk can add a book, vote, guess and see the reveal. The two specs are the section 1
// examples (a book shelf with a vote, and guess-the-opening-line). Names, books and lines are sample data.

const at = (s) => new Date(Date.now() + s * 1000).toISOString();
const copy = (x) => JSON.parse(JSON.stringify(x));

const SHELF = {
  format: 'made/1',
  title: 'Book swap shelf',
  collections: {
    shelf: { read: 'everyone', write: 'guest_many', max_per_guest: 5, fields: { title: { type: 'text', max: 80 }, genre: { type: 'choice', of: ['novel', 'poetry', 'other'] } } },
    picks: { read: 'mine', write: 'guest_one', fields: { pick: { type: 'row', of: 'shelf' } } },
  },
  actions: { vote: { collection: 'picks', count: 'one_pick' } },
  words: { join: 'Join the book swap', done: 'Thanks for swapping!' },
  screens: {
    phone: { blocks: [
      { type: 'say', text: 'Add a book you would swap, then vote for the next read.' },
      { type: 'form', into: 'shelf', noun: ['book', 'books'], fields: [{ name: 'title', type: 'text', label: 'Book title', max: 80 }, { name: 'genre', type: 'choice', label: 'Kind of book', of: ['novel', 'poetry', 'other'] }], submit: 'Add to the shelf', done: 'Last added:' },
      { type: 'board', from: 'shelf', label: 'Vote for the next read', noun: ['book', 'books'], show: 'title', vote: 'picks' },
    ] },
    screen: { blocks: [
      { type: 'say', text: 'Book swap: vote for the next read', size: 'big' },
      { type: 'board', from: 'shelf', label: 'Vote for the next read', noun: ['book', 'books'], show: 'title', vote: 'picks' },
      { type: 'list', from: 'shelf', label: 'On the shelf', show: ['title', 'genre'], noun: ['book', 'books'], empty: 'No books on the shelf yet.' },
    ] },
    remote: { blocks: [
      { type: 'form', into: 'shelf', label: 'On the shelf', noun: ['book', 'books'], fields: [{ name: 'title', type: 'text', label: 'Book title' }] },
      { type: 'board', from: 'shelf', label: 'Vote for the next read', noun: ['book', 'books'], show: 'title', vote: 'picks' },
    ] },
  },
};

const OPENING = {
  format: 'made/1',
  title: 'Guess the opening line',
  collections: { guesses: { read: 'mine', write: 'guest_one', fields: { q: { type: 'int', min: 0, max: 49 }, text: { type: 'text', max: 100 } } } },
  secrets: { answers: [{ text: 'Call me Ishmael.', accept: ['call me ishmael'] }, { text: 'It was a bright cold day in April, and the clocks were striking thirteen.' }] },
  actions: { answer: { collection: 'guesses', against: 'secrets.answers', match: 'text', points: 1 }, timer: { seconds: 30 }, turns: { order: 'join' }, reveal: { secrets: ['answers'] } },
  steps: [{ say: 'Round 1: which book opens like this?' }, { open: 'guesses', timer: 30 }, { lock: 'guesses' }, { reveal: ['answers'] }],
  words: { join: 'Join the opening-line game', done: 'Thanks for playing!' },
  screens: {
    phone: { blocks: [
      { type: 'say', from: 'step', size: 'big' },
      { type: 'timer', label: 'Time left' },
      { type: 'turn' },
      { type: 'form', into: 'guesses', action: 'answer', fields: [{ name: 'text', type: 'text', label: 'Your guess', max: 100 }], submit: 'Send guess', done: 'Your guess:' },
      { type: 'scores', top: 10 },
      { type: 'reveal', secret: 'answers', show: 'text', label: 'The opening lines', hidden: 'The answers show after the last round.' },
    ] },
    screen: { blocks: [
      { type: 'say', from: 'step', size: 'big' },
      { type: 'timer', label: 'Time left' },
      { type: 'turn' },
      { type: 'list', from: 'guesses', label: 'Guesses', show: ['text'], noun: ['guess', 'guesses'] },
      { type: 'scores', top: 8 },
      { type: 'reveal', secret: 'answers', show: 'text', label: 'The opening lines', hidden: 'The answers show after the last round.' },
    ] },
    remote: { blocks: [
      { type: 'timer', label: 'Time left' },
      { type: 'turn' },
      { type: 'form', into: 'guesses', label: 'Guesses', noun: ['guess', 'guesses'], fields: [{ name: 'text', type: 'text', label: 'Guess' }] },
      { type: 'scores', top: 60 },
      { type: 'reveal', secret: 'answers', show: 'text', label: 'The opening lines' },
    ] },
  },
};

// The states the two examples don't reach: the phone's own list with Take back, a vote whose counts stay hidden (no
// `count` on the vote action, so the box sends no tally), a list this viewer sees as a count only, and a refusal (one
// book per guest, and Mo has one already).
const SWAP = {
  format: 'made/1',
  title: 'Book swap shelf',
  collections: {
    shelf: { read: 'everyone', write: 'guest_many', max_per_guest: 1, fields: { title: { type: 'text', max: 80 }, genre: { type: 'choice', of: ['novel', 'poetry', 'other'] } } },
    picks: { read: 'mine', write: 'guest_one', fields: { pick: { type: 'row', of: 'shelf' } } },
    wishes: { read: 'host', write: 'guest_many', fields: { title: { type: 'text', max: 80 } } },
  },
  actions: { vote: { collection: 'picks' } },
  words: { join: 'Join the book swap', done: 'Thanks for swapping!' },
  screens: {
    phone: { blocks: [
      { type: 'list', from: 'shelf', label: 'On the shelf', show: ['title', 'genre'], noun: ['book', 'books'], take_back: true },
      { type: 'form', into: 'shelf', noun: ['book', 'books'], fields: [{ name: 'title', type: 'text', label: 'Book title', max: 80 }], submit: 'Add to the shelf', done: 'Last added:' },
      { type: 'board', from: 'shelf', label: 'Vote for the next read', noun: ['book', 'books'], show: 'title', vote: 'picks' },
      { type: 'list', from: 'wishes', label: 'Wish list', show: ['title'], noun: ['wish', 'wishes'] },
    ] },
    screen: { blocks: [
      { type: 'board', from: 'shelf', label: 'Vote for the next read', noun: ['book', 'books'], show: 'title', vote: 'picks' },
      { type: 'list', from: 'wishes', label: 'Wish list', show: ['title'], noun: ['wish', 'wishes'] },
    ] },
  },
};

// pa12 P1: the shelf again with bot-written screens for the phone and the big screen (Mira's M1 sample app, served by
// made-app.mjs). The spec adds `author`, which that app sends; the blocks stay for the host remote, which never frames.
const CUSTOM = {
  ...SHELF,
  title: 'Book swap: next read',
  collections: { ...SHELF.collections, shelf: { ...SHELF.collections.shelf, fields: { ...SHELF.collections.shelf.fields, author: { type: 'text', max: 60 } } } },
};

// pa12-money-widgets: shared costs from blocks only (pa12/money-widgets/brief.md). The costs are write "server", so they
// come in only through split_add; the money block draws `view.money`, which this fake box works out the way the
// toolkit does (equal shares, the leftover cent to the payer, biggest debtor pays biggest creditor). Amounts are sample.
const TRIP = {
  format: 'made/1',
  title: 'Lisbon trip costs',
  collections: {
    costs: { read: 'everyone', write: 'server', fields: { amount: { type: 'money', currency: 'EUR' }, paid_by: { type: 'people', max: 1 }, split: { type: 'people' }, what: { type: 'text', max: 60 } } },
  },
  actions: { split: { collection: 'costs' } },
  words: { join: 'Join the trip costs', done: 'Trip closed. Thanks!' },
  screens: {
    phone: { blocks: [
      { type: 'form', into: 'costs', action: 'split_add', label: 'Add a cost you paid', noun: ['cost', 'costs'], submit: 'Add the cost', done: 'Last added:', fields: [
        { name: 'amount', type: 'money', label: 'How much', currency: 'EUR' },
        { name: 'split', type: 'people', label: "Who it's for" },
        { name: 'what', type: 'text', label: 'What for', max: 60 },
      ] },
      { type: 'money', label: 'Who owes what' },
    ] },
    screen: { blocks: [
      { type: 'say', text: 'Lisbon trip: who owes what', size: 'big' },
      { type: 'money', label: 'Balances' },
    ] },
    remote: { blocks: [
      { type: 'form', into: 'costs', label: 'Costs', noun: ['cost', 'costs'], fields: [{ name: 'what', type: 'text', label: 'What for' }] },
      { type: 'money', label: 'Who owes what' },
    ] },
  },
};
const EURO = { code: 'EUR', symbol: '€', minor: 2, after: false };
const eur = (c) => `${c < 0 ? '−' : ''}€${Math.floor(Math.abs(c) / 100).toLocaleString('en-US')}.${String(Math.abs(c) % 100).padStart(2, '0')}`;

const PLAYERS = [
  { id: 'g1', name: 'Mo', avatar: 'antenna' },
  { id: 'g2', name: 'Ana', avatar: 'beret' },
  { id: 'g3', name: 'Ben', avatar: 'goggles' },
  { id: 'g4', name: 'Cleo', avatar: 'bulb' },
];
const row = (id, owner, values) => ({ id, owner, values, at: at(-60) });
const BOOKS = [
  row('s1', 'g2', { title: 'The Left Hand of Darkness', genre: 'novel' }),
  row('s2', 'g3', { title: 'Ariel', genre: 'poetry' }),
  row('s3', 'g1', { title: 'A Wizard of Earthsea', genre: 'novel' }),
  row('s4', 'g4', { title: 'Braiding Sweetgrass', genre: 'other' }),
];
const COST = (id, owner, cents, split, what) => ({ id, owner, values: { amount: cents, paid_by: [owner], split, what }, at: at(-120) });
const DINNER = COST('c1', 'g2', 4500, ['g1', 'g2', 'g3'], 'Dinner at the harbour');
const PAY = (id, from, to, cents, by) => ({ id, from, to, cents, by, at: at(-30) });
const VOTES = [row('p1', 'g1', { pick: 's1' }), row('p2', 'g2', { pick: 's1' }), row('p3', 'g3', { pick: 's3' }), row('p4', 'g4', { pick: 's1' })];
const GUESSES = [row('q1', 'g1', { q: 0, text: 'Moby-Dick' }), row('q2', 'g2', { q: 0, text: 'Moby Dick' }), row('q3', 'g3', { q: 0, text: 'Robinson Crusoe' })];

/** Scenes: the spec, the rows per collection, whether this phone is seated, and the box's own parts. */
export const madeScenes = {
  shelf: { spec: SHELF, rows: { shelf: BOOKS, picks: VOTES } },
  'shelf-join': { spec: SHELF, rows: { shelf: BOOKS, picks: VOTES }, seat: false },
  'shelf-empty': { spec: SHELF, rows: { shelf: [], picks: [] } },
  'shelf-locked': { spec: SHELF, rows: { shelf: BOOKS, picks: VOTES }, locked: ['shelf', 'picks'] },
  opening: { spec: OPENING, rows: { guesses: GUESSES }, step: 1, timer: { seconds: 30, left: 22, running: true }, turn: { player: 'g1', next: 'g2' }, scores: [['g2', 2], ['g1', 1], ['g3', 1], ['g4', 0]] },
  'opening-revealed': { spec: OPENING, rows: { guesses: GUESSES }, step: 3, locked: ['guesses'], timer: { seconds: 0, running: false }, turn: { player: 'g3', next: 'g4' }, scores: [['g1', 2], ['g2', 2], ['g3', 1], ['g4', 0]], revealed: true },
  // `counts` makes the box send a count only for these collections to this viewer (the read rule's count-only case).
  swap: { spec: SWAP, rows: { shelf: BOOKS, picks: VOTES, wishes: [row('w1', 'g2', { title: 'Middlemarch' }), row('w2', 'g3', { title: 'Beloved' }), row('w3', 'g4', { title: 'Kindred' })] }, counts: ['wishes'] },
  // pa12 P1: `app` is the live version's code (L5 sends `view.app.version` as a number; `custom`, `by` and `from` are
  // P1's contract, P1/impl.md).
  custom: { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 3, custom: ['phone', 'screen'], by: 'Oleks', from: 'bot' } },
  'custom-noname': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 3, custom: ['phone', 'screen'], from: 'bot' } },
  'custom-file': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 1, custom: ['phone', 'screen'], by: 'Oleks', from: 'file' } },
  // made-frame-guards: a version made before the prelude said hello (`no_hello`); a document that doesn't load
  // (`broken`, the guest 404); an app that acts as soon as it runs when the frame navigated it to `?again`.
  'custom-old': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 3, custom: ['phone', 'screen'], by: 'Oleks', from: 'bot', no_hello: true } },
  'custom-broken': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 3, custom: ['phone', 'screen'], by: 'Oleks', from: 'bot', broken: true } },
  'custom-nav': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 3, custom: ['phone', 'screen'], by: 'Oleks', from: 'bot', js: "if(location.search)kwant.act('vote',{collection:'picks',values:{pick:'s3'}});\n" } },
  'custom-nav-old': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 3, custom: ['phone', 'screen'], by: 'Oleks', from: 'bot', no_hello: true, js: "if(location.search)kwant.act('vote',{collection:'picks',values:{pick:'s3'}});\n" } },
  // Only the big screen has code: the phone keeps the ready-made blocks.
  'custom-screen': { spec: CUSTOM, rows: { shelf: BOOKS, picks: VOTES }, app: { version: 2, custom: ['screen'], by: 'Oleks', from: 'bot' } },
  // pa12-money-widgets: no costs, one cost (Ana paid dinner for three), Mo's line marked (by Mo), everyone square
  // (Ben's line marked by Ana, the payee), and a payment the host marked.
  'money-empty': { spec: TRIP, rows: { costs: [] } },
  money: { spec: TRIP, rows: { costs: [DINNER] } },
  'money-paid': { spec: TRIP, rows: { costs: [DINNER] }, payments: [PAY('m1', 'g1', 'g2', 1500, 'g1')] },
  'money-settled': { spec: TRIP, rows: { costs: [DINNER] }, payments: [PAY('m1', 'g1', 'g2', 1500, 'g1'), PAY('m2', 'g3', 'g2', 1500, 'g2')] },
  'money-host': { spec: TRIP, rows: { costs: [DINNER] }, payments: [PAY('m3', 'g1', 'g2', 1500, 'host')] },
  ended: { spec: SHELF, rows: { shelf: BOOKS, picks: VOTES }, ended: true },
  // Hostile text from guests: a name and a title that look like markup are drawn as text, never parsed.
  hostile: { spec: SHELF, rows: { shelf: [row('s9', 'g9', { title: '<img src=x onerror=alert(1)>', genre: 'other' }), ...BOOKS.slice(0, 1)], picks: [] }, extra: [{ id: 'g9', name: '"><svg onload=alert(1)>', avatar: 'horns' }] },
};

export class MadeBox {
  constructor(code) {
    this.code = code;
    this.surface = code.startsWith('screen-made-') ? 'screen' : code.startsWith('remote-made-') ? 'remote' : 'phone';
    const scene = code.replace(/^(screen-|remote-)?made-/, '').replace(/--\d+$/, '');
    this.s = madeScenes[scene];
    this.spec = this.s?.spec;
    this.rows = copy(this.s?.rows ?? {});
    this.locked = new Set(this.s?.locked ?? []);
    this.players = [...PLAYERS, ...(this.s?.extra ?? [])];
    this.seat = this.surface === 'phone' && this.s?.seat !== false;
    this.me = 'g1';
    this.step = this.s?.step ?? 0;
    this.timer = this.s?.timer ? { seconds: this.s.timer.left ?? this.s.timer.seconds, ends_at: this.s.timer.running ? at(this.s.timer.left) : null, running: this.s.timer.running } : null;
    this.turn = this.s?.turn ? { ...this.s.turn } : null;
    this.scores = (this.s?.scores ?? []).map(([player, points]) => ({ player, points }));
    this.revealed = !!this.s?.revealed;
    this.version = 1;
    this.appLive = this.s?.app ? { ...this.s.app } : null;
    this.n = 100;
    this.actions = [];
    this.payments = copy(this.s?.payments ?? []);
  }
  /** `view.money` as made/money.rs builds it, for this viewer (guest | screen | host). */
  money(viewer) {
    const coll = this.spec.actions?.split?.collection;
    if (!coll) return undefined;
    const ids = this.players.map((p) => p.id);
    const b = Object.fromEntries(ids.map((id) => [id, { paid: 0, share: 0, sent: 0, received: 0 }]));
    const mine = {};
    for (const r of this.rows[coll] ?? []) {
      const { amount, paid_by, split } = r.values;
      const people = ids.filter((id) => split.includes(id));
      const each = Math.floor(amount / people.length);
      let left = amount - each * people.length;
      b[paid_by[0]].paid += amount;
      const order = people.includes(paid_by[0]) ? [paid_by[0], ...people.filter((x) => x !== paid_by[0])] : people;
      for (const id of order) {
        const s = each + (left > 0 ? 1 : 0);
        left = Math.max(0, left - 1);
        b[id].share += s;
        if (viewer === 'guest' && id === this.me) mine[r.id] = s;
      }
    }
    for (const p of this.payments) (b[p.from].sent += p.cents), (b[p.to].received += p.cents);
    const net = Object.fromEntries(ids.map((id) => [id, b[id].paid - b[id].share + b[id].sent - b[id].received]));
    const settle = [];
    const left = { ...net };
    for (;;) {
      const d = ids.filter((id) => left[id] < 0).sort((x, y) => left[x] - left[y])[0];
      const c = ids.filter((id) => left[id] > 0).sort((x, y) => left[y] - left[x])[0];
      if (!d || !c) break;
      const cents = Math.min(-left[d], left[c]);
      settle.push({ from: d, from_name: this.players.find((p) => p.id === d).name, to: c, to_name: this.players.find((p) => p.id === c).name, cents, text: eur(cents) });
      left[d] += cents;
      left[c] -= cents;
    }
    const total = (this.rows[coll] ?? []).reduce((a, r) => a + r.values.amount, 0);
    return {
      currency: EURO,
      total,
      total_text: eur(total),
      balances: this.players.map((p) => ({ id: p.id, name: p.name, ...b[p.id], net: net[p.id], net_text: eur(net[p.id]) })),
      settle,
      square: !settle.length,
      payments: this.payments.slice(-20).map((p) => ({ ...p, text: eur(p.cents), mine: viewer === 'host' || (viewer === 'guest' && p.by === this.me) })),
      payments_count: this.payments.length,
      ...(viewer === 'guest' ? { my_shares: mine } : {}),
    };
  }
  /** split_add / settle / undo_paid with made/money.rs's answers (pa12/money and money-undo "## Contract"). */
  moneyAct(name, body, host) {
    const err = (status, error, message) => ({ status, body: { error, message } });
    const coll = this.spec.actions?.split?.collection;
    if (!coll) return err(400, 'bad_action', 'This app has no split action.');
    const who = host ? 'host' : this.me;
    if (name === 'split_add') {
      if (!host && this.locked.has(coll)) return err(409, 'not_now', 'Adding costs is closed right now.');
      const raw = body.amount;
      if (typeof raw === 'number' && !Number.isInteger(raw)) return err(400, 'bad_action', 'amount: send whole cents as a number (1250 is €12.50) or the amount as a text like "12.50", not a number with a point.');
      const t = typeof raw === 'string' ? raw.trim() : '';
      if (/\$|USD/.test(t)) return err(400, 'bad_action', 'amount: this app counts money in EUR only, not USD.');
      const mm = /^€?\s*(\d{1,7})(?:[.,](\d{2}))?\s*(?:EUR)?$/.exec(t);
      const cents = typeof raw === 'number' ? raw : mm ? Number(mm[1]) * 100 + Number(mm[2] ?? 0) : NaN;
      if (!cents || cents < 1) return err(400, 'bad_action', t ? 'amount: write the amount like 12.50.' : 'amount: type how much it was.');
      const split = Array.isArray(body.split) ? body.split : typeof body.split === 'string' ? [body.split] : [];
      if (!split.length) return err(400, 'bad_action', 'split: pick at least one person.');
      if (split.some((id) => !this.players.some((p) => p.id === id))) return err(400, 'bad_action', 'split: pick people who are in the app now.');
      const paid_by = body.paid_by ? [body.paid_by] : host ? null : [this.me];
      if (!paid_by) return err(400, 'bad_action', 'paid_by: say who paid.');
      // As money.rs: a client_id this person already sent is the same cost sent again, already there.
      const cid = typeof body.client_id === 'string' && body.client_id ? body.client_id : null;
      if (cid && (this.rows[coll] ?? []).some((r) => r.client_id === cid && r.owner === who)) return { status: 200, body: this.env(true) };
      (this.rows[coll] ??= []).push({ id: `c${++this.n}`, owner: who, ...(cid ? { client_id: cid } : {}), values: { amount: cents, paid_by, split: this.players.map((p) => p.id).filter((id) => split.includes(id)), ...(body.what ? { what: String(body.what) } : {}) }, at: at(0) });
      return (this.version++, { status: 200, body: this.env(true) });
    }
    if (name === 'settle') {
      if (!host && body.from !== this.me && body.to !== this.me) return err(403, 'not_yours', 'Only the two people in a line, or the host, can mark it paid.');
      const line = this.money('host').settle.find((l) => l.from === body.from && l.to === body.to && l.cents === body.cents);
      if (!line) return err(409, 'settle_changed', 'Someone changed the costs, so the lines moved. Here are the new ones.');
      this.payments.push({ id: `m${++this.n}`, from: body.from, to: body.to, cents: body.cents, by: who, at: at(0) });
      return (this.version++, { status: 200, body: this.env(true) });
    }
    if (name === 'undo_paid') {
      const i = this.payments.findIndex((p) => p.id === body.payment_id);
      if (i < 0) return err(404, 'gone', "That payment isn't marked paid any more.");
      const by = this.payments[i].by;
      if (!host && by !== this.me) return err(403, 'not_yours', by === 'host' ? 'Only the host can undo this.' : `Only ${this.players.find((p) => p.id === by)?.name ?? 'Someone'} (who marked it) or the host can undo this.`);
      this.payments.splice(i, 1);
      return (this.version++, { status: 200, body: this.env(true) });
    }
    return null;
  }
  ended() {
    return !!this.s?.ended;
  }
  /** One collection for one viewer, by its read rule (plan.md section 1). `viewer`: guest | screen | host. */
  part(name, viewer) {
    const c = this.spec.collections[name];
    const all = this.rows[name] ?? [];
    const own = all.filter((r) => r.owner === this.me);
    const out = (rows) => ({ rows: rows.map((r) => ({ id: r.id, owner: r.owner, mine: viewer === 'guest' && r.owner === this.me, values: r.values })), count: rows.length, locked: this.locked.has(name) });
    const count = () => ({ count: all.length, locked: this.locked.has(name) });
    let p;
    if (this.s.counts?.includes(name)) return count();
    if (c.read === 'everyone') p = out(all);
    else if (c.read === 'mine') p = viewer === 'guest' ? out(own) : count();
    else if (c.read === 'host') p = viewer === 'guest' ? out(own) : viewer === 'host' ? out(all) : null;
    else if (c.read === 'after_reveal') p = this.revealed ? out(all) : viewer === 'guest' ? out(own) : count();
    // A vote's tally is worked out here, on the box, and only counts: who voted for what never leaves it.
    if (p && Object.values(this.spec.actions ?? {}).some((a) => a.collection === name && a.count)) {
      p.tally = {};
      for (const r of all) p.tally[r.values.pick] = (p.tally[r.values.pick] ?? 0) + 1;
    }
    return p;
  }
  view(viewer) {
    const collections = {};
    for (const name of Object.keys(this.spec.collections)) {
      const p = this.part(name, viewer);
      if (p) collections[name] = p;
    }
    const surface = viewer === 'guest' ? 'phone' : viewer === 'host' ? 'remote' : 'screen';
    const steps = this.spec.steps ?? [];
    const can = viewer === 'host' ? [...this.hostCan()] : [];
    const money = this.money(viewer);
    return {
      title: this.spec.title,
      words: this.spec.words,
      ...(money ? { money } : {}),
      collections,
      revealed: this.revealed ? { answers: this.spec.secrets?.answers?.map((a) => ({ text: a.text })) ?? [] } : {},
      step: steps.length ? { index: this.step, of: steps.length, say: steps.slice(0, this.step + 1).reverse().find((x) => x.say)?.say ?? null } : null,
      timer: this.timer,
      turn: this.turn,
      scores: this.spec.actions?.answer ? this.scores : null,
      players: this.players.map((p) => ({ id: p.id, name: p.name, avatar: p.avatar })),
      can,
      now: new Date().toISOString(),
      app: {
        ...(this.appLive ? { version: this.appLive.version, custom: this.appLive.custom, ...(this.appLive.by ? { by: this.appLive.by } : {}), from: this.appLive.from, ...(this.appLive.no_hello ? { no_hello: true } : {}) } : { version: '1' }),
        blocks: this.spec.screens[surface]?.blocks ?? this.spec.screens.screen.blocks,
      },
    };
  }
  *hostCan() {
    for (const name of Object.keys(this.spec.collections)) yield this.locked.has(name) ? 'unlock' : 'lock';
    if (this.spec.actions?.timer) yield this.timer?.running ? 'timer_stop' : 'timer_start';
    if (this.spec.actions?.turns) yield* ['turn_next', 'turn_skip'];
    if (this.spec.actions?.reveal && !this.revealed) yield 'reveal';
    if ((this.spec.steps ?? []).length > this.step + 1) yield 'step';
  }
  env(seated = true) {
    const viewer = this.surface === 'screen' ? 'screen' : this.surface === 'remote' ? 'host' : seated ? 'guest' : 'anyone';
    const pocket = { code: this.code, kit: 'made', title: this.spec?.title ?? '', state: this.ended() ? 'ended' : 'open', opens_at: null, closes_at: null, ended_at: null, expires_at: null, players: this.players.length, max_players: 40, needs_pin: false, retention: { kind: 'after_end', days: 7 } };
    const me = viewer === 'guest' ? { me: { id: this.me, name: 'Mo', avatar: 'antenna', team: null, notices: [] } } : {};
    // `info` (anyone) is the lobby: title and words, no rows (Kit::lobby).
    const view = viewer === 'anyone' ? { title: this.spec.title, words: this.spec.words } : this.view(viewer);
    return { api: 'pocket/1', version: this.version, viewer, pocket, ...me, view };
  }
  set(change) {
    if (typeof change === 'function') change(this);
    this.version++;
  }
  /** The actions of plan.md section 2 that the blocks send. A guest never names points or scores. */
  act(name, body = {}, host = false) {
    const err = (status, error, message) => ({ status, body: { error, message } });
    this.actions.push({ name, body, host });
    if (['split_add', 'settle', 'undo_paid'].includes(name)) return this.moneyAct(name, body, host);
    const col = body.collection;
    const c = this.spec.collections[col];
    const ok = () => (this.version++, { status: 200, body: this.env(true) });
    if (host) {
      if (name === 'lock' || name === 'unlock') {
        if (!c) return err(400, 'bad_action', 'No such list.');
        name === 'lock' ? this.locked.add(col) : this.locked.delete(col);
        return ok();
      }
      if (name === 'timer_start') return (this.timer = { seconds: 30, ends_at: at(30), running: true }), ok();
      if (name === 'timer_stop') return (this.timer = { seconds: 0, ends_at: null, running: false }), ok();
      if (name === 'turn_next' || name === 'turn_skip') {
        const i = this.players.findIndex((p) => p.id === this.turn?.next);
        this.turn = { player: this.turn?.next ?? 'g1', next: this.players[(i + 1) % this.players.length].id };
        return ok();
      }
      if (name === 'reveal') return (this.revealed = true), ok();
      if (name === 'step') return (this.step = Math.min(this.step + 1, (this.spec.steps ?? []).length - 1)), ok();
      return err(400, 'unknown_action', 'Unknown action.');
    }
    if (!c) return err(400, 'bad_action', 'No such list.');
    if (this.locked.has(col)) return err(409, 'locked', 'This is closed for now.');
    const rows = (this.rows[col] ??= []);
    if (name === 'put' || name === 'answer' || name === 'vote') {
      const values = name === 'vote' ? { pick: body.value } : body.values ?? {};
      if ('points' in values || 'score' in values) return err(400, 'bad_action', 'Points come from the box.');
      for (const [k, v] of Object.entries(values)) {
        const f = c.fields[k];
        if (!f) return err(400, 'bad_action', `No field ${k}.`);
        if (f.type === 'text' && (typeof v !== 'string' || [...v].length > (f.max ?? 200))) return err(400, 'bad_action', `${k} is too long.`);
        if (f.type === 'choice' && !f.of.includes(v)) return err(400, 'bad_action', `Pick one of the choices for ${k}.`);
      }
      if (c.write === 'guest_one') {
        const old = rows.findIndex((r) => r.owner === this.me);
        if (old >= 0) rows.splice(old, 1);
      } else if (rows.filter((r) => r.owner === this.me).length >= (c.max_per_guest ?? 50)) return err(409, 'full', `You can add up to ${c.max_per_guest} here.`);
      rows.push(row(`r${++this.n}`, this.me, values));
      return ok();
    }
    if (name === 'take_back') {
      const i = rows.findIndex((r) => r.id === body.id && r.owner === this.me);
      if (i < 0) return err(404, 'not_found', 'That one is gone already.');
      rows.splice(i, 1);
      return ok();
    }
    return err(400, 'unknown_action', 'Unknown action.');
  }
  handle(path, body = {}, { seated: cookie = false, signed = false, method = 'GET' } = {}) {
    const [what, query] = path.split('?');
    const err = (status, error) => ({ status, body: { error, message: 'Fake made box.' } });
    if (!this.s) return err(404, 'not_found');
    if (what === 'info') return { status: 200, body: this.env(false) };
    const since = Number(new URLSearchParams(query).get('since'));
    if (this.surface !== 'phone') {
      if (what === 'host/signin') {
        if (method !== 'POST') return err(405, 'method');
        if (typeof body?.token !== 'string' || !body.token || body.token === 'used') return err(401, 'not_host');
        return { status: 200, body: this.env(), cookie: true };
      }
      if (!signed) return err(401, 'signed_out');
      if (what === 'host/state') {
        const screenView = new URLSearchParams(query).get('view') === 'screen';
        if (this.surface === 'screen' && !screenView) return err(403, 'screen_only');
        if (since && since === this.version) return { status: 204, body: null };
        return { status: 200, body: this.env() };
      }
      if (what === 'host/action' && this.surface === 'remote') return this.act(body.name, body.body ?? {}, true);
      return err(403, 'screen_only');
    }
    const seated = cookie || this.seat;
    if (this.ended() && what !== 'state') return err(410, 'ended');
    if (what === 'state') {
      if (!seated) return err(401, 'signed_out');
      if (since && since === this.version) return { status: 204, body: null };
      return { status: 200, body: this.env(true) };
    }
    if (what === 'join') {
      if (typeof body.name !== 'string' || !body.name.trim()) return { status: 400, body: { error: 'bad_join', message: 'Type a first name.' } };
      this.seat = true;
      this.version++;
      return { status: 201, body: this.env(true) };
    }
    if (what === 'action') {
      if (!seated) return err(401, 'signed_out');
      return this.act(body.name, body.body ?? {});
    }
    return err(404, 'not_found');
  }
}
