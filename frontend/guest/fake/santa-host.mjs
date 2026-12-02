// santa-public v2: a fake Secret Santa pocket seen from the organizer link, /p/santahost-<x>#host=<key> (Lin's
// server-impl.md: host/signin {key}, host/state, ws?view=host, host/action, host/remove, host/reset-pin). Codes starting
// with `santahost-` pick a scenario (server.mjs routes them here). Names are sample data; the key is a fake.
import { people } from './santa.mjs';

export const HOST_KEY = 'fake-host-key-0123456789abcdef';
const MADE_WITH = { text: 'Set up by a kwant bot from one message', url: 'https://kwant.si' };
const row = (p, o = {}) => ({ ...p, looked: false, gift_ready: false, ...o });
const facts = { phase: 'collecting', gift_on: '2026-12-18', budget: '€25', host_name: 'Ana', draw_at: null, reveal: 'scheduled', reveal_at: '2026-12-18T18:00:00Z', expected: 8 };
const counts = (ppl) => ({ joined: ppl.length, looked: ppl.filter((p) => p.looked).length, gifts_ready: ppl.filter((p) => p.gift_ready).length, questions_asked: 0, questions_answered: 0 });

const base = (o = {}) => {
  const ppl = o.people ?? people.map((p) => row(p));
  return { ...facts, joined: ppl.length, people: ppl, waiting_for: [], keep_apart: [['Mia', 'Sam']], late_allowed: [], drawn_at: null, revealed_at: null, draw: { can_draw: true, blocked: null, overdue: false }, needs_you: false, ...o, counts: counts(ppl) };
};

export const santaHostScenarios = {
  // Before the draw: five joined of eight, one pair apart, Draw allowed.
  'santahost-office': { view: base({ waiting_for: ['Ola', 'Ben', 'Kim'] }), madeWith: MADE_WITH },
  // Nobody joined yet.
  'santahost-empty': { view: base({ people: [], keep_apart: [], draw: { can_draw: false, blocked: { code: 'too_few', message: 'A Secret Santa needs at least 3 people.' }, overdue: false } }), madeWith: MADE_WITH },
  // The pairs leave no way to draw: the server's reason, Draw off.
  'santahost-blocked': { view: base({ keep_apart: [['Mia', 'Sam'], ['Mia', 'Jonas'], ['Mia', 'Priya'], ['Mia', 'Leo']], draw: { can_draw: false, blocked: { code: 'no_way', message: 'These pairs leave no way to draw. Remove one.' }, overdue: false }, needs_you: true }) },
  // After the draw: ticks, gifts ready 2 of 5, one locked out.
  'santahost-drawn': {
    view: base({ phase: 'drawn', drawn_at: '2026-12-02T18:00:00Z', draw: { can_draw: false, blocked: null, overdue: false }, people: people.map((p, i) => row(p, { looked: i < 4, gift_ready: i < 2, locked: i === 4 })) }),
    madeWith: MADE_WITH,
  },
  // After the reveal.
  'santahost-revealed': { view: base({ phase: 'revealed', reveal: 'shown', drawn_at: '2026-12-02T18:00:00Z', revealed_at: '2026-12-18T18:00:00Z', draw: { can_draw: false, blocked: null, overdue: false }, people: people.map((p) => row(p, { looked: true, gift_ready: true })) }), madeWith: MADE_WITH },
  // Live box (Dec 1): a desk-made Santa whose reveal is off (reveal never); nothing can turn it on.
  'santahost-noreveal': { view: base({ reveal: 'never', reveal_at: null }), madeWith: MADE_WITH },
  // Sign-in throttled.
  'santahost-slow': { view: base(), slow: true },
};

const copy = (x) => JSON.parse(JSON.stringify(x));

export class SantaHostBox {
  constructor(name, { code = name } = {}) {
    this.s = santaHostScenarios[name];
    this.code = code;
    this.v = this.s ? copy(this.s.view) : null;
    this.version = 1;
    this.n = 0;
    this.actions = [];
  }
  env(host = true) {
    const pocket = { code: this.code, kit: 'santa', title: 'Office Secret Santa', state: this.ended ? 'ended' : 'open', opens_at: null, closes_at: null, ended_at: null, expires_at: '2026-12-25T18:00:00Z', players: this.v.people.length, max_players: 60, needs_pin: true, retention: { kind: 'after_date', days: 7 } };
    const { phase, gift_on, budget, host_name, reveal, reveal_at, joined, expected } = this.v;
    return {
      ...(this.s.madeWith && !host ? { made_with: this.s.madeWith } : {}), // Lin: only info carries it
      api: 'pocket/1',
      version: this.version,
      viewer: host ? 'host' : 'anyone',
      pocket,
      ...(host ? { me: null } : {}),
      view: host ? this.v : { phase, gift_on, budget, host_name, reveal, reveal_at, joined, expected },
    };
  }
  /** A push from server.mjs: a function edits the host view (someone joins, a gift is ticked). */
  set(fn) {
    if (typeof fn === 'function') fn(this.v);
    this.v.counts = counts(this.v.people);
    this.v.joined = this.v.people.length;
    this.version++;
  }
  handle(path, body = {}, { signed = false } = {}) {
    const [what] = path.split('?');
    const err = (status, error, extra = {}) => ({ status, body: { error, message: extra.message ?? 'Fake santa host box.', ...extra } });
    if (!this.s) return err(404, 'not_found');
    if (what === 'info') return { status: 200, body: this.env(false) };
    if (what === 'state') return err(401, 'signed_out');
    if (what === 'host/signin') {
      if (this.s.slow) return err(429, 'slow_down', { retry_at: new Date(Date.now() + 60000).toISOString() });
      // A lasting host key ({key}) or the host remote's one-time link token ({token}, pa4b); the fake takes the same value.
      const k = body.key ?? body.token;
      if (!k) return err(400, 'no_key');
      if (k !== HOST_KEY) return err(401, 'not_host');
      return { status: 200, body: this.env(), cookie: true };
    }
    if (!signed) return err(401, 'not_host');
    const ok = () => {
      this.set();
      return { status: 200, body: this.env() };
    };
    const notNow = (message) => err(409, 'not_now', { message });
    if (what === 'host/state') return { status: 200, body: this.env() };
    if (what === 'host/remove') {
      if (this.v.phase !== 'collecting') return notNow('People can be removed only before the draw.');
      this.v.people = this.v.people.filter((p) => p.id !== body.player_id);
      this.actions.push(['remove', body.player_id]);
      return ok();
    }
    // POST host/end (pa1b): the pocket ends; the answer is the host view with state ended.
    if (what === 'host/end') {
      if (this.ended) return err(410, 'ended');
      this.ended = true;
      this.actions.push(['end']);
      return ok();
    }
    if (what === 'host/reset-pin') {
      if (!this.v.people.some((p) => p.id === body.player_id)) return err(404, 'no_such_player');
      this.actions.push(['reset-pin', body.player_id]);
      return { status: 200, body: { code: `48${String(++this.n).padStart(2, '0')}-71`, expires_at: '2026-12-03T18:00:00Z' } };
    }
    if (what === 'host/action') {
      const b = body.body ?? {};
      this.actions.push([body.name, b]);
      const v = this.v;
      switch (body.name) {
        case 'draw_now':
          if (v.phase !== 'collecting') return notNow('The names are already drawn.');
          if (!v.draw.can_draw) return notNow(v.draw.blocked?.message ?? 'Not yet.');
          Object.assign(v, { phase: 'drawn', drawn_at: new Date().toISOString(), draw: { can_draw: false, blocked: null, overdue: false } });
          return ok();
        case 'add_pair':
          if (v.phase !== 'collecting') return notNow('Pairs can change only before the draw.');
          v.keep_apart = [...v.keep_apart, [b.a, b.b]];
          return ok();
        case 'remove_pair':
          v.keep_apart = v.keep_apart.filter(([a, c]) => !((a === b.a && c === b.b) || (a === b.b && c === b.a)));
          if (this.s === santaHostScenarios['santahost-blocked']) Object.assign(v, { draw: { can_draw: true, blocked: null, overdue: false }, needs_you: false });
          return ok();
        case 'reveal_now':
          if (v.phase !== 'drawn') return notNow("Names aren't drawn yet.");
          Object.assign(v, { phase: 'revealed', reveal: 'shown', revealed_at: new Date().toISOString() });
          return ok();
        case 'skip_reveal':
          v.reveal = 'skipped';
          return ok();
        default:
          return err(400, 'bad_action', { message: 'Unknown action.' });
      }
    }
    return err(404, 'not_found');
  }
}
