// F4: a fake wishlist box for tests/wishlistGuest.test.mjs and the guest page shots, following Lin's S11 kit
// (src/pocket/wishlist.rs) and pa1's envelope (src/pocket/mod.rs view_json): a claim is keyed by sha256(token)[..12],
// only that token undoes it, a guest sees free/claimed and other guests' notes, the owner sees the items and how many
// opened the link (plus a claimed flag only with show_claimed_to_owner). The host gets no `version`, its `since` is
// ignored, and `seen` (sha256 of the envelope without version/seen) answers 204 when unchanged.
import { createHash } from 'node:crypto';

export const HOST_KEY = 'hostkey_wish_0123456789abcdef';
const NOT_YOURS = 'Someone else claimed this. Only the phone that claimed it can undo it.';
const claimKey = (t) => createHash('sha256').update(t).digest('hex').slice(0, 12);
const TOKEN = /^[0-9a-f]{32}$/;

export const wishItems = () => [
  { id: 'grinder', title: 'Hand coffee grinder', price_hint: 'About €60', url: 'https://shop.example.com/grinder' },
  { id: 'shoes', title: 'Climbing shoes, size 42', price_hint: 'About €110' },
  { id: 'kindle', title: 'Kindle Paperwhite', price_hint: 'About €150', url: 'https://www.example.org/kindle' },
  { id: 'bonsai', title: 'Lego Bonsai', price_hint: 'About €50' },
  { id: 'jacket', title: 'A good rain jacket, size L', note: 'Any brand' },
  { id: 'surprise', title: 'Surprise me', note: 'Pick anything you like' },
];

export class WishBox {
  constructor({ code = 'wish-demo', title = 'Oleks turns 34 on Jan 2', owner = 'Oleks', items = wishItems(), show = false, closes_at = '2027-01-02T18:00:00Z' } = {}) {
    Object.assign(this, { code, title, owner, show, closes_at });
    this.items = items.map((i) => ({ ...i }));
    this.claims = new Map();
    this.per = new Map();
    this.removed = [];
    this.done = false;
    this.version = 1;
    this.players = [];
    this.seq = 0;
    this.log = [];
  }

  bump() {
    this.version++;
  }

  pocket() {
    return { code: this.code, kit: 'wishlist', title: this.title, state: this.done ? 'ended' : 'live', players: this.players.length, notice: this.show ? 'Nobody sees who claimed what. The owner sees which things are taken, never by whom.' : "Nobody sees who claimed what, and the owner doesn't see what's taken." };
  }

  base(items) {
    return { kind: 'wishlist', title: this.title, owner_name: this.owner, closes_at: this.closes_at, closed: this.done, items };
  }

  view(viewer) {
    const it = (i) => Object.fromEntries(Object.entries({ id: i.id, title: i.title, note: i.note, url: i.url, price_hint: i.price_hint }).filter(([, v]) => v !== undefined));
    if (viewer === 'host') {
      const v = this.base(this.items.map((i) => (this.show ? { ...it(i), claimed: this.claims.has(i.id) } : it(i))));
      return { ...v, guests: this.players.length, show_claimed_to_owner: this.show };
    }
    const v = this.base(this.items.map((i) => ({ ...it(i), status: this.claims.has(i.id) ? 'claimed' : 'free', guest_note: this.claims.get(i.id)?.note ?? null })));
    return { ...v, removed: this.removed.map((r) => ({ ...r, by: this.owner })), claims_left: Math.max(0, 10 - (this.per.get(viewer) ?? 0)) };
  }

  envelope(viewer) {
    const out = { api: 1, version: this.version, viewer: viewer === 'host' ? 'host' : 'guest', pocket: this.pocket(), me: viewer === 'host' ? null : { id: viewer, name: '', avatar: null, notices: [] }, view: this.view(viewer) };
    if (viewer === 'host') delete out.version;
    const { version: _v, ...rest } = out;
    out.seen = createHash('sha256').update(JSON.stringify(rest)).digest('hex').slice(0, 16);
    return out;
  }

  act(viewer, name, body = {}) {
    const err = (status, error, message) => ({ status, body: { error, message } });
    if (this.done) return err(409, 'not_now', 'This wishlist has closed.');
    const item = this.items.find((i) => i.id === body.item);
    const tok = typeof body.token === 'string' && TOKEN.test(body.token) ? body.token : null;
    if (viewer !== 'host') {
      if (!['claim', 'unclaim', 'note'].includes(name)) return err(400, 'bad_action', `unknown action ${name}`);
      if (!tok) return err(400, 'bad_action', 'Reload this page to claim.');
      if (!item) return err(404, 'no_item', 'That wish is not on the list.');
      const c = this.claims.get(item.id);
      const key = claimKey(tok);
      if (name === 'claim') {
        if (c && c.key !== key) return err(409, 'taken', 'Someone already claimed this one.');
        if (!c) {
          if ((this.per.get(viewer) ?? 0) >= 10) return err(409, 'too_many', 'You can claim up to 10 things.');
          this.claims.set(item.id, { key, note: body.note ?? null });
          this.per.set(viewer, (this.per.get(viewer) ?? 0) + 1);
        } else if (body.note) c.note = body.note;
      } else if (name === 'unclaim') {
        if (!c) return err(409, 'not_now', 'Nobody has claimed this.');
        if (c.key !== key) return err(403, 'not_yours', NOT_YOURS);
        this.claims.delete(item.id);
        this.per.set(viewer, Math.max(0, (this.per.get(viewer) ?? 1) - 1));
      }
    } else {
      if (name === 'add_item') this.items.push({ id: `i${++this.seq}`, title: body.title, note: body.note, url: body.url, price_hint: body.price_hint });
      else if (name === 'edit_item') {
        if (!item) return err(404, 'no_item', 'That wish is not on the list.');
        Object.assign(item, { title: body.title, note: body.note, url: body.url, price_hint: body.price_hint });
      } else if (name === 'remove_item') {
        if (!item) return err(404, 'no_item', 'That wish is not on the list.');
        this.items = this.items.filter((i) => i !== item);
        if (this.claims.delete(item.id)) this.removed.push({ id: item.id, title: item.title });
      } else if (name === 'reset_claims') this.claims.delete(body.item);
      else if (name === 'end') this.done = true;
      else return err(400, 'bad_action', `unknown action ${name}`);
    }
    this.bump();
    return { status: 200, body: this.envelope(viewer) };
  }

  /**
   * One browser: its own cookie (a guest seat or the host's), answering /api/pocket/<code>/* like the box. `hosts` lists
   * every request path it saw, for the poll checks.
   */
  client() {
    const box = this;
    let seat = null; // a guest player id, or 'host'
    const seen = [];
    const json = (status, body) => ({ status, ok: status >= 200 && status < 300, json: async () => body });
    const fetch = async (url, init = {}) => {
      const u = new URL(url, 'http://localhost');
      const path = u.pathname.replace(`/api/pocket/${encodeURIComponent(box.code)}/`, '');
      const body = init.body ? JSON.parse(init.body) : undefined;
      seen.push(`${init.method ?? 'GET'} ${path}${u.search}`);
      box.log.push({ seat, path, search: u.search, body });
      if (path === 'join') {
        // box.refuse = { status, error, message } makes a new phone's join fail, as the real kit does when full.
        if (!seat && box.refuse) return json(box.refuse.status, { error: box.refuse.error, message: box.refuse.message });
        if (!seat) {
          seat = `p${box.players.length + 1}`;
          box.players.push(seat);
          box.bump();
        }
        return json(200, box.envelope(seat));
      }
      if (path === 'host/signin') {
        if (body?.key !== HOST_KEY && body?.token !== HOST_KEY) return json(401, { error: 'bad_key', message: 'That link does not work.' });
        seat = 'host';
        return json(200, box.envelope('host'));
      }
      const state = (viewer) => {
        const e = box.envelope(viewer);
        const since = u.searchParams.get('since');
        if (viewer !== 'host' && since !== null && Number(since) === box.version) return { status: 204, ok: true, json: async () => ({}) };
        if (u.searchParams.get('seen') === e.seen) return { status: 204, ok: true, json: async () => ({}) };
        return json(200, e);
      };
      if (path === 'host/state') return seat === 'host' ? state('host') : json(401, { error: 'signed_out' });
      if (path === 'state') return seat && seat !== 'host' ? state(seat) : json(401, { error: 'signed_out' });
      if (path === 'action' || path === 'host/action') {
        if (!seat || (path === 'host/action') !== (seat === 'host')) return json(401, { error: 'signed_out' });
        const r = box.act(seat, body.name, body.body);
        return json(r.status, r.body);
      }
      if (path === 'host/end') {
        if (seat !== 'host') return json(401, { error: 'signed_out' });
        const r = box.act('host', 'end');
        return json(r.status, r.body);
      }
      if (path === 'info') return json(200, { api: 1, pocket: box.pocket() });
      return json(404, { error: 'not_found' });
    };
    return { fetch, seen, get seat() { return seat; } };
  }
}
