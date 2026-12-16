// The wishlist's two views (S11 kit, src/pocket/wishlist.rs), read defensively: a field of the wrong type is dropped,
// never shown. A guest sees each item as free or claimed and other guests' notes, never who. The owner sees the items
// and how many opened the link; a claimed-or-not flag only when the list was made with show_claimed_to_owner.
// Only an https address becomes a link (Lin's review R5c); anything else is kept as words, never as an href.

type Obj = Record<string, unknown>;
const obj = (x: unknown): Obj | undefined => (x && typeof x === 'object' && !Array.isArray(x) ? (x as Obj) : undefined);
const str = (x: unknown): string | undefined => (typeof x === 'string' ? x : undefined);
const text = (x: unknown): string => (typeof x === 'string' ? x.trim() : '');
const arr = (x: unknown): unknown[] => (Array.isArray(x) ? x : []);

/** An item's address: `href` only for https, else the words alone (shown as text). */
export type Link = { href: string; label: string } | { href: null; label: string } | null;

export function linkFrom(x: unknown): Link {
  const s = text(x);
  if (!s) return null;
  let u: URL | undefined;
  try {
    u = new URL(s);
  } catch {
    u = undefined;
  }
  if (u && u.protocol === 'https:' && u.hostname && !u.username && !u.password) return { href: u.href, label: u.hostname.replace(/^www\./, '') };
  return { href: null, label: s };
}

export interface WishItem {
  id: string;
  title: string;
  note: string;
  price: string;
  link: Link;
}

export interface GuestItem extends WishItem {
  claimed: boolean;
  /** Another guest's note on their claim ("we're 3 chipping in"); never who wrote it. */
  guest_note: string;
}

export interface WishGuestView {
  title: string;
  owner: string;
  closes_at: string | null;
  closed: boolean;
  items: GuestItem[];
  removed: { id: string; title: string; by: string }[];
  claims_left: number | null;
}

export interface HostItem extends WishItem {
  /** Only when the list shows the owner what's taken; otherwise always undefined. */
  claimed?: boolean;
}

export interface WishHostView {
  title: string;
  owner: string;
  closes_at: string | null;
  closed: boolean;
  /** Everyone who opened the guest link (the guest page joins as it opens, never at a claim). */
  guests: number;
  show_claimed: boolean;
  items: HostItem[];
}

const ID = /^[A-Za-z0-9_-]{1,40}$/;

function itemFrom(x: unknown): WishItem | undefined {
  const i = obj(x);
  const id = str(i?.id);
  const title = text(i?.title);
  if (!i || !id || !ID.test(id) || !title) return undefined;
  return { id, title, note: text(i.note), price: text(i.price_hint), link: linkFrom(i.url) };
}

function head(j: Obj, v: Obj) {
  const pocket = obj(j.pocket);
  const closes = str(v.closes_at) ?? null;
  const ended = str(pocket?.state) === 'ended';
  return {
    title: text(v.title) || text(pocket?.title),
    owner: text(v.owner_name),
    closes_at: closes && !Number.isNaN(Date.parse(closes)) ? closes : null,
    closed: v.closed === true || ended,
  };
}

/** A guest's envelope `{pocket, me, view}`; the view must be the wishlist's. */
export function wishFrom(json: unknown): { view: WishGuestView; version?: number } | undefined {
  const j = obj(json);
  const v = obj(j?.view);
  if (!j || !v || v.kind !== 'wishlist') return undefined;
  const items = arr(v.items)
    .map((x): GuestItem | undefined => {
      const it = itemFrom(x);
      const o = obj(x);
      return it && { ...it, claimed: o?.status === 'claimed', guest_note: o?.status === 'claimed' ? text(o?.guest_note) : '' };
    })
    .filter((x): x is GuestItem => !!x);
  const removed = arr(v.removed)
    .map((x) => {
      const r = obj(x);
      const id = str(r?.id);
      const title = text(r?.title);
      return id && title ? { id, title, by: text(r?.by) } : undefined;
    })
    .filter((x): x is { id: string; title: string; by: string } => !!x);
  const left = v.claims_left;
  const version = typeof j.version === 'number' ? j.version : undefined;
  return { view: { ...head(j, v), items, removed, claims_left: typeof left === 'number' && left >= 0 ? Math.floor(left) : null }, version };
}

/**
 * The owner's envelope. Built field by field from what the owner may see: whatever else a reply carries (a guest's
 * status, note or count) is never read, so it can never reach the page.
 */
export function wishHostFrom(json: unknown): { view: WishHostView; version?: number } | undefined {
  const j = obj(json);
  const v = obj(j?.view);
  if (!j || !v || v.kind !== 'wishlist') return undefined;
  const show = v.show_claimed_to_owner === true;
  const items = arr(v.items)
    .map((x): HostItem | undefined => {
      const it = itemFrom(x);
      if (!it) return undefined;
      return show ? { ...it, claimed: obj(x)?.claimed === true } : it;
    })
    .filter((x): x is HostItem => !!x);
  const g = v.guests;
  return { view: { ...head(j, v), guests: typeof g === 'number' && g >= 0 ? Math.floor(g) : 0, show_claimed: show, items } };
}
